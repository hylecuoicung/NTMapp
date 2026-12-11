//! The Connect AI Apps window, used as a person uses it: the Help item, the folder, Connect and
//! Replace. The computer is a temporary folder ([`TestPlaces`]); nothing here reads the real one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::host::{PickKind, Picked, ScriptedFiles};
use craft::ui::dialog::DialogId;
use craft::ui::patterns::form_dialogs::HostedParamDialog;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT as _, Queryable};
use serde_json::{Value, json};

use super::window::{FOLDER, Places, TestPlaces};
use super::{AiApp, COMMAND, Target, server_args, server_name};
use crate::PhotocraftApp;

const CLAUDE_FILE: &str = "claude_desktop_config.json";

/// A person's computer in a temporary folder: Claude Desktop and ChatGPT desktop were opened once,
/// Cursor is not installed, the app is installed with its command-line tool, and the user's name
/// has a space in it.
struct Computer {
    _tmp: tempfile::TempDir,
    claude: PathBuf,
    codex: PathBuf,
    cli: PathBuf,
    pictures: PathBuf,
    /// Another folder the person may choose.
    work: PathBuf,
}

impl Computer {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("Mai Anh");
        let computer = Computer {
            claude: home.join("AppData").join("Roaming").join("Claude"),
            codex: home.join(".codex"),
            cli: tmp.path().join("app").join(super::cli_name()),
            pictures: home.join("Pictures"),
            work: home.join("Công việc"),
            _tmp: tmp,
        };
        for dir in [&computer.claude, &computer.codex, &computer.pictures, &computer.work] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::create_dir_all(computer.cli.parent().unwrap()).unwrap();
        std::fs::write(&computer.cli, b"").unwrap();
        computer
    }

    fn places(&self) -> Places {
        let target = |app, dir: &Path| Target { app, dir: dir.display().to_string() };
        Places {
            targets: vec![target(AiApp::Claude, &self.claude), target(AiApp::Codex, &self.codex)],
            cli: Some(self.cli.clone()),
            pictures: Some(self.pictures.clone()),
        }
    }

    /// This app's entry in Claude Desktop's settings, when Connect wrote one.
    fn claude_entry(&self) -> Option<Value> {
        let text = std::fs::read_to_string(self.claude.join(CLAUDE_FILE)).ok()?;
        serde_json::from_str::<Value>(&text).ok()?.get("mcpServers")?.get(server_name()).cloned()
    }

    /// The arguments of this app's entry in ChatGPT desktop's settings, when Connect wrote one.
    fn codex_args(&self) -> Option<Vec<String>> {
        let text = std::fs::read_to_string(self.codex.join("config.toml")).ok()?;
        let doc: toml_edit::DocumentMut = text.parse().ok()?;
        let args = doc.get("mcp_servers")?.get(server_name())?.get("args")?.as_array()?;
        Some(args.iter().filter_map(|arg| arg.as_str().map(str::to_owned)).collect())
    }

    /// The entry Connect writes for `folder`.
    fn wanted(&self, folder: &Path) -> Value {
        json!({"command": self.cli.display().to_string(), "args": server_args(&folder.display().to_string())})
    }
}

fn harness(files: Arc<ScriptedFiles>) -> Harness<'static, Box<PhotocraftApp>> {
    let app = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services { files: Some(files), ..Default::default() });
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_max_steps(64)
        .with_context(app.ctx().clone())
        .build_ui_state(|ui, app: &mut Box<PhotocraftApp>| crate::dialogs::run(app, ui), app);
    PhotocraftApp::setup_context(&h.ctx, Default::default());
    h
}

fn no_picker() -> Arc<ScriptedFiles> {
    Arc::new(ScriptedFiles::answering([]))
}

/// Help ▸ Connect AI Apps…, as the menu runs it.
fn open(h: &mut Harness<'_, Box<PhotocraftApp>>) -> DialogId {
    let ctx = h.ctx.clone();
    let reply = crate::menus::invoke(h.state_mut(), &ctx, COMMAND, json!({})).unwrap();
    let want = reply["dialog"].as_str().unwrap().to_owned();
    let dialog = h.state().framework.dialogs.open_dialogs().into_iter().map(|d| d.id).find(|d| d.value().to_string() == want).unwrap();
    h.run_steps(4);
    dialog
}

fn is_open(h: &Harness<'_, Box<PhotocraftApp>>, dialog: DialogId) -> bool {
    h.state().framework.dialogs.get_by_id::<HostedParamDialog>(dialog).is_some()
}

fn folder(h: &Harness<'_, Box<PhotocraftApp>>, dialog: DialogId) -> String {
    let form = h.state().framework.dialogs.get_by_id::<HostedParamDialog>(dialog).unwrap();
    form.fields().text(FOLDER).unwrap_or_default().to_owned()
}

