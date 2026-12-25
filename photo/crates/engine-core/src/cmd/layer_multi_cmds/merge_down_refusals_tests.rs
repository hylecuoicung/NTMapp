//! NTMapp: `Ctrl+E` with one layer selected is Merge Down, and the merged layer takes the place of both layers. It must
//! not run where that would lose one of them: a layer with its eye off, an adjustment layer below, or locked pixels
//! below. What it merges into keeps its clipping, and Merge Visible leaves alone what a hidden clip base hides.

use photocraft_doc::{Layer, LayerId};
use photocraft_geom::Rect;
use serde_json::json;

use crate::Session;

const CANVAS: Rect = Rect::new(0, 0, 60, 40);

/// A white Background, `Below` (red) and `Top` (blue, active).
fn stack() -> (Session, LayerId, LayerId) {
    let mut s = crate::session();
    s.execute("file.new", json!({"width": 60, "height": 40, "background": "white"})).unwrap();
    let below = paint(&mut s, "Below", Rect::new(5, 5, 30, 30), [1.0, 0.0, 0.0, 1.0]);
    let top = paint(&mut s, "Top", Rect::new(20, 10, 50, 35), [0.0, 0.0, 1.0, 1.0]);
    (s, below, top)
}

fn paint(s: &mut Session, name: &str, rect: Rect, color: [f32; 4]) -> LayerId {
    let id = LayerId(s.execute("layer.new.layer", json!({"name": name})).unwrap()["layer"].as_u64().unwrap());
    s.edit("Paint", |doc, _| {
        doc.layer_mut(id).unwrap().surface_mut().unwrap().fill_rect(rect, &color);
        Ok(())
    })
    .unwrap();
    id
}

fn select(s: &mut Session, id: LayerId) {
    s.execute("layer.select", json!({"layer": id.0})).unwrap();
}

fn hide(s: &mut Session, id: LayerId) {
    s.execute("layer.setProps", json!({"layer": id.0, "visible": false})).unwrap();
}

fn layer(s: &Session, id: LayerId) -> &Layer {
    s.active().unwrap().doc.layer(id).unwrap()
}

fn flat(s: &Session) -> photocraft_compose::Buffer {
    let doc = &s.active().unwrap().doc;
    photocraft_compose::render(doc, CANVAS)
}

/// A stack and why its active layer cannot merge down.
type Case = (&'static str, fn(&mut Session, LayerId, LayerId), &'static str);

const REFUSED: &[Case] = &[
    ("the layer below is hidden", |s, below, _| hide(s, below), "the layer below is hidden"),
    (
        "the layer below is clipped to a hidden one",
        |s, below, _| {
            s.execute("layer.createClippingMask", json!({})).unwrap();
            hide(s, below);
            paint(s, "Note", Rect::new(10, 10, 20, 20), [0.0, 1.0, 0.0, 1.0]);
        },
        "the layer below is hidden",
    ),
    ("the active layer is hidden", |s, _, top| hide(s, top), "the layer is hidden"),
    (
        "an adjustment layer is below",
        |s, below, top| {
            select(s, below);
            s.execute("layer.newAdjustmentLayer.invert", json!({})).unwrap();
            select(s, top);
        },
        "the layer below is an adjustment layer",
    ),
    (
        "two adjustment layers",
        |s, _, _| {
            s.execute("layer.newAdjustmentLayer.invert", json!({})).unwrap();
            s.execute("layer.newAdjustmentLayer.invert", json!({})).unwrap();
        },
        "the layer below is an adjustment layer",
    ),
    (
        "the pixels below are locked",
        |s, below, _| {
            s.execute("layer.setProps", json!({"layer": below.0, "locks": {"pixels": true}})).unwrap();
        },
        "the layer below is locked",
    ),
    (
        "nothing is below",
        |s, _, _| {
            let background = s.active().unwrap().doc.layers[0].id;
            select(s, background);
        },
        "no layer below",
    ),
];

#[test]
fn merging_down_refuses_what_it_would_lose() {
    for (case, setup, why) in REFUSED {
        let (mut s, below, top) = stack();
        setup(&mut s, below, top);
        let active = s.active().unwrap().active_layer.unwrap();
        let before = s.active().unwrap().doc.clone();
        let steps = s.active().unwrap().history.past_len();
        // Ctrl+E, and Merge Down by itself: greyed, with the reason, and refused when it is run anyway.
        for cmd in ["layer.mergeLayers", "layer.mergeDown"] {
            assert!(s.disabled_reason(cmd).is_some_and(|r| r.contains(why)), "{case}: {cmd}: {:?}", s.disabled_reason(cmd));
            let error = s.execute(cmd, json!({})).unwrap_err().to_string();
            assert!(error.contains(why), "{case}: {cmd}: {error}");
        }
        // A script that names the layer while another one is active gets the same answer.
        select(&mut s, before.layers[0].id);
        let error = s.execute("layer.mergeDown", json!({"layer": active.0})).unwrap_err().to_string();
        assert!(error.contains(why), "{case}: by name: {error}");
        let after = s.active().unwrap();
        assert_eq!(after.doc, before, "{case}: the document changed");
        assert_eq!(after.history.past_len(), steps, "{case}: a refused merge is not a step");
    }
}

