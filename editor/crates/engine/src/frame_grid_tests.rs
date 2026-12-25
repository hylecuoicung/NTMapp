//! NTMapp: picture cuts lie on whole frames of their sequence, whichever command makes or moves them
//! ([`filmcraft_edit::grid`]).

use filmcraft_edit::grid::on_frame;
use filmcraft_media::DemoScene;
use filmcraft_project::{ClipId, ItemId};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, Tick};
use serde_json::{Value, json};

use crate::Session;
use crate::media_test_util::{make_movie_at, tmp_dir};

const RATES: [f64; 3] = [23.976, 25.0, 29.97];

/// A sequence at `fps` with one video and one audio track.
fn sequence(s: &mut Session, fps: f64) -> ItemId {
    let r = s.execute("file.newSequence", json!({"name": format!("{fps}"), "width": 64, "height": 36, "fps": fps, "video": 1, "audio": 1})).unwrap();
    ItemId(r["sequence"].as_u64().unwrap())
}

/// Bars and tone, picture and sound of ten seconds, whose media has no end.
fn bars(s: &mut Session) -> ItemId {
    ItemId(s.execute("file.newBarsAndTone", json!({"seconds": 10})).unwrap()["item"].as_u64().unwrap())
}

/// Places `item` with its sound: `len` frames at frame `at`, from two seconds into the media.
fn place(s: &mut Session, item: ItemId, at: i64, len: i64) {
    let len = s.sequence_rate().tick_of(len).0;
    s.execute("timeline.place", json!({"item": item.0, "frame": at, "sourceIn": 2 * TICKS_PER_SECOND, "duration": len})).unwrap();
}

/// Where the clips of the first video and the first audio track start and end, in frames.
fn frames(s: &Session) -> [Vec<(f64, f64)>; 2] {
    let q = s.active_sequence().unwrap();
    let frame = |t: Tick| (q.settings.frame_rate.as_f64() * t.0 as f64 / TICKS_PER_SECOND as f64 * 1000.0).round() / 1000.0;
    [&q.video_tracks[0], &q.audio_tracks[0]].map(|t| t.items.iter().map(|i| (frame(i.start), frame(i.end()))).collect())
}

fn picture(s: &Session, n: usize) -> ClipId {
    s.active_sequence().unwrap().video_tracks[0].items[n].id
}

/// What is wrong with the edges of the active sequence: a picture between frames, clips that overlap, or
/// linked sound that does not start and end with its picture.
fn faults(s: &Session) -> Vec<String> {
    let q = s.active_sequence().unwrap();
    let mut out: Vec<String> = q.check().err().into_iter().collect();
    for i in q.video_tracks.iter().flat_map(|t| &t.items) {
        if !on_frame(q.settings.frame_rate, i.start) || !on_frame(q.settings.frame_rate, i.end()) {
            out.push(format!("{:?} lies between frames", i.id));
        }
        let mut sound = q.audio_tracks.iter().flat_map(|t| &t.items).filter(|a| i.link.is_some() && a.link == i.link).peekable();
        if sound.peek().is_some() && !sound.any(|a| a.range() == i.range()) {
            out.push(format!("the sound of {:?} has other edges", i.id));
        }
    }
    for t in q.all_tracks() {
        if t.items.windows(2).any(|w| w[0].end() > w[1].start) {
            out.push(format!("{} overlaps", t.name));
        }
    }
    out
}

/// HE-3: 100 frames at 150 % are 66.667 frames long; every later clip then started between frames.
#[test]
fn a_speed_change_ends_on_a_frame_and_ripples_by_whole_ones() {
    for fps in RATES {
        for speed in [150.0, 137.0, 33.3, 98.08] {
            let mut s = Session::default();
            sequence(&mut s, fps);
            let item = bars(&mut s);
            place(&mut s, item, 0, 100);
            place(&mut s, item, 100, 100);
            let clip = picture(&s, 0);
            s.execute("clip.speedDuration", json!({"clips": [clip.0], "speed": speed, "ripple": true})).unwrap();
            let end = (100.0 * 100.0 / speed + 1e-6_f64).floor();
            let [v, a] = frames(&s);
            assert_eq!(v, [(0.0, end), (end, end + 100.0)], "{fps} fps at {speed} %");
            assert_eq!((v, faults(&s)), (a, vec![]), "{fps} fps at {speed} %");
            // the speed stays the one asked for
            assert_eq!(s.active_sequence().unwrap().find_item(clip).unwrap().1.speed, speed / 100.0);
        }
    }
}

