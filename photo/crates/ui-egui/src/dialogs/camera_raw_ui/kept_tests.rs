//! NTMapp: what the user set in RAW Develop outlives a step that is refused, cancelled or failed; raws opened together
//! get their steps one after the other; work on a raw that waits for the dialog is not thrown away.

use super::*;
use photocraft_engine::jobs::{JobEvent, JobId, JobOutcome};
use serde_json::json;

/// A grey layer, as pixels or as a Smart Object, `side` pixels square.
fn grey(side: u32, smart: bool) -> (Box<PhotocraftApp>, egui::Context) {
    let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), Default::default());
    let ctx = app.ctx().clone();
    app.run("file.new", json!({"width": side, "height": side})).unwrap();
    app.run("layer.new.layer", json!({})).unwrap();
    app.run("edit.fill", json!({"color": "#808080"})).unwrap();
    if smart {
        app.run("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
        app.run("filter.cameraRaw", json!({"contrast": 10})).unwrap();
    }
    (app, ctx)
}

/// Opens RAW Develop on the layer, or on its Smart Filter.
fn open_on(app: &mut PhotocraftApp, ctx: &egui::Context, smart: bool) {
    let layer = app.session.active().unwrap().active_layer.unwrap();
    let params = if smart { json!({"smartFilter": {"layer": layer.0, "index": 0}}) } else { json!({}) };
    menu(app, ctx, "filter.cameraRaw", &params).unwrap().unwrap();
}

/// OK with contrast 40 as a background job.
fn ok_in_background(app: &mut PhotocraftApp, ctx: &egui::Context) -> JobId {
    menu(app, ctx, "filter.cameraRaw", &json!({"ui": {"set": {"contrast": 40}}})).unwrap().unwrap();
    app.background_jobs = true;
    let reply = menu(app, ctx, "filter.cameraRaw", &json!({"ui": {"commit": true}})).unwrap().unwrap();
    app.background_jobs = false;
    assert!(app.raw.is_none(), "OK closed the window");
    crate::jobs_ui::pending_job(&reply).expect("the step runs as a job")
}

fn cancel_ui(app: &mut PhotocraftApp, ctx: &egui::Context) {
    menu(app, ctx, "filter.cameraRaw", &json!({"ui": {"cancel": true}})).unwrap().unwrap();
}

fn told(app: &PhotocraftApp, text: &str) -> bool {
    app.ui.notices.iter().any(|n| n.title.contains(text) || n.lines.iter().any(|l| l.contains(text)))
}

#[test]
fn the_settings_of_a_cancelled_or_failed_step_come_back() {
    for (smart, failed) in [(false, false), (true, false), (false, true)] {
        let (mut app, ctx) = grey(64, smart);
        open_on(&mut app, &ctx, smart);
        let before = shown(&app).contrast;
        let job = ok_in_background(&mut app, &ctx);
        let document = app.session.active().unwrap().doc.clone();
        if failed {
            let outcome = JobOutcome::Failed("not enough working memory".into());
            let event =
                JobEvent { id: job, command: "filter.cameraRaw".into(), label: "RAW Develop".into(), document: Some(document.id), outcome, error: None };
            assert!(on_job_event(&mut app, &event), "its end is reported");
            assert!(app.ui.status_error && told(&app, "not enough working memory"));
        }
        assert!(crate::jobs_ui::cancel(&mut app, job));
        crate::jobs_ui::tick(&mut app, &ctx);
        assert!(told(&app, "Its settings are kept"), "the user is told");
        assert!(Arc::ptr_eq(&app.session.active().unwrap().doc, &document), "nothing was written");

        open_on(&mut app, &ctx, smart);
        assert_eq!(shown(&app).contrast, 40.0, "smart {smart}, failed {failed}: the window starts with them");
        // Cancel there gives them up: they come back once.
        cancel_ui(&mut app, &ctx);
        open_on(&mut app, &ctx, smart);
        assert_eq!(shown(&app).contrast, before);
        cancel_ui(&mut app, &ctx);
    }
}

#[test]
fn the_settings_of_a_step_that_landed_do_not_come_back() {
    let (mut app, ctx) = grey(64, false);
    open_on(&mut app, &ctx, false);
    let job = ok_in_background(&mut app, &ctx);
    app.session.wait_job(job).unwrap();
    crate::jobs_ui::tick(&mut app, &ctx);
    open_on(&mut app, &ctx, false);
    assert!(shown(&app).is_identity());
}

/// The working memory of a small budget while it lives, then the one before.
struct SmallMemory;

impl SmallMemory {
    fn set() -> Self {
        photocraft_raster::memory::configure(photocraft_raster::memory::Policy { percent: None, absolute_bytes: 8 << 20 });
        SmallMemory
    }
}

impl Drop for SmallMemory {
    fn drop(&mut self) {
        photocraft_raster::memory::configure(photocraft_raster::memory::Policy::default());
    }
}

