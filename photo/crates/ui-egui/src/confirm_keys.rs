//! NTMapp: Enter commits and Escape cancels Puppet Warp, Perspective Warp and Perspective Crop, whatever the keyboard
//! was last on.
//!
//! A warp's controls read the two keys only while one of their own pins or corners has the keyboard. A click on the mesh,
//! a plane just drawn and the options bar give it to none of them: Enter did nothing then, or opened the bar's list
//! again, and Escape went on to the app, which turned the view back or dropped the selection with the warp still open.
//! Perspective Crop's quad reads them while the canvas or nothing has the keyboard, so not after its bar had it.
//!
//! So a plain Enter or Escape is taken out of the frame's input before it is read (`PhotocraftApp::raw_input_hook`) and
//! does what the bar's check mark and cancel button do, as the Crop tool's keys do ([`crate::crop_ui::enter`]). The keys
//! stay what they were while a text field has the keyboard (Enter enters its value, Escape puts it back), while a menu
//! or a list is open, in a dialog, on Home and while a button of the pointer is down (Escape ends the drag). After Enter
//! entered a field's value the keyboard goes back to the picture, so the next Enter commits.

use craft::ui::runtime::overlay;
use egui::{Context, Event, Id};

use crate::PhotocraftApp;
use crate::crop_ui::enter::{elsewhere, on_canvas, one_line_field, pressed, take, to_canvas};
use crate::distort_ui::open_warp;
use crate::perspective_crop_ui;

/// Where [`before_input`] notes that Enter was pressed in a field, for the frame after it.
fn entered_slot() -> Id {
    Id::unique("photocraft.warp-field-entered")
}

/// Before the frame reads its input: a plain Enter or Escape that is the open warp's, or the finished quad's, leaves
/// `events` and ends it. `true` while one is open: a transform or a crop behind it gets no key.
pub(crate) fn before_input(app: &mut PhotocraftApp, ctx: &Context, events: &mut Vec<Event>) -> bool {
    let entered = ctx.data_mut(|data| data.remove_temp::<bool>(entered_slot())).is_some();
    let warp = open_warp::open(app);
    if !warp && perspective_crop_ui::menu_document(app).is_none() {
        return false;
    }
    if elsewhere(app) || !overlay::open_popups(ctx).is_empty() {
        return true;
    }
    // The frame before, Enter entered a field's value and the field kept the keyboard: it goes to the picture now.
    if entered && one_line_field(ctx) {
        to_canvas(app);
    }
    let Some(enter) = events.iter().find_map(pressed) else { return true };
    if ctx.text_edit_focused() {
        if enter && one_line_field(ctx) {
            ctx.data_mut(|data| data.insert_temp(entered_slot(), true));
            ctx.request_repaint();
        }
        return true;
    }
    let on_canvas = on_canvas(app, ctx);
    // The quad takes the keys itself while the canvas, or nothing, has the keyboard.
    if ctx.input(|input| input.pointer.any_down()) || (!warp && on_canvas) {
        return true;
    }
    take(events, enter);
    // The keyboard first: a commit that ends the session has nothing left to hand it back from.
    if !on_canvas {
        to_canvas(app);
    }
    match (warp, enter) {
        (true, commit) => open_warp::finish(app, commit),
        (false, true) => perspective_crop_ui::apply(app),
        (false, false) => perspective_crop_ui::cancel(app),
    }
    ctx.request_repaint();
    true
}
