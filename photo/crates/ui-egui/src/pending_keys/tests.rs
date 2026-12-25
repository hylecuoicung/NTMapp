//! Enter and Escape for a path and a text begun on the picture, after a click in the options bar: the whole app, driven
//! as a user drives it.

use craft::ui::runtime::{focus, overlay};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use photocraft_doc::LayerContent;
use serde_json::json;

use crate::PhotocraftApp;
use crate::state::Tool;
use crate::type_tool;

type App = Harness<'static, Box<PhotocraftApp>>;

/// Below this line lies the options bar no more.
const BAR_END: f32 = 72.0;

/// Ctrl as the system reports it.
const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

fn app(tool: Tool) -> App {
    let mut h = Harness::builder().with_size(vec2(1366.0, 700.0)).with_max_steps(64).build_eframe(move |cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"width": 400, "height": 300, "background": "white"})).expect("a document");
        app.background_jobs = false;
        app.sync_views();
        crate::tool_memory::select(&mut app, tool);
        app
    });
    h.run_steps(8);
    h
}

fn click(h: &mut App, at: Pos2) {
    h.event(Event::PointerMoved(at));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(1);
    }
    h.run_steps(3);
}

fn press(h: &mut App, modifiers: Modifiers, key: Key) {
    h.key_press_modifiers(modifiers, key);
    h.run_steps(4);
}

/// The middle of the control `role` in the options bar whose name begins with `name`.
fn in_bar(h: &App, role: Role, name: &str) -> Pos2 {
    let mut found =
        h.query_all_by_role(role).filter(|node| node.rect().max.y < BAR_END && node.accesskit_node().label().is_some_and(|label| label.starts_with(name)));
    found.next().expect("the control is in the options bar").rect().center()
}

/// A path of three points with the Pen, then a pick from the bar's Mode list, which keeps the keyboard.
fn path_after_a_pick() -> App {
    let mut h = app(Tool::Pen);
    for at in [[100.0, 80.0], [260.0, 90.0], [220.0, 200.0]] {
        let at = crate::canvas::testing::to_screen(h.state(), at);
        click(&mut h, at);
    }
    assert!(h.state().ui.pen.is_some(), "the path is under way");
    let list = in_bar(&h, Role::ComboBox, "");
    click(&mut h, list);
    assert_eq!(overlay::open_popups(&h.ctx).len(), 1, "a click opens the list");
    let entry = h.query_all_by_label("Shape").map(|node| node.rect().center()).find(|at| at.y > BAR_END).expect("the list offers Shape");
    click(&mut h, entry);
    assert!(overlay::open_popups(&h.ctx).is_empty(), "a pick closes it");
    assert!(focus::has_any(&h.ctx) && h.state().ui.pen.is_some(), "the list has the keyboard, and the path is still under way");
    h
}

/// What the laptop sweep found: neither key ended the path until the picture was clicked.
#[test]
fn enter_and_escape_end_a_path_after_a_pick_from_the_options_bar() {
    for key in [Key::Enter, Key::Escape] {
        let mut h = path_after_a_pick();
        press(&mut h, Modifiers::NONE, key);
        assert!(overlay::open_popups(&h.ctx).is_empty(), "{key:?} opens no list");
        assert!(h.state().ui.pen.is_none(), "{key:?} ends the path");
    }
}

/// The strokes of the Remove tool that wait for one of the keys, with the keyboard on a list of the bar.
#[test]
fn enter_and_escape_end_the_strokes_to_remove_from_the_options_bar() {
    for (key, steps) in [(Key::Enter, 1), (Key::Escape, 0)] {
        let mut h = app(Tool::Remove);
        h.state_mut().ui.tool_options.remove_after_each_stroke = false;
        crate::retouch_ui::remove_pending_add(h.state_mut(), &[[100.0, 100.0, 1.0], [130.0, 100.0, 1.0]]);
        h.run_steps(4);
        h.query_all_by_role(Role::ComboBox).find(|list| list.rect().max.y < BAR_END).expect("the bar has a list").focus();
        h.run_steps(4);
        assert!(focus::has_any(&h.ctx) && !h.state().remove_pending.is_empty(), "the list has the keyboard, and the strokes wait");
        let done = |h: &App| h.state().session.active().expect("a document").history.past_len();
        let before = done(&h);
        press(&mut h, Modifiers::NONE, key);
        assert!(overlay::open_popups(&h.ctx).is_empty(), "{key:?} opens no list");
        assert!(h.state().remove_pending.is_empty(), "{key:?} ends the strokes");
        assert_eq!(done(&h), before + steps, "Enter alone applies them");
    }
}

/// A text of 24 points being edited, with the keyboard in the bar's size field.
fn text_with_the_size_clicked() -> App {
    let mut h = app(Tool::Type);
    h.state_mut().run("type.create", json!({"text": "Sale", "size": 24, "x": 60, "y": 120})).expect("a type layer");
    h.run_steps(2);
    let ctx = h.ctx.clone();
    type_tool::edit_active(h.state_mut(), &ctx).expect("the text is edited");
    h.run_steps(4);
    assert!(type_tool::editor_has_keys(&h.ctx), "the text has the keyboard");
    let field = in_bar(&h, Role::SpinButton, "Set font size");
    click(&mut h, field);
    assert!(h.ctx.text_edit_focused() && !type_tool::editor_has_keys(&h.ctx), "the field has it after a click");
    h
}

/// The sizes in the active type layer, in points.
fn sizes(h: &App) -> Vec<f32> {
    let state = h.state().session.active().expect("a document");
    let layer = state.active_layer.and_then(|id| state.doc.layer(id)).expect("the type layer is active");
    let LayerContent::Text(text) = &layer.content else { panic!("a type layer") };
    text.char_runs().iter().map(|run| run.style.size_pt).collect()
}

/// What the laptop sweep found: after Escape in the field no further Escape reached the text.
#[test]
fn escape_in_the_size_field_gives_the_keyboard_back_to_the_text() {
    let mut h = text_with_the_size_clicked();
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().ui.text_edit.is_some(), "the first Escape is the field's");
    assert!(type_tool::editor_has_keys(&h.ctx), "and the text has the keyboard again");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().ui.text_edit.is_none(), "the next one ends the edit");
}

/// The field deals with its Escape first: a text that took the keyboard before that made it enter the typed size.
#[test]
fn escape_in_the_size_field_drops_the_typed_size() {
    let mut h = text_with_the_size_clicked();
    press(&mut h, CTRL, Key::A);
    h.event(Event::Text("36".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(sizes(&h), [24.0], "the text keeps its size");
    assert!(h.state().ui.text_edit.is_some() && type_tool::editor_has_keys(&h.ctx), "and has the keyboard again");
}

/// What the laptop sweep found: Ctrl+Enter in the field looked for a path to make a selection from.
#[test]
fn ctrl_enter_in_the_size_field_enters_the_size_and_ends_the_edit() {
    let mut h = text_with_the_size_clicked();
    press(&mut h, CTRL, Key::A);
    h.event(Event::Text("36".into()));
    h.run_steps(2);
    press(&mut h, CTRL, Key::Enter);
    assert!(h.state().ui.text_edit.is_none(), "the edit is committed");
    assert_eq!(sizes(&h), [36.0], "with the size that was typed");
    assert!(!h.state().ui.status_error, "{}", h.state().ui.status);
}
