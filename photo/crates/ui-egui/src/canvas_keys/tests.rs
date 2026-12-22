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

#[test]
fn arrows_after_a_list_was_used_with_the_mouse_move_the_layer_and_leave_the_list_alone() {
    let mut h = harness();
    let list = h.get_by_label("Blend Mode").rect().center();
    let blend = |h: &App| {
        let open = h.state().session.active().expect("document");
        open.active_layer.and_then(|id| open.doc.layer(id)).expect("layer").blend
    };
    let normal = blend(&h);
    let click = |h: &mut App, at: egui::Pos2| {
        h.event(Event::PointerMoved(at));
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        }
        h.run_steps(3);
    };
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
