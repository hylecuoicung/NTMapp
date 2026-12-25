//! Still images (PNG, JPEG, GIF, WebP, TIFF, BMP, Targa, DPX, OpenEXR, Radiance HDR, DNG camera raw, PSD, PhotoCraft) as media
//! sources. Animated PNG and GIF files open as movies instead ([`crate::animated`]); here they would
//! show their first frame.
//!
//! JPEG, PNG, WebP and TIFF stills (including the uncompressed / PackBits YCbCr TIFFs read by our
//! own decoder) are turned upright by their EXIF Orientation (a phone photo stored sideways
//! decodes with its size swapped), so everything downstream sees the picture as the camera meant
//! it. DNG and the other formats ignore it.
//!
//! NTMapp: a still is decoded as its file is opened, and its picture then stays in memory only
//! while all the stills of the process have room together ([`STILL_BUDGET`]). The one that was not
//! shown for longest goes first and is read from its file again the next time it is shown.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use filmcraft_frame::VideoFrame;
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, Tick};
use image::ImageDecoder;
use image::metadata::Orientation;

use crate::reader::{Reopen, SharedReader, read_range};
use crate::turns::{Turn, Turns};
use crate::{FrameCache, FrameRequest, MediaError, MediaInfo, MediaKind, MediaSource, Result, VideoStreamInfo};

pub mod dng;
pub mod exr;
pub mod hdr;
mod pcraft;
pub mod psd;
mod ycbcr_tiff;

/// Default still duration (Premiere's preference default is 5 seconds).
pub const DEFAULT_STILL_DURATION: Tick = Tick(5 * TICKS_PER_SECOND);

/// Whether `b` (the contents of the file `name`) is a still image we decode.
pub fn sniff(name: &str, b: &[u8]) -> bool {
    crate::dpx::sniff(b)
        || hdr::sniff(b)
        || pcraft::sniff(name, b)
        || psd::sniff(b)
        || crate::tga::sniff(name, b)
        || b.starts_with(b"\x89PNG")
        || b.starts_with(&[0xFF, 0xD8, 0xFF])
        || b.starts_with(b"GIF8")
        || (b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP")
        || b.starts_with(b"II*\0")
        || b.starts_with(b"MM\0*")
        || b.starts_with(b"BM")
}

/// A decoded picture: straight-alpha RGBA8, top row first.
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Whether any pixel is not fully opaque.
    pub has_alpha: bool,
    /// The EXIF Orientation the decoder applied to turn the stored picture upright
    /// (`NoTransforms` when the format ignores it or none was present): the mapping
    /// from stored pixel coordinates to these pixels.
    pub orientation: Orientation,
}

/// Decode a still image file. Targa and PhotoCraft bundles also use the file name.
pub fn decode_raster(name: &str, bytes: &[u8]) -> Result<Raster> {
    if crate::dpx::sniff(bytes) {
        return crate::dpx::decode(name, bytes);
    }
    if crate::tga::sniff(name, bytes) {
        return crate::tga::decode(name, bytes);
    }
    if psd::sniff(bytes) {
        return psd::decode(name, bytes);
    }
    if ycbcr_tiff::sniff(bytes) {
        return ycbcr_tiff::decode(name, bytes);
    }
    if pcraft::sniff(name, bytes) {
        return pcraft::decode(name, bytes);
    }
    check_pixel_count(name, bytes)?;
    let orientation = exif_orientation(bytes);
    let mut img = image::load_from_memory(bytes).map_err(|e| MediaError::Decode(format!("{name}: {e}")))?;
    let has_alpha = img.color().has_alpha();
    img.apply_orientation(orientation);
    let rgba = img.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(Raster { width, height, rgba: rgba.into_raw(), has_alpha, orientation })
}

/// Most pixels a decoded still may have: 1 GiB of RGBA, as the other raster decoders allow. The
/// image crate's own allocation limit covers the native decode only, not the RGBA copy made after it.
const MAX_PIXELS: u64 = 1 << 28;

/// Refuse a picture whose header (read without decoding pixels) declares more than [`MAX_PIXELS`].
fn check_pixel_count(name: &str, bytes: &[u8]) -> Result<()> {
    let dims = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok().and_then(|r| r.into_decoder().ok()).map(|d| d.dimensions());
    match dims {
        Some((w, h)) if u64::from(w) * u64::from(h) > MAX_PIXELS => Err(MediaError::Unsupported(format!("{name}: picture of {w} x {h} pixels is too large"))),
        _ => Ok(()),
    }
}

