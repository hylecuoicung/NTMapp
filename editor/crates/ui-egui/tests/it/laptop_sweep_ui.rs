//! NTMapp: every window, dialog and panel of the app at the sizes of small laptop screens.
//!
//! The staff cuts on ordinary laptops of 1366x768 and 1920x1080 pixels, many with Windows at 125 or 150 %. At each of
//! these sizes a dialog has to lie inside the window with its default button and its Cancel or Close in reach, Enter has
//! to run the one and Esc the other, and every control of a panel has to show or to come into view with the wheel. A test
//! goes through its whole list and fails once, with every fault it found: the window, its size, the control and its place.
//!
//! No dialog of the app opens an OS window of its own; only a panel taken out of the main window does, which
//! [`floated`] checks against the work area of a laptop's screen.
//!
//! [`pictures`] checks nothing: with `NTM_PICTURES=<folder>` set it draws every case into that folder.

mod cases;
mod dialogs;
mod floated;
mod keys;
mod look;
mod menus;
mod names;
mod pictures;
mod workspaces;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::channel;

use craft::behavior::dock::{Layout, Node};
use craft::host::ScriptedFiles;
use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::{Action, ActionRequest, NodeId, TreeId};
use egui::{Pos2, Vec2, vec2};
use egui_kittest::HarnessBuilder;
use filmcraft_engine::Session;
use filmcraft_ui_egui::FilmcraftApp;
use filmcraft_ui_egui::dock::PanelKind;
use filmcraft_ui_egui::framework::{self, HostServices};
use serde_json::{Value, json};

use crate::support::{Drive, builder, driver, start};
use look::Look;

/// A window size in points, and the scale Windows shows the points at.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Size {
    width: f32,
    height: f32,
    scale: f32,
}

impl Size {
    const fn new(width: f32, height: f32, scale: f32) -> Self {
        Self { width, height, scale }
    }
}

impl std::fmt::Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}@{}", self.width, self.height, self.scale)
    }
}

/// The app's window filling the laptops in use: 1366x768 at 100 and at 125 %, 1920x1080 at 125 and at 150 %.
const SIZES: [Size; 4] = [Size::new(1366.0, 700.0, 1.0), Size::new(1093.0, 560.0, 1.25), Size::new(1536.0, 800.0, 1.25), Size::new(1280.0, 660.0, 1.5)];
/// 1366x768 at 150 %: told with the pictures, never failed.
const EXTREME: Size = Size::new(911.0, 460.0, 1.5);
/// A desktop window, for what has to be set up with the pointer before the window gets small.
const ROOMY: Size = Size::new(1600.0, 980.0, 1.0);

driver! {
    /// The app in a window of a laptop's size, with a folder of its own for the files it writes.
    Laptop { dir: tempfile::TempDir, files: Arc<ScriptedFiles> };
    const CLICK_SETTLE: usize = 3;
}

impl Laptop {
    /// The app on the session `session` makes in a folder of its own.
    fn on(session: fn(&Path) -> Session, b: HarnessBuilder<FilmcraftApp>, size: Size) -> Self {
        names::show();
        let dir = tempfile::tempdir().unwrap();
        let mut session = session(dir.path());
        // the folders the app would look for in the user's own ones
        let shown = dir.path().join("Footage");
        std::fs::create_dir_all(&shown).unwrap();
        session.prefs.media_browser.last_dir = shown.to_string_lossy().into_owned();
        session.prefs.general.new_project_folder = dir.path().to_string_lossy().into_owned();
        // on Windows the wheel goes along the Timeline unless Ctrl is held, as in Premiere; the sweep goes through its tracks
        session.prefs.timeline.mouse_scrolling = "vertical".to_owned();
        // every file picker answers Cancel
        let files = Arc::new(ScriptedFiles::new());
        let installed = files.clone();
        let (tx, rx) = channel();
        // the languages in Settings are written in their own letters, which the fonts of the tests don't all have
        let b = b.allow_missing_glyphs().with_size(vec2(size.width, size.height)).with_pixels_per_point(size.scale);
        let harness = b.build_eframe(move |cc| {
            let services = HostServices { files: installed, ..HostServices::headless() };
            framework::install_headless_with(&cc.egui_ctx, Arc::new(craft::window::system::NoWindows), services);
            FilmcraftApp::new(session, &cc.egui_ctx).with_control(rx)
        });
        let mut d = Self { harness, tx, dir, files };
        // set after the start, which reads the theme of the whole suite for an app that keeps its preferences
        let preferences = d.dir.path().join("preferences.json");
        d.app().session.prefs_path = Some(preferences);
        start(d)
    }

