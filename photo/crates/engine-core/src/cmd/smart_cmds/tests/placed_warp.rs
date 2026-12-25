//! NTMapp: from upstream #29028: a warp keeps the placement of a rotated, skewed, distorted or flipped smart object.

use super::*;

/// A 200 x 150 smart object on a 500 x 500 canvas, placed by `quad` (where its corners go).
fn placed_smart(quad: [[f64; 2]; 4]) -> (Session, u64) {
    placed_smart_of(quad, false)
}

/// [`placed_smart`] with a filled rectangle or, `cut`, an octagon, whose box has transparent corners.
fn placed_smart_of(quad: [[f64; 2]; 4], cut: bool) -> (Session, u64) {
    let mut s = crate::session();
    s.execute("file.new", json!({"width": 500, "height": 500})).unwrap();
    s.execute("layer.new.layer", json!({})).unwrap();
    s.edit("paint", |doc, active| {
        let surf = doc.layer_mut(active.unwrap()).unwrap().surface_mut().unwrap();
        surf.fill_rect(Rect::new(150, 150, 350, 300), &[0.0, 0.4, 0.8, 1.0]);
        surf.fill_rect(Rect::new(150, 150, 250, 225), &[0.9, 0.2, 0.1, 1.0]);
        for i in (0..50).filter(|_| cut) {
            for y in [150 + i, 299 - i] {
                surf.fill_rect(Rect::new(150, y, 200 - i, y + 1), &[0.0; 4]);
                surf.fill_rect(Rect::new(300 + i, y, 350, y + 1), &[0.0; 4]);
            }
        }
        Ok(())
    })
    .unwrap();
    let id = convert(&mut s);
    s.execute("edit.transform", json!({"layer": id, "rect": [150, 150, 350, 300], "quad": quad})).unwrap();
    (s, id)
}

/// The placements a warp has to keep (#27072): rotated, skewed, Distort, Perspective (a strong one too) and flipped.
fn warp_placements() -> Vec<(&'static str, [[f64; 2]; 4])> {
    let turned = |degrees: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [[-100.0, -75.0], [100.0, -75.0], [100.0, 75.0], [-100.0, 75.0]].map(|[x, y]| [250.0 + cos * x - sin * y, 225.0 + sin * x + cos * y])
    };
    vec![
        ("rotated", turned(20.0)),
        ("rotated by 45 degrees", turned(45.0)),
        ("skewed", [[190.0, 150.0], [390.0, 150.0], [350.0, 300.0], [150.0, 300.0]]),
        ("distorted", [[150.0, 150.0], [350.0, 180.0], [320.0, 340.0], [170.0, 290.0]]),
        ("perspective", [[180.0, 150.0], [320.0, 150.0], [350.0, 300.0], [150.0, 300.0]]),
        ("strong perspective", [[230.0, 150.0], [270.0, 150.0], [390.0, 300.0], [110.0, 300.0]]),
        ("flipped", [[350.0, 150.0], [150.0, 150.0], [150.0, 300.0], [350.0, 300.0]]),
    ]
}

/// The document warp Warp mode opens on: a plain grid over the upright box of the smart object's render.
fn opened_warp(s: &Session) -> photocraft_geom::warp::Warp {
    let r = active_smart(s).cache.unwrap().content_bounds();
    let b = [f64::from(r.x0), f64::from(r.y0), f64::from(r.x1), f64::from(r.y1)];
    photocraft_geom::warp::Warp::custom(photocraft_geom::warp::BezierMesh::identity(b, 1, 1), b)
}

fn commit_warp(s: &mut Session, id: u64, w: &photocraft_geom::warp::Warp) -> Value {
    s.execute("edit.transform.warp", json!({"layer": id, "rect": w.bounds, "warp": w})).unwrap()
}

fn edge_shift(a: Rect, b: Rect) -> i32 {
    [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].into_iter().map(i32::abs).max().unwrap_or(0)
}

