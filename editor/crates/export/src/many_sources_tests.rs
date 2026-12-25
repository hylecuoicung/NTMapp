//! Exports of a sequence that shows several long-GOP files at once, as upstream #4160 has them:
//! 10-bit HEVC pictures that all depend on the ones before them, from one key picture at the start.
//! Every frame that is not the next one decodes a long way, and one batch of frames asks for
//! several files at the same time, each under its own lock.

use super::*;
use craft_video::hevc::{Encoder, EncoderConfig, Frame, Profile};
use filmcraft_frame::PixelData;
use filmcraft_isobmff::{Brand, CodecConfig, FourCc, HevcConfig, Mp4Writer, TrackConfig, WriteSample, WriterOptions};
use filmcraft_media::{FrameRequest, SharedSource};
use filmcraft_project::{ItemKind, Label, MediaClip, MediaRef, ParamValue, SequenceSettings, TrackItem, TrackKind};
use filmcraft_testkit::{set_progress, with_deadline};
use std::collections::HashMap;
use std::io::Cursor;

/// The size of every picture, and the length of every file and of the sequence in frames.
const W: usize = 192;
const H: usize = 112;
const FRAMES: i64 = 96;
const RATE: FrameRate = FrameRate::FPS_24;

/// The grey of file `n`, in 10 bits.
fn grey(n: usize) -> u16 {
    150 + 130 * n as u16
}

/// An MP4 with one key picture and pictures that each depend on the one before: the grey of file
/// `n`, with a lighter bar that moves along the top.
fn one_gop(n: usize) -> Arc<[u8]> {
    let mut config = EncoderConfig::new(W as u32, H as u32, 24, 1);
    (config.profile, config.keyint) = (Profile::Main10, 0);
    let mut encoder = Encoder::new(config).expect("encoder");
    let hvcc = HevcConfig::parse(&encoder.hvcc()).expect("hvcC");
    let entry = SampleEntry::video(FourCc(*b"hvc1"), CodecConfig::Hevc(hvcc), W as u16, H as u16);
    let mut mux = Mp4Writer::new(Cursor::new(Vec::new()), WriterOptions::new(Brand::Mp4)).expect("writer");
    let track = mux.add_track(TrackConfig::new(entry, 24)).expect("track");
    let uv = vec![512u16; W * H / 4];
    for i in 0..FRAMES as usize {
        let mut y = vec![grey(n); W * H];
        for row in y.chunks_mut(W).take(16) {
            row[i..i + 24].fill(grey(n) + 100);
        }
        let p = encoder.encode(&Frame { y: &y, u: &uv, v: &uv, y_stride: W, uv_stride: W / 2 }).expect("picture");
        assert_eq!(p.keyframe, i == 0, "one GOP");
        mux.write_sample(track, WriteSample { data: &p.data, duration: 1, composition_offset: 0, is_sync: p.keyframe }).expect("sample");
    }
    mux.finish().expect("finish").into_inner().into()
}

/// Which file each track shows from which frame on, with the in-point in the file: cuts between
/// far-apart places of the first file below, and shorter pieces of the other four above it, at half
/// size. The third track repeats those four in another order, half-transparent, at quarter size.
const BELOW: [(i64, usize, i64); 4] = [(0, 0, 48), (24, 0, 0), (48, 0, 72), (72, 0, 24)];
const ABOVE: [(i64, usize, i64); 4] = [(6, 1, 70), (30, 2, 10), (54, 3, 40), (78, 4, 80)];
const TOP: [(i64, usize, i64); 4] = [(2, 3, 60), (26, 4, 5), (50, 1, 33), (74, 2, 64)];

