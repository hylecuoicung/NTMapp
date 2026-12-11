//! The Connect AI Apps window: which AI apps were found, the folder they may use, Connect, and
//! the settings for any other AI app. One hosted form; Connect keeps it open and shows the result.

use std::path::PathBuf;

use craft::ui::contract::{Bind, Show as _};
use craft::ui::dialog::DialogId;
use craft::ui::display::{Shade, Text};
use craft::ui::patterns::form_dialogs::{DialogFields, HostedParamDialog, Param, ParamDialog, ParamKind, ParamResult};
use craft::ui::runtime::access::{Politeness, announce};
use craft::ui::runtime::env::Label;
use craft::ui::runtime::requests::PathKind;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::style::TypeRole;
use craft::ui::text::SelectableText;
use serde_json::{Value, json};

use super::{AiApp, COMMAND, Report, Target, cli_name, connect, found_apps, missing_apps, no_app_found, server_args, server_name, snippet, usable_folder};
use crate::PhotocraftApp;
use crate::dialogs::params::ParamFamily;

/// The row that says which AI apps were found, then what Connect did.
pub(super) const STATUS: &str = "status";
/// The row with what to do next and what Connect changed; hidden until a Connect.
pub(super) const RESULT: &str = "result";
/// The folder field.
pub(super) const FOLDER: &str = "folder";
/// The sentence under the folder field.
const FOLDER_NOTE: &str = "folderNote";
/// The footer button that copies the settings for another AI app.
pub(super) const COPY: &str = "copy";
/// The footer button that starts damaged settings files afresh; shown once a Connect found one.
pub(super) const REPLACE: &str = "replace";

/// What Connect works with on this computer: the AI apps' settings folders, the command-line tool
/// beside this app, and the Pictures folder a first Connect offers.
#[derive(Clone, Debug, Default)]
pub(super) struct Places {
    pub targets: Vec<Target>,
    pub cli: Option<PathBuf>,
    pub pictures: Option<PathBuf>,
}

/// The places of this computer, found afresh each time: an AI app installed while the window is
/// open is there at the next Connect.
#[cfg(not(test))]
fn places() -> Places {
    let env = |k: &str| std::env::var(k).ok();
    Places {
        targets: super::find_targets(&env),
        cli: std::env::current_exe().ok().and_then(|exe| super::cli_beside(&exe)),
        pictures: super::pictures_folder(&env),
    }
}

/// In this crate's tests the window never looks at the computer it runs on: it has the places a
/// test gave it ([`TestPlaces`]), and none otherwise, so no test can change a real settings file.
#[cfg(test)]
fn places() -> Places {
    TEST_PLACES.with(|places| places.borrow().clone())
}

#[cfg(test)]
thread_local! {
    static TEST_PLACES: std::cell::RefCell<Places> = std::cell::RefCell::new(Places::default());
}

/// Gives the window `places` until dropped.
#[cfg(test)]
pub(super) struct TestPlaces;

#[cfg(test)]
impl TestPlaces {
    pub(super) fn set(places: Places) -> Self {
        TEST_PLACES.with(|slot| *slot.borrow_mut() = places);
        TestPlaces
    }
}

#[cfg(test)]
impl Drop for TestPlaces {
    fn drop(&mut self) {
        TEST_PLACES.with(|slot| *slot.borrow_mut() = Places::default());
    }
}

/// Connecting changes other apps' settings files, outside any automation folder, and names the
/// folder agents may use: an agent must not do that for itself, so only a person's own click does.
fn by_a_person(app: &PhotocraftApp) -> Result<(), String> {
    if app.automation_input || app.session.authorize.is_some() {
        return Err(tl!("Only a person can connect AI apps: it changes other apps' settings and names the folder they may use.").to_string());
    }
    Ok(())
}

fn names(apps: &[AiApp]) -> String {
    apps.iter().map(|app| app.name()).collect::<Vec<_>>().join(", ")
}

