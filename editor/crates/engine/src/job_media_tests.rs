//! NTMapp: exports, previews and proxies whose footage drops out while they run, and what is offline
//! before an export begins ([`crate::job_media`]).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::time::Duration;

use filmcraft_media::reader::{ByteReader, Reopen};
use filmcraft_media::{DemoScene, FrameRequest};
use filmcraft_project::ItemId;
use filmcraft_time::Tick;
use serde_json::json;

use crate::export_tools::offline_in_export;
use crate::job_media::{Patience, Waiting};
use crate::media_test_util::{make_movie, session_with, tmp_dir};
use crate::{FsServices, Services, Session};

/// The disk, whose reads numbered `from` to `until` fail as those of a drive that is away.
struct Drive {
    reads: AtomicI64,
    from: AtomicI64,
    until: AtomicI64,
    patience: Duration,
}

impl Drive {
    fn away(&self) -> std::io::Result<()> {
        let read = self.reads.fetch_add(1, Relaxed);
        if (self.from.load(Relaxed)..self.until.load(Relaxed)).contains(&read) { Err(std::io::Error::other("the device is not ready")) } else { Ok(()) }
    }
}

struct Dropping(Arc<Drive>);

struct DroppingReader(Arc<Drive>, filmcraft_media::SharedReader);

impl ByteReader for DroppingReader {
    fn len(&self) -> u64 {
        self.1.len()
    }
    fn modified(&self) -> Option<std::time::SystemTime> {
        self.1.modified()
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.0.away()?;
        self.1.read_at(offset, buf)
    }
    fn reopen(&self) -> Option<Reopen> {
        let (drive, open) = (self.0.clone(), self.1.reopen()?);
        Some(Arc::new(move || {
            drive.away()?;
            Ok(Arc::new(DroppingReader(drive.clone(), open()?)) as _)
        }))
    }
}

impl Services for Dropping {
    fn read_file(&self, path: &str) -> std::io::Result<Vec<u8>> {
        FsServices.read_file(path)
    }
    fn write_file(&self, path: &str, data: &[u8]) -> std::io::Result<()> {
        FsServices.write_file(path, data)
    }
    fn file_size(&self, path: &str) -> std::io::Result<u64> {
        FsServices.file_size(path)
    }
    fn reader(&self, path: &str) -> Option<std::io::Result<filmcraft_media::SharedReader>> {
        if let Err(e) = self.0.away() {
            return Some(Err(e));
        }
        Some(FsServices.reader(path)?.map(|r| Arc::new(DroppingReader(self.0.clone(), r)) as _))
    }
    fn read_patience(&self) -> Duration {
        self.0.patience
    }
}

/// `s` on a disk that is always there so far, and waits for files for `patience`.
fn on_a_drive(s: &mut Session, patience: Duration) -> Arc<Drive> {
    let drive = Arc::new(Drive { reads: 0.into(), from: i64::MAX.into(), until: i64::MAX.into(), patience });
    s.services = Arc::new(Dropping(drive.clone()));
    drive
}

fn export(s: &mut Session, folder: &Path, name: &str) -> crate::Result<(Vec<u8>, serde_json::Value)> {
    let path = folder.join(name).to_string_lossy().into_owned();
    let format = if name.ends_with(".wav") { "wav" } else { "gif" };
    let r = s.execute("file.exportMedia", json!({"path": path, "format": format, "wait": true}))?;
    Ok((std::fs::read(&path).unwrap(), r))
}

