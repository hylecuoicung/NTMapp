//! What the app says outside of its dialogs: the question whether to download the speech model, which the Text panel asks
//! before the first transcription, and the cards that lie over the window. Their buttons are in reach at every laptop size.

use filmcraft_engine::transcript::selected_model;
use filmcraft_ui_egui::dock::{PanelKind, WORKSPACES};
use filmcraft_ui_egui::notices::Notice;
use filmcraft_ui_egui::state::SpeechDownload;
use serde_json::json;

use super::look::{Look, Scope, is_control, look_through, place};
use super::{Laptop, SIZES, guarded};
use crate::support::Drive;

/// Has the Text panel ask the question in `workspace`.
pub fn ask(d: &mut Laptop, workspace: &str) {
    d.workspace(workspace);
    let model = selected_model(&d.app().session).expect("a speech model is chosen in Settings").0.id.to_owned();
    d.app().ui.speech_download = Some(SpeechDownload { model, ..Default::default() });
    d.app().ui.text_tab = "Transcript".to_owned();
    d.ok("ui.panel.show", json!({"panel": PanelKind::Text.id()}));
    d.frames(4);
}

/// The faults of the question in every workspace.
pub fn of_the_speech_model() -> Vec<String> {
    let mut faults = Vec::new();
    let panel = format!("panel.{}", PanelKind::Text.id());
    for size in SIZES {
        let mut d = Laptop::demo(size);
        for workspace in WORKSPACES {
            let found = guarded(workspace, || {
                ask(&mut d, workspace);
                let of_it = |look: &Look, node| look.key(node).starts_with("speechModel.") && look.kind(node).is_some_and(is_control);
                match look_through(&mut d, &Scope { root: &|look| look.keyed(&panel), wanted: &of_it }) {
                    Ok(reach) if reach.seen.is_empty() && reach.faults.is_empty() => vec!["it has no button".to_owned()],
                    Ok(reach) => reach.faults,
                    Err(why) => vec![why],
                }
            });
            faults.extend(found.into_iter().map(|fault| format!("{workspace} at {size}: the question about the speech model: {fault}")));
        }
    }
    faults
}

/// Puts two cards over the window, with more words than most.
pub fn show_cards(d: &mut Laptop) {
    d.ok("ui.set", json!({"graphicsNotice": {"mode": "software rendering"}}));
    let lines = (1..=5).map(|n| format!("My keys: Ctrl+Shift+{n} now runs Add Edit to All Tracks, not Match Frame.")).collect();
    d.app().notice = Some(Notice::new("Keyboard shortcuts changed", lines));
    d.frames(6);
}

/// The faults of the cards: each has its buttons in the window, and goes at a click on its Close.
pub fn cards() -> Vec<String> {
    let mut faults = Vec::new();
    for size in SIZES {
        let mut d = Laptop::demo(size);
        show_cards(&mut d);
        let look = d.look();
        for button in ["graphics.notice.reset", "graphics.notice.close", "notice.close"] {
            match look.keyed(button) {
                None => faults.push(format!("{button} does not show at {size}")),
                Some(node) if !look.whole(node, look.window) => {
                    faults.push(format!("{} is cut at {size}, at {}", look.describe(node), place(look.full(node))));
                }
                Some(_) => {}
            }
        }
        for close in ["graphics.notice.close", "notice.close"] {
            d.click(close);
            d.frames(20);
            if d.has(close) {
                faults.push(format!("a click on {close} leaves its card there at {size}"));
            }
        }
    }
    faults
}
