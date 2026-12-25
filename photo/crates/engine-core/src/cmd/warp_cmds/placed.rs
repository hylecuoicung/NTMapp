//! NTMapp: from upstream PRs #10341 and #29028 (issue #27072): how a warp made in document space is stored on a smart
//! object that is rotated, flipped, skewed or distorted, and read back for Warp mode, so that the placement is kept.

use photocraft_algo::transform::Homography;
use photocraft_doc::{Document, Layer, LayerContent, SmartObject};
use photocraft_geom::warp::{BezierMesh, Warp};

use super::{hom_apply, smart_warp_doc_space};

/// The stored warp of the smart object `layer` as Warp mode edits it: over an upright document box, sending each
/// document point where the picture shows it. Under an upright placement that is [`smart_warp_doc_space`]. Under a
/// rotated, flipped, skewed or distorted one that mesh lies along the turned object, and over its upright box it would
/// turn the picture a second time (#27072), so the warp is fitted over the placed contents' box instead: the reverse of
/// what a commit stores ([`placed_warp`]). An even grid of up to 5 x 5 patches comes back as it was left ([`even_grid`]);
/// any other as a finer grid that gives the same picture.
pub fn smart_warp_to_edit(doc: &Document, layer: &Layer) -> Option<Warp> {
    let shown = smart_warp_doc_space(layer)?;
    let LayerContent::Smart(sm) = &layer.content else { return None };
    let place = crate::smart_cmds::placement(sm);
    if keeps_upright(&place) {
        return Some(shown);
    }
    let w = sm.warp.as_ref()?;
    let read = || -> Option<Warp> {
        let inv = place.inverse()?;
        let c = crate::smart_cmds::source_box(doc, sm).unwrap_or(w.bounds);
        let b = hull(box_corners(c).map(|p| hom_apply(&place, p)));
        // Else whole pixels, as the box a first warp opens on.
        let solved = match warped_box(w.bounds, &place, &inv, b) {
            Ok(solved) => Some(solved),
            // Rendered only where it can tell: a box no commit stored, as after a later transform, isn't this one either.
            Err(NoBox::Untold) => opening_box(doc, sm, &inv),
            Err(NoBox::Unstored) => None,
        };
        let b = solved.unwrap_or([(b[0] + 1e-6).floor(), (b[1] + 1e-6).floor(), (b[2] - 1e-6).ceil(), (b[3] - 1e-6).ceil()]);
        if w.is_identity() {
            // A flat warp keeps its own lines, which nothing in the picture shows.
            let one = || vec![0.0, 1.0];
            let (us, vs) = w.mesh.as_ref().map_or_else(|| (one(), one()), |m| (m.us.clone(), m.vs.clone()));
            return Some(Warp::custom(BezierMesh::fit(&|s, v| [b[0] + s * (b[2] - b[0]), b[1] + v * (b[3] - b[1])], us, vs), b));
        }
        even_grid(w, &place, c, b).or_else(|| fit_through(w, &inv, &place, b, &Homography::IDENTITY))
    };
    Some(read().unwrap_or(shown))
}

