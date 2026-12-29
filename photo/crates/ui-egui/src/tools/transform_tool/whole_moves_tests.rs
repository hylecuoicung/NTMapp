//! NTMapp: Preferences > Tools > Snap Vector Tools and Transforms to Pixel Grid for a Free Transform that is only moved,
//! dragged through the canvas at zooms where a point of the screen is not a pixel of the document.

use craft::behavior::geometry::quad::BoxState;
use craft::behavior::kurbo::{Point, Vec2};
use egui::{Event, Key, Modifiers, PointerButton};
use photocraft_doc::{LayerContent, LayerId};
use photocraft_geom::Rect;
use photocraft_raster::Surface;
use serde_json::json;

use crate::PhotocraftApp;
use crate::canvas::testing::{frame, key, move_to, os_events, press, release, shown, to_screen, window};
use crate::state::Tool;

const PIXEL_GRID: &str = "tools.snapVectorToolsAndTransformsToPixelGrid";

/// A point of the screen is about 2, exactly 3 and half a pixel of the document.
const ZOOMS: [f32; 3] = [0.48, 1.0 / 3.0, 2.0];

/// Where the pointer goes from the press, in pixels of the document, and the whole pixels the box has moved then.
type Step = ([f64; 2], [i32; 2]);
const AWAY: [Step; 3] = [([3.1, -0.6], [3, -1]), ([20.7, -30.2], [21, -30]), ([37.3, -21.6], [37, -22])];
const BACK: [Step; 3] = [([-1.4, 0.2], [-1, 0]), ([-30.6, 18.3], [-31, 18]), ([-12.4, 9.7], [-12, 10])];

/// Where the layers lie: one on the canvas, one that begins to the left of and above it.
const ON_CANVAS: Rect = Rect { x0: 100, y0: 120, x1: 296, y1: 260 };
const PAST_ZERO: Rect = Rect { x0: -70, y0: -45, x1: 126, y1: 95 };

/// An empty document of `size` in a window it fits in at 48 %, with nothing to snap to.
fn document(size: [i32; 2], depth: u32) -> Box<PhotocraftApp> {
    let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({"width": size[0], "height": size[1], "background": "white", "depth": depth})).unwrap();
    app.run("prefs.set", json!({"path": "tools.showReferencePoint", "value": false})).unwrap();
    app.sync_views();
    window(&mut app, egui::vec2(1400.0, 900.0));
    app.ui.extras.snap = false;
    app.ui.extras.rulers = false;
    app.ui.view.show.smart_guides = false;
    app.ui.tool = Tool::Move;
    app
}

/// A new layer with a picture over `at`: its pixels differ from their neighbours and none is empty, so a row more or
/// less, or a pixel that was mixed with the next one, shows.
fn picture(app: &mut PhotocraftApp, at: Rect) -> LayerId {
    app.run("layer.new.layer", json!({})).unwrap();
    app.session
        .edit("paint", |doc, id| {
            let colour = |x: i32, y: i32| [0.2 + (x % 97) as f32 / 125.0, 0.2 + (y % 89) as f32 / 125.0, 0.2 + ((x + 3 * y) % 7) as f32 / 10.0, 1.0];
            let (w, h) = (at.width() as i32, at.height() as i32);
            let pixels: Vec<f32> = (0..h).flat_map(|y| (0..w).flat_map(move |x| colour(x, y))).collect();
            doc.layer_mut(id.unwrap()).unwrap().surface_mut().unwrap().write_region(at, &pixels);
            Ok(())
        })
        .unwrap();
    active(app)
}

fn active(app: &PhotocraftApp) -> LayerId {
    app.session.active().unwrap().active_layer.unwrap()
}

/// Shows the document at `zoom` around the middle of `at`.
fn look_at(app: &mut PhotocraftApp, at: Rect, zoom: f32) {
    let view = &mut app.ui.views[0];
    view.zoom = zoom;
    view.center = [(at.x0 + at.x1) as f32 / 2.0, (at.y0 + at.y1) as f32 / 2.0];
    view.clear_pending();
    shown(app);
}

/// Picks `command` in the menus.
fn choose(app: &mut PhotocraftApp, command: &str) {
    let ctx = app.ctx().clone();
    crate::menus::invoke(app, &ctx, command, json!({})).unwrap();
    shown(app);
}

fn free_transform(app: &mut PhotocraftApp, at: Rect, zoom: f32) {
    look_at(app, at, zoom);
    choose(app, "edit.freeTransform");
}

/// The open session's box.
fn state(app: &PhotocraftApp) -> BoxState {
    *app.ui.transform.as_ref().expect("a Free Transform session is open").session.state()
}

fn moved(from: BoxState, [x, y]: [i32; 2]) -> BoxState {
    from.moved(Vec2::new(f64::from(x), f64::from(y)))
}

/// Whether every corner of `a`, and its reference point, is within `far` of `b`'s.
fn near(a: BoxState, b: BoxState, far: f64) -> bool {
    a.quad.iter().chain([&a.pivot]).zip(b.quad.iter().chain([&b.pivot])).all(|(a, b)| (a.x - b.x).abs() < far && (a.y - b.y).abs() < far)
}

/// A point inside the box, off its middle and its handles.
fn inside(b: BoxState) -> Point {
    let [a, right, _, down] = b.quad;
    a + (right - a) * 0.6 + (down - a) * 0.7
}