fn missing_cli() -> String {
    crate::i18n::fmt(
        tl!("The command-line tool ({name}) is missing from this app's folder. Install {product} again, then try once more."),
        &[("name", &cli_name()), ("product", ntm_brand::photo::PRODUCT)],
    )
}

/// What the window says before a Connect: the AI apps found on this computer, or why nothing can
/// be connected yet.
pub(super) fn found_line(places: &Places) -> String {
    if places.cli.is_none() {
        return missing_cli();
    }
    if places.targets.is_empty() {
        return no_app_found();
    }
    let mut line = crate::i18n::fmt(tl!("Found on this computer: {apps}"), &[("apps", &names(&found_apps(&places.targets)))]);
    let missing = missing_apps(&places.targets);
    if !missing.is_empty() {
        line.push('\n');
        line.push_str(&crate::i18n::fmt(tl!("Not found on this computer: {apps}"), &[("apps", &names(&missing))]));
    }
    line
}

/// The first line after a Connect: the apps that can now use this one, or why none can.
pub(super) fn headline(report: &Report) -> String {
    let apps = report.connected_apps();
    if !apps.is_empty() {
        return crate::i18n::fmt(tl!("These AI apps can now use {product}: {apps}"), &[("product", ntm_brand::photo::PRODUCT), ("apps", &names(&apps))]);
    }
    if report.error.is_empty() { tl!("No AI app was connected").to_string() } else { report.error.clone() }
}

/// What the window says under the headline after a Connect, a paragraph each: what to do next, what
/// was not found or was taken out, the damaged files, and where the settings are.
pub(super) fn result_text(report: &Report) -> String {
    let mut paragraphs: Vec<Vec<String>> = Vec::new();
    if !report.connected.is_empty() {
        let next = vec![
            tl!("1. Quit each of them completely and open it again. Claude Desktop and ChatGPT keep running next to the clock: right-click the icon there and choose Quit.")
                .to_string(),
            crate::i18n::fmt(tl!("2. Ask, for example: “Use {server} to list the Filter commands.”"), &[("server", &report.server)]),
            tl!("They work on picture files in the folder, not on this window: close a picture here before asking an AI app to change the same file, then open it again to see the result.")
                .to_string(),
        ];
        paragraphs.push(next);
        // a settings file that could not be changed while the others were
        if !report.error.is_empty() {
            paragraphs.push(vec![report.error.clone()]);
        }
    }
    let mut changed: Vec<String> = Vec::new();
    let missing = report.missing_apps();
    if !missing.is_empty() && !report.targets.is_empty() {
        changed.push(crate::i18n::fmt(tl!("Not found on this computer: {apps}"), &[("apps", &names(&missing))]));
    }
    if !report.removed.is_empty() {
        changed.push(crate::i18n::fmt(
            tl!("Removed old entries for a copy that is no longer installed or that duplicated this one: {names}"),
            &[("names", &report.removed.join(", "))],
        ));
    }
    paragraphs.push(changed);
    if !report.broken.is_empty() {
        let mut damaged = vec![tl!("These settings files are damaged, so they were left as they are:").to_string()];
        damaged.extend(report.broken.iter().map(|(path, why)| format!("{path} ({why})")));
        damaged.push(tl!("Replace starts them afresh with this app's entry and keeps a copy of each as .bak.").to_string());
        paragraphs.push(damaged);
    }
    let settings = report.connected.iter().map(|done| crate::i18n::fmt(tl!("{app} settings: {path}"), &[("app", done.app.name()), ("path", &done.path)]));
    paragraphs.push(settings.collect());
    paragraphs.retain(|paragraph| !paragraph.is_empty());
    paragraphs.iter().map(|paragraph| paragraph.join("\n")).collect::<Vec<_>>().join("\n\n")
}

