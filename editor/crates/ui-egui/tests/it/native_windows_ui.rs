//! Panels floated into their own OS windows, with a stand-in for the OS: each native viewport
//! runs its own frame at the desktop place craft-ui asks for, with the main window's content at
//! the desktop origin.

use std::sync::mpsc::{Sender, channel};

use crate::support::demo_session;
use egui_kittest::Harness;
use filmcraft_engine::Session;
use filmcraft_ui_egui::FilmcraftApp;
use filmcraft_ui_egui::control::ControlRequest;
use serde_json::{Value, json};

/// What the tests give the native windows and what the windows publish. A test drives at most
/// one native window at a time, and the list that is open over it.
#[derive(Default)]
struct WindowIo {
    focused: bool,
    viewport: Option<(egui::ViewportId, egui::Rect)>,
    events: Vec<egui::Event>,
    /// NTMapp: the window of a list that opens over the one above, and what it gets.
    list: Option<(egui::ViewportId, egui::Rect)>,
    list_events: Vec<egui::Event>,
    /// Re-deliver this frame's window events on the next show of the window, discarding the
    /// current pass so the frame runs a second pass: a dock replaying one frame's batch.
    replay_window_events: bool,
    hovered_files: Vec<egui::HoveredFile>,
    dropped_files: Vec<egui::DroppedFileHandle>,
    /// How the window stands: the level and the taskbar entry it was last given, whether it is
    /// hidden, and the level commands it got.
    level: Option<egui::WindowLevel>,
    taskbar: Option<bool>,
    hidden: bool,
    level_commands: Vec<egui::WindowLevel>,
}

impl WindowIo {
    fn take_commands(&mut self, commands: &[egui::ViewportCommand]) {
        for command in commands {
            match command {
                egui::ViewportCommand::Visible(visible) => self.hidden = !visible,
                egui::ViewportCommand::WindowLevel(level) => self.level_commands.push(*level),
                _ => {}
            }
        }
    }
}

thread_local! {
    static WINDOW: std::cell::RefCell<WindowIo> = std::cell::RefCell::new(WindowIo::default());
}

/// Native windows at their builders' places, reporting that place as their desktop rect.
fn native_host() {
    WINDOW.with(|w| *w.borrow_mut() = WindowIo::default());
    egui::Context::set_immediate_viewport_renderer(|ctx, mut viewport| {
        let id = viewport.ids.this;
        let is_list = viewport.ids.parent != egui::ViewportId::ROOT;
        // A viewport builder is a delta after creation: omitted geometry keeps
        // the OS window's last position and size: the place it took in an earlier pass of this
        // frame, before the root input reports it, else the place the root input reports.
        let previous = WINDOW
            .with(|w| if is_list { w.borrow().list } else { w.borrow().viewport })
            .filter(|(shown, _)| *shown == id)
            .map(|(_, place)| place)
            .or_else(|| ctx.input_for(egui::ViewportId::ROOT, |i| i.raw.viewports.get(&id).and_then(|info| info.inner_rect)));
        let size = viewport.builder.inner_size.or_else(|| previous.map(|rect| rect.size())).unwrap_or(egui::vec2(400.0, 300.0));
        let min = viewport.builder.position.or_else(|| previous.map(|rect| rect.min)).unwrap_or_default();
        let place = egui::Rect::from_min_size(min, size);
        let (focused, events, hovered_files, dropped_files, replay) = WINDOW.with(|w| {
            let mut w = w.borrow_mut();
            if is_list {
                w.list = Some((id, place));
                return (w.focused, std::mem::take(&mut w.list_events), Vec::new(), Vec::new(), false);
            }
            w.viewport = Some((id, place));
            w.level = viewport.builder.window_level.or(w.level);
            w.taskbar = viewport.builder.taskbar.or(w.taskbar);
            let events = std::mem::take(&mut w.events);
            // A replaying dock forwards the same batch again on the frame's next pass: put this
            // frame's events back for the next show, and discard this pass to take that pass.
            let replay = w.replay_window_events && !events.is_empty();
            if replay {
                w.replay_window_events = false;
                w.events = events.clone();
            }
            (w.focused, events, std::mem::take(&mut w.hovered_files), std::mem::take(&mut w.dropped_files), replay)
        });
        if replay {
            ctx.request_discard("native_windows_ui: replay the window's events on the next pass");
        }
        let info = egui::ViewportInfo {
            parent: Some(viewport.ids.parent),
            inner_rect: Some(place),
            outer_rect: Some(place),
            focused: Some(focused),
            ..Default::default()
        };
        // The real integration lists every open window, including the root, on
        // child input. Otherwise a drag can treat its source viewport as closed.
        let mut viewports = ctx.input_for(egui::ViewportId::ROOT, |i| i.raw.viewports.clone());
        viewports.insert(id, info);
        let input = egui::RawInput {
            viewport_id: id,
            viewports,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: ctx.input(|i| Some(i.time)),
            focused,
            events,
            hovered_files,
            dropped_files,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
        out.textures_delta.clear();
        if let Some(own) = out.viewport_output.get(&id) {
            WINDOW.with(|w| w.borrow_mut().take_commands(&own.commands));
        }
    });
}

struct Driver {
    harness: Harness<'static, FilmcraftApp>,
    tx: Sender<ControlRequest>,
    /// The OS stand-in's desktop pointer, which a panel's own OS window reads during a drag
    /// that started in the main window.
    system: std::sync::Arc<craft::window::system::FakeSystem>,
}

impl Driver {
    /// The demo project with a new sequence open and `source` in the Source Monitor.
    fn new(source: u64) -> Self {
        Self::with_files(source, filmcraft_ui_egui::framework::HostServices::headless().files)
    }

    /// [`Driver::new`] with `files` answering the file dialogs.
    fn with_files(source: u64, files: std::sync::Arc<dyn craft::host::Files>) -> Self {
        native_host();
        let mut s = demo_session();
        s.execute("file.newSequence", json!({"name": "Native", "width": 1280, "height": 720, "fps": 24})).unwrap();
        s.prefs.timeline.clip_mismatch_warning = false;
        s.execute("source.open", json!({"item": source})).unwrap();
        let (tx, rx) = channel();
        let app = FilmcraftApp::new(s, &egui::Context::default()).with_control(rx);
        let system = std::sync::Arc::new(craft::window::system::FakeSystem::new());
        let installed = system.clone();
        let harness = crate::support::harness().with_size(egui::vec2(1600.0, 980.0)).with_max_steps(10_000).build_eframe(move |cc| {
            let mut services = filmcraft_ui_egui::framework::HostServices::headless();
            services.files = files;
            filmcraft_ui_egui::framework::install_headless_with(&cc.egui_ctx, installed, services);

            app
        });
        let mut d = Driver { harness, tx, system };
        d.harness.ctx.set_embed_viewports(false);
        // A main window that reports its desktop place, as under X11: craft-ui otherwise keeps
        // floating windows in-window.
        let main = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 980.0));
        let info = d.harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default();
        (info.inner_rect, info.outer_rect, info.focused) = (Some(main), Some(main), Some(true));
        d.frames(4);
        d
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.harness.ctx.request_repaint();
            self.frame();
        }
    }

    /// One frame, for which nothing here asks.
    fn frame(&mut self) {
        let ctx = self.harness.ctx.clone();
        let mut raw = std::mem::take(self.harness.input_mut());
        // Keep a floated child in the root's next input as long as the last
        // frame drew it, like the native integration. A missing source window
        // otherwise cancels a file drag before its deferred delivery pass.
        raw.viewports.retain(|id, _| *id == egui::ViewportId::ROOT);
        WINDOW.with(|w| {
            let mut w = w.borrow_mut();
            let window = w.viewport.take();
            for (id, place) in [window, w.list.take()].into_iter().flatten() {
                raw.viewports.insert(
                    id,
                    egui::ViewportInfo {
                        parent: window.map(|(window, _)| window).filter(|window| *window != id).or(Some(egui::ViewportId::ROOT)),
                        inner_rect: Some(place),
                        outer_rect: Some(place),
                        focused: Some(w.focused),
                        ..Default::default()
                    },
                );
            }
        });
        eframe::App::raw_input_hook(self.harness.state_mut(), &ctx, &mut raw);
        *self.harness.input_mut() = raw;
        self.harness.step();
        for (_, window) in self.harness.output().viewport_output.iter().filter(|(id, _)| **id != egui::ViewportId::ROOT) {
            WINDOW.with(|w| w.borrow_mut().take_commands(&window.commands));
        }
    }

    /// What the OS tells about the main window.
    fn main_window(&mut self) -> &mut egui::ViewportInfo {
        self.harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default()
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        let (req, reply) = ControlRequest::new(method, params.clone());
        self.tx.send(req).unwrap();
        for _ in 0..600 {
            self.frames(1);
            if let Ok(v) = reply.try_recv() {
                assert_eq!(v["ok"], json!(true), "{method} {params} failed: {v}");
                return v["result"].clone();
            }
        }
        panic!("no reply to {method} {params}");
    }

    /// Float `panel` into its own OS window at `rect` on the desktop.
    fn float(&mut self, panel: &str, rect: [f32; 4]) {
        self.ok("ui.menu.invoke", json!({"id": "window.floatPanel", "params": {"panel": panel, "rect": rect}}));
        self.frames(4);
    }

    /// Every element whose id starts with `prefix`, as `ui.elements` reports it.
    fn elements(&mut self, prefix: &str) -> Vec<Value> {
        self.ok("ui.elements", json!({"prefix": prefix})).as_array().cloned().unwrap_or_default()
    }

    fn element(&mut self, id: &str) -> Value {
        self.elements(id).into_iter().find(|e| e["id"] == id).unwrap_or_else(|| panic!("no element {id}"))
    }

    fn app(&self) -> &FilmcraftApp {
        self.harness.state()
    }

    /// Send a real hosted file drag and drop over the element's native viewport.
    fn drop_files_at(&mut self, element: &str, paths: Vec<std::path::PathBuf>) {
        let mut at = rect(&self.element(element)).center();
        if element.starts_with("timeline.track.") {
            let panel = rect(&self.element("panel.Timeline"));
            at.x = panel.min.x + self.app().ui.timeline.header_w + 60.0;
        }
        let (viewport, place) = WINDOW.with(|w| w.borrow().viewport.unwrap());
        assert_ne!(viewport, egui::ViewportId::ROOT);
        let desktop = place.min + at.to_vec2();
        self.system.set_pointer(Some([desktop.x, desktop.y]));
        WINDOW.with(|w| {
            let mut w = w.borrow_mut();
            w.focused = true;
            w.hovered_files = paths.iter().map(|path| egui::HoveredFile { path: Some(path.clone()), mime: String::new() }).collect();
        });
        self.frames(1);
        WINDOW.with(|w| w.borrow_mut().dropped_files = paths.into_iter().map(|path| std::sync::Arc::new(OsDrop(path)) as _).collect());
        self.frames(12);
    }

    /// The pointer in the main window, which also puts the OS pointer there: the main window's
    /// content starts at the desktop origin.
    fn pointer(&mut self, pos: egui::Pos2, pressed: Option<bool>) {
        self.system.set_pointer(Some([pos.x, pos.y]));
        self.harness.input_mut().events.push(egui::Event::PointerMoved(pos));
        if pressed == Some(true) {
            self.frames(1);
        }
        if let Some(pressed) = pressed {
            self.harness.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        self.frames(1);
    }
}