/// The EXIF Orientation of a JPEG, PNG, WebP or TIFF, from its headers alone (no pixels are
/// decoded; the probe's copy of the file is gone before the real decode starts). A missing,
/// unknown or unreadable value means no transform: a damaged tag never fails an import.
fn exif_orientation(bytes: &[u8]) -> Orientation {
    let probe = || image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?.orientation().ok();
    probe().unwrap_or(Orientation::NoTransforms)
}

/// Whether `orientation` turns the picture onto its side (the four transposing EXIF
/// values), so the size it reports is the stored size swapped.
fn transposes(orientation: Orientation) -> bool {
    matches!(orientation, Orientation::Rotate90 | Orientation::Rotate90FlipH | Orientation::Rotate270 | Orientation::Rotate270FlipH)
}

/// The size [`StillSource::decode`] would report for the still `name` in `bytes`, and
/// the orientation its decoder would apply, read from the file's headers alone: no
/// picture is decoded and nothing is retained, so a caller that only needs to compare
/// geometry (the engine's load-time still migration) never pays for a decode. The
/// dispatch mirrors the open path, format by format, and each format's answer comes
/// from the same header its decoder reads. `None` when the file is not a still we
/// open or its geometry cannot be read without decoding: Radiance HDR, whose
/// resolution line only its decoder reads. An HDR picture is never turned by its
/// decoder, so its stored size is the size an import recorded; skipping it here can
/// only miss a file that changed size on disk after it was imported. PhotoCraft's dimensions
/// come from its embedded PNG, which requires opening the bundle.
pub fn probe_geometry(name: &str, bytes: &[u8]) -> Option<(u32, u32, Orientation)> {
    if exr::sniff(bytes) {
        return exr::geometry(name, bytes);
    }
    if hdr::sniff(bytes) || pcraft::sniff(name, bytes) {
        return None;
    }
    if dng::sniff(bytes) {
        return dng::geometry(bytes);
    }
    if crate::dpx::sniff(bytes) {
        return crate::dpx::geometry(bytes);
    }
    if crate::tga::sniff(name, bytes) {
        return crate::tga::geometry(bytes);
    }
    if psd::sniff(bytes) {
        return psd::geometry(bytes);
    }
    if ycbcr_tiff::sniff(bytes) {
        return ycbcr_tiff::geometry(bytes);
    }
    if !sniff(name, bytes) {
        return None;
    }
    // The remaining formats decode through the image crate: dimensions and EXIF
    // Orientation from its headers, under the same pixel ceiling the decode enforces.
    if check_pixel_count(name, bytes).is_err() {
        return None;
    }
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    let orientation = exif_orientation(bytes);
    let (w, h) = if transposes(orientation) { (h, w) } else { (w, h) };
    Some((w, h, orientation))
}

/// Bounded `Read + Seek` adapter over a [`crate::ByteReader`], capping cumulative bytes
/// read so a damaged header cannot force an unbounded read.
struct BoundedReader<'a> {
    inner: &'a dyn crate::ByteReader,
    pos: u64,
    remaining: u64,
}

impl<'a> BoundedReader<'a> {
    fn new(inner: &'a dyn crate::ByteReader, budget: u64) -> Self {
        Self { inner, pos: 0, remaining: budget }
    }
}

impl std::io::Read for BoundedReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let avail = self.inner.len().saturating_sub(self.pos);
        let want = (buf.len() as u64).min(avail).min(self.remaining) as usize;
        if want == 0 {
            return if avail == 0 { Ok(0) } else { Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "still header probe exceeded read budget")) };
        }
        self.inner.read_at(self.pos, &mut buf[..want])?;
        self.pos += want as u64;
        self.remaining -= want as u64;
        Ok(want)
    }
}

impl std::io::Seek for BoundedReader<'_> {
    fn seek(&mut self, style: std::io::SeekFrom) -> std::io::Result<u64> {
        let len = self.inner.len();
        let next = match style {
            std::io::SeekFrom::Start(n) => i128::from(n),
            std::io::SeekFrom::End(n) => i128::from(len) + i128::from(n),
            std::io::SeekFrom::Current(n) => i128::from(self.pos) + i128::from(n),
        };
        if next < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = u64::try_from(next).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek overflow"))?;
        Ok(self.pos)
    }
}

