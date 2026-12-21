//! NTMapp: Smooth Skin. Evens out skin while keeping its fine texture and the picture's edges.
//!
//! The picture is split into luma and two chroma planes, as Reduce Noise does. An edge-preserving
//! smoothing of each plane (the guided filter of [`crate::denoise`]) gives the even skin: it
//! flattens what varies little inside its window (blotches, the soft shadows of wrinkles) and
//! leaves what varies much (eyes, lips, the hairline). What it took out of the luma is then split
//! by a small Gaussian into the coarse unevenness and the fine texture (pores, small hairs):
//! Amount takes the unevenness out, Texture says how much of the fine part stays.
//!
//! Skin Only confines the change to skin tones, found by colour with Color Range's Skin Tones map
//! ([`crate::selection::skin_tones`]) and feathered. A grayscale picture has no colour to find
//! skin by, so there the whole picture is smoothed.

use photocraft_color::ColorMode;
use photocraft_geom::Rect;

use crate::Ctx;
use crate::denoise::guided_luma as guided;
use crate::fxutil::{MAXC, gauss_blur_n, gauss_box_radii, rgba, set_rgba, smoothstep, xy};
use crate::image::Image;

/// The dialog's values: Amount, Texture and Skin Range in percent, Radius in pixels.
pub(crate) struct Spec {
    pub amount: f32,
    pub radius: f32,
    pub texture: f32,
    pub skin_only: bool,
    pub skin_range: f32,
}

/// How much a plane may vary inside the window (as a variance, samples 0..1) and still count as
/// unevenness to flatten: about six levels in a hundred of luma, three of chroma. Lips against
/// skin and an iris against its white differ by far more, so they stay.
const LUMA_EPS: f32 = 0.06 * 0.06;
const CHROMA_EPS: f32 = 0.03 * 0.03;

/// The mask's feather is at most this wide, so eyes and brows inside a face stay outside it.
const MAX_FEATHER: f32 = 12.0;

/// The smoothing window's radius in whole pixels.
fn window(radius: f32) -> usize {
    if radius.is_finite() { radius.clamp(1.0, 100.0).round() as usize } else { 1 }
}

/// The Gaussian that separates fine texture from coarse unevenness: a sixth of the window, never
/// under a pixel (there is no finer texture to keep) nor over three (pores are not larger).
fn texture_sigma(window: usize) -> f32 {
    (window as f32 / 6.0).clamp(0.8, 3.0)
}

/// The feather of the skin mask: half the window.
fn feather_sigma(window: usize) -> f32 {
    (window as f32 / 2.0).clamp(2.0, MAX_FEATHER)
}

/// How far the three box passes of [`gauss_blur_n`] reach.
fn gauss_reach(sigma: f32) -> usize {
    gauss_box_radii(sigma).iter().sum()
}

/// Pixels read beyond an output tile: the guided filter's two box passes and the texture split
/// after them, or the mask's feather, whichever reaches further.
pub(crate) fn reach(radius: f32) -> f32 {
    let w = window(radius);
    (2 * w + gauss_reach(texture_sigma(w))).max(gauss_reach(feather_sigma(w))) as f32
}

/// A percentage as a fraction; anything that is not a number counts as zero.
fn fraction(percent: f32) -> f32 {
    if percent.is_finite() { percent.clamp(0.0, 100.0) / 100.0 } else { 0.0 }
}

#[derive(Clone, Copy, PartialEq)]
enum Model {
    Gray,
    Rgb,
    Lab,
    ViaRgb,
}

