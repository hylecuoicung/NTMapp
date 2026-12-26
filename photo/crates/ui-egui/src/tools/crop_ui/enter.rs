//! NTMapp: Enter crops and Escape cancels the crop, whatever the keyboard was last on.
//!
//! The framework's frame takes Enter and Escape while the canvas or nothing has the keyboard, and only for a frame
//! that was drawn or changed on the canvas. Two cases fell outside that, and in both the keys did nothing for the crop:
//!
//! - A click in the bar (the ratio list, a button) leaves the keyboard on that control, so the keys went to it: after
//!   a ratio was picked from the list, Enter opened the list again.
//! - A frame the bar fitted to a ratio (the untouched frame, now a square) is still the default frame to the tool, so
//!   Enter had no crop to make and the bar showed no check mark.
//!
//! So a fitted frame counts as a crop to make ([`fitted_frame`]: the check mark and the cancel button show and the one
//! commit takes it), and a plain Enter or Escape that the frame would not act on is taken out of the frame's input
//! before it is read (`PhotocraftApp::raw_input_hook`) and does what the check mark and the cancel button do. The keys
//! stay what they were while a text field has the keyboard (Enter enters its value, Escape puts it back), while a menu
//! or a list is open (Enter picks the row, Escape closes it), in a dialog, on Home and during a drag. Space still
//! presses the control the keyboard is on.
//!
//! The keyboard also goes back to the picture once the bar is done with it, so the next Enter is the crop's and not
//! the control's again: after a pointer's pick from the ratio list ([`picked`]), in the frame of the pick, and after
//! Enter entered a field's value, before the next frame. A pick made with the keyboard leaves the keyboard on the
//! list: given to the picture in that frame, the picture, shown after the bar, would read the same Enter as its own
//! and crop.

use craft::behavior::geometry::CropBox;
use craft::behavior::kurbo::Rect;
use craft::ui::runtime::focus::{self, FocusTarget, KeepKeys};
use craft::ui::runtime::overlay;

use crate::PhotocraftApp;
use crate::canvas::document_display::CanvasHost;
use crate::state::Tool;

/// The untouched frame after the bar fitted it to a ratio or a size: it no longer covers the whole canvas, so cropping
/// to it changes the document. It is still a default frame, so leaving the tool never commits it.
pub(super) fn fitted_frame(app: &PhotocraftApp) -> Option<CropBox> {
    let tool = &app.canvas_tools.crop.tool;
    let session = tool.session();
    if app.ui.tool != Tool::Crop || !session.is_default() || session.from_selection() || session.dismissed() || tool.dragging() || tool.straighten_armed() {
        return None;
    }
    let canvas = app.session.active()?.doc.bounds();
    let frame = tool.frame().filter(CropBox::is_finite)?;
    let full = Rect::new(0.0, 0.0, f64::from(canvas.width()), f64::from(canvas.height()));
    // A ratio the canvas already has fits a frame a fraction of a pixel inside it: that is the canvas, not a crop.
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    let covers = near(frame.rect.x0, full.x0) && near(frame.rect.y0, full.y0) && near(frame.rect.x1, full.x1) && near(frame.rect.y1, full.y1);
    (frame.angle != 0.0 || !covers).then_some(frame)
}

/// Gives the keyboard to the picture: the frame's keys, and the tool's, are the next ones read. Inside a frame, only
/// when no key of that frame is still to be read (see the module's note).
pub(crate) fn to_canvas(app: &PhotocraftApp) {
    let Some(idx) = app.session.active_index() else { return };
    // `false` in a measuring run, which moves nothing: the keyboard stays where it is.
    let _ = focus::request(app.ctx(), FocusTarget::Id(CanvasHost::primary(app, idx).canvas_id()));
}

/// A dialog is in front of the picture. Keyboard Shortcuts is none of the dialogs `dialog_open` counts.
pub(crate) fn under_dialog(app: &PhotocraftApp) -> bool {
    app.dialog_open() || crate::prefs_ui::shortcuts_open(app)
}

/// Something in front of the picture has the keys: Home, a dialog, the type being edited, the search, or a menu or
/// picker of the canvas.
pub(crate) fn elsewhere(app: &PhotocraftApp) -> bool {
    app.ui.chrome.home.is_some()
        || under_dialog(app)
        || app.ui.text_edit.is_some()
        || app.ui.palette.open
        || app.ui.canvas_tool_menu.is_some()
        || app.ui.brush_picker.is_some()
}

