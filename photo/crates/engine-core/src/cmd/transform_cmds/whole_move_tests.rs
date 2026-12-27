//! NTMapp: a Free Transform whose box was only moved by whole pixels leaves the pixels as they were, only elsewhere:
//! no row more or less, and nothing resampled.

use super::*;

/// How far the box is moved, in whole pixels.
const MOVES: [[i32; 2]; 4] = [[37, -22], [-12, 10], [201, 77], [-160, -143]];

/// An 800 x 600 document with a picture of `size` at (100, 120) on a layer of its own. Its pixels differ from their
/// neighbours, so a row more or less, or a pixel that was mixed with the next one, shows. With `soft` their opacity
/// differs too, and every fifth one is clear and still holds a colour, as beside a layer that was scaled.
fn picture(size: [i32; 2], depth: u32, soft: bool) -> Session {
    let mut s = crate::session();
    s.execute("file.new", json!({"width": 800, "height": 600, "background": "white", "depth": depth})).unwrap();
    s.execute("layer.new.layer", json!({})).unwrap();
    s.edit("paint", |doc, id| {
        let at = Rect::new(100, 120, 100 + size[0], 120 + size[1]);
        let opacity = |x: i32, y: i32| if soft { ((x + 2 * y) % 5) as f32 / 4.0 } else { 1.0 };
        let colour = |x: i32, y: i32| [0.2 + (x % 97) as f32 / 125.0, 0.2 + (y % 89) as f32 / 125.0, 0.2 + ((x + 3 * y) % 7) as f32 / 10.0, opacity(x, y)];
        let px: Vec<f32> = (0..size[1]).flat_map(|y| (0..size[0]).flat_map(move |x| colour(x, y))).collect();
        doc.layer_mut(id.unwrap()).unwrap().surface_mut().unwrap().write_region(at, &px);
        Ok(())
    })
    .unwrap();
    s
}

/// The active layer's box and its pixels: a smart object's are the picture it shows.
fn shown(s: &Session) -> (Rect, Vec<f32>) {
    let st = s.active().unwrap();
    let surface = st.doc.layer(st.active_layer.unwrap()).unwrap().surface().unwrap();
    let bounds = surface.content_bounds();
    (bounds, surface.read_region(bounds))
}

/// What Free Transform runs for a box that was only moved: its frame and where the corners are now.
fn move_box(s: &mut Session, [dx, dy]: [i32; 2], interpolation: &str) {
    let st = s.active().unwrap();
    let b = transform_bounds(&st.doc, st.doc.layer(st.active_layer.unwrap()).unwrap());
    let to = b.translate(dx, dy);
    let quad = [[to.x0, to.y0], [to.x1, to.y0], [to.x1, to.y1], [to.x0, to.y1]];
    s.execute("edit.transform", json!({"rect": [b.x0, b.y0, b.x1, b.y1], "quad": quad, "interpolation": interpolation})).unwrap();
}

/// What `what` became when it was moved by each of [`MOVES`], where that is not the same picture elsewhere.
fn changed_by_moves(s: &mut Session, interpolation: &str, what: &str) -> Vec<String> {
    let (bounds, pixels) = shown(s);
    let mut changed = Vec::new();
    for by in MOVES {
        move_box(s, by, interpolation);
        let (moved, now) = shown(s);
        if moved != bounds.translate(by[0], by[1]) {
            changed.push(format!("{what}, moved by {by:?}: {bounds:?} became {moved:?}"));
        } else if now != pixels {
            let most = now.iter().zip(&pixels).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            changed.push(format!("{what}, moved by {by:?}: its pixels changed by up to {most}"));
        }
        assert!(s.undo());
    }
    changed
}

/// The frame's corners were sent through the unit square and back, which left a hair on the offset: the row just outside
/// the pixels got a trace of cover, and the layer grew by it.
#[test]
fn a_layer_moved_by_whole_pixels_keeps_its_pixels() {
    let mut changed = Vec::new();
    for depth in [8, 16, 32] {
        for (size, soft) in [([196, 140], false), ([187, 141], false), ([200, 140], false), ([196, 141], true)] {
            let mut s = picture(size, depth, soft);
            for interpolation in ["nearest", "bilinear", "bicubic"] {
                changed.extend(changed_by_moves(&mut s, interpolation, &format!("{size:?} at {depth} bits, soft {soft}, {interpolation}")));
            }
        }
    }
    assert!(changed.is_empty(), "{}", changed.join("\n"));
}

/// A smart object is drawn again from its source where it lands, at any scale.
#[test]
fn a_smart_object_moved_by_whole_pixels_keeps_its_picture() {
    let mut changed = Vec::new();
    for (size, percent) in [
        ([200, 100], 100.0),
        ([200, 100], 150.0),
        ([200, 100], 36.0),
        ([200, 120], 35.0),
        ([400, 300], 36.0),
        ([160, 120], 80.0),
        ([200, 120], 130.0),
        ([196, 140], 125.0),
        ([200, 100], 37.3),
        ([187, 141], 50.0),
    ] {
        let mut s = picture(size, 8, false);
        s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
        s.execute("edit.transform", json!({"scaleX": percent, "scaleY": percent})).unwrap();
        changed.extend(changed_by_moves(&mut s, "bicubic", &format!("{size:?} at {percent} %")));
    }
    assert!(changed.is_empty(), "{}", changed.join("\n"));
}

/// The same for one with a warp, and for one with a corner pulled out (Distort).
#[test]
fn a_bent_smart_object_moved_by_whole_pixels_keeps_its_picture() {
    let mut changed = Vec::new();
    for size in [[200, 100], [196, 141]] {
        for what in ["warped", "distorted"] {
            let mut s = picture(size, 8, false);
            s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
            if what == "warped" {
                s.execute("edit.transform.warp", json!({"style": "arc", "bend": 30})).unwrap();
            } else {
                let [w, h] = size;
                let quad = [[100, 120], [100 + w, 120], [140 + w, 150 + h], [100, 120 + h]];
                s.execute("edit.transform", json!({"rect": [100, 120, 100 + w, 120 + h], "quad": quad})).unwrap();
            }
            changed.extend(changed_by_moves(&mut s, "bicubic", &format!("{size:?}, {what}")));
        }
    }
    assert!(changed.is_empty(), "{}", changed.join("\n"));
}

/// A scaled smart object whose box lies on whole pixels fills it, and nothing beside it: the last digits of its corners
/// left a trace of cover, which nobody sees, in one row more.
#[test]
fn a_scaled_smart_object_fills_its_box_and_no_more() {
    let mut wrong = Vec::new();
    for (size, percent) in [([200, 100], 150), ([200, 100], 50), ([200, 100], 36), ([200, 120], 35), ([200, 120], 130), ([160, 120], 80), ([400, 300], 36)] {
        let mut s = picture(size, 8, false);
        s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
        s.execute("edit.transform", json!({"scaleX": percent, "scaleY": percent})).unwrap();
        let [w, h] = size.map(|side| side * percent / 100);
        let (x, y) = (100 + (size[0] - w) / 2, 120 + (size[1] - h) / 2);
        let (bounds, filled) = (shown(&s).0, Rect::new(x, y, x + w, y + h));
        if bounds != filled {
            wrong.push(format!("{size:?} at {percent} %: {bounds:?}, not {filled:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
