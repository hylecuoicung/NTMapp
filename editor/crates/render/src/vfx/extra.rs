//! NTMapp: the effects this fork adds that need more than one pixel at a time or another picture
//! (their definitions are in `filmcraft_project::effect`'s `extra` module; the per-pixel ones are
//! [`crate::gpufx`] ops).

use filmcraft_geom::{Affine, Vec2};
use filmcraft_project::{EffectInstance, TrackMethod};
use rayon::prelude::*;

use super::temporal::gray_of;
use super::{FxCtx, FxEnv, Image, chv, dec, enc, fv, luma};
use crate::flow::MotionField;
use crate::gpufx::within;
use crate::track::{Prepared, track_step};

/// Levels the histograms below sort encoded colour into.
const LEVELS: usize = 1024;

/// The level of an encoded value (NaN: 0).
fn level(v: f32) -> usize {
    ((v * (LEVELS - 1) as f32).round().max(0.0) as usize).min(LEVELS - 1)
}

/// Apply `e` if it is one of the effects implemented here; returns `false` for anything else.
pub(super) fn apply(img: &mut Image, e: &EffectInstance, cx: &FxCtx) -> bool {
    match e.effect.as_str() {
        "difference_matte" => difference_matte(img, e, cx),
        "dust_scratches" => {
            // at a reduced preview size the smallest speck is still a pixel
            let r = (within(fv(e, "radius", cx), 0.0, 100.0) * cx.px_scale).round().max(1.0);
            let r = (r as usize).min(img.w.max(img.h));
            dust_and_scratches(img, r, fv(e, "threshold", cx) / 255.0);
        }
        "equalize" => equalize(img, chv(e, "method") == 1, within(fv(e, "amount", cx) / 100.0, 0.0, 1.0)),
        "rolling_shutter_repair" => rolling_shutter(img, e, cx),
        _ => return false,
    }
    true
}

/// Difference Matte: keeps what differs from another video track's picture (an empty shot of the
/// same scene) and clears what is the same. The track is read where the layer lands in the frame, as
/// Track Matte Key does; both pictures are compared as they look, channel by channel.
fn difference_matte(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    let view = chv(e, "view");
    let Some(index) = (chv(e, "layer") as usize).checked_sub(1).filter(|_| view != 1) else { return };
    let Some((other, to_output)) = cx.env.and_then(|env| Some((env.track(index)?, env.layer_to_output()))) else { return };
    let mut other = under(img.w, img.h, &other, &to_output);
    let sigma = fv(e, "blur", cx) * cx.px_scale * 0.5;
    let blurred = (sigma > 0.3).then(|| {
        crate::effects::gaussian(&mut other, sigma, sigma, true);
        let mut own = img.clone();
        crate::effects::gaussian(&mut own, sigma, sigma, true);
        own
    });
    let (tol, soft) = (fv(e, "tolerance", cx) / 100.0, (fv(e, "softness", cx) / 100.0).max(1e-3));
    let own = blurred.as_ref().unwrap_or(img);
    let matte: Vec<f32> = own
        .px
        .par_chunks(4)
        .zip(other.px.par_chunks(4))
        .map(|(a, b)| {
            let (a, b) = (enc([a[0], a[1], a[2]]), enc([b[0], b[1], b[2]]));
            let d = (a[0] - b[0]).abs().max((a[1] - b[1]).abs()).max((a[2] - b[2]).abs());
            ((d - tol) / soft).clamp(0.0, 1.0)
        })
        .collect();
    img.px.par_chunks_mut(4).zip(&matte).for_each(|(p, k)| {
        if view == 2 {
            let [r, g, b] = dec([*k; 3]);
            p.copy_from_slice(&[r, g, b, 1.0]);
        } else {
            p.iter_mut().for_each(|v| *v *= k);
        }
    });
}

/// The part of `frame` (output pixels) under a `w`×`h` layer that `to_output` places in it.
fn under(w: usize, h: usize, frame: &Image, to_output: &Affine) -> Image {
    let mut out = Image::new(w, h);
    out.px.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let q = to_output.apply(Vec2::new(x as f64 + 0.5, y as f64 + 0.5));
            *p = frame.sample_bilinear_clamped(q.x as f32, q.y as f32);
        }
    });
    out
}

