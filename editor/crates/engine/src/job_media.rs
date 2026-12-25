//! NTMapp: the footage of a background job (an export, a preview render, a proxy).
//!
//! A job must not lose a picture because a drive or the network dropped out for a moment. It reads
//! its files through [`Waiting`], which tries a read that fails again and again until it works or
//! [`Services::read_patience`] is over. A file given up on ([`Patience::lost`]) ends the job with a
//! message that names it: a film with black pictures in it is worse than no film. The monitors never
//! wait like this, and nothing the monitors read is given a reader that does.
//!
//! A file that was offline before the job began is not waited for: it shows the slate, as the app
//! told the user before the export ([`offline_media_in`]).

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, SystemTime};

use filmcraft_export::Progress;
use filmcraft_frame::{AudioBuffer, VideoFrame};
use filmcraft_media::raw::{RawInfo, RawSettings};
use filmcraft_media::reader::{ByteReader, Reopen};
use filmcraft_media::sequence::FrameLoader;
use filmcraft_media::{AudioStreamInfo, FrameRequest, MediaError, MediaInfo, MediaSource, SharedReader, SharedSource};
use filmcraft_project::{ItemId, MediaRef, Project, Sequence, Track, TrackItem};
use filmcraft_render::offline::OfflineReason;
use filmcraft_time::{Tick, TimeRange};
use web_time::Instant;

use crate::Services;
use crate::media_pool::{MediaPool, OfflineMedia, OfflineStatus};

/// The wait between two tries of a read.
const PAUSE: Duration = Duration::from_millis(200);

/// How long one job waits for its files, and which it gave up on.
pub(crate) struct Patience {
    limit: Duration,
    /// The job's: a cancelled job waits no longer.
    progress: Arc<Progress>,
    /// The job is over: a source it opened in the media pool must not make a monitor wait.
    over: AtomicBool,
    lost: Mutex<HashMap<ItemId, String>>,
}

impl Patience {
    pub(crate) fn new(limit: Duration, progress: Arc<Progress>) -> Arc<Self> {
        Arc::new(Self { limit, progress, over: AtomicBool::new(false), lost: Mutex::default() })
    }

    /// Why the file of `item` was given up, once it was.
    pub(crate) fn lost(&self, item: ItemId) -> Option<String> {
        self.lost.lock().unwrap_or_else(PoisonError::into_inner).get(&item).cloned()
    }

    pub(crate) fn first_lost(&self) -> Option<(ItemId, String)> {
        let lost = self.lost.lock().unwrap_or_else(PoisonError::into_inner);
        lost.iter().min_by_key(|(item, _)| **item).map(|(item, why)| (*item, why.clone()))
    }

    pub(crate) fn give_up(&self, item: ItemId, why: String) {
        log::warn!("gave up on a file of a background job: {why}");
        self.lost.lock().unwrap_or_else(PoisonError::into_inner).entry(item).or_insert(why);
    }

    pub(crate) fn end(&self) {
        self.over.store(true, Ordering::Relaxed);
    }

    /// `read`, a read of `item`'s file at `path`, again and again while it fails. The threads of a job
    /// that wait for one file go on together once it is given up, which a cancelled job does at once:
    /// what it would look for in place of a picture that is missing must not wait once more each.
    fn wait<T>(&self, item: ItemId, path: &str, mut read: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        // (before what was lost, which may be back by now)
        if self.over.load(Ordering::Relaxed) {
            return read();
        }
        if let Some(why) = self.lost(item) {
            return Err(io::Error::other(why));
        }
        let mut failed = match read() {
            // the browser fetches the bytes meanwhile: whoever asked asks again
            Err(e) if e.kind() != io::ErrorKind::WouldBlock => e,
            done => return done,
        };
        if cfg!(target_arch = "wasm32") {
            return Err(failed);
        }
        let since = Instant::now();
        while since.elapsed() < self.limit {
            std::thread::sleep(PAUSE.min(self.limit));
            if self.progress.cancel.load(Ordering::Relaxed) {
                self.lost.lock().unwrap_or_else(PoisonError::into_inner).entry(item).or_insert_with(|| "cancelled".into());
            }
            if self.over.load(Ordering::Relaxed) || self.lost(item).is_some() {
                return Err(failed);
            }
            match read() {
                Err(e) if e.kind() != io::ErrorKind::WouldBlock => failed = e,
                done => return done,
            }
        }
        // the read reached past the end of a file that held those bytes when it was opened
        let why = if failed.kind() == io::ErrorKind::UnexpectedEof { "the file is shorter than it was".to_string() } else { failed.to_string() };
        self.give_up(item, format!("{path}: {why}"));
        Err(failed)
    }
}

