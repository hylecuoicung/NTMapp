//! NTMapp: the text being edited has the keyboard again after a setting was picked for it.
//!
//! A font, a style, a size or an alignment picked in the options bar, the Type task bar or a panel left the keyboard on
//! its control. What was typed next searched the list again instead of going into the text, and the keypad's Enter,
//! Ctrl+Enter and Escape did not end the edit until the text was clicked. The reference application's keyboard is back
//! in the text at once.
//!
//! So the keyboard goes to the text before the frame after the pick reads its input: once the list a row was picked from
//! has closed, after Enter entered a field's value, and after a click on a control that takes no typing. It stays in a
//! field that was clicked to type in, in an open list, menu or dialog, on a control reached with Tab, and on a list
//! closed with Escape before anything was picked. A dialog a click opened (the text's colour) gives it to the text when
//! it closes.

use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::runtime::overlay;
use egui::{Event, PointerButton};

use crate::PhotocraftApp;
use crate::crop_ui::enter::{one_line_field, pressed};

/// What the input did beside the text since the text last had the keyboard.
#[derive(Clone, Copy)]
enum Used {
    /// The pointer is down in an open list or menu (`true`), or elsewhere.
    Pressed(bool),
    /// The pointer let go of a control, or of the picture. A field whose typing the press ended has the keyboard for one
    /// more frame, in which it enters the value: so many more frames are asked for, to see it leave.
    Clicked(u8),
    /// It picked a row of a list, or entered a field's value. A list is still open in the frame after the pick: so many
    /// more frames are asked for, to see it closed.
    Settled(u8),
}

impl Default for Used {
    fn default() -> Self {
        Used::Clicked(LEAVING)
    }
}

/// The frames a list may take to close after a pick, or the text to get the keyboard.
const CLOSING: u8 = 3;

/// The frames a field may keep the keyboard after the click that ends the typing in it.
const LEAVING: u8 = 2;

/// Where [`before_input`] notes it for the frames after.
fn slot() -> egui::Id {
    egui::Id::unique("photocraft.type-edit-control-used")
}

/// Before the frame reads its input, after `canvas_keys::before_input`. The text of a document floated in a window of
/// its own is left alone: this window cannot give the keyboard to it.
pub(crate) fn before_input(app: &PhotocraftApp, ctx: &egui::Context, events: &[Event]) {
    let used = ctx.data_mut(|data| data.remove_temp::<Used>(slot()));
    if app.ui.text_edit.is_none() || app.ui.chrome.home.is_some() || app.ui.palette.open {
        return;
    }
    if app.dialog_open() {
        if used.is_some() {
            ctx.data_mut(|data| data.insert_temp(slot(), Used::Settled(CLOSING)));
        }
        return;
    }
    let popups = overlay::open_popups(ctx);
    let (done, mut kept) = match used {
        Some(Used::Settled(_)) if popups.is_empty() => (true, None),
        Some(Used::Settled(frames)) => (false, Some(Used::Settled(frames.saturating_sub(1)))),
        Some(Used::Clicked(frames)) => {
            let elsewhere = popups.is_empty() && app.canvas_keys.by_pointer();
            let in_field = ctx.text_edit_focused();
            (elsewhere && !in_field, (elsewhere && in_field && frames > 0).then(|| Used::Clicked(frames - 1)))
        }
        Some(Used::Pressed(_)) | None => (false, used),
    };
    // By the editor's own id: its document key is known for one frame after the canvas ran, not while it is replayed.
    if done
        && !super::editor_has_keys(ctx)
        && let Some(editor) = super::keypad_enter::editor_in_main_window(ctx)
    {
        let _ = focus::request(ctx, FocusTarget::Id(editor));
        // A dialog that has just closed can still hand the keyboard back to the control that opened it.
        kept = match used {
            Some(Used::Settled(frames)) if frames > 0 => Some(Used::Settled(frames - 1)),
            _ => None,
        };
    }
    let mut now = kept;
    for event in events {
        now = match event {
            Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, .. } => {
                Some(Used::Pressed(popups.iter().any(|(_, _, area)| area.contains(*pos))))
            }
            // The press says where: a list that closed on it is not open any more.
            Event::PointerButton { button: PointerButton::Primary, pressed: false, .. } => match now {
                Some(Used::Pressed(true)) => Some(Used::Settled(CLOSING)),
                _ => Some(Used::Clicked(LEAVING)),
            },
            _ if pressed(event) == Some(true) && (!popups.is_empty() || one_line_field(ctx)) => Some(Used::Settled(CLOSING)),
            _ => now,
        };
    }
    let Some(now) = now else { return };
    ctx.data_mut(|data| data.insert_temp(slot(), now));
    if !matches!(now, Used::Pressed(_) | Used::Settled(0)) {
        ctx.request_repaint();
    }
}
