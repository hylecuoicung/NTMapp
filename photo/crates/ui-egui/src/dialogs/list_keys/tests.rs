//! Enter and Escape in a dialog after a click on one of its lists: the whole app, driven as a user drives it.

use craft::draw::ui::crop::CropRatio;
use craft::ui::runtime::overlay;
use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};

use crate::PhotocraftApp;

type App = Harness<'static, Box<PhotocraftApp>>;

/// The app with a small document.
fn app() -> App {
    let mut h = Harness::builder().with_size(vec2(1366.0, 700.0)).with_max_steps(64).build_eframe(|cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"width": 120, "height": 80, "background": "white"})).expect("a document");
        app.background_jobs = false;
        app
    });
    h.run_steps(8);
    h
}

fn press(h: &mut App, key: Key) {
    h.key_press(key);
    h.run_steps(4);
}

fn lists_open(h: &App) -> usize {
    overlay::open_popups(&h.ctx).len()
}

fn steps(h: &App) -> usize {
    h.state().session.active().expect("a document").history.past_len()
}

/// What the Size list of the open Ripple dialog says.
fn size(h: &App) -> Option<String> {
    let mut lists = h.query_all_by_role(Role::ComboBox).filter(|list| list.accesskit_node().label().is_some_and(|label| label.starts_with("Size")));
    lists.next().and_then(|list| list.accesskit_node().value())
}

/// Opens Ripple, and in it the list of sizes.
fn open_sizes(h: &mut App) {
    let ctx = h.ctx.clone();
    crate::menus::invoke(h.state_mut(), &ctx, "filter.distort.ripple", Value::Null).expect("Ripple asks");
    h.run_steps(4);
    let small = size(h).expect("Ripple has a list of sizes");
    h.query_all_by_role(Role::ComboBox).find(|list| list.accesskit_node().value().as_ref() == Some(&small)).expect("the list").click();
    h.run_steps(4);
    assert_eq!(lists_open(h), 1, "a click opens the list");
}

/// What the laptop sweep found in a hundred dialogs: Enter after a pick opened the list again.
#[test]
fn enter_confirms_after_a_pick_from_a_drop_down_list() {
    let mut h = app();
    let before = steps(&h);
    open_sizes(&mut h);
    h.query_all_by_label_contains("Large").next().expect("the entry").click();
    h.run_steps(4);
    assert!(h.state().dialog_open() && lists_open(&h) == 0, "a pick closes the list and not the dialog");
    assert_eq!(size(&h).as_deref(), Some("Large"));
    press(&mut h, Key::Enter);
    assert_eq!(lists_open(&h), 0, "Enter opens no list");
    assert!(!h.state().dialog_open(), "Enter confirms");
    assert_eq!(steps(&h), before + 1, "and the filter ran");
}

/// An open list keeps its keys: Enter picks the row the keyboard is on, and the next Enter confirms.
#[test]
fn enter_in_an_open_list_picks_a_row_and_the_dialog_stays() {
    let mut h = app();
    let before = steps(&h);
    open_sizes(&mut h);
    let old = size(&h);
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::Enter);
    assert!(h.state().dialog_open() && lists_open(&h) == 0, "Enter closes the list and not the dialog");
    assert_ne!(size(&h), old, "with the row it picked");
    assert_eq!(steps(&h), before);
    press(&mut h, Key::Enter);
    assert!(!h.state().dialog_open(), "the next Enter confirms");
    assert_eq!(steps(&h), before + 1);
}

/// Escape closes an open list first, then the dialog, which changed nothing.
#[test]
fn escape_closes_an_open_list_and_then_the_dialog() {
    let mut h = app();
    let before = steps(&h);
    open_sizes(&mut h);
    press(&mut h, Key::Escape);
    assert!(h.state().dialog_open() && lists_open(&h) == 0, "the first Escape is the list's");
    press(&mut h, Key::Escape);
    assert!(!h.state().dialog_open(), "the second is the dialog's");
    assert_eq!(steps(&h), before);
}

/// A click on a row of a list picks it, and then one Enter confirms and one Escape cancels.
#[test]
fn enter_confirms_and_escape_cancels_after_a_click_on_a_row() {
    for (key, deleted) in [(Key::Enter, true), (Key::Escape, false)] {
        let mut h = app();
        let crop = json!({"ratio": CropRatio::sides(4.0, 5.0), "size": h.state().ui.tool_options.crop.size});
        let preset = json!({"name": "Portrait", "tool": crate::crop_presets::TOOL, "options": {"toolOptions": {"crop": crop}}});
        h.state_mut().run("tool.presets.new", preset).expect("a crop preset is saved");
        crate::crop_presets::open_delete(h.state_mut()).expect("there is a preset to delete");
        h.run_steps(4);
        h.query_all_by_label("Portrait").last().expect("its row").click();
        h.run_steps(4);
        assert!(h.state().dialog_open(), "a click on a row picks it");
        press(&mut h, key);
        assert!(!h.state().dialog_open(), "{key:?} closes the dialog at once");
        assert_eq!(crate::crop_presets::open_delete(h.state_mut()).is_none(), deleted, "the preset is deleted after Enter alone");
    }
}