    /// The demo project in a window of `size`.
    fn demo(size: Size) -> Self {
        Self::on(cases::demo, builder(), size)
    }

    /// Leaves one small panel in the window, for a dialog that needs none behind it: a frame takes much less time then.
    fn clear(&mut self) {
        self.app().ui.dock = Layout::new(Some(Node::tabs(vec![PanelKind::Info], 0)), Vec::new());
        self.frames(2);
    }

    fn look(&self) -> Look {
        let look = Look::at(&self.harness);
        names::read(&look, &self.harness, &self.files);
        look
    }

    /// Gives the window another size and scale, as moving it to another laptop's screen would.
    fn resize(&mut self, size: Size) {
        self.harness.set_size(vec2(size.width, size.height));
        self.harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(size.scale);
        self.frames(4);
    }

    /// Turns the wheel with the pointer at `at`, moving what is under it by `by`.
    fn wheel(&mut self, at: Pos2, by: Vec2) {
        self.ok("ui.scroll", json!({"x": at.x, "y": at.y, "dx": by.x, "dy": by.y}));
        self.frames(3);
    }

    /// Takes the pointer out of the window, with the tooltip it left.
    fn rest_pointer(&mut self) {
        self.harness.input_mut().events.push(egui::Event::PointerGone);
        self.frames(2);
    }

    /// Taps `key`. A plain one comes with the window's events, as from the keyboard: the app looks through those before
    /// the channel adds a `ui.key`.
    fn press(&mut self, key: &str) {
        let Some(key) = egui::Key::from_name(key) else {
            self.ok("ui.key", json!({"key": key}));
            self.frames(3);
            return;
        };
        for pressed in [true, false] {
            let modifiers = egui::Modifiers::NONE;
            self.harness.input_mut().events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
            self.frames(1);
        }
        self.frames(2);
    }

    fn click_at(&mut self, at: Pos2) {
        self.ok("ui.click", json!({"x": at.x, "y": at.y}));
        self.frames(3);
    }

    /// Asks `node` for `action`, as a screen reader does.
    fn ask(&mut self, node: NodeKey, action: Action) {
        let request = ActionRequest { action, target_tree: TreeId::ROOT, target_node: NodeId(node.raw()), data: None };
        self.harness.input_mut().events.push(egui::Event::AccessKitActionRequest(request));
        self.frames(3);
    }

    /// Stops the work a pressed button started, so it does not run on after its test.
    fn stop_jobs(&mut self) {
        for job in &self.app().session.jobs {
            job.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// The project as a file would hold it and the steps to undo: what a cancelled dialog must leave alone.
    fn document(&mut self) -> (Value, usize) {
        let session = &self.app().session;
        (serde_json::to_value(&*session.project).unwrap(), session.history.undo.len())
    }
}

/// Runs one case of a list; a panic in it is one more fault rather than the end of the list.
fn guarded(what: &str, run: impl FnOnce() -> Vec<String>) -> Vec<String> {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|panic| {
        let said = panic.downcast_ref::<String>().cloned().or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()));
        vec![format!("{what}: stopped: {}", said.unwrap_or_default())]
    })
}

/// Fails once with everything the sweep found, the texts that name another app at the end.
fn report(faults: &[String]) {
    let faults = [faults.to_vec(), names::found()].concat();
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}

#[test]
fn laptop_dialogs_of_clips() {
    report(&dialogs::sweep(&cases::clips()));
}

#[test]
fn laptop_dialogs_of_the_project() {
    report(&dialogs::sweep(&cases::project()));
}

#[test]
fn laptop_dialogs_of_media_files() {
    report(&dialogs::sweep(&cases::media()));
}

