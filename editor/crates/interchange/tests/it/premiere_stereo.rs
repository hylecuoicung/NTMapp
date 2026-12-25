//! NTMapp: the FCP7 XML written for Premiere Pro carries a stereo clip as a pair of linked clip
//! items on a pair of tracks (storytold/filmcraft#6730), and the pair is read back as the one clip
//! it was. The documents here are the ones this crate writes; none was opened in Premiere Pro.

use std::collections::BTreeSet;

use crate::support::*;

use filmcraft_interchange::{ExportOptions, Format, Imported, export, import, premiere_xml};
use filmcraft_project::{AudioChannels, ClipId, ItemId, Param, ParamValue, Project, TrackKind, TransitionAlign};
use filmcraft_time::FrameRate;
use proptest::prelude::*;
use roxmltree::{Document, Node};

const RATE: FrameRate = FrameRate::FPS_24;

fn premiere(p: &Project, s: ItemId) -> String {
    let (bytes, _) = premiere_xml::export(p, s, &ExportOptions::default()).expect("export");
    String::from_utf8(bytes).unwrap()
}

fn plain(p: &Project, s: ItemId) -> String {
    let (bytes, _) = export(p, s, Format::Fcp7Xml, &ExportOptions::default()).expect("export");
    String::from_utf8(bytes).unwrap()
}

fn read(xml: &str) -> Imported {
    import(xml.as_bytes(), Format::Fcp7Xml, None).unwrap_or_else(|e| panic!("{e}\n{xml}")).0
}

fn parse(xml: &str) -> Document<'_> {
    Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).unwrap_or_else(|e| panic!("{e}\n{xml}"))
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn text<'a>(n: Node<'a, '_>, path: &[&str]) -> &'a str {
    path.iter().try_fold(n, |n, name| child(n, name)).and_then(|n| n.text()).map_or("", str::trim)
}

/// The top sequence of a document: the one its root holds.
fn top<'a, 'i>(doc: &'a Document<'i>) -> Node<'a, 'i> {
    child(doc.root_element(), "sequence").expect("a sequence")
}

/// The `<track>`s of a sequence, `kind` being `video` or `audio`.
fn tracks<'a, 'i>(seq: Node<'a, 'i>, kind: &str) -> Vec<Node<'a, 'i>> {
    child(seq, "media").and_then(|m| child(m, kind)).map(|k| k.children().filter(|t| t.has_tag_name("track")).collect()).unwrap_or_default()
}

fn clips<'a, 'i>(track: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    track.children().filter(|c| c.has_tag_name("clipitem") || c.has_tag_name("generatoritem")).collect()
}

fn id<'a>(n: Node<'a, '_>) -> &'a str {
    n.attribute("id").expect("an id")
}

fn linked<'a>(clip: Node<'a, '_>) -> BTreeSet<&'a str> {
    clip.children().filter(|c| c.has_tag_name("link")).map(|l| text(l, &["linkclipref"])).collect()
}

/// Which half of a stereo track a `<track>` says it is, with the output channel it names.
fn half(track: Node) -> Option<(usize, usize)> {
    if track.attribute("premiereTrackType") != Some("Stereo") || track.attribute("totalExplodedTrackCount") != Some("2") {
        return None;
    }
    Some((track.attribute("currentExplodedTrackIndex")?.parse().ok()?, text(track, &["outputchannelindex"]).parse().ok()?))
}

/// Every `<link>` of a sequence names a clip item that is where the link says it is, and no two
/// clip items of the document share an id.
fn assert_links_resolve(doc: &Document, seq: Node, xml: &str) {
    let ids: Vec<_> = doc.descendants().filter(|n| n.has_tag_name("clipitem") || n.has_tag_name("generatoritem")).map(id).collect();
    assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len(), "clip item ids are unique: {ids:?}");
    for kind in ["video", "audio"] {
        for clip in tracks(seq, kind).into_iter().flat_map(clips) {
            for link in clip.children().filter(|c| c.has_tag_name("link")) {
                let at = |tag| text(link, &[tag]).parse::<usize>().unwrap() - 1;
                let named = tracks(seq, text(link, &["mediatype"])).get(at("trackindex")).and_then(|t| clips(*t).get(at("clipindex")).copied());
                assert_eq!(named.map(id), Some(text(link, &["linkclipref"])), "a link of {} points at its clip item\n{xml}", id(clip));
            }
        }
    }
}

