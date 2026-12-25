//! Enter and Escape in Free Transform after the bar had the keyboard: the whole app, driven as a user drives it.

use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::PhotocraftApp;

type App = Harness<'static, Box<PhotocraftApp>>;

/// The app with a filled layer on a 1200 × 800 document and Free Transform open on it.
fn app() -> App {
    let mut h = Harness::builder().with_size(vec2(1366.0, 700.0)).with_max_steps(64).build_eframe(|cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"width": 1200, "height": 800})).expect("a document");
        app.run("layer.new.layer", json!({})).expect("a layer");
        app.run("edit.fill", json!({"color": "#d19980"})).expect("a fill");
        app.background_jobs = false;
        app
    });
    h.run_steps(8);
    let ctx = h.ctx.clone();
    crate::menus::invoke(h.state_mut(), &ctx, "edit.freeTransform", json!({})).expect("Free Transform opens");
    h.run_steps(8);
    assert!(open(&h), "Free Transform is open");
    h
}

fn open(h: &App) -> bool {
    h.state().ui.transform.is_some()
}

fn lists_open(h: &App) -> usize {
    craft::ui::runtime::overlay::open_popups(&h.ctx).len()
}

/// Opens the bar's Interpolation list with a click. In a wide interface font, as Windows has, the bar is longer than
/// this window and the list stands past its edge until the bar is scrolled.
fn open_interpolation(h: &mut App) {
    h.query_all_by_label("Interpolation").next().expect("the bar's Interpolation list").scroll_to_me();
    h.run_steps(6);
    let list = h.query_all_by_label("Interpolation").next().expect("the list is still in the bar");
    let at = list.rect();
    list.click();
    h.run_steps(6);
    assert_eq!(lists_open(h), 1, "the list at {at:?} opens on a click");
}

fn pick_interpolation(h: &mut App, entry: &str) {
    open_interpolation(h);
    h.query_all_by_label(entry).next().expect("the entry").click();
    h.run_steps(6);
    assert_eq!(lists_open(h), 0, "a pick closes the list");
}

fn press(h: &mut App, key: Key) {
    h.key_press(key);
    h.run_steps(8);
}

/// Where the transformed layer's pixels are.
fn layer_bounds(h: &App) -> photocraft_geom::Rect {
    let st = h.state().session.active().expect("a document");
    st.doc.layer(st.active_layer.expect("an active layer")).expect("the layer").surface().expect("pixels").content_bounds()
}

fn history_len(h: &App) -> usize {
    h.state().session.active().expect("a document").history.entries().len()
}

/// A pick from the Interpolation list left the keyboard on the list: Enter opened it again and committed nothing.
#[test]
fn enter_commits_after_a_pick_from_the_bars_list() {
    let mut h = app();
    pick_interpolation(&mut h, "Bilinear");
    assert!(open(&h), "a pick keeps the transform open");
    press(&mut h, Key::Enter);
    assert!(!open(&h), "Enter commits the transform");
    assert_eq!(lists_open(&h), 0, "and opens no list");
}

#[test]
fn escape_cancels_after_a_pick_from_the_bars_list() {
    let mut h = app();
    let before = history_len(&h);
    pick_interpolation(&mut h, "Bilinear");
    press(&mut h, Key::Escape);
    assert!(!open(&h), "Escape cancels the transform");
    assert_eq!(history_len(&h), before, "and adds no step");
}

/// In the open list the keys are the list's: Enter picks a row and the transform stays open.
#[test]
fn enter_in_the_open_list_picks_a_row() {
    let mut h = app();
    open_interpolation(&mut h);
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::Enter);
    assert_eq!(lists_open(&h), 0, "Enter picks the row and closes the list");
    assert!(open(&h), "the transform stays open");
    open_interpolation(&mut h);
    press(&mut h, Key::Escape);
    assert_eq!(lists_open(&h), 0, "Escape closes the list");
    assert!(open(&h), "the transform stays open");
}

/// Enter in a field of the bar enters the value; the next Enter commits it.
#[test]
fn enter_in_a_bar_field_enters_the_value_and_the_next_enter_commits() {
    let mut h = app();
    let (before, steps) = (layer_bounds(&h), history_len(&h));
    h.get_by_label("Horizontal skew").click();
    h.run_steps(4);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    h.event(egui::Event::Text("20".into()));
    h.run_steps(3);
    press(&mut h, Key::Enter);
    assert!(open(&h), "Enter in the field enters the value and keeps the transform open");
    assert_eq!(history_len(&h), steps, "with nothing committed yet");
    press(&mut h, Key::Enter);
    assert!(!open(&h), "the next Enter commits");
    assert_eq!(history_len(&h), steps + 1, "in one step");
    assert_ne!(layer_bounds(&h), before, "the layer is skewed");
}

/// Home covers the picture, so its Enter and Escape never end the transform behind it.
#[test]
fn enter_and_escape_on_home_leave_the_hidden_transform_alone() {
    for key in [Key::Enter, Key::Escape] {
        let mut h = app();
        crate::canvas::start_screen::toggle_home(h.state_mut());
        h.run_steps(8);
        press(&mut h, Key::Tab);
        assert!(craft::ui::runtime::focus::has_any(&h.ctx), "a control has the keyboard");
        press(&mut h, key);
        assert!(open(&h), "{key:?} on Home leaves the transform open");
    }
}

/// Enter in the Notes panel is a new line of the note, and the note keeps the keyboard.
#[test]
fn a_note_keeps_the_keyboard_after_enter() {
    let mut h = app();
    crate::crop_ui::enter::tests::write_in_a_note(&mut h);
    assert!(open(&h), "the transform stays open");
}
