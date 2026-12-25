//! NTMapp: Enter and Escape answer a dialog, whatever was clicked in it last.
//!
//! A click gives the keys to the control it lands on. A closed drop-down list, a button and a row of a list then read
//! Enter as one more press of themselves, and a box or a field in a row reads the first Escape as the way back to its
//! row, so a dialog needed a second key, or opened a list instead of closing. An editor expects OK and Cancel there, so
//! a clicked control of the front dialog lets go of the keys when one of the two arrives. Text being typed keeps its
//! keys, so does an open list or menu, and a control that Tab or a screen reader went to is pressed as ever.

use craft::keymap::{Chord, Key};
use craft::ui::runtime::focus::{self, StopRec};
use craft::ui::runtime::overlay;
use egui::accesskit::Action;

/// Takes the keys from the control a click gave them to when one of `events` answers the dialog it is in. Runs before
/// the pass, so the key finds nothing focused and goes to the dialog.
pub(crate) fn release_clicked(ctx: &egui::Context, events: &[egui::Event]) {
    let at = egui::Id::unique("filmcraft.dialog_keys");
    // whether Tab or a screen reader moved the focus last, not a click
    let mut by_keys = ctx.data(|data| data.get_temp::<bool>(at)).unwrap_or_default();
    let mut answer = None;
    for event in events {
        match event {
            egui::Event::PointerButton { pressed: true, .. } => by_keys = false,
            egui::Event::Key { key: egui::Key::Tab, pressed: true, .. } => by_keys = true,
            egui::Event::AccessKitActionRequest(request) if request.action == Action::Focus => by_keys = true,
            egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none() => answer = Some(Key::Enter),
            egui::Event::Key { key: egui::Key::Escape, pressed: true, repeat: false, modifiers, .. } if modifiers.is_none() => answer = Some(Key::Escape),
            _ => {}
        }
    }
    ctx.data_mut(|data| data.insert_temp(at, by_keys));
    let Some(key) = answer.filter(|_| !by_keys) else { return };
    if let Some(rec) = focus::focused_rec(ctx).filter(|rec| reads(rec, key) && dialog_in_front(ctx)) {
        ctx.memory_mut(|memory| memory.surrender_focus(rec.stop.root));
    }
}

/// Whether the clicked control `rec` would read `key` itself: Enter as a press of it, Escape as the way back to the row
/// or the set it stands in. Not text, nor a control that says the key is its own.
fn reads(rec: &StopRec, key: Key) -> bool {
    let stop = &rec.stop;
    !(stop.host || stop.text || focus::takes_letters(&stop.keys) || stop.keys.claims_chord(&Chord::plain(key)))
        && match key {
            Key::Enter => stop.keys.activate.enter(),
            _ => stop.group.is_some(),
        }
}

/// Whether a dialog is the front layer, with no list or menu open over it and no drag under way.
fn dialog_in_front(ctx: &egui::Context) -> bool {
    let front = overlay::top(ctx).and_then(|id| overlay::entry(ctx, id));
    front.is_some_and(|layer| layer.rank.is_modal()) && !ctx.input(|input| input.pointer.any_down())
}
