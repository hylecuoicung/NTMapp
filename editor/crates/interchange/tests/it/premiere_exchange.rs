//! NTMapp: what a cut keeps on its way to Premiere Pro and back. The hand-written documents here have
//! the elements and numbers of files Premiere Pro wrote, as public samples and reports show them
//! (storytold/filmcraft#1562, #2429, #5501, #6729); none of ours was opened in Premiere Pro.

use crate::support::*;

use filmcraft_interchange::{ExportOptions, Format, Imported, Report, export, import, place_channels, premiere_xml};
use filmcraft_project::{Caption, CaptionFormat, CaptionTrack, ClipId, ItemId, Keyframe, Param, ParamValue, Project, TrackId, TrackItem, TrackKind};
use filmcraft_time::{FrameRate, Tick};
use roxmltree::{Document, Node};

const RATE: FrameRate = FrameRate::FPS_30;

fn premiere(p: &Project, s: ItemId) -> (String, Report) {
    let (bytes, report) = premiere_xml::export(p, s, &ExportOptions::default()).expect("export");
    (String::from_utf8(bytes).unwrap(), report)
}

fn read(xml: &str) -> Imported {
    import(xml.as_bytes(), Format::Fcp7Xml, None).unwrap_or_else(|e| panic!("{e}\n{xml}")).0
}

fn parse(xml: &str) -> Document<'_> {
    Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).unwrap_or_else(|e| panic!("{e}\n{xml}"))
}

fn text<'a>(n: Node<'a, '_>, path: &[&str]) -> &'a str {
    path.iter().try_fold(n, |n, name| n.children().find(|c| c.has_tag_name(*name))).and_then(|n| n.text()).map_or("", str::trim)
}

/// The clip items of the top sequence's tracks of `kind` (`video`, `audio`), track by track.
fn items<'a, 'i>(doc: &'a Document<'i>, kind: &str) -> Vec<Vec<Node<'a, 'i>>> {
    let top = doc.root_element().children().find(|n| n.has_tag_name("sequence")).expect("a sequence");
    let media = top.children().find(|n| n.has_tag_name("media")).and_then(|m| m.children().find(|n| n.has_tag_name(kind))).expect("its media");
    let tracks = media.children().filter(|n| n.has_tag_name("track"));
    tracks.map(|t| t.children().filter(|n| n.has_tag_name("clipitem")).collect()).collect()
}

fn number(n: Node, tag: &str) -> i64 {
    text(n, &[tag]).parse().unwrap_or_else(|_| panic!("<{tag}> is no number"))
}

/// The parameter `id` of a filter of a clip item.
fn parameter<'a, 'i>(clip: Node<'a, 'i>, id: &str) -> Option<Node<'a, 'i>> {
    clip.descendants().find(|n| n.has_tag_name("parameter") && text(*n, &["parameterid"]) == id)
}

fn value(clip: Node, id: &str) -> f64 {
    parameter(clip, id).map_or("", |p| text(p, &["value"])).parse().unwrap_or_else(|_| panic!("no value of {id}"))
}

fn center(clip: Node) -> (f64, f64) {
    let p = parameter(clip, "center").expect("a Center");
    let at = |tag| text(p, &["value", tag]).parse::<f64>().unwrap();
    (at("horiz"), at("vert"))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-4
}

fn clip_mut(p: &mut Project, s: ItemId, clip: ClipId) -> &mut TrackItem {
    p.sequence_mut(s).unwrap().find_item_mut(clip).unwrap().1
}

fn track_clips(p: &Project, s: ItemId, kind: TrackKind) -> Vec<&TrackItem> {
    p.sequence(s).unwrap().tracks(kind).iter().flat_map(|t| &t.items).collect()
}

fn set(clip: &mut TrackItem, effect: &str, name: &str, value: ParamValue) {
    clip.effect_mut(effect).unwrap().params.insert(name.into(), Param::new(value));
}

fn get<'a>(clip: &'a TrackItem, effect: &str, name: &str) -> Option<&'a Param> {
    clip.effect(effect).and_then(|e| e.param(name))
}