#[derive(Debug)]
struct OsDrop(std::path::PathBuf);

impl egui::DroppedFile for OsDrop {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

fn rect(element: &Value) -> egui::Rect {
    let r: Vec<f32> = element["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
    egui::Rect::from_min_size(egui::pos2(r[0], r[1]), egui::vec2(r[2], r[3]))
}

/// Route a native-window file session through the framework, not directly to the dock's
/// already-flattened fallback. Only drops over a Timeline track with the preference on place a clip.
#[test]
fn files_dropped_on_the_native_timeline_reach_the_track_once() {
    let dir = tempfile::tempdir().unwrap();
    for (panel, element, enabled, expected) in
        [("Timeline", "timeline.track.V1.target", true, 1), ("Timeline", "timeline.track.V1.target", false, 0), ("Info", "panel.Info", true, 0)]
    {
        let mut d = Driver::new(5);
        d.harness.state_mut().session.prefs.timeline.drop_import_to_timeline = enabled;
        d.float(panel, [900.0, 120.0, 680.0, 420.0]);
        let path = dir.path().join(format!("native_{panel}_{enabled}.png"));
        image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 140, 220, 255])).save(&path).unwrap();
        let before = d.app().session.project.items.len();
        d.drop_files_at(element, vec![path]);
        let clips: usize = d.app().session.active_sequence().unwrap().video_tracks.iter().map(|track| track.items.len()).sum();
        assert_eq!(d.app().session.project.items.len(), before + 1, "{panel}: one bin import");
        assert_eq!(clips, expected, "{panel}, preference {enabled}: {}", d.app().ui.status);
    }
}

/// A dropped project is handled through the normal root confirmation path, not
/// substituted while the native dock body is drawing the old project. Cancel
/// leaves that project dirty, and later passes must not replay the drop.
#[test]
fn a_native_timeline_project_drop_asks_before_replacing_a_dirty_project() {
    let dir = tempfile::tempdir().unwrap();
    let current = dir.path().join("current.fcproj");
    let other = dir.path().join("other.fcproj");
    let mut destination = Session::default();
    destination.execute("file.newProject", json!({"name": "Drop target"})).unwrap();
    destination.execute("file.saveAs", json!({"path": other})).unwrap();

    let mut d = Driver::new(5);
    d.harness.state_mut().session.prefs.timeline.drop_import_to_timeline = true;
    d.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": current}}));
    d.ok("engine.execute", json!({"command": "file.newBin", "params": {"name": "Unsaved bin"}}));
    assert!(d.app().session.is_dirty());

    d.float("Timeline", [900.0, 120.0, 680.0, 420.0]);
    d.drop_files_at("timeline.track.V1.target", vec![other.clone()]);
    let asks = |d: &mut Driver| d.ok("ui.inspect", json!({}))["dialogs"].as_array().is_some_and(|ds| ds.iter().any(|dialog| dialog["key"] == "openProject"));
    assert!(asks(&mut d), "the drop asks before replacing the project");
    assert_eq!(d.app().session.path.as_deref(), current.to_str());
    assert!(d.app().session.is_dirty());

    d.ok("ui.click", json!({"id": "openProject.cancel"}));
    d.frames(12);
    assert!(!asks(&mut d), "the consumed drop must not open a second prompt");
    assert_eq!(d.app().session.path.as_deref(), current.to_str());
    assert!(d.app().session.is_dirty());
}