/// A warp that moves one point of the grid by a pixel leaves a placed smart object where it was, and so does a
/// cylinder that bends nothing much: the placement is kept, not cancelled (#27072).
#[test]
fn a_tiny_warp_keeps_the_placement_of_a_smart_object() {
    for (name, quad) in warp_placements() {
        let (mut s, id) = placed_smart(quad);
        // Where the corners were put; the bounds of the picture itself also hold a faint fringe past slanted edges.
        let [x, y] = [0, 1].map(|axis| quad.map(|p| p[axis]));
        let ends = |v: [f64; 4]| [v.into_iter().fold(f64::MAX, f64::min), v.into_iter().fold(f64::MIN, f64::max)].map(|e| e.round() as i32);
        let ([x0, x1], [y0, y1]) = (ends(x), ends(y));
        let (before, bounds) = (flat(&s), Rect::new(x0, y0, x1, y1));
        let mut w = opened_warp(&s);
        w.mesh.as_mut().unwrap().points[5][0] += 1.0;
        commit_warp(&mut s, id, &w);
        let after = active_smart(&s).cache.unwrap().content_bounds();
        assert!(edge_shift(bounds, after) <= 1, "{name}: {bounds:?} became {after:?}");
        let diff = mean_diff(&before, &flat(&s));
        assert!(diff < 0.005, "{name}: the picture changed by {diff}");
        s.execute("edit.undo", json!({})).unwrap();

        let b = w.bounds;
        let cylinder = photocraft_geom::warp::Warp::cylinder(&[b[0], b[3], b[2], b[1], 0.0, 0.0, 0.01], b).unwrap();
        // What the cylinder does to the placed picture, as the preview shows it.
        let (mut shown, mut got) = ([f64::MAX, f64::MIN], [f64::MAX, f64::MIN]);
        commit_warp(&mut s, id, &cylinder);
        let sm = active_smart(&s);
        let (place, stored) = (placement(&sm), sm.warp.clone().unwrap());
        let c = crate::smart_cmds::source_box(&s.active().unwrap().doc, &sm).unwrap();
        for i in 0..=20 {
            for j in 0..=20 {
                let p = [c[0] + (c[2] - c[0]) * f64::from(i) / 20.0, c[1] + (c[3] - c[1]) * f64::from(j) / 20.0];
                let d = place.apply(p[0], p[1]);
                let want = cylinder.map(d.0, d.1);
                let q = stored.map(p[0], p[1]);
                let is = place.apply(q.0, q.1);
                assert!((want.0 - is.0).hypot(want.1 - is.1) < 1.0, "{name}: the cylinder sends {p:?} to {is:?}, the preview to {want:?}");
                shown = [shown[0].min(want.0), shown[1].max(want.0)];
                got = [got[0].min(is.0), got[1].max(is.0)];
            }
        }
        assert!((shown[0] - got[0]).abs() < 1.0 && (shown[1] - got[1]).abs() < 1.0, "{name}: {got:?} for {shown:?}");
    }
}

/// Warp opened again on a placed smart object shows the grid as it was left; and a tiny further edit moves the picture no more than that (#27072).
#[test]
fn a_warp_on_a_placed_smart_object_opens_again_as_it_was_left() {
    // Points of a 1 x 1 and of a 3 x 3 grid; of the finer one those over the contents, as the others move no pixel.
    // With transparent corners, the box Warp opens on is smaller than the placed box of the contents.
    let cases = warp_placements().into_iter().flat_map(|p| [(p, 1, [5usize, 10, 3], false), (p, 1, [5, 10, 3], true), (p, 3, [33, 46, 55], false)]);
    for ((name, quad), n, points, cut) in cases {
        let (mut s, id) = placed_smart_of(quad, cut);
        let mut left = opened_warp(&s);
        left.mesh = Some(photocraft_geom::warp::BezierMesh::identity(left.bounds, n, n));
        for (i, d) in points.into_iter().zip([[25.0, 10.0], [-15.0, 20.0], [12.0, -18.0]]) {
            let p = &mut left.mesh.as_mut().unwrap().points[i];
            *p = [p[0] + d[0], p[1] + d[1]];
        }
        commit_warp(&mut s, id, &left);
        let before = flat(&s);
        let reopen = |s: &Session| {
            let doc = &s.active().unwrap().doc;
            crate::warp_cmds::smart_warp_to_edit(doc, doc.layer(LayerId(id)).unwrap()).unwrap()
        };
        let shown = reopen(&s);
        let (a, b) = (left.mesh.as_ref().unwrap(), shown.mesh.as_ref().unwrap());
        assert_eq!((a.nx(), a.ny()), (b.nx(), b.ny()), "{name}: the grid has as many lines");
        let worst = a.points.iter().zip(&b.points).map(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1])).fold(0.0, f64::max);
        assert_eq!(left.bounds, shown.bounds, "{name}: over the box it was made on");
        // The points were moved by up to 27 px. Those past the contents of a strong perspective are the least certain.
        assert!(worst < 5.0, "{name}: a point of the grid is {worst} px off");

        let mut nudged = shown.clone();
        nudged.mesh.as_mut().unwrap().points[5][0] += 0.5;
        assert_eq!(commit_warp(&mut s, id, &nudged)["changed"], true, "{name}");
        let diff = mean_diff(&before, &flat(&s));
        assert!(diff < 0.01, "{name}: a second commit changed the picture by {diff}");
    }
}