/// The coarsest evenly split grid (up to 5 x 5 patches) over the document box `b` that puts the contents, the source
/// box `c` placed by `place`, where the stored warp `w` does, within [`EVEN_GRID_TOLERANCE`]. Only the contents count:
/// past them the stored warp says nothing about the grid it was made from, and the grid's corners lie there under a
/// rotated placement. `None` when no such grid does.
fn even_grid(w: &Warp, place: &Homography, c: [f64; 4], b: [f64; 4]) -> Option<Warp> {
    const SAMPLES: u32 = 32;
    let (bw, bh) = (b[2] - b[0], b[3] - b[1]);
    if !(bw > 0.0 && bh > 0.0) {
        return None;
    }
    let step = |i: u32| f64::from(i) / f64::from(SAMPLES);
    let sample = |p: [f64; 2]| {
        let (at, to) = (hom_apply(place, p), w.map(p[0], p[1]));
        ([(at[0] - b[0]) / bw, (at[1] - b[1]) / bh], hom_apply(place, [to.0, to.1]))
    };
    // Transparent corners of the contents lie past a box that opened on their pixels: no grid reaches them.
    let reached = |(at, _): &([f64; 2], [f64; 2])| at.iter().all(|v| (0.0..=1.0).contains(v));
    let samples: Vec<([f64; 2], [f64; 2])> = (0..=SAMPLES)
        .flat_map(|j| (0..=SAMPLES).map(move |i| [c[0] + step(i) * (c[2] - c[0]), c[1] + step(j) * (c[3] - c[1])]))
        .map(sample)
        .filter(reached)
        .collect();
    // A narrow patch of the stored warp can fall between those points, so a grid is also checked inside each patch.
    let own: Vec<([f64; 2], [f64; 2])> = w.mesh.as_ref().map_or_else(Vec::new, |m| {
        let (s, across, down) = (w.bounds, patch_quarters(&m.us), patch_quarters(&m.vs));
        down.iter()
            .flat_map(|&v| across.iter().map(move |&u| [s[0] + u * (s[2] - s[0]), s[1] + v * (s[3] - s[1])]))
            .filter(|p| p[0] >= c[0] && p[0] <= c[2] && p[1] >= c[1] && p[1] <= c[3])
            .map(sample)
            .filter(reached)
            .collect()
    });
    let mut grids: Vec<(usize, usize)> = (1..=5).flat_map(|rows| (1..=5).map(move |cols| (cols, rows))).collect();
    grids.sort_by_key(|&(cols, rows)| (cols * rows, cols.abs_diff(rows)));
    for (cols, rows) in grids {
        let Some(mesh) = BezierMesh::identity(b, cols, rows).fitted_to(&samples) else { continue };
        let near = |&(at, to): &([f64; 2], [f64; 2])| {
            let got = mesh.eval(at[0], at[1]);
            (got[0] - to[0]).hypot(got[1] - to[1]) <= EVEN_GRID_TOLERANCE
        };
        if samples.iter().chain(&own).all(near) {
            return Some(Warp::custom(mesh, b));
        }
    }
    None
}

/// Points inside each patch between the knots `k`: at its quarters.
fn patch_quarters(k: &[f64]) -> Vec<f64> {
    k.windows(2).flat_map(|c| [0.25, 0.5, 0.75].map(|q| c[0] + q * (c[1] - c[0]))).collect()
}

/// Why [`warped_box`] gives no box.
#[derive(Debug, PartialEq)]
enum NoBox {
    /// The lines don't tell which: under a rotation by exactly 45 degrees different boxes have the same stored box.
    Untold,
    /// No upright box was stored as this one, as after a later transform of the object.
    Unstored,
}

/// The document box whose image in source space a commit stored as the warp's box `sb`; `near` is a
/// box about there. Each side of `sb` goes through one corner of that image, so in the document each corner of the box
/// lies on a side of `sb` placed by `place` (inverse `inv`): four lines for four sides. The corners are those of the
/// image of `near`. Under a perspective a smaller box can have others: when `near`'s give no box that was stored as
/// `sb`, the first of all choices, counted up from the top side's corner 0, that does is taken.
fn warped_box(sb: [f64; 4], place: &Homography, inv: &Homography, near: [f64; 4]) -> std::result::Result<[f64; 4], NoBox> {
    let image = box_corners(near).map(|p| hom_apply(inv, p));
    // Top, right, bottom, left: the coordinate of the image it bounds, and whether from above.
    let corners = [(1, false), (0, true), (1, true), (0, false)].map(|(axis, most)| {
        let sign = if most { -1.0 } else { 1.0 };
        (0..4).min_by(|&i, &j| (sign * image[i][axis]).total_cmp(&(sign * image[j][axis]))).unwrap_or(0)
    });
    match box_through(corners, sb, place, inv) {
        Err(NoBox::Unstored) => {
            let mut choices = (0..256usize).map(|n| [n >> 6, (n >> 4) & 3, (n >> 2) & 3, n & 3]);
            choices.find_map(|c| box_through(c, sb, place, inv).ok()).ok_or(NoBox::Unstored)
        }
        told => told,
    }
}

