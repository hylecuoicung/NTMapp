//! Software updates, background check at startup, and startup prompt modal.
//!
//! NTMapp: releases are looked up in this fork's repository by tag prefix (`release_feed`), since
//! it holds more than one app and brand. The build is not code-signed, so craft-update's own Update
//! and Restart is never offered. On Windows, in a copy installed from the MSI or the portable zip, the
//! prompt's Download reads Download and Install and installs the release from the app
//! (`updates_install`): a dialog downloads and checks it, and a helper installs it once the app has
//! closed. Elsewhere Download opens this platform's package of the release (`download_url`) instead of
//! the release page.

use serde_json::Value;

use crate::FilmcraftApp;

#[cfg(not(target_arch = "wasm32"))]
use craft::ui::dialog::DialogHost;
#[cfg(not(target_arch = "wasm32"))]
use craft::update::Release;
#[cfg(not(target_arch = "wasm32"))]
use craft::update::stack_dialogs::{CheckChoice, UpdateCheckDialog, UpdateWords};
#[cfg(not(target_arch = "wasm32"))]
use craft::update::updater::{Action, CheckSource, Status, Updater};

pub(crate) struct Runtime {
    #[cfg(not(target_arch = "wasm32"))]
    updater: Updater,
    /// The update prompt and the check result dialog.
    #[cfg(not(target_arch = "wasm32"))]
    dialogs: DialogHost,
    /// The desktop app turns the check at start on; tests and the web build leave it off.
    #[cfg(not(target_arch = "wasm32"))]
    startup_check: bool,
    /// NTMapp: where each check that GitHub answered is noted (`release_feed::note_check`), shared with the
    /// check's thread; set at the first pass, from the session's data folder.
    #[cfg(not(target_arch = "wasm32"))]
    check_note: std::sync::Arc<std::sync::OnceLock<std::path::PathBuf>>,
    /// NTMapp: whether the check at start waits because one was answered lately; found once.
    #[cfg(not(target_arch = "wasm32"))]
    checked_lately: Option<bool>,
    /// The Nightly channel is updated by ArtCraft Launcher, never by this app's updater.
    #[cfg(not(target_arch = "wasm32"))]
    disabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    check_requested: bool,
    /// The context of the last frame, to wake the UI when a check is queued from a menu callback.
    #[cfg(not(target_arch = "wasm32"))]
    repaint: Option<egui::Context>,
    pub(crate) manual_window_open: bool,
    /// A status the control channel holds in place of the updater's (`ui.set {updater}`); the
    /// check result dialog shows it until it is closed or cleared.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) status_override: Option<Status>,
    /// The interface-language generation the check dialog's words were resolved for.
    #[cfg(not(target_arch = "wasm32"))]
    words_generation: u64,
    /// Whether this copy installs a release itself (Download and Install), found once, when the first
    /// prompt shows: `Some(None)` keeps the browser link.
    #[cfg(not(target_arch = "wasm32"))]
    installable: Option<Option<crate::updates_install::Installable>>,
    /// The Download and Install dialog, while it shows.
    #[cfg(not(target_arch = "wasm32"))]
    install: Option<Install>,
    /// A verified update whose helper starts when the app exits.
    #[cfg(not(target_arch = "wasm32"))]
    helper: Option<crate::updates_install::HelperJob>,
    /// The last update's result file is to be read: once, at the desktop app's start, whether or not it
    /// checks for updates then.
    #[cfg(not(target_arch = "wasm32"))]
    result_due: bool,
}

/// The Download and Install dialog's state.
#[cfg(not(target_arch = "wasm32"))]
enum Install {
    /// The package downloads; Cancel stops it.
    Downloading(Box<Download>),
    /// It couldn't be downloaded or checked, or the last one didn't install (told at the next start): why, and
    /// the package's link for the browser.
    Failed { reason: String, fallback: String },
    /// Unsaved work holds the update back.
    SaveFirst,
    /// The update installs once the app has closed.
    Closing,
}

/// A download on its thread.
#[cfg(not(target_arch = "wasm32"))]
struct Download {
    plan: crate::updates_install::Plan,
    fallback: String,
    stop: std::sync::Arc<craft::update::Stop>,
    progress: std::sync::Arc<std::sync::Mutex<crate::updates_install::Progress>>,
    done: std::sync::mpsc::Receiver<Result<(std::path::PathBuf, std::path::PathBuf), String>>,
    cancelling: bool,
}