fn set_folder(h: &mut Harness<'_, Box<PhotocraftApp>>, dialog: DialogId, folder: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().framework.dialogs.set_json_field(&ctx, dialog, FOLDER, json!(folder)).unwrap();
    h.run_steps(4);
}

fn press(h: &mut Harness<'_, Box<PhotocraftApp>>, button: &str) {
    h.get_by_label(button).click();
    h.run_steps(4);
}

/// Everything the window says, as a screen reader gets it: the names and the values of its parts.
fn said(h: &Harness<'_, Box<PhotocraftApp>>) -> String {
    let texts = h.query_all(By::new().predicate(|_| true)).flat_map(|node| {
        let node = node.accesskit_node();
        [node.label(), node.value()]
    });
    texts.flatten().collect::<Vec<_>>().join("\n")
}

#[test]
fn help_lists_connect_ai_apps_after_the_update_check_and_above_system_info() {
    let app = PhotocraftApp::new(photocraft_engine::Session::new(), Default::default());
    let help: Vec<String> = crate::menus::menu_rows(&app).into_iter().filter(|row| row.path == ["Help"]).map(|row| row.command.id.to_string()).collect();
    let at = |id: &str| help.iter().position(|row| row == id).unwrap_or_else(|| panic!("{id} in {help:?}"));
    assert!(at("help.checkForUpdates") < at(COMMAND) && at(COMMAND) < at("help.systemInfo"), "{help:?}");
    assert!(crate::menus::is_enabled(&app, COMMAND), "it needs no open picture");
}

#[test]
fn the_window_names_the_apps_found_offers_the_pictures_folder_and_connect_registers_it() {
    let computer = Computer::new();
    let _places = TestPlaces::set(computer.places());
    let mut h = harness(no_picker());
    let dialog = open(&mut h);
    assert_eq!(folder(&h, dialog), computer.pictures.display().to_string());
    let before = said(&h);
    assert!(before.contains("Found on this computer: Claude Desktop, ChatGPT desktop / Codex"), "{before}");
    assert!(before.contains("Not found on this computer: Cursor"), "{before}");
    assert!(before.contains("only inside this folder"), "{before}");
    assert!(before.contains("--automation-write-root"), "the settings for another AI app show the folder flags: {before}");
    assert!(computer.claude_entry().is_none(), "opening the window changes nothing");

    press(&mut h, "Connect");
    assert_eq!(computer.claude_entry(), Some(computer.wanted(&computer.pictures)));
    assert_eq!(computer.codex_args(), Some(server_args(&computer.pictures.display().to_string())));
    // the window stays, with what to do next in place of what was found
    assert!(is_open(&h, dialog));
    let after = said(&h);
    assert!(after.contains("can now use") && after.contains("Claude Desktop, ChatGPT desktop / Codex"), "{after}");
    assert!(after.contains("Quit each of them completely"), "{after}");
    assert!(!h.state().ui.status_error, "{}", h.state().ui.status);

    // another folder, then Connect again: the same entry now names that folder, and the old settings are kept as .bak
    set_folder(&mut h, dialog, &computer.work.display().to_string());
    press(&mut h, "Connect");
    assert_eq!(computer.claude_entry(), Some(computer.wanted(&computer.work)));
    assert_eq!(computer.codex_args(), Some(server_args(&computer.work.display().to_string())));
    assert!(computer.claude.join(format!("{CLAUDE_FILE}.bak")).exists());

    // the footer's Close, after the title bar's own close action
    let closes: Vec<_> = h.query_all_by_label("Close").collect();
    assert_eq!(closes.len(), 2, "the second button reads Close, not Cancel");
    closes[1].click();
    h.run_steps(4);
    assert!(!is_open(&h, dialog));
}

#[test]
fn the_folder_agents_already_use_in_this_app_is_offered_before_pictures_and_browse_changes_it() {
    let computer = Computer::new();
    let _places = TestPlaces::set(computer.places());
    let picked = computer.pictures.join("Ảnh cưới 2026");
    std::fs::create_dir_all(&picked).unwrap();
    let files = Arc::new(ScriptedFiles::answering([Picked::Paths(vec![picked.clone()])]));
    let mut h = harness(files.clone());
    h.state_mut().run("prefs.set", json!({"values": {"integrations.writeRoot": computer.work.display().to_string()}})).unwrap();
    let dialog = open(&mut h);
    assert_eq!(folder(&h, dialog), computer.work.display().to_string());

    press(&mut h, "Browse…");
    assert_eq!(files.requests().iter().map(|asked| asked.kind).collect::<Vec<_>>(), [PickKind::Folder]);
    assert_eq!(folder(&h, dialog), picked.display().to_string());
    press(&mut h, "Connect");
    assert_eq!(computer.claude_entry(), Some(computer.wanted(&picked)));
}