/// [`warped_box`] when the top, right, bottom and left side of `sb` go through these `corners` of the box's image.
fn box_through(corners: [usize; 4], sb: [f64; 4], place: &Homography, inv: &Homography) -> std::result::Result<[f64; 4], NoBox> {
    let sides = box_corners(sb).map(|p| hom_apply(place, p));
    let mut rows = [[0.0f64; 5]; 4];
    for (k, corner) in corners.into_iter().enumerate() {
        let (p, q) = (sides[k], sides[(k + 1) % 4]);
        let len = (q[0] - p[0]).hypot(q[1] - p[1]);
        let normal = [(q[1] - p[1]) / len, (p[0] - q[0]) / len];
        // Corner 0 is (x0, y0), then clockwise.
        let (x, y) = ([0, 2, 2, 0][corner], [1, 1, 3, 3][corner]);
        rows[k][x] = normal[0];
        rows[k][y] = normal[1];
        rows[k][4] = normal[0] * p[0] + normal[1] * p[1];
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|&i, &j| rows[i][col].abs().total_cmp(&rows[j][col].abs())).ok_or(NoBox::Untold)?;
        rows.swap(col, pivot);
        let lead = rows[col];
        if lead[col].is_nan() || lead[col].abs() < 1e-6 {
            return Err(NoBox::Untold);
        }
        for (_, row) in rows.iter_mut().enumerate().filter(|(i, _)| *i != col) {
            let f = row[col] / lead[col];
            for (v, l) in row.iter_mut().zip(lead) {
                *v -= f * l;
            }
        }
    }
    // Boxes are mostly on whole pixels: take the rounding noise off those, and leave a fractional box as it is.
    let b: [f64; 4] = std::array::from_fn(|i| {
        let side = rows[i][4] / rows[i][i];
        if (side - side.round()).abs() <= box_noise(side) { side.round() } else { side }
    });
    (b[2] > b[0] && b[3] > b[1] && is_stored_as(b, inv, sb)).then_some(b).ok_or(NoBox::Unstored)
}

/// The box of the placed picture without its warp, which a first warp opens on, when a commit on it stored the warp of
/// `sm`. It tells which box it was where [`warped_box`] can't. Warp mode opens a smart object on its pixels without
/// the smart filters, which can spread them (a blur), so the box is theirs: the render stops below the filters, which
/// also keeps it to the placed stage (no filter is run).
fn opening_box(doc: &Document, sm: &SmartObject, inv: &Homography) -> Option<[f64; 4]> {
    let mut flat = sm.clone();
    let sb = flat.warp.take()?.bounds;
    let r = crate::smart_cmds::render_below_filter(doc, &flat, 0).ok()??.content_bounds();
    let b = [r.x0, r.y0, r.x1, r.y1].map(f64::from);
    (!r.is_empty() && is_stored_as(b, inv, sb)).then_some(b)
}

/// Whether a commit on the document box `b` stores the source box `sb`, under a placement with the inverse `inv`.
fn is_stored_as(b: [f64; 4], inv: &Homography, sb: [f64; 4]) -> bool {
    let stored = hull(box_corners(b).map(|p| hom_apply(inv, p)));
    let tol = box_noise(sb.iter().fold(0.0f64, |a, v| a.max(v.abs())));
    stored.iter().zip(sb).all(|(s, t)| (s - t).abs() <= tol)
}

/// The rounding noise of a box side at `v`. Capped, so that far from the origin a fraction of a pixel stays one.
fn box_noise(v: f64) -> f64 {
    (1e-6 * (1.0 + v.abs())).min(1e-3)
}

pub(super) fn box_corners(b: [f64; 4]) -> [[f64; 2]; 4] {
    [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]
}

