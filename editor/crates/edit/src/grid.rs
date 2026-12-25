//! NTMapp: picture cuts on whole frames of the sequence.
//!
//! As in Premiere, the cuts of a picture always lie on whole frames of its sequence. A cut between
//! two frames can be neither seen nor reached: the playhead stands on frames, so Go to Next Edit
//! stops beside it and Add Edit there leaves a piece shorter than a frame. An edit is asked for
//! times between frames all the same (a typed number of seconds, a file or a clip of another frame
//! rate that ends there), so every edit that takes a picture, or that moves pictures on other tracks
//! along, settles on frames here. An edit of sound alone keeps its exact time: sound may be cut finer
//! than a frame, and a finer cut stays where it was put.

use std::collections::{BTreeMap, HashMap};

use filmcraft_project::{Caption, ClipId, Marker, Sequence, Track, TrackId, TrackItem, TrackKind, Transition};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, Tick, TimeRange};

use crate::{Edge, EditCtx, Result, media_len, move_edge, transitions};

/// Whether the clips on `track` show a picture.
pub fn holds_pictures(track: &Track) -> bool {
    track.kind != TrackKind::Audio
}

/// How far from a frame a time still counts as on it: not at all, except at an unusual rate (37 fps)
/// whose frame is not a whole number of ticks. Moving a clip by whole frames can leave it a tick off
/// there.
fn slack(rate: FrameRate) -> Tick {
    let rate = rate.sane();
    Tick(i64::from(i128::from(TICKS_PER_SECOND) * i128::from(rate.den) % i128::from(rate.num) != 0))
}

/// Whether `t` lies on a frame of `rate`.
pub fn on_frame(rate: FrameRate, t: Tick) -> bool {
    (rate.snap_nearest(t) - t).abs() <= slack(rate)
}

/// The first frame at or after `t` ([`FrameRate::snap`] is the last one at or before it).
pub fn snap_up(rate: FrameRate, t: Tick) -> Tick {
    if rate.snap(t) == t { t } else { rate.tick_of(rate.frame_at(t).saturating_add(1)) }
}

/// The whole frames that `range` touches: what an edit of pictures takes when sound that is cut finer
/// sets its range.
pub fn frames_over(rate: FrameRate, range: TimeRange) -> TimeRange {
    let [start, end] = [range.start, range.end()].map(|t| if on_frame(rate, t) { (t, t) } else { (rate.snap(t), snap_up(rate, t)) });
    TimeRange::from_bounds(start.0, end.1)
}

/// The whole frames inside `range`: the part of a gap that can close when pictures move. Empty when
/// there is none.
pub fn frames_in(rate: FrameRate, range: TimeRange) -> TimeRange {
    let [start, end] = [range.start, range.end()].map(|t| if on_frame(rate, t) { (t, t) } else { (snap_up(rate, t), rate.snap(t)) });
    TimeRange::from_bounds(start.0, end.1.max(start.0))
}

/// The change closest to `delta` that takes an edge from `at` to a frame, never against `delta`. An
/// edge that an older project left between frames comes back onto one this way.
pub fn nearest(rate: FrameRate, at: Tick, delta: Tick) -> Tick {
    if on_frame(rate, at + delta) {
        return delta;
    }
    let to_frame = rate.snap_nearest(at + delta) - at;
    match delta.signum() {
        1 => to_frame.max(Tick::ZERO),
        -1 => to_frame.min(Tick::ZERO),
        _ => delta,
    }
}

/// `delta` cut back to the last frame it reaches from `at`: the end of the media or a neighbour may
/// lie between frames, and the edge stops at the last frame before it.
pub fn within(rate: FrameRate, at: Tick, delta: Tick) -> Tick {
    if on_frame(rate, at + delta) {
        delta
    } else if delta > Tick::ZERO {
        (rate.snap(at + delta) - at).max(Tick::ZERO)
    } else {
        (snap_up(rate, at + delta) - at).min(Tick::ZERO)
    }
}