/// An app-modal prompt (the Save changes? question of Quit or Open Project) blocks the panels in
/// native windows through the dialog host: a click in the window changes nothing while it is open.
#[test]
fn the_quit_prompt_blocks_native_windows() {
    let prompts: [(&str, fn(&mut Driver)); 2] = [
        ("quit", |d| {
            d.harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
        }),
        ("open project", |d| {
            d.ok("ui.menu.invoke", json!({"id": "file.open"}));
        }),
    ];
    for (name, ask) in prompts {
        // File ▸ Open Project picks the project first; the prompt asks once one is chosen.
        let chosen = std::env::temp_dir().join(format!("fc-native-open-project-prompt-{}.fcproj", std::process::id()));
        let files = std::sync::Arc::new(craft::host::ScriptedFiles::answering([craft::host::Picked::Paths(vec![chosen])]));
        let mut d = Driver::with_files(5, files);
        d.float("Timeline", [900.0, 120.0, 680.0, 420.0]);
        d.ok("engine.execute", json!({"command": "sequence.addTracks", "params": {}}));
        assert!(d.app().session.is_dirty());
        ask(&mut d);
        d.frames(3);
        let open_dialogs = |d: &mut Driver| d.ok("ui.inspect", json!({}))["dialogs"].as_array().map_or(0, Vec::len);
        assert_eq!(open_dialogs(&mut d), 1, "{name}: the prompt asks first");
        let (playhead, selection, focused) = (d.app().session.playhead(), d.app().session.state.selection.clone(), d.app().ui.focused);
        let at = rect(&d.element("timeline.track.V1.target")).center();
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        WINDOW.with(|w| w.borrow_mut().focused = true);
        window_frame(&mut d, vec![egui::Event::PointerMoved(at)]);
        window_frame(&mut d, vec![button(true)]);
        window_frame(&mut d, vec![button(false)]);
        d.frames(3);
        assert_eq!(open_dialogs(&mut d), 1, "{name}: the prompt is still open");
        assert_eq!(
            (d.app().session.playhead(), d.app().session.state.selection.clone(), d.app().ui.focused),
            (playhead, selection, focused),
            "{name}: the native window took no input"
        );
    }
}

/// NTMapp: a floated Program monitor stays in view while the main window shows a dialog, unless the
/// two overlap: then the dialog has to be answered first. The other panels yield to any dialog.
#[test]
fn a_floated_viewer_stays_while_a_dialog_is_open() {
    let beside = [1700.0, 120.0, 640.0, 420.0]; // a second display: the main window is 1600 wide
    let over = [400.0, 200.0, 800.0, 560.0];
    for (panel, place, stays) in [("Program", beside, true), ("Source", beside, true), ("Program", over, false), ("Info", beside, false)] {
        let mut d = Driver::new(5);
        d.float(panel, place);
        d.ok("engine.execute", json!({"command": "sequence.addTracks", "params": {}}));
        let hidden = || WINDOW.with(|w| w.borrow().hidden);
        assert!(!hidden(), "{panel} at {place:?}: shown without a dialog");
        d.main_window().events.push(egui::ViewportEvent::Close);
        d.frames(5);
        let open_dialogs = |d: &mut Driver| d.ok("ui.inspect", json!({}))["dialogs"].as_array().map_or(0, Vec::len);
        assert_eq!(open_dialogs(&mut d), 1, "the question of Quit");
        assert_eq!(hidden(), !stays, "{panel} at {place:?} under a dialog");
        d.ok("ui.key", json!({"key": "Escape"}));
        d.frames(5);
        assert_eq!(open_dialogs(&mut d), 0);
        assert!(!hidden(), "{panel} at {place:?}: shown after the dialog");
    }
}

/// NTMapp: the other pages and the full-screen Program close the floated windows. Back in Edit the
/// monitor stands as before: an ordinary window that stays beside a dialog.
#[test]
fn a_floated_viewer_stands_as_before_after_another_page() {
    for page in ["export", "import", "home", "fullScreen"] {
        let mut d = Driver::new(5);
        d.float("Program", [1700.0, 120.0, 640.0, 420.0]);
        d.ok("engine.execute", json!({"command": "sequence.addTracks", "params": {}}));
        let go = |d: &mut Driver, mode: &str| match page {
            "fullScreen" => d.ok("ui.menu.invoke", json!({"id": "view.fullScreenProgram"})),
            _ => d.ok("ui.set", json!({"mode": mode})),
        };
        let shown = || WINDOW.with(|w| w.borrow().viewport.is_some());
        assert!(shown(), "{page}");
        go(&mut d, page);
        d.frames(5);
        assert!(!shown(), "{page} closes the window");
        go(&mut d, "edit");
        d.frames(5);
        assert!(shown(), "{page}: open again");
        assert_eq!(WINDOW.with(|w| w.borrow().level), Some(egui::WindowLevel::Normal), "{page}");
        d.main_window().events.push(egui::ViewportEvent::Close);
        d.frames(5);
        assert_eq!(d.ok("ui.inspect", json!({}))["dialogs"].as_array().map_or(0, Vec::len), 1, "{page}: the question of Quit");
        assert!(!WINDOW.with(|w| w.borrow().hidden), "{page}: the monitor stays beside the dialog");
    }
}

/// NTMapp: with the Program monitor in a window of its own the paused app rests too
/// (storytold/filmcraft#6552).
#[test]
fn a_paused_app_with_a_floated_viewer_rests() {
    let mut d = Driver::new(5);
    d.float("Program", [1700.0, 120.0, 640.0, 420.0]);
    crate::idle_ui::animate(&d.harness);
    let rest = crate::idle_ui::comes_to_rest("a Program monitor in its own window", || {
        d.frame();
        crate::idle_ui::unrest(&d.harness)
    });
    assert_eq!(rest, Ok(()));
}

/// NTMapp: a floated Program monitor stands like an ordinary window, so another program's window
/// does not send it to the bottom, but has no taskbar entry: it comes in front with the main window,
/// once for each time that takes the focus, and goes away with it when it is minimized.
#[test]
fn a_floated_viewer_comes_forward_with_the_main_window() {
    use egui::WindowLevel::{AlwaysOnTop, Normal};
    let mut d = Driver::new(5);
    d.float("Program", [1700.0, 120.0, 640.0, 420.0]);
    let stands = || WINDOW.with(|w| (w.borrow().level, w.borrow().taskbar, w.borrow().hidden));
    let raised = || WINDOW.with(|w| std::mem::take(&mut w.borrow_mut().level_commands));
    assert_eq!(stands(), (Some(Normal), Some(false), false));
    raised();
    for _ in 0..2 {
        d.main_window().focused = Some(false);
        d.frames(4);
        assert_eq!((stands(), raised()), ((Some(Normal), Some(false), false), vec![]), "another program is in use");
        d.main_window().focused = Some(true);
        d.frames(4);
        assert_eq!((stands(), raised()), ((Some(Normal), Some(false), false), vec![AlwaysOnTop, Normal]), "the main window came forward");
    }
    d.main_window().minimized = Some(true);
    d.frames(4);
    assert!(stands().2, "minimized with the main window");
    d.main_window().minimized = Some(false);
    d.frames(4);
    assert_eq!(stands(), (Some(Normal), Some(false), false));
}

/// NTMapp: a dialog over the floated Program monitor can end by itself while another program is in
/// use (an export that is done): on Windows the monitor stays behind that program's windows until the
/// app is used again.
#[test]
fn a_floated_viewer_does_not_come_up_over_another_program() {
    use egui::WindowLevel::{AlwaysOnBottom, AlwaysOnTop, Normal};
    let mut d = Driver::new(5);
    craft::ui::testing::windows::set_os(&d.harness.ctx, craft::host::target::Os::Windows);
    d.float("Program", [400.0, 200.0, 800.0, 560.0]);
    let stands = || WINDOW.with(|w| (w.borrow().level, w.borrow().hidden));
    assert_eq!(stands(), (Some(Normal), false));
    d.harness.state_mut().ui.failed_link = Some(Default::default());
    d.frames(5);
    assert!(stands().1, "hidden under the dialog");
    d.main_window().focused = Some(false);
    d.frames(4);
    d.harness.state_mut().ui.failed_link = None;
    d.frames(5);
    assert_eq!(stands(), (Some(AlwaysOnBottom), false), "behind the program in use");
    WINDOW.with(|w| w.borrow_mut().level_commands.clear());
    d.main_window().focused = Some(true);
    d.frames(4);
    assert_eq!(stands(), (Some(Normal), false));
    let commands = WINDOW.with(|w| w.borrow().level_commands.clone());
    assert!(commands.contains(&AlwaysOnTop) && commands.last() == Some(&Normal), "in front of the main window: {commands:?}");
}