/// The folder the window opens with: the one agents may already save to or open from in this app
/// (Preferences ▸ AI Integrations), else the Pictures folder; empty when none of them exists.
fn default_folder(app: &PhotocraftApp, places: &Places) -> String {
    let agents = &app.session.prefs().integrations.agents;
    let mut folders = agents.write_folder().into_iter().chain(agents.read_folder()).chain(places.pictures.clone());
    folders.find(|dir| dir.is_absolute() && dir.is_dir()).map(|dir| dir.display().to_string()).unwrap_or_default()
}

/// The settings for another AI app with the folder as typed: the tidied folder once it can be used.
pub(super) fn shown_snippet(cli: &str, folder: &str) -> String {
    let folder = usable_folder(folder).unwrap_or_else(|_| folder.trim().to_owned());
    snippet(server_name(), cli, &server_args(&folder))
}

/// The form over `fields`. `found` is the status line it opens with; `cli` is the command-line
/// tool, empty when it is missing (then there is nothing to connect or copy).
fn form<'a>(fields: &'a mut DialogFields, cli: &str, found: &str) -> ParamDialog<'a> {
    let rows = vec![
        Param::content_line(STATUS, Label::from(found.to_owned())),
        Param::content_line(RESULT, Label::Empty).shown(false),
        Param::new(FOLDER, Label::from(tl!("Folder")), ParamKind::text("")).browse(PathKind::Folder),
        Param::read_only_text(FOLDER_NOTE, Label::Empty, Label::from(tl!("The AI apps can open and save pictures only inside this folder."))).full_width(),
    ];
    let has_cli = !cli.is_empty();
    let cli = cli.to_owned();
    let mut extra = Vec::new();
    if has_cli {
        extra.push((COPY.to_owned(), FooterButton::new(tl!("Copy settings"), DialogRole::Other).stays_open(true)));
    }
    extra.push((REPLACE.to_owned(), FooterButton::new(tl!("Replace"), DialogRole::Other).stays_open(true)));
    ParamDialog::new(COMMAND, Label::from(tl!("Connect AI Apps")), rows)
        .values(Bind::bound(fields))
        .ok_label(Label::from(tl!("Connect")))
        .cancel_label(Label::from(tl!("Close")))
        .alt_resets(false)
        .ok_enabled(has_cli)
        .extra_buttons(extra)
        .below(move |ui, fields| {
            if !has_cli {
                return;
            }
            let other = tl!("Another AI app: add an MCP server that runs this program with these arguments, or paste these settings into it:");
            Text::new(Label::from(other)).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
            let settings = shown_snippet(&cli, fields.text(FOLDER).unwrap_or_default());
            let _ = SelectableText::new(tl!("MCP settings"), settings.as_str()).multiline().field_inset().show(ui);
            let program = crate::i18n::fmt(tl!("Program: {cli}"), &[("cli", &cli)]);
            Text::new(Label::from(program)).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
        })
}

/// The open Connect AI Apps window.
fn open_window(app: &PhotocraftApp) -> Option<DialogId> {
    app.framework.dialogs.open_dialogs().into_iter().find(|dialog| dialog.key.as_deref() == Some(COMMAND)).map(|dialog| dialog.id)
}

/// Help ▸ Connect AI Apps…: opens the window (or names the one already open). It takes no
/// parameters: the program, the settings files and the folder are never a request's to choose.
pub(crate) fn run(app: &mut PhotocraftApp, ctx: &egui::Context) -> Result<Value, String> {
    by_a_person(app)?;
    let id = match open_window(app) {
        Some(id) => id,
        None => {
            let places = places();
            let fields = DialogFields::from_pairs([(FOLDER, default_folder(app, &places))]);
            let found = found_line(&places);
            let cli = places.cli.map(|cli| cli.display().to_string()).unwrap_or_default();
            let mut dialog = HostedParamDialog::new(ctx, COMMAND, fields, move |fields| form(fields, &cli, &found)).accept_stays_open();
            dialog.set_action_shown(REPLACE, false);
            app.framework.dialogs.open(dialog)
        }
    };
    Ok(json!({"dialog": id.value().to_string()}))
}