#[test]
fn ok_without_the_memory_for_it_keeps_the_window_and_its_settings() {
    let (mut app, ctx) = grey(400, false);
    develop(&mut app, &ctx, json!({}));
    develop(&mut app, &ctx, json!({"ui": {"set": {"contrast": 40}}}));
    app.background_jobs = true;
    let small = SmallMemory::set();
    let refused = menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"commit": true}})).unwrap().unwrap_err();
    drop(small);
    assert!(refused.contains("memory"), "{refused}");
    assert!(app.raw.is_some() && !app.session.has_jobs(), "the window stays and nothing started");
    assert_eq!(shown(&app).contrast, 40.0);
}

#[test]
fn a_raw_whose_last_step_is_cancelled_keeps_its_settings() {
    let (mut app, dng) = raw_app();
    let ctx = app.ctx().clone();
    open_with_settings(&mut app, &ctx, &dng, "a.dng");
    menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"set": {"exposure": 0, "contrast": 60}}})).unwrap().unwrap();
    app.background_jobs = true;
    menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"commit": true}})).unwrap().unwrap();
    // The re-develop, when the settings need one, then the step.
    for _ in 0..3000 {
        if app.raw_redevelop.iter().any(|r| r.is_filter_step()) {
            break;
        }
        crate::jobs_ui::tick(&mut app, &ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let job = app.raw_redevelop.iter().find(|r| r.is_filter_step()).expect("the step runs").job;
    assert!(crate::jobs_ui::cancel(&mut app, job));
    land(&mut app, &ctx);
    app.background_jobs = false;
    assert!(told(&app, "Its settings are kept"));
    open(&mut app, &ctx).unwrap();
    assert_eq!((shown(&app).contrast, shown(&app).saturation), (60.0, 40.0));
}

/// `count` raws on the shelf, each with contrast 60, and the first one's pixels as they opened.
fn raws_with_contrast(count: usize) -> (Box<PhotocraftApp>, egui::Context, Vec<f32>) {
    let (mut app, dng) = raw_app();
    let ctx = app.ctx().clone();
    for i in 0..count {
        app.open_bytes(&format!("{i}.dng"), &dng).unwrap();
    }
    let plain = pixels(&app);
    for held in app.raw_shelf.iter_mut().skip(1) {
        held.kept = Some((cr!(contrast: 60.0), CameraRaw::default()));
    }
    filmstrip::open_held(&mut app, &ctx, 0).unwrap();
    menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"set": {"contrast": 60}}})).unwrap().unwrap();
    app.background_jobs = true;
    menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"set": {"selectAll": true}, "commit": true}})).unwrap().unwrap();
    (app, ctx, plain)
}