pub(super) fn hull(points: [[f64; 2]; 4]) -> [f64; 4] {
    points.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

/// Whether the placement `h` only scales and moves, without a flip: an upright box then stays one, corner for corner.
fn keeps_upright(h: &Homography) -> bool {
    let m = h.0;
    let small = |v: f64| v.abs() <= 1e-9 * (m[0].abs() + m[4].abs());
    m[8] != 0.0 && small(m[1]) && small(m[3]) && m[6] == 0.0 && m[7] == 0.0 && m[0] / m[8] > 0.0 && m[4] / m[8] > 0.0
}

/// Whether Warp mode shows `layer`'s stored warp as a fit ([`smart_warp_to_edit`]), under a placement that isn't upright.
/// Stored again untouched, that would replace the warp with a fit of its fit, so the interface applies nothing then.
pub fn is_fitted_for_editing(layer: &Layer) -> bool {
    let LayerContent::Smart(sm) = &layer.content else { return false };
    sm.warp.is_some() && !keeps_upright(&crate::smart_cmds::placement(sm))
}

/// The stored warp of a smart object whose placement `place` (inverse `inv`) is rotated or
/// distorted: a mesh over the source box `sb` that sends each source point where the document
/// warp `w` sends the point it is placed at, expressed back in source space. Storing the mesh over
/// the bounding box of the skewed warp box instead would cancel the placement (#10325).
pub(super) fn placed_warp(w: &Warp, place: &Homography, inv: &Homography, sb: [f64; 4]) -> Option<Warp> {
    fit_through(w, place, inv, sb, place)
}

/// The mesh over the box `sb` that sends each of its points `x` to `inv(w(place(x)))`, with `inv` the inverse of
/// `place`: `w` seen from the other side of `place`. `doc` takes the mesh's output to the document, where its error is
/// measured.
fn fit_through(w: &Warp, place: &Homography, inv: &Homography, sb: [f64; 4], doc: &Homography) -> Option<Warp> {
    let (m, b) = (w.to_mesh(1, 1), w.bounds);
    let (bw, bh) = (b[2] - b[0], b[3] - b[1]);
    if !(bw > 0.0 && bh > 0.0 && sb[2] > sb[0] && sb[3] > sb[1]) {
        return None;
    }
    let at = |u: f64, v: f64| hom_apply(place, [sb[0] + u * (sb[2] - sb[0]), sb[1] + v * (sb[3] - sb[1])]);
    let f = |u: f64, v: f64| {
        let p = at(u, v);
        hom_apply(inv, eval_extended(&m, (p[0] - b[0]) / bw, (p[1] - b[1]) / bh))
    };
    // A narrow patch of the warp can fall between the points of an even grid, so the error is
    // also measured at points inside each of the warp's own patches.
    let (across, down) = (patch_quarters(&m.us), patch_quarters(&m.vs));
    let own: Vec<(f64, f64)> = down
        .iter()
        .flat_map(|&t| across.iter().map(move |&s| hom_apply(inv, [b[0] + s * bw, b[1] + t * bh])))
        .map(|p| ((p[0] - sb[0]) / (sb[2] - sb[0]), (p[1] - sb[1]) / (sb[3] - sb[1])))
        .collect();
    // The distance, in document pixels, between where the fitted `mesh` and the document warp put
    // the points that land inside the warp box (the contents): the worst of it, and the worst in
    // each patch column and patch row.
    let error = |mesh: &BezierMesh| {
        let k = (4 * (mesh.us.len().max(mesh.vs.len()) - 1) + 1).clamp(65, 257);
        let cell = |knots: &[f64], x: f64| knots[1..knots.len() - 1].partition_point(|&q| q < x);
        let (mut worst, mut cols, mut rows) = (0.0f64, vec![0.0f64; mesh.us.len() - 1], vec![0.0f64; mesh.vs.len() - 1]);
        let grid = (0..k).flat_map(|j| (0..k).map(move |i| (i as f64 / (k - 1) as f64, j as f64 / (k - 1) as f64)));
        for (u, v) in grid.chain(own.iter().copied()) {
            let p = at(u, v);
            let (s, t) = ((p[0] - b[0]) / bw, (p[1] - b[1]) / bh);
            if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&t) {
                continue;
            }
            let (want, got) = (hom_apply(doc, f(u, v)), hom_apply(doc, mesh.eval(u, v)));
            let d = (want[0] - got[0]).hypot(want[1] - got[1]);
            let d = if d.is_nan() { f64::INFINITY } else { d };
            worst = worst.max(d);
            let (ci, ri) = (cell(&mesh.us, u), cell(&mesh.vs, v));
            cols[ci] = cols[ci].max(d);
            rows[ri] = rows[ri].max(d);
        }
        (worst, cols, rows)
    };
    let mut best: Option<(f64, BezierMesh)> = None;
    fn consider(best: &mut Option<(f64, BezierMesh)>, mesh: BezierMesh, e: f64) {
        if best.as_ref().is_none_or(|(be, _)| e < *be) {
            *best = Some((e, mesh));
        }
    }
    // The knots on the warp's own seams first, where the placement keeps the axes (then the fit
    // is exact).
    if let Some((us, vs)) = seam_knots(&m, inv, b, sb) {
        let mesh = BezierMesh::fit(&f, us, vs);
        if mesh.is_valid() {
            let e = error(&mesh).0;
            consider(&mut best, mesh, e);
        }
    }
    // Then patches, from as many as the warp's own mesh (at least 4) up to 64, until the fit is
    // within `PLACED_FIT_TOLERANCE`; the best fit is kept if none gets there. A seam of the
    // warp that crosses the patches at an angle (a rotated placement) puts the error in the
    // patches it crosses, so the knots go where the error is, as well as spread evenly.
    let n0 = m.us.len().max(m.vs.len()).saturating_sub(1).clamp(4, 64);
    let mut n = n0;
    while best.as_ref().is_none_or(|(e, _)| *e > PLACED_FIT_TOLERANCE) {
        let knots: Vec<f64> = (0..=n).map(|i| i as f64 / n as f64).collect();
        let mesh = BezierMesh::fit(&f, knots.clone(), knots);
        if mesh.is_valid() {
            let e = error(&mesh).0;
            consider(&mut best, mesh, e);
        }
        if n >= 64 {
            break;
        }
        n = (n * 2).min(64);
    }
    if best.as_ref().is_none_or(|(e, _)| *e > PLACED_FIT_TOLERANCE) {
        let knots: Vec<f64> = (0..=n0).map(|i| i as f64 / n0 as f64).collect();
        let (mut us, mut vs) = (knots.clone(), knots);
        // Each round splits the patch columns and rows with the most error; at most 32 rounds.
        for _ in 0..32 {
            let mesh = BezierMesh::fit(&f, us.clone(), vs.clone());
            if !mesh.is_valid() {
                break;
            }
            let (e, cols, rows) = error(&mesh);
            consider(&mut best, mesh, e);
            if e <= PLACED_FIT_TOLERANCE {
                break;
            }
            let grown = split_worst(&mut us, &cols) | split_worst(&mut vs, &rows);
            if !grown {
                break;
            }
        }
    }
    best.map(|(_, mesh)| Warp::custom(mesh, sb))
}

