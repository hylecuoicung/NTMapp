//! NTMapp: cuts that come from other editors and go to them, through the commands: the frame rate of an
//! EDL, a document that cannot be opened, and the captions beside the XML for Premiere Pro.

use std::path::Path;

use filmcraft_media::DemoScene;
use filmcraft_time::FrameRate;
use serde_json::{Value, json};

use crate::Session;
use crate::media_test_util::{make_movie_at, session_with, tmp_dir};

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The rate and the clip lengths in frames of the open sequence's V1.
fn cut(s: &Session) -> (FrameRate, Vec<i64>) {
    let q = s.active_sequence().unwrap();
    let rate = q.settings.frame_rate;
    (rate, q.video_tracks[0].items.iter().map(|c| rate.frame_at(c.duration)).collect())
}

/// A list that does not say its rate opened at 24 fps whatever it was cut at. It goes by its footage,
/// then by the open sequence, and `fps` says it.
#[test]
fn an_edl_that_does_not_say_its_rate_goes_by_its_footage() {
    let d = tmp_dir("edl-rate");
    make_movie_at(&d.join("shot.mov"), DemoScene::Aurora, 64, 36, FrameRate::FPS_25, 125, 0);
    let list = |clip: &str| {
        format!("TITLE: T\nFCM: NON-DROP FRAME\n\n001  A        V     C        00:00:00:00 00:00:04:02 01:00:00:00 01:00:04:02\n* FROM CLIP NAME: {clip}\n")
    };
    let (here, gone) = (d.join("here.edl"), d.join("gone.edl"));
    std::fs::write(&here, list("shot.mov")).unwrap();
    std::fs::write(&gone, list("missing.mov")).unwrap();
    for command in ["file.import", "file.open"] {
        let run = |s: &mut Session, path: &Path, fps: Option<f64>| {
            let mut p = json!({"path": text(path)});
            if let Some(fps) = fps {
                p["fps"] = json!(fps);
            }
            s.execute(command, p).unwrap()
        };
        let mut s = Session::default();
        let r = run(&mut s, &here, None);
        assert_eq!(cut(&s), (FrameRate::FPS_25, vec![102]), "{command}: as its footage");
        assert!(r.to_string().contains("25 fps"), "{command}: it says so: {r}");
        run(&mut s, &gone, None);
        assert_eq!(cut(&s), (FrameRate::FPS_25, vec![102]), "{command}: as the sequence that was open");
        run(&mut s, &here, Some(23.976));
        assert_eq!(cut(&s), (FrameRate::FPS_23_976, vec![98]), "{command}: as told");
        run(&mut Session::default(), &gone, None);
        assert!(s.execute(command, json!({"path": text(&here), "fps": -1})).is_err(), "{command}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// Open Project on a document whose embedded sound cannot be written next to it says so and leaves
/// the open project alone: it closed it and left an empty one named after the document.
#[test]
fn open_project_keeps_the_open_project_when_the_embedded_sound_cannot_be_written() {
    let d = tmp_dir("open-aaf-refused");
    let movie = d.join("a.mov");
    make_movie_at(&movie, DemoScene::Aurora, 64, 36, FrameRate::FPS_24, 48, 0);
    let (mut s, _, _) = session_with(&[&movie]);
    let document = d.join("cut.aaf");
    s.execute("file.exportAaf", json!({"path": text(&document), "audio": "embedded"})).unwrap();
    // where the sound would go: a file has the name of its folder
    let mut probe = Session::default();
    let r = probe.execute("file.import", json!({"path": text(&document)})).unwrap();
    let mut sound = probe.project.items.values().filter_map(|i| match &i.as_media()?.media {
        filmcraft_project::MediaRef::File { path } if path.ends_with(".wav") => Some(std::path::PathBuf::from(path)),
        _ => None,
    });
    let sound = sound.next_back().unwrap_or_else(|| panic!("no embedded sound: {r}"));
    let folder = sound.parent().unwrap();
    assert_ne!(folder, d.as_path(), "it goes into a folder of its own");
    std::fs::remove_dir_all(folder).unwrap();
    std::fs::write(folder, b"in the way").unwrap();

    s.execute("sequence.addEdit", json!({"seconds": 0.5})).unwrap();
    let before = s.project.clone();
    let revision = s.revision;
    let e = s.execute("file.open", json!({"path": text(&document), "force": true})).unwrap_err().to_string();
    assert!(e.contains(".wav"), "{e}");
    assert_eq!(*s.project, *before);
    assert_eq!(s.revision, revision);
    assert!(s.is_dirty() && s.is_enabled("edit.undo"), "its unsaved change can still be undone");

    // and once there is room it opens
    std::fs::remove_file(folder).unwrap();
    s.execute("file.open", json!({"path": text(&document), "force": true})).unwrap();
    assert_eq!(s.project.name, "cut");
    assert!(sound.exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// Captions have no place in the XML: they are in an SRT file beside it, which never replaces another
/// file, and the export says so.
#[test]
fn the_export_for_premiere_writes_the_captions_beside_the_xml() {
    let d = tmp_dir("premiere-captions");
    let movie = d.join("a.mov");
    make_movie_at(&movie, DemoScene::Aurora, 64, 36, FrameRate::FPS_24, 48, 0);
    let (mut s, _, _) = session_with(&[&movie]);
    let xml = d.join("cut.xml");
    let export = |s: &mut Session| s.execute("file.exportPremiere", json!({"path": text(&xml)})).unwrap();
    assert_eq!(export(&mut s)["captions"], Value::Null, "none without captions");
    assert!(!d.join("cut.srt").exists());

    s.execute("captions.add", json!({"text": "Xin chào", "seconds": 0.5, "durationSeconds": 1.0})).unwrap();
    std::fs::write(d.join("cut.srt"), "written by hand").unwrap();
    s.drain_events();
    let r = export(&mut s);
    // the menus show no answer of a command: its notes are in the Events panel, and a message says so
    let toasts =
        s.drain_events().into_iter().filter(|e| matches!(e, crate::Event::Toast { error: false, message } if message.starts_with("cut.xml: "))).count();
    assert_eq!(toasts, 1);
    assert!(s.log.entries.iter().any(|e| e.message.starts_with("cut.xml: ") && e.message.contains("cut (2).srt")), "{r}");
    let file = text(&d.join("cut (2).srt"));
    assert_eq!(r["captions"], json!([file]), "{r}");
    assert_eq!(std::fs::read_to_string(d.join("cut.srt")).unwrap(), "written by hand");
    let srt = std::fs::read_to_string(&file).unwrap();
    assert!(srt.contains("00:00:00,500 --> 00:00:01,500") && srt.contains("Xin chào"), "{srt}");
    assert!(r["report"].to_string().contains("cut (2).srt"), "{r}");
    // the same captions once more are the same file
    std::fs::rename(d.join("cut (2).srt"), d.join("cut.srt")).unwrap();
    assert_eq!(export(&mut s)["captions"], json!([text(&d.join("cut.srt"))]));
    assert!(!d.join("cut (2).srt").exists());
    let _ = std::fs::remove_dir_all(&d);
}
