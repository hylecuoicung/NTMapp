//! NTMapp: Enter commits and Escape cancels Free Transform, whatever the keyboard was last on.
//!
//! The box takes Enter and Escape while the canvas or nothing has the keyboard. A pick from the bar's Interpolation
//! list, or a Tab onto one of the bar's buttons, leaves the keyboard on that control, so the keys went to it: after
//! a pick from the list, Enter opened the list again and the transform stayed open.
//!
//! So a plain Enter or Escape that the box would not act on is taken out of the frame's input before it is read
//! (`PhotocraftApp::raw_input_hook`) and does what the bar's check mark and cancel button do, as the Crop tool's keys
//! do ([`crate::crop_ui::enter`]). The keys stay what they were while a text field has the keyboard (Enter enters its
//! value, Escape puts it back), while a menu or a list is open (Enter picks the row, Escape closes it), in a dialog,
//! while a button of the pointer is down and while a commit is already running. After Enter entered a field's value
//! the keyboard goes back to the picture, so the next Enter commits.

use craft::ui::runtime::focus;
use craft::ui::runtime::overlay;

use crate::PhotocraftApp;
use crate::canvas::document_display::CanvasHost;
use crate::crop_ui::enter::{pressed, to_canvas};

/// A text field outside a dialog has the keyboard while a transform is open: a field of the bar.
fn in_field(app: &PhotocraftApp, ctx: &egui::Context) -> bool {
    app.ui.transform.is_some() && !app.dialog_open() && app.ui.text_edit.is_none() && ctx.text_edit_focused()
}

/// Where [`before_input`] notes that Enter was pressed in a field, for the frame after it.
fn entered_slot() -> egui::Id {
    egui::Id::unique("photocraft.transform-field-entered")
}

/// Whether a plain Enter or Escape is the transform's now and the box itself would not act on it.
fn takes_keys(app: &PhotocraftApp, ctx: &egui::Context) -> bool {
    if app.ui.transform.is_none() || app.dialog_open() || app.ui.text_edit.is_some() || app.ui.canvas_tool_menu.is_some() || ctx.text_edit_focused() {
        return false;
    }
    if super::commit::committing(app).is_some() || ctx.input(|input| input.pointer.any_down()) || !overlay::open_popups(ctx).is_empty() {
        return false;
    }
    // The box takes its keys itself while the canvas, or nothing, has the keyboard.
    let on_canvas = !focus::has_any(ctx) || app.session.active_index().is_some_and(|idx| focus::has(ctx, CanvasHost::primary(app, idx).canvas_id()));
    !on_canvas
}

/// Before the frame reads its input: a plain Enter or Escape that is the transform's leaves `events`, and the
/// transform is committed or cancelled as the bar's check mark and cancel button do it. `true` when it took the key.
pub(crate) fn before_input(app: &mut PhotocraftApp, ctx: &egui::Context, events: &mut Vec<egui::Event>) -> bool {
    // The frame before, Enter entered a field's value and the field kept the keyboard: it goes to the picture now.
    let entered = ctx.data_mut(|data| {
        let entered = data.get_temp::<bool>(entered_slot()).is_some();
        data.remove::<bool>(entered_slot());
        entered
    });
    if entered && in_field(app, ctx) {
        to_canvas(app);
    }
    let Some(enter) = events.iter().find_map(pressed) else { return false };
    if enter && in_field(app, ctx) && overlay::open_popups(ctx).is_empty() {
        ctx.data_mut(|data| data.insert_temp(entered_slot(), true));
        ctx.request_repaint();
        return false;
    }
    if !takes_keys(app, ctx) {
        return false;
    }
    let taken = if enter { egui::Key::Enter } else { egui::Key::Escape };
    events.retain(|event| !matches!(event, egui::Event::Key { key, modifiers, .. } if *key == taken && modifiers.is_none()));
    // The keyboard first: a commit that ends the session has nothing left to hand it back from.
    to_canvas(app);
    super::tool_keys(app, (enter, !enter));
    ctx.request_repaint();
    true
}

#[cfg(test)]
mod tests;
