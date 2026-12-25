//! #571: tools leave hidden layers alone, as in Photoshop. Auto-Select never picks a hidden layer,
//! and painting on or moving a hidden target layer is refused at the press with Photoshop's
//! "the target layer is hidden" instead of changing pixels nobody can see.
//!
//! NTMapp: so do the menus: Clear, Cut, Fill, the adjustments and the filters are greyed on a hidden layer.

use photocraft_doc::{LayerContent, LayerId};
use photocraft_geom::Rect;
use serde_json::json;

use crate::PhotocraftApp;
use crate::canvas::{ToolEvent, tool_event};
use crate::state::Tool;

/// A 64×64 document with a painted layer covering (8..24)², hidden and active.
fn app(tool: Tool) -> (Box<PhotocraftApp>, LayerId) {
    let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
    app.session.execute("file.new", json!({"width": 64, "height": 64})).unwrap();
    app.sync_views();
    app.session.execute("layer.new.layer", json!({})).unwrap();
    app.session
        .edit("paint", |doc, a| {
            doc.layer_mut(a.unwrap()).unwrap().surface_mut().unwrap().fill_rect(Rect::new(8, 8, 24, 24), &[1.0, 0.0, 0.0, 1.0]);
            Ok(())
        })
        .unwrap();
    let id = app.session.active().unwrap().active_layer.unwrap();
    app.session.execute("layer.setProps", json!({"layer": id.0, "visible": false})).unwrap();
    app.ui.tool = tool;
    app.ui.extras.snap = false;
    (app, id)
}

fn drag(app: &mut PhotocraftApp, from: [f64; 2], to: [f64; 2]) {
    let m = egui::Modifiers::NONE;
    tool_event(app, ToolEvent::Down { x: from[0], y: from[1], pressure: 1.0 }, m);
    tool_event(app, ToolEvent::Move { x: to[0], y: to[1], pressure: 1.0 }, m);
    tool_event(app, ToolEvent::Up { x: to[0], y: to[1] }, m);
}

/// The messages of the alerts open on the dialog host.
fn alerts(app: &PhotocraftApp) -> Vec<String> {
    app.framework
        .dialogs
        .open_dialogs()
        .into_iter()
        .filter(|d| d.key.as_deref() == Some("alert"))
        .filter_map(|d| d.fields.and_then(|f| f.get("message").and_then(|m| m.as_str().map(str::to_string))))
        .collect()
}

fn steps(app: &PhotocraftApp) -> usize {
    app.session.active().unwrap().history.entries().len()
}

fn bounds(app: &PhotocraftApp, id: LayerId) -> Rect {
    app.session.active().unwrap().doc.layer(id).unwrap().surface().unwrap().content_bounds()
}

#[test]
fn auto_select_skips_hidden_layers() {
    let (mut app, id) = app(Tool::Move);
    drag(&mut app, [16.0, 16.0], [30.0, 16.0]);
    assert!(app.session.active().unwrap().selected_layers().is_empty(), "the hidden layer and locked Background are skipped");
    assert_eq!(bounds(&app, id), Rect::new(8, 8, 24, 24), "the hidden layer stayed put");
}

#[test]
fn moving_a_hidden_target_layer_is_refused() {
    let (mut app, id) = app(Tool::Move);
    app.ui.tool_options.move_auto_select = false;
    let n = steps(&app);
    drag(&mut app, [16.0, 16.0], [30.0, 16.0]);
    assert!(app.ui.status_error && app.ui.status.contains("target layer is hidden"), "{}", app.ui.status);
    assert_eq!((bounds(&app, id), steps(&app)), (Rect::new(8, 8, 24, 24), n));
}

