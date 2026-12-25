//! NTMapp: the sound of a project as Final Cut Pro 7 XML can say it, for the plain export and the
//! one for Premiere Pro.
//!
//! The format has no mixer and one numbering for all channels of a file. [`prepare`] therefore moves
//! what has a place there to that place before the shared writer sees the project, and reports what
//! has none:
//!
//! - an audio track that is muted is one that is switched off;
//! - a track's volume goes into the levels of its clips;
//! - the channels of a file with several sound streams (a camera that records each microphone on its
//!   own) are counted through all of them, as Premiere Pro counts them.
//!
//! [`place_channels`] is the way back for the last one, once the file itself has been opened.

use std::collections::HashMap;

use filmcraft_project::mixer::{LANE_MUTE, LANE_PAN, LANE_VOLUME};
use filmcraft_project::{InputMap, ItemId, Project, Sequence, Track, TrackItem};

use crate::{Level, Report};

/// How many channels a clip that names none plays all of: 5.1.
const SURROUND: u32 = 6;

/// `project` with the sound of `sequence`, and of every sequence nested in it, as the format has it.
pub(crate) fn prepare(project: &Project, sequence: ItemId, report: &mut Report) -> Project {
    let mut out = project.clone();
    let used = crate::common::used_items(project, sequence);
    let sequences = || used.iter().filter_map(|id| project.sequence(*id));

    // The files of which a clip plays the second or a later sound stream, with the channels of each.
    let mut streams: HashMap<ItemId, Vec<u32>> = HashMap::new();
    for clip in sequences().flat_map(|seq| &seq.audio_tracks).flat_map(|track| &track.items).filter(|clip| clip.audio_stream > 0) {
        if let Some((media, m, _)) = project.resolve_media(clip.item) {
            streams.entry(media).or_insert_with(|| m.info.audio_streams.iter().map(|a| a.channels).collect());
        }
    }
    for (media, channels) in &streams {
        if let Some(m) = out.item_mut(*media).and_then(|item| item.as_media_mut()) {
            m.info.audio_streams.truncate(1);
            if let Some(first) = m.info.audio_streams.first_mut() {
                first.channels = channels.iter().fold(0, |all, n| all.saturating_add(*n));
            }
        }
    }

    let mut folded = 0u32;
    for id in &used {
        let Some(seq) = out.sequence_mut(*id) else { continue };
        for track in &mut seq.audio_tracks {
            track.enabled &= !track.muted;
            let volume = track.volume_db;
            if volume != 0.0 && !plays_lane(track, LANE_VOLUME) && !track.items.is_empty() {
                track.items.iter_mut().for_each(|clip| clip.gain_db += volume);
                track.volume_db = 0.0;
                folded = folded.saturating_add(1);
            }
            for clip in &mut track.items {
                if let Some(channels) = project.resolve_media(clip.item).and_then(|(media, ..)| streams.get(&media)) {
                    clip.source_channels = through_all_streams(channels, clip.audio_stream, &clip.source_channels);
                    clip.audio_stream = 0;
                }
            }
        }
    }
    report.push_n(Level::Info, "an audio track's volume was folded into Audio Levels of its clips", folded);
    for (lost, message) in LOST {
        report.push_n(Level::Warning, message, u32::try_from(sequences().map(lost).sum::<usize>()).unwrap_or(u32::MAX));
    }
    out
}

/// What of a sequence's sound the format has no place for: how often a sequence has it, and what the
/// export says about it.
const LOST: [(fn(&Sequence) -> usize, &str); 7] = [
    (|seq| heard(seq).filter(|t| t.pan != 0.0 && !plays_lane(t, LANE_PAN)).count(), "an audio track's pan is not in the XML; pan its clips instead"),
    (|seq| heard(seq).filter(|t| t.effects.iter().any(|e| e.enabled)).count(), "an audio track's effects are not in the XML"),
    (
        |seq| heard(seq).filter(|t| [LANE_VOLUME, LANE_PAN, LANE_MUTE].iter().any(|lane| plays_lane(t, lane))).count(),
        "an audio track's volume, pan or mute automation is not in the XML",
    ),
    (
        |seq| heard(seq).filter(|t| !t.mixer.sends.is_empty() || t.mixer.output.is_some() || t.mixer.input_map != InputMap::Stereo).count(),
        "an audio track's sends, submix or input channels are not in the XML",
    ),
    (|seq| usize::from(heard(seq).any(|t| t.solo)), "Solo is not in the XML; every audio track that is not muted plays"),
    (
        |seq| usize::from(seq.master_volume_db != 0.0 || seq.master_effects.iter().any(|e| e.enabled) || plays_lane(&seq.master_strip(), LANE_VOLUME)),
        "the volume and effects of the Mix are not in the XML",
    ),
    (
        |seq| heard(seq).flat_map(|t| &t.items).filter(|clip| clip.maintain_pitch && clip.speed != 1.0 && clip.frame_hold.is_none()).count(),
        "Maintain Audio Pitch is not in the XML; check it on the clips with another speed",
    ),
];

