//! The Download and Install window: the download's progress with Cancel, a request to save first, the note that
//! the app closes to install, or why the update cannot be installed with a way to the browser. The words match the
//! Editor's. The app feeds it a [`View`] each pass ([`super::pump`]).

use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::dialog::{Dialog, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Progress, Shade, Text};
use craft::ui::layout_components::Stack;
use craft::ui::runtime::focus::Initial;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::style::TypeRole;
use serde_json::{Value, json};

/// What the window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum View {
    /// Unsaved work holds the update back.
    SaveFirst,
    /// The download, in bytes. `elevates`: Windows will ask for permission (an MSI copy installed for everyone).
    Downloading { version: String, done: u64, total: u64, reconnecting: bool, cancelling: bool, elevates: bool },
    /// The package is checked and the helper started; the app closes.
    Closing,
    /// Why the update cannot be installed from here.
    Failed(String),
}

/// How the window closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Download the update in the browser instead.
    Browser,
    /// OK, Esc or the close box (during the download, it cancels it).
    Close,
}

/// What a footer button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meaning {
    /// Closes the window with this choice.
    Answer(Choice),
    /// Cancel during the download: the window stays and says it is cancelling until the download stops.
    Cancel,
}

/// The window; one at a time.
pub(crate) struct InstallDialog {
    view: View,
    open: bool,
    /// Cancel was picked during the download.
    cancel_requested: bool,
}

impl InstallDialog {
    pub(crate) fn new(view: View) -> Self {
        Self { view, open: true, cancel_requested: false }
    }

    /// What it shows from the next pass on.
    pub(crate) fn set_view(&mut self, view: View) {
        self.view = view;
    }

    /// Whether Cancel was picked during the download since the last call.
    pub(crate) fn take_cancel(&mut self) -> bool {
        std::mem::take(&mut self.cancel_requested)
    }
}

/// `bytes` in megabytes (1,000,000 bytes) with one decimal.
fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1_000_000.0)
}

/// The progress reading: "12.3 MB of 45.6 MB".
fn reading(done: u64, total: u64) -> String {
    crate::i18n::fmt(tl!("{done} MB of {total} MB"), &[("done", &megabytes(done)), ("total", &megabytes(total))])
}

/// The window's title for `view`.
fn title(view: &View) -> &'static str {
    match view {
        View::Failed(_) => tl!("The update couldn't be installed"),
        _ => tl!("Download and Install"),
    }
}

/// The footer buttons of `view`, each with what it does.
fn buttons(view: &View) -> Vec<(FooterButton, Meaning)> {
    let ok = || (FooterButton::new(tl!("OK").to_owned(), DialogRole::Accept), Meaning::Answer(Choice::Close));
    match view {
        View::SaveFirst | View::Closing => vec![ok()],
        View::Downloading { cancelling, .. } => {
            vec![(FooterButton::new(tl!("Cancel").to_owned(), DialogRole::Cancel).enabled(!cancelling).stays_open(true), Meaning::Cancel)]
        }
        View::Failed(_) => vec![(FooterButton::new(tl!("Download in Browser").to_owned(), DialogRole::Other), Meaning::Answer(Choice::Browser)), ok()],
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
        let answers = !matches!(self.view, View::Downloading { .. });
        let view = self.view.clone();
        let shown = Dialog::prompt(title(&view).to_owned())
            .buttons(pairs.iter().map(|(button, _)| button.clone()))
            .initial_focus(if answers { Initial::Default } else { Initial::Keep })
            .close_on_enter(answers)
            .opened(Bind::bound(&mut self.open))
            .show(ui, |ui, _| {
                Stack::new().show(ui, |ui, _| match &view {
                    View::SaveFirst => {
                        Text::new(tl!("Save or close your open work first; the update restarts the app.").to_owned()).show(ui);
                    }
                    View::Downloading { version, done, total, reconnecting, cancelling, elevates } => {
                        let body = crate::i18n::fmt(tl!("Downloading {app} {version}…"), &[("app", product), ("version", version.as_str())]);
                        Text::new(body).show(ui);
                        let reading = reading(*done, *total);
                        let bar = if *total > 0 { Progress::new((*done as f32 / *total as f32).clamp(0.0, 1.0)) } else { Progress::indeterminate() };
                        // named with the reading under it, which is what automation and a screen reader are told
                        bar.label(reading.clone()).sizing(Sizing::FillWidth).show(ui);
                        Text::new(reading).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
                        let status = if *cancelling {
                            tl!("Cancelling…")
                        } else if *reconnecting {
                            tl!("The connection was lost. Trying again…")
                        } else {
                            tl!("It is checked against the release's checksums before anything is installed.")
                        };
                        Text::new(status.to_owned()).shade(Shade::Muted).show(ui);
                        if *elevates {
                            Text::new(tl!("Windows will ask for permission, because the app is installed for everyone.").to_owned())
                                .shade(Shade::Muted)
                                .show(ui);
                        }
                    }
                    View::Closing => {
                        let text = crate::i18n::fmt(tl!("The update installs once {app} has closed, and {app} opens again."), &[("app", product)]);
                        Text::new(text).show(ui);
                    }
                    View::Failed(why) => {
                        Text::new(why.clone()).show(ui);
                        Text::new(tl!("Nothing was installed. You can download the update in your browser instead.").to_owned()).show(ui);
                    }
                });
            });
        let output = shown.output;
        let meaning = output.picked.and_then(|at| pairs.get(at)).map(|(_, meaning)| *meaning);
        if output.closed.is_none() {
            self.cancel_requested |= meaning == Some(Meaning::Cancel);
            return None;
        }
        Some(match meaning {
            Some(Meaning::Answer(Choice::Browser)) => DialogResult::Ok(Choice::Browser),
            Some(Meaning::Answer(Choice::Close)) => DialogResult::Ok(Choice::Close),
            _ => DialogResult::Cancel,
        })
    }

    fn json_fields(&self) -> Option<Value> {
        Some(match &self.view {
            View::SaveFirst => json!({"state": "saveFirst"}),
            View::Downloading { version, done, total, reconnecting, cancelling, elevates } => json!({
                "state": "downloading", "version": version, "done": done, "total": total,
                "reconnecting": reconnecting, "cancelling": cancelling, "elevates": elevates,
            }),
            View::Closing => json!({"state": "closing"}),
            View::Failed(why) => json!({"state": "failed", "message": why}),
        })
    }
}