#[test]
fn laptop_dialogs_of_sequences() {
    report(&dialogs::sweep(&cases::sequences()));
}

#[test]
fn laptop_dialogs_of_texts_and_markers() {
    report(&dialogs::sweep(&cases::text()));
}

#[test]
fn laptop_dialogs_of_effects() {
    report(&dialogs::sweep(&cases::effects()));
}

#[test]
fn laptop_dialogs_of_settings() {
    report(&dialogs::sweep(&cases::settings()));
}

#[test]
fn laptop_dialogs_of_exports() {
    report(&dialogs::sweep(&cases::exports()));
}

#[test]
fn laptop_dialogs_of_the_app() {
    report(&dialogs::sweep(&cases::prompts()));
}

/// Every menu command that asks something first, as the `…` of its name says, is a case of the sweep.
#[test]
fn laptop_dialogs_are_all_in_the_sweep() {
    report(&cases::missing());
}

#[test]
fn laptop_keys_in_dialogs_of_clips() {
    report(&keys::sweep(&cases::clips()));
}

#[test]
fn laptop_keys_in_dialogs_of_the_project() {
    report(&keys::sweep(&cases::project()));
}

#[test]
fn laptop_keys_in_dialogs_of_media_and_sequences() {
    report(&keys::sweep(&[cases::media(), cases::sequences()].concat()));
}

#[test]
fn laptop_keys_in_dialogs_of_texts_and_effects() {
    report(&keys::sweep(&[cases::text(), cases::effects()].concat()));
}

#[test]
fn laptop_keys_in_settings() {
    report(&keys::sweep(&cases::settings()));
}

#[test]
fn laptop_keys_in_dialogs_of_exports_and_the_app() {
    report(&keys::sweep(&[cases::exports(), cases::prompts()].concat()));
}

#[test]
fn laptop_space_plays_after_every_dialog() {
    report(&keys::space_after(&[cases::clips(), cases::sequences(), cases::settings()].concat()));
}

#[test]
fn laptop_tab_reaches_every_control_of_the_dialogs_of_clips_and_the_project() {
    report(&keys::tab_rounds(&[cases::clips(), cases::project()].concat()));
}

#[test]
fn laptop_tab_reaches_every_control_of_the_dialogs_of_media_sequences_and_texts() {
    report(&keys::tab_rounds(&[cases::media(), cases::sequences(), cases::text()].concat()));
}

#[test]
fn laptop_tab_reaches_every_control_of_the_other_dialogs() {
    report(&keys::tab_rounds(&[cases::effects(), cases::settings(), cases::exports(), cases::prompts()].concat()));
}

#[test]
fn laptop_tab_reaches_every_control_of_the_pages() {
    report(&keys::tab_rounds_of_pages());
}

#[test]
fn laptop_keys_on_other_pages_leave_the_timeline_alone() {
    report(&keys::on_other_pages());
}

#[test]
fn laptop_panels_of_the_editing_workspace() {
    report(&workspaces::sweep("Editing", &SIZES));
}

#[test]
fn laptop_panels_of_the_assembly_workspace() {
    report(&workspaces::sweep("Assembly", &SIZES));
}

#[test]
fn laptop_panels_of_the_vertical_workspace() {
    report(&workspaces::sweep("Vertical", &SIZES));
}

#[test]
fn laptop_panels_of_the_color_workspace() {
    report(&workspaces::sweep("Color", &SIZES));
}

#[test]
fn laptop_panels_of_the_effects_workspace() {
    report(&workspaces::sweep("Effects", &SIZES));
}

#[test]
fn laptop_panels_of_the_audio_workspace() {
    report(&workspaces::sweep("Audio", &SIZES));
}

/// In two halves, as a title has the most settings of all.
#[test]
fn laptop_panels_of_the_captions_and_graphics_workspace() {
    report(&workspaces::sweep("Captions and Graphics", &SIZES[..2]));
}

#[test]
fn laptop_panels_of_the_captions_and_graphics_workspace_on_a_full_hd_screen() {
    report(&workspaces::sweep("Captions and Graphics", &SIZES[2..]));
}

