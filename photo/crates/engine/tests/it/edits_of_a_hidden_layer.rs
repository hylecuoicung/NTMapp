//! Clear, Cut, the fills and strokes, the Auto corrections, the adjustments and the filters refuse a hidden layer with
//! the brush's own sentence and leave its pixels, which nobody can see, as they are. What such a command edits in place
//! of the layer's pixels it still edits: a mask, an alpha channel, the Quick Mask, a new layer, a smart object's filters.

use photocraft_doc::{LayerContent, LayerId};
use photocraft_engine::Session;
use photocraft_engine::actions_cmds::{Action, ActionStep, ActionsExt};
use photocraft_engine::hidden_target::HIDDEN;
use photocraft_raster::Surface;
use serde_json::{Value, json};

/// A photo on its own layer over a white Background, with part of it selected and a path across it.
fn session() -> (Session, u64) {
    let mut s = Session::new();
    s.execute("file.new", json!({"width": 48, "height": 36, "background": "white"})).unwrap();
    let id = s.execute("layer.new.layer", json!({"name": "photo"})).unwrap()["layer"].as_u64().unwrap();
    s.edit("photo", |doc, _| {
        let b = doc.bounds();
        let tone = |v: usize| 0.2 + (v % 61) as f32 / 100.0;
        let px: Vec<f32> = (0..36).flat_map(|y| (0..48).flat_map(move |x| [tone(5 * x + y), tone(x * y + 7), tone(3 * y + x * x), 1.0])).collect();
        doc.layer_mut(LayerId(id)).unwrap().surface_mut().unwrap().write_region(b, &px);
        Ok(())
    })
    .unwrap();
    s.execute("path.set", json!({"path": {"subpaths": [{"knots": [[4, 4], [40, 4], [40, 30]]}]}})).unwrap();
    s.execute("select.rect", json!({"x": 10, "y": 8, "width": 16, "height": 14})).unwrap();
    (s, id)
}

fn show(s: &mut Session, id: u64, visible: bool) {
    s.execute("layer.setProps", json!({"layer": id, "visible": visible})).unwrap();
}

/// The photo hidden, by its own eye or by the eye of the group around it, and still active: the session, the photo and
/// the row that hides it.
fn hidden(in_group: bool) -> (Session, u64, u64) {
    let (mut s, id) = session();
    let mut hides = id;
    if in_group {
        s.execute("layer.groupLayers", json!({})).unwrap();
        hides = s.active().unwrap().active_layer.unwrap().0;
    }
    show(&mut s, hides, false);
    s.execute("layer.select", json!({"layer": id})).unwrap();
    (s, id, hides)
}

fn pixels(s: &Session, id: u64) -> Surface {
    s.active().unwrap().doc.layer(LayerId(id)).unwrap().surface().unwrap().clone()
}

fn steps(s: &Session) -> usize {
    s.active().unwrap().history.past_len()
}

/// One call of every kind of command that changes the layer's pixels.
fn edits() -> Vec<(&'static str, Value)> {
    vec![
        ("edit.clear", json!({})),
        ("edit.cut", json!({})),
        ("edit.fill", json!({"contents": "color", "color": "#0000ff"})),
        ("edit.fillForeground", json!({})),
        ("edit.fillBackgroundPreserve", json!({})),
        ("edit.stroke", json!({"width": 2, "color": "#0000ff"})),
        ("edit.contentAwareFill", json!({})),
        ("edit.deleteAndFillSelection", json!({})),
        ("image.adjustments.invert", json!({})),
        ("image.adjustments.levels", json!({"gamma": 1.6})),
        ("image.adjustments.desaturate", json!({})),
        ("image.autoTone", json!({})),
        ("image.applyImage", json!({})),
        ("layer.new.layerViaCut", json!({})),
        ("path.fill", json!({"color": "#0000ff"})),
        ("path.stroke", json!({"tool": "brush", "size": 5, "color": "#0000ff"})),
        ("paint.contentAwareMove", json!({"offset": [14, 8]})),
        ("paint.remove", json!({"points": [[14, 12], [22, 16]], "size": 6})),
        ("filter.blur.gaussianBlur", json!({"radius": 3})),
        ("filter.cameraRaw", json!({"exposure": 1.0})),
        ("filter.render.clouds", json!({})),
        ("filter.render.tree", json!({})),
    ]
}