/// Files dropped on a panel in its own OS window import into the bin and place nothing, wherever
/// the Timeline preference points.
#[test]
fn files_dropped_on_native_windows_import_to_the_bin() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = Driver::new(5);
    d.harness.state_mut().session.prefs.timeline.drop_import_to_timeline = true;
    d.float("Info", [900.0, 120.0, 680.0, 420.0]);
    let path = dir.path().join("native_import.png");
    image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 140, 220, 255])).save(&path).unwrap();
    let before = d.app().session.project.items.len();
    d.drop_files_at("panel.Info", vec![path]);
    let clips: usize = d.app().session.active_sequence().unwrap().video_tracks.iter().map(|track| track.items.len()).sum();
    assert_eq!(d.app().session.project.items.len(), before + 1, "one bin import");
    assert_eq!(clips, 0, "imported, not placed: {}", d.app().ui.status);
}

/// A Source Monitor drag in the main window reaches the Timeline in its own OS window, and drops
/// the clip there.
#[test]
fn a_source_drag_drops_on_a_timeline_in_its_own_window() {
    let mut d = Driver::new(5);
    let place = egui::pos2(900.0, 120.0);
    d.float("Timeline", [place.x, place.y, 680.0, 420.0]);
    let clips = |d: &Driver| d.app().session.active_sequence().map_or(0, |q| q.video_tracks.iter().map(|t| t.items.len()).sum::<usize>());
    assert_eq!(clips(&d), 0);
    let row = d.element("timeline.track.V1.target");
    assert!(row["window"].is_u64(), "{row}");
    let panel = rect(&d.element("panel.Timeline"));
    // In the native window's coordinates, then on the desktop, where the main window's
    // content starts at the origin.
    let local = egui::pos2(panel.min.x + d.app().ui.timeline.header_w + 60.0, rect(&row).center().y);
    let to = place + local.to_vec2();
    let from = rect(&d.element("source.drag.video")).center();
    d.pointer(from, Some(true));
    d.pointer(from + egui::vec2(0.0, 9.0), None);
    d.pointer(to, None);
    d.pointer(to, None);
    d.pointer(to, Some(false));
    d.frames(3);
    assert_eq!(clips(&d), 1, "status: {}", d.app().ui.status);
}

/// A drag from a Source Monitor in its own OS window reaches the Timeline in the main window,
/// and drops the clip there (#4784).
#[test]
fn a_source_drag_from_its_own_window_drops_on_the_main_timeline() {
    drag_from_a_native_window_to_the_main_timeline("Source", "source.drag.video");
}

/// A drag from a Project panel in its own OS window reaches the Timeline in the main window,
/// and drops the clip there (#4784).
#[test]
fn a_project_item_drag_from_its_own_window_drops_on_the_main_timeline() {
    drag_from_a_native_window_to_the_main_timeline("Project", "project.item.5");
}

/// Float `panel` into its own OS window, drag the element `from` there onto V1 of the main
/// window's Timeline, and see one clip land.
fn drag_from_a_native_window_to_the_main_timeline(panel: &str, from: &str) {
    let mut d = Driver::new(5);
    // the clip at the top of the Project panel, not in a bin
    let root = d.app().session.project.root.id.0;
    d.ok("engine.execute", json!({"command": "project.moveToBin", "params": {"items": [5], "bin": root}}));
    let place = egui::pos2(900.0, 120.0);
    d.float(panel, [place.x, place.y, 680.0, 420.0]);
    let clips = |d: &Driver| d.app().session.active_sequence().map_or(0, |q| q.video_tracks.iter().map(|t| t.items.len()).sum::<usize>());
    assert_eq!(clips(&d), 0);
    let handle = d.element(from);
    assert!(handle["window"].is_u64(), "the floated {panel} is in its own OS window: {handle}");
    let row = d.element("timeline.track.V1.target");
    assert!(row["window"].is_null(), "{row}");
    // In the native window's coordinates: the main window's content starts at the desktop
    // origin, so a main-window point is the desktop point less the native window's place.
    let from = rect(&handle).center();
    let to = egui::pos2(rect(&d.element("panel.Timeline")).min.x + d.app().ui.timeline.header_w + 60.0, rect(&row).center().y) - place.to_vec2();
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    WINDOW.with(|w| w.borrow_mut().focused = true);
    window_frame(&mut d, vec![egui::Event::PointerMoved(from)]);
    window_frame(&mut d, vec![button(from, true)]);
    window_frame(&mut d, vec![egui::Event::PointerMoved(from + egui::vec2(0.0, 9.0))]);
    window_frame(&mut d, vec![egui::Event::PointerMoved(to)]);
    window_frame(&mut d, vec![egui::Event::PointerMoved(to)]);
    window_frame(&mut d, vec![button(to, false)]);
    d.frames(3);
    assert_eq!(clips(&d), 1, "status: {}", d.app().ui.status);
}

/// The window's events for its next frame, and that frame.
fn window_frame(d: &mut Driver, events: Vec<egui::Event>) {
    WINDOW.with(|w| w.borrow_mut().events.extend(events));
    d.frames(1);
}

/// One frame whose window events the stand-in re-delivers on a discarded second pass (see
/// `WindowIo::replay_window_events`), so the dock forwards the same batch twice in one frame.
fn window_frame_replayed(d: &mut Driver, events: Vec<egui::Event>) {
    WINDOW.with(|w| {
        let mut w = w.borrow_mut();
        w.events.extend(events);
        w.replay_window_events = true;
    });
    d.frames(1);
}

fn key_event(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }
}

fn click_in(d: &mut Driver, undock: bool, at: egui::Pos2) {
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    if undock {
        WINDOW.with(|w| w.borrow_mut().focused = true);
        window_frame(d, vec![egui::Event::PointerMoved(at)]);
        window_frame(d, vec![button(true)]);
        window_frame(d, vec![button(false)]);
    } else {
        d.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        d.frames(1);
        d.harness.input_mut().events.push(button(true));
        d.frames(1);
        d.harness.input_mut().events.push(button(false));
        d.frames(1);
    }
    d.frames(2);
}

/// Presses or releases `key` in the main window, or in the floating one when `undock`;
/// a replayed press is forwarded again on the frame's second pass.
fn tap_key(d: &mut Driver, undock: bool, key: egui::Key, pressed: bool, replay: bool) {
    let event = key_event(key, pressed, egui::Modifiers::NONE);
    if undock && replay && pressed {
        window_frame_replayed(d, vec![event]);
    } else if undock {
        window_frame(d, vec![event]);
    } else {
        d.harness.input_mut().events.push(event);
        d.frames(1);
    }
}