/// Splits in the middle the cells of `knots` whose error in `errs` is within half of the worst
/// (the worst first), while there is room for 64 cells. Whether any was split.
fn split_worst(knots: &mut Vec<f64>, errs: &[f64]) -> bool {
    let worst = errs.iter().copied().fold(0.0f64, f64::max);
    let mut order: Vec<usize> = (0..errs.len()).filter(|&i| errs[i] > 0.5 * worst && errs[i] > PLACED_FIT_TOLERANCE).collect();
    order.sort_by(|&a, &b| errs[b].total_cmp(&errs[a]));
    order.truncate(64usize.saturating_sub(errs.len()));
    order.sort_unstable_by(|a, b| b.cmp(a));
    for &i in &order {
        let mid = 0.5 * (knots[i] + knots[i + 1]);
        knots.insert(i + 1, mid);
    }
    !order.is_empty()
}

/// How far, in document pixels, [`placed_warp`]'s fit may stray from the document warp inside the
/// contents before it takes more patches.
const PLACED_FIT_TOLERANCE: f64 = 0.25;

/// How far, in document pixels, the grid [`even_grid`] reads back may stray from the stored warp, itself a fit within
/// [`PLACED_FIT_TOLERANCE`] of the grid it was made from, or a little worse under a strong perspective.
const EVEN_GRID_TOLERANCE: f64 = 4.0 * PLACED_FIT_TOLERANCE;