/// `ui.set {updater}`: puts the updater in a status without the network, or `null` to clear it.
/// `{status: checking|upToDate|failed|rateLimited|installing|ready|managed|updated, detail?}`
/// shows that status in the check result dialog; `{status: installFailed|saveFirst|closing, detail?}` shows
/// the window of Download and Install that tells it; `{available: {version, tag?, name?, url?}}`
/// offers a release, which opens the startup prompt.
///
/// The request is checked here and applied by the returned step, so a `ui.set` that another key refuses changes nothing.
pub(crate) fn check_status(v: &Value) -> Result<crate::control_holds::Apply, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if v.is_null() {
            return Ok(Box::new(|app: &mut crate::FilmcraftApp| {
                app.updates_rt.status_override = None;
                app.updates_rt.manual_window_open = false;
                // a download under way goes on
                if !matches!(app.updates_rt.install, Some(Install::Downloading(_))) {
                    app.updates_rt.install = None;
                }
            }));
        }
        let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
        if let Some(available) = v.get("available") {
            let version = text(available, "version").ok_or("`updater.available` needs `version`")?;
            let release = craft::update::Release {
                tag: text(available, "tag").unwrap_or_else(|| format!("v{version}")),
                version: craft::update::parse_version(&version),
                name: text(available, "name").unwrap_or_else(|| format!("{} {version}", ntm_brand::editor::PRODUCT)),
                html_url: text(available, "url").unwrap_or_default(),
                ..Default::default()
            };
            return Ok(Box::new(move |app: &mut crate::FilmcraftApp| app.updates_rt.updater.offer(release)));
        }
        let detail = text(v, "detail").unwrap_or_default();
        let status = text(v, "status").ok_or("`updater` needs `status` or `available`")?;
        // NTMapp: this app tells these three in a window of its own
        let window = match status.as_str() {
            "installFailed" => Some(Install::Failed { reason: detail.clone(), fallback: format!("https://github.com/{}/releases", ntm_brand::REPO) }),
            "saveFirst" => Some(Install::SaveFirst),
            "closing" => Some(Install::Closing),
            _ => None,
        };
        if window.is_some() {
            return Ok(Box::new(move |app: &mut crate::FilmcraftApp| app.updates_rt.install = window));
        }
        let status = match status.as_str() {
            "checking" => Status::Checking,
            "upToDate" => Status::UpToDate,
            "failed" => Status::Failed(detail),
            "rateLimited" => Status::RateLimited,
            "installing" => Status::Installing,
            "ready" => Status::Ready,
            "managed" => Status::Managed,
            "updated" => Status::Updated(detail),
            other => return Err(format!("unknown updater status `{other}`")),
        };
        Ok(Box::new(move |app: &mut crate::FilmcraftApp| app.updates_rt.status_override = Some(status)))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = v;
        Err("the updater is not available in the web build".into())
    }
}

impl Default for Runtime {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let check_note = std::sync::Arc::default();
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            updater: Updater::new(&crate::UPDATE_APP, env!("CARGO_PKG_VERSION"))
                .with_source(fork_source(std::sync::Arc::clone(&check_note)))
                .with_translator(translate),
            #[cfg(not(target_arch = "wasm32"))]
            dialogs: DialogHost::new(),
            #[cfg(not(target_arch = "wasm32"))]
            startup_check: false,
            #[cfg(not(target_arch = "wasm32"))]
            check_note,
            #[cfg(not(target_arch = "wasm32"))]
            checked_lately: None,
            #[cfg(not(target_arch = "wasm32"))]
            disabled: false,
            #[cfg(not(target_arch = "wasm32"))]
            check_requested: false,
            #[cfg(not(target_arch = "wasm32"))]
            repaint: None,
            manual_window_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            status_override: None,
            #[cfg(not(target_arch = "wasm32"))]
            words_generation: 0,
            #[cfg(not(target_arch = "wasm32"))]
            installable: None,
            #[cfg(not(target_arch = "wasm32"))]
            install: None,
            #[cfg(not(target_arch = "wasm32"))]
            helper: None,
            #[cfg(not(target_arch = "wasm32"))]
            result_due: false,
        }
    }
}

/// This fork's newest release of this app and brand, from its own repository (`release_feed`). Each answer is
/// noted in the file `note` names, once it is known.
#[cfg(not(target_arch = "wasm32"))]
fn fork_source(note: std::sync::Arc<std::sync::OnceLock<std::path::PathBuf>>) -> CheckSource {
    std::sync::Arc::new(move || {
        let running = env!("CARGO_PKG_VERSION");
        let http = craft::update::Http::new(&format!("{}/Update", crate::UPDATE_APP.name))?;
        let found = crate::release_feed::check_for_update(&http, running)?;
        if let Some(file) = note.get() {
            crate::release_feed::note_check(file, found.as_ref(), running, craft::update::now());
        }
        Ok(found)
    })
}

/// Where Download goes: this platform's package of the release (the portable zip for a portable
/// copy, else the installer), or the release page when the release has neither.
#[cfg(not(target_arch = "wasm32"))]
fn download_url(release: &Release) -> String {
    let portable = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join("portable.txt").is_file())).unwrap_or(false);
    let suffix = match (cfg!(windows), portable) {
        (true, true) => Some("-windows-x64-portable.zip"),
        (true, false) => Some("-windows-x64.msi"),
        _ => None,
    };
    suffix.and_then(|s| release.assets.iter().find(|a| a.name.ends_with(s))).map_or_else(|| release.html_url.clone(), |a| a.url.clone())
}

/// The updater's messages under the update prompt in the interface language: craft-update passes its
/// English text and the values of its `{name}` placeholders each time it draws.
#[cfg(not(target_arch = "wasm32"))]
fn translate(text: &str, args: &[(&str, &str)]) -> String {
    crate::i18n::fmt(crate::i18n::t(text), args)
}

/// The check dialog's words in the interface language. Two of them have their wording in the catalogs
/// under FilmCraft's own keys: the menu item with its ellipsis (the dialog's title has none) and the
/// result message that names `{version}` and the app. They are bridged here to the dialog's
/// `{app} {running}` placeholders; a language without those rows keeps the English.
#[cfg(not(target_arch = "wasm32"))]
fn update_words() -> UpdateWords {
    use craft::i18n::{WordSet, Words};
    fn own(key: &str) -> Option<&str> {
        // NTMapp: a text that only had the product's name put in is not a translation
        Some(crate::i18n::t(key)).filter(|text| *text != key && *text != crate::i18n::named(key))
    }
    UpdateWords::english().localized_in(&Words::new(|word| match word.english {
        "Check for Updates" => own("Check for Updates…").map(|text| text.trim_end_matches('…').to_owned()),
        "{app} {running} is the newest version." => own("FilmCraft {version} is currently the newest version available.")
            .map(|text| text.replace(ntm_brand::upstream::EDITOR, "{app}").replace(ntm_brand::editor::PRODUCT, "{app}").replace("{version}", "{running}")),
        english => Some(crate::i18n::t(english).to_owned()),
    }))
}

