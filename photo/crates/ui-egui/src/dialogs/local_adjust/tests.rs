//! Filter ▸ Local Adjustments…: the window edits a Camera Raw Smart Filter's masks (or applies masks to a layer), its
//! handles move them on the canvas, the canvas previews them, OK is one undoable step, and the stored form of 0.23
//! opens as it was.

use craft::ui::patterns::form_dialogs::{FieldValue, HostedParamDialog};
use photocraft_algo::camera_raw::masks::{LocalMask, MaskShape};
use photocraft_doc::{LayerContent, LayerId};
use photocraft_engine::Session;
use serde_json::{Value, json};

use super::*;
use crate::canvas::testing::{press, release, shown};

/// A grey layer turned into a Smart Object with a Camera Raw Smart Filter set with `raw`.
fn smart_with_raw(raw: Value) -> (Box<PhotocraftApp>, LayerId) {
    let mut s = Session::new();
    s.execute("file.new", json!({"width": 80, "height": 60, "background": "#ffffff"})).unwrap();
    s.execute("layer.new.layer", json!({})).unwrap();
    s.execute("edit.fill", json!({"contents": "color", "color": "#808080"})).unwrap();
    let id = s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap()["layer"].as_u64().unwrap();
    s.execute("filter.cameraRaw", raw).unwrap();
    let mut app = PhotocraftApp::new(s, crate::Services::default());
    app.background_jobs = false;
    (app, LayerId(id))
}

/// The Camera Raw Smart Filter's stored parameters.
fn raw_params(app: &PhotocraftApp, layer: LayerId) -> Value {
    let st = app.session.active().unwrap();
    let Some(LayerContent::Smart(sm)) = st.doc.layer(layer).map(|l| &l.content) else { panic!("not a smart object") };
    let filters: Vec<_> = sm.smart_filters.iter().filter(|f| f.command == RAW).collect();
    assert_eq!(filters.len(), 1, "one Camera Raw Smart Filter, not a stack of them");
    filters[0].params.clone()
}

fn stored_masks(app: &PhotocraftApp, layer: LayerId) -> Vec<LocalMask> {
    stored(&raw_params(app, layer)).unwrap()
}

/// Opens the window from the menu, as Filter ▸ Local Adjustments… does, and runs a pass of the dialogs.
fn open_window(app: &mut PhotocraftApp) -> DialogId {
    let ctx = app.ctx().clone();
    let reply = crate::menus::invoke(app, &ctx, COMMAND, json!({})).unwrap();
    assert!(reply.get("dialog").is_some(), "the window opened: {reply}");
    crate::dialogs::testing::show(app);
    top_window(app).expect("the window is the top dialog")
}

/// Pans the canvas so the document point `at` lands outside the Local Adjustments window, which is wide enough to sit
/// where `canvas::testing::clear_of_dialogs` puts the point.
fn clear_of_window(app: &mut PhotocraftApp, at: [f64; 2]) {
    use craft::behavior::kurbo::Point;
    shown(app);
    let view = crate::canvas::testing::view(app).expect("a canvas");
    let ctx = app.ctx().clone();
    let r = view.rect.shrink(40.0);
    // The window's own rect: it is modal, so egui reports its layer over the whole screen.
    let window = ctx.layer_id_at(view.rect.center()).and_then(|l| ctx.memory(|m| m.area_rect(l.id))).unwrap_or(egui::Rect::NOTHING).expand(24.0);
    let goal = (0..=8)
        .flat_map(|i| (0..=8).map(move |j| egui::pos2(r.left() + r.width() * i as f32 / 8.0, r.top() + r.height() * j as f32 / 8.0)))
        .find(|p| !window.contains(*p))
        .expect("a spot of the canvas no window covers");
    let here = view.to_screen(Point::new(at[0], at[1]));
    let moved = view.to_doc(goal) - view.to_doc(here);
    let i = app.session.active_index().unwrap();
    let v = &mut app.ui.views[i];
    v.center = [v.center[0] - moved.x as f32, v.center[1] - moved.y as f32];
    v.clear_pending();
    shown(app);
}

fn fields(app: &PhotocraftApp, id: DialogId) -> DialogFields {
    app.framework.dialogs.get_by_id::<HostedParamDialog>(id).unwrap().fields().clone()
}

fn masks_in(app: &PhotocraftApp, id: DialogId) -> Vec<LocalMask> {
    masks_now(&fields(app, id)).unwrap()
}