fn mono(p: &mut Project, item: ItemId) {
    p.item_mut(item).unwrap().as_media_mut().unwrap().info.audio_streams[0].channels = 1;
}

fn clip_mut(p: &mut Project, s: ItemId, clip: ClipId) -> &mut filmcraft_project::TrackItem {
    p.sequence_mut(s).unwrap().find_item_mut(clip).unwrap().1
}

/// What the clips of each audio track sound like: the channels a clip plays, its level with its
/// clip gain (the document has one number for the two) and its balance, in thousandths.
fn sound(p: &Project, s: ItemId) -> Vec<Vec<(Vec<u16>, i64, i64)>> {
    let value = |i: &filmcraft_project::TrackItem, effect: &str, param: &str| {
        i.effect(effect).and_then(|e| e.param(param)).and_then(|p| p.value.as_f64()).unwrap_or(0.0)
    };
    let thousandths = |v: f64| (v * 1000.0).round() as i64;
    let clip = |i: &filmcraft_project::TrackItem| {
        (i.source_channels.clone(), thousandths(value(i, "volume", "level") + i.gain_db), thousandths(value(i, "panner", "balance")))
    };
    p.sequence(s).unwrap().audio_tracks.iter().map(|t| t.items.iter().map(clip).collect()).collect()
}

/// A take with picture and stereo sound, linked, on V1/A1 from frame 0 to 48.
fn one_take() -> (Project, ItemId) {
    let mut p = Project::new("P");
    let take = media(&mut p, "/m/take.mov", true, true, RATE);
    let s = sequence(&mut p, "cut", RATE, false);
    let v = clip(&mut p, s, TrackKind::Video, 0, take, 0..48, 12);
    let a = clip(&mut p, s, TrackKind::Audio, 0, take, 0..48, 12);
    link(&mut p, s, &[v, a]);
    (p, s)
}

/// A stereo clip is two clip items, one per source channel, on the two halves of a stereo track,
/// linked to each other and to the clip's picture. The plain Final Cut Pro XML keeps its one.
#[test]
fn a_stereo_clip_is_a_linked_pair_of_clip_items_on_a_track_pair() {
    let (p, s) = one_take();
    let xml = premiere(&p, s);
    let doc = parse(&xml);
    let audio = tracks(top(&doc), "audio");
    assert_eq!(audio.len(), p.sequence(s).unwrap().audio_tracks.len() + 1, "A1 is written as two tracks\n{xml}");
    assert_eq!(audio.iter().map(|t| half(*t)).collect::<Vec<_>>()[..3], [Some((0, 1)), Some((1, 2)), None], "{xml}");
    let halves: Vec<_> = audio[..2].iter().map(|t| clips(*t)).collect();
    assert_eq!(halves.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1], "{xml}");
    let (left, right) = (halves[0][0], halves[1][0]);
    assert_eq!([left, right].map(|c| text(c, &["sourcetrack", "trackindex"])), ["1", "2"], "one source channel each\n{xml}");
    assert_eq!([left, right].map(|c| c.attribute("premiereChannelType")), [Some("stereo"); 2], "{xml}");
    for tag in ["name", "start", "end", "in", "out", "pproTicksIn", "pproTicksOut", "masterclipid"] {
        assert_eq!(text(left, &[tag]), text(right, &[tag]), "<{tag}> of the two halves\n{xml}");
    }
    assert_eq!(child(left, "file").map(id), child(right, "file").map(id), "the same file\n{xml}");
    let described = doc.descendants().filter(|n| n.has_tag_name("file") && n.children().any(|c| c.is_element())).count();
    assert_eq!(described, 1, "the file is described once\n{xml}");

    let picture = clips(tracks(top(&doc), "video")[0])[0];
    let group: BTreeSet<_> = [picture, left, right].map(id).into();
    assert_eq!(group.len(), 3, "{xml}");
    for member in [picture, left, right] {
        assert_eq!(linked(member), group, "{} is linked to the picture and both channels\n{xml}", id(member));
    }
    assert_links_resolve(&doc, top(&doc), &xml);

    let plain = plain(&p, s);
    assert_eq!(tracks(top(&parse(&plain)), "audio").into_iter().flat_map(clips).count(), 1, "{plain}");
    assert!(!plain.contains("Exploded") && !plain.contains("premiereChannelType"), "{plain}");
}

