//! NTMapp: how the Export page and Quick Export start an export (upstream issue #2793). One that
//! would show "Media offline" slates or replace files asks first. A job of the window that is refused
//! or fails (an export, a preview render, proxies) says why in a message of its own, and so does one
//! whose footage was offline or damaged: the status line is cleared after a few seconds, and a long
//! job often ends when nobody looks.
//! Exports run over the control channel, MCP or the CLI don't come through here: they start without a
//! question, and their result says the same.
//!
//! Automation ids: `export.offline` and `export.replace` (`.ok`, `.cancel`), `export.failed` and
//! `export.notes` (`.ok`).

use std::collections::BTreeSet;

use craft::ui::dialog::{PromptChoice, StandardPrompt};
use filmcraft_engine::JobKind;
use filmcraft_engine::export_tools::{QueueStatus, footage_notes};
use serde_json::Value;

use crate::FilmcraftApp;
use crate::panels::dialogs::host;

/// How many lines a message lists; the Events panel has them all.
const LINES: usize = 10;

/// What is under way of the exports started here, and of the other jobs the window tells the end of.
#[derive(Clone, Debug, Default)]
pub(crate) struct Started {
    /// The open question, which holds its export as a [`Held`].
    question: Option<egui::Id>,
    /// The file the save dialog has asked about already.
    pub(super) asked: Option<String>,
    /// The jobs that have not ended yet.
    jobs: Vec<u64>,
    /// The highest id of a job looked at.
    last_job: u64,
    /// The exports of the queue whose end was told, each with the job that ran it.
    queue: BTreeSet<(u64, Option<u64>)>,
    /// What ended and is not told yet.
    ended: Vec<Ended>,
    message: Option<egui::Id>,
}

impl Started {
    /// The queue's export `item` is tried again: its end is told anew, though one refused as it starts
    /// has no job to tell the tries apart by.
    pub(super) fn retried(&mut self, item: u64) {
        self.queue.retain(|(told, _)| *told != item);
    }
}

/// A job that failed, or whose footage was not all there.
#[derive(Clone, Debug)]
struct Ended {
    kind: JobKind,
    failed: bool,
    /// The job by its name, and why it failed or what footage was missing.
    lines: Vec<String>,
}

/// The export a question is about: the engine command, its parameters, and the file the save dialog
/// has asked about.
struct Held {
    command: &'static str,
    params: Value,
    asked: Option<String>,
    /// The question was about offline media: the one about files to replace is still to come.
    offline: bool,
}

/// Run the export `command`, after a question when footage it shows is offline, and one when it would
/// replace files that are there.
pub(super) fn start(app: &mut FilmcraftApp, ctx: &egui::Context, command: &'static str, params: Value) {
    let asked = app.ui.export.started.asked.take();
    let offline = filmcraft_engine::export_tools::offline_in_export(&app.session, command, &params);
    let message = match offline.as_slice() {
        [] => return replace(app, ctx, command, params, asked),
        [one] => tlf!("“{name}” is offline. The export would show the Media offline picture in its place, or be silent.", name = one.name),
        many => tlf!("{n} files in this export are offline. It would show the Media offline picture in their place, or be silent.", n = many.len()),
    };
    let prompt = StandardPrompt::custom(message)
        .title(tl!("Media offline"))
        .lines(shortened(offline.into_iter().map(|o| if o.path.is_empty() { o.name } else { o.path }).collect()))
        .button(PromptChoice::Proceed, tl!("Export Anyway"))
        .button(PromptChoice::Cancel, tl!("Cancel"));
    ask(app, ctx, prompt, "export.offline", Held { command, params, asked, offline: true });
}

/// Run the export `command`, after a question when it would replace files that are there.
fn replace(app: &mut FilmcraftApp, ctx: &egui::Context, command: &'static str, params: Value, asked: Option<String>) {
    let name = |path: &String| std::path::Path::new(path).file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
    let files = filmcraft_engine::export_tools::replaces(&app.session, command, &params);
    // on Windows a player that still shows the last export keeps it from being replaced; a long
    // sequence is not asked about still by still
    let held = files.iter().take(8).find(|file| filmcraft_export::is_held(file));
    let prompt = match (held, files.as_slice()) {
        (_, []) => return run(app, command, params),
        (Some(file), _) => StandardPrompt::replace_file(name(file), None).message(tlf!(
            "“{name}” already exists and is open in another program, such as a player. Close it there, then choose Replace. If it stays open, the new export is saved beside it under another name.",
            name = name(file)
        )),
        (None, [file]) if asked.as_ref() == Some(file) => return run(app, command, params),
        (None, [file]) => StandardPrompt::replace_file(name(file), None),
        (None, [file, other]) => StandardPrompt::replace_file(name(file), None).message(tlf!(
            "“{name}” and “{other}” already exist. Replace them?",
            name = name(file),
            other = name(other)
        )),
        (None, [file, others @ ..]) => StandardPrompt::replace_file(name(file), None).message(tlf!(
            "“{name}” and {n} more files already exist. Replace them?",
            name = name(file),
            n = others.len()
        )),
    };
    ask(app, ctx, prompt, "export.replace", Held { command, params, asked, offline: false });
}

fn ask(app: &mut FilmcraftApp, ctx: &egui::Context, prompt: StandardPrompt, key: &'static str, held: Held) {
    let prompt = prompt.automation_key(key).instance(key).tag(held);
    app.ui.export.started.question = Some(host(ctx).with(|host| host.open(prompt)));
}