/// Like [`probe_geometry`], reading only bounded header bytes from `r` instead of
/// requiring the whole file in memory. Large stills (e.g. >64 MiB uncompressed TIFFs,
/// even with an IFD at the end of the file) are probed via `Read + Seek` without
/// reading pixel data or rejecting by total file size.
pub fn probe_geometry_reader(name: &str, r: &dyn crate::ByteReader) -> Option<(u32, u32, Orientation)> {
    const SNIFF_MAX: u64 = 64 * 1024;
    const HEADER_PREFIX_MAX: u64 = 1024 * 1024;
    const HEADER_READ_BUDGET: u64 = 16 * 1024 * 1024;

    let len = r.len();
    if len <= SNIFF_MAX {
        let mut buf = vec![0u8; usize::try_from(len).ok()?];
        r.read_at(0, &mut buf).ok()?;
        return probe_geometry(name, &buf);
    }

    let mut prefix = vec![0u8; SNIFF_MAX as usize];
    r.read_at(0, &mut prefix).ok()?;
    if hdr::sniff(&prefix) || pcraft::sniff(name, &prefix) {
        return None;
    }
    if exr::sniff(&prefix)
        || dng::sniff(&prefix)
        || crate::dpx::sniff(&prefix)
        || crate::tga::sniff(name, &prefix)
        || psd::sniff(&prefix)
        || ycbcr_tiff::sniff(&prefix)
    {
        let cap = usize::try_from(len.min(HEADER_PREFIX_MAX)).ok()?;
        if cap > prefix.len() {
            prefix.resize(cap, 0);
            r.read_at(0, &mut prefix).ok()?;
        }
        return probe_geometry(name, &prefix);
    }
    if !sniff(name, &prefix) {
        return None;
    }

    let mut dec =
        image::ImageReader::new(std::io::BufReader::new(BoundedReader::new(r, HEADER_READ_BUDGET))).with_guessed_format().ok()?.into_decoder().ok()?;
    let (w, h) = dec.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    let orientation = dec.orientation().ok().unwrap_or(Orientation::NoTransforms);
    let (w, h) = if transposes(orientation) { (h, w) } else { (w, h) };
    Some((w, h, orientation))
}

/// NTMapp: from upstream #2564. What the decoded stills of the process hold together by default.
/// Each used to keep its picture for as long as its project was open (96 MB for a photo of 24
/// megapixels, 384 MB for a camera raw), so a few hundred photos ran the machine out of memory.
pub const STILL_BUDGET: usize = 1 << 30;

/// Stills asked for this recently are in the picture being shown or exported.
const IN_USE: Duration = Duration::from_secs(2);

/// Decoded stills, by still and reduced-resolution level (0 is the full size).
type StillCache = FrameCache<(u64, u8)>;

static CACHE: LazyLock<Arc<StillCache>> = LazyLock::new(|| Arc::new(FrameCache::new(STILL_BUDGET).keeping_in_use(IN_USE)));
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
/// The stills being decoded again.
static DECODING: LazyLock<Turns<u64>> = LazyLock::new(Turns::default);

/// Bytes of decoded stills held right now (`perf.stats`).
pub fn cached_bytes() -> usize {
    CACHE.bytes()
}

/// What the decoded stills may hold together (`perf.stats`).
pub fn budget_bytes() -> usize {
    CACHE.budget()
}

/// Let the decoded stills hold `bytes` together, on a machine with much memory.
pub fn set_budget(bytes: usize) {
    CACHE.set_budget(bytes);
}

/// Whether a still of this codec ([`VideoStreamInfo::codec`]) is decoded by the thread that asks
/// for it alone. The decoders of the others share the work out on the pool.
pub fn decodes_on_one_thread(codec: &str) -> bool {
    !matches!(codec, "EXR" | "PSD" | "PCRAFT" | dng::CODEC)
}

/// Where a still is read from when its picture is wanted again.
#[derive(Clone)]
pub enum Original {
    /// Its file, not kept open between the reads.
    File(Reopen),
    /// A reader that is no file with a path.
    Reader(SharedReader),
    /// All of the file, from a host that gave no more than that.
    Bytes(Arc<[u8]>),
}

impl Original {
    pub(crate) fn of(reader: &SharedReader) -> Self {
        reader.reopen().map_or_else(|| Original::Reader(reader.clone()), Original::File)
    }

    /// All bytes of the file `name`, as it is now.
    fn read(&self, name: &str) -> Result<Arc<[u8]>> {
        let whole = |r: &SharedReader| read_range(&**r, 0, usize::try_from(r.len()).unwrap_or(usize::MAX)).map(Arc::from);
        match self {
            Original::File(open) => open().and_then(|r| whole(&r)),
            Original::Reader(r) => whole(r),
            Original::Bytes(bytes) => return Ok(bytes.clone()),
        }
        .map_err(|e| MediaError::Io(format!("{name}: {e}")))
    }
}

