//! NTMapp: a preview render (Sequence ▸ Render In to Out, Render Selection, …) or an export shows
//! its progress in a dialog in the middle of the window and holds the editor, clicks and keyboard
//! shortcuts alike, until it ends or is cancelled; closing the window meanwhile asks first. Other
//! jobs keep to the status bar.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;

use egui::{Event, Key, Modifiers, Rect, ViewportCommand, ViewportEvent, ViewportId, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use filmcraft_engine::export_tools::{QueueItem, QueueStatus};
use filmcraft_engine::{Job, JobKind, Session};
use filmcraft_export::Progress;
use filmcraft_ui_egui::FilmcraftApp;
use filmcraft_ui_egui::control::ControlRequest;
use filmcraft_ui_egui::state::Tool;
use serde_json::{Value, json};

struct Driver {
    harness: Harness<'static, FilmcraftApp>,
    tx: Sender<ControlRequest>,
    /// The commands the app sent the main window.
    window: Vec<ViewportCommand>,
    /// `FILMCRAFT_UI_SNAPSHOT_DIR`: where to save pictures of the window (GPU needed).
    snapshots: Option<std::path::PathBuf>,
}

impl Driver {
    fn new() -> Self {
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let snapshots = std::env::var_os("FILMCRAFT_UI_SNAPSHOT_DIR").map(std::path::PathBuf::from);
        let (harness, tx) = crate::support::launch(s, crate::support::with_snapshots(crate::support::builder().with_step_dt(1.0 / 60.0)));
        let mut d = Driver { harness, tx, window: Vec::new(), snapshots };
        d.frames(4);
        d
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            let ctx = self.harness.ctx.clone();
            let mut raw = std::mem::take(self.harness.input_mut());
            eframe::App::raw_input_hook(self.harness.state_mut(), &ctx, &mut raw);
            *self.harness.input_mut() = raw;
            self.harness.step();
            if let Some(v) = self.harness.output().viewport_output.get(&ViewportId::ROOT) {
                self.window.extend(v.commands.iter().cloned());
            }
        }
    }

    /// The control channel's whole reply (`ok` and `result` or `error`).
    fn call(&mut self, method: &str, params: Value) -> Value {
        let (req, reply) = ControlRequest::new(method, params.clone());
        self.tx.send(req).unwrap();
        for _ in 0..600 {
            self.frames(1);
            if let Ok(v) = reply.try_recv() {
                return v;
            }
        }
        panic!("no reply to {method} {params}");
    }

    fn key(&mut self, key: &str) {
        let r = self.call("ui.key", json!({"key": key}));
        assert_eq!(r["ok"], true, "{r}");
        self.frames(3);
    }

    /// A key of the window itself going down (`pressed`) or up. Those are the keys a job holds back; the ones of
    /// `ui.key` join the input behind that place.
    fn window_key(&mut self, key: Key, pressed: bool) {
        self.harness.input_mut().events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
        self.frames(2);
    }

    fn click(&mut self, id: &str) {
        let r = self.call("ui.click", json!({"id": id}));
        assert_eq!(r["ok"], true, "{id}: {r}");
        self.frames(3);
    }

    fn ids(&mut self, prefix: &str) -> Vec<String> {
        let v = self.call("ui.elements", json!({"prefix": prefix}));
        v["result"].as_array().map(|a| a.iter().filter_map(|e| e["id"].as_str().map(str::to_string)).collect()).unwrap_or_default()
    }

    /// The rect and label of the automation element `id`.
    fn element(&mut self, id: &str) -> (Rect, String) {
        let v = self.call("ui.elements", json!({"prefix": id}));
        let e = v["result"].as_array().unwrap().iter().find(|e| e["id"] == id).cloned().unwrap_or_else(|| panic!("no {id} in {v}"));
        let r: Vec<f32> = e["rect"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect();
        (Rect::from_min_size(pos2(r[0], r[1]), egui::vec2(r[2], r[3])), e["label"].as_str().unwrap().to_string())
    }

    fn snapshot(&mut self, name: &str) {
        let Some(dir) = self.snapshots.clone() else { return };
        self.frames(2);
        match self.harness.render() {
            Ok(img) => {
                std::fs::create_dir_all(&dir).unwrap();
                img.save(dir.join(format!("job-dialog-{name}.png"))).unwrap();
            }
            Err(e) => eprintln!("snapshot {name} skipped: {e}"),
        }
    }

    fn app(&self) -> &FilmcraftApp {
        self.harness.state()
    }

    fn app_mut(&mut self) -> &mut FilmcraftApp {
        self.harness.state_mut()
    }

    /// A running job of `kind` as the engine makes one, `done` of 200 units; an export is noted
    /// as `spawn_export` notes each of its jobs.
    fn start_job(&mut self, id: u64, label: &str, done: u64, kind: JobKind) -> Arc<Progress> {
        let job = Job::new(id, label.into(), kind);
        job.progress.total.store(200, Ordering::Relaxed);
        job.progress.done.store(done, Ordering::Relaxed);
        let progress = job.progress.clone();
        let s = &mut self.app_mut().session;
        s.jobs.push(job);
        if matches!(kind, JobKind::Export | JobKind::QuickExport | JobKind::Queue) {
            s.export_offline.insert(id, Default::default());
        }
        self.frames(3);
        progress
    }

    /// The title bar's close button.
    fn close_window(&mut self) {
        self.window.clear();
        self.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default().events.push(ViewportEvent::Close);
        self.frames(3);
    }

    fn sent(&self, command: &ViewportCommand) -> bool {
        self.window.contains(command)
    }
}

#[test]
fn a_preview_render_holds_the_editor_in_a_dialog_until_it_ends() {
    let mut d = Driver::new();
    let progress = d.start_job(901, "Rendering 2 preview segments", 80, JobKind::Preview);
    *progress.status.lock().unwrap() = "Rendering segment 1 of 2".into();
    d.frames(2);
    d.snapshot("rendering");
    let (bar, label) = d.element("jobDialog.progress");
    assert!(label.starts_with("40%"), "{label}");
    assert!((bar.center().x - 800.0).abs() < 60.0 && (bar.center().y - 490.0).abs() < 160.0, "the dialog is in the middle of the window: {bar:?}");
    // keyboard shortcuts wait: C does not take the Razor
    d.key("C");
    assert_eq!(d.app().ui.tool, Tool::Selection);
    // and a click behind the dialog does nothing
    d.call("ui.click", json!({"id": "tools.Razor"}));
    d.frames(3);
    assert_eq!(d.app().ui.tool, Tool::Selection);
    // Cancel asks the job to stop and says it is stopping
    d.click("jobDialog.cancel");
    assert!(progress.cancel.load(Ordering::Relaxed));
    assert!(d.ids("jobDialog.cancel").is_empty(), "Cancelling… replaces the button");
    d.snapshot("cancelling");
    assert_eq!(d.ids("jobDialog.progress"), ["jobDialog.progress"], "the dialog stays until the job stops");
    // the job ends: the dialog goes and the editor answers again
    progress.finished.store(true, Ordering::Relaxed);
    d.frames(3);
    assert!(d.ids("jobDialog.").is_empty());
    d.key("C");
    assert_eq!(d.app().ui.tool, Tool::Razor);
}

#[test]
fn escape_cancels_a_render_but_not_an_export() {
    let mut d = Driver::new();
    let render = d.start_job(902, "Rendering audio previews", 10, JobKind::AudioPreview);
    d.key("Escape");
    assert!(render.cancel.load(Ordering::Relaxed));
    render.finished.store(true, Ordering::Relaxed);
    let export = d.start_job(903, "Export cut.mp4", 10, JobKind::Export);
    d.key("Escape");
    assert!(!export.cancel.load(Ordering::Relaxed), "a stray Escape must not throw an export away");
    assert_eq!(d.ids("jobDialog.cancel"), ["jobDialog.cancel"]);
}

#[test]
fn an_export_holds_the_editor_until_it_ends_or_is_cancelled() {
    let mut d = Driver::new();
    let progress = d.start_job(904, "Quick Export cut.mp4", 150, JobKind::QuickExport);
    d.snapshot("exporting");
    let (_, label) = d.element("jobDialog.progress");
    assert!(label.starts_with("75%"), "{label}");
    d.key("C");
    assert_eq!(d.app().ui.tool, Tool::Selection, "no editing during an export");
    d.click("jobDialog.cancel");
    assert!(progress.cancel.load(Ordering::Relaxed));
    progress.finished.store(true, Ordering::Relaxed);
    d.frames(3);
    assert!(d.ids("jobDialog.").is_empty());
}

#[test]
fn cancel_stops_the_queued_exports_too() {
    let mut d = Driver::new();
    let progress = d.start_job(905, "Queue: Main → a.mp4", 20, JobKind::Queue);
    let s = &mut d.app_mut().session;
    let (sequence, project) = (s.state.active_sequence.unwrap(), s.project.clone());
    let item = |id, status, job| QueueItem {
        id,
        sequence,
        sequence_name: "Main".into(),
        preset: String::new(),
        settings: Default::default(),
        status,
        job,
        error: None,
        reached: None,
        project: project.clone(),
    };
    s.export_queue.items = vec![item(1, QueueStatus::Encoding, Some(905)), item(2, QueueStatus::Ready, None), item(3, QueueStatus::Ready, None)];
    s.export_queue.running = true;
    d.frames(3);
    d.snapshot("queue");
    d.click("jobDialog.cancel");
    assert!(progress.cancel.load(Ordering::Relaxed));
    let q = &d.app().session.export_queue;
    assert!(!q.running);
    assert_eq!(q.items.iter().map(|i| i.status).collect::<Vec<_>>(), [QueueStatus::Encoding, QueueStatus::Cancelled, QueueStatus::Cancelled]);
}

/// NTMapp: a preview render or a proxy that failed closed its dialog as a finished one does. A job the
/// user cancelled needs no message, and one whose footage was damaged lists the places.
#[test]
fn a_job_that_fails_says_why() {
    let mut d = Driver::new();
    let mut id = 909;
    let mut end = |kind: JobKind, result: Result<filmcraft_export::Report, String>| {
        id += 1;
        let progress = d.start_job(id, "Rendering 1 preview segment", 60, kind);
        *d.app().session.jobs.last().unwrap().result.lock().unwrap() = Some(result);
        progress.finished.store(true, Ordering::Relaxed);
        d.frames(4);
        let (left, shown) = (d.ids("jobDialog."), d.ids("export."));
        assert!(left.is_empty(), "{kind:?}: {left:?} {shown:?}");
        if !shown.is_empty() {
            d.key("Enter");
            assert!(d.ids("export.failed").is_empty() && d.ids("export.notes").is_empty(), "Enter closes the message");
            // Enter is Render Effects In to Out too
            assert_eq!(d.app().session.jobs.last().unwrap().id, id, "{kind:?}: Enter does nothing behind the message");
        }
        shown.into_iter().filter(|id| id.ends_with(".ok")).collect::<Vec<_>>()
    };
    for kind in [JobKind::Preview, JobKind::AudioPreview, JobKind::Media] {
        assert_eq!(end(kind, Err("a.mov could not be read at 00:00:02:00".into())), ["export.failed.ok"], "{kind:?}");
        assert!(end(kind, Err("cancelled".into())).is_empty(), "{kind:?}");
        assert!(end(kind, Ok(Default::default())).is_empty(), "{kind:?}");
        let place = filmcraft_export::Damage {
            item: 1,
            name: "a.mov".into(),
            path: "/a.mov".into(),
            kind: "video",
            start: "00:00:01:00".into(),
            end: "00:00:01:12".into(),
            start_seconds: 1.0,
            end_seconds: 1.5,
        };
        let report = filmcraft_export::Report { damaged: vec![place], ..Default::default() };
        assert_eq!(end(kind, Ok(report)), ["export.notes.ok"], "{kind:?}");
    }
}

/// NTMapp: a queue left to run by itself tells of all that failed in one message, at its end.
#[test]
fn a_queue_tells_of_its_failed_exports_once() {
    let mut d = Driver::new();
    let s = &mut d.app_mut().session;
    let (sequence, project) = (s.state.active_sequence.unwrap(), s.project.clone());
    let item = |id, status| QueueItem {
        id,
        sequence,
        sequence_name: "Main".into(),
        preset: String::new(),
        settings: filmcraft_export::ExportSettings { path: format!("/{id}.mp4"), ..Default::default() },
        status,
        job: None,
        error: (status == QueueStatus::Failed).then(|| "disk full".into()),
        reached: None,
        project: project.clone(),
    };
    s.export_queue.items = vec![item(1, QueueStatus::Failed), item(2, QueueStatus::Cancelled), item(3, QueueStatus::Failed)];
    d.frames(4);
    assert_eq!(d.ids("export.failed.ok"), ["export.failed.ok"]);
    d.snapshot("failed");
    d.key("Enter");
    d.frames(4);
    assert!(d.ids("export.failed").is_empty(), "one message for both");
}

#[test]
fn other_jobs_keep_to_the_status_bar() {
    let mut d = Driver::new();
    let progress = d.start_job(906, "Proxies", 50, JobKind::Other);
    assert!(d.ids("jobDialog.").is_empty());
    assert_eq!(d.ids("status.job.cancel"), ["status.job.cancel"]);
    d.key("C");
    assert_eq!(d.app().ui.tool, Tool::Razor, "editing goes on");
    assert!(!progress.cancel.load(Ordering::Relaxed));
}

#[test]
fn closing_the_window_during_a_job_asks_first() {
    let mut d = Driver::new();
    let progress = d.start_job(907, "Export cut.mp4", 60, JobKind::Export);
    d.close_window();
    assert!(d.sent(&ViewportCommand::CancelClose), "{:?}", d.window);
    assert_eq!(d.ids("jobDialog.quit"), ["jobDialog.quit"]);
    d.snapshot("quit");
    // Keep Working: the export goes on
    d.click("jobDialog.keepWorking");
    assert!(d.ids("jobDialog.quit").is_empty());
    assert!(!progress.cancel.load(Ordering::Relaxed));
    // Escape is Keep Working too, never Cancel
    d.close_window();
    d.key("Escape");
    assert!(d.ids("jobDialog.quit").is_empty());
    assert!(!progress.cancel.load(Ordering::Relaxed));
    // Quit: the export is stopped, and the window closes once it has
    d.close_window();
    d.click("jobDialog.quit");
    assert!(progress.cancel.load(Ordering::Relaxed));
    assert!(!d.sent(&ViewportCommand::Close), "not before the export stops");
    progress.finished.store(true, Ordering::Relaxed);
    d.frames(3);
    assert!(d.sent(&ViewportCommand::Close), "{:?}", d.window);
    // that close goes through
    d.close_window();
    assert!(!d.sent(&ViewportCommand::CancelClose), "{:?}", d.window);
}

/// The question a quit asks is answered with the keys of any dialog: Enter takes its default answer, and Tab with
/// Space the other one.
#[test]
fn the_quit_question_is_answered_from_the_keyboard() {
    let mut d = Driver::new();
    let progress = d.start_job(909, "Export cut.mp4", 60, JobKind::Export);
    let press = |d: &mut Driver, key: Key| {
        d.window_key(key, true);
        d.window_key(key, false);
    };
    // without the question Enter answers nothing
    press(&mut d, Key::Enter);
    assert!(!progress.cancel.load(Ordering::Relaxed));
    d.close_window();
    assert_eq!(d.ids("jobDialog.quit"), ["jobDialog.quit"]);
    press(&mut d, Key::Enter);
    assert!(d.ids("jobDialog.quit").is_empty(), "Enter is Keep Working");
    assert!(!progress.cancel.load(Ordering::Relaxed), "the export goes on");
    d.close_window();
    let on_quit = |d: &Driver| d.harness.query_all_by_label("Quit").any(|node| node.accesskit_node().is_focused());
    for _ in 0..6 {
        if on_quit(&d) {
            break;
        }
        press(&mut d, Key::Tab);
    }
    assert!(on_quit(&d), "Tab reaches Quit");
    press(&mut d, Key::Space);
    assert!(progress.cancel.load(Ordering::Relaxed), "Space presses it");
}

/// Enter starts a render (Render Effects In to Out) and is let go while the render runs. It must not count as held
/// from then on: its next press would be a repeat, which confirms no dialog. Alt let go during a job must not either:
/// the wheel would zoom the Timeline without it.
#[test]
fn a_key_let_go_during_a_job_is_not_held_after_it() {
    let mut d = Driver::new();
    // the job stands for the render that Enter would start
    d.app_mut().session.shortcuts.clear("sequence.renderEffectsInToOut", None, None).unwrap();
    d.frames(2);
    let hold_through_a_job = |d: &mut Driver, id: u64, key: Key| {
        d.window_key(key, true);
        let progress = d.start_job(id, "Rendering 1 preview segment", 60, JobKind::Preview);
        d.window_key(key, false);
        progress.finished.store(true, Ordering::Relaxed);
        d.frames(3);
        assert!(d.ids("jobDialog.").is_empty());
        assert!(!d.harness.ctx.input(|i| i.key_down(key)), "{key:?} still counts as held");
    };
    hold_through_a_job(&mut d, 910, Key::Enter);
    let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[0].id.0;
    d.call("engine.execute", json!({"command": "timeline.select", "params": {"clips": [clip]}}));
    d.call("ui.menu.invoke", json!({"id": "clip.speedDuration"}));
    d.frames(3);
    assert_eq!(d.ids("speedDuration.ok"), ["speedDuration.ok"]);
    d.window_key(Key::Enter, true);
    assert!(d.ids("speedDuration.ok").is_empty(), "the first Enter after the render confirms a dialog");
    d.window_key(Key::Enter, false);
    hold_through_a_job(&mut d, 911, Key::AltLeft);
}

#[test]
fn a_job_that_ends_while_quit_is_asked_leaves_nothing_to_answer() {
    let mut d = Driver::new();
    let progress = d.start_job(908, "Rendering 1 preview segment", 60, JobKind::Preview);
    d.close_window();
    assert_eq!(d.ids("jobDialog.quit"), ["jobDialog.quit"]);
    progress.finished.store(true, Ordering::Relaxed);
    d.frames(3);
    assert!(d.ids("jobDialog.").is_empty());
    // closing now closes (no unsaved changes)
    d.close_window();
    assert!(!d.sent(&ViewportCommand::CancelClose), "{:?}", d.window);
}

/// A recogniser that works until it is cancelled.
struct Endless;

impl craft_asr::transcribe::Transcriber for Endless {
    fn id(&self) -> String {
        "endless".into()
    }
    fn transcribe(
        &self,
        _: &[f32],
        _: &craft_asr::transcribe::Options,
        progress: craft_asr::transcribe::ProgressFn,
    ) -> Result<craft_asr::transcribe::Transcript, craft_asr::transcribe::SpeechError> {
        for _ in 0..4000 {
            if !progress(0.5, "Transcribing") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Err(craft_asr::transcribe::SpeechError::Cancelled)
    }
}

/// Transcribing in the background (the Text panel, with its own progress and Cancel) is not a
/// render or an export: the dialog does not take the editor from it.
#[test]
fn a_background_transcription_keeps_to_its_panel() {
    let mut d = Driver::new();
    d.app_mut().session.transcriber = Some(Arc::new(Endless));
    let r = d.call("engine.execute", json!({"command": "transcript.generate", "params": {"wait": false}}));
    assert_eq!(r["ok"], true, "{r}");
    d.frames(3);
    let job = filmcraft_engine::transcript::running_job(&d.app().session).expect("a transcription job runs");
    assert!(d.ids("jobDialog.").is_empty(), "no dialog for a transcription");
    d.key("C");
    assert_eq!(d.app().ui.tool, Tool::Razor, "editing goes on");
    // stop it, so the test leaves nothing running
    if let Some(j) = d.app().session.jobs.iter().find(|j| j.id == job) {
        j.progress.cancel.store(true, Ordering::Relaxed);
    }
    for _ in 0..400 {
        d.frames(1);
        if filmcraft_engine::transcript::running_job(&d.app().session).is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(filmcraft_engine::transcript::running_job(&d.app().session).is_none());
}
