//! NTMapp: on a small laptop the buttons that apply and cancel an open Free Transform, warp, crop or type edit stay on
//! the screen. A transform's bar stands inside the options bar, whose members scroll sideways when they do not fit.

use egui::accesskit::Role;
use egui::{Rect, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use photocraft_engine::Session;
use serde_json::json;

use crate::PhotocraftApp;
use crate::state::{TextEdit, Tool};

type H = Harness<'static, Box<PhotocraftApp>>;

/// The whole app in a window `width` wide with a filled layer active.
fn app(width: f32) -> H {
    let mut s = Session::new();
    for (id, params) in [
        ("file.new", json!({"width": 400, "height": 300})),
        ("layer.new.layer", json!({"name": "Red"})),
        ("select.rect", json!({"x": 100, "y": 80, "width": 200, "height": 150})),
        ("edit.fill", json!({"contents": "color", "color": "#ff0000"})),
        ("select.deselect", json!({})),
    ] {
        s.execute(id, params).expect(id);
    }
    let mut h = Harness::builder().with_size(vec2(width, 728.0)).with_step_dt(1.0 / 60.0).with_max_steps(64).build_eframe(move |cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        PhotocraftApp::with_context(cc.egui_ctx.clone(), s, crate::Services::default())
    });
    h.run_steps(8);
    h
}

/// [`app`] with the session of `command` open.
fn session(command: &str, width: f32) -> H {
    let mut h = app(width);
    let ctx = h.ctx.clone();
    crate::menus::invoke(h.state_mut(), &ctx, command, json!({})).expect(command);
    h.run_steps(12);
    h
}

/// The buttons in the top strip of the window: their names and rects.
fn bar_buttons(h: &H) -> Vec<(String, Rect)> {
    h.query_all_by_role(Role::Button)
        .filter(|node| node.rect().center().y < 80.0)
        .filter_map(|node| Some((node.accesskit_node().label()?, node.rect())))
        .collect()
}

/// [`app`] with a crop frame drawn on the picture.
fn crop(width: f32) -> H {
    let mut h = app(width);
    h.state_mut().ui.tool = Tool::Crop;
    h.run_steps(4);
    let centre = h.state().last_canvas_rect.center();
    h.drag_at(centre - vec2(60.0, 40.0));
    h.run_steps(2);
    for to in [centre, centre + vec2(60.0, 40.0)] {
        h.hover_at(to);
        h.run_steps(2);
    }
    h.drop_at(centre + vec2(60.0, 40.0));
    h.run_steps(8);
    assert!(crate::crop_ui::bar::commits_shown(h.state()), "a frame is drawn");
    h
}

/// [`app`] with the text of a type layer being edited.
fn type_edit(width: f32) -> H {
    let mut h = app(width);
    let made = h.state_mut().run("type.create", json!({"text": "AB", "size": 48, "x": 100, "y": 150})).expect("a type layer");
    h.state_mut().ui.tool = Tool::Type;
    let layer = made["layer"].as_u64().expect("its id");
    h.state_mut().ui.text_edit = Some(TextEdit { layer, document: None, caret: 1, anchor: 0, session: "s".into(), created: false, mask: false });
    h.run_steps(8);
    assert!(h.state().ui.text_edit.is_some(), "the text is being edited");
    h
}

/// What is missing on the screen of `h`, a window `width` wide with `what` open: its Commit and its Cancel button.
fn missing(h: &H, what: &str, width: f32) -> Vec<String> {
    let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(width, 728.0));
    let buttons = bar_buttons(h);
    let shown = |word: &str| buttons.iter().any(|(name, rect)| name.contains(word) && screen.contains_rect(*rect));
    let places = || buttons.iter().map(|(name, rect)| format!("{name} {:.0}..{:.0}", rect.min.x, rect.max.x)).collect::<Vec<_>>();
    ["Commit", "Cancel"].into_iter().filter(|word| !shown(word)).map(|word| format!("{what} at {width}: no {word} in {:?}", places())).collect()
}

#[test]
fn apply_and_cancel_of_an_open_session_stay_on_a_small_laptops_screen() {
    let mut off = Vec::new();
    for width in [1366.0, 1093.0, 911.0] {
        for command in ["edit.freeTransform", "edit.transform.warp", "edit.puppetWarp", "edit.perspectiveWarp"] {
            off.extend(missing(&session(command, width), command, width));
        }
        off.extend(missing(&crop(width), "a crop", width));
        off.extend(missing(&type_edit(width), "a type edit", width));
    }
    assert!(off.is_empty(), "{}", off.join("\n"));
}
