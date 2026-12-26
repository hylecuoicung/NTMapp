//! A panel in an OS window of its own on the screen of a 1366x768 laptop, which has 1366x728 pixels beside the taskbar: the
//! window opens inside them, also one that was last on a second screen, has all of the panel's controls in reach, and goes
//! when the panel is docked again.
//!
//! The OS is a stand-in, as in `native_windows_ui.rs`: a window opens where and as large as the app asks, and goes where the
//! app or the test sends it.

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use craft::behavior::{Monitor, MonitorKey};
use craft::ui::runtime::access::Role;
use craft::ui::runtime::egui::access::{NodeKey, name};
use craft::ui::runtime::windows::WindowHost;
use craft::window::system::FakeSystem;
use egui::{Pos2, Rangef, Rect, Vec2, ViewportCommand, ViewportId, ViewportInfo, pos2, vec2};
use filmcraft_ui_egui::FilmcraftApp;
use filmcraft_ui_egui::control::ControlRequest;
use filmcraft_ui_egui::dock::PanelKind;
use filmcraft_ui_egui::framework::{self, HostServices};
use serde_json::json;

use super::look::{is_control, is_row, place};
use super::{cases, crashes, guarded};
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
/// The most turns of the wheel in one window.
const TURNS: usize = 80;
/// How much has to show of a control that is larger than the window, as wide as a field across a whole panel or as high as
/// a picture; all of the window's room, where that is less.
const ENOUGH: Vec2 = vec2(320.0, 60.0);
/// How far a control may stick out of the window and still count as shown: layouts round to whole pixels.
const ROUNDING: f32 = 1.5;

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
    /// The turn of the wheel its next frame gets: where the pointer is, and how far it turns.
    static WHEEL: Cell<Option<(Pos2, Vec2)>> = const { Cell::new(None) };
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
            events: WHEEL.take().map_or_else(Vec::new, wheel),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
        output.textures_delta.clear();
        obey(&output.viewport_output);
    });
}

fn wheel((at, delta): (Pos2, Vec2)) -> Vec<egui::Event> {
    let turn = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(at), turn]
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
        crashes::watch();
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
    fn float(&mut self, panel: PanelKind) -> Vec<String> {
        let at = self.run("window.floatPanel", panel);
        let mut faults: Vec<String> = self.on_the_laptop(at).into_iter().collect();
        faults.extend(self.out_of_reach(panel));
        if let Some(at) = self.run("window.dockPanel", panel) {
            faults.push(format!("is still open once the panel is docked again, at {}", place(at)));
        }
        faults
    }

    /// The controls of `panel` in its window, each with its place there and its name.
    fn controls(&self, panel: PanelKind) -> Vec<(NodeKey, Rect, String)> {
        let window = SHOWN.get().and_then(|window| WindowHost::of(&self.harness.ctx).access_tree_view(window.id));
        let Some(tree) = window else { return Vec::new() };
        // the Timeline draws the others at their times, wherever those are
        let wanted =
            |key: &str| panel != PanelKind::Timeline || ["timeline.tab.", "timeline.toggle.", "timeline.timecode"].iter().any(|start| key.starts_with(start));
        let mut controls = Vec::new();
        let mut pending: Vec<NodeKey> = tree.root_key().into_iter().collect();
        while let Some(node) = pending.pop() {
            let kind = match tree.role_of(node) {
                Some(Role::Node(kind)) if !tree.is_hidden(node) => Some(kind),
                Some(_) if !tree.is_hidden(node) => None,
                _ => continue,
            };
            // a list lays out only the rows near its view
            if kind.is_some_and(is_row) {
                continue;
            }
            let key = tree.key_of(node).unwrap_or_default();
            if let (true, Some(at)) = (kind.is_some_and(is_control) && wanted(key), tree.bounds_of(node)) {
                controls.push((node, at, format!("“{}” [{key}]", name(&tree, node).unwrap_or_default())));
            }
            pending.extend(tree.children_of(node).into_iter().rev());
        }
        controls
    }

    /// The controls that neither show in the panel's window nor come into view with the wheel.
    fn out_of_reach(&mut self, panel: PanelKind) -> Vec<String> {
        let mut seen: HashSet<NodeKey> = HashSet::new();
        let mut faults = Vec::new();
        for turn in 0..=TURNS {
            let Some(size) = SHOWN.get().map(|window| window.at.size()) else { break };
            let body = Rect::from_min_size(Pos2::ZERO, size);
            let controls = self.controls(panel);
            seen.extend(controls.iter().filter(|(_, at, _)| shows(*at, body)).map(|(node, ..)| *node));
            let left: Vec<_> = controls.into_iter().filter(|(node, ..)| !seen.contains(node)).collect();
            if turn == TURNS {
                let what = left.into_iter().map(|(_, at, name)| format!("does not show {name} in {TURNS} turns of the wheel, at {}", place(at)));
                faults.extend(what);
                break;
            }
            let Some((node, at, name)) = left.into_iter().next() else { break };
            let by = vec2(past(at.x_range(), body.x_range()), past(at.y_range(), body.y_range()));
            let beside = at.center().clamp(body.min + Vec2::splat(16.0), body.max - Vec2::splat(16.0));
            let moved = [beside, body.center()].into_iter().any(|pointer| {
                WHEEL.set(Some((pointer, by)));
                self.frames(6);
                self.controls(panel).into_iter().find(|(other, ..)| *other == node).is_none_or(|(_, now, _)| now != at)
            });
            if !moved {
                seen.insert(node);
                faults.push(format!("of {:.0}x{:.0} points leaves {name} out of reach, at {}", size.x, size.y, place(at)));
            }
        }
        if SHOWN.get().is_none() {
            faults.push("is gone once the wheel turned over it".to_owned());
        } else if seen.is_empty() {
            faults.push("has no control in it".to_owned());
        }
        faults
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

/// Whether a control at `at` shows in a window with the room `body`: all of it, or enough of one that is larger than that.
fn shows(at: Rect, body: Rect) -> bool {
    let along = |full: Rangef, room: Rangef, enough: f32| {
        let least = if full.span() > room.span() { enough.min(room.span()) } else { full.span() };
        full.max.min(room.max) - full.min.max(room.min) >= least - ROUNDING
    };
    along(at.x_range(), body.x_range(), ENOUGH.x) && along(at.y_range(), body.y_range(), ENOUGH.y)
}

/// How far the wheel has to turn for a control at `part` to come into `whole`.
fn past(part: Rangef, whole: Rangef) -> f32 {
    if part.max > whole.max {
        whole.max - part.max - 2.0
    } else if part.min < whole.min {
        whole.min - part.min + 2.0
    } else {
        0.0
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
        faults.extend(guarded(name, || desk.float(panel)).into_iter().map(|fault| format!("{name} at {scale}: its window {fault}")));
    }
    let name = PanelKind::Program.context_name();
    let returned = guarded(name, || desk.return_from_second_screen(PanelKind::Program));
    faults.extend(returned.into_iter().map(|fault| format!("{name} at {scale}: its window {fault}")));
    faults
}
