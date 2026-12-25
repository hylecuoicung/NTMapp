use photocraft_algo::transform::Interp;
use photocraft_algo::warp::{Fold, warp_mesh_surface_with};
use photocraft_doc::Rect;
use photocraft_raster::{Interrupt, Surface};
use serde_json::json;

use super::super::tests::session;
use super::super::{rect_f, warp_bounds};
use super::*;

/// A patch of the warp narrower than the spacing of the fit's even grid (two splits close together)
/// is still followed under a rotated placement.
#[test]
fn placed_warp_follows_a_narrow_patch_of_the_warp() {
    let (sin, cos) = 30.0f64.to_radians().sin_cos();
    let place = Homography([cos, -sin, 500.0 - 500.0 * (cos - sin), sin, cos, 500.0 - 500.0 * (sin + cos), 0.0, 0.0, 1.0]);
    let inv = place.inverse().unwrap();
    let b = [0.0, 0.0, 1000.0, 1000.0];
    let sc = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]].map(|p| hom_apply(&inv, p));
    let sb = sc.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]);
    let knots = vec![0.0, 0.45, 0.47, 1.0];
    let mut mesh = BezierMesh::fit(&|u, v| [1000.0 * u, 1000.0 * v], knots.clone(), knots);
    // A control point inside the narrow middle patch.
    let inside = 4 * mesh.nx() + 4;
    mesh.points[inside][0] += 16.0;
    let w = Warp::custom(mesh, b);
    let stored = placed_warp(&w, &place, &inv, sb).unwrap();
    let src = hom_apply(&inv, [460.0, 460.0]);
    let at = stored.map(src[0], src[1]);
    let got = hom_apply(&place, [at.0, at.1]);
    let want = w.map(460.0, 460.0);
    let off = (want.0 - got[0]).hypot(want.1 - got[1]);
    assert!(off < 0.5, "off by {off} px");
}

/// The fit that keeps a rotated smart object's placement follows the document warp inside the
/// contents also on a layer of real size, where the warp's seams cross the fit's patches at an
/// angle (a cylinder's fold, the knots of a custom mesh): it takes more patches then, and puts
/// them where the error is.
#[test]
fn placed_warp_follows_the_document_warp_on_a_large_rotated_layer() {
    // The layer's side, the rotation, the error allowed (document pixels).
    for (side, degrees, allowed) in [(1000.0f64, 30.0f64, 1.0f64), (1000.0, 90.0, 1.0), (1000.0, 200.0, 1.0), (3000.0, 45.0, 4.0)] {
        {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let h = side / 2.0;
            let place = Homography([cos, -sin, 1.4 * side - h * (cos - sin), sin, cos, 1.4 * side - h * (sin + cos), 0.0, 0.0, 1.0]);
            let inv = place.inverse().unwrap();
            let corners = [[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]].map(|p| hom_apply(&place, p));
            let b = corners.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]);
            let sc = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]].map(|p| hom_apply(&inv, p));
            let sb = sc.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]);
            let cylinder = Warp::cylinder(&[b[0], b[3], b[2], b[1], 0.3, 0.3, 0.5], b).unwrap();
            // A custom mesh of 3x3 patches with an inner point dragged by 5% of the layer.
            let mut mesh = BezierMesh::identity(b, 3, 3);
            let size = (b[2] - b[0]).min(b[3] - b[1]);
            let knot = 3 * mesh.nx() + 3;
            mesh.points[knot][0] += 0.05 * size;
            mesh.points[knot][1] -= 0.05 * size;
            for w in [cylinder, Warp::custom(mesh, b)] {
                let stored = placed_warp(&w, &place, &inv, sb).unwrap();
                let mut worst = 0.0f64;
                for j in 0..=100 {
                    for i in 0..=100 {
                        let (x, y) = (i as f64 * side / 100.0, j as f64 * side / 100.0);
                        let p = hom_apply(&place, [x, y]);
                        let want = w.map(p[0], p[1]);
                        let at = stored.map(x, y);
                        let got = hom_apply(&place, [at.0, at.1]);
                        worst = worst.max((want.0 - got[0]).hypot(want.1 - got[1]));
                    }
                }
                assert!(worst < allowed, "{side} px at {degrees} degrees, {:?}: off by {worst} px", w.style);
            }
        }
    }
}

