//! A recovery entry that failed to load is offered for discarding (#22358). The entry stays on disk
//! when a launch cannot read it, so without a way to remove it the same error came back on every
//! start. The prompt names the document and the error; Discard removes just that entry, Keep leaves
//! it for the next launch.
//!
//! The prompt is a `StandardPrompt` on the dialog host: `ui.inspect` shows it, `ui.dialog.set` with
//! `"choice": "discard"` then `ui.dialog.confirm` discards the entry, and `ui.dialog.cancel` keeps it.
// NTMapp: from upstream #22362 (open there). Ours: Enter keeps the entry, as Escape does.

use craft::ui::dialog::{PromptAnswer, PromptChoice, StandardPrompt};

use super::alerts;
use crate::PhotocraftApp;

/// What the prompt asked about: the recovery entry `key`, of the document called `name`.
pub(crate) struct RecoveryFailed {
    key: String,
    name: String,
}

/// Opens the prompt for the entry `key` (`name`) that failed with `error`. `false` when another prompt
/// is open: the caller asks again later.
pub(crate) fn ask(app: &mut PhotocraftApp, key: &str, name: &str, error: &str) -> bool {
    let message = crate::i18n::fmt(tl!("{name} could not be recovered: {error}"), &[("name", name), ("error", error)]);
    let prompt = StandardPrompt::custom(message)
        .title(tl!("Recovery"))
        .paragraph(tl!("Discard its recovery data? If you keep it, PhotoCraft tries again the next time it starts."))
        .button(PromptChoice::Proceed, tl!("Discard"))
        .button(PromptChoice::Cancel, tl!("Keep"))
        // The prompt comes up on its own while the app starts, and a key meant for something else must not
        // throw away what may be the only copy of the work.
        .default_choice(PromptChoice::Cancel)
        .tag(RecoveryFailed { key: key.to_owned(), name: name.to_owned() });
    alerts::open_prompt(app, prompt).is_ok()
}

/// The `PROMPTS` entry: Discard removes the entry through the recovery service; anything else keeps it.
/// `false` for another family's answer.
pub(crate) fn answer(app: &mut PhotocraftApp, ctx: &egui::Context, answer: &mut PromptAnswer) -> bool {
    let Some(asked) = answer.take_tag::<RecoveryFailed>() else { return false };
    // The next failed entry, if there is one, is asked about in the next frame.
    ctx.request_repaint();
    if answer.choice != PromptChoice::Proceed {
        return true;
    }
    let Some(discard) = app.services.discard_recovery_entry.as_mut() else { return true };
    match discard(&asked.key) {
        Ok(()) => {
            app.ui.status = crate::i18n::fmt(tl!("Discarded the recovery data of {name}"), &[("name", &asked.name)]);
            app.ui.status_error = false;
        }
        Err(error) => {
            let template = "The recovery data of {name} could not be discarded: {error}";
            crate::notices::error(app, crate::i18n::fmt(tl!(template), &[("name", &asked.name), ("error", &error)]));
        }
    }
    true
}
