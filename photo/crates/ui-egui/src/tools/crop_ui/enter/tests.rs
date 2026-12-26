//! Enter and Escape with the Crop tool after the bar had the keyboard: the whole app, driven as a user drives it.

use egui::{Key, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::crop_ui::{self, bar};
use crate::{PhotocraftApp, Tool};

type App = Harness<'static, Box<PhotocraftApp>>;

const CANVAS: (u32, u32) = (1200, 800);

/// The app with a 1200 × 800 document and the Crop tool picked.
fn app() -> App {
    let mut h = Harness::builder().with_size(vec2(1366.0, 700.0)).with_max_steps(64).build_eframe(|cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"width": CANVAS.0, "height": CANVAS.1})).expect("a document");
        app.background_jobs = false;
        app
    });
    h.run_steps(8);
    h.state_mut().ui.tool = Tool::Crop;
    h.run_steps(4);
    h
}

fn size(h: &App) -> (u32, u32) {
    let doc = &h.state().session.active().expect("a document").doc;
    (doc.size.width, doc.size.height)
}

fn lists_open(h: &App) -> usize {
    craft::ui::runtime::overlay::open_popups(&h.ctx).len()
}

fn open_ratio_list(h: &mut App) {
    h.query_all_by_label_contains("Crop ratio").next().expect("the bar's ratio list").click();
    h.run_steps(4);
    assert_eq!(lists_open(h), 1, "the ratio list opens on a click");
}

fn pick_ratio(h: &mut App, entry: &str) {
    open_ratio_list(h);
    h.query_all_by_label_contains(entry).next().expect("the entry").click();
    h.run_steps(6);
    assert_eq!(lists_open(h), 0, "a pick closes the list");
}

/// Draws a frame well inside the picture.
fn draw(h: &mut App) {
    h.drag_at(pos2(520.0, 300.0));
    h.run_steps(2);
    for to in [pos2(650.0, 380.0), pos2(780.0, 460.0)] {
        h.hover_at(to);
        h.run_steps(2);
    }
    h.drop_at(pos2(780.0, 460.0));
    h.run_steps(4);
    assert!(crop_ui::pending(h.state()), "a drag on the picture draws a frame");
}

fn press(h: &mut App, key: Key) {
    h.key_press(key);
    h.run_steps(6);
}

/// The report: a ratio picked from the list fitted the frame, and Enter opened the list again instead of cropping.
#[test]
fn enter_crops_to_the_ratio_picked_from_the_list() {
    let mut h = app();
    pick_ratio(&mut h, "Square");
    assert_eq!(size(&h), CANVAS, "a pick crops nothing");
    assert!(bar::commits_shown(h.state()), "the fitted frame is a crop to make: the check mark shows");
    press(&mut h, Key::Enter);
    let (w, hgt) = size(&h);
    assert!(w == hgt && w < CANVAS.0, "Enter crops to the square: {w} x {hgt}");
    assert_eq!(lists_open(&h), 0, "Enter opens no list");
}

/// The keyboard is on the ratio list's own control (opened, then closed with Escape): Enter is the crop's, not the control's.
#[test]
fn enter_crops_a_drawn_frame_while_a_bar_control_has_the_keyboard() {
    let mut h = app();
    draw(&mut h);
    open_ratio_list(&mut h);
    press(&mut h, Key::Escape);
    assert_eq!(lists_open(&h), 0, "Escape closes the list");
    assert!(crop_ui::pending(h.state()), "and leaves the crop");
    press(&mut h, Key::Enter);
    let (w, hgt) = size(&h);
    assert!(w < CANVAS.0 && hgt < CANVAS.1, "Enter crops to the drawn frame: {w} x {hgt}");
    assert_eq!(lists_open(&h), 0, "Enter opens no list");
}

#[test]
fn escape_drops_a_drawn_frame_while_a_bar_control_has_the_keyboard() {
    let mut h = app();
    draw(&mut h);
    open_ratio_list(&mut h);
    press(&mut h, Key::Escape);
    press(&mut h, Key::Escape);
    assert!(!crop_ui::pending(h.state()) && !bar::commits_shown(h.state()), "the second Escape drops the crop");
    assert_eq!(size(&h), CANVAS);
}

