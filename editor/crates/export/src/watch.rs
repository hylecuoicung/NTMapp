//! NTMapp: footage an export can't read whole.
//!
//! The renderer leaves out a clip whose picture does not decode, and plays silence for sound that
//! does not: a monitor shows the next picture a moment later, but in a film the black stays, and
//! nobody was told. So an export asks for its sources through a [`Watch`]:
//!
//! - Damaged data (a decode error) holds the last good picture before it, or is silent, and the
//!   export goes on. Every such place is in its [`Report`](crate::Report), as a [`Damage`]. A photo has
//!   no picture before it: it is missing there, and listed.
//! - A file that can't be read any more, which its provider waited for and gave up on
//!   ([`SourceProvider::read_failure`]), ends the export with the file's name and the time code.
//!
//! Which picture is held depends on the damaged one alone, so the film does not depend on the order
//! its pictures are rendered in. What a source legitimately does not have (a stream, media offline,
//! anything outside the file's own duration) stays as it is.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use filmcraft_frame::{AudioBuffer, VideoFrame};
use filmcraft_media::raw::{RawInfo, RawSettings};
use filmcraft_media::{AudioStreamInfo, FrameRequest, MediaError, MediaInfo, MediaKind, MediaSource, SharedSource, damage, pending};
use filmcraft_project::{ItemId, MediaRef, Project, Sequence};
use filmcraft_render::SourceProvider;
use filmcraft_time::{FrameRate, Tick};

use crate::{ExportError, Result};

/// How many pictures back from a damaged one the last good one is looked for (a minute of film).
const HOLD_BACK: i64 = 1500;
/// Damage from the first picture of a file on holds the first good one, if it is among this many.
const FIRST: i64 = 250;
/// A damaged stretch of sound is silent in pieces of this many samples, so that the sound around
/// it stays.
const PIECE: usize = 1024;

/// A stretch of the film whose footage is damaged.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Damage {
    pub item: u64,
    /// The item's name in the project, and its file.
    pub name: String,
    pub path: String,
    /// `video`: the last good picture stands there; `still`: the photo is missing there; `audio`: there
    /// may be silence in it.
    pub kind: &'static str,
    /// Time codes of the sequence, of the first and the last frame.
    pub start: String,
    pub end: String,
    /// The same in seconds from the start of the sequence, up to where the good footage goes on.
    pub start_seconds: f64,
    pub end_seconds: f64,
}

impl std::fmt::Display for Damage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (what, instead) = match self.kind {
            "audio" => ("sound", "silence stands there"),
            "still" => ("picture", "it is missing there"),
            _ => ("picture", "the last good one stands there"),
        };
        write!(f, "{}: damaged {what} from {} to {}: {instead}", self.name, self.start, self.end)
    }
}

type Span = (Tick, Tick);

/// The places found so far, and the pictures found to stand in, shared with the sources handed out.
#[derive(Default)]
struct Notes {
    /// Per item and kind (`true`: sound).
    places: Mutex<BTreeMap<(ItemId, bool), Vec<Span>>>,
    /// For a damaged picture (its number in the media), the one held instead, if there is one.
    held: Mutex<HashMap<(ItemId, i64), Option<i64>>>,
}

impl Notes {
    fn place(&self, item: ItemId, sound: bool, span: Span) {
        let mut places = self.places.lock().unwrap_or_else(PoisonError::into_inner);
        let spans = places.entry((item, sound)).or_default();
        // one after the other, as a film is mostly rendered: a long damage stays one span
        match spans.last_mut() {
            Some(last) if last.0 <= span.0 && span.0 <= last.1 => last.1 = last.1.max(span.1),
            _ => spans.push(span),
        }
    }

    fn held(&self, item: ItemId, frame: i64) -> Option<Option<i64>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).get(&(item, frame)).copied()
    }
}