/// Mono sources, clips of one channel, and a stereo clip on a track that is not a stereo track
/// are written as the plain Final Cut Pro XML writes them.
#[test]
fn clips_that_are_not_stereo_clips_on_a_stereo_track_are_written_as_before() {
    let mut p = Project::new("P");
    let voice = media(&mut p, "/m/voice.wav", false, true, RATE);
    mono(&mut p, voice);
    let music = media(&mut p, "/m/music.wav", false, true, RATE);
    let s = sequence(&mut p, "cut", RATE, false);
    clip(&mut p, s, TrackKind::Audio, 0, voice, 0..48, 0);
    let right = clip(&mut p, s, TrackKind::Audio, 1, music, 0..48, 0);
    clip_mut(&mut p, s, right).source_channels = vec![1];
    clip(&mut p, s, TrackKind::Audio, 2, music, 0..48, 0);
    p.sequence_mut(s).unwrap().audio_tracks[2].channels = AudioChannels::Mono;
    assert_eq!(premiere(&p, s), plain(&p, s));
}

/// The document opens as the sequence it was written from: one stereo clip per pair, on its
/// track, linked to its picture, with the level, gain and balance it had, once.
#[test]
fn a_pair_is_read_back_as_the_one_stereo_clip_it_was() {
    let (mut p, s) = one_take();
    let take = p.sequence(s).unwrap().audio_tracks[0].items[0].item;
    let music = media(&mut p, "/m/music.wav", false, true, RATE);
    let voice = media(&mut p, "/m/voice.wav", false, true, RATE);
    mono(&mut p, voice);
    // a second take with its picture, a level and a balance; a mono clip after it on the same track
    let v2 = clip(&mut p, s, TrackKind::Video, 0, take, 48..96, 100);
    let a2 = clip(&mut p, s, TrackKind::Audio, 0, take, 48..96, 100);
    link(&mut p, s, &[v2, a2]);
    let quiet = clip_mut(&mut p, s, a2);
    quiet.effect_mut("volume").unwrap().params.insert("level".into(), Param::new(ParamValue::Float(-6.0)));
    quiet.effect_mut("panner").unwrap().params.insert("balance".into(), Param::new(ParamValue::Float(30.0)));
    clip(&mut p, s, TrackKind::Audio, 0, voice, 96..120, 0);
    // music under it with clip gain, linked to nothing; the right channel of the take on its own
    let bed = clip(&mut p, s, TrackKind::Audio, 1, music, 0..120, 0);
    clip_mut(&mut p, s, bed).gain_db = -18.0;
    let v3 = clip(&mut p, s, TrackKind::Video, 1, take, 0..24, 200);
    let a3 = clip(&mut p, s, TrackKind::Audio, 2, take, 0..24, 200);
    link(&mut p, s, &[v3, a3]);
    clip_mut(&mut p, s, a3).source_channels = vec![1];

    let xml = premiere(&p, s);
    let doc = parse(&xml);
    let halves: Vec<_> = tracks(top(&doc), "audio").into_iter().map(|t| (half(t).map(|h| h.0), clips(t).len())).collect();
    // A1 (two stereo clips and the mono one), A2 (the music), A3 and A4 as they were
    assert_eq!(halves, [(Some(0), 3), (Some(1), 2), (Some(0), 1), (Some(1), 1), (None, 1), (None, 0)], "{xml}");
    assert_links_resolve(&doc, top(&doc), &xml);
    let described = doc.descendants().filter(|n| n.has_tag_name("file") && n.children().any(|c| c.is_element())).count();
    assert_eq!(described, 3, "each file is described once, the music where its first half uses it\n{xml}");

    let back = read(&xml);
    let q = only_seq(&back);
    for kind in [TrackKind::Video, TrackKind::Audio] {
        assert_eq!(structure(&back.project, q, kind), structure(&p, s, kind), "{kind:?}\n{xml}");
    }
    assert_eq!(back.project.sequence(q).unwrap().audio_tracks.len(), p.sequence(s).unwrap().audio_tracks.len(), "{xml}");
    assert_eq!(links(&back.project, q), links(&p, s), "{xml}");
    // every clip plays the channels it played, as loud and where it was: nothing is there twice
    assert_eq!(sound(&back.project, q), sound(&p, s), "{xml}");
    assert_eq!(sound(&p, s)[0][1], (vec![], -6000, 30_000), "the second take has a level and a balance to keep");
    // and the document it then writes has the same pairs
    let again = parse(&premiere(&back.project, q)).descendants().filter(|n| half(*n).is_some()).count();
    assert_eq!(again, 4, "{xml}");
}