/// The host's file access for one media item of a job, waiting for reads that fail ([`Patience`]).
pub(crate) struct Waiting {
    pub(crate) services: Arc<dyn Services>,
    pub(crate) patience: Arc<Patience>,
    pub(crate) item: ItemId,
}

impl Waiting {
    /// [`Patience::wait`] for an operation the host may not have (`None`).
    fn wait_if_any<T>(&self, path: &str, read: impl Fn() -> Option<io::Result<T>>) -> Option<io::Result<T>> {
        self.patience.wait(self.item, path, || read().transpose()).transpose()
    }
}

impl Services for Waiting {
    fn read_file(&self, path: &str) -> io::Result<Vec<u8>> {
        self.patience.wait(self.item, path, || self.services.read_file(path))
    }
    fn read_file_bounded(&self, path: &str, max: u64) -> io::Result<Vec<u8>> {
        self.patience.wait(self.item, path, || self.services.read_file_bounded(path, max))
    }
    fn write_file(&self, path: &str, data: &[u8]) -> io::Result<()> {
        self.services.write_file(path, data)
    }
    fn file_size(&self, path: &str) -> io::Result<u64> {
        self.patience.wait(self.item, path, || self.services.file_size(path))
    }
    fn file_stamp(&self, path: &str) -> io::Result<Option<filmcraft_project::FileStamp>> {
        self.services.file_stamp(path)
    }
    fn reader(&self, path: &str) -> Option<io::Result<SharedReader>> {
        let opened = self.wait_if_any(path, || self.services.reader(path))?;
        Some(opened.map(|reader| {
            let (services, patience) = (self.services.clone(), self.patience.clone());
            let (len, modified) = (reader.len(), reader.modified());
            Arc::new(WaitingReader { services, patience, item: self.item, path: path.to_string(), len, modified, reader: RwLock::new(reader) }) as SharedReader
        }))
    }
    fn list_dir(&self, dir: &str) -> Option<io::Result<Vec<String>>> {
        self.wait_if_any(dir, || self.services.list_dir(dir))
    }
    fn file_loader(&self) -> Option<FrameLoader> {
        let (load, patience, item) = (self.services.file_loader()?, self.patience.clone(), self.item);
        Some(Arc::new(move |path: &str| patience.wait(item, path, || load(path))))
    }
}

/// A file a job holds open ([`Waiting::reader`]).
struct WaitingReader {
    services: Arc<dyn Services>,
    patience: Arc<Patience>,
    item: ItemId,
    path: String,
    len: u64,
    modified: Option<SystemTime>,
    reader: RwLock<SharedReader>,
}