/// The pictures of one still in the cache that all of them share.
struct Pictures {
    id: u64,
    original: Original,
    cache: Arc<StillCache>,
}

impl Pictures {
    /// Those of the still read from `original`, whose full-size picture is `full`.
    fn new(original: Original, full: Arc<VideoFrame>, cache: Arc<StillCache>) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        cache.insert((id, 0), full);
        Self { id, original, cache }
    }

    /// The picture at `level`, made of the file by `decode` when it is not in memory. When that
    /// runs on this thread `alone`, one thread does it for all that ask.
    fn get(&self, name: &str, level: u8, alone: bool, decode: impl Fn(&[u8]) -> Result<Arc<VideoFrame>>) -> Result<Arc<VideoFrame>> {
        let mut turn = None;
        loop {
            if let Some(frame) = self.cache.get(&(self.id, level)) {
                return Ok(frame);
            }
            if !alone || turn.is_some() {
                break;
            }
            turn = match DECODING.take(self.id) {
                Turn::Done => None,
                mine_or_late => Some(mine_or_late),
            };
        }
        let frame = decode(&self.original.read(name)?)?;
        self.cache.insert((self.id, level), frame.clone());
        Ok(frame)
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.cache.retain(|(id, _)| *id != self.id);
    }
}

pub struct StillSource {
    info: MediaInfo,
    picture: Picture,
    /// The EXIF Orientation the decoder applied to this picture (see [`Raster::orientation`]).
    orientation: Orientation,
}

enum Picture {
    /// Not known to be in a file, so it could not be read again.
    Held(Arc<VideoFrame>),
    /// In memory while there is room, else read from its file.
    Shared(Pictures),
}

impl StillSource {
    /// A still that shows `frame`, holding it.
    fn held(info: MediaInfo, frame: VideoFrame) -> Self {
        Self { info, picture: Picture::Held(Arc::new(frame)), orientation: Orientation::NoTransforms }
    }

    /// Open the still that `bytes`, the whole file `name`, hold. Its picture is read from
    /// `original` again when the stills had no room to keep it.
    pub fn open(name: &str, bytes: &[u8], original: Original) -> Result<Self> {
        Self::decode(name, bytes).map(|still| still.sharing(original, CACHE.clone()))
    }

    fn sharing(mut self, original: Original, cache: Arc<StillCache>) -> Self {
        if let Picture::Held(frame) = &self.picture {
            self.picture = Picture::Shared(Pictures::new(original, frame.clone(), cache));
        }
        self
    }

    /// Decode a still and hold its picture.
    pub fn decode(name: &str, bytes: &[u8]) -> Result<Self> {
        if exr::sniff(bytes) {
            return exr::still(name, bytes);
        }
        if hdr::sniff(bytes) {
            return hdr::still(name, bytes);
        }
        let r = decode_raster(name, bytes)?;
        Ok(Self::from_rgba(name, r.width, r.height, r.rgba, r.has_alpha, bytes.len() as u64).with_orientation(r.orientation))
    }

    /// Record the orientation the decoder applied; `from_rgba` pictures are already
    /// upright, so they keep `NoTransforms`.
    fn with_orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn from_rgba(name: &str, w: u32, h: u32, rgba: Vec<u8>, has_alpha: bool, file_size: u64) -> Self {
        let codec = name.rsplit('.').next().unwrap_or("image").to_ascii_uppercase();
        let info = MediaInfo {
            name: name.to_string(),
            kind: MediaKind::Still,
            duration: DEFAULT_STILL_DURATION,
            video: Some(VideoStreamInfo {
                width: w,
                height: h,
                frame_rate: FrameRate::FPS_29_97,
                par: (1, 1),
                codec,
                pixel_format: if has_alpha { "RGBA 8-bit".into() } else { "RGB 8-bit".into() },
                color: filmcraft_color::ColorInfo::SRGB_FULL,
                has_alpha,
                bitrate: None,
                hdr: None,
                color_assumed: None,
                dolby_vision: None,
                dolby_vision_switches: false,
            }),
            audio_streams: Vec::new(),
            container: "Image".into(),
            start_timecode: None,
            drop_frame_timecode: false,
            file_size: Some(file_size),
        };
        Self::held(info, VideoFrame::rgba8(w, h, rgba))
    }
}

