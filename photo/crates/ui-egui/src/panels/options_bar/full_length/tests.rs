//! The options of a tool in a window too narrow for all of them, as on a 1366 × 768 screen at 125 or 150 %.

use egui::accesskit::Role;
use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, Rect, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::PhotocraftApp;
use crate::state::Tool;

type App = Harness<'static, Box<PhotocraftApp>>;

/// Below this line lies the options bar no more.
const BAR_END: f32 = 72.0;

fn app(tool: Tool, width: f32) -> App {
    let mut h = Harness::builder().with_size(vec2(width, 560.0)).with_max_steps(64).build_eframe(move |cc| {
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

/// The part of the bar's `button` that is in view. (The task bar under a text has buttons of the same names.)
fn place(h: &App, button: &str) -> Rect {
    let mut found = h.query_all_by_role_and_label(Role::Button, button).map(|node| node.rect()).filter(|rect| rect.center().y < BAR_END);
    found.next().unwrap_or_else(|| panic!("{button} is not in the options bar"))
}

/// Swipes sideways over the bar `at` a point, to the end of its options.
fn swipe(h: &mut App, at: Pos2) {
    h.event(Event::PointerMoved(at));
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
}

/// What the laptop sweep found: the help and the Reset button lay past the end of the bar for good.
#[test]
fn the_last_crop_options_can_be_scrolled_to_in_a_narrow_window() {
    const RESET: &str = "Reset the crop box, image rotation, and aspect ratio settings";
    let mut h = app(Tool::Crop, 1093.0);
    let end = place(&h, "Search for tools, help, and more").min.x;
    let reset = place(&h, RESET);
    assert!(reset.width() < 1.0, "the window has no room for all the options: {reset:?} and {end}");
    assert!((reset.center().y - place(&h, "Home").center().y).abs() < 1.0, "the options stand on the line of the bar");
    swipe(&mut h, pos2(530.0, 50.0));
    let reset = place(&h, RESET);
    assert!(reset.width() > 16.0 && reset.min.x > 0.0 && reset.max.x < end, "a sideways scroll brings the last one into view: {reset:?} and {end}");
}

/// What the laptop sweep found: the alignment buttons stood under each other, out of the bar, and the last buttons lay
/// past its end for good.
#[test]
fn the_type_options_stay_on_their_line_and_can_be_scrolled_to_in_a_narrow_window() {
    const PANELS: &str = "Toggle Character and Paragraph panels";
    let mut h = app(Tool::Type, 911.0);
    h.state_mut().run("type.create", json!({"text": "Sale", "size": 24, "x": 60, "y": 120})).expect("a type layer");
    h.run_steps(2);
    let ctx = h.ctx.clone();
    crate::type_tool::edit_active(h.state_mut(), &ctx).expect("the text is edited");
    h.run_steps(4);
    let line = place(&h, "Home").center().y;
    for button in ["Left align text", "Center text", "Right align text", PANELS] {
        let at = place(&h, button);
        assert!((at.center().y - line).abs() < 1.0, "{button} stands on the line of the bar: {at:?} and {line}");
    }
    let end = place(&h, "Cancel any current edits").min.x;
    let last = place(&h, PANELS);
    assert!(last.width() < 1.0, "the window has no room for all the options: {last:?} and {end}");
    let over_a_button = place(&h, "Left align text").center();
    swipe(&mut h, over_a_button);
    let last = place(&h, PANELS);
    assert!(last.width() > 16.0 && last.min.x > 0.0 && last.max.x <= end, "a sideways scroll brings the last one into view: {last:?} and {end}");
}