fn press_footer(app: &mut PhotocraftApp, id: DialogId, action: &str) {
    let ctx = app.ctx().clone();
    footer(app, &ctx, id, action);
    crate::dialogs::testing::show(app);
}

fn set(app: &mut PhotocraftApp, id: DialogId, key: &str, value: FieldValue) {
    app.framework.dialogs.get_mut_by_id::<HostedParamDialog>(id).unwrap().set_field(key, value);
    crate::dialogs::testing::show(app);
}

fn shapes(list: &[LocalMask]) -> Vec<MaskShape> {
    list.iter().map(|m| m.shape).collect()
}

/// The red of the composited pixel at `(x, y)` in `doc`, 0 to 1.
fn red_at(doc: &photocraft_doc::Document, x: usize, y: usize) -> f32 {
    let flat = photocraft_compose::flatten(doc);
    flat.px[y * doc.size.width as usize + x][0]
}

#[test]
fn masks_are_named_by_their_kind_and_order() {
    let list = [LocalMask::new(MaskShape::Linear), LocalMask::new(MaskShape::Radial), LocalMask::new(MaskShape::Linear)];
    assert_eq!(names(&list), ["Linear Gradient 1", "Radial Gradient 1", "Linear Gradient 2"]);
}

#[test]
fn masks_are_added_picked_and_deleted() {
    let (mut app, layer) = smart_with_raw(json!({"contrast": 10}));
    let id = open_window(&mut app);
    assert!(masks_in(&app, id).is_empty());
    press_footer(&mut app, id, ADD_LINEAR);
    press_footer(&mut app, id, ADD_RADIAL);
    assert_eq!(shapes(&masks_in(&app, id)), [MaskShape::Linear, MaskShape::Radial]);
    assert_eq!(picked(&fields(&app, id), 2), Some(1), "a new mask is picked");
    // The rows edit the picked mask only.
    set(&mut app, id, "exposure", FieldValue::Number(1.5));
    set(&mut app, id, MASK, FieldValue::Text("0".into()));
    set(&mut app, id, "shadows", FieldValue::Number(-40.0));
    let list = masks_in(&app, id);
    assert_eq!((list[0].adjust.exposure, list[0].adjust.shadows), (0.0, -40.0));
    assert_eq!((list[1].adjust.exposure, list[1].adjust.shadows), (1.5, 0.0));
    assert_eq!(fields(&app, id).number("exposure"), Some(0.0), "picking a mask shows its own values");
    // Delete removes the picked mask and picks its neighbour.
    press_footer(&mut app, id, DELETE);
    let list = masks_in(&app, id);
    assert_eq!(shapes(&list), [MaskShape::Radial]);
    assert_eq!(list[0].adjust.exposure, 1.5);
    press_footer(&mut app, id, DELETE);
    assert!(masks_in(&app, id).is_empty());
    assert!(stored_masks(&app, layer).is_empty(), "nothing is written before OK");
}

#[test]
fn dragging_a_handle_moves_the_mask() {
    let (mut app, layer) = smart_with_raw(json!({"contrast": 10}));
    let id = open_window(&mut app);
    press_footer(&mut app, id, ADD_LINEAR);
    let before = masks_in(&app, id)[0].clone();
    let st = app.session.active().unwrap();
    let area = overlay::area(&st.doc, layer);
    let at = |f: [f32; 2]| [f64::from(area.x0) + f64::from(f[0]) * f64::from(area.width()), f64::from(area.y0) + f64::from(f[1]) * f64::from(area.height())];
    let start = at(before.start);
    clear_of_window(&mut app, start);
    crate::canvas::testing::move_to(&mut app, start, egui::Modifiers::NONE);
    press(&mut app, start, egui::Modifiers::NONE);
    let to = [start[0], start[1] - 10.0];
    crate::canvas::testing::move_to(&mut app, [start[0], start[1] - 5.0], egui::Modifiers::NONE);
    crate::canvas::testing::move_to(&mut app, to, egui::Modifiers::NONE);
    release(&mut app, to, egui::Modifiers::NONE);
    let after = masks_in(&app, id)[0].clone();
    assert!(after.start[1] < before.start[1] - 0.05, "the start handle moved up with the drag: {:?} → {:?}", before.start, after.start);
    assert!((after.start[0] - before.start[0]).abs() < 0.03, "and stayed in its column");
    assert_eq!(after.end, before.end, "the end handle stayed");
    assert!(stored_masks(&app, layer).is_empty(), "the drag changes the window, not the document");
}

