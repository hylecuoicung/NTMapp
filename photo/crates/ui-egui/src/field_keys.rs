//! NTMapp: a value entered in a field gives the keyboard back to the picture.
//!
//! In the reference application a field of the options bar or of a panel has the keyboard only while it is typed in:
//! Enter enters the value, Escape puts the old one back, and after either the next letter picks a tool and the arrows
//! move the layer. Here both left the keyboard in the field: the letter was lost in it and the arrows changed its
//! number, and an Escape with nothing typed went on to the app, which dropped the selection.
//!
//! - Enter ([`before_input`]): the field enters its value first, so the frame after it hands the keyboard over.
//! - Escape ([`escape_leaves`]): for the frame of that Escape the framework's fields give the keyboard up with it
//!   (`RootEnv::escape_leaves_fields`). Not always on: in a popup the one Escape would leave the field and keep the popup
//!   open. A typed number applies as it is typed, so the bars put the old one back
//!   ([`left_by`](crate::option_cells::left_by)); [`Kept`] does it for the cells that report no cancel.
//! - A panel in an OS window of its own ([`show_panel`]): its keys do not pass the app's input hook.
//!
//! Fields of a dialog, a menu or a list keep their keys, as do text of several lines and every field while type is
//! edited. Shift+Enter enters a value and stays in the field.
//!
//! Free Transform takes the keyboard as it opens: after a click on a layer row the arrows otherwise pick another layer,
//! as the rows keep them while a box is open (`panels::layers_arrows_to_tool`).

use craft::draw::ui::crop::CropSizeFields;
use craft::ui::runtime::focus::{self, KeepKeys};
use craft::ui::runtime::{keys, measure, overlay};
use egui::{Context, Event, Id, Key, RawInput, ViewportId};

use crate::PhotocraftApp;
use crate::crop_ui::enter::{pressed, to_canvas};

/// What the frames before this one saw.
#[derive(Clone, Default)]
struct Seen {
    /// The field Enter was pressed in, in the frame before.
    entered: Option<Id>,
    /// The frame before had an Escape for the field with the keyboard.
    escaped: bool,
    /// The field with the keyboard, and what the cells of [`Kept`] held when it took it.
    kept: Option<(Id, Kept)>,
    /// The open Free Transform that was given the keyboard.
    transform: Option<u64>,
}

fn slot() -> Id {
    Id::unique("photocraft.field-keys")
}

/// The values of the framework's cells that keep a typed number on Escape and report no cancel: the marquees' Width and
/// Height, and the Crop tool's W × H × Resolution.
#[derive(Clone)]
struct Kept {
    marquee: [f32; 2],
    crop: CropSizeFields,
}

impl Kept {
    fn of(app: &PhotocraftApp) -> Self {
        let options = &app.ui.tool_options;
        Self { marquee: [options.marquee_width, options.marquee_height], crop: options.crop.size.clone() }
    }

    fn put_back(self, app: &mut PhotocraftApp) {
        let now = Self::of(app);
        if now.marquee != self.marquee {
            let options = &mut app.ui.tool_options;
            [options.marquee_width, options.marquee_height] = self.marquee;
        }
        if now.crop != self.crop {
            app.ui.tool_options.crop.size = self.crop;
            crate::crop_ui::refit(app, false);
        }
    }
}

/// Something in front of the picture and the panels has the keyboard, or the type being edited.
fn elsewhere(app: &PhotocraftApp) -> bool {
    app.ui.chrome.home.is_some()
        || app.dialog_open()
        || app.ui.text_edit.is_some()
        || app.ui.palette.open
        || app.ui.canvas_tool_menu.is_some()
        || app.ui.brush_picker.is_some()
}

/// A menu, a list or a popover is open. The flyout of a panel collapsed to its icon is a popup to the framework too; here
/// it is a panel, unless it closes when the keyboard leaves it (Auto-Collapse Iconic Panels).
fn popup_open(app: &PhotocraftApp, ctx: &Context) -> bool {
    let panel = app.ui.flyout.is_some() && !app.session.prefs().workspace.auto_collapse_icon_panels;
    overlay::open_popups(ctx).len() > usize::from(panel)
}

/// The field of one line that has the keyboard. Enter in a text of several lines is a line break.
fn one_line_field(ctx: &Context) -> Option<Id> {
    let lines = |keep: KeepKeys| matches!(keep, KeepKeys::BlockArrows | KeepKeys::Tab);
    let one_line = ctx.text_edit_focused() && !focus::focused_rec(ctx).is_some_and(|rec| lines(rec.stop.keys.keep));
    ctx.memory(|memory| memory.focused()).filter(|_| one_line)
}

