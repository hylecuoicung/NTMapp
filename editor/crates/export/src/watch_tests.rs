//! NTMapp: exports of footage that is damaged or that can't be read any more ([`crate::watch`]).

use super::*;
use crate::tests::project;
use filmcraft_media::generators::GeneratorSource;
use filmcraft_media::{DemoScene, FrameRequest, Generator, MediaInfo, MediaKind, MediaSource, SharedSource};
use filmcraft_project::ItemKind;

/// A film clip whose pictures `lost` don't decode, or that has the last good one there itself
/// (`repaired`), and whose sound from `lost` samples on for as many is damaged.
struct Film {
    scene: GeneratorSource,
    info: MediaInfo,
    pictures: std::ops::Range<i64>,
    samples: std::ops::Range<i64>,
    repaired: bool,
}

impl MediaSource for Film {
    fn info(&self) -> &MediaInfo {
        &self.info
    }
    fn video_frame(&self, req: FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
        let rate = FrameRate::FPS_24;
        if !self.pictures.contains(&rate.frame_at(req.time)) {
            return self.scene.video_frame(req);
        }
        if !self.repaired {
            return Err(filmcraft_media::MediaError::Decode("damaged".into()));
        }
        self.scene.video_frame(FrameRequest { time: rate.tick_of(self.pictures.start - 1), ..req })
    }
    fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
        let end = start + frames as i64;
        if start < self.samples.end && end > self.samples.start && !self.repaired {
            return Err(filmcraft_media::MediaError::Decode("damaged".into()));
        }
        self.scene.audio(start, frames, sample_rate)
    }
}

/// The test project with a [`Film`] in place of its two clips' media.
fn film(repaired: bool) -> (Arc<Project>, ItemId, impl Fn(ItemId) -> Option<SharedSource> + Sync) {
    film_of(MediaKind::Movie, 10..15, repaired)
}

fn film_of(kind: MediaKind, pictures: std::ops::Range<i64>, repaired: bool) -> (Arc<Project>, ItemId, impl Fn(ItemId) -> Option<SharedSource> + Sync) {
    let (mut p, seq, _) = project();
    let project = Arc::make_mut(&mut p);
    let scene = GeneratorSource::new(Generator::Demo(DemoScene::Aurora), 320, 180, FrameRate::FPS_24, Tick::from_seconds_f64(2.0));
    let info = MediaInfo { kind, name: "film.mov".into(), ..scene.info().clone() };
    for item in project.items.values_mut() {
        if let ItemKind::Media(m) = &mut item.kind {
            m.info = info.clone();
            item.name = "film.mov".into();
        }
    }
    let film: SharedSource = Arc::new(Film { scene, info, pictures, samples: 24_000..30_000, repaired });
    (p, seq, move |_| Some(film.clone()))
}

fn settings(format: Format, name: &str) -> ExportSettings {
    let folder = std::env::temp_dir().join(format!("fc-export-watch-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    ExportSettings { format, path: folder.join(name).to_string_lossy().into_owned(), ..Default::default() }
}

/// The film went black where its footage is damaged, and nobody was told.
#[test]
fn a_damaged_picture_holds_the_last_good_one_and_is_listed() {
    for threads in [1, 5] {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        let run = |repaired: bool| {
            let (p, seq, film) = film(repaired);
            let settings = ExportSettings { include_audio: false, ..settings(Format::ProRes, &format!("held-{threads}-{repaired}.mov")) };
            let report = pool.install(|| export(&p, seq, &settings, &film, &Progress::default())).unwrap();
            (std::fs::read(&settings.path).unwrap(), report.damaged)
        };
        let ((damaged, places), (whole, none)) = (run(false), run(true));
        assert!(damaged == whole, "{threads} threads: the last good picture stands in");
        assert_eq!(none, []);
        assert_eq!(places.len(), 1, "{places:?}");
        let place = &places[0];
        assert_eq!((place.name.as_str(), place.kind), ("film.mov", "video"));
        assert_eq!((place.start.as_str(), place.end.as_str()), ("00:00:00:10", "00:00:00:14"));
    }
}

/// A photo that another program was saving when the export read it again was missing from the film, and
/// nobody was told.
#[test]
fn a_photo_that_does_not_decode_is_listed() {
    let (p, seq, photo) = film_of(MediaKind::Still, 0..i64::MAX, false);
    let settings = ExportSettings { include_audio: false, ..settings(Format::ProRes, "photo.mov") };
    let places = export(&p, seq, &settings, &photo, &Progress::default()).unwrap().damaged;
    assert_eq!(places.len(), 1, "{places:?}");
    assert_eq!((places[0].name.as_str(), places[0].kind), ("film.mov", "still"));
    assert_eq!(places[0].to_string(), "film.mov: damaged picture from 00:00:00:00 to 00:00:00:23: it is missing there");
}

#[test]
fn damaged_sound_is_silent_only_where_it_is_damaged_and_is_listed() {
    let run = |repaired: bool| {
        let (p, seq, film) = film(repaired);
        let settings = settings(Format::Wav, &format!("silent-{repaired}.wav"));
        let report = export(&p, seq, &settings, &film, &Progress::default()).unwrap();
        let sound = filmcraft_media::open_bytes("x.wav", std::fs::read(&settings.path).unwrap().into(), &[]).unwrap();
        (sound.audio(0, 48_000, 48_000).unwrap().channels[0].clone(), report.damaged)
    };
    let ((damaged, places), (whole, none)) = (run(false), run(true));
    assert_eq!(none, []);
    assert!(!places.is_empty() && places.iter().all(|place| place.kind == "audio" && place.name == "film.mov"), "{places:?}");
    assert!(damaged[24_100..29_900].iter().all(|x| x.abs() < 1e-4), "silence in the damage");
    // the mixer's fades and the pieces it is read in stay near it
    assert!(damaged[..22_000] == whole[..22_000] && damaged[32_000..] == whole[32_000..], "the sound around it stays");
    assert!(whole[24_100..29_900].iter().any(|x| x.abs() > 1e-3));
}

/// A provider that gave up on its file.
struct GaveUp<F>(F);

impl<F: Fn(ItemId) -> Option<SharedSource> + Sync> SourceProvider for GaveUp<F> {
    fn source(&self, item: ItemId) -> Option<SharedSource> {
        (self.0)(item)
    }
    fn read_failure(&self, _: ItemId) -> Option<String> {
        Some("the network path was not found".into())
    }
}

#[test]
fn a_file_given_up_on_ends_the_export_of_every_format() {
    for (format, name) in [
        (Format::ProRes, "lost.mov"),
        (Format::H264, "lost.mp4"),
        (Format::Gif, "lost.gif"),
        (Format::PngSequence, "lost.png"),
        (Format::Wav, "lost.wav"),
        (Format::Mp3, "lost.mp3"),
        (Format::Aac, "lost.m4a"),
    ] {
        let (p, seq, film) = film(true);
        let settings = settings(format, name);
        let failed = export(&p, seq, &settings, &GaveUp(film), &Progress::default()).unwrap_err().to_string();
        assert_eq!(failed, "film.mov could not be read at 00:00:00:00: the network path was not found", "{name}");
        assert!(!std::path::Path::new(&settings.path).exists(), "{name}: no film is left behind");
    }
}
