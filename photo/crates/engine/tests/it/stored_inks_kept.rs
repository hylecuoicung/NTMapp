//! NTMapp: a CMYK or Lab layer keeps its stored values wherever an edit does not mean to change them: outside the
//! selection of an adjustment, and when a mask, a layer style or a Smart Object is made into pixels. Read back from the
//! screen colours, black ink alone (a printed text) came out as a mix of four inks.

use photocraft_engine::Session;
use photocraft_geom::Rect;
use serde_json::{Value, json};

const W: i32 = 32;
const H: i32 = 12;
/// Selected for the adjustments; [`KEPT`] is what they must leave alone.
const PART: Rect = Rect::new(20, 0, 32, 12);
const KEPT: Rect = Rect::new(0, 0, 20, 12);

/// Four-pixel columns that no way through RGB gives back. CMYK: black alone, half of it, rich black, cyan (outside the
/// screen's colours), a mix. Lab: colours far outside the screen's.
const CMYK: [[f32; 4]; 5] = [[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 0.5], [0.8, 0.6, 0.6, 1.0], [1.0, 0.0, 0.0, 0.0], [0.2, 0.9, 0.1, 0.4]];
const LAB: [[f32; 3]; 5] = [[0.5, 0.95, 0.5], [0.3, 0.1, 0.9], [0.9, 0.1, 0.1], [0.6, 0.5, 0.05], [0.2, 0.9, 0.9]];

/// One layer (transparent where nothing is painted) with the columns above, and mid tones in [`PART`].
fn document(mode: &str, depth: u32) -> Session {
    let mut s = Session::new();
    s.execute("file.new", json!({"width": W, "height": H, "mode": mode, "depth": depth, "background": "white"})).unwrap();
    s.execute("layer.new.layerFromBackground", json!({})).unwrap();
    s.edit("columns", |doc, _| {
        let surf = doc.layers[0].surface_mut().unwrap();
        for i in 0..5 {
            let mut px = if mode == "cmyk" { CMYK[i].to_vec() } else { LAB[i].to_vec() };
            px.push(1.0);
            surf.fill_rect(Rect::new(4 * i as i32, 0, 4 * i as i32 + 4, H), &px);
        }
        for x in PART.x0..PART.x1 {
            let v = 0.2 + 0.04 * (x - PART.x0) as f32;
            let px = if mode == "cmyk" { vec![v, 0.3, 0.6, 0.1, 1.0] } else { vec![v, 0.55, 0.4, 1.0] };
            surf.fill_rect(Rect::new(x, 0, x + 1, H), &px);
        }
        Ok(())
    })
    .unwrap();
    s
}

/// The stored samples of the lowest layer over `r`.
fn stored(s: &Session, r: Rect) -> Vec<f32> {
    s.active().unwrap().doc.layers[0].surface().unwrap().read_region(r)
}

/// The colour samples of `v` alone, without the alpha that follows each pixel's.
fn colours(v: &[f32], mode: &str) -> Vec<f32> {
    let n = if mode == "cmyk" { 4 } else { 3 };
    v.chunks_exact(n + 1).flat_map(|p| p[..n].to_vec()).collect()
}

