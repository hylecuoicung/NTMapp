//! NTMapp: the arrow keys stay the picture's.
//!
//! Two ways they opened a menu, or changed a setting, instead of moving the layer:
//!
//! - Alt+wheel zooms the picture. Letting go of Alt then read as a lone Alt press, which puts the keyboard on the menu
//!   bar, so the next arrow opened a menu. An Alt the wheel turned in is now reported as used. A lone Alt still
//!   reaches the menu bar. (A newer craft-libs counts the wheel turn itself; that part goes when the pin reaches it.)
//! - A click outside the picture (a list such as the blend mode, a panel tab or button) left the keyboard on that
//!   control, so the arrows went to it. They go to the picture now, and the keyboard with them. A control reached with
//!   Tab, F6, Alt or F10 keeps its arrows, as do text fields, open menus, lists and dialogs. So does a tab the
//!   framework gave the keyboard after a press elsewhere in its panel (a greyed field, a bare spot), and what the
//!   arrows move once it was clicked: an anchor, a handle or a guide on the picture, a point of a Curves graph.

use craft::ui::runtime::egui::input::alt_code_digits_taken;
use craft::ui::runtime::focus::{self, ActivateKeys, KeepKeys, KeyUse};
use craft::ui::runtime::overlay;
use egui::{Event, Key, Pos2};

use crate::PhotocraftApp;
use crate::canvas::document_display::CanvasHost;

/// What the last passes' input says about who the keys are for.
#[derive(Default)]
pub(crate) struct CanvasKeys {
    /// Where the pointer last pressed outside menus, lists and dialogs; none when Tab, F6, Alt or F10 moved the
    /// keyboard since.
    pressed_at: Option<Pos2>,
    /// The wheel turned during the Alt hold under way.
    wheel_in_alt: bool,
    /// The Alt hold under way had a key, a press or a wheel turn in it.
    used: bool,
    alt: bool,
}

impl CanvasKeys {
    /// A press outside menus, lists and dialogs is what last moved the keyboard.
    pub(crate) fn by_pointer(&self) -> bool {
        self.pressed_at.is_some()
    }
}

/// Before the frame reads its input.
pub(crate) fn before_input(app: &mut PhotocraftApp, ctx: &egui::Context, raw: &egui::RawInput) {
    let under_dialog = crate::crop_ui::enter::under_dialog(app);
    let popups = overlay::open_popups(ctx);
    // The Alt of an Alt+Tab is no lone Alt: it goes up as the window loses the keyboard, or is still down as the window
    // gets it back, and the Tab never came here.
    let switched = !raw.focused || raw.events.iter().any(|event| matches!(event, Event::WindowFocused(_)));
    let keys = &mut app.canvas_keys;
    let (mut arrow, mut report) = (false, false);
    for event in &raw.events {
        let alt = match event {
            Event::ModifiersChanged(modifiers) => Some(modifiers.alt),
            Event::Key { key: Key::AltLeft | Key::AltRight, pressed, .. } => Some(*pressed),
            _ => None,
        };
        if let Some(down) = alt {
            if down && !keys.alt {
                (keys.wheel_in_alt, keys.used) = (false, switched);
            }
            if keys.alt && !down {
                if keys.wheel_in_alt {
                    report = true;
                } else if !keys.used && !switched {
                    keys.pressed_at = None; // The menu bar takes the keyboard.
                }
            }
            keys.alt = down;
        }
        match event {
            // A wheel event can miss a held Alt on Windows, so the Alt key's own events count too.
            Event::MouseWheel { modifiers, .. } if keys.alt || modifiers.alt => (keys.wheel_in_alt, keys.used, report) = (true, true, true),
            Event::Zoom(_) if keys.alt => (keys.wheel_in_alt, keys.used, report) = (true, true, true),
            Event::PointerButton { pressed: true, pos, .. } => {
                keys.used = true;
                // A pick in a list or a dialog leaves the keyboard on the control that opened it.
                if !under_dialog && !popups.iter().any(|(_, _, area)| area.contains(*pos)) {
                    keys.pressed_at = Some(*pos);
                }
            }
            Event::Key { key: Key::Tab | Key::F6 | Key::F10, pressed: true, .. } | Event::AccessKitActionRequest(_) => keys.pressed_at = None,
            Event::Key { key: Key::AltLeft | Key::AltRight, .. } => {}
            Event::Key { key, pressed: true, .. } => {
                keys.used = true;
                arrow |= matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown);
            }
            Event::WindowFocused(false) => keys.alt = false,
            _ => {}
        }
    }
    if report {
        alt_code_digits_taken(ctx, raw.viewport_id);
    }
    if arrow && app.canvas_keys.pressed_at.is_some_and(|at| left_on_a_control(app, ctx, at)) {
        crate::crop_ui::enter::to_canvas(app);
    }
}

/// Whether the press at `at` left the keyboard on a control outside the picture, with no typing or choosing under way.
fn left_on_a_control(app: &PhotocraftApp, ctx: &egui::Context, at: Pos2) -> bool {
    let Some(idx) = app.session.active_index() else { return false };
    if app.ui.chrome.home.is_some() || crate::crop_ui::enter::under_dialog(app) || app.ui.text_edit.is_some() || ctx.text_edit_focused() {
        return false;
    }
    if app.ui.canvas_tool_menu.is_some() || !overlay::open_popups(ctx).is_empty() || !focus::has_any(ctx) {
        return false;
    }
    // Layer rows keep the arrows the tool does not use (`panels::layers_arrows_to_tool`).
    if app.layers_rows_focus.is_some() && ctx.memory(|memory| memory.focused()) == app.layers_rows_focus {
        return false;
    }
    let focused = focus::focused_rec(ctx);
    // What was clicked moves with the arrows itself: a control on the picture (they nudge it), or a point of a graph,
    // which has no other use for a key. A list, a slider or a tab beside the picture gives them up.
    let moves_itself = |keys: KeyUse| keys.nudge || (keys.moves && keys.activate == ActivateKeys::Neither && keys.keep == KeepKeys::None);
    if focused.as_ref().is_some_and(|rec| moves_itself(rec.stop.keys)) {
        return false;
    }
    let floating = app.ui.document_windows.floating.iter().map(|(group, _)| Some(group.id));
    let on_picture = std::iter::once(None).chain(floating).any(|window| focus::has(ctx, CanvasHost { idx, window }.canvas_id()));
    // A control of its own says where it is; a member of a group of controls does not.
    let elsewhere = focused.and_then(|rec| ctx.read_response(rec.stop.id)).is_some_and(|control| !control.rect.contains(at));
    !on_picture && !elsewhere
}

#[cfg(test)]
mod tests;