/// The English texts of the update dialogs, for the catalog scan (`i18n/tests.rs`): the check
/// dialog's words, and the updater's own messages that `translate` handles. The update prompt's
/// own words are drawn by craft-ui from the host's catalogs, which FilmCraft does not use.
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn update_texts() -> Vec<&'static str> {
    use craft::i18n::WordSet;
    // The two bridged words are looked up under FilmCraft's own catalog keys (`update_words`).
    let mut out: Vec<&'static str> = UpdateWords::WORDS
        .iter()
        .map(|word| match word.english {
            "Check for Updates" => "Check for Updates…",
            "{app} {running} is the newest version." => "FilmCraft {version} is currently the newest version available.",
            english => english,
        })
        .collect();
    out.extend(["Couldn't start the update ({error})", "Save or close your open work first; the update restarts the app."]);
    out
}

impl FilmcraftApp {
    /// Whether the app asks for a newer release when it starts (off until the desktop app turns it on).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_startup_update_check(&mut self, on: bool) {
        self.updates_rt.startup_check = on;
        // The desktop app's start: what the last Download and Install came to is told even when the
        // check itself waits (a recovery notice at start).
        self.updates_rt.result_due = true;
    }

    /// Turn the updater off: a Nightly build is updated by ArtCraft Launcher, and offering stable
    /// releases here would replace it with a different channel.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn disable_updates(&mut self) {
        self.updates_rt.disabled = true;
        self.updates_rt.startup_check = false;
    }
}

pub(crate) fn check(app: &mut FilmcraftApp) -> Result<Value, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if app.updates_rt.disabled {
            return Err("Updates are managed by ArtCraft Launcher.".into());
        }
        app.updates_rt.check_requested = true;
        app.updates_rt.manual_window_open = true;
        if let Some(ctx) = &app.updates_rt.repaint {
            ctx.request_repaint();
        }
        Ok(Value::Null)
    }
    #[cfg(target_arch = "wasm32")]
    {
        app.updates_rt.manual_window_open = true;
        Ok(Value::Null)
    }
}

pub(crate) fn tick(app: &mut FilmcraftApp, ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let rt = &mut app.updates_rt;
        rt.repaint = Some(ctx.clone());
        if rt.disabled {
            return;
        }
        if std::mem::take(&mut rt.result_due) {
            read_install_result(rt);
        }
        if rt.check_note.get().is_none()
            && let Some(data) = app.session.prefs_path.as_deref().and_then(std::path::Path::parent)
        {
            let _ = rt.check_note.set(crate::release_feed::check_note(data));
        }
        if std::mem::take(&mut rt.check_requested) {
            rt.updater.check_now();
        } else if rt.startup_check {
            // NTMapp: everyone in an office shares GitHub's limit, so a start soon after an answer doesn't ask.
            let note = rt.check_note.get();
            let lately = *rt
                .checked_lately
                .get_or_insert_with(|| note.is_some_and(|file| crate::release_feed::checked_lately(file, env!("CARGO_PKG_VERSION"), craft::update::now())));
            if lately {
                rt.updater.read_last_update();
            } else {
                rt.updater.check_at_start();
            }
        }
        rt.updater.tick(ctx);
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (app, ctx);
}