/// Footage that could not be read for a quarter of a second left the film black, and it was "Done".
#[test]
fn a_drive_that_drops_out_for_a_moment_leaves_no_trace_in_an_export() {
    let root = tmp_dir("drop-out");
    let movie = root.join("a.mov");
    make_movie(&movie, DemoScene::Aurora, 160, 90, 24);
    let (mut s, ..) = session_with(&[&movie]);
    let drive = on_a_drive(&mut s, Duration::from_secs(60));
    for ext in ["gif", "wav"] {
        let (whole, _) = export(&mut s, &root, &format!("whole.{ext}")).unwrap();
        let reads = drive.reads.swap(0, Relaxed);
        assert!(reads > 1, "{ext}: the export reads its file itself");
        // while it opens the file, and in the middle of it
        for from in [0, reads / 2] {
            drive.reads.store(0, Relaxed);
            drive.from.store(from, Relaxed);
            drive.until.store(from + 7, Relaxed);
            let (dropped, r) = export(&mut s, &root, &format!("dropped-{from}.{ext}")).unwrap();
            assert!(drive.reads.load(Relaxed) >= from + 7, "{ext}: the drive was away");
            assert!(dropped == whole, "{ext}, away at read {from} of {reads}: another file");
            assert_eq!((&r["offlineMedia"], &r["result"]["damaged"]), (&json!([]), &json!(null)), "{ext}");
            drive.from.store(i64::MAX, Relaxed);
        }
        drive.reads.store(0, Relaxed);
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// Two photos of ten frames each, `a.png` and `b.png`, on a drive.
fn two_photos(root: &Path, patience: Duration) -> (Session, Vec<ItemId>, Arc<Drive>) {
    let files = [root.join("a.png"), root.join("b.png")];
    for (k, file) in files.iter().enumerate() {
        let shade = |x: u32, y: u32| image::Rgba([(x * 4) as u8, (y * 7) as u8, 200 * k as u8, 255]);
        image::RgbaImage::from_fn(64, 36, shade).save(file).unwrap();
    }
    let (mut s, items, seq) = session_with(&[&files[0], &files[1]]);
    let q = Arc::make_mut(&mut s.project).sequence_mut(seq).unwrap();
    q.audio_tracks[0].items.clear();
    let rate = q.settings.frame_rate;
    for (k, c) in (0..).zip(&mut q.video_tracks[0].items) {
        (c.start, c.duration) = (rate.tick_of(k * 10), rate.tick_of(10));
    }
    let drive = on_a_drive(&mut s, patience);
    items.iter().for_each(|item| s.media.remove(*item));
    (s, items, drive)
}

/// Shows `photos` with room in memory for one: only the last one is still there.
fn show_with_room_for_one(s: &Session, photos: &[ItemId]) {
    filmcraft_media::still::set_budget(1);
    for item in photos {
        let photo = s.media.full_res_source(&s.project, *item, &*s.services).unwrap();
        photo.video_frame(FrameRequest::full(Tick::ZERO)).unwrap();
    }
}

/// A photo that had left the memory is read from its file again: while the drive was away it was black
/// in the film, and that was "Done".
#[test]
fn photos_read_again_wait_for_their_drive() {
    let root = tmp_dir("photo-drop-out");
    let (mut s, items, drive) = two_photos(&root, Duration::from_secs(60));
    show_with_room_for_one(&s, &items);
    let (whole, _) = export(&mut s, &root, "whole.gif").unwrap();
    // from the look at the first photo to reading the second again
    for from in 0..6 {
        show_with_room_for_one(&s, &items);
        drive.reads.store(0, Relaxed);
        drive.from.store(from, Relaxed);
        drive.until.store(from + 4, Relaxed);
        let (dropped, r) = export(&mut s, &root, &format!("dropped-{from}.gif")).unwrap();
        drive.from.store(i64::MAX, Relaxed);
        assert!(drive.reads.load(Relaxed) >= from + 4, "the drive was away");
        assert!(dropped == whole, "away at read {from}: another film");
        assert_eq!((&r["offlineMedia"], &r["result"]["damaged"]), (&json!([]), &json!(null)), "away at read {from}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_photo_that_stays_away_ends_the_export_with_its_name() {
    let root = tmp_dir("photo-stay-away");
    let (mut s, items, drive) = two_photos(&root, Duration::from_millis(300));
    for from in 0..6 {
        show_with_room_for_one(&s, &items);
        drive.reads.store(0, Relaxed);
        drive.from.store(from, Relaxed);
        let failed = export(&mut s, &root, "lost.gif").unwrap_err().to_string();
        drive.from.store(i64::MAX, Relaxed);
        assert!(failed.contains(".png could not be read at 00:00:00") && failed.contains("not ready"), "away from read {from}: {failed}");
        assert!(!root.join("lost.gif").exists(), "no film is left behind");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A photo that another program is just saving is no picture for a moment.
#[test]
fn a_photo_that_is_no_picture_when_it_is_read_again_is_named_in_the_result() {
    let root = tmp_dir("photo-half-saved");
    let (mut s, items, _) = two_photos(&root, Duration::from_secs(60));
    show_with_room_for_one(&s, &items);
    std::fs::write(root.join("a.png"), b"\x89PNG\r\n\x1a\nhalf saved").unwrap();
    let (_, r) = export(&mut s, &root, "a.gif").unwrap();
    let damaged = r["result"]["damaged"].as_array().unwrap_or_else(|| panic!("{r}"));
    assert_eq!(damaged.iter().map(|d| (&d["name"], &d["kind"])).collect::<Vec<_>>(), [(&json!("a.png"), &json!("still"))], "{r}");
    let notes = crate::export_tools::footage_notes(&s, r["job"].as_u64().unwrap());
    assert!(notes.iter().any(|note| note.starts_with("a.png: damaged picture from 00:00:00")), "{notes:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// The sound studio got a hole in the sound where the drive was away for a moment, and was not told.
#[test]
fn an_aaf_waits_for_its_drive() {
    let root = tmp_dir("aaf-drop-out");
    let movie = root.join("a.mov");
    make_movie(&movie, DemoScene::Aurora, 160, 90, 24);
    let (mut s, ..) = session_with(&[&movie]);
    // the documents have a date in them: their media are compared
    let media = |s: &mut Session, name: &str, effects: bool| {
        let path = root.join(name).to_string_lossy().into_owned();
        let p = json!({"path": path, "audio": "separate", "renderAudioEffects": effects, "mixdownVideo": effects});
        let r = s.execute("file.exportAaf", p)?;
        let files: Vec<Vec<u8>> = r["mediaFiles"].as_array().unwrap().iter().map(|f| std::fs::read(f.as_str().unwrap()).unwrap()).collect();
        crate::Result::Ok((files, r["report"].to_string()))
    };
    for effects in [true, false] {
        let drive = on_a_drive(&mut s, Duration::from_secs(60));
        let (whole, _) = media(&mut s, &format!("whole-{effects}.aaf"), effects).unwrap();
        assert_eq!(whole.len(), if effects { 2 } else { 1 });
        let reads = drive.reads.load(Relaxed);
        assert!(reads > 1, "the export reads its file itself");
        for from in [0, reads / 2, reads - 1] {
            drive.reads.store(0, Relaxed);
            drive.from.store(from, Relaxed);
            drive.until.store(from + 4, Relaxed);
            let (dropped, report) = media(&mut s, &format!("dropped-{effects}-{from}.aaf"), effects).unwrap();
            drive.from.store(i64::MAX, Relaxed);
            assert!(dropped == whole, "effects {effects}, away at read {from} of {reads}: other media");
            assert!(!report.contains("damaged"), "{report}");
        }
        let drive = on_a_drive(&mut s, Duration::from_millis(300));
        drive.from.store(reads / 2, Relaxed);
        let failed = media(&mut s, "lost.aaf", effects).unwrap_err().to_string();
        assert!(failed.contains("a.mov could not be read") && failed.contains("not ready"), "effects {effects}: {failed}");
        assert!(!root.join("lost.aaf").exists());
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_drive_that_stays_away_ends_the_job_with_the_name_of_the_file() {
    let root = tmp_dir("stay-away");
    let movie = root.join("a.mov");
    make_movie(&movie, DemoScene::Aurora, 160, 90, 24);
    let (mut s, items, _) = session_with(&[&movie]);
    let drive = on_a_drive(&mut s, Duration::from_millis(300));
    let path = movie.to_string_lossy().into_owned();
    for name in ["lost.gif", "lost.wav"] {
        export(&mut s, &root, name).unwrap();
        std::fs::remove_file(root.join(name)).unwrap();
        let reads = drive.reads.swap(0, Relaxed);
        for from in [0, reads / 2] {
            drive.reads.store(0, Relaxed);
            drive.from.store(from, Relaxed);
            let failed = export(&mut s, &root, name).unwrap_err().to_string();
            assert!(failed.contains("a.mov could not be read at 00:00:0") && failed.contains(&path) && failed.contains("not ready"), "{name}: {failed}");
            assert!(!root.join(name).exists(), "{name}: no film is left behind");
            drive.from.store(i64::MAX, Relaxed);
        }
        drive.reads.store(0, Relaxed);
    }
    // a proxy with black pictures in it would be used from then on
    drive.reads.store(0, Relaxed);
    drive.from.store(0, Relaxed);
    let made = s.execute("media.createProxies", json!({"items": [items[0].0], "wait": true}));
    let job = s.jobs.last().unwrap();
    let result = job.result.lock().unwrap().clone().unwrap();
    assert!(result.as_ref().is_err_and(|e| e.contains("a.mov") && e.contains("not ready")), "{made:?} {result:?}");
    assert!(s.project.item(items[0]).unwrap().as_media().unwrap().proxy.is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// Each picture looked for in place of one that did not read waited once more: Cancel took minutes, or
/// the last pictures were taken for damaged ones and the film was put in place.
#[test]
fn cancel_ends_an_export_that_waits_for_its_drive() {
    let root = tmp_dir("cancel-away");
    let movie = root.join("a.mov");
    make_movie(&movie, DemoScene::Aurora, 160, 90, 24);
    let (mut s, items, _) = session_with(&[&movie]);
    let drive = on_a_drive(&mut s, Duration::from_secs(300));
    let cancelled = |s: &Session, from: i64, name: &str| {
        let job = s.jobs.last().unwrap().clone();
        let until = |what: &str, seconds: u64, done: &dyn Fn() -> bool| {
            let since = std::time::Instant::now();
            while !done() {
                assert!(since.elapsed() < Duration::from_secs(seconds), "{name}: {what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        until("the drive is away", 60, &|| drive.reads.load(Relaxed) > from + 1);
        job.progress.cancel.store(true, Relaxed);
        until("the job ends", 15, &|| job.result.lock().unwrap().is_some());
        assert_eq!(job.result.lock().unwrap().clone().unwrap().map(|r| r.damaged), Err("cancelled".into()), "{name}");
        drive.reads.store(0, Relaxed);
        drive.from.store(i64::MAX, Relaxed);
    };
    for name in ["cancelled.gif", "cancelled.wav"] {
        export(&mut s, &root, name).unwrap();
        std::fs::remove_file(root.join(name)).unwrap();
        let from = drive.reads.swap(0, Relaxed) / 2;
        drive.from.store(from, Relaxed);
        let format = name.split_once('.').unwrap().1;
        s.execute("file.exportMedia", json!({"path": root.join(name).to_string_lossy(), "format": format})).unwrap();
        cancelled(&s, from, name);
        assert!(!root.join(name).exists(), "{name}: no film is left behind");
    }
    // a proxy, while it opens its file
    drive.from.store(0, Relaxed);
    s.execute("media.createProxies", json!({"items": [items[0].0]})).unwrap();
    cancelled(&s, 0, "proxy");
    let _ = std::fs::remove_dir_all(&root);
}

/// A source the pool keeps from a job that gave its file up reads on once the file is back.
#[test]
fn a_file_given_up_on_reads_again_after_the_job() {
    let root = tmp_dir("back-again");
    let file = root.join("a.bin");
    std::fs::write(&file, b"footage").unwrap();
    let path = file.to_string_lossy().into_owned();
    let patience = Patience::new(Duration::from_millis(1), Default::default());
    let item = filmcraft_project::ItemId(1);
    let waiting = Waiting { services: Arc::new(FsServices), patience: patience.clone(), item };
    let reader = waiting.reader(&path).unwrap().unwrap();
    patience.give_up(item, "the device is not ready".into());
    let mut buf = [0; 4];
    assert!(reader.read_at(0, &mut buf).is_err(), "the job is told at once");
    patience.end();
    reader.read_at(0, &mut buf).unwrap();
    assert_eq!(&buf, b"foot");
    drop(reader);
    let _ = std::fs::remove_dir_all(&root);
}

/// A stretch of zeros in a file, as a card that was pulled too early leaves it.
#[test]
fn a_damaged_file_is_named_in_the_result() {
    let root = tmp_dir("zeros");
    let movie = root.join("a.mp4");
    make_movie(&movie, DemoScene::Aurora, 160, 90, 72);
    let mut bytes = std::fs::read(&movie).unwrap();
    let (from, to) = (bytes.len() / 3, bytes.len() / 2);
    bytes[from..to].fill(0);
    std::fs::write(&movie, bytes).unwrap();
    let (mut s, items, _) = session_with(&[&movie]);
    let (_, r) = export(&mut s, &root, "a.gif").unwrap();
    let damaged = r["result"]["damaged"].as_array().unwrap_or_else(|| panic!("{r}"));
    let place = damaged.iter().find(|place| place["kind"] == "video").unwrap_or_else(|| panic!("{r}"));
    assert_eq!((&place["item"], &place["name"], &place["kind"]), (&json!(items[0].0), &json!("a.mp4"), &json!("video")), "{r}");
    let notes = crate::export_tools::footage_notes(&s, r["job"].as_u64().unwrap());
    assert!(notes.iter().any(|note| note.starts_with("a.mp4: damaged picture from 00:00:0")), "{notes:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// The app asks before an export with "Media offline" slates in it, but not about clips it leaves out.
#[test]
fn the_offline_media_of_an_export_is_known_before_it_starts() {
    let root = tmp_dir("offline-before");
    let (a, b) = (root.join("a.mov"), root.join("b.mov"));
    make_movie(&a, DemoScene::Aurora, 160, 90, 24);
    make_movie(&b, DemoScene::CityNight, 160, 90, 24);
    let (mut s, items, seq) = session_with(&[&a, &b]);
    let names = |s: &Session, p: serde_json::Value| offline_in_export(s, "file.exportMedia", &p).into_iter().map(|o| o.name).collect::<Vec<_>>();
    let whole = json!({"path": "x.mp4", "format": "h264", "range": "entire"});
    assert!(names(&s, whole.clone()).is_empty());
    std::fs::remove_file(&b).unwrap();
    s.media.remove(items[1]);
    assert_eq!(names(&s, whole.clone()), ["b.mov"]);
    let part = |start: f64, end: f64| json!({"path": "x.mp4", "format": "h264", "range": "custom", "startSeconds": start, "endSeconds": end});
    assert!(names(&s, part(0.0, 1.0)).is_empty(), "b.mov starts where the export ends");
    assert_eq!(names(&s, part(0.5, 1.5)), ["b.mov"]);
    // a sequence in a sequence
    let nest = s.execute("file.newSequence", json!({"fromItem": seq.0})).unwrap();
    assert_eq!(names(&s, whole.clone()), ["b.mov"], "{nest}");
    // a clip that is off, or on a track that is, is not in the film
    s.execute("sequence.open", json!({"sequence": seq.0})).ok();
    s.state.active_sequence = Some(seq);
    let project = Arc::make_mut(&mut s.project);
    let q = project.sequence_mut(seq).unwrap();
    q.video_tracks[0].items[1].enabled = false;
    q.audio_tracks[0].muted = true;
    assert!(names(&s, whole).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}