/// The change an edit makes when it is asked for `delta`: the nearest frame, then `limit`, then back
/// to the last frame inside that limit. Frames count from `from`, a picture's edge (or 0, for a
/// change of whole frames). `None` is sound alone, which only keeps inside the limit.
pub fn settle(rate: FrameRate, from: Option<Tick>, delta: Tick, limit: impl FnOnce(Tick) -> Result<Tick>) -> Result<Tick> {
    match from {
        Some(at) => Ok(within(rate, at, limit(nearest(rate, at, delta))?)),
        None => limit(delta),
    }
}

/// The first of `clips` that is a picture on a track that may change. A group (a picture and its
/// linked sound) settles on the frames of its picture.
pub fn picture_of<'a>(seq: &'a Sequence, clips: &[ClipId]) -> Option<&'a TrackItem> {
    seq.video_tracks.iter().filter(|t| !t.locked).flat_map(|t| &t.items).find(|i| clips.contains(&i.id))
}

/// Whether an edit that moves the clips `moves` picks moves a picture that lies on frames.
pub(crate) fn moves_pictures(seq: &Sequence, moves: impl Fn(&Track, &TrackItem) -> bool) -> bool {
    let rate = seq.settings.frame_rate;
    seq.video_tracks.iter().any(|t| t.items.iter().any(|i| moves(t, i) && on_frame(rate, i.start)))
}

/// How far an edit that opens (`shift` > 0) or closes a gap moves the later clips `moves` picks. The
/// length of sound may end between frames, and pictures that lie on frames move by whole ones: the
/// gap is then less than a frame longer, never shorter, so that nothing overlaps. Pictures that are
/// already off by part of a frame (an older project) move by the exact amount, which can bring them
/// back onto their frames.
pub fn ripple_shift(seq: &Sequence, shift: Tick, moves: impl Fn(&Track, &TrackItem) -> bool) -> Tick {
    let rate = seq.settings.frame_rate;
    if on_frame(rate, shift) || !moves_pictures(seq, moves) { shift } else { snap_up(rate, shift) }
}

/// The time an insert of `placements` opens: from the first clip to the end of the last one, on whole
/// frames when it takes, cuts or moves a picture.
pub fn insert_span(seq: &Sequence, placements: &[(TrackId, TrackItem)]) -> TimeRange {
    let rate = seq.settings.frame_rate;
    let start = placements.iter().map(|p| p.1.start).min().unwrap_or_default();
    let end = placements.iter().map(|p| p.1.end()).max().unwrap_or_default();
    let opens = |t: &Track| !t.locked && (t.sync_lock || placements.iter().any(|p| p.0 == t.id));
    let placed = |t: &Track| placements.iter().any(|p| p.0 == t.id);
    if !seq.video_tracks.iter().any(|t| placed(t) || (opens(t) && t.items.iter().any(|i| i.end() > start))) {
        return TimeRange::from_bounds(start, end);
    }
    let at = if on_frame(rate, start) { start } else { rate.snap(start) };
    TimeRange::new(at, if on_frame(rate, end - at) { end - at } else { snap_up(rate, end - at) })
}

/// The time to measure a group of clips from when it leaves its place (a copy, whose first clip goes
/// to the playhead): its first clip, but a whole number of frames before its first picture when a
/// sound that is cut finer leads it, so that the picture lands on a frame. `clips`: whether each one
/// is a picture, and where it starts.
pub fn group_start(rate: FrameRate, clips: impl Iterator<Item = (bool, Tick)> + Clone) -> Tick {
    let first = clips.clone().map(|c| c.1).min().unwrap_or_default();
    match clips.filter(|c| c.0).map(|c| c.1).min() {
        Some(picture) if !on_frame(rate, picture - first) => picture - snap_up(rate, picture - first),
        _ => first,
    }
}

/// Where the edges of clips go when they come to a sequence of another frame rate, or when their
/// sequence gets one (Timebase).
///
/// There is one new time for each time an edge had, on every track: neighbours that touched still
/// touch, and linked picture and sound keep the same edges. An edge goes to its nearest frame. A
/// clip that would then be shorter than a frame gets a whole one and pushes the edges after it, so
/// nothing overlaps and nothing is lost. Sound that was cut between the frames of its old rate stays
/// where it is.
pub struct FrameEdges {
    rate: FrameRate,
    to: BTreeMap<Tick, Tick>,
    /// Where the clips of [`settle_clips`] were before.
    clips: HashMap<ClipId, TimeRange>,
}