/// The Move tool's transform controls sit above the mask handles, so a press on a handle at the layer's edge would start
/// a Free Transform: they hide while the window is open, as with a Blur Gallery dialog (upstream #24353).
#[test]
fn the_move_tools_transform_controls_hide_while_the_window_is_open() {
    let (mut app, _layer) = smart_with_raw(json!({"contrast": 10}));
    app.ui.tool = crate::state::Tool::Move;
    app.ui.tool_options.move_show_transform = true;
    assert!(crate::canvas::transform_controls_frame(&app).is_some(), "without the window the controls frame the layer");
    let id = open_window(&mut app);
    assert!(crate::canvas::transform_controls_frame(&app).is_none(), "the canvas presses are the mask handles'");
    let ctx = app.ctx().clone();
    app.framework.dialogs.cancel_by_id(&ctx, id);
    crate::dialogs::testing::show(&mut app);
    assert!(crate::canvas::transform_controls_frame(&app).is_some(), "and the controls are back once it closed");
}

#[test]
fn every_handle_has_a_row_the_keyboard_reaches() {
    // The handles take the pointer only; the window's rows set the same values, in percent of the picture.
    let (mut app, _layer) = smart_with_raw(json!({"contrast": 10}));
    let id = open_window(&mut app);
    press_footer(&mut app, id, ADD_RADIAL);
    let before = masks_in(&app, id)[0].clone();
    set(&mut app, id, CENTER_X, FieldValue::Number(75.0));
    set(&mut app, id, WIDTH, FieldValue::Number(40.0));
    let after = masks_in(&app, id)[0].clone();
    assert!(after.center[0] > before.center[0] + 0.2, "Center X moved the centre right: {:?} → {:?}", before.center, after.center);
    assert_eq!(after.center[1], before.center[1], "and kept its height");
    assert!(after.radius[0] < before.radius[0], "Width narrowed the ellipse: {:?} → {:?}", before.radius, after.radius);
}

#[test]
fn ok_develops_the_picture_through_the_masks() {
    let (mut app, layer) = smart_with_raw(json!({"contrast": 10}));
    let id = open_window(&mut app);
    press_footer(&mut app, id, ADD_LINEAR);
    set(&mut app, id, "exposure", FieldValue::Number(2.0));
    // The canvas previews the masks on the Smart Filter, as OK will apply them.
    let ctx = app.ctx().clone();
    crate::canvas::ensure_filter_preview(&mut app, 0, &ctx).expect("a preview");
    let preview = app.filter_preview.as_ref().expect("the window previews");
    assert_eq!(preview.key.command, "layer.smartFilter.setParams");
    let shown_doc = preview.result.clone().expect("the preview's document");
    let doc = app.session.active().unwrap().doc.clone();
    assert!(red_at(&shown_doc, 40, 2) > red_at(&doc, 40, 2) + 0.08, "the preview brightens the top, where the mask is full");
    assert_eq!(red_at(&shown_doc, 40, 58), red_at(&doc, 40, 58), "and leaves the bottom, past its end");

    crate::dialogs::testing::confirm(&mut app, id).unwrap();
    assert!(top_window(&app).is_none(), "OK closes the window");
    let params = raw_params(&app, layer);
    assert_eq!(params["contrast"].as_f64(), Some(10.0), "the filter's own settings stay");
    let list = stored(&params).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].adjust.exposure, 2.0);
    let after = app.session.active().unwrap().doc.clone();
    assert!(red_at(&after, 40, 2) > red_at(&doc, 40, 2) + 0.08, "OK develops the top through the mask");
    assert_eq!(red_at(&after, 40, 58), red_at(&doc, 40, 58));
    assert!(photocraft_compose::flatten(&after).px == photocraft_compose::flatten(&shown_doc).px, "OK gives what the preview showed");
}

#[test]
fn undo_restores_the_previous_masks() {
    let old = json!([{"shape": "radial", "center": [0.3, 0.4], "exposure": 1.0}]);
    let (mut app, layer) = smart_with_raw(json!({"contrast": 10, "masks": old}));
    let before = stored_masks(&app, layer);
    let id = open_window(&mut app);
    set(&mut app, id, "exposure", FieldValue::Number(-1.0));
    press_footer(&mut app, id, ADD_LINEAR);
    crate::dialogs::testing::confirm(&mut app, id).unwrap();
    let edited = stored_masks(&app, layer);
    assert_eq!(edited.len(), 2);
    assert_eq!(edited[0].adjust.exposure, -1.0);
    app.run("edit.undo", json!({})).unwrap();
    assert_eq!(stored_masks(&app, layer), before, "one undo step takes the whole edit back");
}