/// An audio transition between two stereo clips is on both halves of the track, and comes back
/// once; filters are on both clip items of a pair.
#[test]
fn transitions_and_levels_of_a_stereo_clip_are_on_both_halves() {
    let mut p = Project::new("P");
    let music = media(&mut p, "/m/music.wav", false, true, RATE);
    let voice = media(&mut p, "/m/voice.wav", false, true, RATE);
    mono(&mut p, voice);
    let s = sequence(&mut p, "cut", RATE, false);
    let a = clip(&mut p, s, TrackKind::Audio, 0, music, 0..48, 24);
    let b = clip(&mut p, s, TrackKind::Audio, 0, music, 48..96, 200);
    let c = clip(&mut p, s, TrackKind::Audio, 0, voice, 96..144, 24);
    clip_mut(&mut p, s, a).effect_mut("volume").unwrap().params.insert("level".into(), Param::new(ParamValue::Float(-6.0)));
    transition(&mut p, s, (TrackKind::Audio, 0), "constant_power", (None, Some(a)), 0..8, TransitionAlign::StartAtCut);
    transition(&mut p, s, (TrackKind::Audio, 0), "constant_power", (Some(a), Some(b)), 44..52, TransitionAlign::CenterAtCut);
    transition(&mut p, s, (TrackKind::Audio, 0), "constant_power", (Some(b), Some(c)), 92..100, TransitionAlign::CenterAtCut);

    let (bytes, report) = premiere_xml::export(&p, s, &ExportOptions::default()).unwrap();
    let xml = String::from_utf8(bytes).unwrap();
    let doc = parse(&xml);
    let audio = tracks(top(&doc), "audio");
    let transitions = |t: Node| {
        t.children().filter(|c| c.has_tag_name("transitionitem")).map(|c| (text(c, &["start"]).to_string(), text(c, &["end"]).to_string())).collect::<Vec<_>>()
    };
    assert_eq!(transitions(audio[0]).len(), 3, "{xml}");
    // the fade in and the one between the stereo clips; the one into the mono clip has no second side there
    assert_eq!(transitions(audio[1]), transitions(audio[0])[..2], "{xml}");
    assert!(report.mentions("transition"), "the one-sided transition is said: {report}");
    let levels = |t: Node| {
        clips(t).into_iter().map(|c| c.descendants().filter(|n| n.has_tag_name("effectid") && n.text() == Some("audiolevels")).count()).collect::<Vec<_>>()
    };
    assert_eq!((levels(audio[0]), levels(audio[1])), (vec![1, 0, 0], vec![1, 0]), "{xml}");

    let back = read(&xml);
    let q = only_seq(&back);
    assert_eq!(structure(&back.project, q, TrackKind::Audio), structure(&p, s, TrackKind::Audio), "{xml}");
    assert_eq!(sound(&back.project, q), sound(&p, s), "{xml}");
}