fn float(clip: &TrackItem, effect: &str, name: &str) -> f64 {
    get(clip, effect, name).and_then(|p| p.value.as_f64()).unwrap_or(0.0)
}

fn position(clip: &TrackItem) -> (f64, f64) {
    get(clip, "motion", "position").and_then(|p| p.value.as_vec2()).map_or((f64::NAN, f64::NAN), |v| (v.x, v.y))
}

fn channels(p: &mut Project, item: ItemId, streams: &[u32]) {
    let info = &mut p.item_mut(item).unwrap().as_media_mut().unwrap().info;
    let one = info.audio_streams[0].clone();
    info.audio_streams = streams.iter().map(|n| filmcraft_media::AudioStreamInfo { channels: *n, ..one.clone() }).collect();
}

/// A take of 200 frames with picture and stereo sound.
fn short_take(p: &mut Project) -> ItemId {
    let take = media(p, "/m/take.mov", true, true, RATE);
    p.item_mut(take).unwrap().as_media_mut().unwrap().info.duration = f(RATE, 200);
    take
}

/// `item` with picture and sound, linked, on V1 and A1.
fn placed(p: &mut Project, s: ItemId, item: ItemId, frames: std::ops::Range<i64>, src: i64, change: impl Fn(&mut TrackItem)) {
    let v = clip(p, s, TrackKind::Video, 0, item, frames.clone(), src);
    let a = clip(p, s, TrackKind::Audio, 0, item, frames, src);
    link(p, s, &[v, a]);
    for id in [v, a] {
        change(clip_mut(p, s, id));
    }
}

/// Frames 60 to 90 of the take as they are, at half and at double speed, and backwards: `in` and
/// `out` count the frames of the clip as it plays, backwards from the end of the file (the numbers
/// Premiere Pro needs in storytold/filmcraft#6729), and the sound is retimed too.
#[test]
fn retimed_clips_count_their_own_frames_and_so_does_their_sound() {
    let mut p = Project::new("P");
    let take = short_take(&mut p);
    let s = sequence(&mut p, "cut", RATE, false);
    placed(&mut p, s, take, 0..30, 60, |_| {});
    placed(&mut p, s, take, 30..90, 60, |c| c.speed = 0.5);
    placed(&mut p, s, take, 90..105, 60, |c| c.speed = 2.0);
    placed(&mut p, s, take, 105..135, 60, |c| c.reverse = true);
    placed(&mut p, s, take, 135..195, 60, |c| {
        c.speed = 0.5;
        c.reverse = true;
    });

    let (xml, _) = premiere(&p, s);
    let doc = parse(&xml);
    let (video, audio) = (items(&doc, "video"), items(&doc, "audio"));
    for track in [&video[0], &audio[0], &audio[1]] {
        let spans: Vec<_> = track.iter().map(|c| (number(*c, "in"), number(*c, "out"))).collect();
        assert_eq!(spans, [(60, 90), (120, 180), (30, 45), (110, 140), (220, 280)], "{xml}");
        let speeds: Vec<_> =
            track.iter().map(|c| parameter(*c, "speed").map(|_| (value(*c, "speed"), text(parameter(*c, "reverse").unwrap(), &["value"])))).collect();
        assert_eq!(speeds, [None, Some((50.0, "FALSE")), Some((200.0, "FALSE")), Some((100.0, "TRUE")), Some((50.0, "TRUE"))], "{xml}");
    }
    let remaps = |c: &Node| {
        c.descendants()
            .filter(|n| n.has_tag_name("mediatype") && n.parent().is_some_and(|e| text(e, &["effectid"]) == "timeremap"))
            .filter_map(|n| n.text().map(str::to_string))
            .collect::<Vec<_>>()
    };
    assert_eq!((remaps(&video[0][1]), remaps(&audio[1][1])), (vec!["video".to_string()], vec!["audio".to_string()]), "{xml}");

    let back = read(&xml);
    let q = only_seq(&back);
    for kind in [TrackKind::Video, TrackKind::Audio] {
        assert_eq!(structure(&back.project, q, kind), structure(&p, s, kind), "{kind:?}\n{xml}");
    }
}

