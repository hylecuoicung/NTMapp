//! The Crop tool's options as the framework `CropBar`, and the preset list of the task bar. One handler turns the cells'
//! outputs into app calls.

use craft::draw::ui::crop::{CropBar, CropPresetList, CropRatioChange};
use craft::ui::contract::InBar;
use craft::ui::dialog::{Alert, HostedAlert};
use craft::ui::runtime::env::{Env, Overrides, in_room, with_env};
use egui::{Rect, UiBuilder, vec2};

use super::{document, handle_event, refit, reset, toggle_straighten, words};
use crate::PhotocraftApp;
use crate::state::Tool;

/// A width in points that has room for all the Crop options, in every language and size of the interface.
const ROOM: f32 = 2400.0;

/// The Crop options inside the options bar's `Bar`.
///
/// NTMapp: a window 1093 points wide (a 1366 × 768 screen at 125 %) has no room for all of them. The Fill field, which is
/// laid out as a row in their row, then took what was left of the bar's view and not its own width, so the options seemed
/// to fit, and the help and Reset buttons behind the field lay past the end of the bar with nothing to scroll to them.
/// Laid out in a room longer than any bar they are as long as they are, and the bar scrolls to the last one. (Not from
/// right to left, where the bar's far end is their start.)
pub(crate) fn bar(app: &mut PhotocraftApp, ui: &mut egui::Ui) {
    if crate::direction::is_rtl() {
        return options(app, ui);
    }
    let control = Env::of(ui).tokens.tokens().size.control.md;
    let line = ui.available_rect_before_wrap();
    let room = Rect::from_min_size(line.min, vec2(ROOM, line.height()));
    let row = Rect::from_center_size(room.center(), vec2(ROOM, control));
    let still_in_the_bar = |set: &mut Overrides| {
        set.values.set(InBar(true));
    };
    in_room(ui, room, |ui| {
        ui.scope_builder(UiBuilder::new().max_rect(row), |ui| with_env(ui, still_in_the_bar, |ui| options(app, ui)));
    });
}

/// The Crop options in their order.
fn options(app: &mut PhotocraftApp, ui: &mut egui::Ui) {
    let Some(document) = document(app) else { return };
    let mut settings = app.ui.tool_options.crop.clone();
    let users = crate::crop_presets::user_presets(app);
    let (armed, modified, entry) = {
        let tool = &app.canvas_tools.crop.tool;
        (tool.straighten_armed(), tool.modified(), tool.shows_selection_entry(&settings))
    };
    let words = words(app);
    let out = CropBar::new(&mut settings, &document)
        .user_presets(&users)
        .straighten(armed)
        .selection_entry(entry)
        .selection_chosen(entry)
        .can_reset(modified)
        .delete_forced(super::delete_forced(app))
        .content_aware(!super::content_aware_fill_greyed(app))
        .no_background(super::no_background(app))
        .help(words.fill_help.clone())
        .show(ui);
    if out.settings_changed || out.ratio.is_some() || out.selection {
        app.ui.tool_options.crop = settings.clone();
    }
    preset_outputs(app, out.ratio, out.new_preset, out.delete_preset, out.selection);
    if out.straighten {
        toggle_straighten(app);
    }
    if out.pick_color.is_some() {
        let rgb = settings.shield.custom_color.map(|v| f32::from(v) / 255.0);
        if let Err(message) = crate::color_picker_ui::open_for_target(app, "cropShield", "Color Picker (Crop Shield Color)", rgb) {
            crate::notices::error(app, message);
        }
    }
    if out.reset {
        reset(app);
    }
    if out.help {
        let message = format!(
            "{} {}\n{} {}",
            words.fill_help_background.as_str(),
            words.fill_help_background_text.as_str(),
            words.fill_help_content_aware.as_str(),
            words.fill_help_content_aware_text.as_str()
        );
        let alert = Alert::new(words.fill_help_title.clone(), message);
        // The alert takes the Escape of the pass it opens in, as an open dialog takes the one that closes it: the
        // canvas, drawn after the bar, would otherwise cancel the pending crop with it.
        if app.framework.dialogs.open_unless_open_in(ui.ctx(), HostedAlert::new(alert)).is_ok() {
            crate::window_keys::take_escape(ui.ctx());
        }
    }
    if let Some(range) = out.out_of_range {
        let alert = Alert::range(tl!("PhotoCraft").to_owned(), &range, &Env::of(ui));
        // An `Err` is the alert that was not opened because one is already up.
        let _ = app.framework.dialogs.open_unless_open(HostedAlert::new(alert));
    }
}

/// The task bar's preset list.
pub(crate) fn preset_list(app: &mut PhotocraftApp, ui: &mut egui::Ui) {
    let Some(document) = document(app) else { return };
    let mut settings = app.ui.tool_options.crop.clone();
    let users = crate::crop_presets::user_presets(app);
    let entry = app.canvas_tools.crop.tool.shows_selection_entry(&settings);
    let out = CropPresetList::new(&mut settings, &document).user_presets(&users).selection_entry(entry).selection_chosen(entry).show(ui);
    if out.ratio.is_some() || out.selection {
        app.ui.tool_options.crop = settings;
    }
    preset_outputs(app, out.ratio, out.new_preset, out.delete_preset, out.selection);
}

/// What a preset pick asks of the app, for the bar and the task bar alike.
fn preset_outputs(app: &mut PhotocraftApp, ratio: Option<CropRatioChange>, new_preset: bool, delete_preset: bool, selection: bool) {
    if let Some(change) = ratio {
        refit(app, change.editing);
        // NTMapp: a pick from the list is done with the keyboard, so Enter is the crop's next (`enter`).
        if !change.editing && !app.ctx().text_edit_focused() {
            super::enter::picked(app);
        }
    }
    if selection {
        let event = app.canvas_tools.crop.tool.take_selection_frame();
        handle_event(app, event);
    }
    if new_preset {
        crate::crop_presets::open_new(app);
    }
    if delete_preset {
        crate::crop_presets::open_delete(app);
    }
}

/// A key of what the bar shows of the Crop tool's frame: Straighten, Reset, the Selection entry, the ✓ and ⊘ cells, a
/// forced Delete Cropped Pixels (the active document's mode) and a greyed Content-Aware Fill (the active layer).
/// The task bar's Straighten and Cancel, the tool's keys and a drag of the frame change them without a command, so the
/// options bar's content version holds this key beside the tool options.
pub(crate) fn bar_key(app: &PhotocraftApp) -> Option<(bool, bool, bool, bool, bool, bool)> {
    if app.ui.tool != Tool::Crop {
        return None;
    }
    let tool = &app.canvas_tools.crop.tool;
    Some((
        tool.straighten_armed(),
        tool.modified(),
        tool.shows_selection_entry(&app.ui.tool_options.crop),
        commits_shown(app),
        super::delete_forced(app),
        !super::content_aware_fill_greyed(app),
    ))
}

/// The ✓ and ⊘ cells show for an edited frame or when accepting the default would trim off-canvas pixels.
pub(crate) fn commits_shown(app: &PhotocraftApp) -> bool {
    // NTMapp: also for a frame the bar fitted to a ratio (`enter::fitted_frame`).
    app.ui.tool == Tool::Crop
        && (super::pending(app)
            || app.canvas_tools.crop.tool.modified()
            || super::default_trim_frame(app).is_some()
            || super::enter::fitted_frame(app).is_some())
}

/// ✓ crops, ⊘ discards.
pub(crate) fn committed(app: &mut PhotocraftApp, apply: bool) {
    if apply {
        super::apply(app);
    } else {
        super::discard(app);
    }
}
