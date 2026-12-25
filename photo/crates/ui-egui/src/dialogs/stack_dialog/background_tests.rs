//! #27611: OK in Load Files into Stack loads the files on a worker while the window keeps drawing.

use egui_kittest::kittest::Queryable as _;

use super::two_files_tests::{harness, source};
use super::*;

// NTMapp: from upstream #27875.
#[test]
fn ok_loads_the_files_in_the_background() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = photocraft_engine::Session::new();
    s.execute("file.new", json!({"width": 8, "height": 6, "background": "#406080"})).unwrap();
    let paths: Vec<String> = ["a.png", "b.png"].iter().map(|n| dir.path().join(n).to_string_lossy().into_owned()).collect();
    for path in &paths {
        s.execute("file.saveACopy", json!({"path": path})).unwrap();
    }
    let mut h = harness();
    h.state_mut().background_jobs = true;
    let id = open(h.state_mut());
    h.run_steps(3);
    source(&mut h, id, &paths, None);
    let ctx = h.ctx.clone();
    crate::dialogs::confirm(h.state_mut(), &ctx, id).unwrap();
    assert!(h.state().session.has_jobs(), "the files load on a worker");
    assert!(h.state().session.documents().is_empty(), "the stack is added when the job lands");
    let started = std::time::Instant::now();
    while h.state().session.has_jobs() {
        assert!(started.elapsed().as_secs() < 60, "the job never landed");
        h.run_steps(1);
    }
    let app = h.state();
    assert_eq!(app.session.active().map(|st| st.doc.layers.len()), Some(2));
    assert!(!app.ui.status_error, "{}", app.ui.status);
}

/// NTMapp: the Home screen has no status bar, so a window shows the files loading there, and its Cancel stops them.
#[test]
fn the_home_screen_shows_the_files_loading() {
    let mut h = harness();
    h.state_mut().background_jobs = true;
    h.run_steps(2);
    assert!(h.state_mut().home_screen_up(), "no document is open");
    // Stands in for files that take long to read.
    h.state_mut()
        .session
        .start_job(
            COMMAND,
            json!({}),
            "Load Files into Stack",
            false,
            |ctx| {
                while !ctx.cancelled() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Ok(())
            },
            |_, ()| Ok(Value::Null),
        )
        .unwrap();
    let started = std::time::Instant::now();
    while h.query_by_label("Cancel").is_none() {
        assert!(started.elapsed().as_secs() < 60, "nothing shows the files loading");
        h.run_steps(1);
    }
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(!h.state().session.has_jobs(), "Cancel stops the loading");
}