impl MediaSource for StillSource {
    fn info(&self) -> &MediaInfo {
        &self.info
    }
    fn still_orientation(&self) -> Orientation {
        self.orientation
    }
    fn video_frame(&self, _req: FrameRequest) -> Result<Arc<VideoFrame>> {
        let pictures = match &self.picture {
            Picture::Held(frame) => return Ok(frame.clone()),
            Picture::Shared(pictures) => pictures,
        };
        let alone = self.info.video.as_ref().is_some_and(|v| decodes_on_one_thread(&v.codec));
        pictures.get(&self.info.name, 0, alone, |bytes| Self::decode(&self.info.name, bytes)?.video_frame(FrameRequest::full(Tick::ZERO)))
    }
    fn audio(&self, _start: i64, _frames: usize, _sample_rate: u32) -> Result<filmcraft_frame::AudioBuffer> {
        Err(MediaError::NoStream("audio"))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    const PIXELS: usize = 8 * 6 * 4;

    fn png(shade: u8) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(8, 6, image::Rgba([shade, shade, shade, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// A photo of one shade in `cache`, and how often its file was read again.
    fn photo(shade: u8, cache: &Arc<StillCache>) -> (StillSource, Arc<AtomicUsize>) {
        let (bytes, reads) = (png(shade), Arc::new(AtomicUsize::new(0)));
        let (file, count) = (Arc::<[u8]>::from(bytes.clone()), reads.clone());
        let open: Reopen = Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            // long enough for the frames that ask at once to meet
            std::thread::sleep(Duration::from_millis(30));
            Ok(Arc::new(crate::reader::MemReader(file.clone())))
        });
        (StillSource::decode("a.png", &bytes).unwrap().sharing(Original::File(open), cache.clone()), reads)
    }

    fn shade(s: &StillSource) -> u8 {
        s.video_frame(FrameRequest::full(Tick::ZERO)).unwrap().to_rgba8()[0]
    }

    /// The photos of a project hold no more than the budget together, whatever their number, and
    /// one that had to go is read from its file again when it is shown.
    #[test]
    fn photos_share_a_budget_and_are_read_again_when_shown() {
        let cache: Arc<StillCache> = Arc::new(FrameCache::new(PIXELS * 5 / 2));
        let photos: Vec<_> = (0..20).map(|i| photo(i * 10, &cache)).collect();
        assert!(cache.bytes() <= cache.budget(), "{} bytes", cache.bytes());
        assert_eq!(photos.iter().map(|(p, _)| shade(p)).collect::<Vec<_>>(), (0..20).map(|i| i * 10).collect::<Vec<u8>>());
        assert!(cache.bytes() <= cache.budget(), "{} bytes", cache.bytes());
        // the last one shown is still there
        let (last, reads) = &photos[19];
        let before = reads.load(Ordering::SeqCst);
        assert_eq!((shade(last), reads.load(Ordering::SeqCst)), (190, before));
        // and those of a closed project are gone
        drop(photos);
        assert_eq!(cache.bytes(), 0);
    }

    /// The next frames of an export all show the same photo: one of them decodes it for the others.
    #[test]
    fn frames_that_ask_at_once_decode_a_photo_once() {
        let cache: Arc<StillCache> = Arc::new(FrameCache::new(PIXELS));
        let ((a, reads), _b) = (photo(50, &cache), photo(60, &cache));
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        let at_once = std::sync::Barrier::new(8);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    at_once.wait();
                    assert_eq!(shade(&a), 50);
                });
            }
        });
        assert_eq!(reads.load(Ordering::SeqCst), 1);
    }

    /// A photo does not keep its file open, or another program could not save over it (Windows),
    /// and shows what the file holds by the time it is read again.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_photo_leaves_its_file_to_other_programs() {
        let dir = std::env::temp_dir().join(format!("filmcraft-still-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        std::fs::write(&path, png(70)).unwrap();
        let reader: SharedReader = Arc::new(crate::reader::FileReader::open(&path).unwrap());
        let cache: Arc<StillCache> = Arc::new(FrameCache::new(PIXELS));
        let a = StillSource::decode("a.png", &png(70)).unwrap().sharing(Original::of(&reader), cache.clone());
        assert_eq!(Arc::strong_count(&reader), 1, "the photo holds the open file");
        drop(reader);
        std::fs::write(dir.join("new.png"), png(80)).unwrap();
        std::fs::rename(dir.join("new.png"), &path).unwrap();
        assert_eq!(shade(&a), 70, "in memory");
        let _b = photo(60, &cache);
        assert_eq!(shade(&a), 80);
        std::fs::remove_dir_all(&dir).unwrap();
        // gone and out of memory: an error, not a picture of nothing
        let _c = photo(60, &cache);
        assert!(matches!(a.video_frame(FrameRequest::full(Tick::ZERO)), Err(MediaError::Io(_))));
    }
}