/// Keyboard Shortcuts is none of the dialogs the framework counts. With the keyboard on one of its controls, here the tab
/// that was clicked, Enter is still its own: OK.
#[test]
fn enter_in_keyboard_shortcuts_crops_nothing_behind_it() {
    for drawn in [true, false] {
        let mut h = app();
        if drawn {
            draw(&mut h);
        } else {
            // The tool frames what is selected, and the menu still has the command.
            h.state_mut().ui.tool = Tool::Move;
            h.state_mut().run("select.rect", json!({"x": 200, "y": 200, "width": 400, "height": 300})).expect("a selection");
            h.run_steps(4);
            h.state_mut().ui.tool = Tool::Crop;
            h.run_steps(4);
        }
        crate::prefs_ui::open_shortcuts(h.state_mut(), 0);
        h.run_steps(4);
        h.get_by_role_and_label(egui::accesskit::Role::Tab, "Menus").click();
        h.run_steps(4);
        press(&mut h, Key::Enter);
        assert_eq!(size(&h), CANVAS, "drawn {drawn}: Enter cropped the picture behind the dialog");
        assert!(!crate::prefs_ui::shortcuts_open(h.state()), "drawn {drawn}: Enter is OK");
    }
}

/// An open list keeps its keys: Enter picks the row the keyboard is on and crops nothing.
#[test]
fn enter_in_the_open_list_picks_a_row() {
    let mut h = app();
    draw(&mut h);
    let before = h.state().ui.tool_options.crop.ratio;
    open_ratio_list(&mut h);
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::Enter);
    assert_eq!(lists_open(&h), 0, "Enter closes the list");
    assert_ne!(h.state().ui.tool_options.crop.ratio, before, "with the row it picked");
    assert_eq!(size(&h), CANVAS, "and crops nothing");
}

/// A field's Enter enters its value; the field then lets the keyboard go, so the next Enter crops.
#[test]
fn enter_in_a_ratio_field_enters_the_value_and_the_next_enter_crops() {
    let mut h = app();
    pick_ratio(&mut h, "Square");
    h.query_all_by_label("Width").next().expect("the bar's Width field").click();
    h.run_steps(4);
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    h.event(egui::Event::Text("3".into()));
    h.run_steps(3);
    press(&mut h, Key::Enter);
    assert_eq!(size(&h), CANVAS, "the field's Enter crops nothing");
    press(&mut h, Key::Enter);
    let (w, hgt) = size(&h);
    assert!(w > 2 * hgt && hgt < CANVAS.1, "the next Enter crops to 3 : 1: {w} x {hgt}");
}

/// A ratio the canvas already has leaves nothing to crop: no check mark, and Enter brings no list back.
#[test]
fn a_ratio_the_canvas_already_has_is_no_crop() {
    let mut h = app();
    pick_ratio(&mut h, "Original Ratio");
    assert!(!bar::commits_shown(h.state()));
    press(&mut h, Key::Enter);
    assert_eq!(size(&h), CANVAS);
    assert_eq!(lists_open(&h), 0, "Enter opens no list");
}

/// Home covers the picture, so its Enter and Escape never crop or drop the frame behind it.
#[test]
fn enter_and_escape_on_home_leave_the_hidden_crop_alone() {
    for key in [Key::Enter, Key::Escape] {
        let mut h = app();
        pick_ratio(&mut h, "Square");
        crate::canvas::start_screen::toggle_home(h.state_mut());
        h.run_steps(6);
        press(&mut h, key);
        assert_eq!(size(&h), CANVAS, "{key:?} on Home crops nothing");
        assert!(bar::commits_shown(h.state()), "{key:?} on Home leaves the crop to make");
    }
}

/// Enter in the Notes panel is a new line of the note: the letters after it go into the note, not to the picture.
#[test]
fn a_note_keeps_the_keyboard_after_enter() {
    let mut h = app();
    write_in_a_note(&mut h);
    assert_eq!(h.state().ui.tool, Tool::Crop, "no letter picked a tool");
}

/// Types a letter, Enter and a letter into a new note of the Notes panel, and checks that the note got all three.
pub(crate) fn write_in_a_note(h: &mut App) {
    crate::analysis::create_note(h.state_mut(), 40.0, 40.0).expect("a note");
    h.run_steps(6);
    assert!(h.query_by_label("1 / 1").is_some(), "the Notes panel shows the note");
    assert!(h.ctx.text_edit_focused(), "a new note takes the keyboard");
    h.event(egui::Event::Text("b".into()));
    h.run_steps(3);
    press(h, Key::Enter);
    h.event(egui::Event::Text("e".into()));
    h.run_steps(3);
    assert_eq!(h.state().session.active().expect("a document").doc.notes[0].text, "b\ne");
}