/// Keyframes of a retimed clip count with its `in`, and come back at the source times they had.
#[test]
fn keyframes_of_retimed_clips_stay_on_their_pictures() {
    let mut p = Project::new("P");
    let take = short_take(&mut p);
    let s = sequence(&mut p, "cut", RATE, false);
    let scale = |c: &mut TrackItem| {
        let mut param = Param::new(ParamValue::Float(100.0));
        param.keyframes = [(60, 100.0), (80, 120.0)].map(|(at, v)| Keyframe::new(f(RATE, at), ParamValue::Float(v))).to_vec();
        c.effect_mut("motion").unwrap().params.insert("scale".into(), param);
    };
    let slow = clip(&mut p, s, TrackKind::Video, 0, take, 0..60, 60);
    clip_mut(&mut p, s, slow).speed = 0.5;
    let back_to_front = clip(&mut p, s, TrackKind::Video, 0, take, 60..90, 60);
    clip_mut(&mut p, s, back_to_front).reverse = true;
    for id in [slow, back_to_front] {
        scale(clip_mut(&mut p, s, id));
    }
    let (xml, _) = premiere(&p, s);
    let doc = parse(&xml);
    let keys = |c: Node| {
        let keyframes = parameter(c, "scale").unwrap().children().filter(|k| k.has_tag_name("keyframe"));
        keyframes.map(|k| (number(k, "when"), text(k, &["value"]).to_string())).collect::<Vec<_>>()
    };
    let track = &items(&doc, "video")[0];
    assert_eq!(keys(track[0]), [(120, "100".to_string()), (160, "120".to_string())], "{xml}");
    assert_eq!(keys(track[1]), [(120, "120".to_string()), (140, "100".to_string())], "backwards, the later one plays first\n{xml}");
    let back = read(&xml);
    for clip in track_clips(&back.project, only_seq(&back), TrackKind::Video) {
        let keys: Vec<_> = get(clip, "motion", "scale").unwrap().keyframes.iter().map(|k| (RATE.frame_at(k.time + Tick(8)), k.value.as_f64())).collect();
        assert_eq!(keys, [(60, Some(100.0)), (80, Some(120.0))], "{xml}");
    }
}

const R30: &str = "<rate><timebase>30</timebase><ntsc>FALSE</ntsc></rate>";
const NESTED: &str = "<sequence id=\"sequence-2\"><name>scene</name><duration>60</duration><rate><timebase>30</timebase><ntsc>FALSE</ntsc></rate><media><video><format><samplecharacteristics><width>1280</width><height>720</height></samplecharacteristics></format><track/></video></media></sequence>";

/// The definition of `/m/take.mov`: 1920x1080, 400 frames, `channels` of sound.
fn file(channels: u32) -> String {
    format!(
        "<file id=\"file-1\"><name>take.mov</name><pathurl>file://localhost/m/take.mov</pathurl>{R30}<duration>400</duration><media><video><samplecharacteristics><width>1920</width><height>1080</height></samplecharacteristics></video><audio><samplecharacteristics><depth>16</depth><samplerate>48000</samplerate></samplecharacteristics><channelcount>{channels}</channelcount></audio></media></file>"
    )
}

/// A 1280x720 sequence with these tracks.
fn document(video: &str, audio: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE xmeml>\n<xmeml version=\"4\"><sequence id=\"sequence-1\"><name>S</name><duration>200</duration>{R30}<media><video><format><samplecharacteristics>{R30}<width>1280</width><height>720</height></samplecharacteristics></format>{video}</video><audio>{audio}</audio></media></sequence></xmeml>"
    )
}

/// The range of the source each picture clip of a document plays, in frames, with speed and direction.
fn played(xml: &str) -> Vec<(i64, i64, f64, bool)> {
    let back = read(xml);
    let clips = track_clips(&back.project, only_seq(&back), TrackKind::Video);
    clips.iter().map(|c| (RATE.frame_at(c.source_in + Tick(8)), RATE.frame_at(c.source_out() + Tick(8)), c.speed, c.reverse)).collect()
}

