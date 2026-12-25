//! NTMapp: how the Export page and Quick Export start an export (upstream issue #2793). One that
//! would replace files asks first, and one that is refused or fails says why in a message of its
//! own: the status line is cleared after a few seconds, and an export often ends when nobody looks.
//! Exports run over the control channel, MCP or the CLI don't come through here: they replace files
//! without a question.
//!
//! Automation ids: `export.replace` (`.ok`, `.cancel`) and `export.failed` (`.ok`).

use craft::ui::dialog::{PromptChoice, StandardPrompt};
use serde_json::Value;

use crate::FilmcraftApp;
use crate::panels::dialogs::host;

/// What is under way of the exports started here.
#[derive(Clone, Debug, Default)]
pub(crate) struct Started {
    /// The open question, which holds its export as a [`Held`].
    question: Option<egui::Id>,
    /// The file the save dialog has asked about already.
    pub(super) asked: Option<String>,
    /// The exports that have not ended yet.
    jobs: Vec<u64>,
}

/// The export a question is about: the engine command and its parameters.
struct Held(&'static str, Value);

/// Run the export `command`, after a question when it would replace files that are there.
pub(super) fn start(app: &mut FilmcraftApp, ctx: &egui::Context, command: &'static str, params: Value) {
    let asked = app.ui.export.started.asked.take();
    let name = |path: &String| std::path::Path::new(path).file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
    let files = filmcraft_engine::export_tools::replaces(&app.session, command, &params);
    // on Windows a player that still shows the last export keeps it from being replaced; a long
    // sequence is not asked about still by still
    let held = files.iter().take(8).find(|file| filmcraft_export::is_held(file));
    let prompt = match (held, files.as_slice()) {
        (_, []) => return run(app, ctx, command, params),
        (Some(file), _) => StandardPrompt::replace_file(name(file), None).message(tlf!(
            "“{name}” already exists and is open in another program, such as a player. Close it there, then choose Replace. If it stays open, the new export is saved beside it under another name.",
            name = name(file)
        )),
        (None, [file]) if asked.as_ref() == Some(file) => return run(app, ctx, command, params),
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
    let prompt = prompt.automation_key("export.replace").instance("export.replace").tag(Held(command, params));
    app.ui.export.started.question = Some(host(ctx).with(|host| host.open(prompt)));
}

fn run(app: &mut FilmcraftApp, ctx: &egui::Context, command: &'static str, params: Value) {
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
            failed(ctx, e.to_string());
        }
    }
}

fn failed(ctx: &egui::Context, why: String) {
    let prompt = StandardPrompt::custom(crate::i18n::named(&why).into_owned())
        .title(tl!("Export failed"))
        .button(PromptChoice::Proceed, tl!("OK"))
        .automation_key("export.failed")
        .instance("export.failed");
    host(ctx).with(|host| host.open(prompt));
}

/// Take the question's answer, and tell of the exports that have failed since the last pass.
pub(crate) fn poll(app: &mut FilmcraftApp, ctx: &egui::Context) {
    if let Some(id) = app.ui.export.started.question
        && let Some(result) = host(ctx).with(|host| host.take_by_id::<StandardPrompt>(id))
    {
        app.ui.export.started.question = None;
        if let Some(mut answer) = result.ok()
            && let Some(Held(command, params)) = answer.take_tag()
        {
            if answer.choice == PromptChoice::Proceed {
                run(app, ctx, command, params);
            } else if command == "export.quick" {
                // back to where another name can be typed
                app.ui.export.quick_open = true;
            }
        }
    }
    for id in std::mem::take(&mut app.ui.export.started.jobs) {
        let Some(job) = app.session.jobs.iter().find(|job| job.id == id) else { continue };
        let result = job.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match result {
            None => app.ui.export.started.jobs.push(id),
            Some(Err(why)) if why != crate::jobs::CANCELLED => failed(ctx, why),
            Some(_) => {}
        }
    }
}
