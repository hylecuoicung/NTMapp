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
//! of the next one. The framework has taken an Escape out of the events by then; [`Escapes`] sees it before.
//!
//! An open list, a menu, a text field and a button keep their keys. In Keyboard Shortcuts and Menus the drop-down lists
//! and the tabs give way: Enter on a row of its table begins to change that row's shortcut.
//!
//! Preferences opens with the keyboard in its search field, and there it stays when a setting is ticked. The field hands
//! Enter to the list of pages, so Enter did nothing in that window. It gives way too, until something is searched: the
//! first Enter after typing, or after an arrow key moved in the list, is still the list's.
//!
//! RAW Develop opens windows over itself: Save Options, Synchronize and Copy Edit Settings. The library made them
//! without an answer to Enter, so it went on to the button behind them: whoever typed a quality for the JPEG files and
//! pressed Enter opened the photos instead of saving them. There Enter gives the keyboard to the window's own default
//! button, which takes the key then, from wherever it is but from a button. What was typed in a field counts, since the
//! field loses the keyboard. While that button is disabled Enter does nothing.

use std::sync::Arc;

use craft::behavior::Axis;
use craft::ui::dialog::StackDialog;
use craft::ui::runtime::focus::FocusTarget;
use craft::ui::runtime::overlay::{OpenEntry, Rank};
use craft::ui::runtime::{focus, keys, overlay};
use egui::{Context, Event, Id, Key, RawInput, ViewportId};

use crate::PhotocraftApp;
use crate::crop_ui::enter::pressed;

/// What is in front of the picture.
#[derive(Clone, Copy, Default, PartialEq)]
enum Front {
    #[default]
    Nothing,
    Dialog,
    /// RAW Develop, with or without one of its own windows over it.
    RawDevelop,
    Preferences,
    /// Keyboard Shortcuts and Menus.
    Shortcuts,
}

/// What has the keyboard in a window of a dialog, and gives it up for Enter. A list does for Escape, too.
#[derive(Clone, Copy)]
enum Holder {
    /// A list, a row of tabs or a closed drop-down list.
    List(Id),
    /// Anything but a button, or nothing, in a window that RAW Develop opened over itself. `list`: the list it is.
    /// `button`: the window's default button, while it is enabled.
    Inner { list: Option<Id>, button: Option<Id> },
    /// A text field of Preferences. `used`: something was typed in it, or an arrow key moved in the list it searches,
    /// since it got the keyboard and since the last click and the last Enter.
    Field { id: Id, used: bool },
}

/// Where [`before_input`] tells the callbacks what is in front.
fn front_slot() -> Id {
    Id::unique("photocraft.list-keys.front")
}

/// Where the holder of the keyboard is noted, for the window of the running pass.
fn holder_slot(ctx: &Context) -> Id {
    Id::unique(("photocraft.list-keys.holder", ctx.viewport_id()))
}

/// Where [`Escapes`] tells the pass of `window` that Escape was pressed in it.
fn escape_slot(window: ViewportId) -> Id {
    Id::unique(("photocraft.list-keys.escape", window))
}

/// Sees an Escape in the input of every window before the framework takes it out.
struct Escapes;

impl egui::Plugin for Escapes {
    fn debug_name(&self) -> &'static str {
        "photocraft.list-escape"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        if one_press(&input.events) == Some(false) {
            let slot = escape_slot(input.viewport_id);
            ctx.data_mut(|data| data.insert_temp(slot, true));
        }
    }
}

/// Puts [`Escapes`] before the framework's own input hook: the app's setup calls it before it installs the framework.
pub(crate) fn before_runtime(ctx: &Context) {
    ctx.add_plugin(Escapes);
}

/// Puts the callbacks around the passes of `ctx`. The app's setup calls it once for a context.
pub(crate) fn install(ctx: &Context) {
    ctx.on_end_pass("a dialog's list with the keyboard", Arc::new(|ui| note(ui.ctx())));
    ctx.on_begin_pass("Enter goes from a list to its dialog", Arc::new(|ui| give_way(ui.ctx())));
}

/// The list, row of tabs or closed drop-down list of a dialog that has the keyboard.
fn focused_list(ctx: &Context, front: Front) -> Option<Id> {
    if front == Front::Nothing || !overlay::open_popups(ctx).is_empty() {
        return None;
    }
    let stop = focus::focused_rec(ctx)?.stop;
    let drop_down = stop.keys.type_ahead;
    let tabs = stop.role.reorder_axis == Axis::X;
    let rows = stop.role.space && (front != Front::Shortcuts || tabs);
    (!stop.text && (drop_down || rows)).then_some(stop.root)
}

/// What Enter and Escape do in a window that RAW Develop opened over itself, unless what has the keyboard there uses Enter
/// itself.
fn inner(ctx: &Context, front: Front) -> Option<Holder> {
    let over_a_dialog = |layer: &OpenEntry| matches!(layer.rank, Rank::Modal { .. }) && layer.parent.is_some();
    let window = overlay::top(ctx).filter(|_| front == Front::RawDevelop)?;
    overlay::entry(ctx, window).filter(over_a_dialog)?;
    let list = focused_list(ctx, front);
    let uses_enter = focus::focused_rec(ctx).is_some_and(|rec| rec.stop.keys.submits || rec.stop.keys.activate.enter());
    (list.is_some() || !uses_enter).then(|| Holder::Inner { list, button: focus::default_stop_in(ctx, window) })
}