fn run(app: &mut FilmcraftApp, command: &'static str, params: Value) {
    match app.session.execute(command, params) {
        Ok(v) => {
            let path = v["path"].as_str().unwrap_or("");
            app.ui.status = match command {
                "export.queue.add" => tl!("Added to the export queue").into(),
                "export.quick" => tlf!("Quick Export: {path}", path = path),
                _ => tlf!("Exporting {path}", path = path),
            };
            app.ui.export.started.jobs.extend(v["job"].as_u64());
        }
        Err(e) => {
            app.ui.status = e.to_string();
            app.ui.export.started.ended.push(Ended { kind: JobKind::Export, failed: true, lines: vec![e.to_string()] });
        }
    }
}

/// `lines` as a message lists them.
fn shortened(mut lines: Vec<String>) -> Vec<craft::ui::runtime::env::Label> {
    let more = lines.len().saturating_sub(LINES);
    if more > 0 {
        lines.truncate(LINES);
        lines.push(tlf!("and {n} more", n = more));
    }
    lines.into_iter().map(Into::into).collect()
}

/// Take the question's answer, and tell of the jobs that have ended badly since the last pass.
pub(crate) fn poll(app: &mut FilmcraftApp, ctx: &egui::Context) {
    if let Some(id) = app.ui.export.started.question
        && let Some(result) = host(ctx).with(|host| host.take_by_id::<StandardPrompt>(id))
    {
        app.ui.export.started.question = None;
        if let Some(mut answer) = result.ok()
            && let Some(Held { command, params, asked, offline }) = answer.take_tag()
        {
            if answer.choice != PromptChoice::Proceed {
                // back to where another name can be typed
                app.ui.export.quick_open |= command == "export.quick";
            } else if offline {
                replace(app, ctx, command, params, asked);
            } else {
                run(app, command, params);
            }
        }
    }
    follow_jobs(app);
    follow_queue(app);
    tell(app, ctx);
}

/// Note the end of the exports started here, and of every preview render and media job.
fn follow_jobs(app: &mut FilmcraftApp) {
    let started = &mut app.ui.export.started;
    let last = started.last_job;
    for job in &app.session.jobs {
        started.last_job = started.last_job.max(job.id);
        let told = matches!(job.kind, JobKind::Preview | JobKind::AudioPreview | JobKind::Media);
        if told && job.id > last && !started.jobs.contains(&job.id) {
            started.jobs.push(job.id);
        }
    }
    for id in std::mem::take(&mut started.jobs) {
        let Some(job) = app.session.jobs.iter().find(|job| job.id == id) else { continue };
        let result = job.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let name = crate::i18n::t(&job.label);
        match result {
            None => started.jobs.push(id),
            Some(Err(why)) if why != crate::jobs::CANCELLED => {
                started.ended.push(Ended { kind: job.kind, failed: true, lines: vec![format!("{name}: {why}")] })
            }
            Some(Err(_)) => {}
            Some(Ok(_)) => started.ended.extend(incomplete(job.kind, footage_notes(&app.session, id), name)),
        }
    }
}

/// Note the end of the queue's exports, whoever queued them: some fail before they have a job.
fn follow_queue(app: &mut FilmcraftApp) {
    let started = &mut app.ui.export.started;
    for item in &app.session.export_queue.items {
        let failed = item.status == QueueStatus::Failed;
        if !(failed || item.status == QueueStatus::Done) || !started.queue.insert((item.id, item.job)) {
            continue;
        }
        if failed {
            let why = item.error.as_deref().unwrap_or_default();
            started.ended.push(Ended { kind: JobKind::Queue, failed, lines: vec![format!("{}: {why}", item.settings.path)] });
        } else if let Some(job) = item.job {
            started.ended.extend(incomplete(JobKind::Queue, footage_notes(&app.session, job), &item.settings.path));
        }
    }
}

fn incomplete(kind: JobKind, notes: Vec<String>, name: &str) -> Option<Ended> {
    (!notes.is_empty()).then(|| Ended { kind, failed: false, lines: std::iter::once(format!("{name}:")).chain(notes).collect() })
}

/// One message for all that ended, once nothing runs any more that holds the window: a queue left to
/// run by itself tells of all its exports at its end.
fn tell(app: &mut FilmcraftApp, ctx: &egui::Context) {
    if let Some(id) = app.ui.export.started.message
        && host(ctx).with(|host| host.take_by_id::<StandardPrompt>(id)).is_some()
    {
        app.ui.export.started.message = None;
    }
    let started = &app.ui.export.started;
    let Some(first) = started.ended.first() else { return };
    if started.message.is_some() || started.question.is_some() || crate::job_dialog::blocks_input(app) {
        return;
    }
    let exports = matches!(first.kind, JobKind::Export | JobKind::QuickExport | JobKind::Queue);
    let failed = started.ended.iter().any(|end| end.failed);
    let title = match (failed, exports) {
        (true, true) => tl!("Export failed"),
        (true, false) => tl!("The job failed"),
        (false, true) => tl!("Exported, but not all footage was good"),
        (false, false) => tl!("Finished, but not all footage was good"),
    };
    let ended = std::mem::take(&mut app.ui.export.started.ended);
    // NTMapp: the engine's own words name the product, not the project it comes from
    let mut lines: Vec<String> = ended.iter().flat_map(|end| &end.lines).map(|line| crate::i18n::named(line).into_owned()).collect();
    let key = if failed { "export.failed" } else { "export.notes" };
    let prompt = StandardPrompt::custom(lines.remove(0)).title(title).lines(shortened(lines)).button(PromptChoice::Proceed, tl!("OK"));
    let prompt = prompt.automation_key(key).instance(key);
    app.ui.export.started.message = Some(host(ctx).with(|host| host.open(prompt)));
}