/// HE-4: the media of a 29.97 fps file ends between the frames of a 25 fps sequence, and the other way round.
#[test]
fn a_trim_to_the_end_of_the_file_stops_on_the_last_frame() {
    let dir = tmp_dir("frame-grid-media");
    for (name, rate, len, fps) in [("a.mov", FrameRate::FPS_29_97, 100, 25.0), ("b.mov", FrameRate::FPS_25, 100, 29.97)] {
        let file = dir.join(name);
        make_movie_at(&file, DemoScene::Aurora, 64, 36, rate, len, 0);
        let mut s = Session::default();
        sequence(&mut s, fps);
        let r = s.execute("file.import", json!({"paths": [file.to_string_lossy()]})).unwrap();
        let item = ItemId(r["items"][0].as_u64().unwrap());
        let last = (rate.tick_of(len).0 as f64 / TICKS_PER_SECOND as f64 * s.sequence_rate().as_f64()).floor();
        let second = bars(&mut s);
        for n in [0, 50] {
            let source = if n == 0 { item } else { second };
            let len = s.sequence_rate().tick_of(50).0;
            s.execute("timeline.place", json!({"item": source.0, "frame": n, "sourceIn": 0, "duration": len})).unwrap();
        }
        let clip = picture(&s, 0);
        let start = s.project.clone();

        s.execute("timeline.trim", json!({"clip": clip.0, "edge": "out", "mode": "ripple", "deltaFrames": 500})).unwrap();
        assert_eq!(frames(&s)[0], [(0.0, last), (last, last + 50.0)], "ripple trim, {name}");
        assert_eq!(faults(&s), Vec::<String>::new(), "ripple trim, {name}");

        // Extend Edit rolls the cut, and with nothing after the clip it trims its end
        s.project = start.clone();
        s.execute("playhead.set", json!({"frame": 97})).unwrap();
        s.execute("trim.extendPreviousEdit", json!({})).unwrap();
        assert_eq!(faults(&s), Vec::<String>::new(), "extend, {name}");
        let (_, end) = frames(&s)[0][0];
        assert_eq!(end, last.min(97.0), "extend, {name}");

        // sliding the clip after it to the right uses up the same media
        s.project = start;
        place(&mut s, second, 100, 50);
        let middle = picture(&s, 1);
        s.execute("timeline.slide", json!({"clip": middle.0, "deltaFrames": 45})).unwrap();
        assert_eq!(faults(&s), Vec::<String>::new(), "slide, {name}");
        assert_eq!(frames(&s)[0][0], (0.0, last.min(95.0)), "slide, {name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Three clips that touch: 33, 41 and 27 frames.
fn three_clips(s: &mut Session, fps: f64) -> ItemId {
    let seq = sequence(s, fps);
    let item = bars(s);
    for (at, len) in [(0, 33), (33, 41), (74, 27)] {
        place(s, item, at, len);
    }
    seq
}

/// HE-5: 25 fps clips pasted into 29.97 were cut at frames 49.56, 98.711 and 131.079.
#[test]
fn a_paste_from_another_frame_rate_lies_on_frames() {
    let mut s = Session::default();
    three_clips(&mut s, 25.0);
    s.execute("edit.selectAll", json!({})).unwrap();
    s.execute("edit.copy", json!({})).unwrap();
    for (fps, edges) in [(29.97, [10.0, 50.0, 99.0, 131.0]), (23.976, [10.0, 42.0, 81.0, 107.0])] {
        for paste in ["edit.paste", "edit.pasteInsert"] {
            sequence(&mut s, fps);
            s.execute("playhead.set", json!({"frame": 10})).unwrap();
            s.execute(paste, json!({})).unwrap();
            let clips: Vec<_> = edges.windows(2).map(|w| (w[0], w[1])).collect();
            assert_eq!(frames(&s), [clips.clone(), clips], "{paste} at {fps}");
            assert_eq!(faults(&s), Vec::<String>::new(), "{paste} at {fps}");
        }
    }
}

/// A clip shorter than a frame of the new rate gets a whole frame: nothing is lost, nothing overlaps.
#[test]
fn a_paste_into_a_slower_sequence_keeps_single_frames() {
    let mut s = Session::default();
    sequence(&mut s, 60.0);
    let item = bars(&mut s);
    for at in 0..5 {
        place(&mut s, item, at, 1);
    }
    s.execute("edit.selectAll", json!({})).unwrap();
    s.execute("edit.copy", json!({})).unwrap();
    sequence(&mut s, 25.0);
    s.execute("edit.paste", json!({})).unwrap();
    let whole: Vec<_> = (0..5).map(|n| (f64::from(n), f64::from(n + 1))).collect();
    assert_eq!(frames(&s), [whole.clone(), whole]);
    assert_eq!(faults(&s), Vec::<String>::new());
}

/// HE-5: another Timebase left every clip and marker between the new frames.
#[test]
fn a_new_timebase_puts_cuts_and_markers_on_its_frames() {
    let mut s = Session::default();
    three_clips(&mut s, 25.0);
    s.execute("markers.add", json!({"frame": 41})).unwrap();
    let before = s.project.clone();
    s.execute("sequence.settings", json!({"fps": 29.97})).unwrap();
    let clips = vec![(0.0, 40.0), (40.0, 89.0), (89.0, 121.0)];
    assert_eq!(frames(&s), [clips.clone(), clips]);
    assert_eq!(faults(&s), Vec::<String>::new());
    let q = s.active_sequence().unwrap();
    assert_eq!(q.markers[0].start, q.settings.frame_rate.tick_of(49));
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(s.project, before, "one Undo restores the rate and every edge");
}

/// HE-6: a time in seconds or ticks may lie between frames; the cut goes to the nearest one.
#[test]
fn commands_given_seconds_cut_on_frames() {
    let mut s = Session::default();
    sequence(&mut s, 25.0);
    let item = bars(&mut s);
    place(&mut s, item, 0, 250);
    s.execute("timeline.razor", json!({"seconds": 3.49})).unwrap();
    assert_eq!(frames(&s)[0], [(0.0, 87.0), (87.0, 250.0)]);
    s.execute("sequence.addEditAllTracks", json!({"seconds": 5.01})).unwrap();
    assert_eq!(frames(&s)[0].last(), Some(&(125.0, 250.0)));
    s.execute("markers.markIn", json!({"seconds": 1.01})).unwrap();
    s.execute("markers.markOut", json!({"seconds": 1.99})).unwrap();
    s.execute("sequence.extract", json!({})).unwrap();
    assert_eq!(faults(&s), Vec::<String>::new(), "extract");
    let (last, track) = (picture(&s, 0), s.active_sequence().unwrap().video_tracks[0].id);
    s.execute("timeline.move", json!({"moves": [{"clip": last.0, "track": track.0, "time": {"seconds": 20.013}}]})).unwrap();
    assert_eq!(faults(&s), Vec::<String>::new(), "move");
    s.execute("markers.add", json!({"seconds": 2.013})).unwrap();
    assert_eq!(s.active_sequence().unwrap().markers[0].start, s.sequence_rate().tick_of(50));
}

/// Sound on its own is cut finer than a frame where a command offers it.
#[test]
fn sound_alone_keeps_finer_times() {
    let mut s = Session::default();
    sequence(&mut s, 25.0);
    let item = bars(&mut s);
    place(&mut s, item, 0, 100);
    let sound = s.active_sequence().unwrap().audio_tracks[0].items[0].clone();
    let finer = Tick(TICKS_PER_SECOND / 48_000 * 100);
    s.execute("timeline.trim", json!({"clip": sound.id.0, "edge": "out", "mode": "regular", "delta": -finer.0, "linked": false})).unwrap();
    let after = s.active_sequence().unwrap().audio_tracks[0].items[0].clone();
    assert_eq!(after.end(), sound.end() - finer);
    // with its picture it goes by whole frames
    s.execute("edit.undo", json!({})).unwrap();
    s.execute("timeline.trim", json!({"clip": sound.id.0, "edge": "out", "mode": "regular", "delta": -finer.0, "linked": true})).unwrap();
    assert_eq!(frames(&s), [vec![(0.0, 100.0)], vec![(0.0, 100.0)]]);
}

/// Clips that an older project left touching between two frames: a nest of one stays on its track with its
/// sound, and the next clip keeps its length.
#[test]
fn a_nest_between_frames_keeps_its_place_and_sound() {
    let mut s = Session::default();
    let seq = sequence(&mut s, 25.0);
    let item = bars(&mut s);
    place(&mut s, item, 0, 50);
    place(&mut s, item, 50, 50);
    let half = Tick(s.sequence_rate().frame_duration().0 / 2);
    let q = std::sync::Arc::make_mut(&mut s.project).sequence_mut(seq).unwrap();
    for t in q.all_tracks_mut() {
        t.items[0].duration += half;
        t.items[1].start += half;
    }
    let first = picture(&s, 0);
    s.execute("timeline.select", json!({"clips": [first.0]})).unwrap();
    s.execute("clip.nest", json!({"name": "Nest"})).unwrap();
    let clips = vec![(0.0, 50.5), (50.5, 100.5)];
    assert_eq!(frames(&s), [clips.clone(), clips]);
    let q = s.active_sequence().unwrap();
    assert_eq!(q.video_tracks.len(), 1, "no track was added");
    assert_ne!(q.video_tracks[0].items[0].item, item, "the nest took the place of the clip");
    assert_eq!(q.video_tracks[0].items[0].link, q.audio_tracks[0].items[0].link);
}

/// A small random source, the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn between(&mut self, a: i64, b: i64) -> i64 {
        a + self.below((b - a) as u64) as i64
    }
    fn flip(&mut self) -> bool {
        self.below(2) == 1
    }
}

/// One random edit of what is on the timeline: its command and parameters.
fn random_edit(s: &Session, dice: &mut Dice, item: ItemId) -> (&'static str, Value) {
    let q = s.active_sequence().unwrap();
    let clips: Vec<ClipId> = q.video_tracks[0].items.iter().map(|i| i.id).collect();
    let length = q.duration().0.max(TICKS_PER_SECOND);
    // up to two seconds either way, on no frame
    let delta = dice.between(-2 * TICKS_PER_SECOND, 2 * TICKS_PER_SECOND);
    let seconds = dice.between(0, length) as f64 / TICKS_PER_SECOND as f64;
    let edge = if dice.flip() { "in" } else { "out" };
    let place =
        json!({"item": item.0, "seconds": seconds, "sourceIn": 2 * TICKS_PER_SECOND, "duration": dice.between(TICKS_PER_SECOND / 2, 4 * TICKS_PER_SECOND)});
    if clips.is_empty() {
        return ("timeline.place", place);
    }
    let at = dice.below(clips.len() as u64) as usize;
    let clip = clips[at].0;
    match dice.below(16) {
        0 | 1 => (
            "clip.speedDuration",
            json!({"clips": [clip], "speed": dice.between(3000, 26000) as f64 / 100.0, "ripple": dice.flip(), "reverse": dice.below(5) == 0}),
        ),
        2 | 3 => ("timeline.trim", json!({"clip": clip, "edge": edge, "mode": if dice.flip() { "ripple" } else { "regular" }, "delta": delta})),
        4 => ("edit.rippleDelete", json!({"clips": [clip]})),
        5 | 6 => ("timeline.razor", json!({"seconds": seconds})),
        7 => ("edit.paste", json!({})),
        8 => ("edit.pasteInsert", json!({})),
        9 => ("timeline.move", json!({"moves": [{"clip": clip, "track": q.video_tracks[0].id.0, "time": {"seconds": seconds}}], "insert": dice.flip()})),
        10 => ("timeline.slide", json!({"clip": clip, "delta": delta})),
        11 => ("timeline.rateStretch", json!({"clip": clip, "edge": edge, "delta": delta})),
        12 => ("timeline.roll", json!({"left": clip, "right": clips.get(at + 1).map_or(clip, |c| c.0), "delta": delta})),
        13 => (if dice.flip() { "trim.extendPreviousEdit" } else { "trim.extendNextEdit" }, json!({})),
        14 => (if dice.flip() { "sequence.extract" } else { "sequence.lift" }, json!({})),
        _ => ("timeline.place", place),
    }
}

/// Many random edits at each frame rate, with clips of all three rates on the clipboard: every picture stays on
/// frames, nothing overlaps and linked sound keeps the edges of its picture.
#[test]
fn random_edits_keep_every_picture_on_frames() {
    let mut wrong = Vec::new();
    for (n, fps) in RATES.into_iter().enumerate() {
        for seed in 1..=12_u64 {
            let mut s = Session::default();
            let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ n as u64);
            // the clipboard comes from a sequence of another rate, or of this one
            three_clips(&mut s, RATES[dice.below(3) as usize]);
            s.execute("edit.selectAll", json!({})).unwrap();
            s.execute("edit.copy", json!({})).unwrap();
            three_clips(&mut s, fps);
            let item = bars(&mut s);
            let mut done = Vec::new();
            let mut changed = 0;
            for _ in 0..40 {
                let end = s.active_sequence().unwrap().duration();
                s.execute("playhead.set", json!({"time": dice.between(0, end.0.max(1))})).unwrap();
                let (a, b) = (dice.between(0, end.0.max(1)), dice.between(0, end.0.max(1)));
                s.execute("markers.markIn", json!({"time": a.min(b)})).unwrap();
                s.execute("markers.markOut", json!({"time": a.max(b)})).unwrap();
                let (command, p) = random_edit(&s, &mut dice, item);
                let before = s.project.clone();
                // an edit may have nothing to do there and say so
                let answer = s.execute(command, p.clone());
                changed += usize::from(s.project != before);
                done.push(format!("{command} {p} -> {answer:?}"));
                let faults = faults(&s);
                if !faults.is_empty() {
                    let last = done.split_off(done.len().saturating_sub(3)).join("\n");
                    wrong.push(format!("{fps} fps, seed {seed}: {faults:?} after\n{last}\n{:?}", frames(&s)));
                    break;
                }
            }
            if wrong.is_empty() && changed <= 15 {
                wrong.push(format!("{fps} fps, seed {seed}: only {changed} edits did something:\n{}", done.join("\n")));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}