pub(crate) fn smooth(src: &Image, out: Rect, ctx: &Ctx, spec: &Spec) -> Vec<f32> {
    let n = src.ch;
    let win = src.rect;
    let (ww, wh) = (win.width() as usize, win.height() as usize);
    let len = ww * wh;
    let amount = fraction(spec.amount);
    // One sample that is not a number would spread through the box sums to the whole window.
    if amount <= 0.0 || len == 0 || n == 0 || !src.data.iter().all(|v| v.is_finite()) {
        return src.crop(out);
    }
    let model = match ctx.mode {
        ColorMode::Grayscale | ColorMode::Bitmap | ColorMode::Duotone => Model::Gray,
        ColorMode::Rgb => Model::Rgb,
        ColorMode::Lab => Model::Lab,
        _ => Model::ViaRgb,
    };
    let coloured = model != Model::Gray;
    let masked = spec.skin_only && coloured;
    let mut yv = vec![0.0f32; len];
    let mut c1 = vec![0.0f32; if coloured { len } else { 0 }];
    let mut c2 = vec![0.0f32; if coloured { len } else { 0 }];
    let mut colours: Vec<[f32; 4]> = Vec::with_capacity(if masked { len } else { 0 });
    let mut px = [0.0f32; MAXC];
    for (i, luma) in yv.iter_mut().enumerate() {
        let (x, y) = (win.x0 + (i % ww) as i32, win.y0 + (i / ww) as i32);
        for (c, v) in px.iter_mut().enumerate().take(n) {
            *v = src.get(x, y, c);
        }
        let alpha = if ctx.alpha { px[n - 1] } else { 1.0 };
        match model {
            Model::Gray => *luma = px[0],
            Model::Lab => {
                *luma = px[0];
                c1[i] = px[1];
                c2[i] = px[2];
                if masked {
                    colours.push(rgba(ctx, &px[..n]));
                }
            }
            Model::Rgb | Model::ViaRgb => {
                let c = if model == Model::Rgb { [px[0], px[1], px[2], alpha] } else { rgba(ctx, &px[..n]) };
                let l = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
                *luma = l;
                c1[i] = c[2] - l;
                c2[i] = c[0] - l;
                if masked {
                    colours.push(c);
                }
            }
        }
    }
    let w = window(spec.radius);
    // Luma: what the smoothing took out, and the coarse part of it.
    let even = guided(&yv, ww, wh, w, LUMA_EPS);
    let removed: Vec<f32> = yv.iter().zip(&even).map(|(v, e)| v - e).collect();
    let mut coarse = removed.clone();
    gauss_blur_n(&mut coarse, ww, wh, 1, texture_sigma(w));
    let drop_fine = 1.0 - fraction(spec.texture);
    // Chroma: the same smoothing, each plane its own guide, so a colour edge (lips) stays put.
    let (even1, even2) = if coloured { (guided(&c1, ww, wh, w, CHROMA_EPS), guided(&c2, ww, wh, w, CHROMA_EPS)) } else { (Vec::new(), Vec::new()) };
    let mask = masked.then(|| {
        let mut mask = crate::selection::skin_tones(&colours, fraction(spec.skin_range) * 200.0);
        gauss_blur_n(&mut mask, ww, wh, 1, feather_sigma(w));
        // Specks of skin colour drop out, holes in skin (a highlight, a mole) close.
        mask.iter_mut().for_each(|v| *v = smoothstep(0.3, 0.7, *v));
        mask
    });
    let mut res = src.crop(out);
    for (i, p) in res.chunks_exact_mut(n).enumerate() {
        let (x, y) = xy(out, i);
        let k = ((y - win.y0) as usize) * ww + (x - win.x0) as usize;
        let strength = amount * mask.as_ref().map_or(1.0, |m| m[k]);
        if strength <= 0.0 || (ctx.alpha && p[n - 1] <= 0.0) {
            continue;
        }
        let dl = -strength * (coarse[k] + drop_fine * (removed[k] - coarse[k]));
        let (d1, d2) = if coloured { (strength * (even1[k] - c1[k]), strength * (even2[k] - c2[k])) } else { (0.0, 0.0) };
        // The planes are linear in the colour, so the change is added to the pixel: a pixel that
        // does not change keeps its samples to the bit.
        let (dr, db) = (d2 + dl, d1 + dl);
        let dg = (dl - 0.299 * dr - 0.114 * db) / 0.587;
        match model {
            Model::Gray => p[0] += dl,
            Model::Lab => {
                p[0] += dl;
                p[1] += d1;
                p[2] += d2;
            }
            Model::Rgb => {
                p[0] += dr;
                p[1] += dg;
                p[2] += db;
            }
            Model::ViaRgb => {
                let c = rgba(ctx, p);
                set_rgba(ctx, p, [c[0] + dr, c[1] + dg, c[2] + db, c[3]]);
            }
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKIN: [f32; 3] = [0.82, 0.60, 0.50];
    const BLUE: [f32; 3] = [0.20, 0.35, 0.75];

    fn ctx(rect: Rect) -> Ctx {
        Ctx { bounds: rect, mode: ColorMode::Rgb, alpha: true }
    }

    fn spec() -> Spec {
        Spec { amount: 100.0, radius: 8.0, texture: 50.0, skin_only: true, skin_range: 40.0 }
    }

    /// A repeatable value in -1..1 for a pixel.
    fn noise(x: i32, y: i32, seed: u32) -> f32 {
        let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 12;
        (h & 0xFFFF) as f32 / 32767.5 - 1.0
    }

    /// An RGBA picture whose colour at each pixel `paint` gives.
    fn picture(rect: Rect, paint: impl Fn(i32, i32) -> [f32; 3]) -> Image {
        let mut img = Image::new(rect, 4);
        for (i, p) in img.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = xy(rect, i);
            let c = paint(x, y);
            p.copy_from_slice(&[c[0], c[1], c[2], 1.0]);
        }
        img
    }

    /// Blotches a few pixels wide: one value per 4 × 4 block.
    fn blotchy(base: [f32; 3], depth: f32) -> impl Fn(i32, i32) -> [f32; 3] {
        move |x, y| base.map(|v| v + depth * noise(x.div_euclid(4), y.div_euclid(4), 1))
    }

    /// The spread of the red channel over `area` of a result covering `out`.
    fn spread(data: &[f32], out: Rect, area: Rect) -> f32 {
        let values: Vec<f32> =
            data.as_chunks::<4>().0.iter().enumerate().filter(|(i, _)| area.contains(xy(out, *i).0, xy(out, *i).1)).map(|(_, p)| p[0]).collect();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32).sqrt()
    }

    #[test]
    fn blotchy_skin_comes_out_more_even_and_other_colours_are_left_alone() {
        let rect = Rect::new(0, 0, 96, 96);
        let inner = Rect::new(24, 24, 72, 72);
        for (base, is_skin) in [(SKIN, true), (BLUE, false)] {
            let src = picture(rect, blotchy(base, 0.03));
            let before = src.crop(rect);
            let after = smooth(&src, rect, &ctx(rect), &spec());
            if is_skin {
                assert!(spread(&after, rect, inner) < 0.5 * spread(&before, rect, inner), "skin stays blotchy");
            } else {
                assert_eq!(after, before, "a colour that is not skin changed");
            }
        }
    }

    #[test]
    fn skin_only_off_smooths_every_colour() {
        let rect = Rect::new(0, 0, 96, 96);
        let inner = Rect::new(24, 24, 72, 72);
        let src = picture(rect, blotchy(BLUE, 0.03));
        let after = smooth(&src, rect, &ctx(rect), &Spec { skin_only: false, ..spec() });
        assert!(spread(&after, rect, inner) < 0.5 * spread(&src.crop(rect), rect, inner));
    }

    #[test]
    fn an_edge_inside_skin_keeps_its_contrast() {
        let rect = Rect::new(0, 0, 96, 64);
        // Skin with a much darker half: the step is far over what counts as unevenness.
        let src = picture(rect, |x, _| if x < 48 { SKIN } else { SKIN.map(|v| v * 0.45) });
        let after = smooth(&src, rect, &ctx(rect), &Spec { skin_only: false, ..spec() });
        let red = |x: i32| after[((32 * 96 + x) * 4) as usize];
        let (step_before, step_after) = (SKIN[0] - SKIN[0] * 0.45, red(47) - red(48));
        assert!(step_after > 0.85 * step_before, "the edge went soft: {step_after} of {step_before}");
    }

    #[test]
    fn texture_keeps_more_of_the_fine_detail() {
        let rect = Rect::new(0, 0, 96, 96);
        let inner = Rect::new(24, 24, 72, 72);
        // Pixel-sized grain, as pores are: all of it is fine texture.
        let src = picture(rect, |x, y| SKIN.map(|v| v + 0.02 * noise(x, y, 7)));
        let run = |texture: f32| spread(&smooth(&src, rect, &ctx(rect), &Spec { texture, ..spec() }), rect, inner);
        let (none, half, all) = (run(0.0), run(50.0), run(100.0));
        assert!(none < half && half < all, "{none} {half} {all}");
        assert!(all > 0.8 * spread(&src.crop(rect), rect, inner), "Texture 100 lost the grain");
    }

    #[test]
    fn amount_scales_the_change_and_zero_is_the_picture_itself() {
        let rect = Rect::new(0, 0, 64, 64);
        let src = picture(rect, blotchy(SKIN, 0.03));
        let before = src.crop(rect);
        let change = |amount: f32| -> f32 {
            let after = smooth(&src, rect, &ctx(rect), &Spec { amount, ..spec() });
            after.iter().zip(&before).map(|(a, b)| (a - b).abs()).sum()
        };
        assert_eq!(smooth(&src, rect, &ctx(rect), &Spec { amount: 0.0, ..spec() }), before);
        assert!(change(30.0) > 0.0 && change(30.0) < change(90.0));
    }

    #[test]
    fn a_tile_comes_out_the_same_whatever_window_it_is_cut_from() {
        let whole = Rect::new(0, 0, 160, 120);
        let paint = |x: i32, y: i32| if (x / 40 + y / 40) % 2 == 0 { blotchy(SKIN, 0.03)(x, y) } else { blotchy(BLUE, 0.03)(x, y) };
        let src = picture(whole, paint);
        let tile = Rect::new(64, 48, 96, 72);
        let from_whole = smooth(&src, tile, &ctx(whole), &spec());
        let halo = reach(spec().radius).ceil() as i32;
        let window = Rect::new(tile.x0 - halo, tile.y0 - halo, tile.x1 + halo, tile.y1 + halo);
        let part = picture(window, paint);
        let from_window = smooth(&part, tile, &ctx(whole), &spec());
        for (a, b) in from_whole.iter().zip(&from_window) {
            assert!((a - b).abs() < 1e-5, "{a} against {b}");
        }
    }

    #[test]
    fn transparent_pixels_and_samples_that_are_not_numbers_are_left_as_they_are() {
        let rect = Rect::new(0, 0, 48, 48);
        let mut src = picture(rect, blotchy(SKIN, 0.03));
        src.data.as_chunks_mut::<4>().0.iter_mut().take(48 * 8).for_each(|p| p[3] = 0.0);
        let before = src.crop(rect);
        let after = smooth(&src, rect, &ctx(rect), &Spec { skin_only: false, ..spec() });
        assert_eq!(after[..48 * 8 * 4], before[..48 * 8 * 4]);
        assert_ne!(after, before);
        src.data[100] = f32::NAN;
        let after = smooth(&src, rect, &ctx(rect), &spec());
        assert!(after.iter().zip(src.crop(rect)).all(|(a, b)| a.to_bits() == b.to_bits()));
    }

    #[test]
    fn grayscale_has_no_skin_to_find_and_is_smoothed_whole() {
        let rect = Rect::new(0, 0, 64, 64);
        let mut src = Image::new(rect, 1);
        for (i, v) in src.data.iter_mut().enumerate() {
            let (x, y) = xy(rect, i);
            *v = 0.6 + 0.03 * noise(x.div_euclid(4), y.div_euclid(4), 3);
        }
        let ctx = Ctx { bounds: rect, mode: ColorMode::Grayscale, alpha: false };
        let after = smooth(&src, rect, &ctx, &spec());
        let spread = |v: &[f32]| {
            let mean = v.iter().sum::<f32>() / v.len() as f32;
            v.iter().map(|x| (x - mean).powi(2)).sum::<f32>()
        };
        assert!(spread(&after) < 0.5 * spread(&src.data));
    }
}