/// Taps `key` in the Timeline (in its own window when `undock`) and checks the effect of its one command.
/// A replayed press reaches the dock twice in its frame and must still run once.
fn assert_key(d: &mut Driver, undock: bool, key: egui::Key, replay: bool) {
    d.harness.state_mut().stop();
    let rate = d.app().session.sequence_rate();
    let middle = rate.tick_of(12);
    d.harness.state_mut().session.set_playhead(middle);
    d.frames(2);
    // K must stop a running playback, so it has one to stop.
    if key == egui::Key::K {
        d.harness.state_mut().play(1.0);
    }
    let playing = d.app().playback.playing;
    let before = d.app().session.playhead();
    tap_key(d, undock, key, true, replay);
    // The press queues its command in the pass; the app drains it at the next frame's input hook.
    d.frames(1);
    let (after_playing, speed) = (d.app().playback.playing, d.app().playback.speed);
    let after = d.app().session.playhead();
    tap_key(d, undock, key, false, false);
    d.frames(2);
    match key {
        egui::Key::J => assert_eq!(speed, -1.0, "J shuttles left"),
        egui::Key::K => assert!(!after_playing, "K stops playback"),
        egui::Key::L => assert_eq!(speed, 1.0, "L shuttles right"),
        egui::Key::Space => assert_eq!(after_playing, !playing, "Space toggles playback once"),
        egui::Key::ArrowLeft => assert_eq!(after.0, before.0 - rate.frame_duration().0, "Left steps back exactly one frame"),
        egui::Key::ArrowRight => assert_eq!(after.0, before.0 + rate.frame_duration().0, "Right steps forward exactly one frame"),
        _ => unreachable!(),
    }
}

/// Opens the demo's own sequence in place of the empty one [`Driver::new`] made.
fn open_demo_sequence(d: &mut Driver) {
    let main = d
        .app()
        .session
        .project
        .items
        .values()
        .find(|item| matches!(item.kind, filmcraft_project::ItemKind::Sequence(_)) && item.duration().0 > 0)
        .map(|item| item.id.0)
        .expect("the demo sequence");
    d.ok("engine.execute", json!({"command": "sequence.open", "params": {"item": main}}));
}

/// Keys pressed in a floating Timeline run their commands, once: the dock hands over the keys
/// nothing in the window took, and the app runs them as the main window's. Docked before
/// undocking, floating and after redocking behave alike; a text field keeps its own keys.
#[test]
fn floating_timeline_keys_run_their_commands_once() {
    let keys = [egui::Key::J, egui::Key::K, egui::Key::L, egui::Key::Space, egui::Key::ArrowLeft, egui::Key::ArrowRight];
    let mut d = Driver::new(5);
    open_demo_sequence(&mut d);
    d.ok("ui.set", json!({"focused": "Timeline"}));
    d.frames(2);
    for key in keys {
        assert_key(&mut d, false, key, false);
    }
    d.float("Timeline", [900.0, 120.0, 680.0, 420.0]);
    // A press in the tracks focuses the floating Timeline. The window leaves the arrow keys over
    // (nothing there takes them); they must still step the playhead.
    let tracks = rect(&d.element("timeline.tracks")).center();
    click_in(&mut d, true, tracks);
    for key in keys {
        assert_key(&mut d, true, key, false);
    }
    // The same press forwarded again on the discarded second pass of its frame (Space would
    // toggle twice, an arrow step twice) still runs its command once.
    for key in [egui::Key::Space, egui::Key::ArrowRight] {
        assert_key(&mut d, true, key, true);
    }
    d.ok("ui.menu.invoke", json!({"id": "window.panel.dock", "params": {"panel": "Timeline"}}));
    d.frames(4);
    d.ok("ui.set", json!({"focused": "Timeline"}));
    d.frames(2);
    for key in keys {
        assert_key(&mut d, false, key, false);
    }
    // A text field in a floating panel keeps its keys: typing never toggles a shortcut.
    d.float("Project", [900.0, 120.0, 680.0, 420.0]);
    d.frames(3);
    let search = rect(&d.element("project.search")).center();
    click_in(&mut d, true, search);
    let snap = d.app().session.state.snapping;
    window_frame(&mut d, vec![key_event(egui::Key::S, true, egui::Modifiers::NONE)]);
    window_frame(&mut d, vec![egui::Event::Text("s".to_owned())]);
    window_frame(&mut d, vec![key_event(egui::Key::S, false, egui::Modifiers::NONE)]);
    d.frames(2);
    assert_eq!(d.element("project.search")["value"], json!("s"), "the floating search field typed the key");
    assert_eq!(d.app().session.state.snapping, snap, "S is not a shortcut while a text field has the keys");
}

/// NTMapp: a click on a clip in a floating Timeline leaves Space and the arrows with the transport, as it does in the
/// main window.
#[test]
fn space_and_arrows_work_after_a_click_on_a_clip_in_a_floating_timeline() {
    let mut d = Driver::new(5);
    open_demo_sequence(&mut d);
    d.float("Timeline", [900.0, 120.0, 680.0, 420.0]);
    let sequence = d.app().session.active_sequence().unwrap();
    let clip = sequence.video_tracks[0].items[0].clone();
    // Linked Selection is on, so the click takes the clip's sound along.
    let sound = sequence.audio_tracks[0].items.iter().find(|item| item.link.is_some() && item.link == clip.link).expect("the demo clip has its sound").id;
    let at = rect(&d.element(&format!("timeline.clip.{}", clip.id.0))).center();
    click_in(&mut d, true, at);
    assert_eq!(d.app().session.state.selection, vec![clip.id, sound], "premise: the click is on the clip");
    for key in [egui::Key::Space, egui::Key::ArrowLeft, egui::Key::ArrowRight] {
        assert_key(&mut d, true, key, false);
    }
}

/// NTMapp: with a panel in a window of its own in use, what was clicked there keeps its arrows, while the clip that was
/// clicked before in the main window gives them up, also once the panel is docked again.
#[test]
fn arrows_belong_to_the_panel_in_use_in_whichever_window_it_is() {
    let arrows = [egui::Key::ArrowLeft, egui::Key::ArrowRight];
    let mut d = Driver::new(5);
    open_demo_sequence(&mut d);
    d.float("Project", [900.0, 120.0, 680.0, 420.0]);
    let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[0].id.0;
    let at = rect(&d.element(&format!("timeline.clip.{clip}"))).center();
    click_in(&mut d, false, at);
    let bin = rect(&d.elements("project.bin.")[0]).center();
    click_in(&mut d, true, bin);
    assert_eq!(d.app().ui.focused, filmcraft_ui_egui::dock::PanelKind::Project, "premise: the click on a bin puts its panel in use");
    let playhead = d.app().session.playhead();
    for pressed in [true, false] {
        tap_key(&mut d, true, egui::Key::ArrowDown, pressed, false);
    }
    d.frames(2);
    assert_eq!(d.app().session.playhead(), playhead, "Down goes to the next bin");
    for key in arrows {
        assert_key(&mut d, false, key, false);
    }
    d.ok("ui.menu.invoke", json!({"id": "window.panel.dock", "params": {"panel": "Project"}}));
    d.frames(4);
    for key in arrows {
        assert_key(&mut d, false, key, false);
    }
}

/// NTMapp: so does a frame in which the main window runs a second pass and first measures its panels, as while the bar of the
/// Program monitor scrolls during playback: what was clicked in the panel's own window keeps its arrows.
#[test]
fn arrows_stay_with_a_list_in_a_window_of_its_own_after_a_second_pass_of_the_main_window() {
    let mut d = Driver::new(5);
    open_demo_sequence(&mut d);
    d.float("Project", [900.0, 120.0, 680.0, 420.0]);
    let bin = rect(&d.elements("project.bin.")[0]).center();
    click_in(&mut d, true, bin);
    assert_eq!(d.app().ui.focused, filmcraft_ui_egui::dock::PanelKind::Project, "premise: the click on a bin puts its panel in use");
    let playhead = d.app().session.playhead();
    for key in [egui::Key::ArrowDown, egui::Key::ArrowRight] {
        window_frame_replayed(&mut d, vec![egui::Event::PointerMoved(bin)]);
        for pressed in [true, false] {
            tap_key(&mut d, true, key, pressed, false);
        }
        d.frames(2);
        assert_eq!(d.app().session.playhead(), playhead, "{key:?} is the list's");
    }
}