/// The audio tracks that play something.
fn heard(seq: &Sequence) -> impl Iterator<Item = &Track> {
    seq.audio_tracks.iter().filter(|t| !t.muted && !t.items.is_empty())
}

/// Whether playback follows keyframes on `lane` of a mixer strip.
fn plays_lane(track: &Track, lane: &str) -> bool {
    track.mixer.mode.reads() && !track.lane_keyframes(lane).is_empty()
}

/// The channels a clip plays of sound stream `stream`, counted through all streams of its file.
/// `picked` are the clip's own, which the mixer takes the first two of (`source_pair`): none for the
/// stream's own, and the first for one that the stream does not have.
fn through_all_streams(streams: &[u32], stream: usize, picked: &[u16]) -> Vec<u16> {
    let before = streams.iter().take(stream).fold(0u32, |all, n| all.saturating_add(*n));
    let own = streams.get(stream).copied().unwrap_or(1);
    let at = |channel: u32| u16::try_from(before.saturating_add(if channel < own { channel } else { 0 })).unwrap_or(u16::MAX);
    match (picked, own) {
        ([], SURROUND) => (0..SURROUND).map(at).collect(),
        ([], 2..) => vec![at(0), at(1)],
        ([], _) => vec![at(0)],
        (picked, _) => picked.iter().map(|channel| at(u32::from(*channel))).collect(),
    }
}

/// After file `media` of an imported document has been opened: the clips of the sequences that
/// `imported` says yes to and that play a channel its first sound stream does not have play that
/// channel of the stream it is in. The document counts the channels through all streams, the
/// project has a clip play one of them. Returns how many clips play a left and a right that are in
/// two streams, which a clip cannot: such a clip plays its left channel on both sides.
pub fn place_channels(project: &mut Project, media: ItemId, imported: impl Fn(ItemId) -> bool) -> u32 {
    let Some(streams) = project.item(media).and_then(|item| item.as_media()).map(|m| m.info.audio_streams.iter().map(|a| a.channels).collect::<Vec<_>>())
    else {
        return 0;
    };
    let [first, _, ..] = streams[..] else { return 0 };
    // a channel of the file as a stream and a channel of that
    let place = |channel: u16| {
        let mut left = u32::from(channel);
        for (stream, channels) in streams.iter().enumerate() {
            if left < *channels {
                return Some((stream, left as u16));
            }
            left -= channels;
        }
        None
    };
    let mut parted = 0u32;
    let placed = |clip: &TrackItem| clip.source_channels.iter().map(|c| place(*c)).collect::<Option<Vec<_>>>();
    let sequences: Vec<ItemId> = project.sequences().map(|item| item.id).filter(|id| imported(*id)).collect();
    for id in sequences {
        let clips: Vec<_> = project
            .sequence(id)
            .into_iter()
            .flat_map(|seq| &seq.audio_tracks)
            .flat_map(|track| &track.items)
            .filter(|clip| clip.audio_stream == 0 && clip.source_channels.iter().any(|c| u32::from(*c) >= first))
            .filter(|clip| project.resolve_media(clip.item).is_some_and(|(source, ..)| source == media))
            .filter_map(|clip| Some((clip.id, placed(clip)?)))
            .collect();
        let Some(seq) = project.sequence_mut(id) else { continue };
        for (clip, channels) in clips {
            let (Some((_, clip)), Some((stream, left))) = (seq.find_item_mut(clip), channels.first().copied()) else { continue };
            let own: Vec<u16> = channels.iter().filter(|c| c.0 == stream).map(|c| c.1).collect();
            if own.len() < channels.len() {
                parted = parted.saturating_add(1);
            }
            clip.audio_stream = stream;
            clip.source_channels = match streams.get(stream) {
                // the whole stream, as a clip has it that was placed from the file
                Some(1) => Vec::new(),
                _ if own.len() < channels.len() => vec![left],
                _ => own,
            };
        }
    }
    parted
}

#[cfg(test)]
mod tests {
    use super::through_all_streams;

    /// Channels are counted on through the streams, and a clip plays what the mixer plays of it.
    #[test]
    fn channels_count_through_all_streams() {
        let camera = [1u32; 8];
        assert_eq!(through_all_streams(&camera, 0, &[]), [0]);
        assert_eq!(through_all_streams(&camera, 5, &[]), [5]);
        let recorder = [2u32, 6, 2];
        assert_eq!(through_all_streams(&recorder, 2, &[]), [8, 9]);
        assert_eq!(through_all_streams(&recorder, 1, &[]), [2, 3, 4, 5, 6, 7], "all of a 5.1 stream");
        assert_eq!(through_all_streams(&recorder, 1, &[3]), [5]);
        assert_eq!(through_all_streams(&recorder, 2, &[1, 0]), [9, 8]);
        assert_eq!(through_all_streams(&recorder, 2, &[1, 7]), [9, 8], "the first for one it does not have");
        // a stream the file does not say anything about
        assert_eq!(through_all_streams(&recorder, 7, &[]), [10]);
    }
}
