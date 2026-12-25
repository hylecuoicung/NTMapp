//! Options that keep their own length in an options bar too short for them.

use craft::ui::contract::InBar;
use craft::ui::runtime::env::{Env, Overrides, in_room, with_env};
use egui::{Rect, Ui, UiBuilder, vec2};

/// A width in points that has room for the options of any tool, in every language and size of the interface.
const ROOM: f32 = 2400.0;

/// Shows `options` as long as they are, however short the bar is.
///
/// NTMapp: options that are one row of their own squeeze in a bar too short for them. The Fill field of the Crop options
/// took what was left of the view instead of its own width, and the alignment buttons of the Type options wrapped
/// downwards out of the bar. Either way the options seemed to fit, and nothing scrolled to the last of them. A window
/// 1093 points wide (a 1366 × 768 screen at 125 %) is too short for the Crop options, and on Windows, where the bar has
/// the Share button too, for the Type options while a text is edited. Laid out in a room longer than any bar they are as
/// long as they are, and the bar scrolls to the last one. (Not from right to left, where the bar's far end is their
/// start.)
pub(super) fn show(ui: &mut Ui, options: impl FnOnce(&mut Ui)) {
    if crate::direction::is_rtl() {
        return options(ui);
    }
    let control = Env::of(ui).tokens.tokens().size.control.md;
    let line = ui.available_rect_before_wrap();
    let room = Rect::from_min_size(line.min, vec2(ROOM, line.height()));
    let row = Rect::from_center_size(room.center(), vec2(ROOM, control));
    let still_in_the_bar = |set: &mut Overrides| {
        set.values.set(InBar(true));
    };
    in_room(ui, room, |ui| {
        ui.scope_builder(UiBuilder::new().max_rect(row), |ui| with_env(ui, still_in_the_bar, options));
    });
}

#[cfg(test)]
mod tests;