#[test]
fn painting_a_hidden_layer_is_refused_at_the_press() {
    for tool in [Tool::Brush, Tool::Eraser, Tool::ColorReplacement, Tool::PaintBucket, Tool::Gradient, Tool::CloneStamp] {
        let (mut app, id) = app(tool);
        // The live Gradient makes a new Gradient Fill layer; the classic one paints the target.
        app.ui.tool_options.gradient_classic = true;
        let n = steps(&app);
        tool_event(&mut app, ToolEvent::Down { x: 30.0, y: 30.0, pressure: 1.0 }, egui::Modifiers::NONE);
        assert!(!crate::canvas::testing::in_gesture(&app) && app.live_stroke.is_none(), "{tool:?}: no stroke started");
        // The Brush (#11898), the Classic gradient (#12017), the Paint Bucket (#12537), the Clone
        // Stamp (#12608) and Color Replacement (#11924) say so in an alert, the other tools in the status bar.
        let alerts = alerts(&app);
        let alert = alerts.iter().any(|m| m.contains("target layer is hidden"));
        if matches!(tool, Tool::Brush | Tool::Gradient | Tool::PaintBucket | Tool::CloneStamp | Tool::ColorReplacement) {
            assert!(alert, "{tool:?}: {alerts:?}");
        } else {
            assert!(app.ui.status.contains("target layer is hidden") && alerts.is_empty(), "{tool:?}: {}", app.ui.status);
        }
        tool_event(&mut app, ToolEvent::Up { x: 40.0, y: 40.0 }, egui::Modifiers::NONE);
        assert_eq!((bounds(&app, id), steps(&app)), (Rect::new(8, 8, 24, 24), n), "{tool:?}");
        // Shown again, the same press paints.
        app.session.execute("layer.setProps", json!({"layer": id.0, "visible": true})).unwrap();
        app.ui.status.clear();
        tool_event(&mut app, ToolEvent::Down { x: 30.0, y: 30.0, pressure: 1.0 }, egui::Modifiers::NONE);
        assert!(!app.ui.status.contains("hidden"), "{tool:?}");
    }
}

#[test]
fn the_live_gradient_still_works_over_a_hidden_layer() {
    // The live Gradient adds a Gradient Fill layer rather than painting the target, so a hidden
    // target doesn't stop it; the hidden layer's pixels stay as they were.
    let (mut app, id) = app(Tool::Gradient);
    app.ui.tool_options.gradient_classic = false;
    let layers = app.session.active().unwrap().doc.layers.len();
    drag(&mut app, [4.0, 30.0], [60.0, 30.0]);
    assert!(!app.ui.status.contains("hidden"), "{}", app.ui.status);
    assert_eq!(app.session.active().unwrap().doc.layers.len(), layers + 1, "a Gradient Fill layer was added");
    assert_eq!(bounds(&app, id), Rect::new(8, 8, 24, 24));
}

/// Menu items that would change the layer's pixels, Smooth Skin, Local Adjustments and Content-Aware Fill among them.
const EDITS: [&str; 16] = [
    "edit.clear",
    "edit.cut",
    "edit.fill",
    "edit.fillForeground",
    "edit.stroke",
    "edit.contentAwareFill",
    "image.adjustments.invert",
    "image.adjustments.levels",
    "image.autoTone",
    "image.applyImage",
    "layer.new.layerViaCut",
    "filter.blur.gaussianBlur",
    "filter.smoothSkin",
    "filter.liquify",
    "filter.cameraRaw",
    crate::local_adjust::COMMAND,
];

fn show(app: &mut PhotocraftApp, id: LayerId, visible: bool) {
    app.run("layer.setProps", json!({"layer": id.0, "visible": visible})).unwrap();
}

/// Each is greyed; its menu item and its shortcut say why, open no dialog and change nothing. Shown, the layer takes them.
#[test]
fn edits_of_a_hidden_layer_are_greyed_and_say_why() {
    let (mut app, id) = app(Tool::Move);
    app.run("select.rect", json!({"x": 10, "y": 10, "width": 8, "height": 8})).unwrap();
    let ctx = app.ctx().clone();
    let (doc, n) = (app.session.active().unwrap().doc.clone(), steps(&app));
    for command in EDITS {
        assert!(!crate::menus::is_enabled(&app, command), "{command} is greyed");
        let refused = crate::menus::invoke(&mut app, &ctx, command, json!({})).unwrap_err();
        assert!(refused.contains("target layer is hidden"), "{command}: {refused}");
        app.ui.status.clear();
        crate::shortcut_dispatch::dispatch(&mut app, &ctx, command);
        assert!(app.ui.status_error && app.ui.status.contains("target layer is hidden"), "{command}: {:?}", app.ui.status);
        assert!(app.framework.dialogs.open_dialogs().is_empty(), "{command} opens nothing");
    }
    // Content-Aware Fill onto a new layer and the like go past the menus: the engine answers for what they change.
    assert!(app.run("filter.blur.gaussianBlur", json!({"radius": 2})).unwrap_err().contains("target layer is hidden"));
    assert_eq!((&*app.session.active().unwrap().doc, steps(&app)), (&*doc, n));
    show(&mut app, id, true);
    for command in EDITS {
        assert!(crate::menus::is_enabled(&app, command), "{command} is live on the shown layer");
    }
}