/// A sequence nested in the one exported has its own stereo clips as pairs too, and both come back.
#[test]
fn a_nested_sequence_has_its_stereo_clips_as_pairs() {
    let mut p = Project::new("P");
    let take = media(&mut p, "/m/take.mov", true, true, RATE);
    let inner = sequence(&mut p, "scene", RATE, false);
    let v = clip(&mut p, inner, TrackKind::Video, 0, take, 0..48, 0);
    let a = clip(&mut p, inner, TrackKind::Audio, 0, take, 0..48, 0);
    link(&mut p, inner, &[v, a]);
    let s = sequence(&mut p, "cut", RATE, false);
    let nv = clip(&mut p, s, TrackKind::Video, 0, inner, 0..48, 0);
    let na = clip(&mut p, s, TrackKind::Audio, 0, inner, 0..48, 0);
    link(&mut p, s, &[nv, na]);
    // the same file again in the outer sequence, after the nest
    clip(&mut p, s, TrackKind::Audio, 1, take, 48..96, 0);

    let xml = premiere(&p, s);
    let doc = parse(&xml);
    let nested = doc.descendants().find(|n| n.has_tag_name("sequence") && text(*n, &["name"]) == "scene" && child(*n, "media").is_some()).expect("the nest");
    for seq in [top(&doc), nested] {
        let paired: Vec<_> = tracks(seq, "audio").into_iter().filter(|t| half(*t).is_some()).map(|t| clips(t).len()).collect();
        assert_eq!(paired, [1, 1], "one stereo clip, on two tracks, in \"{}\"\n{xml}", text(seq, &["name"]));
        assert_links_resolve(&doc, seq, &xml);
    }
    // the nest's own sound is one clip item, as before
    assert_eq!(clips(tracks(top(&doc), "audio")[0]).len(), 1, "{xml}");

    let back = read(&xml);
    let from_plain = read(&plain(&p, s));
    let (q, plain_q) = (only_seq(&back), only_seq(&from_plain));
    let scene = |i: &Imported| i.project.sequences().find(|item| item.name == "scene").map(|item| item.id).expect("the nest");
    for (ours, theirs) in [(q, plain_q), (scene(&back), scene(&from_plain))] {
        for kind in [TrackKind::Video, TrackKind::Audio] {
            assert_eq!(structure(&back.project, ours, kind), structure(&from_plain.project, theirs, kind), "{kind:?}\n{xml}");
        }
        assert_eq!(links(&back.project, ours), links(&from_plain.project, theirs), "{xml}");
        assert_eq!(sound(&back.project, ours), sound(&from_plain.project, theirs), "{xml}");
    }
    assert_eq!(structure(&back.project, scene(&back), TrackKind::Audio), structure(&p, inner, TrackKind::Audio), "{xml}");
}