#[test]
fn raws_opened_together_get_their_steps_one_after_the_other() {
    let (mut app, ctx, plain) = raws_with_contrast(3);
    let steps = |app: &PhotocraftApp| app.raw_redevelop.iter().filter(|r| r.is_filter_step()).count();
    assert_eq!((steps(&app), app.raw_steps.len()), (1, 2), "Open returns with one step running and the others waiting");
    for i in 1..3 {
        app.session.set_active(i);
        assert!(pixels(&app) == plain, "raw {i} was not developed on the window's thread");
    }
    app.session.set_active(1);
    for _ in 0..3000 {
        crate::jobs_ui::tick(&mut app, &ctx);
        assert!(steps(&app) <= 1, "one step at a time");
        if app.raw_redevelop.is_empty() && !app.session.has_jobs() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(app.raw_steps.is_empty() && app.raw_redevelop.is_empty(), "every step ran");
    assert_eq!(app.session.active_index(), Some(1), "the picture in front stays");
    let developed: Vec<_> = (0..3)
        .map(|i| {
            app.session.set_active(i);
            assert!(!app.session.active().unwrap().is_dirty(), "raw {i} is unmodified");
            pixels(&app)
        })
        .collect();
    assert!(developed[0] != plain && developed.iter().all(|d| *d == developed[0]), "each has its contrast");
}

#[test]
fn a_raw_whose_step_waits_is_neither_edited_nor_written_without_it() {
    let (mut app, ctx, plain) = raws_with_contrast(2);
    app.session.set_active(1);
    for (command, params) in [("edit.fill", json!({"color": "#ff0000"})), ("select.all", json!({}))] {
        let refused = app.run(command, params).unwrap_err();
        assert!(refused.contains("still to run"), "{command}: {refused}");
        assert!(!crate::menus::is_enabled(&app, command), "{command} is greyed");
    }
    for command in ["file.saveAs", "file.export.exportAs", "file.export.quickExportAsPng", "file.print"] {
        let refused = crate::menus::invoke(&mut app, &ctx, command, json!({})).unwrap_err();
        assert!(refused.contains("still to run"), "{command}: {refused}");
    }
    assert!(pixels(&app) == plain);
    land(&mut app, &ctx);
    app.background_jobs = false;
    app.run("select.all", json!({})).unwrap();
    app.run("edit.fill", json!({"color": "#ff0000"})).unwrap();
}

#[test]
fn a_raw_painted_on_while_its_step_waited_is_still_to_be_saved_and_a_closed_one_is_dropped() {
    let (mut app, ctx, _) = raws_with_contrast(3);
    app.session.set_active(1);
    // As for an open Free Transform, which can still be applied.
    app.session.hold_documents(Vec::new());
    app.session.execute("edit.fill", json!({"color": "#ff0000"})).unwrap();
    app.session.close(2);
    land(&mut app, &ctx);
    assert!(app.raw_steps.is_empty());
    let dirty: Vec<bool> = app.session.documents().iter().map(|st| st.is_dirty()).collect();
    assert_eq!(dirty, [false, true]);
}

#[test]
fn a_raw_edited_while_others_load_is_left_out_of_the_dialog() {
    let (mut app, dng) = raw_app();
    let ctx = app.ctx().clone();
    app.open_bytes("one.dng", &dng).unwrap();
    app.open_bytes("two.dng", &dng).unwrap();
    app.session.set_active(0);
    app.run("edit.fill", json!({"color": "#ff0000"})).unwrap();
    let edited = app.session.active().unwrap().doc.clone();
    take(&mut app, &ctx);
    assert_eq!(app.raw_shelf.iter().map(|h| h.raw.name.as_str()).collect::<Vec<_>>(), ["two.dng"]);
    assert!(app.raw.is_some(), "the other one is shown");
    assert!(told(&app, "one.dng") && told(&app, "already edited"), "the user is told");
    cancel_ui(&mut app, &ctx);
    let docs = app.session.documents();
    assert_eq!(docs.len(), 1, "Cancel closes only the raw it showed");
    assert!(Arc::ptr_eq(&docs[0].doc, &edited) && docs[0].is_dirty(), "the edit is still there to save");
}

#[test]
fn done_does_not_drop_a_changed_demosaic_method() {
    let (mut app, dng, dir, raw_path, written) = raw_with_sidecar("done-demosaic", None);
    let ctx = app.ctx().clone();
    open_dialog_at(&mut app, &ctx, &dng, &raw_path);
    let docs = app.session.documents().len();
    let method = describe(&app)["openingRaw"]["demosaic"].clone();
    assert_ne!(method, "bilinear");
    menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"demosaic": "bilinear"}})).unwrap().unwrap();
    let refused = done(&mut app, &ctx).unwrap_err();
    assert!(refused.contains("demosaic") && refused.contains("IMG_0100.cr2"), "{refused}");
    assert!(app.raw.is_some() && app.session.documents().len() == docs, "the raw stays open");
    assert_eq!(describe(&app)["openingRaw"]["demosaic"], "bilinear");
    assert!(written.lock().unwrap().is_empty());
    menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"demosaic": method}})).unwrap().unwrap();
    assert_eq!(done(&mut app, &ctx).unwrap()["done"], true, "set back, Done closes it");
    assert!(app.raw.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// With sidecars ignored an edited raw marked for deletion goes to the trash; when that fails its edits are not lost.
#[test]
fn done_trashes_an_edited_raw_with_sidecars_ignored() {
    for fails in [false, true] {
        let (mut app, dng, dir, first_path, written) = raw_with_sidecar(if fails { "ignored-trash-fails" } else { "ignored-trash" }, None);
        let ctx = app.ctx().clone();
        let second_path = dir.join("IMG_0101.cr2").to_string_lossy().into_owned();
        std::fs::write(&second_path, &dng).unwrap();
        app.run("prefs.set", json!({"path": "rawDefaults.ignoreXmpSidecars", "value": true})).unwrap();
        let moved: Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let sink = moved.clone();
        app.services.trash = Some(Box::new(move |path: &str| {
            sink.lock().unwrap().push(path.to_string());
            if fails { Err("the file is in use".to_string()) } else { Ok(()) }
        }));
        app.open_file(&first_path, &dng).unwrap();
        app.open_file(&second_path, &dng).unwrap();
        filmstrip::open_held(&mut app, &ctx, 0).unwrap();
        menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"set": {"contrast": 20, "markedForDeletion": true}}})).unwrap().unwrap();
        let first = app.raw_shelf[0].raw.document;

        let reply = done(&mut app, &ctx).unwrap();
        assert_eq!(moved.lock().unwrap().clone(), vec![first_path.clone()], "{reply}");
        assert!(written.lock().unwrap().is_empty());
        if fails {
            assert_eq!(app.session.documents().iter().map(|st| st.doc.id).collect::<Vec<_>>(), [first], "only the kept raw stays");
            for _ in 0..3 {
                frame(&mut app);
            }
            assert!(app.raw.is_some(), "the dialog comes back for it");
            assert_eq!(shown(&app).contrast, 20.0, "with its edits");
        } else {
            assert!(app.session.documents().is_empty() && app.raw.is_none());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