fn furthest(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

fn adjustments() -> Vec<(&'static str, Value)> {
    vec![
        ("levels", json!({"inBlack": 20})),
        ("curves", json!({"points": [[0, 0], [128, 160], [255, 255]]})),
        ("exposure", json!({"exposure": 0.5})),
        ("vibrance", json!({"vibrance": 60})),
        ("hueSaturation", json!({"colorize": true, "hue": 30, "saturation": 50})),
        ("blackWhite", json!({})),
        ("photoFilter", json!({"density": 60})),
        ("gradientMap", json!({"stops": [[0, "#000000"], [1, "#ffffff"]]})),
        ("selectiveColor", json!({"colors": "neutrals", "cyan": 50})),
        ("brightnessContrast", json!({"brightness": 30})),
        ("shadowsHighlights", json!({})),
    ]
}

#[test]
fn an_adjustment_leaves_the_values_outside_the_selection() {
    for mode in ["cmyk", "lab"] {
        for depth in [8, 16] {
            for (kind, p) in adjustments() {
                let mut s = document(mode, depth);
                s.execute("select.rect", json!({"x": PART.x0, "y": 0, "width": PART.width(), "height": H})).unwrap();
                let (kept, part) = (stored(&s, KEPT), stored(&s, PART));
                s.execute(&format!("image.adjustments.{kind}"), p).unwrap_or_else(|e| panic!("{kind}, {mode}: {e}"));
                assert_eq!(stored(&s, KEPT), kept, "{kind}, {mode} at {depth} bits: outside the selection");
                assert!(stored(&s, PART) != part, "{kind}, {mode} at {depth} bits: the selection is adjusted");
            }
        }
    }
}

/// Half selected, a pixel ends up half way between its stored values and the adjusted ones.
#[test]
fn a_half_selected_pixel_mixes_the_stored_values() {
    for mode in ["cmyk", "lab"] {
        let adjust = |k: f32| {
            let mut s = document(mode, 16);
            s.execute("select.all", json!({})).unwrap();
            s.edit("strength", |doc, _| {
                doc.selection.as_mut().unwrap().fill_rect(Rect::new(0, 0, W, H), &[k]);
                Ok(())
            })
            .unwrap();
            let before = stored(&s, KEPT);
            s.execute("image.adjustments.photoFilter", json!({"density": 60})).unwrap();
            (before, stored(&s, KEPT))
        };
        let ((before, full), (_, half)) = (adjust(1.0), adjust(0.5));
        let mixed: Vec<f32> = before.iter().zip(&full).map(|(b, f)| (b + f) / 2.0).collect();
        assert!(furthest(&half, &mixed) < 0.004, "{mode}: {}", furthest(&half, &mixed));
        assert!(furthest(&full, &before) > 0.02, "{mode}: the filter shows");
    }
}

/// Levels and Curves change the stored values just as their adjustment layers, flattened, do.
#[test]
fn levels_and_curves_work_on_the_stored_values() {
    for mode in ["cmyk", "lab"] {
        for (kind, p) in [("levels", json!({"inBlack": 20, "gamma": 1.3})), ("curves", json!({"points": [[0, 0], [128, 160], [255, 255]]}))] {
            let (mut pixels, mut layer) = (document(mode, 16), document(mode, 16));
            pixels.execute(&format!("image.adjustments.{kind}"), p.clone()).unwrap();
            layer.execute(&format!("layer.newAdjustmentLayer.{kind}"), json!({})).unwrap();
            layer.execute("layer.setAdjustment", p).unwrap();
            layer.execute("layer.flattenImage", json!({})).unwrap();
            let all = Rect::new(0, 0, W, H);
            let direct = colours(&stored(&pixels, all), mode);
            let n = if mode == "cmyk" { 4 } else { 3 };
            let flat = layer.active().unwrap().doc.layers[0].surface().unwrap().clone();
            let m = flat.channels();
            let flat: Vec<f32> = flat.read_region(all).chunks_exact(m).flat_map(|q| q[..n].to_vec()).collect();
            assert!(furthest(&direct, &flat) < 0.002, "{kind}, {mode}: {}", furthest(&direct, &flat));
        }
    }
    // Black ink alone stays black ink alone.
    let mut s = document("cmyk", 8);
    s.execute("image.adjustments.levels", json!({"gamma": 1.3})).unwrap();
    assert_eq!(&stored(&s, KEPT)[..4], &CMYK[0]);
}

/// What only turns a mask, a style or the layer itself into pixels keeps every colour that still shows.
#[test]
fn making_pixels_of_a_mask_a_style_or_a_smart_object_keeps_the_values() {
    let shadow = ("layer.layerStyle.dropShadow", json!({"distance": 40, "size": 0}));
    let ways: Vec<(&str, Vec<(&str, Value)>)> = vec![
        ("apply a white mask", vec![("layer.layerMask.revealAll", json!({})), ("layer.layerMask.apply", json!({}))]),
        ("mask from transparency", vec![("layer.layerMask.fromTransparency", json!({}))]),
        ("flatten all masks", vec![("layer.layerMask.revealAll", json!({})), ("file.scripts.flattenAllMasks", json!({}))]),
        ("rasterize the style", vec![shadow.clone(), ("layer.rasterize.layerStyle", json!({}))]),
        ("flatten all effects", vec![shadow, ("file.scripts.flattenAllLayerEffects", json!({}))]),
        ("smart object", vec![("layer.smartObjects.convertToSmartObject", json!({})), ("layer.rasterize.smartObject", json!({}))]),
        ("merged duplicate", vec![("image.duplicate", json!({"mergedOnly": true}))]),
    ];
    for mode in ["cmyk", "lab"] {
        for (what, steps) in &ways {
            let mut s = document(mode, 16);
            let before = colours(&stored(&s, KEPT), mode);
            for (cmd, p) in steps {
                s.execute(cmd, p.clone()).unwrap_or_else(|e| panic!("{what}, {mode}: {cmd}: {e}"));
            }
            let doc = &s.active().unwrap().doc;
            assert!(doc.layers.len() == 1 && doc.layers[0].surface().is_some(), "{what}, {mode}: one pixel layer");
            let after = colours(&stored(&s, KEPT), mode);
            assert!(furthest(&before, &after) < 0.0005, "{what}, {mode}: moved by {}", furthest(&before, &after));
        }
    }
}

/// A gray mask changes the opacity, not the colours.
#[test]
fn applying_a_gray_mask_changes_only_the_alpha() {
    for mode in ["cmyk", "lab"] {
        let mut s = document(mode, 8);
        let before = stored(&s, KEPT);
        s.execute("layer.layerMask.revealAll", json!({})).unwrap();
        s.edit("gray", |doc, _| {
            doc.layers[0].mask.as_mut().unwrap().surface.fill_rect(KEPT, &[0.5]);
            Ok(())
        })
        .unwrap();
        s.execute("layer.layerMask.apply", json!({})).unwrap();
        let after = stored(&s, KEPT);
        assert_eq!(colours(&after, mode), colours(&before, mode), "{mode}");
        let n = after.len() / (KEPT.width() * KEPT.height()) as usize;
        assert!(after.chunks_exact(n).all(|p| (p[n - 1] - 0.5).abs() < 0.01), "{mode}: half as opaque");
    }
}

/// A solid fill given in inks is rasterized in them.
#[test]
fn rasterizing_a_black_ink_fill_keeps_one_ink() {
    let mut s = document("cmyk", 8);
    s.execute("layer.newFillLayer.solidColor", json!({"cmyk": [0, 0, 0, 100]})).unwrap();
    s.execute("layer.rasterize.fillContent", json!({})).unwrap();
    let doc = &s.active().unwrap().doc;
    assert_eq!(doc.layers[1].surface().unwrap().pixel(3, 3), vec![0.0, 0.0, 0.0, 1.0, 1.0]);
}