/// One half (`n` = 1, 2) of a stereo track as a hand-written document has it: a clip item of
/// `file-1` on source channel `n`, linked to `other` (to nothing when that is empty) with the
/// `groupindex` Premiere Pro's own files carry, and `extra` among its elements.
fn stereo_half(n: usize, id: &str, other: &str, extra: &str) -> String {
    let rate = "<rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>";
    let file = if n == 1 {
        format!(
            "<file id=\"file-1\"><name>sfx.wav</name><pathurl>file://localhost/media/sfx.wav</pathurl>{rate}<duration>480</duration><media><audio><channelcount>2</channelcount></audio></media></file>"
        )
    } else {
        "<file id=\"file-1\"/>".to_string()
    };
    let link = |to: &str, track: usize| {
        format!(
            "<link><linkclipref>{to}</linkclipref><mediatype>audio</mediatype><trackindex>{track}</trackindex><clipindex>1</clipindex><groupindex>1</groupindex></link>"
        )
    };
    let links = match (other.is_empty(), n) {
        (true, _) => String::new(),
        (false, 1) => link(id, 1) + &link(other, 2),
        (false, _) => link(other, 1) + &link(id, 2),
    };
    format!(
        r#"<track currentExplodedTrackIndex="{}" totalExplodedTrackCount="2" premiereTrackType="Stereo"><clipitem id="{id}" premiereChannelType="stereo"><name>sfx</name>{rate}<start>0</start><end>48</end><in>0</in><out>48</out>
    {file}<sourcetrack><mediatype>audio</mediatype><trackindex>{n}</trackindex></sourcetrack>{extra}{links}
  </clipitem><enabled>TRUE</enabled><locked>FALSE</locked><outputchannelindex>{n}</outputchannelindex></track>"#,
        n - 1
    )
}

/// A sequence whose audio is the two halves of one stereo track, each with `extra` in its clip item.
fn halves_doc(doctype: &str, linked: bool, extra: [&str; 2]) -> String {
    let other = |id| if linked { id } else { "" };
    let (first, second) = (stereo_half(1, "clipitem-1", other("clipitem-2"), extra[0]), stereo_half(2, "clipitem-2", other("clipitem-1"), extra[1]));
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml{doctype}>\n<xmeml version=\"4\"><sequence id=\"sequence-1\"><name>S</name><duration>48</duration><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>\n  <media><audio>\n  {first}\n  {second}\n  </audio></media>\n</sequence></xmeml>"
    )
}

/// A pair as Premiere Pro writes one (`groupindex` and all), next to halves that only look like
/// one: clip items that are not linked to each other, or differ in more than the channel, stay
/// the two one-channel clips the reader has always made of them.
#[test]
fn only_linked_twins_are_read_as_one_clip() {
    let clips = |xml: String| {
        let imported = read(&xml);
        let q = only_seq(&imported);
        let per_track: Vec<usize> = imported.project.sequence(q).unwrap().audio_tracks.iter().map(|t| t.items.len()).collect();
        (per_track, sound(&imported.project, q).into_iter().flatten().map(|c| (c.0, c.2)).collect::<Vec<_>>())
    };
    let two = (vec![1, 1], vec![(vec![0], -100_000), (vec![1], 100_000)]);
    assert_eq!(clips(halves_doc("", true, ["", ""])), (vec![1], vec![(vec![], 0)]));
    assert_eq!(clips(halves_doc("", false, ["", ""])), two, "not linked to each other");
    assert_eq!(clips(halves_doc("", true, ["", "<enabled>FALSE</enabled>"])), two, "one half differs");
}