/// A Time Remap filter; `ours` is the form older versions of this app wrote.
fn time_remap(speed: &str, reverse: &str, ours: bool) -> String {
    let (author, range) = if ours { ("", "") } else { (" authoringApp=\"PremierePro\"", "<valuemin>-100000</valuemin><valuemax>100000</valuemax>") };
    format!(
        "<filter><effect><name>Time Remap</name><effectid>timeremap</effectid><effectcategory>motion</effectcategory><effecttype>motion</effecttype><mediatype>video</mediatype><parameter{author}><parameterid>variablespeed</parameterid><name>variablespeed</name><value>0</value></parameter><parameter{author}><parameterid>speed</parameterid><name>speed</name>{range}<value>{speed}</value></parameter><parameter{author}><parameterid>reverse</parameterid><name>reverse</name><value>{reverse}</value></parameter></effect></filter>"
    )
}

/// The same clips as Premiere Pro writes them and as this app did before: both show the part of the
/// file they were cut from.
#[test]
fn retimed_clips_of_premiere_and_of_our_older_files_show_their_part_of_the_file() {
    let frame = RATE.tick_of(1).0;
    let clip = |(start, end): (i64, i64), (from, to): (i64, i64), ticks: Option<(i64, i64)>, remap: &str, file: &str| {
        let ticks = ticks.map(|(a, b)| format!("<pproTicksIn>{}</pproTicksIn><pproTicksOut>{}</pproTicksOut>", a * frame, b * frame)).unwrap_or_default();
        format!(
            "<clipitem id=\"clipitem-{start}\"><name>take</name>{R30}<start>{start}</start><end>{end}</end><in>{from}</in><out>{to}</out>{ticks}{file}{remap}</clipitem>"
        )
    };
    let named = "<file id=\"file-1\"/>";
    let expected = [(200, 300, 2.0, false), (60, 90, 0.5, false), (60, 90, 1.0, true)];
    // Premiere Pro: `in` and `out` in frames of the clip as it plays, the ticks in source time
    let theirs = [
        clip((0, 50), (100, 150), Some((200, 300)), &time_remap("200", "FALSE", false), &file(2)),
        clip((50, 110), (120, 180), Some((60, 90)), &time_remap("50", "FALSE", false), named),
        clip((110, 140), (310, 340), None, &time_remap("100", "TRUE", false), named),
    ];
    assert_eq!(played(&document(&format!("<track>{}</track>", theirs.concat()), "")), expected);
    // Premiere Pro's older files count the ticks like `in` and `out` (a public sample has 1009 to 1103
    // in both, at 108.451 %); in a short clip the two counts are nearly the same length
    let older = clip((0, 20), (300, 320), Some((300, 320)), &time_remap("110", "FALSE", false), &file(2));
    assert_eq!(played(&document(&format!("<track>{older}</track>"), "")), [(330, 352, 1.1, false)]);
    // the same without ticks, as other applications write it
    let without = clip((0, 50), (100, 150), None, &time_remap("200", "FALSE", false), &file(2));
    assert_eq!(played(&document(&format!("<track>{without}</track>"), "")), expected[..1]);
    // this app until now: all of them in source frames
    let ours = [
        clip((0, 50), (200, 300), Some((200, 300)), &time_remap("200", "FALSE", true), &file(2)),
        clip((50, 110), (60, 90), Some((60, 90)), &time_remap("50", "FALSE", true), named),
        clip((110, 140), (60, 90), Some((60, 90)), &time_remap("100", "TRUE", true), named),
    ];
    assert_eq!(played(&document(&format!("<track>{}</track>", ours.concat()), "")), expected);
}

/// A Basic Motion filter with this Center.
fn motion(horiz: &str, vert: &str, author: &str) -> String {
    format!(
        "<filter><effect><name>Basic Motion</name><effectid>basic</effectid><effectcategory>motion</effectcategory><effecttype>motion</effecttype><mediatype>video</mediatype><parameter{author}><parameterid>scale</parameterid><name>Scale</name><value>100</value></parameter><parameter{author}><parameterid>center</parameterid><name>Center</name><value><horiz>{horiz}</horiz><vert>{vert}</vert></value></parameter><parameter{author}><parameterid>centerOffset</parameterid><name>Anchor Point</name><value><horiz>0</horiz><vert>0</vert></value></parameter></effect></filter>"
    )
}

