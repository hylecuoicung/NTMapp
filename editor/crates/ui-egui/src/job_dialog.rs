//! NTMapp: preview renders (Sequence ▸ Render In to Out, Render Effects In to Out, Render
//! Selection, Render Audio) and exports (Export, Quick Export, the export queue) show their
//! progress in a dialog in the middle of the window, and the editor cannot be used (no clicks
//! behind it, no keys) until the job ends or is cancelled. Upstream shows only the status bar's
//! small progress bar, and editing on while a job ran left people unsure whether it still worked.
//! Quitting meanwhile asks first; Quit stops the job, waits for it to stop, then goes on as a quit
//! does (the unsaved-changes prompt when there are any).
//!
//! Automation ids: `jobDialog.progress` (its label is the percent done and the time left),
//! `jobDialog.cancel`; while a quit is asked, `jobDialog.keepWorking` and `jobDialog.quit`.

use std::sync::atomic::Ordering;

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::dialog::Prompt;
use craft::ui::display::{Progress, Shade, Text};
use craft::ui::runtime::overlay::CloseReason;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::style::TypeRole;
use filmcraft_engine::export_tools::QueueStatus;
use filmcraft_engine::{Job, JobKind};
use serde_json::json;

use crate::FilmcraftApp;

/// How often the percent and the time left change: every frame, the estimate would flicker.
const TEXT_EVERY: f64 = 1.0;
/// How long Quit waits for a cancelled job to stop before it closes anyway.
const STOP_WAIT: f64 = 10.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Render,
    Export,
}

/// The job that holds the editor.
struct Busy {
    job: Job,
    kind: Kind,
    /// An export of the export queue, which Cancel stops with the exports waiting after it.
    queue: bool,
    /// Exports waiting in the queue to start after this one.
    waiting: usize,
}

/// Where a quit asked while a job runs has got to.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Quit {
    #[default]
    None,
    /// Quit or Keep Working is asked.
    Asking,
    /// Quit was chosen: the job was cancelled at this time ([`FilmcraftApp::now`]); the window
    /// closes once it stops.
    Stopping(f64),
    /// The window was asked to close: that request goes through.
    Closing,
}

fn quit_id() -> egui::Id {
    egui::Id::unique("job-dialog-quit")
}

fn quit_state(ctx: &egui::Context) -> Quit {
    ctx.data(|d| d.get_temp(quit_id())).unwrap_or_default()
}

fn set_quit(ctx: &egui::Context, q: Quit) {
    ctx.data_mut(|d| d.insert_temp(quit_id(), q));
}

/// A preview render the engine runs as a job (`previews::render`, `previews::render_audio`).
fn is_preview_render(job: &Job) -> bool {
    matches!(job.kind, JobKind::Preview | JobKind::AudioPreview)
}

fn running(job: &&Job) -> bool {
    !job.progress.finished.load(Ordering::Relaxed)
}

fn busy(app: &FilmcraftApp) -> Option<Busy> {
    let s = &app.session;
    let q = &s.export_queue;
    // every export job the app starts, whichever way, goes through `spawn_export`, which notes it
    // here; a job record that only looks like an export (the control channel's held jobs) is not one
    let job = s.jobs.iter().rev().filter(running).find(|j| is_preview_render(j) || s.export_offline.contains_key(&j.id)).or_else(|| {
        // the export queue between two exports: the one that just ended, until the queue starts the next
        q.is_active().then(|| q.items.iter().filter_map(|i| i.job).max()).flatten().and_then(|id| s.jobs.iter().find(|j| j.id == id)).filter(|j| !running(j))
    })?;
    let kind = if is_preview_render(job) { Kind::Render } else { Kind::Export };
    let queue = kind == Kind::Export && q.items.iter().any(|i| i.job == Some(job.id));
    let waiting = if queue && q.running { q.items.iter().filter(|i| i.status == QueueStatus::Ready).count() } else { 0 };
    Some(Busy { job: job.clone(), kind, queue, waiting })
}

/// Whether the dialog holds the keyboard: shortcuts must not edit the sequence under it.
pub(crate) fn blocks_input(app: &FilmcraftApp) -> bool {
    busy(app).is_some()
}