/// What stands at one time: whether it must go to a frame, and where the last clip that ends there
/// starts, with the least length it keeps.
#[derive(Default)]
struct EdgeUse {
    settles: bool,
    clip: Option<(Tick, Tick)>,
}

impl FrameEdges {
    /// The edges of `ranges` (whether each is a picture's) on the frames of `rate`. `was` is the rate
    /// they were cut at and the time its frames count from.
    fn new(rate: FrameRate, was: (FrameRate, Tick), ranges: impl IntoIterator<Item = (bool, TimeRange)>) -> Self {
        let frame = rate.frame_duration();
        let mut edges: BTreeMap<Tick, EdgeUse> = BTreeMap::new();
        for (picture, range) in ranges {
            for t in [range.start, range.end()] {
                edges.entry(t).or_default().settles |= picture || on_frame(was.0, t - was.1);
            }
            let least = if picture { frame } else { range.duration.min(frame) };
            let end = edges.entry(range.end()).or_default();
            end.clip = end.clip.max(Some((range.start, least)));
        }
        let mut to = BTreeMap::new();
        let mut last = Tick::MIN;
        for (t, edge) in edges {
            let own = if edge.settles { rate.snap_nearest(t) } else { t };
            let room = edge.clip.and_then(|(start, least)| to.get(&start).map(|s: &Tick| *s + least)).unwrap_or(last);
            let new = own.max(last).max(room);
            last = if edge.settles { snap_up(rate, new) } else { new };
            to.insert(t, last);
        }
        Self { rate, to, clips: HashMap::new() }
    }

    /// Where the edge at `t` goes.
    fn of(&self, t: Tick) -> Tick {
        self.to.get(&t).copied().unwrap_or(t)
    }

    /// Give `it` its new edges. They move like trims: the clip shows at each time what it showed
    /// there, so its picture and sound stay in sync with everything else and a cut inside one take
    /// stays seamless. Only a clip that would lose all it shows (it was pushed along by clips shorter
    /// than a frame) takes what it shows with it.
    fn recut(&self, it: &mut TrackItem, ctx: &EditCtx) {
        let (start, end) = (self.of(it.start), self.of(it.end()));
        let first = it.source_in;
        let by = start - it.start;
        if by <= Tick::ZERO || it.duration - by >= self.rate.frame_duration() {
            move_edge(it, Edge::In, by, true);
        } else {
            it.start = start;
        }
        let by = end - it.end();
        move_edge(it, Edge::Out, by, false);
        // less than half a frame may be missing before the media's first frame: it starts there then
        if media_len(ctx, it).is_some() {
            it.source_in = it.source_in.max((ctx.media_start)(it.item).min(first));
        }
    }

    /// Put `tr`, a transition of these clips on `track`, back on its cut in whole frames, aligned as
    /// it was. One that is on frames already stays as it is.
    pub fn settle_transition(&self, tr: &mut Transition, track: &Track) {
        let was = |clip: Option<ClipId>| clip.and_then(|c| self.clips.get(&c));
        let Some(cut) = was(tr.from).map(|r| r.end()).or_else(|| was(tr.to).map(|r| r.start)) else { return };
        let Some((lo, now, hi)) = transitions::bounds(track, tr) else { return };
        if now == cut && on_frame(self.rate, tr.start - cut) && on_frame(self.rate, tr.duration) {
            return;
        }
        let frame = self.rate.frame_duration();
        let align = transitions::alignment(tr, cut, frame);
        // a fade of a multi-camera clip may be longer than its clip
        let fits = track.multicam_fade_span(tr).is_none();
        let whole = self.rate.snap_nearest(tr.duration).max(frame);
        tr.duration = if fits { whole.min(hi - lo) } else { whole };
        let start = match align {
            transitions::Alignment::Start => now,
            transitions::Alignment::End => now - tr.duration,
            transitions::Alignment::Center => self.rate.snap(now - tr.duration.mul_ratio(1, 2)),
            transitions::Alignment::Custom => self.rate.snap_nearest(tr.start + (now - cut)),
        };
        // over its cut, and within the clips it joins
        let start = start.min(now).max(now - tr.duration);
        tr.start = if fits { start.min(hi - tr.duration).max(lo) } else { start };
    }
}