/// See the module.
pub(crate) struct Watch {
    project: Arc<Project>,
    rate: FrameRate,
    start_tc: i64,
    drop_frame: bool,
    notes: Arc<Notes>,
    /// The first place a file given up on was missed at, its item, and why it can't be read.
    lost: Mutex<Option<(Tick, ItemId, String)>>,
    /// The span of the sound being mixed.
    mixing: Arc<Mutex<Span>>,
    /// Per item, its source and the one the mixer gets: the same one for the whole export, since the
    /// mixer knows a clip's running effects by its source.
    sounds: Mutex<HashMap<ItemId, (SharedSource, SharedSource)>>,
}

impl Watch {
    pub fn new(project: Arc<Project>, seq: &Sequence) -> Self {
        Self {
            project,
            rate: seq.settings.frame_rate,
            start_tc: seq.start_timecode,
            drop_frame: seq.settings.drop_frame,
            notes: Arc::default(),
            lost: Mutex::default(),
            mixing: Arc::default(),
            sounds: Mutex::default(),
        }
    }

    /// `render` the picture shown during `span` with `sources` watched.
    pub fn picture<R>(&self, sources: &dyn SourceProvider, span: Span, render: impl FnOnce(&dyn SourceProvider) -> R) -> R {
        self.during(sources, span, false, render)
    }

    /// `mix` the sound of `span` with `sources` watched. One mix at a time.
    pub fn sound<R>(&self, sources: &dyn SourceProvider, span: Span, mix: impl FnOnce(&dyn SourceProvider) -> R) -> R {
        *self.mixing.lock().unwrap_or_else(PoisonError::into_inner) = span;
        self.during(sources, span, true, mix)
    }

    fn during<R>(&self, sources: &dyn SourceProvider, span: Span, sound: bool, f: impl FnOnce(&dyn SourceProvider) -> R) -> R {
        let watched = Watched { watch: self, sources, span, sound, asked: Mutex::default() };
        let r = f(&watched);
        for item in watched.asked.into_inner().unwrap_or_else(PoisonError::into_inner) {
            if let Some(why) = sources.read_failure(item) {
                let mut lost = self.lost.lock().unwrap_or_else(PoisonError::into_inner);
                if lost.as_ref().is_none_or(|(at, ..)| span.0 < *at) {
                    *lost = Some((span.0, item, why));
                }
            }
        }
        r
    }

    /// An error once a file was given up on: the film would miss its footage from there on.
    pub fn check(&self) -> Result<()> {
        match self.lost.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            Some((at, item, why)) => {
                let name = self.project.item(*item).map_or("?", |i| i.name.as_str());
                Err(ExportError::Unreadable(format!("{name} could not be read at {}: {why}", self.timecode(*at))))
            }
            None => Ok(()),
        }
    }

    fn timecode(&self, t: Tick) -> String {
        filmcraft_time::format_timecode_frames(self.rate.frame_at(t).saturating_add(self.start_tc), self.rate, self.drop_frame)
    }

    /// The damaged places met, in film order.
    pub fn damage(&self) -> Vec<Damage> {
        let places = self.notes.places.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut out = Vec::new();
        for ((item, sound), mut spans) in places {
            let media = self.project.resolve_media(item).map(|(_, m, _)| m);
            let path = match media.map(|m| &m.media) {
                Some(MediaRef::File { path }) => path.clone(),
                _ => String::new(),
            };
            let name = self.project.item(item).map(|i| i.name.clone()).unwrap_or_default();
            let kind = match media {
                _ if sound => "audio",
                Some(m) if m.info.kind == MediaKind::Still => "still",
                _ => "video",
            };
            spans.sort_unstable();
            // pictures rendered side by side, and rendered twice for a two-pass encoding
            let mut joined: Vec<Span> = Vec::new();
            for (start, end) in spans {
                match joined.last_mut() {
                    Some(last) if start <= last.1 => last.1 = last.1.max(end),
                    _ => joined.push((start, end)),
                }
            }
            out.extend(joined.into_iter().map(|(start, end)| Damage {
                item: item.0,
                name: name.clone(),
                path: path.clone(),
                kind,
                start: self.timecode(start),
                end: self.timecode(end - Tick(1)),
                start_seconds: start.seconds(),
                end_seconds: end.seconds(),
            }));
        }
        out.sort_by(|a, b| a.start_seconds.total_cmp(&b.start_seconds));
        out
    }
}