/// One half (`n` = 1, 2) of a stereo track with four 48-frame clips of `file-1` joined by centred
/// 8-frame transitions, as Premiere Pro writes one: a clip edge under a transition is -1, and
/// `in` and `out` reach to the transition's ends. Clip `k` shows the file from frame `100 k + 10`.
fn joined_half(n: usize) -> String {
    let rate = "<rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate>";
    let link = |k: usize, half: usize| {
        format!(
            "<link><linkclipref>clipitem-{half}{k}</linkclipref><mediatype>audio</mediatype><trackindex>{half}</trackindex><clipindex>{}</clipindex></link>",
            k + 1
        )
    };
    let mut items = String::new();
    for k in 0..4 {
        let (first, last, shown) = (k == 0, k == 3, 100 * k + 10);
        let (start, src_in) = if first { (0, shown) } else { (-1, shown - 4) };
        let (end, src_out) = if last { (192, shown + 48) } else { (-1, shown + 52) };
        let file = if first && n == 1 {
            format!(
                "<file id=\"file-1\"><name>sfx.wav</name><pathurl>file://localhost/media/sfx.wav</pathurl>{rate}<duration>4800</duration><media><audio><channelcount>2</channelcount></audio></media></file>"
            )
        } else {
            "<file id=\"file-1\"/>".to_string()
        };
        items += &format!(
            "<clipitem id=\"clipitem-{n}{k}\" premiereChannelType=\"stereo\"><name>sfx</name>{rate}<start>{start}</start><end>{end}</end><in>{src_in}</in><out>{src_out}</out>{file}<sourcetrack><mediatype>audio</mediatype><trackindex>{n}</trackindex></sourcetrack>{}{}</clipitem>",
            link(k, 1),
            link(k, 2)
        );
        if !last {
            let cut = 48 * (k + 1);
            items += &format!(
                "<transitionitem>{rate}<start>{}</start><end>{}</end><alignment>center</alignment><effect><name>Cross Fade (+3dB)</name><effecttype>transition</effecttype><mediatype>audio</mediatype></effect></transitionitem>",
                cut - 4,
                cut + 4
            );
        }
    }
    format!(
        "<track currentExplodedTrackIndex=\"{}\" totalExplodedTrackCount=\"2\" premiereTrackType=\"Stereo\">{items}<outputchannelindex>{n}</outputchannelindex></track>",
        n - 1
    )
}

/// The clips of a stereo track that transitions join are read as one clip each too, although the
/// document says -1 to -1 for every clip between two transitions, and each starts on its own frame.
#[test]
fn stereo_clips_between_two_transitions_are_read_as_one_clip_each() {
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n<xmeml version=\"4\"><sequence id=\"sequence-1\"><name>S</name><duration>192</duration><rate><timebase>24</timebase><ntsc>FALSE</ntsc></rate><media><audio>{}{}</audio></media></sequence></xmeml>",
        joined_half(1),
        joined_half(2)
    );
    let back = read(&xml);
    let q = only_seq(&back);
    let tracks = structure(&back.project, q, TrackKind::Audio);
    let [track] = &tracks[..] else { panic!("one stereo track: {tracks:?}") };
    let at = |frame: i64| RATE.tick_of(frame);
    let clips: Vec<_> = track.clips.iter().map(|c| (c.start, c.dur, c.src, c.speed.as_str())).collect();
    assert_eq!(clips, [0, 1, 2, 3].map(|k| (at(48 * k), at(48), at(100 * k + 10), "1.000")));
    assert_eq!(track.transitions.iter().map(|t| (t.from, t.to)).collect::<Vec<_>>(), [0, 1, 2].map(|k| (Some(k), Some(k + 1))));
    assert_eq!(sound(&back.project, q).concat(), vec![(vec![], 0, 0); 4], "both channels, in the middle");
}

/// Pairs are looked for before the reader has seen the document. What the reader refuses is still
/// refused, by the reader: a document cut short, one that declares entities, and one that nests
/// deeper than the reader follows (here inside both halves, where the two are compared).
#[test]
fn a_document_the_reader_refuses_is_refused_as_before() {
    let whole = halves_doc("", true, ["", ""]);
    let cut_short = whole[..whole.len() - 30].to_string();
    let entities = halves_doc(" [<!ENTITY a \"aaaa\">]", true, ["", ""]);
    let deep = format!("<comments>{}{}</comments>", "<a>".repeat(20_000), "</a>".repeat(20_000));
    let nested = halves_doc("", true, [&deep, &deep]);
    for (what, doc) in [("cut short", cut_short), ("entities", entities), ("nested", nested)] {
        assert!(import(doc.as_bytes(), Format::Fcp7Xml, None).is_err(), "{what}");
    }
    assert!(import(whole.as_bytes(), Format::Fcp7Xml, None).is_ok());
}