/// NTMapp: while the main window is in full screen a floating panel stands inside it. What was clicked there gives up its
/// arrows as it does anywhere else: a clip in the Timeline at once, a bin once another panel is in use.
#[test]
fn arrows_step_the_playhead_after_a_click_in_a_panel_that_floats_inside_the_main_window() {
    use filmcraft_ui_egui::dock::PanelKind;
    let arrows = [egui::Key::ArrowLeft, egui::Key::ArrowRight];
    let in_full_screen = |panel: &str| {
        let mut d = Driver::new(5);
        open_demo_sequence(&mut d);
        d.float(panel, [900.0, 120.0, 680.0, 420.0]);
        d.main_window().fullscreen = Some(true);
        d.frames(6);
        assert!(WINDOW.with(|w| w.borrow().viewport.is_none()), "premise: {panel} has no window of its own");
        d
    };
    let mut d = in_full_screen("Timeline");
    let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[0].id;
    let at = rect(&d.element(&format!("timeline.clip.{}", clip.0))).center();
    click_in(&mut d, false, at);
    assert!(d.app().session.state.selection.contains(&clip), "premise: the click is on the clip");
    for key in arrows {
        assert_key(&mut d, false, key, false);
    }

    let mut d = in_full_screen("Project");
    let bin = rect(&d.elements("project.bin.")[0]).center();
    click_in(&mut d, false, bin);
    assert_eq!(d.app().ui.focused, PanelKind::Project, "premise: the click on a bin puts its panel in use");
    let playhead = d.app().session.playhead();
    for pressed in [true, false] {
        tap_key(&mut d, false, egui::Key::ArrowDown, pressed, false);
    }
    d.frames(2);
    assert_eq!(d.app().session.playhead(), playhead, "Down goes to the next bin");
    let tab = rect(&d.element("panel.tab.EffectControls")).center();
    click_in(&mut d, false, tab);
    assert_eq!(d.app().ui.focused, PanelKind::EffectControls, "premise: the panel of the tab is in use");
    for key in arrows {
        assert_key(&mut d, false, key, false);
    }
}

/// NTMapp: Backspace in the window of a panel with something of its own to clear spares the clip that is selected, also where
/// a set of shortcuts gives it to Ripple Delete.
#[test]
fn backspace_in_a_floating_history_asks_there_and_spares_the_clip() {
    let mut d = Driver::new(5);
    let run = |d: &mut Driver, command: &str, params: Value| d.ok("engine.execute", json!({"command": command, "params": params}));
    let item = run(&mut d, "file.newColorMatte", json!({"seconds": 1, "color": "#408080"}))["item"].clone();
    for second in 0..3 {
        run(&mut d, "timeline.place", json!({"item": item, "track": "V1", "seconds": second}));
    }
    let clips = |d: &Driver| -> Vec<_> { d.app().session.active_sequence().unwrap().video_tracks[0].items.iter().map(|clip| (clip.id, clip.start)).collect() };
    let placed = clips(&d);
    run(&mut d, "markers.add", json!({}));
    run(&mut d, "shortcuts.loadPreset", json!({"name": "Final Cut Pro Compatible"}));
    d.float("History", [900.0, 120.0, 680.0, 420.0]);
    let before_the_marker = d.app().session.history.undo.len() - 1;
    let row = rect(&d.element(&format!("history.row.{before_the_marker}"))).center();
    click_in(&mut d, true, row);
    assert!(d.app().session.history.can_redo(), "premise: the click goes back before the marker");
    assert_eq!(d.app().ui.focused, filmcraft_ui_egui::dock::PanelKind::History, "premise: the panel in the window is in use");
    run(&mut d, "timeline.select", json!({"clips": [placed[1].0.0]}));
    d.frames(2);
    for pressed in [true, false] {
        tap_key(&mut d, true, egui::Key::Backspace, pressed, false);
    }
    d.frames(3);
    assert_eq!(clips(&d), placed, "no clip goes");
    assert!(!d.elements("history.deleteRedoable").is_empty(), "the panel asks about the steps after the current one");
}

/// NTMapp: while no control has the keys of a monitor's own window, its picture gets the arrows and does nothing with them:
/// they step the playhead, as in the main window.
#[test]
fn arrows_step_frames_in_a_floating_monitor_before_a_click() {
    let mut d = Driver::new(5);
    open_demo_sequence(&mut d);
    d.ok("ui.panel.show", json!({"panel": "Program"}));
    d.float("Program", [900.0, 120.0, 680.0, 420.0]);
    assert_eq!(d.app().ui.focused, filmcraft_ui_egui::dock::PanelKind::Program, "premise: the monitor is in use");
    WINDOW.with(|w| w.borrow_mut().focused = true);
    for key in [egui::Key::ArrowLeft, egui::Key::ArrowRight] {
        assert_key(&mut d, true, key, false);
    }
}

/// NTMapp: a new title with its settings in Properties, and the fonts for its list, which is empty until they are found.
fn show_a_title(d: &mut Driver) -> filmcraft_project::ClipId {
    open_demo_sequence(d);
    let title = d.ok("engine.execute", json!({"command": "graphics.newText", "params": {"text": "Title"}}))["clip"].as_u64().unwrap();
    d.ok("engine.execute", json!({"command": "timeline.select", "params": {"clips": [title]}}));
    d.ok("ui.panel.show", json!({"panel": "Properties"}));
    let started = std::time::Instant::now();
    while !craft::font_catalog::Catalog::global().is_ready() {
        assert!(started.elapsed().as_secs() < 120, "the font catalog's scan does not end");
        std::thread::sleep(std::time::Duration::from_millis(10));
        d.frames(1);
    }
    filmcraft_project::ClipId(title)
}

/// NTMapp: where the open list of fonts in `window` shows the ones that are not picked, top to bottom.
fn other_fonts(d: &Driver, window: egui::ViewportId) -> Vec<egui::Rect> {
    use craft::ui::runtime::{access::Role, windows::WindowHost};
    let Some(tree) = WindowHost::of(&d.harness.ctx).access_tree_view(window) else { return Vec::new() };
    let is_list = |key| tree.role_of(key) == Some(Role::LIST_BOX) && tree.name_of(key) == Some("Fonts");
    let holders = |key| std::iter::successors(tree.parent_of_key(key), |holder| tree.parent_of_key(*holder));
    let list = |key| holders(key).find(|holder| is_list(*holder)).and_then(|list| tree.bounds_of(list));
    let is_line = |key| [Role::TREE_ITEM, Role::LIST_BOX_OPTION, Role::LIST_ITEM].map(Some).contains(&tree.role_of(key));
    let others = tree.keys().into_iter().filter(|key| is_line(*key) && tree.selected_of(*key) != Some(true) && !tree.is_disabled_key(*key));
    // some lines are drawn above and below those that show
    let shown = |key| tree.bounds_of(key).filter(|line| list(key).is_some_and(|list| list.contains_rect(*line)));
    let mut lines: Vec<egui::Rect> = others.filter_map(shown).collect();
    lines.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    lines
}

