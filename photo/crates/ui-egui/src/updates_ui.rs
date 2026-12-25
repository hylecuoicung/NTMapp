//! Help ▸ Check for Updates and the check at startup, both driven by craft-update's `Updater`.
//!
//! NTMapp: releases are looked up in this fork's repository by tag prefix ([`crate::release_feed`]),
//! since it holds more than one app and brand. The build is not code-signed, so the updater's
//! prompt offers Download, not Update and Restart; Download opens this copy's package of the
//! release ([`download_url`]: the installer, or the portable zip) instead of the release page. On Windows, an
//! installed or portable copy offers Download and Install instead, which downloads, checks and installs it from the
//! app ([`crate::update_install`]).

use serde_json::Value;

use crate::PhotocraftApp;

/// The update checker's state (desktop); the web build has none.
pub(crate) struct Runtime {
    /// The one checker: the startup prompt, the manual check, the installation and the last update's outcome.
    #[cfg(not(target_arch = "wasm32"))]
    updater: Option<craft::update::updater::Updater>,
    /// The check-result dialog on the dialog host, while one is open.
    #[cfg(not(target_arch = "wasm32"))]
    result_dialog: Option<craft::ui::dialog::DialogId>,
    /// The last update's outcome opened the result window; it opens once, so closing it with `ui.set` stays closed.
    #[cfg(not(target_arch = "wasm32"))]
    outcome_announced: bool,
    /// NTMapp: Download and Install of the offered release (Windows).
    #[cfg(not(target_arch = "wasm32"))]
    install: crate::update_install::State,
    /// NTMapp: where each check that GitHub answered is noted ([`crate::release_feed::note_check`]), shared with the
    /// check's thread; set at the first pass, from the settings folder.
    #[cfg(not(target_arch = "wasm32"))]
    check_note: CheckNoteFile,
    /// NTMapp: whether the check at start waits because one was answered lately; found once.
    #[cfg(not(target_arch = "wasm32"))]
    checked_lately: Option<bool>,
}

/// NTMapp: the note's file, once it is known.
#[cfg(not(target_arch = "wasm32"))]
type CheckNoteFile = std::sync::Arc<std::sync::OnceLock<std::path::PathBuf>>;

#[cfg(not(target_arch = "wasm32"))]
fn stable_updater<T>(identity: Option<crate::os_window::LaunchIdentity>, make: impl FnOnce() -> T) -> Option<T> {
    identity.is_some_and(crate::os_window::stable_services_for).then(make)
}

impl Default for Runtime {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let check_note = CheckNoteFile::default();
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            updater: stable_updater(crate::os_window::selected_identity(), || {
                craft::update::updater::Updater::new(&crate::UPDATE_APP, photocraft_engine::build_info::VERSION).with_source(fork_source(check_note.clone()))
            }),
            #[cfg(not(target_arch = "wasm32"))]
            result_dialog: None,
            #[cfg(not(target_arch = "wasm32"))]
            outcome_announced: false,
            #[cfg(not(target_arch = "wasm32"))]
            install: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            check_note,
            #[cfg(not(target_arch = "wasm32"))]
            checked_lately: None,
        }
    }
}

/// This fork's newest release of this app and brand, from its own repository ([`crate::release_feed`]).
/// Only public release metadata is requested. Each answer is noted in the file `note` names, once it is known.
#[cfg(not(target_arch = "wasm32"))]
fn fork_source(note: CheckNoteFile) -> craft::update::updater::CheckSource {
    std::sync::Arc::new(move || {
        let running = photocraft_engine::build_info::VERSION;
        let http = craft::update::Http::new(&format!("{}/Update", ntm_brand::photo::FOLDER))?;
        let found = crate::release_feed::check_for_update(&http, running)?;
        if let Some(file) = note.get() {
            crate::release_feed::note_check(file, found.as_ref(), running, craft::update::now());
        }
        Ok(found)
    })
}

/// Whether this copy is the portable one: the portable zip ships `portable.txt` beside the program.
#[cfg(not(target_arch = "wasm32"))]
fn is_portable() -> bool {
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join("portable.txt").is_file())).unwrap_or(false)
}

/// Where Download goes: this platform's package of `release` (the portable zip for a portable
/// copy, else the installer), or the release page when the release has neither.
#[cfg(not(target_arch = "wasm32"))]
fn download_url(release: &craft::update::Release, windows: bool, portable: bool) -> String {
    let suffix = match (windows, portable) {
        (true, true) => Some("-windows-x64-portable.zip"),
        (true, false) => Some("-windows-x64.msi"),
        _ => None,
    };
    suffix.and_then(|s| release.assets.iter().find(|a| a.name.ends_with(s))).map_or_else(|| release.html_url.clone(), |a| a.url.clone())
}

