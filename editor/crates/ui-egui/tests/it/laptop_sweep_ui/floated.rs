//! A panel in an OS window of its own on the screen of a 1366x768 laptop, which has 1366x728 pixels beside the taskbar: the
//! window opens inside them, also one that was last on a second screen.
//!
//! The OS is a stand-in, as in `native_windows_ui.rs`: a window opens where and as large as the app asks, and goes where the
//! app or the test sends it.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use craft::behavior::{Monitor, MonitorKey};
use craft::window::system::FakeSystem;
use egui::{Pos2, Rect, Vec2, ViewportCommand, ViewportId, ViewportInfo, pos2, vec2};
use filmcraft_ui_egui::FilmcraftApp;
use filmcraft_ui_egui::control::ControlRequest;
use filmcraft_ui_egui::dock::PanelKind;
use filmcraft_ui_egui::framework::{self, HostServices};
use serde_json::json;

use super::look::place;
use super::{cases, guarded};
use crate::support::{AppHarness, Drive, builder, step};

/// The laptop's screen in pixels, and the part the taskbar leaves of it.
const SCREEN: [u32; 2] = [1366, 768];
const WORK: [u32; 2] = [1366, 728];
/// A screen plugged in to its right.
const SECOND: [u32; 2] = [1920, 1080];
/// The app's own title bar, over its content.
const TITLE_BAR: f32 = 28.0;

/// The smallest window a panel is of use in.
const LEAST: Vec2 = vec2(120.0, 90.0);

/// The panel's window as the stand-in shows it.
#[derive(Clone, Copy)]
struct Shown {
    id: ViewportId,
    /// Where it is, in points of the desktop.
    at: Rect,
    /// The size and the place its builder asked for last.
    asked: (Option<Vec2>, Option<Pos2>),
    /// The app drew it in this frame.
    drawn: bool,
}

thread_local! {
    static SHOWN: Cell<Option<Shown>> = const { Cell::new(None) };
}

/// Opens each window as its builder asks. An open window follows only what its builder asks anew, as with an OS.
fn stand_in() {
    SHOWN.set(None);
    egui::Context::set_immediate_viewport_renderer(|ctx, mut viewport| {
        let id = viewport.ids.this;
        let asked = (viewport.builder.inner_size, viewport.builder.position);
        let before = SHOWN.get().filter(|window| window.id == id);
        let mut at = before.map_or(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0)), |window| window.at);
        if let Some(size) = asked.0.filter(|_| before.is_none_or(|window| window.asked.0 != asked.0)) {
            at = Rect::from_min_size(at.min, size);
        }
        if let Some(corner) = asked.1.filter(|_| before.is_none_or(|window| window.asked.1 != asked.1)) {
            at = Rect::from_min_size(corner, at.size());
        }
        SHOWN.set(Some(Shown { id, at, asked, drawn: true }));
        let mut viewports = ctx.input_for(ViewportId::ROOT, |input| input.raw.viewports.clone());
        viewports.insert(id, reported(at, ctx.native_pixels_per_point()));
        let input = egui::RawInput {
            viewport_id: id,
            viewports,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, at.size())),
            time: ctx.input(|input| Some(input.time)),
            focused: true,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
        output.textures_delta.clear();
        obey(&output.viewport_output);
    });
}

/// Moves and sizes the window as `sent` asks.
fn obey(sent: &egui::OrderedViewportIdMap<egui::ViewportOutput>) {
    let Some(mut window) = SHOWN.get() else { return };
    for command in sent.get(&window.id).into_iter().flat_map(|output| &output.commands) {
        match command {
            ViewportCommand::InnerSize(size) => window.at = Rect::from_min_size(window.at.min, *size),
            ViewportCommand::OuterPosition(corner) => window.at = Rect::from_min_size(*corner, window.at.size()),
            _ => {}
        }
    }
    SHOWN.set(Some(window));
}

fn reported(at: Rect, scale: Option<f32>) -> ViewportInfo {
    ViewportInfo {
        parent: Some(ViewportId::ROOT),
        inner_rect: Some(at),
        outer_rect: Some(at),
        focused: Some(true),
        native_pixels_per_point: scale,
        minimized: Some(false),
        maximized: Some(false),
        fullscreen: Some(false),
        ..Default::default()
    }
}

/// The app with its window over the whole work area of the laptop.
struct Desk {
    harness: AppHarness,
    tx: Sender<ControlRequest>,
    system: Arc<FakeSystem>,
    _dir: tempfile::TempDir,
    scale: f32,
}

impl Drive for Desk {
    fn parts(&mut self) -> (&mut AppHarness, &Sender<ControlRequest>) {
        (&mut self.harness, &self.tx)
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            let open = SHOWN.get();
            SHOWN.set(open.map(|window| Shown { drawn: false, ..window }));
            let scale = self.scale;
            step(&mut self.harness, |raw| {
                raw.viewports.retain(|id, _| *id == ViewportId::ROOT);
                if let Some(window) = open {
                    raw.viewports.insert(window.id, reported(window.at, Some(scale)));
                }
            });
            // a window the app draws no more is closed
            SHOWN.set(SHOWN.get().filter(|window| window.drawn));
            obey(&self.harness.output().viewport_output);
        }
    }
}