pub(crate) fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if app.updates_rt.disabled {
            return;
        }
        let ctx = &ui.ctx().clone();
        // The restart helper is scheduled before the app closes, so no update starts over unsaved work.
        let clean = !app.session.is_dirty();
        let rt = &mut app.updates_rt;
        // NTMapp: why the last update failed is read first; the prompt that offers it again waits for that window.
        let action = if matches!(rt.install, Some(Install::Failed { .. })) { Action::None } else { rt.updater.run(&mut rt.dialogs, clean) };
        let status = rt.status_override.as_ref().unwrap_or_else(|| rt.updater.status());
        rt.manual_window_open = result_window_open(rt.manual_window_open, status, rt.check_requested);
        sync_check_dialog(rt);
        // Whether this copy installs a release itself is read once, when the first prompt shows.
        if rt.installable.is_none() && rt.updater.prompt_open() {
            rt.installable = Some(crate::updates_install::this_copy());
        }
        let words = rt.installable.as_ref().and_then(Option::as_ref).map(|_| download_and_install_words());
        // Production's update dialogs stood their buttons at the end edge, the main one filled.
        craft::ui::runtime::env::with_env(
            ui,
            |overrides| {
                overrides.values.set(craft::ui::sections::DialogFooterLook::End);
                if let Some(words) = words {
                    overrides.words = Some(craft::ui::runtime::env::WordsOverride::Overlay(words));
                }
            },
            |ui| rt.dialogs.run(ui),
        );
        if let Some(result) = rt.dialogs.take::<UpdateCheckDialog>() {
            match result.ok() {
                Some(CheckChoice::CheckAgain | CheckChoice::CheckNow) => rt.check_requested = true,
                // The next pass's `run` asks the window to close once nothing is unsaved.
                Some(CheckChoice::RestartToUpdate) => {
                    rt.updater.restart_to_update();
                    ctx.request_repaint();
                }
                // OK, Esc and the close box: a held status goes, else the updater's.
                _ => {
                    rt.manual_window_open = false;
                    if rt.status_override.take().is_none() {
                        rt.updater.dismiss_status();
                    }
                }
            }
        }
        // The dialogs' release-notes links go through `Cx::open_url` into the frame's open
        // requests, which `links::drain_open_requests` runs; only the updater's own action is
        // handed over here.
        match action {
            Action::OpenUrl(url) => {
                // Download of the release the prompt offered: installed from the app where this copy can
                // (Download and Install), else its package in the browser, not its page.
                match app.updates_rt.updater.available().filter(|r| r.html_url == url).cloned() {
                    Some(release) => {
                        let copy = app.updates_rt.installable.clone().flatten();
                        match copy.map(|copy| crate::updates_install::plan(&release, &copy)) {
                            Some(Ok(plan)) => start_install(&mut app.updates_rt, ctx, plan, download_url(&release), clean),
                            Some(Err(crate::updates_install::Refusal::NoPackage(reason))) => {
                                log::warn!("the update can't be installed from the app ({reason}); it downloads in the browser");
                                crate::links::open(app, ctx, &download_url(&release));
                            }
                            Some(Err(crate::updates_install::Refusal::Refused(reason))) => {
                                log::warn!("the update can't be installed from the app: {reason}");
                                app.updates_rt.install = Some(Install::Failed { reason, fallback: download_url(&release) });
                            }
                            None => crate::links::open(app, ctx, &download_url(&release)),
                        }
                    }
                    None => crate::links::open(app, ctx, &url),
                }
            }
            Action::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            _ => {}
        }
        install_dialog(app, ui);
    }

    #[cfg(target_arch = "wasm32")]
    if app.updates_rt.manual_window_open {
        use craft::ui::contract::Bind;
        use craft::ui::dialog::Prompt;
        use craft::ui::sections::{DialogRole, FooterButton};

        let mut still_open = true;
        let shown = Prompt::new(tl!("FilmCraft Updates"), tl!("Update check is not supported in the web browser."))
            .automation_key("updates.unsupported")
            .opened(Bind::bound(&mut still_open))
            .answers([FooterButton::new(tl!("OK"), DialogRole::Accept)])
            .show(ui);
        if shown.picked.is_some() || shown.closed.is_some() || !still_open {
            app.updates_rt.manual_window_open = false;
        }
    }
}

/// The prompt's Download button as Download and Install, for a copy that installs a release itself.
#[cfg(not(target_arch = "wasm32"))]
fn download_and_install_words() -> craft::i18n::WordRows {
    craft::i18n::WordRows::new().row(craft::i18n::Word::keyed("updateDialog.download", "Download"), tl!("Download and Install"))
}

/// Download and Install picked in the prompt: with unsaved work it asks for a save first and downloads
/// nothing; else the package downloads on a thread of its own while the dialog shows its progress.
#[cfg(not(target_arch = "wasm32"))]
fn start_install(rt: &mut Runtime, ctx: &egui::Context, plan: crate::updates_install::Plan, fallback: String, clean: bool) {
    use std::sync::{Arc, Mutex};
    if !clean {
        rt.install = Some(Install::SaveFirst);
        return;
    }
    let stop = Arc::new(craft::update::Stop::default());
    let progress = Arc::new(Mutex::new(crate::updates_install::Progress::default()));
    let (tx, done) = std::sync::mpsc::channel();
    let (thread_stop, thread_progress, thread_plan, repaint) = (stop.clone(), progress.clone(), plan.clone(), ctx.clone());
    let spawned = std::thread::Builder::new().name("update-download".into()).spawn(move || {
        let fetch = || {
            let work = crate::updates_install::work_dir();
            std::fs::create_dir_all(&work).map_err(|e| crate::updates_install::download_failed(&e.to_string()))?;
            let file = crate::updates_install::download(&thread_plan, &work, &thread_stop, &mut |now| {
                if let Ok(mut shown) = thread_progress.lock() {
                    *shown = now;
                }
                repaint.request_repaint();
            })?;
            Ok((file, work))
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(fetch)).unwrap_or_else(|panic| {
            let why = panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default();
            Err(crate::updates_install::download_failed(&why))
        });
        let _ = tx.send(result);
        repaint.request_repaint();
    });
    rt.install = Some(match spawned {
        Ok(_) => Install::Downloading(Box::new(Download { plan, fallback, stop, progress, done, cancelling: false })),
        Err(e) => Install::Failed { reason: crate::updates_install::download_failed(&e.to_string()), fallback },
    });
}

