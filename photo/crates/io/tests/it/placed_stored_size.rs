//! NTMapp: placed layers whose record stores another size than their embedded file has in pixels, as
//! Photoshop files can (upstream #10553, #27064).

use std::sync::Arc;

use craft_psd::PsdFile;
use craft_psd::descriptor::Value;
use photocraft_color::{ColorMode, SampleType};
use photocraft_doc::{Document, Layer, LayerContent, SmartObject, SmartSource};
use photocraft_geom::warp::{BezierMesh, Warp, WarpStyle};
use photocraft_geom::{Affine, Size};
use photocraft_io::{blocks, export, import, smart_map};
use photocraft_raster::Surface;

/// The contents' size in pixels.
const W: f64 = 40.0;
const H: f64 = 20.0;
const BOX: [f64; 4] = [0.0, 0.0, W, H];

/// A picture with one smart object, its 40 × 20 px contents a layered document or a PNG.
fn placed(transform: Affine, warp: Option<Warp>, png: bool) -> Document {
    let mut source = Document::new("contents", Size::new(40, 20), ColorMode::Rgb, SampleType::U8);
    let mut pixels = Surface::new(source.pixel_format());
    pixels.fill_rect(source.bounds(), &[1.0, 0.0, 0.0, 1.0]);
    source.layers.push(Layer::new("red", LayerContent::Raster(pixels.clone())));
    let (file_name, bytes) = if png {
        ("photo.png", export(&source, "png", &Default::default()).unwrap().bytes)
    } else {
        ("contents.pcraft", photocraft_format::save_to_bytes(&source, &Default::default()).unwrap())
    };
    let mut sm = SmartObject::new(SmartSource::Embedded { file_name: file_name.into(), bytes: Arc::new(bytes) }, transform, Some(pixels));
    sm.warp = warp;
    let mut doc = Document::new("outer", Size::new(120, 80), ColorMode::Rgb, SampleType::U8);
    doc.layers.push(Layer::new("art", LayerContent::Smart(sm)));
    doc
}

fn smart(doc: &Document) -> &SmartObject {
    let LayerContent::Smart(sm) = &doc.layers[0].content else { panic!("not a smart object") };
    sm
}

/// The placed layer's `SoLd` record in a PSD of `doc`.
fn record(psd: &[u8]) -> Vec<u8> {
    PsdFile::from_bytes(psd).unwrap().layers()[0].block(b"SoLd").expect("a placed layer").data.clone()
}

fn save(doc: &Document) -> Vec<u8> {
    export(doc, "psd", &Default::default()).unwrap().bytes
}

/// Where the record puts the corners of the art, in document pixels.
fn corners(record: &[u8]) -> Vec<f64> {
    let d = smart_map::sold_descriptor(record).unwrap();
    let Some(Value::List(corners)) = d.get("Trnf") else { panic!("no corners") };
    corners.iter().map(|v| v.as_number().unwrap()).collect()
}

/// `w` counted in units of which `kx` × `ky` make a pixel.
fn counted(w: &Warp, [kx, ky]: [f64; 2]) -> Warp {
    let [x0, y0, x1, y1] = w.bounds;
    let bounds = [x0 * kx, y0 * ky, x1 * kx, y1 * ky];
    match w.values[..] {
        [left, bottom, right, top, a, b, c] => Warp::cylinder(&[left * kx, bottom * ky, right * kx, top * ky, a, b, c], bounds).unwrap(),
        _ => Warp { bounds, mesh: w.mesh.as_ref().map(|m| m.map_points(|[x, y]| [x * kx, y * ky])), ..w.clone() },
    }
}

/// A PSD of `doc` whose record stores `k` times the contents' pixel size, the art's corners kept.
fn stored_at(doc: &Document, k: [f64; 2]) -> Vec<u8> {
    let mut file = PsdFile::from_bytes(&save(doc)).unwrap();
    let block = file.layers_mut()[0].blocks.iter_mut().find(|b| &b.key == b"SoLd").unwrap();
    let old = smart_map::parse_sold(&block.data).unwrap();
    let warp = blocks::parse_placed_warp(b"SoLd", &block.data).map(|w| counted(&w, k));
    let [a, b, c, d, e, f] = old.transform.m;
    let spec = smart_map::PlacedSpec {
        idnt: &old.idnt,
        placed: &old.placed,
        transform: Affine { m: [a / k[0], b / k[0], c / k[1], d / k[1], e, f] },
        perspective: None,
        size: (W * k[0], H * k[1]),
        dpi: 72.0,
        warp: warp.as_ref(),
        filter_fx: None,
    };
    let before = corners(&block.data);
    block.data = smart_map::sold_bytes(None, &spec, &mut Vec::new());
    assert!(near(&corners(&block.data), &before), "the fixture keeps the corners");
    file.to_bytes().unwrap()
}