/// Committing a custom warp or a cylinder on a smart object that is upright, rotated by 30 or 90
/// degrees, flipped, sheared or in Perspective keeps the placement: the stored warp sends each
/// source point to the source point the document warp sends its placed position to, so the
/// rendered pixels land where the uncommitted warp showed them (#10325). The cylinder becomes a
/// 13x13 fitted mesh when the placement isn't upright; its error stays under a pixel. The
/// rendered smart object is compared with the uncommitted warp of its placed render as well.
#[test]
fn warp_keeps_the_placement_of_a_smart_object_under_any_transform() {
    for case in ["upright", "rotate 0", "rotate 30", "rotate 90", "flip", "shear", "perspective"] {
        let mut s = session(8);
        s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
        let (id, r, place0) = {
            let st = s.active().unwrap();
            let l = st.doc.layer(st.active_layer.unwrap()).unwrap();
            let LayerContent::Smart(sm) = &l.content else { panic!("smart") };
            (l.id, warp_bounds(&st.doc, l), crate::smart_cmds::placement(sm))
        };
        // The source box: where the untransformed layer's pixels come from.
        let [x0, y0, x1, y1] = rect_f(r);
        let inv0 = place0.inverse().unwrap();
        let sc = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|p| hom_apply(&inv0, p));
        let src_box = sc.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]);
        match case {
            "rotate 0" => {
                s.execute("edit.transform", json!({"rotate": 0})).unwrap();
            }
            "rotate 30" => {
                s.execute("edit.transform", json!({"rotate": 30})).unwrap();
            }
            "rotate 90" => {
                s.execute("edit.transform", json!({"rotate": 90})).unwrap();
            }
            "flip" => {
                s.execute("edit.transform.flipHorizontal", json!({})).unwrap();
            }
            "shear" => {
                let quad = [[x0, y0], [x1, y0 + 10.0], [x1, y1 + 10.0], [x0, y1]];
                s.execute("edit.transform", json!({"layer": id.0, "rect": [x0, y0, x1, y1], "quad": quad})).unwrap();
            }
            "perspective" => {
                let quad = [[x0 + 8.0, y0], [x1 - 8.0, y0], [x1, y1], [x0, y1]];
                s.execute("edit.transform", json!({"layer": id.0, "rect": [x0, y0, x1, y1], "quad": quad})).unwrap();
            }
            _ => {}
        }
        let layer = s.active().unwrap().doc.layer(id).unwrap().clone();
        let LayerContent::Smart(sm) = &layer.content else { panic!("smart") };
        let place = crate::smart_cmds::placement(sm);
        let inv = place.inverse().unwrap();
        // The transform really took, so the non-upright cases do exercise the non-upright path.
        if !matches!(case, "upright" | "rotate 0") {
            let changed = sc.iter().any(|&p| {
                let (a, b) = (hom_apply(&place0, p), hom_apply(&place, p));
                (a[0] - b[0]).abs() + (a[1] - b[1]).abs() > 0.5
            });
            assert!(changed, "{case}: the placement didn't change");
        }
        // The document warp box: the bounds of the placed layer.
        let pc = [[src_box[0], src_box[1]], [src_box[2], src_box[1]], [src_box[2], src_box[3]], [src_box[0], src_box[3]]].map(|p| hom_apply(&place, p));
        let bb = pc.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]);
        let rect = Rect::new(bb[0].floor() as i32, bb[1].floor() as i32, bb[2].ceil() as i32, bb[3].ceil() as i32);
        let b = rect_f(rect);
        let mesh = BezierMesh::fit(&|u, v| [b[0] + u * (b[2] - b[0]) + 8.0 * v * (1.0 - v), b[1] + v * (b[3] - b[1])], vec![0.0, 1.0], vec![0.0, 1.0]);
        let cylinder = Warp::cylinder(&[b[0], b[3], b[2], b[1], 0.3, 0.3, 0.5], b).unwrap();
        for w in [Warp::custom(mesh, b), cylinder] {
            s.execute("layer.smartObjects.warp", json!({"warp": w, "rect": [rect.x0, rect.y0, rect.x1, rect.y1]})).unwrap();
            let committed = s.active().unwrap().doc.layer(id).unwrap().clone();
            s.execute("edit.undo", json!({})).unwrap();
            let LayerContent::Smart(csm) = &committed.content else { panic!("smart") };
            let stored = csm.warp.as_ref().unwrap();
            for (u, v) in [(0.2, 0.2), (0.5, 0.5), (0.8, 0.3), (0.3, 0.9), (0.9, 0.9)] {
                let src = [src_box[0] + u * (src_box[2] - src_box[0]), src_box[1] + v * (src_box[3] - src_box[1])];
                let p = hom_apply(&place, src);
                let (wx, wy) = w.map(p[0], p[1]);
                let want = hom_apply(&inv, [wx, wy]);
                let got = stored.map(src[0], src[1]);
                assert!((got.0 - want[0]).abs() < 1.0 && (got.1 - want[1]).abs() < 1.0, "{case} {:?} ({u}, {v}): {got:?} vs {want:?}", w.style);
            }
            // The rendered pixels: the committed smart object covers what the uncommitted warp of
            // its placed render covered, up to the anti-aliased edge.
            let doc = &s.active().unwrap().doc;
            let placed = crate::smart_cmds::render(doc, sm).unwrap().unwrap();
            let shown = warp_mesh_surface_with(&placed, rect, &|x: f64, y: f64| w.map(x, y), Fold::IN_PLACE, Interp::Bicubic, &Interrupt::NONE).unwrap();
            let rendered = crate::smart_cmds::render(doc, csm).unwrap().unwrap();
            let area = shown.content_bounds().union(&rendered.content_bounds());
            let alpha = |surf: &Surface, x: i32, y: i32| surf.pixel(x, y).last().copied().unwrap_or(0.0);
            let (mut covered, mut moved) = (0usize, 0usize);
            for y in area.y0..area.y1 {
                for x in area.x0..area.x1 {
                    let (before, after) = (alpha(&shown, x, y), alpha(&rendered, x, y));
                    covered += usize::from(before > 0.5);
                    moved += usize::from((before - after).abs() > 0.5);
                }
            }
            assert!(covered > 0 && moved * 8 <= covered, "{case} {:?}: {moved} of {covered} pixels moved", w.style);
        }
    }
}

