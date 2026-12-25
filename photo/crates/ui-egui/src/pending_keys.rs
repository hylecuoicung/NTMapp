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

/// Where [`leave_field`] notes that the edit is to be committed in the next frame: the field has entered its value then.
fn commit_slot() -> Id {
    Id::unique("photocraft.type-field-commits")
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
    for event in events {
        if pressed(event) == Some(false) {
            type_tool::focus_editor(ctx);
        } else if let Event::Key { key: Key::Enter, pressed, modifiers, .. } = event
            && modifiers.command
            && !modifiers.shift
            && !modifiers.alt
        {
            *modifiers = Modifiers::NONE;
            if *pressed {
                ctx.data_mut(|data| data.insert_temp(commit_slot(), true));
                ctx.request_repaint();
            }
        }
    }
}

/// The strokes of the Remove tool wait, and a control of the options bar has the keyboard; a field keeps its Enter.
fn strokes_wait(app: &PhotocraftApp, ctx: &Context) -> bool {
    app.ui.tool == Tool::Remove && !app.remove_pending.is_empty() && !elsewhere(app) && !on_canvas(app, ctx) && !ctx.text_edit_focused()
}

/// Before the main window's frame reads its input.
pub(crate) fn before_input(app: &mut PhotocraftApp, ctx: &Context, raw: &mut RawInput) {
    let commit = ctx.data_mut(|data| data.remove_temp::<bool>(commit_slot())).is_some();
    if app.ui.chrome.home.is_some() || app.dialog_open() || !overlay::open_popups(ctx).is_empty() {
        return;
    }
    if app.ui.text_edit.is_some() {
        if commit {
            type_tool::commit_with(app, Modifiers::NONE);
            to_canvas(app);
        } else if in_field(ctx) {
            leave_field(ctx, &mut raw.events);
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