#[test]
fn a_hidden_layer_is_refused_and_a_shown_one_is_edited() {
    for in_group in [false, true] {
        for (cmd, p) in edits() {
            let (mut s, id, hides) = hidden(in_group);
            let (doc, past) = (s.active().unwrap().doc.clone(), steps(&s));
            let e = s.execute(cmd, p.clone()).unwrap_err().to_string();
            assert!(e.contains(HIDDEN), "{cmd}, in a group: {in_group}: {e}");
            assert!(s.active().unwrap().doc == doc && steps(&s) == past, "{cmd}, in a group: {in_group}: the document changed");
            show(&mut s, hides, true);
            let before = pixels(&s, id);
            s.execute(cmd, p).unwrap_or_else(|e| panic!("{cmd}, in a group: {in_group}, shown again: {e}"));
            assert!(pixels(&s, id) != before, "{cmd}, in a group: {in_group}: the shown layer stays as it was");
        }
    }
}

/// Red Eye and the Pattern Stamp may find nothing to change in the photo, so only the refusal is held here.
#[test]
fn red_eye_and_the_pattern_stamp_are_refused_too() {
    for (cmd, p) in [("paint.redEye", json!({"x": 16, "y": 14})), ("paint.patternStamp", json!({"points": [[14, 12], [22, 16]], "size": 6}))] {
        let (mut s, id, _) = hidden(false);
        let before = pixels(&s, id);
        let e = s.execute(cmd, p.clone()).unwrap_err().to_string();
        assert!(e.contains(HIDDEN), "{cmd}: {e}");
        assert!(pixels(&s, id) == before, "{cmd}");
        show(&mut s, id, true);
        s.execute(cmd, p).unwrap_or_else(|e| panic!("{cmd}, shown again: {e}"));
    }
}

/// A call that names the hidden layer while another one is active is refused too, and one that names a shown layer
/// while the hidden one is active runs.
#[test]
fn the_layer_that_a_call_names_decides() {
    let (mut s, id, _) = hidden(false);
    let other = s.execute("layer.new.layer", json!({})).unwrap()["layer"].as_u64().unwrap();
    s.execute("edit.fill", json!({"contents": "color", "color": "#804020"})).unwrap();
    let blur = |layer: u64| json!({"layer": layer, "radius": 3});
    let before = pixels(&s, id);
    let e = s.execute("filter.blur.gaussianBlur", blur(id)).unwrap_err().to_string();
    assert!(e.contains(HIDDEN), "{e}");
    assert!(pixels(&s, id) == before);
    s.execute("layer.select", json!({"layer": id})).unwrap();
    s.execute("image.adjustments.invert", json!({"layer": other})).unwrap();
}

#[test]
fn a_targeted_mask_alpha_channel_or_quick_mask_still_takes_them() {
    for target in ["mask", "alpha", "quickMask"] {
        for (cmd, p) in [
            ("edit.fill", json!({"contents": "color", "color": "#606060"})),
            ("edit.fillForeground", json!({})),
            ("edit.clear", json!({})),
            ("image.adjustments.invert", json!({})),
            ("filter.blur.gaussianBlur", json!({"radius": 3})),
        ] {
            let (mut s, id, _) = hidden(false);
            match target {
                "mask" => {
                    s.execute("layer.layerMask.revealSelection", json!({})).unwrap();
                    s.execute("channel.target", json!({"channel": "mask"})).unwrap();
                }
                "alpha" => {
                    s.execute("select.saveSelection", json!({"name": "saved"})).unwrap();
                    s.execute("channel.target", json!({"channel": "saved"})).unwrap();
                }
                _ => {
                    s.execute("select.editInQuickMaskMode", json!({"on": true})).unwrap();
                }
            }
            // The edge of the saved, masked or painted area runs through the selection.
            if target != "quickMask" {
                s.execute("select.rect", json!({"x": 4, "y": 4, "width": 16, "height": 12})).unwrap();
            }
            let plane = |s: &Session| {
                let doc = &s.active().unwrap().doc;
                match target {
                    "mask" => doc.layer(LayerId(id)).unwrap().mask.as_ref().unwrap().surface.clone(),
                    "alpha" => doc.channels[0].surface.clone(),
                    _ => doc.quick_mask.as_ref().unwrap().surface.clone(),
                }
            };
            let (photo, before) = (pixels(&s, id), plane(&s));
            s.execute(cmd, p).unwrap_or_else(|e| panic!("{cmd}, {target}: {e}"));
            assert!(plane(&s) != before, "{cmd}: the {target} is edited");
            assert!(pixels(&s, id) == photo, "{cmd}, {target}: the hidden photo stays");
        }
    }
}

