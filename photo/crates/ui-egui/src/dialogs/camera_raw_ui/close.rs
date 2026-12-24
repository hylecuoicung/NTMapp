//! NTMapp: Cancel, Escape and the window's close button on RAW Develop ask once before the edits of the raws being opened are
//! thrown away (upstream issue #27671); with nothing edited they close it at once, as before. Enter and Escape in the
//! question both keep the edits.
//!
//! The framework's workspace closes in the pass its Cancel arrives in, with its settings, its history and its
//! selection. [`Develop`] holds that close back, so the workspace stays as it is while the question shows. A cancel from
//! outside (`dialogs::cancel`, which the control channel calls) closes without a question.

use craft::imaging::ui::raw_develop::{RawDevelopEvent, RawDevelopResult, RawDevelopWorkspace};
use craft::ui::contract::Bind;
use craft::ui::dialog::{DialogResult, FullWindowWorkspace, PromptAnswer, PromptChoice, StandardPrompt, WorkspaceCx, WorkspacePass, dialog_id};
use craft::ui::runtime::env::Label;
use serde_json::Value;

use super::filmstrip;
use crate::PhotocraftApp;

/// The framework's RAW Develop workspace as this app hosts it.
pub(crate) struct Develop {
    workspace: RawDevelopWorkspace,
    /// The workspace opens raws: its Cancel waits for [`request`].
    holds_cancel: bool,
    /// The user cancelled, and [`request`] has not answered yet.
    cancelled: bool,
}

impl Develop {
    /// `workspace`, whose Cancel waits for the app when it opens raws (`opens_raws`).
    pub(super) fn new(workspace: RawDevelopWorkspace, opens_raws: bool) -> Self {
        Develop { workspace, holds_cancel: opens_raws, cancelled: false }
    }

    /// Whether the user cancelled since the last call.
    pub(super) fn take_cancelled(&mut self) -> bool {
        std::mem::take(&mut self.cancelled)
    }
}

impl std::ops::Deref for Develop {
    type Target = RawDevelopWorkspace;

    fn deref(&self) -> &RawDevelopWorkspace {
        &self.workspace
    }
}

impl std::ops::DerefMut for Develop {
    fn deref_mut(&mut self) -> &mut RawDevelopWorkspace {
        &mut self.workspace
    }
}

impl FullWindowWorkspace for Develop {
    type Source = <RawDevelopWorkspace as FullWindowWorkspace>::Source;
    type Event = RawDevelopEvent;
    type Result = RawDevelopResult;

    const KEY: &'static str = RawDevelopWorkspace::KEY;

    fn show(&mut self, ui: &mut egui::Ui, cx: WorkspaceCx<'_, Self::Source>) -> WorkspacePass<Self::Event, Self::Result> {
        if !self.holds_cancel {
            return self.workspace.show(ui, cx);
        }
        // The workspace writes its close here and not to the host's open state: the next pass shows it open again.
        let mut open = true;
        let mut held = WorkspaceCx::new(cx.source, Bind::bound(&mut open));
        (held.revision, held.hold_ok, held.ok_waits) = (cx.revision, cx.hold_ok, cx.ok_waits);
        let mut pass = self.workspace.show(ui, held);
        if matches!(pass.result, Some(DialogResult::Cancel)) {
            pass.result = None;
            self.cancelled = true;
        }
        pass
    }

    fn json_fields(&self, source: &Self::Source) -> Option<Value> {
        self.workspace.json_fields(source)
    }

    fn set_json_field(&mut self, ctx: &egui::Context, source: &Self::Source, field: &str, value: Value) -> Result<(), String> {
        self.workspace.set_json_field(ctx, source, field, value)
    }

    fn set_json_fields(&mut self, ctx: &egui::Context, source: &Self::Source, fields: &[(String, Value)]) -> Result<(), String> {
        self.workspace.set_json_fields(ctx, source, fields)
    }

    fn confirm(&mut self, ctx: &egui::Context, source: &Self::Source) -> Option<Self::Result> {
        self.workspace.confirm(ctx, source)
    }

    fn ok_failed(&mut self, reason: Label) {
        self.workspace.ok_failed(reason);
    }

    fn closed(&mut self, ctx: &egui::Context) {
        self.workspace.closed(ctx);
    }
}

/// Marks the question, so [`answer`] knows its result.
struct DiscardEdits;

/// The user cancelled RAW Develop while it opens raws: it closes when that loses nothing, else the question opens over it.
pub(super) fn request(app: &mut PhotocraftApp, ctx: &egui::Context) {
    let develop = dialog_id(RawDevelopWorkspace::KEY);
    let edited = filmstrip::unsaved(app);
    let message = match edited.as_slice() {
        [] => {
            app.framework.dialogs.cancel_by_id(ctx, develop);
            return;
        }
        [name] => crate::i18n::fmt(tl!("Discard your changes to {name}?"), &[("name", name)]),
        _ => crate::i18n::fmt(tl!("Discard your changes to {count} raw files?"), &[("count", &edited.len().to_string())]),
    };
    // One prompt at a time: behind another one the window stays open, and Cancel asks again.
    if app.framework.dialogs.get::<StandardPrompt>().is_some() {
        return;
    }
    let prompt = StandardPrompt::custom(message)
        .title(tl!("RAW Develop"))
        .button(PromptChoice::Proceed, tl!("Discard"))
        .button(PromptChoice::Cancel, tl!("Keep Editing"))
        .default_choice(PromptChoice::Cancel)
        .tag(DiscardEdits);
    // A child of the workspace: it closes with it.
    app.framework.dialogs.open_child(prompt, develop);
    // The question shows from the next pass.
    ctx.request_repaint();
}

/// The `PROMPTS` entry: Discard closes RAW Develop as its Cancel does (`super::take` closes the raws), Keep Editing
/// changes nothing. `false` for another family's answer.
pub(crate) fn answer(app: &mut PhotocraftApp, ctx: &egui::Context, answer: &mut PromptAnswer) -> bool {
    if answer.take_tag::<DiscardEdits>().is_none() {
        return false;
    }
    if answer.choice == PromptChoice::Proceed {
        app.framework.dialogs.cancel_by_id(ctx, dialog_id(RawDevelopWorkspace::KEY));
        ctx.request_repaint();
    }
    true
}

/// The open question, for the tests.
#[cfg(test)]
pub(super) fn question(app: &PhotocraftApp) -> Option<craft::ui::dialog::DialogId> {
    crate::dialogs::alerts::prompt_tagged::<DiscardEdits>(app)
}
