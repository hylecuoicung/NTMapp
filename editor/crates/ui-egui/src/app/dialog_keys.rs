//! NTMapp: Enter and Escape answer a dialog, whatever was clicked in it last.
//!
//! A click gives the keys to the control it lands on. A closed drop-down list, a button and a row of a list then read
//! Enter as one more press of themselves; a box or a field in a row reads the first Escape as the way back to its row,
//! and a list as the end of its selection. So a dialog needed a second key, or opened a list instead of closing. An
//! editor expects OK and Cancel there, so a clicked control of the front dialog lets go of the keys when one of the two
//! arrives. Text being typed keeps its keys, so does an open list or menu, and a control that Tab or a screen reader went
//! to is pressed as ever.

use craft::behavior::OwnerClass;
use craft::keymap::{Chord, Key};
use craft::ui::runtime::focus::{self, StopRec};
use craft::ui::runtime::overlay;
use egui::accesskit::Action;

/// Names `ok` as the button that Enter presses in the open popover it stands in, which is a dialog here. Every pass that
/// shows the popover calls it.
pub(crate) fn popover_ok(ok: &egui::Response) {
    ok.ctx.data_mut(|data| data.insert_temp(popover_slot(), ok.id));
}

fn popover_slot() -> egui::Id {
    egui::Id::unique("filmcraft.popover_ok")
}

/// Takes the keys from the control a click gave them to when one of `events` answers the dialog it is in. Runs before
/// the pass, so the key finds nothing focused and goes to the dialog. `popover`: a popover with an OK of its own is open
/// ([`popover_ok`]), which gets the keys then: a popover leaves a key that finds nothing focused to the shortcuts too,
/// where Enter renders the previews.
pub(crate) fn release_clicked(ctx: &egui::Context, events: &[egui::Event], popover: bool) {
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
    let focused = focus::focused_rec(ctx);
    let front = overlay::top(ctx).and_then(|id| overlay::entry(ctx, id));
    let Some(front) = front.filter(|_| focused.as_ref().is_none_or(|rec| reads(rec, key)) && !ctx.input(|input| input.pointer.any_down())) else { return };
    // a list or menu that is open over it is neither
    if front.rank.is_modal() {
        if let Some(rec) = focused {
            ctx.memory_mut(|memory| memory.surrender_focus(rec.stop.root));
        }
    } else if let Some(ok) = ctx.data(|data| data.get_temp(popover_slot())).filter(|_| popover && front.keys == OwnerClass::Popup) {
        ctx.memory_mut(|memory| memory.request_focus(ok));
    }
}

/// Whether the clicked control `rec` may read `key` itself: Enter as a press of it, Escape as whatever it takes back
/// first. Not text, unless it is Escape in a field of a list's row, which reads that as the way back to its row; nor a
/// control that says the key is its own.
fn reads(rec: &StopRec, key: Key) -> bool {
    let stop = &rec.stop;
    let text = stop.text || focus::takes_letters(&stop.keys);
    let in_row = key == Key::Escape && stop.group.is_some();
    !(stop.host || (text && !in_row) || stop.keys.claims_chord(&Chord::plain(key))) && (key == Key::Escape || stop.keys.activate.enter())
}