/// The text field of Preferences that has the keyboard.
fn focused_field(ctx: &Context, front: Front) -> Option<Id> {
    if front != Front::Preferences || !overlay::open_popups(ctx).is_empty() {
        return None;
    }
    focus::focused_rec(ctx).filter(|rec| rec.stop.text).and_then(|_| ctx.memory(|memory| memory.focused()))
}

/// The plain Enter (`true`) or Escape (`false`) of `events`, when it is the one key pressed in them and not a held key's
/// repeat.
fn one_press(events: &[Event]) -> Option<bool> {
    let mut presses = events.iter().filter(|event| matches!(event, Event::Key { pressed: true, .. }));
    let press = presses.next().filter(|event| matches!(event, Event::Key { repeat: false, .. }))?;
    pressed(press).filter(|_| presses.next().is_none())
}

/// Whether `event` uses a search field: it types, or moves the caret or the row picked in the list.
fn types(event: &Event) -> bool {
    match event {
        Event::Text(_) | Event::Paste(_) | Event::Ime(_) | Event::Cut => true,
        Event::Key { key, pressed: true, modifiers, .. } => *key != Key::Enter && !(modifiers.ctrl || modifiers.command || modifiers.alt),
        _ => false,
    }
}

/// Whether `event` ends the use of a search field: a click, or the Enter that picked the row.
fn ends_typing(event: &Event) -> bool {
    matches!(event, Event::PointerButton { pressed: true, .. } | Event::Key { key: Key::Enter, pressed: true, .. })
}

/// At the end of a pass: what of the window has the keyboard.
fn note(ctx: &Context) {
    let front = ctx.data(|data| data.get_temp::<Front>(front_slot())).unwrap_or_default();
    let now = inner(ctx, front)
        .or_else(|| focused_list(ctx, front).map(Holder::List))
        .or_else(|| focused_field(ctx, front).map(|id| Holder::Field { id, used: false }));
    let slot = holder_slot(ctx);
    ctx.data_mut(|data| match (now, data.get_temp::<Holder>(slot)) {
        (Some(Holder::Field { id, .. }), Some(Holder::Field { id: held, .. })) if id == held => {}
        (Some(holder), _) => {
            data.insert_temp(slot, holder);
        }
        (None, _) => data.remove::<Holder>(slot),
    });
}

/// At the start of a pass, before its keys are handed out: what has the keyboard gives it up for an Enter or an Escape.
fn give_way(ctx: &Context) {
    let (slot, escape) = (holder_slot(ctx), escape_slot(ctx.viewport_id()));
    let (holder, escape) = ctx.data_mut(|data| (data.get_temp::<Holder>(slot), data.remove_temp::<bool>(escape).is_some()));
    let Some(holder) = holder else { return };
    let (enter, ended, typed) =
        ctx.input(|input| (one_press(&input.events) == Some(true), input.events.iter().any(ends_typing), input.events.iter().any(types)));
    let gives = match holder {
        Holder::List(id) => (enter || escape).then_some(id),
        Holder::Inner { button: Some(button), .. } if enter => {
            focus::request(ctx, FocusTarget::Id(button));
            None
        }
        Holder::Inner { .. } if enter => ctx.memory(|memory| memory.focused()),
        Holder::Inner { list, .. } => list.filter(|_| escape),
        Holder::Field { id, used } => {
            ctx.data_mut(|data| {
                data.insert_temp(slot, Holder::Field { id, used: !ended && (used || typed) });
            });
            (enter && !used).then_some(id)
        }
    };
    if let Some(id) = gives {
        ctx.memory_mut(|memory| memory.surrender_focus(id));
    }
}

/// Before the main window's pass reads its input: what is in front, for the callbacks.
pub(crate) fn before_input(app: &PhotocraftApp, ctx: &Context) {
    let front = if crate::prefs_ui::window_in_front(app) {
        Front::Preferences
    } else if app.dialog_open() {
        if app.raw.is_some() { Front::RawDevelop } else { Front::Dialog }
    } else if crate::prefs_ui::shortcuts_open(app) {
        Front::Shortcuts
    } else {
        Front::Nothing
    };
    ctx.data_mut(|data| data.insert_temp(front_slot(), front));
}

/// Whether the dialog `D` is in front and nothing in it used this pass's Enter, which is taken then: for a dialog that has
/// no default button in the framework, asked right after the dialogs were shown.
pub(crate) fn enter_left<D: StackDialog>(app: &PhotocraftApp, ctx: &Context) -> bool {
    let dialogs = &app.framework.dialogs;
    let in_front = dialogs.get::<D>().is_some_and(|dialog| dialogs.stack().top() == Some(dialog.id()));
    in_front && overlay::open_popups(ctx).is_empty() && keys::take_submit(ctx)
}

#[cfg(test)]
mod tests;