/// NTMapp: picks another font in Properties with the mouse. When the panel floats (`undock`), the list opens in a window of
/// its own, which gets the click.
fn pick_a_font(d: &mut Driver, undock: bool) {
    // Essential Graphics shows the same field in the main window
    let font = |d: &mut Driver| {
        let fields = d.elements("graphics.prop.font");
        fields.into_iter().find(|field| field["window"].is_u64() == undock).expect("premise: Properties shows the font")
    };
    // where it is docked, the panel is lower than what it shows
    for _ in 0..40 {
        let panel = rect(&d.element("panel.Properties"));
        if undock || panel.contains_rect(rect(&font(d))) {
            break;
        }
        d.ok("ui.scroll", json!({"x": panel.center().x, "y": panel.center().y, "dy": -40.0}));
        d.frames(3);
    }
    let field = font(d);
    click_in(d, undock, rect(&field).center());
    d.frames(4);
    let list = WINDOW.with(|w| w.borrow().list).map(|(list, _)| list);
    assert_eq!(list.is_some(), undock, "premise: the list of a floating panel has a window of its own");
    let fonts = other_fonts(d, list.unwrap_or(egui::ViewportId::ROOT));
    let at = fonts.get(fonts.len() / 2).expect("premise: the list shows other fonts").center();
    if undock {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        for event in [egui::Event::PointerMoved(at), button(true), button(false)] {
            WINDOW.with(|w| w.borrow_mut().list_events.push(event));
            d.frames(1);
        }
    } else {
        click_in(d, false, at);
    }
    d.frames(4);
    assert_ne!(font(d)["value"], field["value"], "premise: the click picks another font");
}

/// NTMapp: a click on a font in the list of a floating panel leaves Space with the transport too: the field in the panel's
/// window kept the keys.
#[test]
fn space_plays_after_a_font_was_picked_in_a_floating_panel() {
    let mut d = Driver::new(5);
    show_a_title(&mut d);
    d.float("Properties", [900.0, 40.0, 420.0, 860.0]);
    pick_a_font(&mut d, true);
    assert_key(&mut d, true, egui::Key::Space, false);
}

/// NTMapp: a title that is open in one window can't get the keys of another, so the field of its font keeps them once one
/// was picked there: with nobody typing, Backspace would delete the title's clip.
#[test]
fn backspace_spares_an_open_title_once_its_font_was_picked_in_another_window() {
    let mut deleted = Vec::new();
    for (floating, place) in [("Program", [1700.0, 120.0, 640.0, 420.0]), ("Properties", [900.0, 40.0, 420.0, 860.0])] {
        let mut d = Driver::new(5);
        let title = show_a_title(&mut d);
        d.float(floating, place);
        d.ok("ui.set", json!({"gfxEdit": {"clip": title.0, "layer": 0, "caret": 5, "anchor": 5}}));
        d.frames(4);
        let undock = floating == "Properties";
        pick_a_font(&mut d, undock);
        assert!(d.app().ui.gfx_edit.is_some(), "premise, {floating} floats: the title stays open");
        for pressed in [true, false] {
            tap_key(&mut d, undock, egui::Key::Backspace, pressed, false);
        }
        d.frames(3);
        if d.app().session.active_sequence().unwrap().find_item(title).is_none() {
            deleted.push(floating);
        }
    }
    assert!(deleted.is_empty(), "Backspace deleted the title's clip while {deleted:?} floated");
}

/// A number typed in a panel and not entered yet, and where a clip keeps it.
struct Typed {
    panel: &'static str,
    field: &'static str,
    text: &'static str,
    kept: fn(&filmcraft_project::TrackItem) -> f64,
}

/// The parameter `param` of the clip's `effect` at its start.
fn parameter(clip: &filmcraft_project::TrackItem, effect: &str, param: &str) -> f64 {
    clip.effect(effect).and_then(|effect| effect.param(param)).and_then(|param| param.value.as_f64()).unwrap_or(f64::NAN)
}

/// Which of the two stands in a window of its own on the second display.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Apart {
    Neither,
    ThePanel,
    TheTimeline,
}

/// A click with `button` at `at` in the floated window, or in the main one, which the OS gives the focus with it.
fn click_after_a_window_change(d: &mut Driver, floated: bool, button: egui::PointerButton, at: egui::Pos2) {
    let there_is_one = WINDOW.with(|w| w.borrow().viewport.is_some());
    WINDOW.with(|w| {
        let mut w = w.borrow_mut();
        if there_is_one && w.focused != floated {
            w.focused = floated;
            w.events.push(egui::Event::WindowFocused(floated));
        }
    });
    if d.main_window().focused != Some(!floated) {
        d.main_window().focused = Some(!floated);
        let input = d.harness.input_mut();
        input.focused = !floated;
        input.events.push(egui::Event::WindowFocused(!floated));
    }
    let press = |pressed| egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE };
    for event in [egui::Event::PointerMoved(at), press(true), press(false)] {
        if floated {
            window_frame(d, vec![event]);
        } else {
            d.harness.input_mut().events.push(event);
            d.frames(1);
        }
    }
    d.frames(3);
}

/// The first two clips with a picture, or with sound for a panel about sound.
fn two_clips(d: &Driver, sound: bool) -> [filmcraft_project::ClipId; 2] {
    let sequence = d.app().session.active_sequence().unwrap();
    let track = if sound { &sequence.audio_tracks[0] } else { &sequence.video_tracks[0] };
    [track.items[0].id, track.items[1].id]
}

/// Types `typed` for one clip and clicks another without Enter: the first clip gets the number, the other stays as it
/// was, whichever button clicks and whichever of the two panels stands in a window of its own.
fn a_number_goes_to_the_clip_it_was_typed_for(typed: &Typed) {
    let mut wrong = Vec::new();
    for apart in [Apart::Neither, Apart::ThePanel, Apart::TheTimeline] {
        for button in [egui::PointerButton::Primary, egui::PointerButton::Secondary] {
            let mut d = Driver::new(5);
            open_demo_sequence(&mut d);
            let clips = two_clips(&d, typed.panel == "EssentialSound");
            let ids = clips.map(|clip| clip.0);
            let run = |d: &mut Driver, command: &str, params: Value| d.ok("engine.execute", json!({"command": command, "params": params}));
            match typed.panel {
                "LumetriColor" => {
                    run(&mut d, "effects.apply", json!({"clips": ids, "effect": "lumetri"}));
                }
                "EssentialSound" => {
                    run(&mut d, "essentialSound.setType", json!({"clips": ids, "type": "dialogue"}));
                    run(&mut d, "essentialSound.set", json!({"clips": ids, "key": "volume.on", "value": true}));
                }
                _ => {}
            }
            run(&mut d, "timeline.select", json!({"clips": [ids[0]]}));
            d.ok("ui.panel.show", json!({"panel": typed.panel}));
            let beside = [1700.0, 40.0, 900.0, 800.0]; // the main window is 1600 wide
            match apart {
                Apart::Neither => {}
                Apart::ThePanel => d.float(typed.panel, beside),
                Apart::TheTimeline => d.float("Timeline", beside),
            }
            d.ok("ui.menu.invoke", json!({"id": "view.zoomToSequence"}));
            d.frames(6);
            let kept = |d: &Driver| {
                let sequence = d.app().session.active_sequence().unwrap();
                clips.map(|clip| (typed.kept)(sequence.find_item(clip).unwrap().1))
            };
            let before = kept(&d);
            let in_window = apart == Apart::ThePanel;
            let field = rect(&d.element(typed.field)).center();
            click_after_a_window_change(&mut d, in_window, egui::PointerButton::Primary, field);
            for event in [key_event(egui::Key::A, true, egui::Modifiers::COMMAND), egui::Event::Text(typed.text.to_owned())] {
                if in_window {
                    window_frame(&mut d, vec![event]);
                } else {
                    d.harness.input_mut().events.push(event);
                    d.frames(1);
                }
            }
            d.frames(2);
            let waiting = kept(&d);
            let other = rect(&d.element(&format!("timeline.clip.{}", ids[1]))).center();
            click_after_a_window_change(&mut d, apart == Apart::TheTimeline, button, other);
            let after = kept(&d);
            let selected = d.app().session.state.selection.clone();
            let state = format!("{apart:?} apart, {button:?}: before {before:?}, typed {waiting:?}, after {after:?}, selected {selected:?} of {clips:?}");
            if after != [typed.text.parse().unwrap(), before[1]] || !selected.contains(&clips[1]) {
                wrong.push(state);
            }
        }
    }
    assert!(wrong.is_empty(), "{}: {wrong:#?}", typed.panel);
}