impl ByteReader for WaitingReader {
    fn len(&self) -> u64 {
        self.len
    }
    fn modified(&self) -> Option<SystemTime> {
        self.modified
    }
    fn reopen(&self) -> Option<Reopen> {
        let waiting = Waiting { services: self.services.clone(), patience: self.patience.clone(), item: self.item };
        let path = self.path.clone();
        let reopened = move || waiting.reader(&path).unwrap_or_else(|| Err(io::ErrorKind::Unsupported.into()));
        self.reader.read().unwrap_or_else(PoisonError::into_inner).reopen().map(|_| Arc::new(reopened) as Reopen)
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let held = || self.reader.read().unwrap_or_else(PoisonError::into_inner).clone();
        let len = u64::try_from(buf.len()).unwrap_or(u64::MAX);
        if offset.checked_add(len).is_none_or(|end| end > self.len) {
            // an index that names more than the file held when it was opened: no waiting mends that
            return held().read_at(offset, buf);
        }
        self.patience.wait(self.item, &self.path, || {
            let Err(failed) = held().read_at(offset, buf) else { return Ok(()) };
            // the handle of a drive that went away stays dead: the same file, opened again, reads on
            match self.services.reader(&self.path) {
                Some(Ok(fresh)) if fresh.len() == self.len && fresh.modified() == self.modified => {
                    fresh.read_at(offset, buf)?;
                    *self.reader.write().unwrap_or_else(PoisonError::into_inner) = fresh;
                    Ok(())
                }
                _ => Err(failed),
            }
        })
    }
}

/// A photo a job shows and the media pool holds. When other photos needed its room in memory it is read
/// from its file again, which the job waits for as for its other files.
pub(crate) struct WaitingStill {
    pub(crate) still: SharedSource,
    pub(crate) patience: Arc<Patience>,
    pub(crate) item: ItemId,
    pub(crate) path: String,
}

impl MediaSource for WaitingStill {
    fn info(&self) -> &MediaInfo {
        self.still.info()
    }
    fn video_frame(&self, req: FrameRequest) -> filmcraft_media::Result<Arc<VideoFrame>> {
        let read = || match self.still.video_frame(req) {
            Err(MediaError::Io(why)) => Err(io::Error::other(why)),
            other => Ok(other),
        };
        self.patience.wait(self.item, &self.path, read).unwrap_or_else(|e| Err(MediaError::Io(e.to_string())))
    }
    fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        self.still.audio(start, frames, sample_rate)
    }
    fn audio_info(&self) -> Option<&AudioStreamInfo> {
        self.still.audio_info()
    }
    fn is_offline_slate(&self) -> bool {
        self.still.is_offline_slate()
    }
    fn still_orientation(&self) -> image::metadata::Orientation {
        self.still.still_orientation()
    }
    fn audio_stream(&self, stream: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        self.still.audio_stream(stream, start, frames, sample_rate)
    }
    fn raw_info(&self) -> Option<RawInfo> {
        self.still.raw_info()
    }
    fn with_raw_settings(&self, settings: &RawSettings) -> Option<SharedSource> {
        let still = self.still.with_raw_settings(settings)?;
        Some(Arc::new(Self { still, patience: self.patience.clone(), item: self.item, path: self.path.clone() }))
    }
    fn reel(&self) -> Option<String> {
        self.still.reel()
    }
    fn cut_short(&self) -> Option<Tick> {
        self.still.cut_short()
    }
}

/// Why media `item` shows the slate as things are now: made offline, seen missing or unreadable by
/// the pool, or its file is not there. None for media that reads, and for what is not a file.
pub(crate) fn offline_now(pool: &MediaPool, p: &Project, item: ItemId, services: &dyn Services) -> Option<OfflineStatus> {
    let m = p.item(item)?.as_media()?;
    let MediaRef::File { path } = &m.media else { return None };
    if let Some(st) = MediaPool::made_offline_status(p, item).or_else(|| pool.offline_status(item)) {
        return Some(st);
    }
    // a host without files of its own (the browser), or a source the host put in by hand
    if services.export_in_memory() || pool.inserted(item) {
        return None;
    }
    let missing = |error: String| OfflineStatus { reason: OfflineReason::Missing, path: path.clone(), error };
    let file = match pool.follow(path) {
        Ok(file) => file,
        Err(e) => return Some(missing(e.to_string())),
    };
    services.file_size(&file).err().map(|e| missing(e.to_string()))
}