/// The knots, over the source box `sb`, that put the patch seams of the warp mesh `m` (over the
/// document box `b`) on the fit's patch edges, for a placement `inv` (its inverse) that keeps the
/// axes: scales, flips and moves, or turns by a multiple of 90 degrees. The warp then is bicubic
/// on each patch, and the fit exact. `None` for any other placement.
fn seam_knots(m: &BezierMesh, inv: &Homography, b: [f64; 4], sb: [f64; 4]) -> Option<(Vec<f64>, Vec<f64>)> {
    let h = inv.0;
    let (sw, sh) = (sb[2] - sb[0], sb[3] - sb[1]);
    let small = |a: f64, c: f64, d: f64| a.abs() <= 1e-9 * (c.abs() + d.abs());
    if !(sw > 0.0 && sh > 0.0) || h[8] == 0.0 || h[6] != 0.0 || h[7] != 0.0 {
        return None;
    }
    let straight = small(h[1], h[0], h[4]) && small(h[3], h[0], h[4]);
    let swapped = small(h[0], h[1], h[3]) && small(h[4], h[1], h[3]);
    // A seam of the warp at normalised `s` across / `t` down, as the source coordinate it lands on.
    let seam_x = |s: f64, axis: usize| hom_apply(inv, [b[0] + s * (b[2] - b[0]), b[1]])[axis];
    let seam_y = |t: f64, axis: usize| hom_apply(inv, [b[0], b[1] + t * (b[3] - b[1])])[axis];
    let (us, vs): (Vec<f64>, Vec<f64>) = if straight {
        (m.us.iter().map(|&s| (seam_x(s, 0) - sb[0]) / sw).collect(), m.vs.iter().map(|&t| (seam_y(t, 1) - sb[1]) / sh).collect())
    } else if swapped {
        (m.vs.iter().map(|&t| (seam_y(t, 0) - sb[0]) / sw).collect(), m.us.iter().map(|&s| (seam_x(s, 1) - sb[1]) / sh).collect())
    } else {
        return None;
    };
    Some((tidy_knots(us)?, tidy_knots(vs)?))
}

/// `k` sorted, without repeats, its ends at exactly 0 and 1 (`None` when they aren't about there,
/// or there are more than a mesh takes).
fn tidy_knots(mut k: Vec<f64>) -> Option<Vec<f64>> {
    if k.iter().any(|v| !v.is_finite()) {
        return None;
    }
    k.sort_by(f64::total_cmp);
    let mut out: Vec<f64> = Vec::with_capacity(k.len());
    for v in k {
        if out.last().is_none_or(|&l| v - l > 1e-9) {
            out.push(v);
        }
    }
    let (first, last) = (*out.first()?, *out.last()?);
    if out.len() < 2 || first.abs() > 1e-6 || (last - 1.0).abs() > 1e-6 {
        return None;
    }
    *out.first_mut()? = 0.0;
    *out.last_mut()? = 1.0;
    (out.len() <= 65 && out.windows(2).all(|w| w[1] > w[0])).then_some(out)
}

/// `m` at normalised `(s, t)` as [`BezierMesh::eval`], but past `0..=1` the edge patch's
/// polynomial goes on instead of clamping: [`placed_warp`]'s patches straddle the warp box's edge,
/// and a clamped map has a kink there that the fit would spread into the contents.
fn eval_extended(m: &BezierMesh, s: f64, t: f64) -> [f64; 2] {
    let local = |k: &[f64], s: f64| -> Option<(usize, f64)> {
        let last = k.len().checked_sub(2)?;
        let i = k.get(1..=last)?.partition_point(|&x| x < s);
        let (k0, k1) = (*k.get(i)?, *k.get(i + 1)?);
        if k1 > k0 { Some((i, (s - k0) / (k1 - k0))) } else { None }
    };
    let (Some((pi, a)), Some((pj, b))) = (local(&m.us, s), local(&m.vs, t)) else { return m.eval(s, t) };
    let bern = |a: f64| [(1.0 - a).powi(3), 3.0 * a * (1.0 - a).powi(2), 3.0 * a * a * (1.0 - a), a.powi(3)];
    let (ba, bb) = (bern(a), bern(b));
    let mut out = [0.0; 2];
    for (j, wb) in bb.iter().enumerate() {
        for (i, wa) in ba.iter().enumerate() {
            let p = m.point(3 * pi + i, 3 * pj + j);
            out[0] += wa * wb * p[0];
            out[1] += wa * wb * p[1];
        }
    }
    out
}

#[cfg(test)]
mod tests;