impl Desk {
    fn new(scale: f32) -> Self {
        stand_in();
        let dir = tempfile::tempdir().unwrap();
        let session = cases::demo(dir.path());
        let system = Arc::new(FakeSystem::new());
        let installed = system.clone();
        let work = work_area(scale);
        let content = Rect::from_min_max(work.min + vec2(0.0, TITLE_BAR), work.max);
        let (tx, rx) = channel();
        system.set_monitors(vec![laptop(scale)]);
        let harness = builder().with_size(content.size()).with_pixels_per_point(scale).build_eframe(move |cc| {
            framework::install_headless_with(&cc.egui_ctx, installed, HostServices::headless());
            FilmcraftApp::new(session, &cc.egui_ctx).with_control(rx)
        });
        let mut desk = Self { harness, tx, system, _dir: dir, scale };
        desk.harness.ctx.set_embed_viewports(false);
        // without a place of the main window the panels float inside it
        let root = desk.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default();
        *root = ViewportInfo { parent: None, inner_rect: Some(content), outer_rect: Some(work), maximized: Some(true), ..reported(work, Some(scale)) };
        desk.frames(4);
        desk
    }

    /// Runs the menu command `command` on `panel`; where the panel's own window is then.
    fn run(&mut self, command: &str, panel: PanelKind) -> Option<Rect> {
        self.ok("ui.menu.invoke", json!({"id": command, "params": {"panel": panel.id()}}));
        self.frames(6);
        SHOWN.get().map(|window| window.at)
    }

    /// Closes `panel` and opens it again; where its own window is then.
    fn open_again(&mut self, panel: PanelKind) -> Option<Rect> {
        for method in ["ui.panel.close", "ui.panel.show"] {
            self.ok(method, json!({"panel": panel.id()}));
            self.frames(6);
        }
        SHOWN.get().map(|window| window.at)
    }

    /// What is wrong with the window `panel` opens in when it is taken out of the main window.
    fn float(&mut self, panel: PanelKind) -> Option<String> {
        let at = self.run("window.floatPanel", panel);
        self.run("window.dockPanel", panel);
        self.on_the_laptop(at)
    }

    /// What is wrong with a window at `at`.
    fn on_the_laptop(&self, at: Option<Rect>) -> Option<String> {
        let Some(at) = at else { return Some("does not get a window of its own".to_owned()) };
        let work = work_area(self.scale);
        if !work.expand(1.0).contains_rect(at) {
            return Some(format!("lies outside the screen's {}, at {}", place(work), place(at)));
        }
        (at.width() < LEAST.x || at.height() < LEAST.y).then(|| format!("is squeezed to {}", place(at)))
    }

    /// What is wrong with the window of `panel` once the user has moved it to a second screen: closed and opened again it
    /// comes back there, and on the laptop's own screen when the other one is unplugged by then.
    fn return_from_second_screen(&mut self, panel: PanelKind) -> Vec<String> {
        let mut faults = Vec::new();
        let left = i32::try_from(SCREEN[0]).unwrap();
        let second = Monitor::new(MonitorKey::new("Second", SECOND), [left, 0], SECOND, self.scale);
        self.system.set_monitors(vec![laptop(self.scale), second]);
        self.run("window.floatPanel", panel);
        let there = Rect::from_min_size(pos2(work_area(self.scale).max.x + 240.0, 90.0), vec2(640.0, 420.0));
        SHOWN.set(SHOWN.get().map(|window| Shown { at: there, ..window }));
        self.frames(6);
        let again = self.open_again(panel);
        if !again.is_some_and(|at| (at.min - there.min).length() < 2.0 && (at.size() - there.size()).length() < 2.0) {
            faults.push(format!("was moved to {} on a second screen and opens again at {}", place(there), again.map_or_else(String::new, place)));
        }
        self.ok("ui.panel.close", json!({"panel": panel.id()}));
        self.system.set_monitors(vec![laptop(self.scale)]);
        self.frames(6);
        self.ok("ui.panel.show", json!({"panel": panel.id()}));
        self.frames(6);
        faults.extend(self.on_the_laptop(SHOWN.get().map(|window| window.at)).map(|fault| format!("{fault}, once its second screen is gone")));
        faults
    }
}

fn laptop(scale: f32) -> Monitor {
    Monitor::new(MonitorKey::new("Laptop", SCREEN), [0, 0], SCREEN, scale).with_work_px([0, 0], WORK)
}

/// The screen without the taskbar, in points at `scale`.
fn work_area(scale: f32) -> Rect {
    let [width, height] = WORK.map(|px| px as f32 / scale);
    Rect::from_min_max(Pos2::ZERO, pos2(width, height))
}

/// The faults of the windows of every panel at `scale`.
pub fn sweep(scale: f32) -> Vec<String> {
    let mut desk = Desk::new(scale);
    let mut faults = Vec::new();
    for panel in PanelKind::ALL {
        let name = panel.context_name();
        desk.ok("ui.panel.show", json!({"panel": panel.id()}));
        faults.extend(guarded(name, || desk.float(panel).map(|fault| format!("{name} at {scale}: its window {fault}")).into_iter().collect()));
    }
    let name = PanelKind::Program.context_name();
    let returned = guarded(name, || desk.return_from_second_screen(PanelKind::Program));
    faults.extend(returned.into_iter().map(|fault| format!("{name} at {scale}: its window {fault}")));
    faults
}