/// NTMapp: a number typed for a clip was lost, or went to the next clip, when the click that ended the typing was on that
/// clip in another window (a panel on the second display), or a right click.
#[test]
fn a_number_typed_in_effect_controls_goes_to_its_clip() {
    let kept: fn(&filmcraft_project::TrackItem) -> f64 = |clip| parameter(clip, "motion", "scale");
    a_number_goes_to_the_clip_it_was_typed_for(&Typed { panel: "EffectControls", field: "effectControls.motion.scale", text: "37", kept });
}

/// NTMapp: see [`a_number_typed_in_effect_controls_goes_to_its_clip`].
#[test]
fn a_number_typed_in_properties_goes_to_its_clip() {
    let kept: fn(&filmcraft_project::TrackItem) -> f64 = |clip| parameter(clip, "motion", "scale");
    a_number_goes_to_the_clip_it_was_typed_for(&Typed { panel: "Properties", field: "properties.motion.scale.value", text: "37", kept });
}

/// NTMapp: see [`a_number_typed_in_effect_controls_goes_to_its_clip`].
#[test]
fn a_number_typed_in_color_grading_goes_to_its_clip() {
    let kept: fn(&filmcraft_project::TrackItem) -> f64 = |clip| parameter(clip, "lumetri", "exposure");
    a_number_goes_to_the_clip_it_was_typed_for(&Typed { panel: "LumetriColor", field: "lumetri.param.exposure.field", text: "1.5", kept });
}

/// NTMapp: see [`a_number_typed_in_effect_controls_goes_to_its_clip`].
#[test]
fn a_volume_typed_in_essential_sound_goes_to_its_clip() {
    let kept: fn(&filmcraft_project::TrackItem) -> f64 = |clip| clip.essential.as_ref().map_or(f64::NAN, |sound| sound.volume.level_db);
    a_number_goes_to_the_clip_it_was_typed_for(&Typed { panel: "EssentialSound", field: "essentialSound.volume.levelDb.value", text: "-3", kept });
}

/// NTMapp: a number typed for a parameter with keyframes goes to the key under the playhead it was typed at, also when the
/// click that ends the typing moves the playhead: on the ruler of the Timeline, on the bar under the program or on the
/// ruler of the panel itself, whichever of them is drawn first or stands in another window.
#[test]
fn a_number_typed_for_a_keyframe_stays_at_its_time() {
    let mut wrong = Vec::new();
    for (panel, field, effect, param, text) in [
        ("EffectControls", "effectControls.motion.scale", "motion", "scale", "37"),
        ("Properties", "properties.motion.scale.value", "motion", "scale", "37"),
        ("LumetriColor", "lumetri.param.exposure.field", "lumetri", "exposure", "1.5"),
    ] {
        let of_the_panel = (panel == "EffectControls").then_some("effectControls.ruler");
        for (apart, bar) in [Apart::Neither, Apart::ThePanel, Apart::TheTimeline]
            .into_iter()
            .flat_map(|apart| ["timeline.ruler", "program.scrubBar"].into_iter().chain(of_the_panel).map(move |bar| (apart, bar)))
        {
            let mut d = Driver::new(5);
            open_demo_sequence(&mut d);
            let [clip, _] = two_clips(&d, false);
            let run = |d: &mut Driver, command: &str, params: Value| d.ok("engine.execute", json!({"command": command, "params": params}));
            if effect == "lumetri" {
                run(&mut d, "effects.apply", json!({"clips": [clip.0], "effect": effect}));
            }
            run(&mut d, "timeline.select", json!({"clips": [clip.0]}));
            d.ok("ui.panel.show", json!({"panel": panel}));
            match apart {
                Apart::Neither => {}
                Apart::ThePanel => d.float(panel, [1700.0, 40.0, 900.0, 800.0]),
                Apart::TheTimeline => d.float("Timeline", [1700.0, 40.0, 900.0, 800.0]),
            }
            d.ok("ui.menu.invoke", json!({"id": "view.zoomToSequence"}));
            run(&mut d, "playhead.set", json!({"frame": 5}));
            run(&mut d, "effects.toggleAnimation", json!({"clip": clip.0, "effect": effect, "param": param}));
            d.frames(6);
            let keys = |d: &Driver| -> Vec<(i64, Option<f64>)> {
                let clip = d.app().session.active_sequence().unwrap().find_item(clip).unwrap().1;
                clip.effect(effect).unwrap().param(param).unwrap().keyframes.iter().map(|key| (key.time.0, key.value.as_f64())).collect()
            };
            let before = keys(&d);
            let in_window = apart == Apart::ThePanel;
            let at = rect(&d.element(field)).center();
            click_after_a_window_change(&mut d, in_window, egui::PointerButton::Primary, at);
            for event in [key_event(egui::Key::A, true, egui::Modifiers::COMMAND), egui::Event::Text(text.to_owned())] {
                if in_window {
                    window_frame(&mut d, vec![event]);
                } else {
                    d.harness.input_mut().events.push(event);
                    d.frames(1);
                }
            }
            d.frames(2);
            // The panel covers the program where the two are tabs of one group.
            let shown = !d.elements(bar).is_empty();
            assert!(shown || panel == "LumetriColor" && bar == "program.scrubBar", "{panel}, {apart:?} apart: no {bar}");
            if !shown {
                continue;
            }
            let playhead = d.app().session.playhead();
            let place = rect(&d.element(bar));
            let there = egui::pos2(place.left() + place.width() * 0.6, place.center().y);
            let in_a_window = match bar {
                "timeline.ruler" => apart == Apart::TheTimeline,
                "effectControls.ruler" => in_window,
                _ => false,
            };
            click_after_a_window_change(&mut d, in_a_window, egui::PointerButton::Primary, there);
            let (after, moved) = (keys(&d), d.app().session.playhead() != playhead);
            let state = format!("{panel}, {apart:?} apart, then {bar}: keys before {before:?}, after {after:?}, the playhead moved: {moved}");
            let wanted: Vec<_> = before.iter().map(|(time, _)| (*time, text.parse::<f64>().ok())).collect();
            if after != wanted || !moved {
                wrong.push(state);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// `ui.screenshot {panel}` of a panel floated into its own OS window finds the panel there, as `ui.elements` does,
/// rather than refusing it for not being in the main window.
#[test]
fn a_screenshot_names_a_panel_in_its_own_window() {
    let mut d = Driver::new(5);
    d.float("Info", [900.0, 120.0, 680.0, 420.0]);
    assert!(d.element("panel.Info")["window"].is_u64(), "the Info panel is in its own window");
    let (req, reply) = ControlRequest::new("ui.screenshot", json!({"panel": "Info"}));
    d.tx.send(req).unwrap();
    for _ in 0..30 {
        d.frames(1);
        if let Ok(v) = reply.try_recv() {
            let error = v["error"].as_str().unwrap_or_default();
            assert!(!error.contains("no element"), "the floating panel is found: {v}");
            return;
        }
    }
}