#[test]
fn a_file_with_masks_from_0_23_opens_with_the_same_masks() {
    // The form the 0.23 panel stored: a list beside the settings, every field optional.
    let old = json!([
        {"shape": "linear", "start": [0.2, 0.1], "end": [0.8, 0.9], "amount": 70, "exposure": 0.8, "clarity": 20},
        {"shape": "radial", "center": [0.6, 0.5], "radius": [0.2, 0.35], "angle": 30, "feather": 25, "invert": true, "saturation": -50},
        {"shape": "linear", "enabled": false, "tint": 15}
    ]);
    let (app, layer) = smart_with_raw(json!({"exposure": 0.2, "masks": old}));
    let rendered = photocraft_compose::flatten(&app.session.active().unwrap().doc).px.clone();
    // Saved and read back as a .pcraft file.
    let bytes = photocraft_format::save_to_bytes(&app.session.active().unwrap().doc, &photocraft_format::SaveOptions::default()).unwrap();
    let mut s = Session::new();
    s.add_document(photocraft_format::load_from_bytes(&bytes).unwrap(), Some("ảnh có lớp.pcraft".into()));
    let mut app2 = PhotocraftApp::new(s, crate::Services::default());
    app2.background_jobs = false;
    assert!(photocraft_compose::flatten(&app2.session.active().unwrap().doc).px == rendered, "it renders as before");
    let layer2 = app2.session.active().unwrap().doc.walk().into_iter().map(|(_, _, l)| l).find(|l| matches!(l.content, LayerContent::Smart(_))).unwrap().id;
    app2.run("layer.select", json!({"layer": layer2.0})).unwrap();
    let id = open_window(&mut app2);
    let shown_list = masks_in(&app2, id);
    assert_eq!(shown_list, stored_masks(&app, layer), "the window shows the stored masks");
    assert_eq!(shown_list[1].shape, MaskShape::Radial);
    assert!(shown_list[1].invert && !shown_list[2].enabled);
    // OK without a change writes nothing: no history step, the same render.
    let revision = app2.session.active().unwrap().revision;
    crate::dialogs::testing::confirm(&mut app2, id).unwrap();
    assert_eq!(app2.session.active().unwrap().revision, revision);
}

#[test]
fn malformed_masks_are_refused_and_old_settings_still_open() {
    // A stored list beyond the cap, with values beyond their ranges, still opens: bounded as the engine renders it.
    let hostile: Vec<Value> = (0..20).map(|i| json!({"shape": "radial", "amount": 150.0 + f64::from(i), "exposure": 9.0, "angle": 270.0})).collect();
    let (mut app, layer) = {
        let (mut app, layer) = smart_with_raw(json!({"contrast": 10}));
        app.run("layer.smartFilter.setParams", json!({"layer": layer.0, "index": 0, "params": {"masks": hostile}})).unwrap();
        (app, layer)
    };
    let id = open_window(&mut app);
    let list = masks_in(&app, id);
    assert_eq!(list.len(), photocraft_algo::camera_raw::masks::MAX_MASKS, "cut to the cap");
    assert!(list.iter().all(|m| m.amount == 100.0 && m.adjust.exposure == 5.0 && m.angle == -90.0), "bounded: {:?}", list[0]);
    // A list the window cannot store is refused at OK, and the filter keeps what it had.
    let before = raw_params(&app, layer);
    set(&mut app, id, MASKS, FieldValue::Json(json!([{"shape": "triangle"}])));
    let refused = crate::dialogs::testing::confirm(&mut app, id);
    assert!(refused.is_err(), "OK refused a mask that is no mask");
    assert_eq!(raw_params(&app, layer), before);
    set(&mut app, id, MASKS, FieldValue::Json(json!([{"shape": "linear", "exposure": 50.0}])));
    set(&mut app, id, EDITING, FieldValue::Int(-1));
    assert!(crate::dialogs::testing::confirm(&mut app, id).is_err(), "OK refused an exposure out of range");
    assert_eq!(raw_params(&app, layer), before);
}

