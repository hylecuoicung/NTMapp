//! NTMapp: Enter confirms a dialog and Escape cancels it after a click on one of its lists, too.
//!
//! A click leaves the keyboard on the control it was made on. The framework's drop-down list reads Enter as "open the
//! list", its lists read it as "take this row", and a list with picked rows reads Escape as "pick none": whoever chose a
//! value and pressed Enter saw the list open again and the dialog stay. In the reference application, as in the
//! system's own dialogs, both keys are the dialog's there. Space still does what Enter did, and Alt+Down opens a
//! drop-down list.
//!
//! So a list gives the keyboard up right before the pass with the key reads its input, and the key goes where it goes
//! with the keyboard on nothing: Enter to the dialog's default button, Escape to its Cancel. A dialog in a window of its
//! own (Preferences) does not pass the app's input hook, so this sits in egui's callbacks around every pass of every
//! window: [`note`] writes down at the end of a pass which list has the keyboard, [`give_way`] acts on it at the start
//! of the next one. The framework has taken an Escape out of the events by then; [`before_input`] sees it before, in the
//! main window.
//!
//! An open list, a menu, a text field and a button keep their keys. In Keyboard Shortcuts and Menus only the drop-down
//! lists give way: Enter on a row of its table begins to change that row's shortcut.

use std::sync::Arc;

use craft::ui::runtime::{focus, overlay};
use egui::{Context, Event, Id, RawInput};

use crate::PhotocraftApp;
use crate::crop_ui::enter::pressed;

/// What is in front of the picture.
#[derive(Clone, Copy, Default, PartialEq)]
enum Front {
    #[default]
    Nothing,
    Dialog,
    /// Keyboard Shortcuts and Menus.
    Shortcuts,
}

/// Where [`before_input`] tells the callbacks what is in front.
fn front_slot() -> Id {
    Id::unique("photocraft.list-keys.front")
}

/// Where the list with the keyboard is noted, for the window of the running pass.
fn list_slot(ctx: &Context) -> Id {
    Id::unique(("photocraft.list-keys.list", ctx.viewport_id()))
}

/// Puts the callbacks around the passes of `ctx`. The app's setup calls it once for a context.
pub(crate) fn install(ctx: &Context) {
    ctx.on_end_pass("a dialog's list with the keyboard", Arc::new(|ui| note(ui.ctx())));
    ctx.on_begin_pass("Enter goes from a list to its dialog", Arc::new(|ui| give_way(ui.ctx())));
}

/// The list or closed drop-down list of a dialog that has the keyboard.
fn focused_list(ctx: &Context, front: Front) -> Option<Id> {
    if front == Front::Nothing || !overlay::open_popups(ctx).is_empty() {
        return None;
    }
    let stop = focus::focused_rec(ctx)?.stop;
    let drop_down = stop.keys.type_ahead;
    let rows = stop.role.space && front == Front::Dialog;
    (!stop.text && (drop_down || rows)).then_some(stop.root)
}

/// The plain Enter (`true`) or Escape (`false`) of `events`, when it is the one key pressed in them and not a held key's
/// repeat.
fn one_press(events: &[Event]) -> Option<bool> {
    let mut presses = events.iter().filter(|event| matches!(event, Event::Key { pressed: true, .. }));
    let press = presses.next().filter(|event| matches!(event, Event::Key { repeat: false, .. }))?;
    pressed(press).filter(|_| presses.next().is_none())
}

/// At the end of a pass: which list of the window has the keyboard.
fn note(ctx: &Context) {
    let front = ctx.data(|data| data.get_temp::<Front>(front_slot())).unwrap_or_default();
    let (slot, list) = (list_slot(ctx), focused_list(ctx, front));
    ctx.data_mut(|data| match list {
        Some(list) => {
            data.insert_temp(slot, list);
        }
        None => data.remove::<Id>(slot),
    });
}

/// At the start of a pass, before its keys are handed out: a list with the keyboard gives it up for an Enter.
fn give_way(ctx: &Context) {
    let slot = list_slot(ctx);
    let Some(list) = ctx.data(|data| data.get_temp::<Id>(slot)) else { return };
    if ctx.input(|input| one_press(&input.events)) == Some(true) {
        ctx.memory_mut(|memory| memory.surrender_focus(list));
    }
}

/// Before the main window's pass reads its input: what is in front, for the callbacks, and Escape.
pub(crate) fn before_input(app: &PhotocraftApp, ctx: &Context, raw: &RawInput) {
    let front = if app.dialog_open() {
        Front::Dialog
    } else if crate::prefs_ui::shortcuts_open(app) {
        Front::Shortcuts
    } else {
        Front::Nothing
    };
    ctx.data_mut(|data| data.insert_temp(front_slot(), front));
    if one_press(&raw.events) == Some(false)
        && let Some(list) = focused_list(ctx, front)
    {
        ctx.memory_mut(|memory| memory.surrender_focus(list));
    }
}

#[cfg(test)]
mod tests;