/// Drags the box by the pointer through `steps` from a press inside it, with `keys` held, and lets go at the last.
/// `each` looks after every step, when the pointer has rested there for some frames.
fn drag_with(app: &mut PhotocraftApp, steps: &[[f64; 2]], keys: Modifiers, mut each: impl FnMut(&mut PhotocraftApp, usize)) {
    let from = inside(state(app));
    let to = |by: &[f64; 2]| [from.x + by[0], from.y + by[1]];
    press(app, [from.x, from.y], Modifiers::NONE);
    for (i, by) in steps.iter().enumerate() {
        move_to(app, to(by), keys);
        frame(app);
        frame(app);
        each(app, i);
    }
    release(app, to(steps.last().unwrap()), keys);
}

fn drag(app: &mut PhotocraftApp, steps: &[[f64; 2]]) {
    drag_with(app, steps, Modifiers::NONE, |_, _| {});
}

/// Drags through `steps` and checks after each that the box is where the pointer is to the nearest whole pixel.
fn drag_by_whole_pixels(app: &mut PhotocraftApp, steps: &[Step], what: &str) {
    let from = state(app);
    let pointer: Vec<[f64; 2]> = steps.iter().map(|(to, _)| *to).collect();
    drag_with(app, &pointer, Modifiers::NONE, |app, i| {
        let (to, by) = steps[i];
        assert!(near(state(app), moved(from, by), 1e-9), "{what}, pointer at {to:?}: {:?}, not {by:?} from {from:?}", state(app));
    });
    let by = steps.last().unwrap().1;
    assert!(near(state(app), moved(from, by), 1e-9), "{what}, released: {:?}, not {by:?} from {from:?}", state(app));
}

fn enter(app: &mut PhotocraftApp) {
    key(app, Key::Enter, Modifiers::NONE);
    assert!(app.ui.transform.is_none(), "Enter applies the box: {}", app.ui.status);
}

/// The bounds of `surface` and the pixels in them.
fn read(surface: &Surface) -> (Rect, Vec<f32>) {
    let bounds = surface.content_bounds();
    (bounds, surface.read_region(bounds))
}

fn pixels(app: &PhotocraftApp, id: LayerId) -> (Rect, Vec<f32>) {
    read(app.session.active().unwrap().doc.layer(id).unwrap().surface().unwrap())
}

/// `now` is `before` moved by `by`, pixel for pixel.
fn assert_moved(now: (Rect, Vec<f32>), before: &(Rect, Vec<f32>), by: [i32; 2], what: &str) {
    assert_eq!(now.0, before.0.translate(by[0], by[1]), "{what}: the bounds");
    assert!(now.1 == before.1, "{what}: the pixels changed");
}

fn steps_in_history(app: &PhotocraftApp) -> usize {
    app.session.active().unwrap().history.past_len()
}

#[test]
fn a_moved_layer_keeps_its_pixels() {
    for (zoom, depth) in ZOOMS.into_iter().zip([8, 16, 32]) {
        for (at, steps) in [(ON_CANVAS, AWAY), (PAST_ZERO, BACK), (PAST_ZERO, AWAY)] {
            let what = format!("{depth} bits at zoom {zoom}, from {at:?}");
            let mut app = document([1200, 900], depth);
            let id = picture(&mut app, at);
            let (before, past) = (pixels(&app, id), steps_in_history(&app));
            free_transform(&mut app, at, zoom);
            drag_by_whole_pixels(&mut app, &steps, &what);
            enter(&mut app);
            assert_moved(pixels(&app, id), &before, steps[2].1, &what);
            assert_eq!(steps_in_history(&app), past + 1, "{what}");
        }
    }
}

/// Two drags in one session: each is rounded from where it began, so nothing adds up.
#[test]
fn a_second_drag_goes_on_from_the_whole_pixel() {
    let mut app = document([1200, 900], 8);
    let id = picture(&mut app, ON_CANVAS);
    let before = pixels(&app, id);
    free_transform(&mut app, ON_CANVAS, 0.48);
    drag_by_whole_pixels(&mut app, &AWAY, "the first drag");
    drag_by_whole_pixels(&mut app, &BACK, "the second drag");
    drag_by_whole_pixels(&mut app, &[([0.4, 0.4], [0, 0])], "a third one that goes nowhere");
    enter(&mut app);
    assert_moved(pixels(&app, id), &before, [25, -12], "all of them");
}

/// A slow frame takes in the way and the release at once.
#[test]
fn a_drag_taken_in_by_one_frame_lands_on_a_whole_pixel() {
    let mut app = document([1200, 900], 8);
    let id = picture(&mut app, ON_CANVAS);
    let before = pixels(&app, id);
    free_transform(&mut app, ON_CANVAS, 0.48);
    let from = state(&app);
    let at = inside(from);
    press(&mut app, [at.x, at.y], Modifiers::NONE);
    let [on_the_way, pos] = [[20.7, -30.2], [37.3, -21.6]].map(|by| to_screen(&app, [at.x + by[0], at.y + by[1]]));
    let release = Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE };
    os_events(&mut app, vec![Event::PointerMoved(on_the_way), Event::PointerMoved(pos), release]);
    frame(&mut app);
    assert_eq!(state(&app), moved(from, [37, -22]));
    enter(&mut app);
    assert_moved(pixels(&app, id), &before, [37, -22], "the layer");
}