#[test]
fn on_a_pixel_layer_ok_applies_the_masks_to_its_pixels() {
    let mut s = Session::new();
    s.execute("file.new", json!({"width": 80, "height": 60, "background": "#ffffff"})).unwrap();
    s.execute("layer.new.layer", json!({})).unwrap();
    s.execute("edit.fill", json!({"contents": "color", "color": "#808080"})).unwrap();
    let mut app = PhotocraftApp::new(s, crate::Services::default());
    app.background_jobs = false;
    assert!(crate::menus::is_enabled(&app, COMMAND));
    let before = app.session.active().unwrap().doc.clone();
    let id = open_window(&mut app);
    // OK with no mask that does anything leaves the layer alone.
    press_footer(&mut app, id, ADD_RADIAL);
    crate::dialogs::testing::confirm(&mut app, id).unwrap();
    assert!(photocraft_compose::flatten(&app.session.active().unwrap().doc).px == photocraft_compose::flatten(&before).px);
    let id = open_window(&mut app);
    press_footer(&mut app, id, ADD_RADIAL);
    set(&mut app, id, "exposure", FieldValue::Number(-2.0));
    crate::dialogs::testing::confirm(&mut app, id).unwrap();
    let after = app.session.active().unwrap().doc.clone();
    assert!(red_at(&after, 40, 30) + 0.08 < red_at(&before, 40, 30), "the centre is darker");
    assert_eq!(red_at(&after, 1, 1), red_at(&before, 1, 1), "the corner, outside the ellipse, is not");
    let active = app.session.active().unwrap().active_layer.unwrap();
    assert!(after.layer(active).is_some_and(|l| matches!(l.content, LayerContent::Raster(_))), "the layer stays a pixel layer");
}

/// A grey picture (a Smart Object with a Camera Raw filter, or a pixel layer) with the window open on it, and a mask
/// that darkens its centre previewed on the canvas.
fn previewed(smart: bool) -> (Box<PhotocraftApp>, DialogId) {
    let mut app = if smart {
        smart_with_raw(json!({"contrast": 10})).0
    } else {
        let mut s = Session::new();
        s.execute("file.new", json!({"width": 80, "height": 60, "background": "#808080"})).unwrap();
        let mut app = PhotocraftApp::new(s, crate::Services::default());
        app.background_jobs = false;
        app
    };
    let id = open_window(&mut app);
    press_footer(&mut app, id, ADD_RADIAL);
    set(&mut app, id, "exposure", FieldValue::Number(-2.0));
    let old = red_at(&app.session.active().unwrap().doc, 40, 30);
    assert!(shown_centre(&mut app) + 0.08 < old, "the window previews its mask");
    (app, id)
}

/// The red at the picture's centre as the canvas shows it: of the preview while there is one, else of the document.
fn shown_centre(app: &mut PhotocraftApp) -> f32 {
    let ctx = app.ctx().clone();
    let previewing = crate::canvas::ensure_filter_preview(app, 0, &ctx).is_some();
    let preview = app.filter_preview.as_ref().filter(|_| previewing).and_then(|p| p.result.clone());
    red_at(&preview.unwrap_or_else(|| app.session.active().unwrap().doc.clone()), 40, 30)
}

#[test]
fn after_ok_the_canvas_keeps_the_new_look_until_the_background_job_lands() {
    // OK dropped the preview before the command ran, so the picture jumped back to the old look until the job was done.
    for smart in [true, false] {
        let (mut app, id) = previewed(smart);
        let before = app.session.active().unwrap().doc.clone();
        let old = red_at(&before, 40, 30);
        app.background_jobs = true;
        crate::dialogs::testing::confirm(&mut app, id).unwrap();
        let job = app.session.job_on(before.id).expect("OK runs as a background job").id;
        assert!(std::sync::Arc::ptr_eq(&app.session.active().unwrap().doc, &before), "the job has not landed yet");
        assert!(shown_centre(&mut app) + 0.08 < old, "the new look stays on screen (smart object: {smart})");
        app.session.wait_job(job).unwrap();
        assert!(red_at(&app.session.active().unwrap().doc, 40, 30) + 0.08 < old, "the job wrote it (smart object: {smart})");
        assert!(shown_centre(&mut app) + 0.08 < old);
        assert!(app.filter_preview.is_none(), "the document shows it now, so the preview goes");
    }
}