/// The `PARAM_FAMILIES` row of the window.
pub(crate) const fn family() -> ParamFamily {
    ParamFamily { check: Some(check), footer: Some(footer), ..ParamFamily::new(owns, accepted) }
}

fn owns(key: &str) -> bool {
    key == COMMAND
}

/// Connect keeps the window open ([`check`] does the work), so no accepted answer closes it.
fn accepted(_app: &mut PhotocraftApp, _ctx: &egui::Context, _result: ParamResult) {}

/// Connect: registers this app in every AI app found and shows the result in the window, which
/// stays open. `Err` is why the folder cannot be used, shown under the rows.
fn check(app: &mut PhotocraftApp, result: &ParamResult) -> Result<(), Label> {
    connect_now(app, result.id, result.fields.text(FOLDER).unwrap_or_default(), false).map_err(Label::from)
}

/// The footer buttons: Copy settings, and Replace for settings files a Connect found damaged.
fn footer(app: &mut PhotocraftApp, ctx: &egui::Context, id: DialogId, action: &str) {
    let window = app.framework.dialogs.get_by_id::<HostedParamDialog>(id);
    let folder = window.and_then(|dialog| dialog.fields().text(FOLDER).map(str::to_owned)).unwrap_or_default();
    match action {
        COPY => {
            let Some(cli) = places().cli else { return };
            // settings without a folder that exists would give the other AI app a server that cannot start
            match usable_folder(&folder) {
                Ok(_) => {
                    ctx.copy_text(shown_snippet(&cli.display().to_string(), &folder));
                    say(app, tl!("Copied the MCP settings").to_string(), false);
                }
                Err(why) => refuse(app, id, why),
            }
        }
        REPLACE => {
            if let Err(why) = connect_now(app, id, &folder, true) {
                refuse(app, id, why);
            }
        }
        _ => {}
    }
}

/// Shows `why` under the rows of the window `id` until the folder changes.
fn refuse(app: &mut PhotocraftApp, id: DialogId, why: String) {
    if let Some(dialog) = app.framework.dialogs.get_mut_by_id::<HostedParamDialog>(id) {
        dialog.refuse(Some(Label::from(why)));
    }
}

/// Shows `text` in the status bar and reads it out: the result appears away from the button that
/// has the focus.
fn say(app: &mut PhotocraftApp, text: String, error: bool) {
    announce(app.ctx(), text.clone(), Politeness::Polite);
    app.ui.status = text;
    app.ui.status_error = error;
}

/// Registers this app, working in `folder`, in the AI apps found now, and shows the result in the
/// window `id`. `Err` when the folder cannot be used: nothing was changed.
fn connect_now(app: &mut PhotocraftApp, id: DialogId, folder: &str, replace: bool) -> Result<(), String> {
    by_a_person(app)?;
    let folder = usable_folder(folder)?;
    let places = places();
    let report = connect(&places.targets, places.cli.as_deref(), &folder, replace);
    let apps = report.connected_apps();
    let headline = headline(&report);
    let result = result_text(&report);
    if let Some(dialog) = app.framework.dialogs.get_mut_by_id::<HostedParamDialog>(id) {
        dialog.set_param_text(STATUS, Label::from(headline.clone()));
        dialog.set_param_shown(RESULT, !result.is_empty());
        dialog.set_param_text(RESULT, Label::from(result));
        dialog.set_action_shown(REPLACE, !report.broken.is_empty() && !report.cli.is_empty());
    }
    let status = if apps.is_empty() { headline } else { crate::i18n::fmt(tl!("Connected {apps}: quit and reopen them"), &[("apps", &names(&apps))]) };
    say(app, status, apps.is_empty());
    Ok(())
}
