use egui::{Event, Key, Modifiers, PointerButton, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use crate::PhotocraftApp;
use crate::state::Tool;

type App = Harness<'static, Box<PhotocraftApp>>;

/// A document whose second layer holds a red box at (100, 100), with the Move tool.
fn harness() -> App {
    let mut h = Harness::builder().with_size(vec2(1366.0, 700.0)).with_max_steps(64).build_eframe(|cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"width": 1200, "height": 800})).expect("new");
        app.run("layer.new.layer", json!({})).expect("layer");
        app.run("select.rect", json!({"x": 100, "y": 100, "width": 200, "height": 150})).expect("select");
        app.run("edit.fill", json!({"color": "#ff0000"})).expect("fill");
        app.run("select.deselect", json!({})).expect("deselect");
        app.ui.tool = Tool::Move;
        app.background_jobs = false;
        app
    });
    h.run_steps(4);
    h
}

fn alt(h: &mut App, pressed: bool) {
    let modifiers = if pressed { Modifiers::ALT } else { Modifiers::NONE };
    h.event(Event::ModifiersChanged(modifiers));
    h.event(Event::Key { key: Key::AltLeft, physical_key: None, pressed, repeat: false, modifiers });
    h.run_steps(2);
}

fn layer_left(h: &App) -> i32 {
    let doc = &h.state().session.active().expect("document").doc;
    let layer = h.state().session.active().and_then(|open| open.active_layer).and_then(|id| doc.layer(id)).expect("layer");
    layer.surface().expect("pixels").content_bounds().x0
}

/// Presses → and asserts the layer moved by it, with no menu open.
fn assert_nudges(h: &mut App, after: &str) {
    let before = layer_left(h);
    h.key_press(Key::ArrowRight);
    h.run_steps(3);
    assert!(layer_left(h) > before, "{after}: the arrow did not move the layer");
    assert!(craft::ui::runtime::overlay::open_popups(&h.ctx).is_empty(), "{after}: the arrow opened a menu");
}

#[test]
fn an_alt_wheel_zoom_leaves_the_arrows_with_the_picture() {
    let mut h = harness();
    let at = h.state().last_canvas_rect.center();
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    alt(&mut h, true);
    h.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::ALT,
    });
    h.run_steps(3);
    alt(&mut h, false);
    assert_nudges(&mut h, "Alt+wheel");
}

fn blend(h: &App) -> photocraft_color::BlendMode {
    let open = h.state().session.active().expect("document");
    open.active_layer.and_then(|id| open.doc.layer(id)).expect("layer").blend
}

fn click(h: &mut App, at: egui::Pos2) {
    h.event(Event::PointerMoved(at));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    h.run_steps(3);
}

#[test]
fn arrows_after_a_list_was_used_with_the_mouse_move_the_layer_and_leave_the_list_alone() {
    let mut h = harness();
    let list = h.get_by_label("Blend Mode").rect().center();
    let normal = blend(&h);
    click(&mut h, list);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_nudges(&mut h, "Blend Mode, closed");
    assert_eq!(blend(&h), normal, "the arrow changed the blend mode");

    click(&mut h, list);
    let multiply = h.get_by_label("Multiply").rect().center();
    click(&mut h, multiply);
    let picked = blend(&h);
    assert_ne!(picked, normal, "the pick set the blend mode");
    assert_nudges(&mut h, "Blend Mode, picked");
    assert_eq!(blend(&h), picked, "the arrow changed the blend mode");
}

/// The blend mode picked with the mouse, so the keyboard is on its list.
fn with_a_mode_picked() -> App {
    let mut h = harness();
    let list = h.get_by_label("Blend Mode").rect().center();
    click(&mut h, list);
    let multiply = h.get_by_label("Multiply").rect().center();
    click(&mut h, multiply);
    h
}

/// Keyboard Shortcuts is none of the dialogs the framework counts. After a click in it the arrows are still its own, also
/// with the keyboard on the check box that was clicked.
#[test]
fn arrows_in_keyboard_shortcuts_leave_the_layer_behind_it_alone() {
    use egui::accesskit::Role;
    for (role, name) in [(Role::Tab, "Menus"), (Role::CheckBox, "Use Legacy Channel Shortcuts")] {
        let mut h = harness();
        let before = layer_left(&h);
        crate::prefs_ui::open_shortcuts(h.state_mut(), 0);
        h.run_steps(4);
        let at = h.get_by_role_and_label(role, name).rect().center();
        click(&mut h, at);
        h.key_press(Key::ArrowRight);
        h.run_steps(3);
        assert_eq!(layer_left(&h), before, "after a click on {name} the arrow moved the layer behind the dialog");
    }
}

/// The window loses the keyboard to another program, or gets it back, in one batch with `events`.
fn window_focused(h: &mut App, focused: bool, events: &[Event]) {
    h.input_mut().events.extend(events.iter().cloned());
    h.input_mut().events.push(Event::WindowFocused(focused));
    h.input_mut().focused = focused;
    h.run_steps(2);
}

const ALT_UP: [Event; 2] =
    [Event::Key { key: Key::AltLeft, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }, Event::ModifiersChanged(Modifiers::NONE)];

/// Alt+Tab to another program and back: Windows reports the Alt let go together with the lost window, and never the
/// Tab. The menu bar takes no keyboard then, so the arrow after it is still the picture's.
#[test]
fn arrows_after_a_visit_to_another_program_still_move_the_layer() {
    let mut h = with_a_mode_picked();
    let picked = blend(&h);
    alt(&mut h, true);
    window_focused(&mut h, false, &ALT_UP);
    window_focused(&mut h, true, &[]);
    assert_nudges(&mut h, "Alt+Tab");
    assert_eq!(blend(&h), picked, "the arrow changed the blend mode");
}

/// Coming back with Alt+Tab and Alt still down: that Alt was pressed in the other program, and letting it go here is no
/// lone Alt either.
#[test]
fn arrows_after_coming_back_with_alt_still_down_move_the_layer() {
    let mut h = with_a_mode_picked();
    let picked = blend(&h);
    window_focused(&mut h, false, &[]);
    window_focused(&mut h, true, &[Event::ModifiersChanged(Modifiers::ALT)]);
    h.input_mut().events.extend(ALT_UP);
    h.run_steps(2);
    assert_nudges(&mut h, "back with Alt held");
    assert_eq!(blend(&h), picked, "the arrow changed the blend mode");
}

/// An anchor clicked on the picture has the keyboard, and the arrows are its own.
#[test]
fn arrows_move_the_anchor_clicked_on_the_picture() {
    let mut h = harness();
    h.state_mut().ui.tool = Tool::DirectSelection;
    let path = json!({"subpaths": [{"closed": true, "knots": [[400, 300], [700, 300], [700, 500], [400, 500]]}]});
    h.state_mut().run("path.set", json!({"name": "work", "path": path})).expect("a path");
    h.run_steps(4);
    let anchor = |h: &App| h.state().session.active().expect("document").doc.work_path.as_ref().expect("a path").subpaths[0].knots[0].anchor;
    let pos = crate::canvas::testing::to_screen(h.state(), [400.0, 300.0]);
    h.event(Event::PointerMoved(pos));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(1);
    }
    h.run_steps(2);
    for _ in 0..2 {
        let before = anchor(&h).x;
        h.key_press(Key::ArrowRight);
        h.run_steps(3);
        assert!(anchor(&h).x > before, "the arrow did not move the anchor");
    }
}