/// Dust & Scratches: a pixel that differs from the median of the square of radius `r` around it by
/// more than `threshold` (0..1, in the channel that differs most) is a speck and becomes that median.
///
/// The window slides along each row and only the columns entering and leaving it are counted, so the
/// cost grows with the radius, not with its square.
fn dust_and_scratches(img: &mut Image, r: usize, threshold: f32) {
    let (w, h) = (img.w, img.h);
    // each pixel's levels; None for a transparent pixel, which has no colour to count
    let codes: Vec<Option<[u16; 3]>> =
        img.px.par_chunks(4).map(|p| (p[3] > 1e-6).then(|| enc([p[0] / p[3], p[1] / p[3], p[2] / p[3]]).map(|v| level(v) as u16))).collect();
    img.px.par_chunks_mut(w * 4).enumerate().for_each_init(Window::new, |win, (y, row)| {
        win.clear();
        let rows = y.saturating_sub(r)..(y + r + 1).min(h);
        let codes = &codes;
        let column = |x: usize| rows.clone().filter_map(move |yy| codes.get(yy * w + x).copied().flatten());
        for x in 0..r.min(w) {
            column(x).for_each(|c| win.add(c));
        }
        for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if x + r < w {
                column(x + r).for_each(|c| win.add(c));
            }
            if x > r {
                column(x - r - 1).for_each(|c| win.remove(c));
            }
            let Some(own) = codes.get(y * w + x).copied().flatten() else { continue };
            let mid = win.median();
            let differs = own.iter().zip(&mid).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            if differs > 0 && f32::from(differs) / (LEVELS - 1) as f32 > threshold {
                let c = dec(mid.map(|v| f32::from(v) / (LEVELS - 1) as f32));
                *p = [c[0] * p[3], c[1] * p[3], c[2] * p[3], p[3]];
            }
        }
    });
}

/// How many pixels of a window have each level, per channel, and where the median stands.
struct Window {
    channels: [Channel; 3],
    pixels: u32,
}

struct Channel {
    count: Vec<u32>,
    /// The median of the last look, and how many pixels are below it.
    at: usize,
    below: u32,
}

impl Window {
    fn new() -> Self {
        Self { channels: [(); 3].map(|()| Channel { count: vec![0; LEVELS], at: 0, below: 0 }), pixels: 0 }
    }
    fn clear(&mut self) {
        self.pixels = 0;
        for c in &mut self.channels {
            c.count.fill(0);
            (c.at, c.below) = (0, 0);
        }
    }
    fn add(&mut self, px: [u16; 3]) {
        self.pixels += 1;
        for (c, v) in self.channels.iter_mut().zip(px) {
            let v = usize::from(v);
            c.count[v] += 1;
            c.below += u32::from(v < c.at);
        }
    }
    fn remove(&mut self, px: [u16; 3]) {
        self.pixels -= 1;
        for (c, v) in self.channels.iter_mut().zip(px) {
            let v = usize::from(v);
            c.count[v] -= 1;
            c.below -= u32::from(v < c.at);
        }
    }
    fn median(&mut self) -> [u16; 3] {
        let half = self.pixels / 2;
        let mut out = [0; 3];
        for (c, o) in self.channels.iter_mut().zip(&mut out) {
            while c.below > half {
                c.at -= 1;
                c.below -= c.count[c.at];
            }
            while c.at + 1 < LEVELS && c.below + c.count[c.at] <= half {
                c.below += c.count[c.at];
                c.at += 1;
            }
            *o = c.at as u16;
        }
        out
    }
}