/// Help ▸ Check for Updates: starts a check whose outcome the result window shows.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn check(app: &mut PhotocraftApp, _ctx: &egui::Context, _params: Value) -> Result<Value, String> {
    let updater = app.updates_rt.updater.as_mut().ok_or_else(|| {
        if crate::os_window::stable_services_allowed() { "Update checks are not available here" } else { "Nightly updates are managed by ArtCraft Launcher" }
    })?;
    updater.check_now();
    app.ui.updates_open = true;
    Ok(serde_json::json!({"status": "checking"}))
}

/// Update checks need a desktop install.
#[cfg(target_arch = "wasm32")]
pub(crate) fn check(_app: &mut PhotocraftApp, _ctx: &egui::Context, _params: Value) -> Result<Value, String> {
    Err("Update checks are not available here".into())
}

/// Once per pass: the check at start when the preference is on (the `Updater` runs it once per
/// launch), else only the read of the last update's outcome (also once, inside the `Updater`).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn tick(app: &mut PhotocraftApp) {
    use craft::update::updater::Status;
    let Some(updater) = app.updates_rt.updater.as_mut() else { return };
    if app.updates_rt.check_note.get().is_none()
        && let Some(dir) = app.services.settings.as_ref().and_then(|(store, _)| store.dir())
    {
        let _ = app.updates_rt.check_note.set(crate::release_feed::check_note(dir));
    }
    // NTMapp: everyone in an office shares GitHub's limit, so a start soon after an answer doesn't ask.
    let note = app.updates_rt.check_note.get();
    let lately = *app.updates_rt.checked_lately.get_or_insert_with(|| {
        note.is_some_and(|file| crate::release_feed::checked_lately(file, photocraft_engine::build_info::VERSION, craft::update::now()))
    });
    if app.session.prefs().general.automatically_check_updates && !lately {
        updater.check_at_start();
    } else {
        updater.read_last_update();
    }
    if !app.updates_rt.outcome_announced && matches!(updater.status(), Status::Updated(_) | Status::InstallFailed(_)) {
        app.updates_rt.outcome_announced = true;
        app.ui.updates_open = true;
    }
}

/// The web build has no checker.
#[cfg(target_arch = "wasm32")]
pub(crate) fn tick(_app: &mut PhotocraftApp) {}

/// The web build has no checker.
#[cfg(target_arch = "wasm32")]
pub(crate) fn show(_app: &mut PhotocraftApp, _ctx: &egui::Context) {}

/// Drives the updater's own prompt and the check-result dialog on the framework dialog host. Runs
/// before `DialogHost::run`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn show(app: &mut PhotocraftApp, ctx: &egui::Context) {
    use craft::update::stack_dialogs::{CheckChoice, UpdateCheckDialog};
    use craft::update::updater::{Action, Status};

    // An update starts, and a ready one asks the app to close, only while no work is unsaved.
    let clean = !app.has_unsaved_work();
    let action = match app.updates_rt.updater.as_mut() {
        Some(updater) => {
            updater.tick(ctx);
            // NTMapp: why the last update failed is read first; the prompt that offers it again waits for that window.
            if crate::update_install::tells_failure(&app.updates_rt.install) { Action::None } else { updater.run(&mut app.framework.dialogs, clean) }
        }
        None => return,
    };
    let prompt_open = app.updates_rt.updater.as_ref().is_some_and(|u| u.prompt_open());
    crate::update_install::note_prompt(&mut app.updates_rt.install, prompt_open);
    match action {
        Action::None => {}
        Action::OpenUrl(url) => {
            // Download of the release the prompt offered: installed from the app where this copy can be (Windows),
            // else its package in the browser, not its page.
            let offered = app.updates_rt.updater.as_ref().and_then(|u| u.available()).filter(|r| r.html_url == url).cloned();
            let mut install = std::mem::take(&mut app.updates_rt.install);
            let installs = offered.as_ref().is_some_and(|r| crate::update_install::offer(app, &mut install, r));
            app.updates_rt.install = install;
            if !installs {
                let url = offered.as_ref().map_or(url.clone(), |r| download_url(r, cfg!(windows), is_portable()));
                let _ = crate::links::open(app, ctx, &url);
            }
        }
        // The guarded close path asks about unsaved work and waits for saves; the restart helper
        // relaunches once the process exits.
        Action::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        _ => {}
    }

    let mut install = std::mem::take(&mut app.updates_rt.install);
    crate::update_install::pump(app, &mut install, ctx);
    app.updates_rt.install = install;

    // A cancelled result (the dialog withdrawn below) answers nothing.
    if let Some(choice) = app.framework.dialogs.take::<UpdateCheckDialog>().and_then(|result| result.ok()) {
        app.updates_rt.result_dialog = None;
        let Some(updater) = app.updates_rt.updater.as_mut() else { return };
        match choice {
            CheckChoice::CheckNow | CheckChoice::CheckAgain => updater.check_now(),
            CheckChoice::RestartToUpdate => updater.restart_to_update(),
            CheckChoice::Close => {
                updater.dismiss_status();
                app.ui.updates_open = false;
            }
            _ => {}
        }
    }

    // An available release shows in the updater's prompt instead of the result window.
    let Some(updater) = app.updates_rt.updater.as_ref() else { return };
    let wanted = app.ui.updates_open && *updater.status() != Status::Idle && !updater.prompt_open();
    let status = updater.status().clone();
    let dialogs = &mut app.framework.dialogs;
    if wanted {
        if let Ok(id) = dialogs.open_unless_open(UpdateCheckDialog::new(photocraft_engine::build_info::VERSION)) {
            app.updates_rt.result_dialog = Some(id);
        }
        if let Some(dialog) = app.updates_rt.result_dialog.and_then(|id| dialogs.get_mut_by_id::<UpdateCheckDialog>(id)) {
            dialog.set_status(status);
        }
    } else if let Some(id) = app.updates_rt.result_dialog.take() {
        dialogs.cancel_by_id(ctx, id);
    }
}