/// The sources of one picture or one stretch of sound.
struct Watched<'a> {
    watch: &'a Watch,
    sources: &'a dyn SourceProvider,
    span: Span,
    sound: bool,
    asked: Mutex<BTreeSet<ItemId>>,
}

impl SourceProvider for Watched<'_> {
    fn source(&self, item: ItemId) -> Option<SharedSource> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).insert(item);
        let inner = self.sources.source(item)?;
        if inner.info().kind == MediaKind::Synthetic || inner.is_offline_slate() {
            return Some(inner);
        }
        let watched = |at| Arc::new(WatchedSource { inner: inner.clone(), item, at, notes: self.watch.notes.clone() }) as SharedSource;
        if !self.sound {
            return Some(watched(Arc::new(Mutex::new(self.span))));
        }
        let mut sounds = self.watch.sounds.lock().unwrap_or_else(PoisonError::into_inner);
        match sounds.get(&item) {
            Some((of, source)) if Arc::ptr_eq(of, &inner) => Some(source.clone()),
            _ => {
                let source = watched(self.watch.mixing.clone());
                sounds.insert(item, (inner, source.clone()));
                Some(source)
            }
        }
    }
    fn read_failure(&self, item: ItemId) -> Option<String> {
        self.sources.read_failure(item)
    }
}

/// A source whose damage is held over or silenced, and noted.
struct WatchedSource {
    inner: SharedSource,
    item: ItemId,
    /// The span of the film being rendered.
    at: Arc<Mutex<Span>>,
    notes: Arc<Notes>,
}

/// Whether `e` says that data is damaged, not that there is none or that it is still on its way.
fn damaged(e: &MediaError) -> bool {
    matches!(e, MediaError::Decode(_) | MediaError::Io(_)) && !pending::is_set()
}

impl WatchedSource {
    fn note(&self, sound: bool) {
        let span = *self.at.lock().unwrap_or_else(PoisonError::into_inner);
        self.notes.place(self.item, sound, span);
    }

    /// The picture `decode` gives for `req`, or in place of a damaged one the last good one.
    fn picture<T>(&self, req: FrameRequest, decode: impl Fn(FrameRequest) -> filmcraft_media::Result<T>) -> filmcraft_media::Result<T> {
        damage::take();
        let r = decode(req);
        let stood_in = damage::take();
        let failed = r.as_ref().is_err_and(damaged);
        let (info, t) = (self.inner.info(), req.time);
        // a photo lasts as long as its clip, and has no other picture to hold
        let still = info.kind == MediaKind::Still;
        if !(failed || stood_in) || (!still && (t < Tick::ZERO || t >= info.duration)) {
            return r;
        }
        self.note(false);
        let rate = info.frame_rate();
        if still || !failed || rate.frame_duration().0 <= 0 {
            return r;
        }
        match self.hold(rate.frame_at(t), &|frame| decode(FrameRequest { time: rate.tick_of(frame), ..req })) {
            Some(picture) => Ok(picture),
            None => r,
        }
    }