/// Settle clips on their way to the tracks of `seq` (a paste) on its frames. `was` is the rate they
/// were cut at and the time its frames count from here. The answer settles their transitions.
pub fn settle_placements(seq: &Sequence, was: (FrameRate, Tick), placements: &mut [(TrackId, TrackItem)], ctx: &EditCtx) -> FrameEdges {
    let mut clips: Vec<(bool, &mut TrackItem)> = placements.iter_mut().map(|(t, it)| (seq.track(*t).is_some_and(holds_pictures), it)).collect();
    settle_clips(seq.settings.frame_rate, was, &mut clips, ctx)
}

fn settle_clips(rate: FrameRate, was: (FrameRate, Tick), clips: &mut [(bool, &mut TrackItem)], ctx: &EditCtx) -> FrameEdges {
    let mut edges = FrameEdges::new(rate, was, clips.iter().map(|(picture, it)| (*picture, it.range())));
    for (_, it) in clips {
        edges.clips.insert(it.id, it.range());
        edges.recut(it, ctx);
    }
    edges
}

/// Settle everything on the timeline of `seq` on the frames of its rate after its Timebase changed
/// from `was`: clips and their transitions, captions, markers, In and Out points and the work area.
/// Locked tracks too: they would no longer match the others.
pub fn change_timebase(seq: &mut Sequence, was: FrameRate, ctx: &EditCtx) {
    let rate = seq.settings.frame_rate;
    if rate == was {
        return;
    }
    let mut clips = Vec::new();
    for track in seq.all_tracks_mut() {
        let picture = holds_pictures(track);
        clips.extend(track.items.iter_mut().map(move |it| (picture, it)));
    }
    let edges = settle_clips(rate, (was, Tick::ZERO), &mut clips, ctx);
    for track in seq.all_tracks_mut() {
        let mut transitions = std::mem::take(&mut track.transitions);
        for tr in &mut transitions {
            edges.settle_transition(tr, track);
        }
        track.transitions = transitions;
        track.sort();
    }
    for track in &mut seq.caption_tracks {
        settle_captions(rate, (was, Tick::ZERO), &mut track.captions);
    }
    for m in &mut seq.markers {
        settle_marker(rate, m);
    }
    seq.work_area = seq.work_area.map(|w| nearest_frames(rate, w));
    let split = &mut seq.split;
    for (a, b) in [(&mut seq.mark_in, &mut seq.mark_out), (&mut split.video_in, &mut split.video_out), (&mut split.audio_in, &mut split.audio_out)] {
        // an Out point is the start of the last frame it keeps
        let end = b.map(|b| b + was.frame_duration());
        let marked = nearest_frames(rate, TimeRange::from_bounds(a.unwrap_or_default(), end.unwrap_or_default()));
        *a = a.map(|_| marked.start);
        *b = b.map(|_| rate.snap(marked.end() - Tick(1)));
    }
}

/// `range` from its nearest frame to its nearest frame, at least one long.
fn nearest_frames(rate: FrameRate, range: TimeRange) -> TimeRange {
    let start = rate.snap_nearest(range.start);
    TimeRange::from_bounds(start, rate.snap_nearest(range.end()).max(start + rate.frame_duration()))
}

/// Put a marker on its nearest frame; one with a length keeps at least a frame of it.
pub fn settle_marker(rate: FrameRate, m: &mut Marker) {
    let settled = nearest_frames(rate, TimeRange::new(m.start, m.duration));
    m.start = settled.start;
    if m.duration > Tick::ZERO {
        m.duration = settled.duration;
    }
}

/// As [`settle_placements`], for the captions of one track. Finer times (of an imported file) stay.
pub fn settle_captions(rate: FrameRate, was: (FrameRate, Tick), captions: &mut [Caption]) {
    let edges = FrameEdges::new(rate, was, captions.iter().map(|c| (false, c.range())));
    for c in captions {
        let (start, end) = (edges.of(c.start), edges.of(c.end()));
        (c.start, c.duration) = (start, end - start);
    }
}