/// NTMapp: the words the dialog host runs with, so the update prompt's Download reads Download and Install where
/// this copy installs the update itself ([`crate::update_install::prompt_words`]). `None` changes nothing.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn prompt_words(app: &PhotocraftApp) -> Option<craft::i18n::WordRows> {
    crate::update_install::prompt_words(&app.updates_rt.install)
}

/// The web build has no updater.
#[cfg(target_arch = "wasm32")]
pub(crate) fn prompt_words(_app: &PhotocraftApp) -> Option<craft::i18n::WordRows> {
    None
}

/// The updater's installation progress or error line, for `ui.inspect`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn status_message(app: &PhotocraftApp) -> Option<String> {
    app.updates_rt.updater.as_ref()?.status_message()
}

/// The web build has no updater, so no message.
#[cfg(target_arch = "wasm32")]
pub(crate) fn status_message(_app: &PhotocraftApp) -> Option<String> {
    None
}

/// Offers `version` as an available release, as a check at start would, for the snapshot example.
#[cfg(not(target_arch = "wasm32"))]
pub fn preview_release(app: &mut PhotocraftApp, version: &str, url: &str) {
    if app.updates_rt.updater.is_none() {
        // The snapshot harness can offer a synthetic release without enabling live checks.
        app.updates_rt.updater = stable_updater(Some(crate::os_window::identity()), || {
            let mut updater =
                craft::update::updater::Updater::new(&crate::UPDATE_APP, photocraft_engine::build_info::VERSION).with_source(fork_source(Default::default()));
            updater.set_checks_enabled(false);
            updater
        });
    }
    let Some(updater) = app.updates_rt.updater.as_mut() else { return };
    updater.offer(craft::update::Release {
        tag: format!("v{version}"),
        version: craft::update::parse_version(version),
        name: format!("{} {version}", ntm_brand::photo::PRODUCT),
        html_url: url.into(),
        ..Default::default()
    });
    app.ui.updates_open = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Services, menus};
    use photocraft_engine::Session;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    fn app() -> Box<PhotocraftApp> {
        PhotocraftApp::new(Session::new(), Services::default())
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn a_ui_harness_has_no_updater_even_with_automatic_checks_on() {
        let mut app = app();
        assert!(app.session.prefs().general.automatically_check_updates);
        assert!(app.updates_rt.updater.is_none(), "a harness must not construct the desktop updater");
        tick(&mut app);
        assert!(!app.ui.updates_open);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn manual_check_works_when_automatic_checks_are_off_and_opens_status() {
        let (started, checks) = mpsc::channel();
        let started = Mutex::new(started);
        let source: craft::update::updater::CheckSource = Arc::new(move || {
            let _ = started.lock().unwrap().send(());
            Err("offline".into())
        });
        let mut app = app();
        app.updates_rt.updater = Some(craft::update::updater::Updater::new(&crate::UPDATE_APP, photocraft_engine::build_info::VERSION).with_source(source));
        app.session.edit_prefs(|p| p.general.automatically_check_updates = false);

        tick(&mut app);
        assert!(checks.recv_timeout(Duration::from_millis(100)).is_err(), "no automatic check while the preference is off");
        assert_eq!(*app.updates_rt.updater.as_ref().unwrap().status(), craft::update::updater::Status::Idle);

        let ctx = app.ctx().clone();
        menus::invoke(&mut app, &ctx, "help.checkForUpdates", serde_json::json!({})).unwrap();
        assert!(app.ui.updates_open);
        assert_ne!(*app.updates_rt.updater.as_ref().unwrap().status(), craft::update::updater::Status::Idle);
        assert!(checks.recv_timeout(Duration::from_secs(5)).is_ok(), "the manual check ran");
    }

    /// NTMapp: Download opens the package for this copy of the app, not the release page.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn download_opens_the_package_for_this_copy_or_the_release_page() {
        let page = "https://github.com/hylecuoicung/NTMapp/releases/tag/photo-v99.0.0";
        let file = |name: &str| craft::update::Asset {
            name: name.into(),
            url: format!("https://github.com/hylecuoicung/NTMapp/releases/download/photo-v99.0.0/{name}"),
            ..Default::default()
        };
        let release = craft::update::Release {
            tag: "v99.0.0".into(),
            html_url: page.into(),
            assets: vec![file("ntmdigital-photo-99.0.0-windows-x64.msi"), file("ntmdigital-photo-99.0.0-windows-x64-portable.zip"), file("SHA256SUMS.txt")],
            ..Default::default()
        };
        assert!(download_url(&release, true, false).ends_with("-windows-x64.msi"));
        assert!(download_url(&release, true, true).ends_with("-windows-x64-portable.zip"));
        assert_eq!(download_url(&release, false, false), page, "no package for other systems");
        let bare = craft::update::Release { html_url: page.into(), ..Default::default() };
        assert_eq!(download_url(&bare, true, false), page, "a release without files");
    }

    /// NTMapp: the prompt's Download reaches the browser with the offered release's package.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn the_updater_asks_this_forks_release_feed() {
        // The app's identity for craft-update is the brand's, and its releases are the fork's.
        assert_eq!(crate::UPDATE_APP.name, ntm_brand::photo::PRODUCT);
        assert_eq!(crate::UPDATE_APP.repo, ntm_brand::REPO);
        assert_eq!(crate::UPDATE_APP.id, ntm_brand::photo::EXE);
        assert!(crate::release_feed::TAG_PREFIX.starts_with("photo-"));
    }

    #[test]
    fn update_window_is_drivable_and_bad_state_changes_are_atomic() {
        let mut app = app();
        let ctx = app.ctx().clone();
        let call = |app: &mut PhotocraftApp, method: &str, params: Value| {
            let (req, _) = crate::control::ControlRequest::new(method, params);
            match crate::control::handle(app, &ctx, &req) {
                crate::control::Reply::Done(value) => value,
                _ => panic!("expected an immediate reply"),
            }
        };
        assert_eq!(call(&mut app, "ui.set", serde_json::json!({"updatesOpen": true}))["ok"], true);
        let inspected = call(&mut app, "ui.inspect", serde_json::json!({}));
        assert_eq!(inspected["result"]["updatesOpen"], true);
        assert_eq!(inspected["result"]["updates"]["supported"], true);
        assert_eq!(call(&mut app, "ui.set", serde_json::json!({"updatesOpen": false, "maskTarget": "bad"}))["ok"], false);
        assert!(app.ui.updates_open);
        assert_eq!(call(&mut app, "ui.set", serde_json::json!({"updatesOpen": false}))["ok"], true);
        assert!(!app.ui.updates_open);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod profile_tests {
    use super::*;
    use crate::os_window::LaunchIdentity;
    #[test]
    fn a_nightly_never_even_constructs_the_stable_updater() {
        let calls = std::cell::Cell::new(0);
        let nightly = stable_updater(Some(LaunchIdentity::NightlyV1), || {
            calls.set(calls.get() + 1);
            42
        });
        assert_eq!(nightly, None);
        assert_eq!(calls.get(), 0, "Updater::new reads stable installed-version state");
        assert_eq!(
            stable_updater(Some(LaunchIdentity::Stable), || {
                calls.set(calls.get() + 1);
                42
            }),
            Some(42)
        );
        assert_eq!(calls.get(), 1);
    }
}