/// Stop the job: an export of the queue stops with the exports waiting after it.
fn cancel(app: &mut FilmcraftApp, b: &Busy) {
    if b.queue
        && let Err(e) = app.session.execute("export.queue.cancel", json!({}))
    {
        app.ui.status = e.to_string();
    }
    b.job.progress.cancel.store(true, Ordering::Relaxed);
}

/// Keep the keyboard from the editor while a job holds it. The dialog blocks clicks behind it,
/// but panels read keys themselves, not only through shortcuts, so key, text and clipboard events
/// go before any of them sees one. Escape answers Keep Working while a quit is asked, and
/// otherwise cancels a preview render (quick to start again, and the parts already rendered are
/// kept); it never cancels an export, which a stray key must not throw away.
///
/// That question is answered as any dialog is, so while it is asked Enter, Tab and Space pass. And
/// every release passes: the key that started the job is let go while it runs, and a key whose
/// release was kept back counts as held after the job, where its next press is only a repeat, which
/// confirms no dialog.
pub(crate) fn hold_keyboard(app: &mut FilmcraftApp, ctx: &egui::Context, raw: &mut egui::RawInput) {
    let Some(b) = busy(app) else { return };
    let quit = quit_state(ctx);
    let escape = raw.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Escape, pressed: true, .. }));
    raw.events.retain(|e| match e {
        egui::Event::Key { pressed: false, .. } => true,
        egui::Event::Key { key: egui::Key::Enter | egui::Key::Tab | egui::Key::Space, .. } => quit == Quit::Asking,
        egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) | egui::Event::Ime(_) => false,
        _ => true,
    });
    if escape {
        match quit {
            Quit::Asking => set_quit(ctx, Quit::None),
            Quit::None if b.kind == Kind::Render => cancel(app, &b),
            _ => {}
        }
    }
}

/// A request to close the window (the title bar's close button, Alt+F4, the OS) while a job holds
/// the editor: cancelled, and Quit or Keep Working is asked first. Returns whether the close must
/// be cancelled. A scripted quit (`app.quit` over the control channel) does not ask.
pub(crate) fn intercept_quit(app: &FilmcraftApp, ctx: &egui::Context) -> bool {
    if app.quit_confirmed {
        return false;
    }
    match quit_state(ctx) {
        Quit::Closing => {
            set_quit(ctx, Quit::None);
            false
        }
        Quit::Asking | Quit::Stopping(_) => true,
        Quit::None if busy(app).is_some() => {
            set_quit(ctx, Quit::Asking);
            true
        }
        Quit::None => false,
    }
}

fn close_now(ctx: &egui::Context) {
    set_quit(ctx, Quit::Closing);
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

/// "40% · 0:12 left", made again once a second.
fn progress_text(ctx: &egui::Context, job: &Job, now: f64) -> String {
    let id = egui::Id::unique("job-dialog-text");
    // asked every frame though shown once a second: each call is also a reading of the job's speed
    let eta = job.progress.eta();
    let kept: Option<(u64, f64, String)> = ctx.data(|d| d.get_temp(id));
    if let Some((job_id, at, text)) = kept
        && job_id == job.id
        && (at..at + TEXT_EVERY).contains(&now)
    {
        return text;
    }
    let percent = (job.progress.fraction().clamp(0.0, 1.0) * 100.0).floor();
    let text = format!("{percent:.0}%{}", eta.map(crate::panels::left_text).unwrap_or_default());
    ctx.data_mut(|d| d.insert_temp(id, (job.id, now, text.clone())));
    text
}

/// The dialog of the job that holds the editor, or the question a quit asked meanwhile. Called once
/// per frame with the shell body's UI, whatever page shows.
pub fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let now = app.now();
    let state = quit_state(&ctx);
    let Some(b) = busy(app) else {
        match state {
            // the job Quit cancelled has stopped
            Quit::Stopping(_) => close_now(&ctx),
            // it ended on its own while Quit was asked: there is nothing left to ask about
            Quit::Asking => set_quit(&ctx, Quit::None),
            Quit::None | Quit::Closing => {}
        }
        return;
    };
    if let Quit::Stopping(since) = state
        && now - since > STOP_WAIT
    {
        close_now(&ctx);
    }
    // one dialog at a time: the question takes the progress's place until it is answered
    if state == Quit::Asking {
        quit_dialog(app, ui, &b, now);
    } else {
        progress_dialog(app, ui, &b, now);
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(150));
}