// ---------------------------------------------------------------------------------------------
// Any timeline of stereo, mono and one-channel clips, linked or not, with fades and levels
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct G {
    track: usize,
    gap: i64,
    dur: i64,
    media: usize,
    src: i64,
    picture: bool,
    right_only: bool,
    fade: u8,
    quiet: bool,
}

fn gen_clip() -> impl Strategy<Value = G> {
    (0usize..3, 0i64..3, 20i64..150, 0usize..3, 0i64..2000, any::<bool>(), prop::bool::weighted(0.2), 0u8..4, any::<bool>()).prop_map(
        |(track, gap, dur, media, src, picture, right_only, fade, quiet)| G { track, gap: gap * 6, dur, media, src, picture, right_only, fade, quiet },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    /// Whatever the tracks hold, every link of the document written for Premiere Pro names its
    /// clip item, and the document reads back as the plain one does, each clip playing the
    /// channels it played, as loud as it was.
    #[test]
    fn any_timeline_reads_back_as_it_was(placed in prop::collection::vec(gen_clip(), 1..16)) {
        let mut p = Project::new("P");
        let ms = [media(&mut p, "/x/one.mov", true, true, RATE), media(&mut p, "/x/two.mov", true, true, RATE), media(&mut p, "/x/voice.mov", true, true, RATE)];
        mono(&mut p, ms[2]);
        let s = sequence(&mut p, "S", RATE, false);
        let mut ends = [0i64; 3];
        let mut prev: [Option<ClipId>; 3] = [None; 3];
        for g in &placed {
            let t = ends[g.track] + g.gap;
            let a = clip(&mut p, s, TrackKind::Audio, g.track, ms[g.media], t..t + g.dur, g.src);
            if g.picture {
                let v = clip(&mut p, s, TrackKind::Video, g.track, ms[g.media], t..t + g.dur, g.src);
                link(&mut p, s, &[v, a]);
            }
            let it = clip_mut(&mut p, s, a);
            if g.right_only && g.media != 2 {
                it.source_channels = vec![1];
            }
            if g.quiet {
                it.effect_mut("volume").unwrap().params.insert("level".into(), Param::new(ParamValue::Float(-6.0)));
            }
            let adjacent = g.gap == 0 && prev[g.track].is_some();
            match g.fade {
                0 if adjacent => transition(&mut p, s, (TrackKind::Audio, g.track), "constant_power", (prev[g.track], Some(a)), t - 4..t + 4, TransitionAlign::CenterAtCut),
                1 if !adjacent => transition(&mut p, s, (TrackKind::Audio, g.track), "constant_power", (None, Some(a)), t..t + 8, TransitionAlign::StartAtCut),
                _ => {}
            }
            ends[g.track] = t + g.dur;
            prev[g.track] = Some(a);
        }
        let xml = premiere(&p, s);
        let doc = parse(&xml);
        assert_links_resolve(&doc, top(&doc), &xml);
        let stereo = p.sequence(s).unwrap().audio_tracks.iter().flat_map(|t| &t.items).filter(|c| c.source_channels.is_empty() && c.item != ms[2]).count();
        let second_halves: usize = tracks(top(&doc), "audio").into_iter().filter(|t| half(*t).is_some_and(|h| h.0 == 1)).map(|t| clips(t).len()).sum();
        prop_assert_eq!(second_halves, stereo, "one more clip item for each stereo clip\n{}", xml);

        let (back, from_plain) = (read(&xml), read(&plain(&p, s)));
        let (q, plain_q) = (only_seq(&back), only_seq(&from_plain));
        for kind in [TrackKind::Video, TrackKind::Audio] {
            prop_assert_eq!(structure(&back.project, q, kind), structure(&from_plain.project, plain_q, kind), "{:?}\n{}", kind, xml);
        }
        prop_assert_eq!(links(&back.project, q), links(&from_plain.project, plain_q), "{}", xml);
        prop_assert_eq!(sound(&back.project, q), sound(&p, s), "{}", xml);
    }
}