fn near(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
}

/// The same warp of the same box, up to rounding.
fn same_warp(a: &Option<Warp>, b: &Option<Warp>) -> bool {
    let numbers = |w: &Warp| {
        let mesh = w.mesh.iter().flat_map(|m| m.us.iter().chain(&m.vs).chain(m.points.iter().flatten()));
        w.bounds.iter().chain(&w.values).chain([&w.bend, &w.h_distort, &w.v_distort]).chain(mesh).copied().collect::<Vec<f64>>()
    };
    match (a, b) {
        (Some(a), Some(b)) => a.style == b.style && a.vertical == b.vertical && near(&numbers(a), &numbers(b)),
        (a, b) => a.is_none() && b.is_none(),
    }
}

fn warps() -> [(&'static str, Option<Warp>); 5] {
    let bent = |cols| {
        let mut mesh = BezierMesh::identity(BOX, cols, 1);
        mesh.points[1] = [12.0, -6.0];
        Some(Warp::custom(mesh, BOX))
    };
    [
        ("no warp", None),
        ("a preset", Some(Warp::preset(WarpStyle::Arc, 35.0, BOX))),
        ("a mesh", bent(1)),
        ("a split mesh", bent(2)),
        ("a cylinder", Warp::cylinder(&[2.0, 18.0, 38.0, 1.0, 0.25, 0.5, 0.5], BOX)),
    ]
}

/// Whatever size the record counts in, the art is placed by its own pixels, so a redraw from the
/// contents leaves it where the file shows it. The file's record is written back while nothing
/// changed, and one in the contents' pixels once the layer moved.
#[test]
fn a_record_in_another_size_places_the_same_art() {
    let placement = Affine { m: [1.5, 0.5, -0.25, 1.25, 30.0, 12.0] };
    for (name, warp) in warps() {
        let doc = placed(placement, warp.clone(), false);
        let another_shape = matches!(name, "no warp" | "a mesh" | "a split mesh").then_some([2.0, 0.5]);
        for k in [[2.0, 2.0], [0.25, 0.25]].into_iter().chain(another_shape) {
            let bytes = stored_at(&doc, k);
            let back = import("placed.psd", &bytes).unwrap().document;
            let sm = smart(&back);
            assert!(near(&sm.transform.m, &placement.m), "{name} at {k:?}: {:?}", sm.transform);
            assert!(same_warp(&sm.warp, &warp), "{name} at {k:?}: {:?}", sm.warp);
            assert_eq!(record(&save(&back)), record(&bytes), "{name} at {k:?}: an unedited layer keeps its record");
            // The same from the native file.
            let native = photocraft_format::load_from_bytes(&photocraft_format::save_to_bytes(&back, &Default::default()).unwrap()).unwrap();
            assert_eq!(record(&save(&native)), record(&bytes), "{name} at {k:?}: through the native file");

            let mut moved = back.clone();
            let LayerContent::Smart(sm) = &mut moved.layers[0].content else { unreachable!() };
            sm.transform = Affine::translate(7.0, 3.0).mul(&sm.transform);
            let saved = save(&moved);
            let written = record(&saved);
            let expected: Vec<f64> = corners(&record(&bytes)).chunks(2).flat_map(|p| [p[0] + 7.0, p[1] + 3.0]).collect();
            assert!(near(&corners(&written), &expected), "{name} at {k:?}: {:?}", corners(&written));
            assert_eq!(smart_map::stored_size(&smart_map::sold_descriptor(&written).unwrap()), Some((W, H)), "{name} at {k:?}");
            let again = import("moved.psd", &saved).unwrap().document;
            assert!(near(&smart(&again).transform.m, &smart(&moved).transform.m), "{name} at {k:?}");
            assert!(same_warp(&smart(&again).warp, &warp), "{name} at {k:?}: after the move");
        }
    }
}

/// Two sizes of different shapes can mean a photo turned by its orientation tag, and a preset warp
/// bends another shape differently: those records are taken as they are.
#[test]
fn a_record_that_may_mean_something_else_is_taken_as_it_is() {
    let placement = Affine { m: [1.5, 0.0, 0.0, 1.5, 30.0, 12.0] };
    let turned = stored_at(&placed(placement, None, true), [H / W, W / H]);
    let bent = stored_at(&placed(placement, Some(Warp::preset(WarpStyle::Arc, 35.0, BOX)), false), [2.0, 1.0]);
    for (name, bytes) in [("a turned photo", turned), ("a preset over another shape", bent)] {
        let back = import("placed.psd", &bytes).unwrap().document;
        assert_eq!(smart(&back).psd_raw.as_deref(), Some(&record(&bytes)), "{name}");
        assert_eq!(smart(&back).transform, blocks::parse_smart(b"SoLd", &record(&bytes)).1, "{name}");
    }
}