fn project(files: &[Arc<[u8]>]) -> (Arc<Project>, ItemId, HashMap<ItemId, usize>) {
    let mut p = Project::new("many");
    let items: Vec<ItemId> = files
        .iter()
        .enumerate()
        .map(|(n, bytes)| {
            let path = format!("{n}.mp4");
            let info = filmcraft_codecs::open_bytes(&path, bytes.clone()).expect("open").info().clone();
            let clip = MediaClip {
                media: MediaRef::File { path: path.clone() },
                info,
                interpret: Default::default(),
                mark_in: None,
                mark_out: None,
                markers: vec![],
                offline: false,
                proxy: None,
                proxy_made_from: None,
                identity: None,
                last_read: None,
            };
            p.add_item(&path, Label::Iris, ItemKind::Media(Box::new(clip)), None)
        })
        .collect();
    let seq = p.new_sequence("s", SequenceSettings { width: W as u32, height: H as u32, frame_rate: RATE, ..Default::default() }, 3, 0, None);
    let mut piece = |(at, n, from): (i64, usize, i64), len: i64, set: &dyn Fn(&mut TrackItem)| {
        let source = TimeRange::new(RATE.tick_of(from), RATE.tick_of(len));
        let mut it = p.make_track_item(items[n], TrackKind::Video, RATE.tick_of(at), source, RATE).expect("clip");
        set(&mut it);
        it
    };
    let scale = |it: &mut TrackItem, percent: f64| it.effect_mut("motion").unwrap().param_mut("scale").unwrap().value = ParamValue::Float(percent);
    let tracks = [
        BELOW.map(|clip| piece(clip, 24, &|_| {})),
        ABOVE.map(|clip| piece(clip, 16, &|it| scale(it, 50.0))),
        TOP.map(|clip| {
            piece(clip, 12, &|it| {
                scale(it, 25.0);
                it.effect_mut("opacity").unwrap().param_mut("opacity").unwrap().value = ParamValue::Float(50.0);
            })
        }),
    ];
    for (track, clips) in p.sequence_mut(seq).unwrap().video_tracks.iter_mut().zip(tracks) {
        track.items.extend(clips);
    }
    let numbers = items.iter().enumerate().map(|(n, item)| (*item, n)).collect();
    (Arc::new(p), seq, numbers)
}

/// The file that `track` shows in sequence frame `i`, if any, in pieces of `len` frames.
fn shown(track: &[(i64, usize, i64)], len: i64, i: i64) -> Option<usize> {
    track.iter().find(|(at, ..)| (*at..at + len).contains(&i)).map(|(_, n, _)| *n)
}

#[test]
fn several_long_gop_files_at_once_export_to_the_end() {
    with_deadline(900, || {
        let files: Vec<Arc<[u8]>> = (0..5).map(one_gop).collect();
        let (p, seq, numbers) = project(&files);
        let dir = std::env::temp_dir().join(format!("fc-export-many-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let export_as = |name: &str| {
            set_progress(name);
            // as the editor's own provider does it, each job opens every file on its first use, while
            // the threads that ask for a file wait for the one that opens it
            let own: Mutex<HashMap<ItemId, SharedSource>> = Mutex::default();
            let sources = |item: ItemId| {
                let n = *numbers.get(&item)?;
                let mut own = own.lock().unwrap_or_else(PoisonError::into_inner);
                Some(own.entry(item).or_insert_with(|| filmcraft_codecs::open_bytes("clip.mp4", files[n].clone()).unwrap()).clone())
            };
            let path = dir.join(format!("{name}.mp4")).to_string_lossy().to_string();
            let settings = ExportSettings { format: Format::H264, path: path.clone(), include_audio: false, ..Default::default() };
            let report = export(&p, seq, &settings, &sources, &Progress::default()).unwrap();
            assert_eq!(report.frames, FRAMES as u64, "{name}");

            let movie = filmcraft_codecs::open_bytes(&path, std::fs::read(&path).unwrap().into()).unwrap();
            for i in 0..FRAMES {
                let f = movie.video_frame(FrameRequest::full(RATE.tick_of(i))).unwrap();
                let PixelData::Yuv8 { planes, .. } = &f.data else { panic!("{name}: an 8-bit movie") };
                // the lower left corner shows the first track alone, the middle of the left half the second
                let at = |x: usize, y: usize| i32::from(planes[0][y * f.width as usize + x]);
                for (what, luma, file) in [("below", at(8, H - 8), shown(&BELOW, 24, i)), ("above", at(W * 5 / 16, H / 2), shown(&ABOVE, 16, i).or(Some(0)))] {
                    let want = i32::from(grey(file.unwrap())) / 4;
                    assert!((luma - want).abs() < 12, "{name}, frame {i}, {what}: luma {luma} is not file {file:?} ({want})");
                }
            }
        };
        for threads in [1, 2, 4, 16] {
            rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(|| export_as(&format!("{threads} threads")));
        }
        on_own_threads(0, || export_as("background pool"));
        let _ = std::fs::remove_dir_all(&dir);
    });
}