#[test]
fn laptop_panels_of_the_lined_script_workspace() {
    report(&workspaces::sweep("Lined Script", &SIZES));
}

#[test]
fn laptop_panels_of_the_workspace_with_all_panels() {
    report(&workspaces::sweep("All Panels", &SIZES));
}

/// A second line of them takes a third of the picture's height in the workspace the app starts with.
#[test]
fn laptop_controls_of_the_program_monitor_keep_to_one_line() {
    let mut d = Laptop::demo(ROOMY);
    d.workspace("Editing");
    for size in SIZES {
        d.resize(size);
        let [_, y, _, height] = d.expect_rect("program.timecode");
        let [_, zoom, _, _] = d.expect_rect("program.zoom");
        assert!(zoom < y + height, "{size}: the zoom list lies at {zoom}, under the time at {y}..{}", y + height);
    }
}

/// The tests above go through every built-in workspace that is not laid out as another one.
#[test]
fn laptop_workspaces_are_all_in_the_sweep() {
    report(&workspaces::missing());
}

#[test]
fn laptop_panels_behind_tabs() {
    report(&workspaces::behind_tabs(SIZES[0]));
}

#[test]
fn laptop_panels_behind_tabs_at_125_percent() {
    report(&workspaces::behind_tabs(SIZES[1]));
}

#[test]
fn laptop_sections_of_the_panels() {
    report(&workspaces::opened(SIZES[0]));
}

#[test]
fn laptop_sections_of_the_panels_at_125_percent() {
    report(&workspaces::opened(SIZES[1]));
}

#[test]
fn laptop_pages() {
    report(&workspaces::pages());
}

#[test]
fn laptop_menus_of_the_menu_bar() {
    report(&menus::of_the_bar(SIZES[0]));
}

#[test]
fn laptop_menus_of_the_menu_bar_at_125_percent() {
    report(&menus::of_the_bar(SIZES[1]));
}

#[test]
fn laptop_menus_of_the_panels() {
    report(&menus::of_the_panels(SIZES[0]));
}

#[test]
fn laptop_menus_of_the_panels_at_125_percent() {
    report(&menus::of_the_panels(SIZES[1]));
}

#[test]
fn laptop_lists_of_the_panels() {
    report(&workspaces::lists_of_panels());
}

#[test]
fn laptop_lists_of_the_pages() {
    report(&workspaces::lists_of_pages());
}

#[test]
fn laptop_names_in_file_windows() {
    report(&names::in_file_windows());
}

#[test]
fn laptop_windows_of_floated_panels() {
    report(&floated::sweep(1.0));
}

#[test]
fn laptop_windows_of_floated_panels_at_125_percent() {
    report(&floated::sweep(1.25));
}

#[test]
#[ignore = "draws pictures into $NTM_PICTURES for a person to look at"]
fn laptop_pictures_of_clip_and_project_dialogs() {
    pictures::dialogs(&[cases::clips(), cases::project()].concat());
}

#[test]
#[ignore = "draws pictures into $NTM_PICTURES for a person to look at"]
fn laptop_pictures_of_media_and_sequence_dialogs() {
    pictures::dialogs(&[cases::media(), cases::sequences(), cases::text()].concat());
}

#[test]
#[ignore = "draws pictures into $NTM_PICTURES for a person to look at"]
fn laptop_pictures_of_effect_and_settings_dialogs() {
    pictures::dialogs(&[cases::effects(), cases::settings()].concat());
}

#[test]
#[ignore = "draws pictures into $NTM_PICTURES for a person to look at"]
fn laptop_pictures_of_export_and_app_dialogs() {
    pictures::dialogs(&[cases::exports(), cases::prompts()].concat());
}

#[test]
#[ignore = "draws pictures into $NTM_PICTURES for a person to look at"]
fn laptop_pictures_of_workspaces() {
    pictures::workspaces();
}

#[test]
#[ignore = "draws pictures into $NTM_PICTURES for a person to look at"]
fn laptop_pictures_of_panels() {
    pictures::panels();
}

#[test]
#[ignore = "draws pictures into $NTM_PICTURES for a person to look at"]
fn laptop_pictures_of_opened_sections() {
    pictures::opened();
}