const PREMIERE: &str = " authoringApp=\"PremierePro\"";

/// Position counts in the size of the footage: 85 pixels to the left are -85/1920 for a 1920 pixel
/// wide clip in a 1280 pixel wide sequence (storytold/filmcraft#5501), written and read.
#[test]
fn position_counts_in_the_size_of_the_footage() {
    let mut p = Project::new("P");
    let take = short_take(&mut p);
    let s = sequence(&mut p, "cut", RATE, false);
    let settings = &mut p.sequence_mut(s).unwrap().settings;
    (settings.width, settings.height) = (1280, 720);
    let v = clip(&mut p, s, TrackKind::Video, 0, take, 0..30, 0);
    set(clip_mut(&mut p, s, v), "motion", "position", ParamValue::Vec2(filmcraft_geom::Vec2::new(555.0, 387.0)));
    let (xml, _) = premiere(&p, s);
    let doc = parse(&xml);
    let (x, y) = center(items(&doc, "video")[0][0]);
    assert!(near(x, -85.0 / 1920.0) && near(y, 27.0 / 1080.0), "{x} {y}\n{xml}");

    let opened = |author: &str, x: &str| {
        let clip = format!(
            "<track><clipitem id=\"clipitem-1\"><name>take</name>{R30}<start>0</start><end>30</end><in>0</in><out>30</out>{}{}</clipitem></track>",
            file(2),
            motion(x, "0", author)
        );
        let back = read(&document(&clip, ""));
        position(track_clips(&back.project, only_seq(&back), TrackKind::Video)[0])
    };
    let back = read(&xml);
    let (x, y) = position(track_clips(&back.project, only_seq(&back), TrackKind::Video)[0]);
    assert!((x - 555.0).abs() < 0.01 && (y - 387.0).abs() < 0.01, "{x} {y}");
    let (x, _) = opened(PREMIERE, "-0.0442708");
    assert!((x - 555.0).abs() < 0.01, "{x}");
    // our older files, without the mark, counted in the size of the sequence
    let (x, _) = opened("", "-0.06640625");
    assert!((x - 555.0).abs() < 0.01, "{x}");
}

/// Scale to Frame Size becomes the scale it shows: 4K footage in HD is at 50 %.
#[test]
fn scale_to_frame_size_becomes_the_scale_it_comes_to() {
    let mut p = Project::new("P");
    let take = short_take(&mut p);
    let picture = p.item_mut(take).unwrap().as_media_mut().unwrap().info.video.as_mut().unwrap();
    (picture.width, picture.height) = (3840, 2160);
    let s = sequence(&mut p, "cut", RATE, false);
    let settings = &mut p.sequence_mut(s).unwrap().settings;
    (settings.width, settings.height) = (1920, 1080);
    let fitted = clip(&mut p, s, TrackKind::Video, 0, take, 0..30, 0);
    let closer = clip(&mut p, s, TrackKind::Video, 0, take, 30..60, 0);
    clip(&mut p, s, TrackKind::Video, 0, take, 60..90, 0);
    for id in [fitted, closer] {
        clip_mut(&mut p, s, id).scale_to_frame = true;
    }
    set(clip_mut(&mut p, s, closer), "motion", "scale", ParamValue::Float(150.0));
    let (xml, report) = premiere(&p, s);
    let doc = parse(&xml);
    let track = &items(&doc, "video")[0];
    assert!(near(value(track[0], "scale"), 50.0) && near(value(track[1], "scale"), 75.0), "{xml}");
    assert!(parameter(track[2], "scale").is_none(), "a clip at its own size has no filter\n{xml}");
    assert!(report.mentions("Scale to Frame Size"), "{report}");
}