#[test]
fn a_drag_of_less_than_half_a_pixel_changes_nothing() {
    for steps in [vec![[0.4, -0.45]], vec![[25.3, 14.8], [-0.3, 0.2]]] {
        let mut app = document([1200, 900], 8);
        picture(&mut app, ON_CANVAS);
        let (doc, past) = (app.session.active().unwrap().doc.clone(), steps_in_history(&app));
        free_transform(&mut app, ON_CANVAS, 0.48);
        let from = state(&app);
        drag(&mut app, &steps);
        frame(&mut app);
        assert_eq!(state(&app), from, "{steps:?}");
        assert!(!app.ui.transform.as_ref().unwrap().session.can_undo(), "{steps:?}: there is nothing to take back");
        enter(&mut app);
        assert!(std::sync::Arc::ptr_eq(&app.session.active().unwrap().doc, &doc), "{steps:?}: the document was not touched");
        assert_eq!(steps_in_history(&app), past, "{steps:?}");
    }
}

#[test]
fn without_the_preference_the_box_stays_at_the_pointer() {
    let mut app = document([1200, 900], 8);
    app.run("prefs.set", json!({"path": PIXEL_GRID, "value": false})).unwrap();
    let id = picture(&mut app, ON_CANVAS);
    let before = pixels(&app, id);
    free_transform(&mut app, ON_CANVAS, 0.48);
    let from = state(&app);
    drag(&mut app, &AWAY.map(|(to, _)| to));
    let to = from.moved(Vec2::new(37.3, -21.6));
    assert!(near(state(&app), to, 0.01), "{:?}, not {to:?}", state(&app));
    enter(&mut app);
    assert_ne!(pixels(&app, id).0, before.0.translate(37, -22), "the layer lies between the pixels");
}