/// Merging into any other layer, or an adjustment into the pixels below it, keeps working.
#[test]
fn merging_down_still_takes_what_loses_nothing() {
    let (mut s, below, top) = stack();
    select(&mut s, below);
    s.execute("layer.newAdjustmentLayer.invert", json!({})).unwrap();
    // Clipped to the layer it goes into, so that it changes nothing else.
    s.execute("layer.createClippingMask", json!({})).unwrap();
    let before = flat(&s);
    assert!(s.is_enabled("layer.mergeLayers") && s.is_enabled("layer.mergeDown"));
    s.execute("layer.mergeLayers", json!({})).unwrap();
    assert_eq!(flat(&s), before, "the adjustment is in the pixels now");
    // Two layers of a group whose eye is off lose nothing either.
    s.execute("layer.select", json!({"layers": [below.0, top.0]})).unwrap();
    let group = LayerId(s.execute("layer.groupLayers", json!({})).unwrap()["layer"].as_u64().unwrap());
    hide(&mut s, group);
    select(&mut s, top);
    assert!(s.is_enabled("layer.mergeLayers"));
    s.execute("layer.mergeLayers", json!({})).unwrap();
    s.execute("layer.setProps", json!({"layer": group.0, "visible": true})).unwrap();
    assert_eq!(flat(&s), before, "both layers are in the merged one");
}

/// One layer selected is not always Merge Down: a clip base merges its own clipped layers, and a group itself.
#[test]
fn a_clip_base_and_a_group_merge_over_a_hidden_layer() {
    let (mut s, below, top) = stack();
    paint(&mut s, "Clipped", CANVAS, [0.0, 1.0, 0.0, 1.0]);
    s.execute("layer.createClippingMask", json!({})).unwrap();
    hide(&mut s, below);
    select(&mut s, top);
    let before = flat(&s);
    assert!(s.is_enabled("layer.mergeLayers"));
    s.execute("layer.mergeLayers", json!({})).unwrap();
    s.execute("layer.groupLayers", json!({})).unwrap();
    assert!(s.is_enabled("layer.mergeLayers"));
    s.execute("layer.mergeLayers", json!({})).unwrap();
    assert_eq!(flat(&s), before);
    assert!(!layer(&s, below).visible, "the hidden layer is still there");
}

/// A note above a photo that is clipped to its frame.
#[test]
fn a_layer_merged_into_a_clipped_photo_leaves_it_clipped() {
    let (mut s, frame, photo) = stack();
    s.edit("Fill", |doc, _| {
        doc.layer_mut(photo).unwrap().surface_mut().unwrap().fill_rect(CANVAS, &[0.0, 0.0, 1.0, 1.0]);
        Ok(())
    })
    .unwrap();
    s.execute("layer.createClippingMask", json!({})).unwrap();
    paint(&mut s, "Note", Rect::new(10, 10, 20, 20), [0.0, 1.0, 0.0, 1.0]);
    let before = flat(&s);
    s.execute("layer.mergeLayers", json!({})).unwrap();
    assert!(layer(&s, photo).clipped, "still clipped to the frame");
    assert!(layer(&s, frame).visible);
    assert_eq!(flat(&s), before, "the photo stays inside its frame");
}

/// Photo clipped to a frame whose eye is off: neither shows, so neither is merged.
#[test]
fn merge_visible_leaves_what_a_hidden_clip_base_hides() {
    for adjustment in [false, true] {
        let (mut s, below, frame) = stack();
        let clipped = if adjustment {
            LayerId(s.execute("layer.newAdjustmentLayer.invert", json!({})).unwrap()["layer"].as_u64().unwrap())
        } else {
            paint(&mut s, "Photo", CANVAS, [0.0, 1.0, 0.0, 1.0])
        };
        s.execute("layer.createClippingMask", json!({})).unwrap();
        let framed = flat(&s);
        hide(&mut s, frame);
        let before = flat(&s);
        s.execute("layer.mergeVisible", json!({})).unwrap();
        assert_eq!(flat(&s), before, "adjustment {adjustment}: what the picture shows changed");
        assert!(s.active().unwrap().doc.layer(below).is_none(), "the visible layers are merged");
        assert!(layer(&s, clipped).clipped && !layer(&s, frame).visible, "the photo is still clipped to its hidden frame");
        s.execute("layer.setProps", json!({"layer": frame.0, "visible": true})).unwrap();
        assert_eq!(flat(&s), framed, "adjustment {adjustment}: with the frame shown again");
    }
}