/// Shows the Download and Install dialog and moves it on: a finished download either waits for unsaved
/// work to be saved or hands the update to the helper and closes the app.
#[cfg(not(target_arch = "wasm32"))]
fn install_dialog(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
    use craft::ui::dialog::Prompt;
    use craft::ui::display::{Progress, Shade, Text};
    use craft::ui::runtime::overlay::CloseReason;
    use craft::ui::sections::{DialogRole, FooterButton};
    use craft::ui::style::TypeRole;

    let clean = !app.session.is_dirty();
    let ctx = ui.ctx().clone();
    let rt = &mut app.updates_rt;
    let Some(state) = rt.install.take() else { return };
    let app_name = ntm_brand::editor::PRODUCT;
    let mut open = true;
    let next = match state {
        Install::Downloading(mut d) => match d.done.try_recv() {
            Ok(Ok((file, work))) if !d.cancelling => match crate::updates_install::helper_job(&d.plan, file, work) {
                Ok(job) if clean => {
                    rt.helper = Some(job);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    Some(Install::Closing)
                }
                Ok(_) => Some(Install::SaveFirst),
                Err(reason) => Some(Install::Failed { reason, fallback: d.fallback }),
            },
            Ok(Err(reason)) if !d.cancelling => {
                let reason = if reason == craft::update::protocol::PAUSED {
                    tl!("The connection was lost. Try again later; the part already downloaded is kept.").to_owned()
                } else {
                    reason
                };
                Some(Install::Failed { reason, fallback: d.fallback })
            }
            Ok(_) => None,
            Err(e @ std::sync::mpsc::TryRecvError::Disconnected) => {
                Some(Install::Failed { reason: crate::updates_install::download_failed(&e.to_string()), fallback: d.fallback })
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                let now = d.progress.lock().map(|p| *p).unwrap_or_default();
                let mb = |bytes: u64| format!("{:.1}", bytes as f64 / 1_000_000.0);
                let total = if now.total > 0 { now.total } else { d.plan.asset.size };
                let fraction = if total > 0 { (now.done as f64 / total as f64).clamp(0.0, 1.0) as f32 } else { 0.0 };
                let reading = tlf!("{done} MB of {total} MB", done = mb(now.done), total = mb(total));
                let status = if d.cancelling {
                    tl!("Cancelling…").to_owned()
                } else if now.reconnecting {
                    tl!("The connection was lost. Trying again…").to_owned()
                } else {
                    tl!("It is checked against the release's checksums before anything is installed.").to_owned()
                };
                // A copy installed for everyone needs an administrator's yes from Windows before it installs.
                let everyone =
                    d.plan.copy.kind == crate::updates_install::Kind::Msi && d.plan.copy.scope == Some(craft::update::msi_context::MsiScope::PerMachine);
                let answer = if d.cancelling {
                    FooterButton::new(tl!("Cancelling…"), DialogRole::Cancel).key("stopping").enabled(false)
                } else {
                    FooterButton::new(tl!("Cancel"), DialogRole::Cancel).key("cancel")
                };
                let shown = Prompt::new(tl!("Download and Install"), tlf!("Downloading {app} {version}…", app = app_name, version = d.plan.version))
                    .automation_key("updateInstall")
                    .opened(Bind::bound(&mut open))
                    .extras(|ui| {
                        // named with the reading under it, which is what automation and a screen reader are told
                        Progress::new(fraction).sizing(Sizing::FillWidth).automation_key("updateInstall.progress").label(reading.clone()).show(ui);
                        Text::new(reading.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
                        Text::new(status.clone()).shade(Shade::Muted).show(ui);
                        if everyone {
                            Text::new(tl!("Windows will ask for permission, because the app is installed for everyone.").to_owned())
                                .shade(Shade::Muted)
                                .show(ui);
                        }
                    })
                    .answers([answer])
                    .show(ui);
                let asked = !matches!(shown.closed, Some(CloseReason::Outside | CloseReason::FocusLeft(_)));
                if (shown.picked.is_some() || shown.closed.is_some()) && asked && !d.cancelling {
                    d.stop.cancel();
                    d.cancelling = true;
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                Some(Install::Downloading(d))
            }
        },
        Install::Failed { reason, fallback } => {
            let shown = Prompt::new(tl!("The update couldn't be installed"), reason.clone())
                .paragraph(tl!("You can download the update in your browser instead."))
                .automation_key("updateInstall")
                .opened(Bind::bound(&mut open))
                .answers([
                    FooterButton::new(tl!("Download in Browser"), DialogRole::Other).key("browser"),
                    FooterButton::new(tl!("OK"), DialogRole::Accept).key("ok"),
                ])
                // NTMapp: Escape and the close box only close it; without this they would answer Download in Browser.
                .escape(DialogRole::Accept)
                .show(ui);
            match shown.picked {
                Some(0) => {
                    crate::links::open(app, &ctx, &fallback);
                    None
                }
                Some(_) => None,
                None if shown.closed.is_some() || !open => None,
                None => Some(Install::Failed { reason, fallback }),
            }
        }
        Install::SaveFirst => {
            let shown = Prompt::new(tl!("Download and Install"), tl!("Save or close your open work first; the update restarts the app."))
                .automation_key("updateInstall")
                .opened(Bind::bound(&mut open))
                .answers([FooterButton::new(tl!("OK"), DialogRole::Accept).key("ok")])
                .show(ui);
            (shown.picked.is_none() && shown.closed.is_none() && open).then_some(Install::SaveFirst)
        }
        Install::Closing => {
            let shown = Prompt::new(tl!("Download and Install"), tlf!("The update installs once {app} has closed, and {app} opens again.", app = app_name))
                .automation_key("updateInstall")
                .opened(Bind::bound(&mut open))
                .answers([FooterButton::new(tl!("OK"), DialogRole::Accept).key("ok")])
                .show(ui);
            (shown.picked.is_none() && shown.closed.is_none() && open).then_some(Install::Closing)
        }
    };
    app.updates_rt.install = next;
}

/// At the desktop app's start: what the last Download and Install came to, from the files its helper left,
/// which are read once and removed. A success shows in the check result dialog. A failure shows in the window of
/// a failed download, with the way to the browser; it names the log.
///
/// NTMapp: a failure doesn't go to the check result dialog, which closes as soon as the check at start finds
/// the release again: the reason was gone before it could be read.
#[cfg(not(target_arch = "wasm32"))]
fn read_install_result(rt: &mut Runtime) {
    use crate::updates_install::Outcome;
    let work = crate::updates_install::work_dir();
    if crate::updates_install::helper_works(&work, craft::update::now(), crate::updates_install::process_runs) {
        log::info!("the update helper is still at work");
        return;
    }
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(std::path::Path::parent) {
        crate::updates_install::remove_replaced(dir);
    }
    let Some((outcome, fallback)) = crate::updates_install::take_last_update(&work, env!("CARGO_PKG_VERSION")) else { return };
    let app = ntm_brand::editor::PRODUCT;
    let with_log = |text: String, log: &str| if log.is_empty() { text } else { format!("{text} {}", tlf!("The log is at {log}", log)) };
    let reason = match outcome {
        Outcome::Updated { version, restart } => {
            log::info!("the last update installed {version}");
            // Nothing is left to look at: the package, the unpacked files and the logs go.
            let _ = std::fs::remove_dir_all(&work);
            rt.status_override = Some(Status::Updated(if restart { tlf!("{version} (restart Windows to finish)", version) } else { version }));
            return;
        }
        Outcome::InstallerFailed { code, log } => {
            log::warn!("the last update failed: msiexec ended with {code}");
            with_log(tlf!("The installer stopped with code {code}.", code), &log)
        }
        Outcome::Failed { error, log } => {
            log::warn!("the last update failed in its helper");
            with_log(error, &log)
        }
        Outcome::NotClosed => {
            log::warn!("the last update didn't run: the app didn't close in time");
            tlf!("{app} didn't close in time, so nothing was installed.", app)
        }
        Outcome::StillOld { version, running, log } => {
            log::warn!("the last update reported success but {running} still runs");
            with_log(tlf!("The installer finished, but this copy is still {running}, not {version}.", running, version), &log)
        }
        Outcome::Stopped { version } => {
            log::warn!("the last update's helper was stopped before it finished");
            tlf!("The update to {version} was stopped before it finished, probably by security software on this computer.", version)
        }
    };
    rt.install = Some(Install::Failed { reason, fallback });
}

/// Whether the check result dialog shows this frame. It answers Help ▸ Check for Updates until the
/// requested check ends, and it shows whenever the status is not idle: at the first start after an
/// update, the check at start leaves `Updated` or `InstallFailed`. A check that finds a release
/// leaves the status idle and the startup prompt takes over, so the dialog closes then.
#[cfg(not(target_arch = "wasm32"))]
fn result_window_open(open: bool, status: &Status, check_requested: bool) -> bool {
    !matches!(status, Status::Idle) || (open && check_requested)
}

/// Opens the check result dialog on the host while it should show and feeds it the updater's
/// status, or closes it once it should not.
#[cfg(not(target_arch = "wasm32"))]
fn sync_check_dialog(rt: &mut Runtime) {
    use craft::ui::dialog::StackDialog;
    if !rt.manual_window_open {
        if let Some(id) = rt.dialogs.get::<UpdateCheckDialog>().map(StackDialog::id) {
            rt.dialogs.close_by_id(id);
        }
        return;
    }
    let status = rt.status_override.clone().unwrap_or_else(|| rt.updater.status().clone());
    let generation = crate::i18n::generation();
    if let Some(dialog) = rt.dialogs.get_mut::<UpdateCheckDialog>() {
        // The dialog keeps its words as resolved text: after a language change, give the same dialog (status,
        // focus and all) new words.
        if rt.words_generation != generation {
            let old = std::mem::replace(dialog, UpdateCheckDialog::new(env!("CARGO_PKG_VERSION")));
            *dialog = old.words(update_words());
            rt.words_generation = generation;
        }
        dialog.set_status(status);
    } else {
        let mut dialog = UpdateCheckDialog::new(env!("CARGO_PKG_VERSION")).words(update_words());
        dialog.set_status(status);
        rt.dialogs.open(dialog);
        rt.words_generation = generation;
    }
}

/// Starts an update that waits for the app to exit. Called from `on_exit`; dropping the updater
/// does the same, and later calls do nothing.
pub(crate) fn exiting(app: &mut FilmcraftApp) {
    #[cfg(not(target_arch = "wasm32"))]
    app.updates_rt.updater.start_pending_update();
    // A verified Download and Install starts its helper, which waits for this process to end.
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(job) = app.updates_rt.helper.take() {
        match crate::updates_install::start_helper(&job) {
            Ok(()) => log::info!("the update helper started; it installs {} once the app has closed", job.version),
            Err(e) => {
                log::warn!("the update helper couldn't start: {e}");
                crate::updates_install::record_failure(&job, &e);
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Offers `release` and returns once its prompt is open. The updater reads the installed
    /// files for an offer on a thread of its own and does not wake the UI when it answers: each
    /// tick polls for the answer, so the test ticks until the prompt opens, and fails rather than
    /// waits forever if the answer never comes. A copy the launcher manages ignores the offer and
    /// fails the test.
    #[cfg(not(target_arch = "wasm32"))]
    fn offer_and_wait(updater: &mut Updater, release: craft::update::Release) {
        let ctx = egui::Context::default();
        updater.offer(release);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !updater.prompt_open() {
            // `offer`, and the tick that takes the thread's answer, read the launcher's choice: a
            // managed copy opens no prompt, and no further answer would come.
            assert!(updater.managed().is_none(), "the launcher manages this copy, so it ignored the offer");
            assert!(std::time::Instant::now() < deadline, "the offer's inspection never answered");
            std::thread::sleep(std::time::Duration::from_millis(5));
            updater.tick(&ctx);
        }
    }

    /// The updater's messages go through the interface language and fill their placeholders; a text
    /// the catalog lacks stays English.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn translate_follows_the_interface_language() {
        let _english = crate::i18n::English::hold();
        crate::i18n::set_lang(&egui::Context::default(), crate::i18n::code_lang("de").unwrap());
        assert_eq!(translate("{panel} — coming in a later milestone", &[("panel", "Titel")]), "Titel – kommt in einem späteren Meilenstein");
        let missing = "The update could not be installed: {reason}";
        assert_eq!(translate(missing, &[("reason", "disk full")]), "The update could not be installed: disk full");
        assert!(update_texts().contains(&"Check for Updates…"));
    }

    /// The texts the check result dialog paints for an installed 1.2.3 that is up to date, in the language set.
    #[cfg(not(target_arch = "wasm32"))]
    fn up_to_date_texts() -> Vec<String> {
        fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, out)),
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default(), &ctx);
        let mut dialog = UpdateCheckDialog::new("1.2.3").words(update_words());
        dialog.set_status(Status::UpToDate);
        app.updates_rt.dialogs.open(dialog);
        crate::framework::install_headless(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let mut shown = Vec::new();
        for _ in 0..2 {
            crate::framework::before_input(&ctx, &mut app);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.updates_rt.dialogs.run(ui));
            output.textures_delta.clear();
            shown = Vec::new();
            output.shapes.iter().for_each(|clipped| texts(&clipped.shape, &mut shown));
        }
        shown
    }

    /// The check result dialog's title and its up-to-date message in French come from the rows the
    /// catalog already has under other keys, with the dialog's own values filled in.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn up_to_date_dialog_is_french() {
        let _english = crate::i18n::English::hold();
        crate::i18n::set_lang(&egui::Context::default(), crate::i18n::code_lang("fr").unwrap());
        let shown = up_to_date_texts();
        assert!(shown.iter().any(|text| text == "Rechercher les mises à jour"), "title in French: {shown:?}");
        assert!(
            shown.iter().any(|text| text.contains("est actuellement la version la plus récente disponible") && text.contains("1.2.3")),
            "message in French: {shown:?}"
        );
        assert!(!shown.iter().any(|text| text.contains("is the newest version")), "no English left: {shown:?}");
    }

    /// NTMapp: with this build's product names on, as in the running app, the English message keeps the dialog's own
    /// wording (a row that only had the name put in is no translation), and the French one names the product too.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn up_to_date_dialog_names_the_product() {
        // the switch holds for the whole process, which this test has to itself under cargo nextest
        if std::env::var_os("NEXTEST").is_none() {
            eprintln!("skipped: run with cargo nextest");
            return;
        }
        crate::i18n::show_product_names();
        let _english = crate::i18n::English::hold();
        let product = ntm_brand::editor::PRODUCT;
        let english = up_to_date_texts();
        assert!(english.iter().any(|text| *text == format!("{product} 1.2.3 is the newest version.")), "{english:?}");
        crate::i18n::set_lang(&egui::Context::default(), crate::i18n::code_lang("fr").unwrap());
        let french = up_to_date_texts();
        assert!(french.iter().any(|text| text.contains(product) && text.contains("la plus récente") && text.contains("1.2.3")), "{french:?}");
        assert!(!english.iter().chain(&french).any(|text| text.contains(ntm_brand::upstream::EDITOR)), "{english:?} {french:?}");
    }

    /// A language change while the check dialog is open gives it the new language's words and keeps its status.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn open_check_dialog_follows_a_language_change() {
        let _english = crate::i18n::English::hold();
        let ctx = egui::Context::default();
        let mut rt = Runtime { manual_window_open: true, status_override: Some(Status::UpToDate), ..Runtime::default() };
        crate::i18n::set_lang(&ctx, crate::i18n::code_lang("fr").unwrap());
        sync_check_dialog(&mut rt);
        let french = rt.words_generation;
        crate::i18n::set_lang(&ctx, crate::i18n::code_lang("de").unwrap());
        sync_check_dialog(&mut rt);
        assert_ne!(rt.words_generation, french, "the words were resolved again");
        assert!(rt.dialogs.get::<UpdateCheckDialog>().is_some(), "same dialog stays open");
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn update_notes_link_reaches_the_desktop_host() {
        use craft::ui::runtime::open::OpenRequest;
        let ctx = egui::Context::default();
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default(), &ctx);
        let url = "https://github.com/storytold/filmcraft/releases/tag/v99.0.0";
        offer_and_wait(
            &mut app.updates_rt.updater,
            craft::update::Release { tag: "v99.0.0".into(), version: craft::update::parse_version("99.0.0"), html_url: url.into(), ..Default::default() },
        );
        crate::framework::install_headless(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let frame = |app: &mut FilmcraftApp, events| {
            crate::framework::before_input(&ctx, app);
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), events, ..Default::default() },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            output
        };
        frame(&mut app, vec![]);
        let output = frame(&mut app, vec![]);
        let link = craft::update::stack_dialogs::UpdateWords::default().whats_new.as_str().to_owned();
        fn position(shape: &egui::Shape, link: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| position(shape, link)),
                egui::Shape::Text(t) if t.galley.text() == link => Some(t.pos + t.galley.rect.center().to_vec2()),
                _ => None,
            }
        }
        let at = output.shapes.iter().find_map(|shape| position(&shape.shape, &link)).expect("update notes link");
        frame(&mut app, vec![egui::Event::PointerMoved(at)]);
        // Each `frame` starts with `before_input`, which takes the previous frame's output and
        // drains it: the click's request is still unread right after its own frame, and no
        // later frame runs, so nothing is opened for real.
        frame(&mut app, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        frame(&mut app, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        let opened: Vec<Option<String>> = craft::ui::runtime::frame::take_output(&ctx)
            .opened
            .into_iter()
            .map(|request| match request {
                OpenRequest::Url { url, .. } => Some(url),
                _ => None,
            })
            .collect();
        assert_eq!(opened, [Some(url.to_string())]);
    }

    /// A copy that installs releases itself offers Download and Install in the prompt. With unsaved work,
    /// picking it asks for a save first and downloads nothing.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn download_and_install_asks_for_a_save_first() {
        use crate::updates_install::{Installable, Kind};
        let _english = crate::i18n::English::hold();
        let ctx = egui::Context::default();
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default(), &ctx);
        app.session.execute("file.openDemoProject", serde_json::json!({})).unwrap();
        app.session.execute("sequence.addTracks", serde_json::json!({"video": 1})).unwrap();
        assert!(app.session.is_dirty());
        app.updates_rt.installable = Some(Some(Installable { kind: Kind::Portable, exe: std::path::PathBuf::from("app.exe"), scope: None }));
        let repo = crate::UPDATE_APP.repo;
        let tag = format!("{}v99.0.0", crate::release_feed::TAG_PREFIX);
        let asset =
            |name: String| craft::update::Asset { url: format!("https://github.com/{repo}/releases/download/{tag}/{name}"), name, size: 10, sha256: None };
        offer_and_wait(
            &mut app.updates_rt.updater,
            craft::update::Release {
                tag: tag.clone(),
                version: craft::update::parse_version("99.0.0"),
                html_url: format!("https://github.com/{repo}/releases/tag/{tag}"),
                assets: vec![asset(format!("{}-99.0.0-windows-x64-portable.zip", ntm_brand::editor::EXE)), asset("SHA256SUMS.txt".into())],
                ..Default::default()
            },
        );
        crate::framework::install_headless(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        fn texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, out)),
                egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), t.pos + t.galley.rect.center().to_vec2())),
                _ => {}
            }
        }
        let frame = |app: &mut FilmcraftApp, events| {
            crate::framework::before_input(&ctx, app);
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), events, ..Default::default() },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            let mut shown = Vec::new();
            output.shapes.iter().for_each(|clipped| texts(&clipped.shape, &mut shown));
            shown
        };
        frame(&mut app, vec![]);
        let shown = frame(&mut app, vec![]);
        let at = shown.iter().find(|(text, _)| text == "Download and Install").map(|(_, at)| *at).unwrap_or_else(|| panic!("the button: {shown:?}"));
        assert!(!shown.iter().any(|(text, _)| text == "Download"), "the plain Download is renamed: {shown:?}");
        frame(&mut app, vec![egui::Event::PointerMoved(at)]);
        frame(&mut app, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
        frame(&mut app, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
        let mut shown = Vec::new();
        for _ in 0..3 {
            shown = frame(&mut app, vec![]);
        }
        assert!(matches!(app.updates_rt.install, Some(Install::SaveFirst)), "no download starts over unsaved work");
        assert!(shown.iter().any(|(text, _)| text.contains("Save or close your open work first")), "{shown:?}");
        assert!(app.updates_rt.helper.is_none());
    }

    /// NTMapp: Escape on a failed update closes the window. It answered Download in Browser before.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn escape_closes_a_failed_update_without_the_browser() {
        let _english = crate::i18n::English::hold();
        let ctx = egui::Context::default();
        let mut app = FilmcraftApp::new(filmcraft_engine::Session::default(), &ctx);
        app.updates_rt.install = Some(Install::Failed { reason: "disk full".into(), fallback: "https://github.com/".into() });
        crate::framework::install_headless(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let frame = |app: &mut FilmcraftApp, events| {
            crate::framework::before_input(&ctx, app);
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), events, ..Default::default() },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
        };
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        assert!(app.updates_rt.install.is_some(), "the window waits for an answer");
        let escape = |pressed| egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(&mut app, vec![escape(true)]);
        // The answer's own frame is the last one that runs: a link it asked for is still unread here, and is not opened.
        if app.updates_rt.install.is_some() {
            frame(&mut app, vec![escape(false)]);
        }
        assert!(app.updates_rt.install.is_none(), "Escape closes it");
        assert!(craft::ui::runtime::frame::take_output(&ctx).opened.is_empty(), "and opens no link");
    }

    /// Every status but Idle opens the result dialog by itself; Idle keeps it open only while a
    /// requested check is still queued.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn result_window_shows_every_status_but_idle() {
        let shown = [
            Status::Checking,
            Status::UpToDate,
            Status::Failed("offline".into()),
            Status::Installing,
            Status::Ready,
            Status::Managed,
            Status::Updated("1.2.3".into()),
            Status::InstallFailed("access denied".into()),
        ];
        for status in &shown {
            assert!(result_window_open(false, status, false), "{status:?} opens the dialog without a requested check");
        }
        assert!(!result_window_open(false, &Status::Idle, false));
        assert!(!result_window_open(true, &Status::Idle, false), "a check that found a release closes it");
        assert!(result_window_open(true, &Status::Idle, true), "a queued check keeps it open");
        assert!(!result_window_open(false, &Status::Idle, true), "a queued check does not open it");
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod nightly_tests {
    /// A Nightly build is updated by ArtCraft Launcher: the stable updater must not run, and a
    /// manual check says so instead of offering a release from another channel.
    #[test]
    fn a_nightly_app_never_asks_the_stable_updater() {
        let mut app = crate::FilmcraftApp::new(filmcraft_engine::Session::default(), &egui::Context::default());
        app.set_startup_update_check(true);
        app.disable_updates();
        assert!(super::check(&mut app).unwrap_err().contains("ArtCraft Launcher"));
    }
}
