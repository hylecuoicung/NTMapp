//! NTMapp: Enter and Escape reach a path and a text begun on the picture after one of their options was used.
//!
//! An option of the bar keeps the keyboard after it was used. A crop and a transform take the two keys from there
//! (`crop_ui::enter`, `transform_tool::enter`). Three other things begun on the picture did not get them:
//!
//! - A path under way with the Pen, after a pick from a list of the bar: Enter opened the list again and Escape did
//!   nothing. The closed list gives the keyboard to the picture before the key is read.
//! - The text being edited, after a click into a field beside it, such as its size: Escape put the value back and left
//!   the keyboard in the field for good, so no further Escape ended the edit, and Ctrl+Enter looked for a path to make
//!   a selection from. The text has the keyboard again after that Escape. Ctrl+Enter enters the value, as Enter does,
//!   and then commits the edit, as it does in the text.
//! - The strokes of the Remove tool that wait to be applied together, after a pick in the bar's brush picker or a list:
//!   its button kept the keyboard, and neither key ended them. Both are the strokes' now, as the bar's own two buttons.
//!
//! An open list, a menu and a dialog keep their keys, and so does a field of several lines.

use craft::ui::runtime::focus::{self, KeepKeys};
use craft::ui::runtime::overlay;
use egui::{Context, Event, Id, Key, Modifiers, RawInput};

use crate::PhotocraftApp;
use crate::crop_ui::enter::{elsewhere, on_canvas, pressed, take, to_canvas};
use crate::state::Tool;
use crate::{retouch_ui, type_tool};

/// What follows in the next frame, when the field beside the text has dealt with its key.
#[derive(Clone, Copy)]
enum Then {
    /// The field has entered its value: the edit is committed.
    Commit,
    /// The field has put its value back: the text has the keyboard again. Not before, or the field would lose the
    /// keyboard with the typed value in it and enter that.
    Text,
}

/// Where [`leave_field`] notes what follows.
fn then_slot() -> Id {
    Id::unique("photocraft.type-field-then")
}

/// A closed drop-down list has the keyboard.
fn on_closed_list(ctx: &Context) -> bool {
    focus::focused_rec(ctx).is_some_and(|rec| !rec.stop.text && rec.stop.keys.type_ahead)
}

/// A field of one line beside the text being edited has the keyboard.
fn in_field(ctx: &Context) -> bool {
    let several_lines = |keep: KeepKeys| matches!(keep, KeepKeys::BlockArrows | KeepKeys::Tab);
    ctx.text_edit_focused() && !type_tool::editor_has_keys(ctx) && !focus::focused_rec(ctx).is_some_and(|rec| several_lines(rec.stop.keys.keep))
}

/// The keys that end the edit of the text, pressed in a field beside it.
fn leave_field(ctx: &Context, events: &mut [Event]) {
    let mut then = None;
    for event in events {
        if pressed(event) == Some(false) {
            then = Some(Then::Text);
        } else if let Event::Key { key: Key::Enter, pressed, modifiers, .. } = event
            && modifiers.command
            && !modifiers.shift
            && !modifiers.alt
        {
            *modifiers = Modifiers::NONE;
            if *pressed {
                then = Some(Then::Commit);
            }
        }
    }
    if then.is_some() {
        ctx.data_mut(|data| data.insert_temp(then_slot(), then));
        ctx.request_repaint();
    }
}

/// The strokes of the Remove tool wait, and a control of the options bar has the keyboard; a field keeps its Enter.
fn strokes_wait(app: &PhotocraftApp, ctx: &Context) -> bool {
    app.ui.tool == Tool::Remove && !app.remove_pending.is_empty() && !elsewhere(app) && !on_canvas(app, ctx) && !ctx.text_edit_focused()
}

/// Before the main window's frame reads its input.
pub(crate) fn before_input(app: &mut PhotocraftApp, ctx: &Context, raw: &mut RawInput) {
    let then = ctx.data_mut(|data| data.remove_temp::<Option<Then>>(then_slot())).flatten();
    if app.ui.chrome.home.is_some() || crate::crop_ui::enter::under_dialog(app) || !overlay::open_popups(ctx).is_empty() {
        return;
    }
    if app.ui.text_edit.is_some() {
        match then {
            Some(Then::Commit) => {
                type_tool::commit_with(app, Modifiers::NONE);
                to_canvas(app);
            }
            Some(Then::Text) => type_tool::focus_editor(ctx),
            None if in_field(ctx) => leave_field(ctx, &mut raw.events),
            None => {}
        }
    } else if app.ui.pen.is_some() && on_closed_list(ctx) && raw.events.iter().any(|event| pressed(event).is_some()) {
        to_canvas(app);
    } else if strokes_wait(app, ctx)
        && let Some(enter) = raw.events.iter().find_map(pressed)
    {
        take(&mut raw.events, enter);
        to_canvas(app);
        let end = if enter { retouch_ui::remove_pending_commit } else { retouch_ui::remove_pending_cancel };
        end(app);
    }
}

#[cfg(test)]
mod tests;