    /// The picture that stands in for the damaged one `frame`: the last good one before it, or the first
    /// good one of a file that starts damaged.
    fn hold<T>(&self, frame: i64, decode: &dyn Fn(i64) -> filmcraft_media::Result<T>) -> Option<T> {
        if let Some(held) = self.notes.held(self.item, frame) {
            return decode(held?).ok();
        }
        let before = (frame.saturating_sub(HOLD_BACK).max(0)..frame).rev();
        // from the first picture on: only then is there none before it
        let after = if frame <= HOLD_BACK { frame + 1..FIRST } else { 0..0 };
        let mut bad = vec![frame];
        let mut good = None;
        for k in before.chain(after) {
            match self.notes.held(self.item, k) {
                Some(_) if k > frame => continue,
                // what stands in for the one before, if anything does, stands in for this one
                Some(held) => {
                    good = held.map(|held| (held, None));
                    break;
                }
                None => {}
            }
            // (without the lock: decoding may take up another picture of this film meanwhile)
            match decode(k) {
                Ok(picture) => {
                    good = Some((k, Some(picture)));
                    break;
                }
                Err(_) => bad.push(k),
            }
        }
        let held = good.as_ref().map(|(k, _)| *k);
        let mut notes = self.notes.held.lock().unwrap_or_else(PoisonError::into_inner);
        notes.extend(bad.into_iter().map(|k| ((self.item, k), held)));
        drop(notes);
        let (k, picture) = good?;
        picture.or_else(|| decode(k).ok())
    }

    /// The sound `read` gives for `frames` samples from `start`, silent where it is damaged.
    fn sound(
        &self,
        start: i64,
        frames: usize,
        rate: u32,
        read: impl Fn(i64, usize) -> filmcraft_media::Result<AudioBuffer>,
    ) -> filmcraft_media::Result<AudioBuffer> {
        damage::take();
        let r = read(start, frames);
        let stood_in = damage::take();
        let failed = r.as_ref().is_err_and(damaged);
        let end = Tick::from_units(start.saturating_add(i64::try_from(frames).unwrap_or(i64::MAX)), i64::from(rate.max(1)));
        if !(failed || stood_in) || end <= Tick::ZERO || Tick::from_units(start, i64::from(rate.max(1))) >= self.inner.info().duration {
            return r;
        }
        self.note(true);
        if !failed {
            return r;
        }
        let mut out: Option<AudioBuffer> = None;
        for at in (0..frames).step_by(PIECE) {
            let n = PIECE.min(frames - at);
            let Ok(piece) = read(start.saturating_add(i64::try_from(at).unwrap_or(i64::MAX)), n) else { continue };
            let out = out.get_or_insert_with(|| AudioBuffer::silence(piece.sample_rate, piece.channels.len(), frames));
            for (dst, src) in out.channels.iter_mut().zip(&piece.channels) {
                dst.iter_mut().skip(at).zip(src).for_each(|(d, s)| *d = *s);
            }
        }
        out.map_or(r, Ok)
    }
}

impl MediaSource for WatchedSource {
    fn info(&self) -> &MediaInfo {
        self.inner.info()
    }
    fn video_frame(&self, req: FrameRequest) -> filmcraft_media::Result<Arc<VideoFrame>> {
        self.picture(req, |req| self.inner.video_frame(req))
    }
    fn video_frame_unturned(&self, req: FrameRequest) -> filmcraft_media::Result<(Arc<VideoFrame>, u8)> {
        self.picture(req, |req| self.inner.video_frame_unturned(req))
    }
    fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        self.sound(start, frames, sample_rate, |start, frames| self.inner.audio(start, frames, sample_rate))
    }
    fn audio_info(&self) -> Option<&AudioStreamInfo> {
        self.inner.audio_info()
    }
    fn is_offline_slate(&self) -> bool {
        self.inner.is_offline_slate()
    }
    fn still_orientation(&self) -> image::metadata::Orientation {
        self.inner.still_orientation()
    }
    fn audio_stream(&self, stream: usize, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<AudioBuffer> {
        self.sound(start, frames, sample_rate, |start, frames| self.inner.audio_stream(stream, start, frames, sample_rate))
    }
    fn raw_info(&self) -> Option<RawInfo> {
        self.inner.raw_info()
    }
    fn with_raw_settings(&self, settings: &RawSettings) -> Option<SharedSource> {
        self.inner.with_raw_settings(settings)
    }
    fn reel(&self) -> Option<String> {
        self.inner.reel()
    }
}