/// The box a warp was made on is read back with its fractions, also far from the origin (#27072).
#[test]
fn a_fractional_warp_box_far_from_the_origin_is_read_back() {
    let (sin, cos) = 20.0f64.to_radians().sin_cos();
    for at in [0.0, 1e6] {
        let place = Homography([cos, -sin, at, sin, cos, at, 0.0, 0.0, 1.0]);
        let inv = place.inverse().unwrap();
        let made = [at + 0.3, at + 10.0, at + 200.0, at + 150.4];
        let stored = hull(box_corners(made).map(|p| hom_apply(&inv, p)));
        let near = hull(box_corners(stored).map(|p| hom_apply(&place, p)));
        let got = warped_box(stored, &place, &inv, near).unwrap();
        assert!(got.iter().zip(made).all(|(g, m)| (g - m).abs() < 0.01), "{got:?} for {made:?}");
    }
}

/// Under a perspective the box of a picture with transparent corners, or the placed box on whole pixels, can touch the
/// stored box with other corners than the placed contents' box does; it is read back all the same (#27072).
#[test]
fn a_warp_box_that_touches_the_stored_box_with_other_corners_is_read_back() {
    let contents = [0.0, 0.0, 200.0, 150.0];
    for (quad, made) in [
        ([[301.0, 280.0], [182.0, 241.0], [125.0, 168.0], [371.0, 129.0]], [148.0, 148.0, 329.0, 266.0]),
        ([[335.0, 373.0], [105.0, 254.0], [210.0, 90.0], [335.0, 162.0]], [155.0, 108.0, 335.0, 345.0]),
        ([[335.0, 373.0], [105.0, 254.0], [210.0, 90.0], [335.0, 162.0]], [104.0, 90.0, 335.0, 373.0]),
    ] {
        let place = Homography::rect_to_quad(contents, quad).unwrap();
        let inv = place.inverse().unwrap();
        let stored = hull(box_corners(made).map(|p| hom_apply(&inv, p)));
        let got = warped_box(stored, &place, &inv, hull(quad));
        assert!(got.as_ref().is_ok_and(|b| b.iter().zip(made).all(|(g, m)| (g - m).abs() < 1e-3)), "{got:?} for {made:?}");
    }
}

/// Only a turn by 45 degrees leaves the box open, where Warp mode renders the object to find it; a box no commit
/// stored, as after a later transform, is told without that (#27072).
#[test]
fn a_box_no_commit_stored_is_told_from_one_the_lines_leave_open() {
    let boxed = |degrees: f64, stored: [f64; 4]| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let place = Homography([cos, -sin, 0.0, sin, cos, 0.0, 0.0, 0.0, 1.0]);
        let near = hull(box_corners(stored).map(|p| hom_apply(&place, p)));
        warped_box(stored, &place, &place.inverse().unwrap(), near)
    };
    assert_eq!(boxed(45.0, [0.0, 0.0, 100.0, 100.0]), Err(NoBox::Untold));
    // Far too long and thin for any upright box seen from 30 degrees.
    assert_eq!(boxed(30.0, [0.0, 0.0, 300.0, 10.0]), Err(NoBox::Unstored));
}