fn progress_dialog(app: &mut FilmcraftApp, ui: &mut egui::Ui, b: &Busy, now: f64) {
    let progress = b.job.progress.clone();
    let text = progress_text(ui.ctx(), &b.job, now);
    let status = progress.status.lock().map(|s| s.clone()).unwrap_or_default();
    let cancelling = progress.cancel.load(Ordering::Relaxed);
    let (title, note) = match b.kind {
        Kind::Render => (tl!("Rendering"), tl!("Editing is paused until the render ends. Cancel keeps the parts already rendered.")),
        Kind::Export if b.queue => {
            (tl!("Exporting"), tl!("Editing is paused until the export ends. Cancel stops this export and the exports waiting after it."))
        }
        Kind::Export => (tl!("Exporting"), tl!("Editing is paused until the export ends.")),
    };
    // Once Cancel is pressed the button says the job is stopping, and takes no second press.
    let answer = if cancelling {
        FooterButton::new(tl!("Cancelling…"), DialogRole::Cancel).key("stopping").enabled(false)
    } else {
        FooterButton::new(tl!("Cancel"), DialogRole::Cancel).key("cancel")
    };
    let fraction = progress.fraction().clamp(0.0, 1.0);
    let waiting = b.waiting;
    // The open state is this pass's own, as the framework's job window keeps it: an answer must not leave the
    // dialog closed for the next job.
    let mut open = true;
    let shown = Prompt::new(title, crate::i18n::t(&b.job.label).to_string())
        .automation_key("jobDialog")
        .opened(Bind::bound(&mut open))
        .extras(|ui| {
            if !status.is_empty() {
                Text::new(crate::i18n::t(&status).to_string()).shade(Shade::Muted).show(ui);
            }
            if waiting > 0 {
                Text::new(tlf!("{n} more waiting in the export queue", n = waiting)).shade(Shade::Muted).show(ui);
            }
            // named with the reading under it, which is what automation and a screen reader are told
            Progress::new(fraction).sizing(Sizing::FillWidth).automation_key("jobDialog.progress").label(text.clone()).show(ui);
            Text::new(text.clone()).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
            Text::new(note).shade(Shade::Muted).show(ui);
        })
        .answers([answer])
        .show(ui);
    // The Cancel button stops the job. Escape reaches the dialog only when it did not come from the
    // keyboard (`hold_keyboard` takes that one): it follows the same rule, cancelling a preview render
    // and never an export. A press beside the dialog is not an answer.
    let asked = match shown.closed {
        Some(CloseReason::Escape) => b.kind == Kind::Render,
        Some(CloseReason::Outside | CloseReason::FocusLeft(_)) => false,
        _ => true,
    };
    if shown.picked.is_some() && asked && !cancelling {
        cancel(app, b);
    }
}

fn quit_dialog(app: &mut FilmcraftApp, ui: &mut egui::Ui, b: &Busy, now: f64) {
    let (title, body) = match b.kind {
        Kind::Render => (tl!("Quit while rendering?"), tl!("Previews are still rendering. Quitting stops the render; the parts already rendered are kept.")),
        Kind::Export if b.queue => (
            tl!("Quit while exporting?"),
            tl!("An export is still running. Quitting stops it before its file is finished, and cancels the exports waiting in the queue."),
        ),
        Kind::Export => (tl!("Quit while exporting?"), tl!("An export is still running. Quitting stops it before its file is finished.")),
    };
    let mut open = true;
    // Keep Working is the answer that loses nothing: the accented one, and what the close action gives.
    let shown = Prompt::new(title, body)
        .automation_key("jobDialog")
        .opened(Bind::bound(&mut open))
        .escape(DialogRole::Accept)
        .answers([FooterButton::new(tl!("Quit"), DialogRole::Other).key("quit"), FooterButton::new(tl!("Keep Working"), DialogRole::Accept).key("keepWorking")])
        .show(ui);
    match shown.picked {
        Some(0) => {
            cancel(app, b);
            set_quit(ui.ctx(), Quit::Stopping(now));
        }
        Some(_) => set_quit(ui.ctx(), Quit::None),
        None => {}
    }
}
