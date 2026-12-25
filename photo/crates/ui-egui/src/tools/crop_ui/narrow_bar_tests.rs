//! The Crop options in a window too narrow for all of them, as on a 1366 × 768 screen at 125 %.

use egui::accesskit::Role;
use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, Rect, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::PhotocraftApp;
use crate::state::Tool;

type App = Harness<'static, Box<PhotocraftApp>>;

fn app() -> App {
    let mut h = Harness::builder().with_size(vec2(1093.0, 560.0)).with_max_steps(64).build_eframe(|cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"width": 400, "height": 300, "background": "white"})).expect("a document");
        app.background_jobs = false;
        app.sync_views();
        crate::tool_memory::select(&mut app, Tool::Crop);
        app
    });
    h.run_steps(8);
    h
}

/// The part of `button` that is in view.
fn place(h: &App, button: &str) -> Rect {
    h.get_by_role_and_label(Role::Button, button).rect()
}

/// What the laptop sweep found: the help and the Reset button lay past the end of the bar for good.
#[test]
fn the_last_crop_options_can_be_scrolled_to_in_a_narrow_window() {
    const RESET: &str = "Reset the crop box, image rotation, and aspect ratio settings";
    let mut h = app();
    let end = place(&h, "Search for tools, help, and more").min.x;
    let reset = place(&h, RESET);
    assert!(reset.width() < 1.0, "the window has no room for all the options: {reset:?} and {end}");
    assert!((reset.center().y - place(&h, "Home").center().y).abs() < 1.0, "the options stand on the line of the bar");
    h.event(Event::PointerMoved(pos2(530.0, 50.0)));
    for _ in 0..20 {
        h.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(-30.0, 0.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Trackpad,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(10);
    let reset = place(&h, RESET);
    assert!(reset.width() > 16.0 && reset.min.x > 0.0 && reset.max.x < end, "a sideways scroll brings the last one into view: {reset:?} and {end}");
}