/// The offline media in `range` of `seq` (all of it: None), once each, in item order: what an export
/// of it with pictures (`picture`) and sound (`sound`) would show the slate for, or be silent for.
pub(crate) fn offline_media_in(
    pool: &MediaPool,
    p: &Project,
    seq: ItemId,
    range: Option<TimeRange>,
    (picture, sound): (bool, bool),
    services: &dyn Services,
) -> Vec<OfflineMedia> {
    let used = media_in(p, seq, range, (picture, sound));
    used.into_iter().filter_map(|id| Some(OfflineMedia::new(p, id, offline_now(pool, p, id, services)?))).collect()
}

/// The media that `range` of sequence `seq` (all of it: None) shows (`picture`) and plays (`sound`):
/// that of the enabled clips on tracks that are on, followed through nested sequences and to the
/// chosen camera of a multi-camera clip.
pub(crate) fn media_in(p: &Project, seq: ItemId, range: Option<TimeRange>, (picture, sound): (bool, bool)) -> BTreeSet<ItemId> {
    let mut out = BTreeSet::new();
    let Some(q) = p.sequence(seq) else { return out };
    let range = range.unwrap_or(TimeRange { start: Tick::ZERO, duration: Tick::MAX });
    if picture {
        pictures(p, q, range, 0, &mut out);
    }
    if sound {
        sounds(p, q, range, 0, &mut out);
    }
    out
}

fn pictures(p: &Project, q: &Sequence, range: TimeRange, depth: u32, out: &mut BTreeSet<ItemId>) {
    for t in q.video_tracks.iter().filter(|t| t.enabled) {
        track_pictures(p, t, range, depth, out);
    }
}

fn track_pictures(p: &Project, t: &Track, range: TimeRange, depth: u32, out: &mut BTreeSet<ItemId>) {
    for (item, span) in clips_in(t, range) {
        match p.sequence(item.item) {
            Some(nested) if depth < filmcraft_render::MAX_NEST_DEPTH => match item.multicam_angle(nested) {
                Some(angle) => {
                    if let Some(t) = nested.angle_video_track_index(angle).and_then(|i| nested.video_tracks.get(i)) {
                        track_pictures(p, t, span, depth + 1, out);
                    }
                }
                None => pictures(p, nested, span, depth + 1, out),
            },
            Some(_) => {}
            None => out.extend(p.resolve_media(item.item).map(|(id, _, _)| id)),
        }
    }
}

fn sounds(p: &Project, q: &Sequence, range: TimeRange, depth: u32, out: &mut BTreeSet<ItemId>) {
    let solo = q.audio_tracks.iter().any(|t| t.solo);
    for t in q.audio_tracks.iter().filter(|t| !t.muted && (!solo || t.solo || t.mixer.solo_safe)) {
        for (item, span) in clips_in(t, range) {
            match p.sequence(item.item) {
                Some(nested) if depth < filmcraft_render::MAX_NEST_DEPTH => {
                    let angle = nested.multicam.is_some().then(|| nested.with_angle_audio(item.multicam_angle(nested)));
                    sounds(p, angle.as_ref().unwrap_or(nested), span, depth + 1, out);
                }
                Some(_) => {}
                None => out.extend(p.resolve_media(item.item).filter(|(_, m, _)| m.info.has_audio()).map(|(id, _, _)| id)),
            }
        }
    }
}

/// The enabled clips of `t` that `range` meets, a transition's handles included, each with the span of
/// its source that `range` takes.
fn clips_in(t: &Track, range: TimeRange) -> Vec<(&TrackItem, TimeRange)> {
    t.items
        .iter()
        .filter(|item| item.enabled)
        .filter_map(|item| {
            let handles = t.transitions.iter().filter(|tr| [tr.from, tr.to].contains(&Some(item.id)));
            let (start, end) = handles.fold((item.start, item.end()), |(a, b), tr| (a.min(tr.start), b.max(tr.end())));
            let (start, end) = (start.max(range.start), end.min(range.end()));
            if start >= end {
                return None;
            }
            let (a, b) = (item.source_time_at(start), item.source_time_at(end - Tick(1)));
            Some((item, TimeRange::from_bounds(a.min(b), a.max(b) + Tick(1))))
        })
        .collect()
}