/// These leave the hidden layer's own pixels alone.
#[test]
fn what_keeps_the_hidden_pixels_still_runs() {
    for (cmd, p) in [
        ("edit.contentAwareFill", json!({"output": "new"})),
        ("filter.render.tree", json!({"newLayer": true})),
        ("paint.remove", json!({"points": [[14, 12], [22, 16]], "size": 6, "newLayer": true})),
        ("filter.filterGallery", json!({"list": true})),
        ("edit.copy", json!({})),
        ("layer.new.layerViaCopy", json!({})),
    ] {
        let (mut s, id, _) = hidden(false);
        let before = pixels(&s, id);
        s.execute(cmd, p).unwrap_or_else(|e| panic!("{cmd}: {e}"));
        assert!(pixels(&s, id) == before, "{cmd}");
    }
}

/// A smart object takes a filter or an adjustment as a smart filter, which can be hidden or thrown away later.
#[test]
fn a_hidden_smart_object_still_takes_smart_filters() {
    let (mut s, _, _) = hidden(false);
    s.execute("select.deselect", json!({})).unwrap();
    let id = s.execute("filter.convertForSmartFilters", json!({})).unwrap()["layer"].as_u64().unwrap();
    assert!(!s.active().unwrap().doc.layer(LayerId(id)).unwrap().visible);
    s.execute("filter.blur.gaussianBlur", json!({"radius": 3})).unwrap();
    s.execute("image.adjustments.invert", json!({})).unwrap();
    let LayerContent::Smart(smart) = &s.active().unwrap().doc.layer(LayerId(id)).unwrap().content else { panic!("a smart object") };
    assert_eq!(smart.smart_filters.len(), 2);
    // Its pixels can't be cleared or filled, shown or hidden.
    s.execute("select.rect", json!({"x": 10, "y": 8, "width": 16, "height": 14})).unwrap();
    assert!(s.execute("edit.clear", json!({})).is_err());
}

/// A recorded action stops at the step with the same sentence, and the Actions panel learns it before the step's dialog.
#[test]
fn a_recorded_action_stops_at_a_hidden_layer_with_the_same_sentence() {
    let (mut s, id, _) = hidden(false);
    let play = [("image.adjustments.invert", json!({})), ("filter.lastFilter", json!({}))];
    // The last filter is a blur of a shown layer.
    let background = s.active().unwrap().doc.layers[0].id.0;
    s.execute("layer.select", json!({"layer": background})).unwrap();
    s.execute("filter.blur.gaussianBlur", json!({"radius": 3})).unwrap();
    s.execute("layer.select", json!({"layer": id})).unwrap();
    for (i, (cmd, p)) in play.into_iter().enumerate() {
        s.actions_mut().list.push(Action::new(cmd, vec![ActionStep::new("layer.select", json!({"layer": id})), ActionStep::new(cmd, p.clone())])).unwrap();
        let before = pixels(&s, id);
        let played = s.execute("actions.play", json!({"action": i})).unwrap();
        assert_eq!(played["failed"]["step"], json!(1), "{cmd}: {played}");
        assert!(played["failed"]["error"].as_str().is_some_and(|e| e.contains(HIDDEN)), "{cmd}: {played}");
        assert!(pixels(&s, id) == before, "{cmd}");
        assert!(s.precheck(cmd, &p).unwrap_err().to_string().contains(HIDDEN), "{cmd}: before its dialog");
    }
}