/// Whether this frame's Escape is for a field of a bar or a panel, which gives the keyboard up with it.
pub(crate) fn escape_leaves(app: &PhotocraftApp, ctx: &Context, raw: &RawInput) -> bool {
    raw.events.iter().any(|event| pressed(event) == Some(false)) && !elsewhere(app) && one_line_field(ctx).is_some() && !popup_open(app, ctx)
}

/// Before the frame reads its input: the keyboard goes to the picture after Enter in a field and as Free Transform
/// opens.
pub(crate) fn before_input(app: &mut PhotocraftApp, ctx: &Context, raw: &RawInput) {
    let mut seen = ctx.data_mut(|data| data.remove_temp::<Seen>(slot())).unwrap_or_default();
    let field = one_line_field(ctx);
    let free = !elsewhere(app) && !popup_open(app, ctx);

    // An alert about the value is in front of the field now: the field keeps the keyboard to correct it.
    if let Some(entered) = seen.entered.take()
        && free
        && field == Some(entered)
    {
        leave(app, ctx, entered);
    }
    seen.entered = field.filter(|_| !elsewhere(app) && raw.events.iter().any(|event| pressed(event) == Some(true)));

    let escaped = std::mem::replace(&mut seen.escaped, app.framework.escape_leaves_fields);
    if seen.kept.as_ref().is_some_and(|(id, _)| field != Some(*id))
        && let Some((_, kept)) = seen.kept.take()
        && escaped
    {
        kept.put_back(app);
    }
    if seen.kept.is_none() {
        seen.kept = field.map(|id| (id, Kept::of(app)));
    }
    if seen.entered.is_some() || seen.escaped {
        ctx.request_repaint();
    }

    let open = app.ui.transform.as_ref().map(|transform| transform.id);
    if open.is_none() || free {
        let rows = app.layers_rows_clicked && app.layers_rows_focus.is_some() && ctx.memory(|memory| memory.focused()) == app.layers_rows_focus;
        // A field left with its number typed gives the keyboard up as the box opens (Ctrl+T); one clicked later keeps it.
        if open.is_some() && (seen.transform != open || (field.is_none() && rows && raw.events.iter().any(is_arrow))) {
            to_canvas(app);
        }
        seen.transform = open;
    }
    ctx.data_mut(|data| data.insert_temp(slot(), seen));
}

fn is_arrow(event: &Event) -> bool {
    matches!(event, Event::Key { key: Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown, pressed: true, .. })
}

/// Takes the keyboard from `field`: it goes to the picture, or to nothing with no document open.
fn leave(app: &PhotocraftApp, ctx: &Context, field: Id) {
    if app.session.active_index().is_some() {
        to_canvas(app);
    } else {
        ctx.memory_mut(|memory| memory.surrender_focus(field));
    }
}

/// Shows the body of the docked or floating `panel`. In an OS window of its own, a field that read an Enter or an
/// Escape gives the keyboard up there, so the window's next letter picks a tool.
pub(crate) fn show_panel(app: &mut PhotocraftApp, ui: &mut egui::Ui, panel: &str) {
    let ctx = ui.ctx().clone();
    let room = ui.max_rect();
    // The window's other panels show bodies of their own, and one of them may hold the field.
    let here = |field: &Id| ctx.read_response(*field).is_some_and(|response| room.contains(response.rect.center()));
    // The runtime takes an Escape that goes to a field out of the window's events, and leaves an Enter there.
    let ends = || !keys::escape_places(&ctx).is_empty() || ctx.input(|input| input.raw.events.iter().any(|event| pressed(event).is_some()));
    let own_window = ctx.viewport_id() != ViewportId::ROOT && !measure::active(&ctx);
    let field = own_window.then(|| one_line_field(&ctx)).flatten().filter(|field| ends() && here(field) && !elsewhere(app));
    let field = field.filter(|_| overlay::open_popups(&ctx).is_empty());
    crate::panels::region_versions::show_panel(app, ui, panel);
    // An alert the value opened is in front of the field now: the field keeps the keyboard to correct it.
    if let Some(field) = field.filter(|_| !app.dialog_open()) {
        ctx.memory_mut(|memory| memory.surrender_focus(field));
    }
}

#[cfg(test)]
mod tests;