/// Whether the active document's canvas, or nothing, has the keyboard: the canvas's own controls get the keys then.
pub(crate) fn on_canvas(app: &PhotocraftApp, ctx: &egui::Context) -> bool {
    !focus::has_any(ctx) || app.session.active_index().is_some_and(|idx| focus::has(ctx, CanvasHost::primary(app, idx).canvas_id()))
}

/// A text field that Enter enters the value of has the keyboard. In a field of several lines (a note) Enter is a new
/// line, and the field keeps the keyboard.
pub(crate) fn one_line_field(ctx: &egui::Context) -> bool {
    let lines = |keep: KeepKeys| matches!(keep, KeepKeys::BlockArrows | KeepKeys::Tab);
    ctx.text_edit_focused() && !focus::focused_rec(ctx).is_some_and(|rec| lines(rec.stop.keys.keep))
}

/// A field of one line has the keyboard while the Crop tool is picked: a ratio or size field of the bar.
fn in_field(app: &PhotocraftApp, ctx: &egui::Context) -> bool {
    app.ui.tool == Tool::Crop && !elsewhere(app) && one_line_field(ctx)
}

/// Where [`before_input`] notes that Enter was pressed in a field, for the frame after it.
fn entered_slot() -> egui::Id {
    egui::Id::unique("photocraft.crop-field-entered")
}

/// The bar's list made a pick. A pointer's pick gives the keyboard to the picture; a key's leaves it on the list.
pub(super) fn picked(app: &PhotocraftApp) {
    if app.ctx().input(|input| input.pointer.any_released() || input.pointer.any_click()) {
        to_canvas(app);
    }
}

/// Whether a plain Enter or Escape is the crop's now and the frame itself would not act on it.
fn takes_keys(app: &PhotocraftApp, ctx: &egui::Context) -> bool {
    if app.ui.tool != Tool::Crop || elsewhere(app) || ctx.text_edit_focused() {
        return false;
    }
    // An open transform is in front of the frame: the keys are its own (`transform_tool::enter`).
    if app.ui.transform.is_some() {
        return false;
    }
    let tool = &app.canvas_tools.crop.tool;
    if tool.dragging() || !overlay::open_popups(ctx).is_empty() {
        return false;
    }
    let pending = tool.session().applies();
    if !pending && fitted_frame(app).is_none() && super::default_trim_frame(app).is_none() {
        return false;
    }
    // A pending frame takes its keys itself while the canvas, or nothing, has the keyboard.
    !(pending && on_canvas(app, ctx))
}

/// The press of a plain Enter (`Some(true)`) or Escape (`Some(false)`) in `event`.
pub(crate) fn pressed(event: &egui::Event) -> Option<bool> {
    match event {
        egui::Event::Key { key: key @ (egui::Key::Enter | egui::Key::Escape), pressed: true, modifiers, .. } if modifiers.is_none() => {
            Some(*key == egui::Key::Enter)
        }
        _ => None,
    }
}

/// Takes the plain Enter (`enter`) or Escape out of `events`.
pub(crate) fn take(events: &mut Vec<egui::Event>, enter: bool) {
    let taken = if enter { egui::Key::Enter } else { egui::Key::Escape };
    events.retain(|event| !matches!(event, egui::Event::Key { key, modifiers, .. } if *key == taken && modifiers.is_none()));
}

/// Before the frame reads its input: a plain Enter or Escape that is the crop's leaves `events`, and the crop is made
/// or dropped as the bar's check mark and cancel button make and drop it.
pub(crate) fn before_input(app: &mut PhotocraftApp, ctx: &egui::Context, events: &mut Vec<egui::Event>) {
    // The frame before, Enter entered a field's value and the field kept the keyboard: it goes to the picture now.
    let entered = ctx.data_mut(|data| {
        let entered = data.get_temp::<bool>(entered_slot()).is_some();
        data.remove::<bool>(entered_slot());
        entered
    });
    if entered && in_field(app, ctx) {
        to_canvas(app);
    }
    let Some(enter) = events.iter().find_map(pressed) else { return };
    if enter && in_field(app, ctx) && overlay::open_popups(ctx).is_empty() {
        ctx.data_mut(|data| data.insert_temp(entered_slot(), true));
        ctx.request_repaint();
        return;
    }
    if !takes_keys(app, ctx) {
        return;
    }
    take(events, enter);
    if enter {
        super::apply(app);
    } else {
        super::discard(app);
    }
    to_canvas(app);
    ctx.request_repaint();
}

#[cfg(test)]
pub(crate) mod tests;