/// A nested sequence plays its sound on both sides: two linked clip items that name it, as Premiere
/// Pro writes it, which are one clip again when read. Its picture is centred at -0.5, -0.5.
#[test]
fn a_nested_sequence_keeps_both_sides_and_its_place() {
    let mut p = Project::new("P");
    let take = short_take(&mut p);
    let scene = sequence(&mut p, "scene", RATE, false);
    placed(&mut p, scene, take, 0..60, 0, |_| {});
    let s = sequence(&mut p, "cut", RATE, false);
    placed(&mut p, s, scene, 0..60, 0, |_| {});
    let v = p.sequence(s).unwrap().video_tracks[0].items[0].id;
    set(clip_mut(&mut p, s, v), "motion", "scale", ParamValue::Float(50.0));

    let (xml, _) = premiere(&p, s);
    let doc = parse(&xml);
    let audio = items(&doc, "audio");
    assert_eq!((audio[0].len(), audio[1].len()), (1, 1), "{xml}");
    for half in [audio[0][0], audio[1][0]] {
        let nested = half.children().find(|n| n.has_tag_name("sequence")).expect("it names the sequence");
        assert_eq!(nested.attribute("id"), items(&doc, "video")[0][0].children().find(|n| n.has_tag_name("sequence")).unwrap().attribute("id"), "{xml}");
        assert!(half.children().all(|n| !n.has_tag_name("sourcetrack")), "{xml}");
    }
    assert_eq!(center(items(&doc, "video")[0][0]), (-0.5, -0.5), "{xml}");

    let back = read(&xml);
    let q = only_seq(&back);
    for kind in [TrackKind::Video, TrackKind::Audio] {
        assert_eq!(structure(&back.project, q, kind), structure(&p, s, kind), "{kind:?}\n{xml}");
    }
    assert_eq!(links(&back.project, q), links(&p, s), "{xml}");
    let (width, height) = (f64::from(p.sequence(s).unwrap().settings.width), f64::from(p.sequence(s).unwrap().settings.height));
    let (x, y) = position(track_clips(&back.project, q, TrackKind::Video)[0]);
    // a Position at its default is not set, or is the middle
    assert!(x.is_nan() || ((x - width / 2.0).abs() < 0.01 && (y - height / 2.0).abs() < 0.01), "{x} {y}\n{xml}");
}

/// One half of a stereo track as Premiere Pro writes it, with these clip items.
fn half_track(n: usize, clips: &str) -> String {
    format!(
        "<track currentExplodedTrackIndex=\"{}\" totalExplodedTrackCount=\"2\" premiereTrackType=\"Stereo\">{clips}<enabled>TRUE</enabled><locked>FALSE</locked><outputchannelindex>{n}</outputchannelindex></track>",
        n - 1
    )
}

/// The half `n` of the pair `a`, `b` on the frames from `start`, of `source` (a file or a sequence).
fn half(n: usize, (a, b): (&str, &str), start: i64, source: &str, channel: Option<u32>) -> String {
    let track = channel.map(|c| format!("<sourcetrack><mediatype>audio</mediatype><trackindex>{c}</trackindex></sourcetrack>")).unwrap_or_default();
    let link = |id: &str, track: usize| {
        format!(
            "<link><linkclipref>{id}</linkclipref><mediatype>audio</mediatype><trackindex>{track}</trackindex><clipindex>1</clipindex><groupindex>1</groupindex></link>"
        )
    };
    format!(
        "<clipitem id=\"{}\" premiereChannelType=\"stereo\"><name>c</name>{R30}<start>{start}</start><end>{}</end><in>0</in><out>60</out>{source}{track}{}{}</clipitem>",
        if n == 1 { a } else { b },
        start + 60,
        link(a, 1),
        link(b, 2)
    )
}

/// The sound of a nested sequence was there twice, 6 dB too loud, and the other clips of its track
/// stayed in halves.
#[test]
fn a_nested_sequence_of_premiere_has_its_sound_once() {
    let halves = |n| {
        let (nest, take) = if n == 1 { (NESTED.to_string(), file(2)) } else { ("<sequence id=\"sequence-2\"/>".into(), "<file id=\"file-1\"/>".into()) };
        half_track(n, &(half(n, ("a", "b"), 0, &nest, None) + &half(n, ("c", "d"), 60, &take, Some(n as u32))))
    };
    let back = read(&document("", &(halves(1) + &halves(2))));
    let clips = track_clips(&back.project, only_seq(&back), TrackKind::Audio);
    assert_eq!(clips.len(), 2, "{clips:#?}");
    assert!(clips.iter().all(|c| c.source_channels.is_empty()), "{clips:#?}");
}