/// A smart object's box goes back to its source and forth again: the placement keeps its scale to the last bit, and the
/// picture is the one it was.
#[test]
fn a_moved_smart_object_keeps_its_scale_and_its_picture() {
    let smart = |app: &PhotocraftApp, id: LayerId| {
        let LayerContent::Smart(sm) = &app.session.active().unwrap().doc.layer(id).unwrap().content else { panic!("a smart object") };
        (sm.transform.m, read(sm.cache.as_ref().expect("the picture of the smart object")))
    };
    for percent in [100, 150, 50] {
        for (zoom, steps) in [(0.48, AWAY), (2.0, BACK)] {
            let what = format!("{percent} % at zoom {zoom}");
            let mut app = document([1200, 900], 8);
            picture(&mut app, ON_CANVAS);
            app.run("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
            app.run("edit.transform", json!({"scaleX": percent, "scaleY": percent})).unwrap();
            let id = active(&app);
            let (placed, before) = smart(&app, id);
            assert_eq!(placed[..4], [f64::from(percent) / 100.0, 0.0, 0.0, f64::from(percent) / 100.0], "{what}");
            free_transform(&mut app, ON_CANVAS, zoom);
            assert!(app.ui.transform.as_ref().unwrap().placed.is_some(), "{what}: the box is over the source");
            drag_by_whole_pixels(&mut app, &steps, &what);
            enter(&mut app);
            let (now, after) = smart(&app, id);
            let by = steps[2].1;
            assert_eq!(now, [placed[0], placed[1], placed[2], placed[3], placed[4] + f64::from(by[0]), placed[5] + f64::from(by[1])], "{what}");
            assert_moved(after, &before, by, &what);
        }
    }
}

#[test]
fn moved_type_keeps_its_scale() {
    let mut app = document([1200, 900], 8);
    app.run("type.create", json!({"x": 150, "y": 300, "text": "Pixels", "size": 120})).unwrap();
    app.run("edit.transform", json!({"scaleX": 137, "scaleY": 121})).unwrap();
    let id = active(&app);
    let read = |app: &PhotocraftApp| {
        let doc = app.session.active().unwrap().doc.clone();
        let layer = doc.layer(id).unwrap();
        let LayerContent::Text(text) = &layer.content else { panic!("type") };
        (text.transform.m, photocraft_engine::transform_cmds::transform_bounds(&doc, layer))
    };
    let (before, bounds) = read(&app);
    free_transform(&mut app, bounds, 0.48);
    drag_by_whole_pixels(&mut app, &AWAY, "type");
    enter(&mut app);
    let (now, there) = read(&app);
    let to = [before[0], before[1], before[2], before[3], before[4] + 37.0, before[5] - 22.0];
    assert!(now.iter().zip(&to).all(|(a, b)| (a - b).abs() < 1e-9), "{now:?}, not {to:?}");
    assert_eq!(there, bounds.translate(37, -22));
}

/// Several layers by one box, and a group with them inside it.
#[test]
fn several_layers_and_a_group_move_whole() {
    for group in [false, true] {
        let mut app = document([1200, 900], 8);
        let first = picture(&mut app, ON_CANVAS);
        let second = picture(&mut app, Rect::new(250, 300, 411, 403));
        app.run("layer.select", json!({"layer": first.0, "mode": "add"})).unwrap();
        if group {
            app.run("layer.groupLayers", json!({})).unwrap();
        }
        let before = [first, second].map(|id| pixels(&app, id));
        let what = if group { "a group" } else { "two layers" };
        free_transform(&mut app, Rect::new(100, 120, 411, 403), 0.48);
        assert_eq!(state(&app), BoxState::from_rect(craft::behavior::kurbo::Rect::new(100.0, 120.0, 411.0, 403.0)), "{what}: the box is over both");
        drag_by_whole_pixels(&mut app, &AWAY, what);
        enter(&mut app);
        for (id, before) in [first, second].into_iter().zip(&before) {
            assert_moved(pixels(&app, id), before, [37, -22], what);
        }
    }
}

/// The box of a layer's mask alone: the mask is not linked to the layer.
#[test]
fn a_moved_mask_keeps_its_pixels() {
    let mut app = document([1200, 900], 8);
    let id = picture(&mut app, ON_CANVAS);
    app.run("layer.layerMask.revealAll", json!({})).unwrap();
    let hole = Rect::new(120, 150, 281, 253);
    app.session
        .edit("mask", |doc, id| {
            let mask = doc.layer_mut(id.unwrap()).unwrap().mask.as_mut().unwrap();
            mask.surface.fill_rect(hole, &[0.25]);
            mask.linked = false;
            Ok(())
        })
        .unwrap();
    app.ui.mask_target = true;
    let mask = |app: &PhotocraftApp| read(&app.session.active().unwrap().doc.layer(id).unwrap().mask.as_ref().unwrap().surface);
    let (before, layer) = (mask(&app), pixels(&app, id));
    free_transform(&mut app, ON_CANVAS, 0.48);
    assert_eq!(app.ui.transform.as_ref().unwrap().target, Some(json!("mask")));
    drag_by_whole_pixels(&mut app, &AWAY, "the mask");
    enter(&mut app);
    assert_moved(mask(&app), &before, [37, -22], "the mask");
    assert_moved(pixels(&app, id), &layer, [0, 0], "the layer under it");
}

#[test]
fn moved_selected_pixels_stay_as_they_were() {
    let mut app = document([1200, 900], 8);
    let id = picture(&mut app, ON_CANVAS);
    let part = Rect::new(130, 150, 291, 253);
    app.run("select.rect", json!({"x": part.x0, "y": part.y0, "width": part.width(), "height": part.height()})).unwrap();
    let surface = |app: &PhotocraftApp| app.session.active().unwrap().doc.layer(id).unwrap().surface().unwrap().clone();
    let before = surface(&app).read_region(part);
    free_transform(&mut app, part, 0.48);
    drag_by_whole_pixels(&mut app, &AWAY, "the selected pixels");
    enter(&mut app);
    let there = part.translate(37, -22);
    assert!(surface(&app).read_region(there) == before, "the pixels changed");
    // Beside where they are now, the layer is what it was, and empty past its old edge.
    assert_eq!(surface(&app).content_bounds(), ON_CANVAS.union(&there));
    let selection = app.session.active().unwrap().doc.selection.as_ref().expect("the selection moves along").content_bounds();
    assert_eq!(selection, there);
}

/// A box that was scaled or turned before it is moved: only its way is rounded, so its corners keep the place between
/// the pixels they have, and its size.
#[test]
fn a_scaled_or_turned_box_keeps_its_shape() {
    for (what, shape) in [("scaled", [1.37, 0.83, 0.0]), ("turned", [1.0, 1.0, 0.3]), ("both", [0.61, 1.13, -0.7])] {
        let mut app = document([1200, 900], 8);
        picture(&mut app, ON_CANVAS);
        free_transform(&mut app, ON_CANVAS, 0.48);
        app.ui.transform.as_mut().unwrap().edit_box(|b| *b = b.scaled_about_pivot(shape[0], shape[1]).turned_about_pivot(shape[2]));
        drag_by_whole_pixels(&mut app, &AWAY, what);
        drag_by_whole_pixels(&mut app, &BACK, what);
    }
}

#[test]
fn undo_in_the_session_takes_a_move_back() {
    let mut app = document([1200, 900], 8);
    picture(&mut app, ON_CANVAS);
    free_transform(&mut app, ON_CANVAS, 0.48);
    let from = state(&app);
    drag_by_whole_pixels(&mut app, &AWAY, "a drag");
    choose(&mut app, "edit.undo");
    assert_eq!(state(&app), from, "Undo");
    choose(&mut app, "edit.redo");
    assert_eq!(state(&app), moved(from, [37, -22]), "Redo");
    // An arrow key moves on from there by its own step.
    key(&mut app, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(state(&app), moved(from, [38, -22]), "an arrow key");
}

/// Escape gives the box back that the drag began on, and the next drag begins anew.
#[test]
fn escape_during_a_move_puts_the_box_back() {
    let mut app = document([1200, 900], 8);
    picture(&mut app, ON_CANVAS);
    free_transform(&mut app, ON_CANVAS, 0.48);
    let from = state(&app);
    let at = inside(from);
    press(&mut app, [at.x, at.y], Modifiers::NONE);
    move_to(&mut app, [at.x + 20.7, at.y - 30.2], Modifiers::NONE);
    key(&mut app, Key::Escape, Modifiers::NONE);
    assert_eq!(state(&app), from, "Escape");
    move_to(&mut app, [at.x + 37.3, at.y - 21.6], Modifiers::NONE);
    assert_eq!(state(&app), from, "the button is still down, the drag is over");
    release(&mut app, [at.x + 37.3, at.y - 21.6], Modifiers::NONE);
    assert_eq!(state(&app), from, "the release");
    drag_by_whole_pixels(&mut app, &BACK, "the next drag");
}

/// Snapping may want half a pixel: the middle of a canvas of an odd size, a guide between two pixels. The box ends on
/// the pixel beside it, and stays there while the pointer goes on.
#[test]
fn a_snapped_move_ends_on_a_whole_pixel() {
    for (target, whole) in [("middle", 301.0), ("guide", 197.0)] {
        let mut app = document([801, 601], 8);
        app.ui.extras.snap = true;
        // 100 pixels wide: its middle meets the canvas's (400.5) 300.5 pixels from here, its left side the guide 196.5.
        let at = Rect::new(50, 60, 150, 140);
        picture(&mut app, at);
        if target == "guide" {
            app.run("view.newGuide", json!({"orientation": "vertical", "position": 246.5})).unwrap();
        }
        free_transform(&mut app, at, 1.0);
        let from = state(&app);
        let there: Vec<[f64; 2]> = (0..31).map(|i| [whole - 15.2 + 0.97 * f64::from(i), 31.7]).collect();
        let and_back: Vec<[f64; 2]> = there.iter().chain(there.iter().rev()).copied().collect();
        let mut seen = Vec::new();
        drag_with(&mut app, &and_back, Modifiers::NONE, |app, _| {
            let snapped = app.canvas_tools.last_response.as_ref().is_some_and(|response| !response.snapped.is_empty());
            seen.push((state(app).quad[0].x - from.quad[0].x, snapped));
        });
        assert!(seen.iter().all(|(x, _)| x.fract() == 0.0), "{target}: {seen:?}");
        assert!(seen.iter().filter(|(_, snapped)| *snapped).count() > 5, "{target}: it did snap: {seen:?}");
        assert!(seen.iter().all(|(x, snapped)| !snapped || *x == whole), "{target}: snapped is one place: {seen:?}");
        let (away, back) = seen.split_at(there.len());
        assert!(away.windows(2).all(|w| w[0].0 <= w[1].0), "{target}: a step back on the way there: {away:?}");
        assert!(back.windows(2).all(|w| w[0].0 >= w[1].0), "{target}: a step forth on the way back: {back:?}");
    }
}

/// A document as a new one is: View > Snap and Smart Guides are on.
fn snapping(size: [i32; 2]) -> Box<PhotocraftApp> {
    let mut app = document(size, 8);
    app.ui.extras.snap = true;
    app.ui.view.show.smart_guides = true;
    app
}

/// Moves the box by its inside until the point `at` of it is three pixels short of `goal`, near enough to snap to it, and
/// lets go there.
fn snap_to(app: &mut PhotocraftApp, at: Point, goal: [f64; 2]) {
    let by = [goal[0] - at.x, goal[1] - at.y].map(|v| if v.abs() < 1e-6 { 0.0 } else { v - 3.0 * v.signum() });
    let mut snapped = false;
    drag_with(app, &[0.4, 0.8, 1.0].map(|part| by.map(|v| v * part)), Modifiers::NONE, |app, _| {
        snapped = app.canvas_tools.last_response.as_ref().is_some_and(|response| !response.snapped.is_empty());
    });
    assert!(snapped, "{at:?} snaps at {goal:?}");
}

/// [`snap_to`] with the box's corner `corner`.
fn snap_corner_to(app: &mut PhotocraftApp, corner: usize, goal: [f64; 2]) {
    let at = state(app).quad[corner];
    snap_to(app, at, goal);
}

/// Whether `v` lies clearly between two pixels.
fn between_pixels(v: f64) -> bool {
    (v - v.round()).abs() > 0.05
}

/// A picture larger than the canvas is made smaller by a corner, which leaves its sides between the pixels, and moved until
/// that corner snaps to the canvas's: there it stays, not a part of a pixel beside it.
#[test]
fn a_scaled_box_goes_all_the_way_to_the_corner_it_snaps_to() {
    for (corner, sign, goal) in [(0, 1.0, [0.0, 0.0]), (2, -1.0, [1280.0, 720.0])] {
        let mut app = snapping([1280, 720]);
        picture(&mut app, Rect::new(-100, -90, 1400, 810));
        free_transform(&mut app, Rect::new(0, 0, 1280, 720), 0.5);
        let at = state(&app).quad[corner];
        press(&mut app, [at.x, at.y], Modifiers::NONE);
        for part in [0.5, 1.0] {
            move_to(&mut app, [at.x + sign * 43.3 * part, at.y + sign * 26.0 * part], Modifiers::NONE);
        }
        release(&mut app, [at.x + sign * 43.3, at.y + sign * 26.0], Modifiers::NONE);
        let scaled = state(&app).quad[corner];
        assert!(between_pixels(scaled.x), "corner {corner} is left between the pixels: {scaled:?}");
        snap_corner_to(&mut app, corner, goal);
        let landed = state(&app).quad[corner];
        assert!((landed - Point::new(goal[0], goal[1])).hypot() < 1e-6, "corner {corner}: {landed:?}, not {goal:?}");
    }
}

/// So does a photo that was placed: fitted into the canvas, its width is no whole number of pixels.
#[test]
fn a_placed_photo_goes_all_the_way_to_the_edge_it_snaps_to() {
    use photocraft_color::{Color, ColorMode, SampleType};
    use photocraft_doc::{Document, Size};
    let photo = Document::with_background("Photo", Size::new(1600, 1067), ColorMode::Rgb, SampleType::U8, Color::rgb(0.1, 0.1, 0.1));
    let png = photocraft_io::export(&photo, "png", &Default::default()).unwrap().bytes;
    let mut app = snapping([1280, 720]);
    shown(&mut app);
    app.place_bytes("photo.png", png, None).unwrap();
    let ctx = app.ctx().clone();
    crate::transform_tool::begin_placed(&mut app, &ctx).unwrap();
    look_at(&mut app, Rect::new(0, 0, 1280, 720), 0.5);
    let corner = state(&app).quad[2];
    assert!(between_pixels(corner.x), "its right side lies between the pixels: {corner:?}");
    snap_corner_to(&mut app, 2, [1280.0, corner.y]);
    let landed = state(&app).quad[2];
    assert!((landed.x - 1280.0).abs() < 1e-6, "{landed:?}");
}

/// A smart object that lies between the pixels is put against a guide: it covers the first column behind the guide wholly
/// and nothing of the one before it.
#[test]
fn a_smart_object_put_against_a_guide_begins_there() {
    let mut app = snapping([1280, 720]);
    app.run("layer.new.layer", json!({})).unwrap();
    app.session
        .edit("paint", |doc, id| {
            doc.layer_mut(id.unwrap()).unwrap().surface_mut().unwrap().fill_rect(Rect::new(100, 120, 500, 420), &[0.1, 0.1, 0.1, 1.0]);
            Ok(())
        })
        .unwrap();
    app.run("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
    let quad = [[100.4, 120.3], [500.4, 120.3], [500.4, 420.3], [100.4, 420.3]];
    app.run("edit.transform", json!({"rect": [100, 120, 500, 420], "quad": quad})).unwrap();
    app.run("view.newGuide", json!({"orientation": "vertical", "position": 700})).unwrap();
    free_transform(&mut app, Rect::new(0, 0, 1280, 720), 0.5);
    let from = state(&app).quad[0];
    assert!(between_pixels(from.x), "{from:?}");
    snap_corner_to(&mut app, 0, [700.0, from.y]);
    enter(&mut app);
    let doc = app.session.active().unwrap().doc.clone();
    let red = |x: i32| photocraft_compose::render(&doc, Rect::new(x, 300, x + 1, 301)).px[0][0];
    let (paper, inside) = (red(600), red(900));
    assert!(paper > inside + 0.5, "the paper is light, the picture dark: {paper} and {inside}");
    assert!((red(699) - paper).abs() < 0.01 && (red(700) - inside).abs() < 0.01, "{} before the guide, {} behind it", red(699), red(700));
}

/// A box between the pixels at a guide: its side stays on the guide while it is snapped, the other way it goes by whole
/// pixels, and past the guide it goes on by whole pixels from where it began.
#[test]
fn a_scaled_box_leaves_a_guide_by_whole_pixels() {
    for guide in [500.0, 500.5] {
        let mut app = document([1200, 900], 8);
        app.ui.extras.snap = true;
        picture(&mut app, ON_CANVAS);
        app.run("view.newGuide", json!({"orientation": "vertical", "position": guide})).unwrap();
        free_transform(&mut app, ON_CANVAS, 1.0);
        app.ui.transform.as_mut().unwrap().edit_box(|b| *b = b.scaled_about_pivot(1.013, 1.007));
        let from = state(&app).quad[2];
        assert!(between_pixels(from.x), "{from:?}");
        let steps: Vec<[f64; 2]> = (0..31).map(|i| [guide - from.x - 15.2 + 0.97 * f64::from(i), 31.7]).collect();
        let mut seen = Vec::new();
        drag_with(&mut app, &steps, Modifiers::NONE, |app, _| {
            let snapped = app.canvas_tools.last_response.as_ref().is_some_and(|response| !response.snapped.is_empty());
            seen.push((state(app).quad[2], snapped));
        });
        let whole = |v: f64| (v - v.round()).abs() < 1e-6;
        assert!(seen.iter().all(|(at, _)| whole(at.y - from.y)), "{guide}: the way down is whole: {seen:?}");
        assert!(seen.iter().filter(|(_, snapped)| *snapped).count() > 5, "{guide}: it did snap: {seen:?}");
        let right = |(at, snapped): &(Point, bool)| if *snapped { (at.x - guide).abs() < 1e-6 } else { whole(at.x - from.x) };
        assert!(seen.iter().all(right), "{guide}: {seen:?}");
        assert!(!seen[0].1 && !seen.last().unwrap().1, "{guide}: it comes to the guide and goes on past it: {seen:?}");
    }
}

/// Opens Free Transform over a picture of an odd width and makes it a little larger: its sides lie between the pixels, and
/// so does its middle.
fn scaled_picture(app: &mut PhotocraftApp) {
    picture(app, Rect::new(100, 120, 301, 260));
    free_transform(app, Rect::new(0, 0, 1280, 720), 0.5);
    app.ui.transform.as_mut().unwrap().edit_box(|b| *b = b.scaled_about_pivot(1.013, 1.007));
    let now = state(app);
    assert!(between_pixels(now.quad[2].x) && between_pixels(now.pivot.x), "{now:?}");
}

/// A guide that was pulled out of the ruler, or that a layout of columns made, may lie between two pixels, and the last one
/// of a layout lies on the canvas's edge but for its last digits.
#[test]
fn a_scaled_box_goes_all_the_way_to_a_guide_on_no_whole_pixel() {
    for (command, params, goal) in
        [("view.newGuide", json!({"orientation": "vertical", "position": 700.5}), 700.5), ("view.newGuideLayout", json!({"columns": 12, "gutter": 20}), 1280.0)]
    {
        let mut app = snapping([1280, 720]);
        app.run(command, params).unwrap();
        let guides = &app.session.active().unwrap().doc.guides.vertical;
        assert!(guides.iter().any(|at| at.fract() != 0.0 && (at - goal).abs() < 1e-6), "{command}: {guides:?}");
        scaled_picture(&mut app);
        let side = state(&app).quad[2];
        snap_to(&mut app, side, [goal, side.y]);
        let landed = state(&app).quad[2];
        assert!((landed.x - goal).abs() < 1e-6, "{command}: {landed:?}, not {goal}");
    }
}

/// The library snaps a moved box by its middle too.
#[test]
fn a_scaled_box_put_in_the_middle_of_the_canvas_has_its_middle_there() {
    let mut app = snapping([1280, 720]);
    scaled_picture(&mut app);
    let middle = state(&app).pivot;
    snap_to(&mut app, middle, [640.0, middle.y]);
    let landed = state(&app).pivot;
    assert!((landed.x - 640.0).abs() < 1e-6, "{landed:?}");
}

/// Enter while the button is still down applies the box where it is shown.
#[test]
fn enter_during_a_move_applies_the_box_where_it_is() {
    let mut app = document([1200, 900], 8);
    let id = picture(&mut app, ON_CANVAS);
    let before = pixels(&app, id);
    free_transform(&mut app, ON_CANVAS, 0.48);
    let at = inside(state(&app));
    press(&mut app, [at.x, at.y], Modifiers::NONE);
    move_to(&mut app, [at.x + 20.7, at.y - 30.2], Modifiers::NONE);
    enter(&mut app);
    assert_moved(pixels(&app, id), &before, [21, -30], "after Enter");
    move_to(&mut app, [at.x + 37.3, at.y - 21.6], Modifiers::NONE);
    release(&mut app, [at.x + 37.3, at.y - 21.6], Modifiers::NONE);
    assert_moved(pixels(&app, id), &before, [21, -30], "after the release");
}

/// The texts painted in the last frame.
fn texts(app: &PhotocraftApp) -> Vec<String> {
    app.canvas_tools.frames.as_ref().unwrap().texts().iter().map(|text| text.text.clone()).collect()
}

/// The numbers after "ΔX:" and "ΔY:" among `texts`, one for each time they are painted.
fn readout(texts: &[String]) -> [Vec<f64>; 2] {
    let number = |text: &str| -> f64 {
        let digits: String = text.replace('\u{2212}', "-").chars().filter(|c| c.is_ascii_digit() || matches!(c, '-' | '.')).collect();
        digits.parse().unwrap_or(f64::NAN)
    };
    ["ΔX:", "ΔY:"].map(|label| texts.windows(2).filter(|pair| pair[0].trim() == label).map(|pair| number(&pair[1])).collect())
}

#[test]
fn the_numbers_at_the_pointer_are_where_the_layer_lands() {
    for whole in [true, false] {
        let mut app = document([1200, 900], 8);
        app.run("prefs.set", json!({"path": PIXEL_GRID, "value": whole})).unwrap();
        picture(&mut app, ON_CANVAS);
        free_transform(&mut app, ON_CANVAS, 0.48);
        let mut seen = Vec::new();
        drag_with(&mut app, &AWAY.map(|(to, _)| to), Modifiers::NONE, |app, _| seen.push(texts(app)));
        for ((to, by), texts) in AWAY.iter().zip(&seen) {
            let expected = if whole { by.map(f64::from) } else { *to };
            let [x, y] = readout(texts);
            assert!(x.len() == 1 && y.len() == 1, "one pair of numbers, whole {whole}: {x:?} {y:?} in {texts:?}");
            // One digit after the point is shown.
            let far = if whole { 1e-9 } else { 0.11 };
            assert!((x[0] - expected[0]).abs() < far && (y[0] - expected[1]).abs() < far, "whole {whole}: {x:?} {y:?}, not {expected:?}");
        }
    }
}

/// Zoomed in so far that a pixel is 32 points wide, the box's handles are at the pixels the layer lands on, not at the
/// pointer half a pixel beside them.
#[test]
fn the_box_is_drawn_where_the_layer_lands() {
    for whole in [true, false] {
        let mut app = document([100, 80], 8);
        app.run("prefs.set", json!({"path": PIXEL_GRID, "value": whole})).unwrap();
        let at = Rect::new(40, 30, 60, 46);
        picture(&mut app, at);
        free_transform(&mut app, at, 32.0);
        drag_with(&mut app, &[[0.7, 0.3]], Modifiers::NONE, |app, _| {
            let handle = |at: [f64; 2]| {
                let at = to_screen(app, at);
                app.canvas_tools.frames.as_ref().unwrap().shape_bounds().iter().any(|r| r.width().max(r.height()) < 16.0 && r.center().distance(at) < 0.6)
            };
            assert_eq!([handle([41.0, 30.0]), handle([40.7, 30.3])], [whole, !whole], "the top left handle, whole {whole}");
            assert_eq!([handle([61.0, 46.0]), handle([60.7, 46.3])], [whole, !whole], "the bottom right handle, whole {whole}");
        });
    }
}

/// What the rounding leaves alone: Transform Selection, Content-Aware Scale and the reference point stay at the pointer, and
/// scaling a layer does.
#[test]
fn other_drags_stay_at_the_pointer() {
    let follows = Vec2::new(37.3, -21.6);
    let to = &AWAY.map(|(to, _)| to);

    let mut app = document([1200, 900], 8);
    picture(&mut app, ON_CANVAS);
    app.run("select.rect", json!({"x": 100, "y": 120, "width": 196, "height": 140})).unwrap();
    look_at(&mut app, ON_CANVAS, 0.48);
    choose(&mut app, "select.transformSelection");
    assert!(app.ui.transform.as_ref().unwrap().selection);
    let from = state(&app);
    drag(&mut app, to);
    assert!(near(state(&app), from.moved(follows), 0.01), "Transform Selection: {:?}", state(&app));

    let mut app = document([1200, 900], 8);
    picture(&mut app, ON_CANVAS);
    look_at(&mut app, ON_CANVAS, 0.48);
    choose(&mut app, "edit.contentAwareScale");
    assert!(app.ui.transform.as_ref().unwrap().content_aware.is_some());
    let from = state(&app);
    drag(&mut app, to);
    assert!(near(state(&app), from.moved(follows), 0.01), "Content-Aware Scale: {:?}", state(&app));

    let mut app = document([1200, 900], 8);
    app.run("prefs.set", json!({"path": "tools.showReferencePoint", "value": true})).unwrap();
    picture(&mut app, ON_CANVAS);
    free_transform(&mut app, ON_CANVAS, 0.48);
    let from = state(&app);
    press(&mut app, [from.pivot.x, from.pivot.y], Modifiers::NONE);
    move_to(&mut app, [from.pivot.x + 37.3, from.pivot.y - 21.6], Modifiers::NONE);
    release(&mut app, [from.pivot.x + 37.3, from.pivot.y - 21.6], Modifiers::NONE);
    let now = state(&app);
    assert!(now.quad == from.quad && (now.pivot - from.pivot - follows).hypot() < 0.01, "the reference point: {now:?}");

    let corner = from.quad[2];
    press(&mut app, [corner.x, corner.y], Modifiers::NONE);
    move_to(&mut app, [corner.x + 37.3, corner.y + 40.0], Modifiers::SHIFT);
    release(&mut app, [corner.x + 37.3, corner.y + 40.0], Modifiers::SHIFT);
    let now = state(&app).quad;
    assert!((now[2] - corner - Vec2::new(37.3, 40.0)).hypot() < 0.01 && now[0] == from.quad[0], "a corner: {now:?}");
}

/// Shapes alone keep the rounding they have, of the corners and not of the reference point. One beside a pixel layer moves
/// by the way both are moved by.
#[test]
fn shapes_and_pixels_move_together() {
    for pixels_too in [false, true] {
        let mut app = document([1200, 900], 8);
        app.run("shape.create", json!({"kind": "rect", "rect": [100, 120, 196, 140], "fill": "#ff0000"})).unwrap();
        let shape = active(&app);
        let picture = pixels_too.then(|| {
            let id = picture(&mut app, Rect::new(250, 300, 411, 403));
            app.run("layer.select", json!({"layer": shape.0, "mode": "add"})).unwrap();
            (id, pixels(&app, id))
        });
        let box_of = |app: &PhotocraftApp| {
            let doc = app.session.active().unwrap().doc.clone();
            let LayerContent::Shape(shape) = &doc.layer(shape).unwrap().content else { panic!("a shape layer") };
            shape.path.control_bounds().unwrap()
        };
        let before = box_of(&app);
        free_transform(&mut app, ON_CANVAS, 0.48);
        if let Some((id, before)) = &picture {
            drag_by_whole_pixels(&mut app, &AWAY, "a shape and a pixel layer");
            enter(&mut app);
            assert_moved(pixels(&app, *id), before, [37, -22], "the pixel layer beside the shape");
        } else {
            let to = moved(state(&app), [37, -22]).quad;
            drag(&mut app, &AWAY.map(|(to, _)| to));
            assert!(state(&app).quad.iter().zip(&to).all(|(a, b)| (*a - *b).hypot() < 1e-9), "{:?}, not {to:?}", state(&app).quad);
            enter(&mut app);
        }
        let now = box_of(&app);
        let to = (before.0 + 37.0, before.1 - 22.0, before.2 + 37.0, before.3 - 22.0);
        assert!([now.0 - to.0, now.1 - to.1, now.2 - to.2, now.3 - to.3].iter().all(|d| d.abs() < 1e-6), "{now:?}, not {to:?}");
    }
}

/// Shift keeps the move on one axis.
#[test]
fn shift_moves_along_one_axis_by_whole_pixels() {
    let mut app = document([1200, 900], 8);
    picture(&mut app, ON_CANVAS);
    free_transform(&mut app, ON_CANVAS, 0.48);
    let from = state(&app);
    drag_with(&mut app, &[[20.7, 4.2], [37.3, 5.6]], Modifiers::SHIFT, |_, _| {});
    assert_eq!(state(&app), moved(from, [37, 0]));
}