/// Equalize: spreads the picture's tones so that each is about as common as any other (the textbook
/// histogram equalization), `amount` (0..1) of the way; per colour channel, or on the brightness
/// alone with the colour's proportions kept. Transparent pixels do not count.
fn equalize(img: &mut Image, brightness: bool, amount: f32) {
    if amount <= 0.0 {
        return;
    }
    let values = |p: &[f32]| {
        let c = enc([p[0] / p[3], p[1] / p[3], p[2] / p[3]]);
        if brightness { [luma(c); 3] } else { c }
    };
    // whole numbers, so the sum does not depend on the order the rows are added in
    let zero = || vec![[0u64; LEVELS]; 3];
    let counts = img
        .px
        .par_chunks(img.w * 4)
        .fold(zero, |mut n, row| {
            for p in row.as_chunks::<4>().0.iter().filter(|p| p[3] > 1e-6) {
                for (n, v) in n.iter_mut().zip(values(p)) {
                    n[level(v)] += (p[3] * 255.0).round() as u64;
                }
            }
            n
        })
        .reduce(zero, |mut a, b| {
            a.iter_mut().flatten().zip(b.iter().flatten()).for_each(|(a, b)| *a += b);
            a
        });
    let curves: Vec<Vec<f32>> = counts.iter().map(spread).collect();
    let curve = |k: usize, v: f32| {
        let at = v.clamp(0.0, 1.0) * (LEVELS - 1) as f32;
        let i = (at as usize).min(LEVELS - 2);
        let (a, b) = (curves[k][i], curves[k][i + 1]);
        v + (a + (b - a) * (at - i as f32) - v) * amount
    };
    img.map_rgb(|c, _, _| {
        let e = enc(c);
        if brightness {
            let l = luma(e);
            let (k, add) = crate::effects::lift_scale(l, curve(0, l));
            dec(e.map(|v| v * k + add))
        } else {
            dec([curve(0, e[0]), curve(1, e[1]), curve(2, e[2])])
        }
    });
}

/// Where each level moves to (0..1): the share of the picture that is darker or the same, from 0 for
/// the darkest level in it. A picture of a single level stays as it is.
fn spread(count: &[u64; LEVELS]) -> Vec<f32> {
    let total: u64 = count.iter().sum();
    let darkest = count.iter().copied().find(|n| *n > 0).unwrap_or(0);
    let mut sum = 0u64;
    count
        .iter()
        .enumerate()
        .map(|(i, n)| {
            sum += n;
            if total > darkest { (sum.saturating_sub(darkest) as f64 / (total - darkest) as f64) as f32 } else { i as f32 / (LEVELS - 1) as f32 }
        })
        .collect()
}

/// Widest picture the motion for [`rolling_shutter`] is measured on.
const MOTION_W: f32 = 640.0;

/// The motion of the picture, in pixels of the analysed size per frame: the mean of what the
/// neighbouring frames tell.
struct Motion(Vec<Neighbour>);

/// How the picture gets from the frame shown to a neighbour of it.
struct Neighbour {
    /// Where the picture as a whole (shift, turn and zoom) takes a position.
    whole: Affine,
    /// How far each pixel strays before that.
    own: Option<MotionField>,
    /// Its part of the mean, negative for the frame before so that all run with the film.
    share: f32,
}

impl Motion {
    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        self.0.iter().fold([0.0; 2], |sum, n| {
            let own = n.own.as_ref().map_or([0.0; 2], |f| f.at(x, y));
            let to = n.whole.apply(Vec2::new((x + own[0]) as f64, (y + own[1]) as f64));
            [sum[0] + (to.x - x as f64) as f32 * n.share, sum[1] + (to.y - y as f64) as f32 * n.share]
        })
    }
}