/// Premiere Pro centres a nested sequence at -0.5, -0.5 (storytold/filmcraft#1562).
#[test]
fn a_nested_sequence_of_premiere_is_in_the_middle() {
    let clip = format!(
        "<track><clipitem id=\"clipitem-1\"><name>scene</name>{R30}<start>0</start><end>60</end><in>0</in><out>60</out>{NESTED}{}</clipitem></track>",
        motion("-0.5", "-0.5", PREMIERE)
    );
    let back = read(&document(&clip, ""));
    let (x, y) = position(track_clips(&back.project, only_seq(&back), TrackKind::Video)[0]);
    assert!(x.is_nan() || (x, y) == (640.0, 360.0), "{x} {y}");
}

/// A clip of a file with four channels plays two of them: they are the pair, there and back.
#[test]
fn a_clip_of_a_file_with_more_channels_is_a_pair_of_the_two_it_plays() {
    let mut p = Project::new("P");
    let take = short_take(&mut p);
    channels(&mut p, take, &[4]);
    let s = sequence(&mut p, "cut", RATE, false);
    clip(&mut p, s, TrackKind::Audio, 0, take, 0..30, 0);
    let second = clip(&mut p, s, TrackKind::Audio, 0, take, 30..60, 0);
    clip_mut(&mut p, s, second).source_channels = vec![2, 3];
    let (xml, _) = premiere(&p, s);
    let doc = parse(&xml);
    let played = |t: &Vec<Node>| t.iter().map(|c| text(*c, &["sourcetrack", "trackindex"]).to_string()).collect::<Vec<_>>();
    assert_eq!(items(&doc, "audio")[..2].iter().map(played).collect::<Vec<_>>(), [["1", "3"], ["2", "4"]], "{xml}");
    let back = read(&xml);
    let sides: Vec<_> = track_clips(&back.project, only_seq(&back), TrackKind::Audio).iter().map(|c| c.source_channels.clone()).collect();
    assert_eq!(sides, [[0, 1], [2, 3]], "{xml}");
}

/// The first pair of a 5.1 file is its left and right, not all six channels folded into two.
#[test]
fn a_pair_of_a_file_with_six_channels_plays_those_two() {
    let halves = |n| {
        let file = if n == 1 { file(6) } else { "<file id=\"file-1\"/>".into() };
        half_track(n, &half(n, ("a", "b"), 0, &file, Some(n as u32)))
    };
    let back = read(&document("", &(halves(1) + &halves(2))));
    let sides: Vec<_> = track_clips(&back.project, only_seq(&back), TrackKind::Audio).iter().map(|c| c.source_channels.clone()).collect();
    assert_eq!(sides, [[0, 1]]);

    let mut p = Project::new("P");
    let take = short_take(&mut p);
    channels(&mut p, take, &[6]);
    let s = sequence(&mut p, "cut", RATE, false);
    clip(&mut p, s, TrackKind::Audio, 0, take, 0..30, 0);
    let (_, report) = premiere(&p, s);
    assert!(report.mentions("six channels"), "{report}");
}

/// Two mono clips of one stereo file (an interview with a microphone on each channel) both play in the
/// middle.
#[test]
fn mono_clips_of_a_stereo_file_play_in_the_middle() {
    let mono = |n: u32, file: &str| {
        format!(
            "<track currentExplodedTrackIndex=\"0\" totalExplodedTrackCount=\"1\" premiereTrackType=\"Mono\"><clipitem id=\"m{n}\" premiereChannelType=\"mono\"><name>c</name>{R30}<start>0</start><end>60</end><in>0</in><out>60</out>{file}<sourcetrack><mediatype>audio</mediatype><trackindex>{n}</trackindex></sourcetrack></clipitem></track>"
        )
    };
    let back = read(&document("", &(mono(1, &file(2)) + &mono(2, "<file id=\"file-1\"/>"))));
    let clips = track_clips(&back.project, only_seq(&back), TrackKind::Audio);
    let sound: Vec<_> = clips.iter().map(|c| (c.source_channels.clone(), float(c, "panner", "balance"))).collect();
    assert_eq!(sound, [(vec![0], 0.0), (vec![1], 0.0)]);
}