/// Inside a hidden group the layer is hidden too; its targeted mask still takes an adjustment, a smart object a filter.
#[test]
fn a_targeted_mask_and_a_smart_object_stay_live_when_hidden() {
    let (mut app, id) = app(Tool::Move);
    show(&mut app, id, true);
    app.run("layer.groupLayers", json!({})).unwrap();
    let group = app.session.active().unwrap().active_layer.unwrap();
    show(&mut app, group, false);
    app.run("layer.select", json!({"layer": id.0})).unwrap();
    assert!(!crate::menus::is_enabled(&app, "image.adjustments.invert"));
    let ctx = app.ctx().clone();
    app.run("layer.layerMask.revealAll", json!({})).unwrap();
    assert!(app.layer_mask_targeted(), "a new mask is the target");
    assert!(crate::menus::is_enabled(&app, "image.adjustments.invert") && crate::menus::is_enabled(&app, "filter.blur.gaussianBlur"));
    let before = app.session.active().unwrap().doc.layer(id).unwrap().clone();
    crate::menus::invoke(&mut app, &ctx, "image.adjustments.invert", json!({})).unwrap();
    let after = app.session.active().unwrap().doc.layer(id).unwrap().clone();
    assert!(after.surface() == before.surface() && after.mask != before.mask, "the mask is inverted, not the photo");
    app.run("edit.undo", json!({})).unwrap();
    app.ui.mask_target = false;
    app.run("channel.target", json!({"channel": "composite"})).unwrap();
    assert!(!crate::menus::is_enabled(&app, "image.adjustments.invert"), "the pixels are the target again");

    app.run("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
    for command in ["image.adjustments.invert", "filter.blur.gaussianBlur", "filter.smoothSkin", crate::local_adjust::COMMAND] {
        assert!(crate::menus::is_enabled(&app, command), "{command} becomes a smart filter");
    }
}

/// A filter on a type layer asks to rasterize it; on a hidden one that would throw the text away and then be refused.
#[test]
fn a_filter_never_rasterizes_a_hidden_type_layer() {
    let (mut app, _) = app(Tool::Move);
    let text = LayerId(app.run("type.create", json!({"text": "Hi", "size": 20, "x": 8, "y": 40})).unwrap()["layer"].as_u64().unwrap());
    show(&mut app, text, false);
    let ctx = app.ctx().clone();
    assert!(!crate::menus::is_enabled(&app, "filter.blur.gaussianBlur"));
    crate::shortcut_dispatch::dispatch(&mut app, &ctx, "filter.blur.gaussianBlur");
    assert!(app.ui.status.contains("target layer is hidden"), "{}", app.ui.status);
    assert!(crate::menus::invoke(&mut app, &ctx, "filter.blur.gaussianBlur", json!({})).is_err());
    assert!(app.framework.dialogs.open_dialogs().is_empty(), "nothing asks to rasterize it");
    assert!(matches!(app.session.active().unwrap().doc.layer(text).unwrap().content, LayerContent::Text(_)));
    show(&mut app, text, true);
    assert!(crate::menus::is_enabled(&app, "filter.blur.gaussianBlur"), "shown, it asks");
}

/// Content-Aware Move with Transform On Drop puts up no box over a move that would be refused at its Enter.
#[test]
fn a_content_aware_move_on_a_hidden_layer_opens_no_box() {
    let (mut app, id) = app(Tool::ContentAwareMove);
    app.run("select.rect", json!({"x": 10, "y": 10, "width": 8, "height": 8})).unwrap();
    app.ui.tool_options.cam_transform_on_drop = true;
    crate::retouch_ui::finish_content_aware_move(&mut app, [12.0, 12.0], [18.0, 16.0]);
    assert!(app.ui.cam_transform.is_none());
    assert!(app.ui.status_error && app.ui.status.contains("target layer is hidden"), "{}", app.ui.status);
    show(&mut app, id, true);
    crate::retouch_ui::finish_content_aware_move(&mut app, [12.0, 12.0], [18.0, 16.0]);
    assert!(app.ui.cam_transform.is_some(), "shown, the box comes up");
}