#[test]
fn a_folder_that_is_not_there_is_refused_and_nothing_is_written() {
    let computer = Computer::new();
    let _places = TestPlaces::set(computer.places());
    let mut h = harness(no_picker());
    let dialog = open(&mut h);
    for bad in [computer.pictures.join("gone").display().to_string(), "Pictures".to_owned(), String::new()] {
        set_folder(&mut h, dialog, &bad);
        press(&mut h, "Connect");
        assert!(computer.claude_entry().is_none() && computer.codex_args().is_none(), "{bad:?}");
        assert!(is_open(&h, dialog));
    }
    let shown = said(&h);
    assert!(shown.contains("Choose the folder the AI apps may use."), "the reason shows in the window: {shown}");
}

#[test]
fn damaged_settings_are_left_until_the_person_presses_replace() {
    let computer = Computer::new();
    let _places = TestPlaces::set(computer.places());
    let damaged = "{\"preferences\": {}} }";
    std::fs::write(computer.claude.join(CLAUDE_FILE), damaged).unwrap();
    let mut h = harness(no_picker());
    let dialog = open(&mut h);
    assert!(h.query_by_label("Replace").is_none(), "nothing to replace yet");

    press(&mut h, "Connect");
    assert_eq!(std::fs::read_to_string(computer.claude.join(CLAUDE_FILE)).unwrap(), damaged);
    assert!(computer.codex_args().is_some(), "the other app is connected all the same");
    let shown = said(&h);
    assert!(shown.contains("damaged") && shown.contains(CLAUDE_FILE), "{shown}");

    press(&mut h, "Replace");
    assert_eq!(computer.claude_entry(), Some(computer.wanted(&computer.pictures)));
    assert_eq!(std::fs::read_to_string(computer.claude.join(format!("{CLAUDE_FILE}.bak"))).unwrap(), damaged);
    assert!(h.query_by_label("Replace").is_none(), "nothing is damaged any more");
    assert!(is_open(&h, dialog));
}

#[test]
fn a_computer_without_the_command_line_tool_or_an_ai_app_says_so_and_connects_nothing() {
    let computer = Computer::new();
    // the tool is missing from the app's folder: nothing to register, nothing to copy
    let _places = TestPlaces::set(Places { cli: None, ..computer.places() });
    let mut h = harness(no_picker());
    let dialog = open(&mut h);
    let shown = said(&h);
    assert!(shown.contains("is missing from this app's folder"), "{shown}");
    assert!(h.query_by_label("Copy settings").is_none());
    let ctx = h.ctx.clone();
    assert!(crate::dialogs::confirm(h.state_mut(), &ctx, dialog).is_err(), "Connect is off");
    assert!(computer.claude_entry().is_none());
    crate::dialogs::cancel(h.state_mut(), &ctx, dialog).unwrap();
    drop(_places);

    // the tool is there, no AI app is: the window says which ones it can set up
    let _places = TestPlaces::set(Places { targets: Vec::new(), ..computer.places() });
    let dialog = open(&mut h);
    let shown = said(&h);
    assert!(shown.contains("claude.ai/download"), "{shown}");
    press(&mut h, "Connect");
    assert!(is_open(&h, dialog));
    assert!(h.state().ui.status_error, "{}", h.state().ui.status);
}

/// An agent in the open window must not change other apps' settings or choose the folder agents may
/// use: neither the command nor an answer to the window a person opened does anything for it.
#[test]
fn automation_can_neither_open_the_window_nor_answer_it() {
    let computer = Computer::new();
    let _places = TestPlaces::set(computer.places());
    let mut h = harness(no_picker());
    let ctx = h.ctx.clone();
    h.state_mut().automation_input = true;
    let refused = crate::menus::invoke(h.state_mut(), &ctx, COMMAND, json!({"folder": computer.work.display().to_string()}));
    h.state_mut().automation_input = false;
    assert!(refused.is_err());
    assert!(h.state().framework.dialogs.open_dialogs().is_empty());

    let dialog = open(&mut h);
    h.state_mut().automation_input = true;
    let answered = crate::dialogs::confirm(h.state_mut(), &ctx, dialog);
    h.state_mut().automation_input = false;
    assert!(answered.is_err());
    assert!(computer.claude_entry().is_none() && computer.codex_args().is_none());
    h.run_steps(4);
    let shown = said(&h);
    assert!(shown.contains("Only a person can connect AI apps"), "the window says why nothing happened: {shown}");
    // the person's own Connect still works afterwards
    press(&mut h, "Connect");
    assert!(computer.claude_entry().is_some());
}