/// Mute is the track's switch in the XML, and the track's volume is in its clips' levels. What the
/// format cannot say is reported.
#[test]
fn mute_and_volume_of_audio_tracks_go_with_the_cut() {
    let mut p = Project::new("P");
    let take = short_take(&mut p);
    let s = sequence(&mut p, "cut", RATE, false);
    for track in 0..3 {
        clip(&mut p, s, TrackKind::Audio, track, take, 0..30, 0);
    }
    let tracks = &mut p.sequence_mut(s).unwrap().audio_tracks;
    tracks[0].muted = true;
    tracks[1].volume_db = -20.0;
    tracks[2].pan = -50.0;
    for plain in [false, true] {
        let (xml, report) = if plain {
            let (bytes, report) = export(&p, s, Format::Fcp7Xml, &ExportOptions::default()).unwrap();
            (String::from_utf8(bytes).unwrap(), report)
        } else {
            premiere(&p, s)
        };
        assert!(report.mentions("pan"), "{report}");
        assert_eq!(xml.matches("FALSE</enabled>").count(), if plain { 1 } else { 2 }, "the muted track, both halves of it\n{xml}");
        let back = read(&xml);
        let q = back.project.sequence(only_seq(&back)).unwrap();
        assert_eq!(q.audio_tracks[..3].iter().map(|t| (t.muted, t.enabled)).collect::<Vec<_>>(), [(true, true), (false, true), (false, true)], "{xml}");
        let clip = &q.audio_tracks[1].items[0];
        assert!((float(clip, "volume", "level") + clip.gain_db + 20.0).abs() < 0.01, "{xml}");
    }
}

/// A camera that records each microphone as a stream of its own: the XML counts the channels through
/// all of them, and a clip plays its stream again once the file is open.
#[test]
fn a_clip_of_a_later_sound_stream_keeps_its_microphone() {
    let mut p = Project::new("P");
    let take = short_take(&mut p);
    channels(&mut p, take, &[1; 8]);
    let s = sequence(&mut p, "cut", RATE, false);
    for (track, stream) in [(0, 0), (1, 5)] {
        let a = clip(&mut p, s, TrackKind::Audio, track, take, 0..30, 0);
        clip_mut(&mut p, s, a).audio_stream = stream;
    }
    let (xml, _) = premiere(&p, s);
    let doc = parse(&xml);
    let played: Vec<_> = items(&doc, "audio").iter().flatten().map(|c| text(*c, &["sourcetrack", "trackindex"])).collect();
    assert_eq!(played, ["1", "6"], "{xml}");

    let mut back = read(&xml);
    let q = only_seq(&back);
    let file = track_clips(&back.project, q, TrackKind::Audio)[0].item;
    channels(&mut back.project, file, &[1; 8]);
    assert_eq!(place_channels(&mut back.project, file, |_| true), 0);
    let streams: Vec<_> = track_clips(&back.project, q, TrackKind::Audio).iter().map(|c| c.audio_stream).collect();
    assert_eq!(streams, [0, 5], "{xml}");
}

/// No format here has captions: every export says how many it leaves out.
#[test]
fn an_export_says_that_it_has_no_captions() {
    let mut p = Project::new("P");
    let take = short_take(&mut p);
    let s = sequence(&mut p, "cut", RATE, false);
    clip(&mut p, s, TrackKind::Video, 0, take, 0..30, 0);
    let mut track = CaptionTrack::new(TrackId(p.alloc_id()), "Subtitle".into(), CaptionFormat::Subtitle);
    let id = ClipId(p.alloc_id());
    track.captions.push(Caption {
        id,
        start: Tick::ZERO,
        duration: f(RATE, 30),
        text: "Xin chào".into(),
        speaker: None,
        cue_id: None,
        settings: String::new(),
    });
    p.sequence_mut(s).unwrap().caption_tracks.push(track);
    for format in Format::ALL {
        let (_, report) = export(&p, s, format, &ExportOptions::default()).unwrap();
        assert!(report.mentions("caption"), "{format:?}: {report}");
    }
    assert!(premiere(&p, s).1.mentions("caption"));
}