#[test]
fn a_cancelled_ok_brings_the_old_look_back_and_a_closed_document_takes_its_preview_along() {
    for smart in [true, false] {
        let confirmed = || {
            let (mut app, id) = previewed(smart);
            app.background_jobs = true;
            crate::dialogs::testing::confirm(&mut app, id).unwrap();
            let doc = app.session.active().unwrap().doc.clone();
            let job = app.session.job_on(doc.id).expect("OK runs as a background job").id;
            (app, doc, job)
        };
        let (mut app, before, job) = confirmed();
        assert!(crate::jobs_ui::cancel(&mut app, job));
        assert_eq!(shown_centre(&mut app), red_at(&before, 40, 30), "a cancelled OK shows the picture as it was (smart object: {smart})");
        assert!(app.filter_preview.is_none());
        assert!(std::sync::Arc::ptr_eq(&app.session.active().unwrap().doc, &before), "and leaves it as it was");

        let (mut app, _, _) = confirmed();
        app.session.close(0);
        app.sync_views();
        assert!(app.filter_preview.is_none(), "the preview went with its document (smart object: {smart})");
        assert!(!app.session.has_jobs(), "and so did the job");
        let ctx = app.ctx().clone();
        crate::jobs_ui::tick(&mut app, &ctx);
        app.session.join_cancelled_jobs();
        crate::jobs_ui::tick(&mut app, &ctx);
        assert!(app.session.documents().is_empty());
    }
}

#[test]
fn the_masks_of_a_cancelled_or_refused_ok_are_not_lost() {
    for smart in [true, false] {
        let (mut app, id) = previewed(smart);
        let sent = masks_in(&app, id);
        assert!(!sent.is_empty());
        app.background_jobs = true;
        crate::dialogs::testing::confirm(&mut app, id).unwrap();
        let job = app.session.job_on(app.session.active().unwrap().doc.id).expect("OK runs as a background job").id;
        assert!(crate::jobs_ui::cancel(&mut app, job));
        let ctx = app.ctx().clone();
        crate::jobs_ui::tick(&mut app, &ctx);
        assert!(app.ui.notices.iter().any(|n| n.lines.iter().any(|l| l.contains("Its masks are kept"))), "the user is told");
        let id = open_window(&mut app);
        assert_eq!(masks_in(&app, id), sent, "smart object {smart}: the window opens with them");
    }
}

#[test]
fn ok_without_the_memory_for_it_keeps_the_window_open() {
    use photocraft_raster::memory::{Policy, configure};
    let (mut app, id) = previewed(false);
    app.session.execute("image.canvasSize", json!({"width": 400, "height": 400})).unwrap();
    let sent = masks_in(&app, id);
    app.background_jobs = true;
    configure(Policy { percent: None, absolute_bytes: 8 << 20 });
    let ok = crate::dialogs::testing::confirm(&mut app, id);
    configure(Policy::default());
    assert!(!app.session.has_jobs(), "nothing started: {ok:?}");
    assert_eq!(top_window(&app), Some(id), "the window stays");
    assert_eq!(masks_in(&app, id), sent);
}

#[test]
fn with_preview_off_ok_shows_no_older_preview() {
    // Preview off keeps the last preview for when it is switched on again; OK must not show it, as it may be of other
    // values than the ones OK runs.
    let (mut app, id) = previewed(false);
    let old = red_at(&app.session.active().unwrap().doc, 40, 30);
    let ctx = app.ctx().clone();
    app.framework.dialogs.set_json_field(&ctx, id, "preview", json!(false)).unwrap();
    assert_eq!(shown_centre(&mut app), old, "Preview off shows the picture without the mask");
    set(&mut app, id, "exposure", FieldValue::Number(2.0));
    app.background_jobs = true;
    crate::dialogs::testing::confirm(&mut app, id).unwrap();
    let job = app.session.job_on(app.session.active().unwrap().doc.id).expect("OK runs as a background job").id;
    assert_eq!(shown_centre(&mut app), old, "the darker preview does not come back");
    app.session.wait_job(job).unwrap();
    assert!(shown_centre(&mut app) > old + 0.08, "OK brightened the centre");
}

#[test]
fn the_menu_item_is_greyed_without_a_layer_to_work_on() {
    let app = PhotocraftApp::new(Session::new(), crate::Services::default());
    assert!(!crate::menus::is_enabled(&app, COMMAND), "no document");
    assert!(find_target(&app, None, None).is_err());
}