/// Warp opened again on a flipped smart object still shows a change that lies in one narrow patch, and opens over a box
/// that isn't on whole pixels (#27072).
#[test]
fn a_narrow_patch_and_a_fractional_box_open_again_as_left() {
    let flipped = [[350.0, 150.0], [150.0, 150.0], [150.0, 300.0], [350.0, 300.0]];
    let (mut s, id) = placed_smart(flipped);
    let b = [149.25, 150.5, 350.75, 300.25];
    let knots = vec![0.0, 0.45, 0.46, 1.0];
    let flat_grid = |u: f64, v: f64| [b[0] + u * (b[2] - b[0]), b[1] + v * (b[3] - b[1])];
    let mut mesh = photocraft_geom::warp::BezierMesh::fit(&flat_grid, knots.clone(), knots);
    mesh.points[4 * 10 + 4][0] += 32.0;
    let left = photocraft_geom::warp::Warp::custom(mesh, b);
    commit_warp(&mut s, id, &left);
    let doc = &s.active().unwrap().doc;
    let shown = crate::warp_cmds::smart_warp_to_edit(doc, doc.layer(LayerId(id)).unwrap()).unwrap();
    assert!(shown.bounds.iter().zip(b).all(|(p, q)| (p - q).abs() < 1e-3), "{:?} for {b:?}", shown.bounds);
    let [x, y] = flat_grid(0.455, 0.455);
    let (want, got) = (left.map(x, y), shown.map(x, y));
    assert!(want.0 - x > 3.0, "the patch moves its middle");
    assert!((want.0 - got.0).hypot(want.1 - got.1) < 1.0, "{got:?} for {want:?}");
}

/// A smart filter that spreads the pixels (a blur) doesn't move the box a first warp opened on: Warp mode opens a smart
/// object on its pixels without the filters, so reopened over a turn by exactly 45 degrees, where the stored box doesn't
/// tell the box, it opens on that one (#27072).
#[test]
fn a_blurred_smart_object_turned_by_45_degrees_opens_again_over_the_box_of_its_unfiltered_pixels() {
    let (_, quad) = warp_placements().into_iter().find(|(name, _)| name.contains("45")).unwrap();
    let (mut s, id) = placed_smart_of(quad, true);
    s.execute("filter.blur.gaussianBlur", json!({"radius": 8})).unwrap();
    let sm = active_smart(&s);
    assert!(!sm.smart_filters.is_empty());
    let unfiltered = crate::smart_cmds::render_below_filter(&s.active().unwrap().doc, &sm, 0).unwrap().unwrap().content_bounds();
    assert_ne!(sm.cache.as_ref().unwrap().content_bounds(), unfiltered, "the blur spreads the pixels");
    let b = [unfiltered.x0, unfiltered.y0, unfiltered.x1, unfiltered.y1].map(f64::from);
    let mut left = photocraft_geom::warp::Warp::custom(photocraft_geom::warp::BezierMesh::identity(b, 1, 1), b);
    left.mesh.as_mut().unwrap().points[5][0] += 10.0;
    commit_warp(&mut s, id, &left);
    let doc = &s.active().unwrap().doc;
    let shown = crate::warp_cmds::smart_warp_to_edit(doc, doc.layer(LayerId(id)).unwrap()).unwrap();
    assert_eq!(shown.bounds, left.bounds);
}
