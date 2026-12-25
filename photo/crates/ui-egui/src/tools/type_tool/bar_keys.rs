//! NTMapp: the text being edited has the keyboard again after a setting was picked for it.
//!
//! A font, a style, a size or an alignment picked in the options bar, the Type task bar or a panel left the keyboard on
//! its control. What was typed next searched the list again instead of going into the text, and the keypad's Enter,
//! Ctrl+Enter and Escape did not end the edit until the text was clicked. The reference application's keyboard is back
//! in the text at once.
//!
//! So the keyboard goes to the text before the frame after the pick reads its input: after a row picked from a list,
//! after Enter entered a field's value, and after a click on a control that takes no typing. It stays in a field that
//! was clicked to type in, in an open list, menu or dialog, on a control reached with Tab, and on a list closed with
//! Escape.

use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::runtime::overlay;
use egui::{Event, PointerButton};

use crate::PhotocraftApp;
use crate::crop_ui::enter::{one_line_field, pressed};

/// What the last frame's input did beside the text.
#[derive(Clone, Copy, Default)]
enum Used {
    /// The pointer let go of a control, or of the picture.
    #[default]
    Clicked,
    /// It picked a row of an open list, or entered a field's value.
    Settled,
}

/// Where [`before_input`] notes it for the frame after.
fn slot() -> egui::Id {
    egui::Id::unique("photocraft.type-edit-control-used")
}

/// Before the frame reads its input, after `canvas_keys::before_input`. One request per use: the text may be in
/// another window, which this one cannot give the keyboard to.
pub(crate) fn before_input(app: &PhotocraftApp, ctx: &egui::Context, events: &[Event]) {
    let used = ctx.data_mut(|data| data.remove_temp::<Used>(slot()));
    if app.ui.text_edit.is_none() || app.ui.chrome.home.is_some() || app.dialog_open() || app.ui.palette.open {
        return;
    }
    let popups = overlay::open_popups(ctx);
    let done = match used {
        Some(Used::Settled) => true,
        Some(Used::Clicked) => app.canvas_keys.by_pointer() && !ctx.text_edit_focused(),
        None => false,
    };
    if done && popups.is_empty() && !super::editor_has_keys(ctx) {
        let _ = focus::request(ctx, FocusTarget::Doc(super::controls::TYPE_EDITOR));
    }
    let used = events.iter().fold(None, |used, event| match event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => {
            Some(if popups.iter().any(|(_, _, area)| area.contains(*pos)) { Used::Settled } else { Used::Clicked })
        }
        _ if pressed(event) == Some(true) && (!popups.is_empty() || one_line_field(ctx)) => Some(Used::Settled),
        _ => used,
    });
    if let Some(used) = used {
        ctx.data_mut(|data| data.insert_temp(slot(), used));
        ctx.request_repaint();
    }
}
