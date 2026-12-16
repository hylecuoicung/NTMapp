//! The Download and Install window: what will happen, then the download's progress with Cancel, or why the update
//! cannot be installed with a way to the browser. The app feeds it a [`View`] each pass ([`super::pump`]).

use craft::theme::variant::Tone;
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::dialog::{Dialog, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Progress, Shade, Text};
use craft::ui::layout_components::Stack;
use craft::ui::notices::Notice;
use craft::ui::runtime::focus::Initial;
use craft::ui::sections::{DialogRole, FooterButton};
use serde_json::{Value, json};

/// What the window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum View {
    /// Before the download: what happens, and whether unsaved work holds it back or Windows asks for permission.
    Confirm { version: String, unsaved: bool, elevates: bool },
    /// The download, in bytes.
    Downloading { done: u64, total: u64, reconnecting: bool },
    /// The package is checked and the installer starts; the app closes.
    Starting,
    /// Why the update cannot be installed from here.
    Failed(String),
}

/// How the window closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Open the download in the browser instead.
    Browser,
    /// Close (Cancel during the download cancels it).
    Close,
}

/// The window; one at a time.
pub(crate) struct InstallDialog {
    view: View,
    open: bool,
    /// Download and Install was picked; the window stays open to show the download.
    requested: bool,
}

impl InstallDialog {
    pub(crate) fn new(view: View) -> Self {
        Self { view, open: true, requested: false }
    }

    /// What it shows from the next pass on.
    pub(crate) fn set_view(&mut self, view: View) {
        self.view = view;
    }

    /// Whether Download and Install was picked since the last call.
    pub(crate) fn take_request(&mut self) -> bool {
        std::mem::take(&mut self.requested)
    }
}

/// `bytes` in megabytes with one decimal.
fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1_048_576.0)
}

/// The footer buttons of `view`, each with what it means.
fn buttons(view: &View) -> Vec<(FooterButton, Option<Choice>)> {
    let cancel = || (FooterButton::new(tl!("Cancel").to_owned(), DialogRole::Cancel), Some(Choice::Close));
    let browser = |role| (FooterButton::new(tl!("Open in Browser").to_owned(), role), Some(Choice::Browser));
    match view {
        View::Confirm { unsaved, .. } => vec![
            (FooterButton::new(tl!("Download and Install").to_owned(), DialogRole::Accept).enabled(!unsaved).stays_open(true), None),
            browser(DialogRole::Other),
            cancel(),
        ],
        View::Downloading { .. } => vec![cancel()],
        View::Starting => Vec::new(),
        View::Failed(_) => vec![browser(DialogRole::Other), (FooterButton::new(tl!("Close").to_owned(), DialogRole::Cancel), Some(Choice::Close))],
    }
}

impl StackDialog for InstallDialog {
    type Result = Choice;

    fn id(&self) -> DialogId {
        dialog_id("photocraft.updateInstall")
    }

    fn show(&mut self, ui: &mut egui::Ui, _stack: &DialogStack) -> Option<DialogResult<Choice>> {
        let product = ntm_brand::photo::PRODUCT;
        let pairs = buttons(&self.view);
        let can_accept = matches!(&self.view, View::Confirm { unsaved: false, .. });
        let view = self.view.clone();
        let shown = Dialog::prompt(tl!("Download and Install").to_owned())
            .buttons(pairs.iter().map(|(button, _)| button.clone()))
            .initial_focus(if can_accept { Initial::Default } else { Initial::Keep })
            .close_on_enter(can_accept)
            .opened(Bind::bound(&mut self.open))
            .show(ui, |ui, _| {
                Stack::new().show(ui, |ui, _| match &view {
                    View::Confirm { version, unsaved, elevates } => {
                        let args = [("app", product), ("version", version.as_str())];
                        Text::new(crate::i18n::fmt(
                            tl!("{app} {version} will be downloaded and checked. Then {app} closes, installs it and starts again."),
                            &args,
                        ))
                        .show(ui);
                        if *elevates {
                            Text::new(tl!("Windows will ask for permission, because the app is installed for everyone.").to_owned())
                                .shade(Shade::Muted)
                                .show(ui);
                        }
                        if *unsaved {
                            Notice::new(
                                Tone::Warn,
                                tl!("Save or close the documents with unsaved changes, then choose Help ▸ Check for Updates again.").to_owned(),
                            )
                            .show(ui);
                        }
                    }
                    View::Downloading { done, total, reconnecting } => {
                        let label = crate::i18n::fmt(tl!("Downloading {app}…"), &[("app", product)]);
                        Text::new(label.clone()).show(ui);
                        let bar = if *total > 0 { Progress::new((*done as f32 / *total as f32).clamp(0.0, 1.0)) } else { Progress::indeterminate() };
                        bar.label(label).sizing(Sizing::FillWidth).show(ui);
                        let line = if *reconnecting {
                            tl!("The connection dropped. Trying again…").to_owned()
                        } else {
                            crate::i18n::fmt(tl!("{done} of {total} MB"), &[("done", &megabytes(*done)), ("total", &megabytes(*total))])
                        };
                        Text::new(line).shade(Shade::Muted).show(ui);
                    }
                    View::Starting => {
                        Text::new(crate::i18n::fmt(tl!("Starting the installer. {app} closes now."), &[("app", product)])).show(ui);
                    }
                    View::Failed(why) => {
                        Notice::new(Tone::Bad, why.clone()).show(ui);
                    }
                });
            });
        let output = shown.output;
        let meaning = output.picked.and_then(|at| pairs.get(at)).map(|(_, meaning)| *meaning);
        if output.closed.is_none() {
            self.requested |= meaning == Some(None);
            return None;
        }
        Some(match meaning.flatten() {
            Some(Choice::Browser) => DialogResult::Ok(Choice::Browser),
            _ => DialogResult::Cancel,
        })
    }

    fn json_fields(&self) -> Option<Value> {
        Some(match &self.view {
            View::Confirm { version, unsaved, elevates } => json!({"state": "confirm", "version": version, "unsaved": unsaved, "elevates": elevates}),
            View::Downloading { done, total, reconnecting } => json!({"state": "downloading", "done": done, "total": total, "reconnecting": reconnecting}),
            View::Starting => json!({"state": "starting"}),
            View::Failed(why) => json!({"state": "failed", "message": why}),
        })
    }
}