/// Rolling Shutter Repair: a sensor that is read line by line shows each line a little later than the
/// one before, so whatever moves leans, stretches or wobbles. The motion is measured on the clip's
/// frames before and after this one, and each line is moved back (or on) to where it was when the
/// middle line was read: motion per frame × the share of a frame between the two lines.
///
/// Rolling Shutter Rate is the share of a frame's duration the sensor takes to read all its lines.
fn rolling_shutter(img: &mut Image, e: &EffectInstance, cx: &FxCtx) {
    let Some(env) = cx.env else { return };
    let rate = within(fv(e, "rate", cx) / 100.0, 0.0, 1.0);
    if rate <= 0.0 {
        return;
    }
    let Some((motion, (aw, ah))) = measure_motion(env, chv(e, "method") == 1) else { return };
    // which way lines are read: along y or x, and from which end
    let (vertical, first) = match chv(e, "scan") {
        0 => (true, 1.0),
        1 => (true, -1.0),
        2 => (false, 1.0),
        _ => (false, -1.0f32),
    };
    let src = img.clone();
    let w = img.w;
    let (kx, ky) = (img.w as f32 / aw as f32, img.h as f32 / ah as f32);
    let lines = if vertical { ah } else { aw } as f32;
    img.px.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (ax, ay) = ((x as f32 + 0.5) / kx, (y as f32 + 0.5) / ky);
            let pos = if vertical { ay } else { ax };
            let share = first * rate * (pos / lines - 0.5);
            // What belongs here was read `late` frames after the middle line, by then moved on to
            // here + v × late. That is another line when it moves along the scan, so `late` is solved
            // for; twice, since v is taken where the pixel was read.
            let (mut v, mut late) = ([0.0; 2], 0.0);
            for _ in 0..2 {
                v = motion.at(ax + v[0] * late, ay + v[1] * late);
                let along = if vertical { v[1] } else { v[0] };
                late = share / (1.0 - first * rate * along / lines).max(0.25);
            }
            let (dx, dy) = (v[0] * late * kx, v[1] * late * ky);
            if dx.is_finite() && dy.is_finite() && (dx != 0.0 || dy != 0.0) {
                *p = src.sample_bilinear_clamped(x as f32 + 0.5 + dx, y as f32 + 0.5 + dy);
            }
        }
    });
}

/// The motion of the clip's picture around now, per frame of its media, with the size it was measured
/// at. None when nothing moves or no neighbouring frame tells.
fn measure_motion(env: &dyn FxEnv, per_pixel: bool) -> Option<(Motion, (usize, usize))> {
    let step = env.media_frame_step();
    if !step.is_finite() || step == 0.0 {
        return None;
    }
    let scale = (MOTION_W / env.source_size().0.max(1) as f32).min(1.0);
    let now = env.source_frame(0.0, scale)?;
    let size = (now.w, now.h);
    // Neighbours in the order they were filmed. A picture exactly like this one is no neighbour: a
    // still, or the clip's media ends here. Aimed a little into the frame, so that rounding a time
    // does not land on the frame before.
    let neighbour = |k: f64| {
        let f = env.source_frame((k + 0.01 * step.signum()) * step, scale)?;
        ((f.w, f.h) == size && f.px != now.px).then_some(f)
    };
    let (next, before) = (neighbour(1.0), neighbour(-1.0));
    let here = Prepared::new(gray_of(&now));
    let mut found: Vec<Neighbour> = [(next, 1.0), (before, -1.0)]
        .into_iter()
        .filter_map(|(f, share)| {
            let f = f?;
            let whole = whole_motion(&here, &f);
            if !per_pixel {
                return Some(Neighbour { whole: whole?, own: None, share });
            }
            // measured on top of the motion of the whole, which also carries what has no detail to
            // follow, such as a clear sky
            let whole = whole.unwrap_or(Affine::IDENTITY);
            Some(Neighbour { whole, own: Some(MotionField::between(&now, &under(size.0, size.1, &f, &whole))?), share })
        })
        .collect();
    let n = found.len() as f32;
    found.iter_mut().for_each(|f| f.share /= n);
    (!found.is_empty()).then_some((Motion(found), size))
}

/// Where the picture as a whole moves from `a` to `b`, in picture pixels. None after a cut, or when
/// things move every which way.
fn whole_motion(a: &Prepared, b: &Image) -> Option<Affine> {
    let (w, h, m) = (b.w as f64, b.h as f64, 8.0);
    let region = [Vec2::new(m, m), Vec2::new(w - m, m), Vec2::new(w - m, h - m), Vec2::new(m, h - m)];
    let s = track_step(a, &Prepared::new(gray_of(b)), &region, TrackMethod::PositionScaleRotation)?;
    // (the tracker counts from pixel centres)
    let centred = Affine::translate(0.5, 0.5).then_apply(&s.transform).then_apply(&Affine::translate(-0.5, -0.5));
    (s.inliers >= 8 && s.inliers * 2 >= s.tracked).then_some(centred)
}
