//! NTMapp: what the effects of `effect::extra` do to a picture.

use super::*;
use filmcraft_project::TrackKind;

/// The ids of `filmcraft_project::effect`'s `extra` module.
const OURS: &[&str] = &[
    "solarize_effect",
    "radial_wipe_effect",
    "venetian_blinds_effect",
    "bevel_edges",
    "radial_shadow",
    "difference_matte",
    "dust_scratches",
    "rolling_shutter_repair",
    "equalize",
    "change_color",
    "remove_matte",
];

fn with(id: &str, params: &[(&str, ParamValue)]) -> EffectInstance {
    let mut e = inst(id);
    for (k, v) in params {
        set(&mut e, k, v.clone());
    }
    e
}
fn fl(v: f64) -> ParamValue {
    ParamValue::Float(v)
}
fn pick(v: u32) -> ParamValue {
    ParamValue::Choice(v)
}
fn applied(id: &str, params: &[(&str, ParamValue)], img: &Image) -> Image {
    run(id, &with(id, params), img, &cx())
}
fn alpha(img: &Image, x: usize, y: usize) -> f32 {
    img.get(x, y)[3]
}
/// Mean alpha: how much of an opaque picture is left.
fn left(img: &Image) -> f32 {
    alpha_of(img).iter().sum::<f32>() / (img.w * img.h) as f32
}
fn mean_diff(a: &Image, b: &Image) -> f32 {
    assert_eq!((a.w, a.h), (b.w, b.h));
    a.px.iter().zip(&b.px).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.px.len() as f32
}

/// Another track's picture (V1) under a layer that lands `at` in the frame, or the clip's own frames.
struct Around {
    track: Option<Image>,
    at: Affine,
    clip: ClipEnv,
}
impl FxEnv for Around {
    fn frame(&self, dt: f64, e: &EffectInstance) -> Option<Image> {
        self.clip.frame(dt, e)
    }
    fn source_frame(&self, dt: f64, scale: f32) -> Option<Image> {
        self.clip.source_frame(dt, scale)
    }
    fn track(&self, i: usize) -> Option<Image> {
        self.track.clone().filter(|_| i == 0)
    }
    fn layer_to_output(&self) -> Affine {
        self.at
    }
    fn clip_seconds(&self) -> f64 {
        self.clip.clip_seconds()
    }
    fn clip_offset(&self) -> f64 {
        self.clip.clip_offset()
    }
    fn frame_rate(&self) -> f64 {
        self.clip.frame_rate()
    }
    fn media_timecode(&self) -> String {
        String::new()
    }
    fn file_name(&self) -> String {
        String::new()
    }
    fn sequence_name(&self) -> String {
        String::new()
    }
    fn sequence_size(&self) -> (u32, u32) {
        self.clip.sequence_size()
    }
    fn source_size(&self) -> (u32, u32) {
        self.clip.source_size()
    }
    fn clip_key(&self) -> u64 {
        0
    }
}

/// Values a damaged project or a script can hold never panic, hang or give a NaN, with another track
/// and other frames at hand, at any preview size.
#[test]
fn hostile_values_are_harmless() {
    let clip = ClipEnv { w: 48, h: 32, fps: 24.0, secs: 1.0, now: 0.5, key: 5, seq: (48, 32), pic: shaky };
    let img = clip.render(0.5, 1.0);
    let env = Around { track: Some(picture(48, 32)), at: Affine::IDENTITY, clip };
    for id in OURS {
        let def = find_effect(id).unwrap();
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1e30, 1e30] {
            for px_scale in [1.0, 0.25, f32::NAN] {
                let mut e = inst(id);
                for p in &def.params {
                    match p.kind {
                        ParamKind::Float { .. } | ParamKind::Angle => setf(&mut e, p.id, v),
                        ParamKind::Point => set(&mut e, p.id, ParamValue::Vec2(Vec2::new(v, v))),
                        ParamKind::Color => set(&mut e, p.id, ParamValue::Color([v as f32; 4])),
                        _ => {}
                    }
                }
                for choice in [None, Some(1), Some(u32::MAX)] {
                    for p in def.params.iter().filter(|p| matches!(p.kind, ParamKind::Choice(_))) {
                        if let Some(c) = choice {
                            set(&mut e, p.id, ParamValue::Choice(c));
                        }
                    }
                    let o = run(id, &e, &img, &FxCtx { env: Some(&env), px_scale, ..cx() });
                    assert!(o.px.iter().all(|v| v.is_finite()), "{id} at {v}, scale {px_scale}, choice {choice:?}");
                }
            }
        }
        // nothing to work on
        let mut empty = Image::new(0, 0);
        crate::effects::apply(&mut empty, &inst(id), &cx());
    }
}

/// Sizes are in pixels of the clip: a half-size preview shows the same picture, only smaller.
#[test]
fn a_half_size_preview_looks_the_same() {
    let img = picture(192, 128);
    let small = img.downsample2();
    let half = FxCtx { px_scale: 0.5, ..cx() };
    let point = |x: f64, y: f64| ParamValue::Vec2(Vec2::new(x, y));
    for (id, params) in [
        ("radial_wipe_effect", vec![("completion", fl(35.0)), ("center", point(60.0, 80.0)), ("feather", fl(24.0))]),
        ("venetian_blinds_effect", vec![("completion", fl(40.0)), ("width", fl(32.0)), ("direction", fl(30.0)), ("feather", fl(6.0))]),
        ("bevel_edges", vec![]),
        (
            "radial_shadow",
            vec![("light", point(20.0, 30.0)), ("distance", fl(30.0)), ("softness", fl(20.0)), ("only", ParamValue::Bool(true)), ("opacity", fl(100.0))],
        ),
    ] {
        let e = with(id, &params);
        let full = run(id, &e, &img, &cx());
        assert!(mean_diff(&full, &img) > 0.02, "{id} does something");
        let d = mean_diff(&run(id, &e, &small, &half), &full.downsample2());
        assert!(d < 0.004, "{id}: a half-size preview is off by {d}");
    }
}

/// From the picture (0) over the classic tent, where white turns black (50), to the negative (100).
#[test]
fn solarize_goes_from_the_picture_to_its_negative() {
    let mut ramp = Image::new(101, 1);
    for (x, p) in ramp.px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let l = dec([x as f32 / 100.0; 3]);
        *p = [l[0] * 0.5, l[1] * 0.5, l[2] * 0.5, 0.5];
    }
    let at = |threshold: f64| {
        let o = applied("solarize_effect", &[("threshold", fl(threshold))], &ramp);
        (0..101).map(|x| enc_px(&o, x, 0)).inspect(|p| assert_eq!(p[3], 0.5)).map(|p| p[0]).collect::<Vec<_>>()
    };
    let (same, tent, negative) = (at(0.0), at(50.0), at(100.0));
    for x in 0..101 {
        let v = x as f32 / 100.0;
        assert!(close(same[x], v, 1e-3) && close(negative[x], 1.0 - v, 1e-3), "{v}: {} and {}", same[x], negative[x]);
    }
    assert!(tent[0] < 0.01 && tent[100] < 0.01 && tent[50] > tent[10] && tent[50] > tent[90], "{tent:?}");
    // between them no tone jumps: neither along the ramp nor as the threshold moves
    let near = at(52.0);
    assert!(tent.windows(2).all(|p| (p[0] - p[1]).abs() < 0.02) && tent.iter().zip(&near).all(|(a, b)| (a - b).abs() < 0.05));
}

/// The wipe clears the angle it has swept from the start angle on, the way Wipe says.
#[test]
fn radial_wipe_sweeps_from_the_start_angle() {
    let img = picture(41, 41);
    let point = |deg: f64| {
        let a = deg.to_radians();
        ((20.5 + a.sin() * 15.0) as usize, (20.5 - a.cos() * 15.0) as usize)
    };
    for (wipe, start, cleared, kept) in [
        (0, 0.0, [15.0, 75.0], [105.0, 255.0, 345.0]),
        (1, 0.0, [345.0, 285.0], [255.0, 105.0, 15.0]),
        (2, 0.0, [35.0, 325.0], [55.0, 180.0, 305.0]),
        (0, 90.0, [105.0, 165.0], [195.0, 345.0, 75.0]),
        (0, 300.0, [310.0, 20.0], [40.0, 180.0, 290.0]),
    ] {
        let o = applied("radial_wipe_effect", &[("completion", fl(25.0)), ("start_angle", fl(start)), ("wipe", pick(wipe))], &img);
        for deg in cleared {
            let (x, y) = point(deg);
            assert_eq!(alpha(&o, x, y), 0.0, "wipe {wipe} from {start}: {deg} is swept");
        }
        for deg in kept {
            let (x, y) = point(deg);
            assert_eq!(o.get(x, y), img.get(x, y), "wipe {wipe} from {start}: {deg} is not swept yet");
        }
        assert!(close(left(&o), 0.75, 0.02), "{}", left(&o));
    }
}

/// Both wipes start from the whole picture and end with nothing, without a jump, whatever the
/// feather; in between, more goes the further they are.
#[test]
fn wipes_run_from_everything_to_nothing() {
    let img = picture(60, 40);
    for (id, extra) in [("radial_wipe_effect", vec![]), ("venetian_blinds_effect", vec![("width", fl(12.0)), ("direction", fl(20.0))])] {
        for feather in [0.0, 5.0, 500.0] {
            let at = |c: f64| applied(id, &[extra.clone(), vec![("completion", fl(c)), ("feather", fl(feather))]].concat(), &img);
            assert_eq!(at(0.0).px, img.px, "{id}, feather {feather}");
            assert_eq!(left(&at(100.0)), 0.0, "{id}, feather {feather}");
            let steps: Vec<f32> = [0.0, 0.5, 20.0, 50.0, 80.0, 99.5, 100.0].iter().map(|c| left(&at(*c))).collect();
            assert!(steps.windows(2).all(|s| s[0] > s[1]), "{id}, feather {feather}: {steps:?}");
            assert!(steps[1] > 0.95 && steps[5] < 0.05, "{id}, feather {feather} jumps: {steps:?}");
        }
    }
}

/// The blinds are stripes of one width across the direction they run in.
#[test]
fn venetian_blinds_open_in_stripes() {
    let img = picture(80, 60);
    let blinds = |direction: f64| applied("venetian_blinds_effect", &[("completion", fl(50.0)), ("width", fl(20.0)), ("direction", fl(direction))], &img);
    let (upright, level) = (blinds(0.0), blinds(90.0));
    for x in 0..80 {
        // clear in the first half of every 20 pixels (the pixels on an edge are half clear)
        let want = if x % 20 < 10 { 0.0 } else { 1.0 };
        for y in [0, 17, 59] {
            assert!((alpha(&upright, x, y) - want).abs() <= 0.5, "column {x}");
        }
        if x < 60 {
            assert!((alpha(&level, 33, x) - want).abs() <= 0.5, "row {x}");
        }
    }
    assert!(close(left(&upright), 0.5, 0.02) && close(left(&level), 0.5, 0.02));
}

/// The borders facing the light take its colour, the ones facing away darken, the middle stays.
#[test]
fn bevel_edges_lights_the_borders() {
    let img = solid(100, 60, [0.5, 0.5, 0.5]);
    let bevel = |params: &[(&str, ParamValue)]| {
        let o = applied("bevel_edges", params, &img);
        [(50, 1), (50, 58), (1, 30), (98, 30), (50, 30)].map(|(x, y)| enc_px(&o, x, y))
    };
    let [top, bottom, left, right, middle] = bevel(&[("angle", fl(0.0))]);
    assert!(top[0] > 0.6 && bottom[0] < 0.4, "light from above: top {top:?}, bottom {bottom:?}");
    for p in [left, right, middle] {
        assert!(close(p[0], 0.5, 1e-3), "{p:?}");
    }
    let [top, bottom, left, right, _] = bevel(&[("angle", fl(-60.0)), ("color", ParamValue::Color([1.0, 0.0, 0.0, 1.0]))]);
    assert!(left[0] > top[0] && top[0] > 0.5 && right[0] < bottom[0] && bottom[0] < 0.5, "light from the upper left");
    assert!(left[1] < 0.5, "red light takes the green out: {left:?}");
    for off in [("thickness", fl(0.0)), ("intensity", fl(0.0))] {
        assert!(bevel(&[off]).iter().all(|p| close(p[0], 0.5, 1e-3)));
    }
}

/// The shadow falls away from the light, further the larger the distance, behind the picture.
#[test]
fn radial_shadow_falls_away_from_the_light() {
    let mut img = Image::new(100, 100);
    for y in 45..55 {
        for x in 45..55 {
            img.px[(y * 100 + x) * 4..][..4].copy_from_slice(&[0.8, 0.2, 0.2, 1.0]);
        }
    }
    let shadow = |light: f64, distance: f64, only: bool| {
        let light = ParamValue::Vec2(Vec2::new(light, light));
        applied("radial_shadow", &[("light", light), ("distance", fl(distance)), ("only", ParamValue::Bool(only)), ("opacity", fl(60.0))], &img)
    };
    // light at the upper left, 50 px from the square's middle: at 20 % the shadow is 10 px on
    let o = shadow(0.0, 20.0, false);
    assert_eq!(o.get(50, 50), img.get(50, 50), "the picture covers its shadow");
    assert_eq!(o.get(61, 61), [0.0, 0.0, 0.0, 0.6]);
    assert_eq!(alpha(&o, 40, 40), 0.0, "no shadow towards the light");
    assert_eq!(alpha(&shadow(100.0, 20.0, false), 40, 40), 0.6, "the light on the other side");
    assert!(alpha(&shadow(0.0, 5.0, false), 61, 61) == 0.0 && alpha(&shadow(0.0, 50.0, false), 76, 76) == 0.6);
    // the shadow of a near light is larger than what casts it
    let only = shadow(0.0, 20.0, true);
    assert_eq!(alpha(&only, 47, 47), 0.0, "Shadow Only leaves the picture out");
    let size = |i: &Image| alpha_of(i).iter().sum::<f32>();
    assert!(size(&only) / 0.6 > size(&img) * 1.2, "{} from {}", size(&only), size(&img));
}

/// What the other track's picture shows too is cleared, what it does not stays, wherever the layer
/// sits in the frame.
#[test]
fn difference_matte_keeps_what_the_other_track_does_not_show() {
    let empty = picture(64, 48);
    let mut scene = empty.clone();
    for y in 20..30 {
        for x in 20..30 {
            scene.px[(y * 64 + x) * 4..][..3].copy_from_slice(&[0.9, 0.0, 0.6]);
        }
    }
    let clip = || ClipEnv { w: 64, h: 48, fps: 24.0, secs: 1.0, now: 0.0, key: 5, seq: (64, 48), pic: shaky };
    let env = Around { track: Some(empty.clone()), at: Affine::IDENTITY, clip: clip() };
    let c = FxCtx { env: Some(&env), ..cx() };
    let on = |params: &[(&str, ParamValue)], img: &Image, c: &FxCtx| run("d", &with("difference_matte", &[&[("layer", pick(1))], params].concat()), img, c);
    let o = on(&[], &scene, &c);
    assert_eq!(o.get(25, 25), scene.get(25, 25));
    assert_eq!((alpha(&o, 5, 5), alpha(&o, 50, 40)), (0.0, 0.0));
    let matte = on(&[("view", pick(2))], &scene, &c);
    assert_eq!((matte.get(25, 25), matte.get(5, 5)), ([1.0; 4], [0.0, 0.0, 0.0, 1.0]));
    // softness lets a small difference through in part; blurring first ignores a lone pixel
    let mut speck = empty.clone();
    speck.px[(10 * 64 + 10) * 4..][..3].copy_from_slice(&[1.0; 3]);
    assert!(alpha(&on(&[], &speck, &c), 10, 10) > 0.9 && alpha(&on(&[("blur", fl(8.0))], &speck, &c), 10, 10) == 0.0);
    let part = alpha(&on(&[("tolerance", fl(0.0)), ("softness", fl(100.0))], &scene, &c), 25, 25);
    assert!(part > 0.2 && part < 1.0, "{part}");

    // a part of the same picture, placed where it came from, matches it
    let mut piece = Image::new(32, 24);
    for y in 0..24 {
        for x in 0..32 {
            piece.px[(y * 32 + x) * 4..][..4].copy_from_slice(&scene.get(x + 16, y + 12));
        }
    }
    let env = Around { track: Some(empty), at: Affine::translate(16.0, 12.0), clip: clip() };
    let o = on(&[], &piece, &FxCtx { env: Some(&env), ..cx() });
    assert_eq!((alpha(&o, 9, 13), alpha(&o, 1, 1), alpha(&o, 30, 22)), (1.0, 0.0, 0.0));

    // no track chosen, a track that is not there, and no other tracks at all: the picture as it is
    for (layer, c) in [(0, &c), (3, &c), (1, &cx())] {
        let o = run("d", &with("difference_matte", &[("layer", pick(layer))]), &scene, c);
        assert_eq!(o.px, scene.px, "layer {layer}");
    }
}

/// Specks go, what is part of the picture stays: edges at any threshold, faint grain below it.
#[test]
fn dust_and_scratches_removes_specks_only() {
    let mut clean = solid(60, 40, [0.3, 0.4, 0.5]);
    for y in 0..40 {
        for x in 30..60 {
            clean.px[(y * 60 + x) * 4..][..3].copy_from_slice(&dec([0.8, 0.7, 0.6]));
        }
    }
    let mut dirty = clean.clone();
    let mut put = |x: usize, y: usize, v: f32| dirty.px[(y * 60 + x) * 4..][..3].copy_from_slice(&dec([v; 3]));
    // a two-pixel speck, a scratch from top to bottom, and a faint mark
    put(10, 10, 1.0);
    put(11, 10, 1.0);
    (0..40).for_each(|y| put(45, y, 0.0));
    put(20, 30, 0.42);
    let o = applied("dust_scratches", &[("radius", fl(2.0))], &dirty);
    assert!(max_diff(&o, &clean) < 2e-3, "all of it goes, the edge stays: {}", max_diff(&o, &clean));
    let o = applied("dust_scratches", &[("radius", fl(2.0)), ("threshold", fl(60.0))], &dirty);
    assert_eq!(o.get(20, 30), dirty.get(20, 30), "the faint mark is within the threshold");
    assert!(close(o.get(10, 10)[0], clean.get(10, 10)[0], 2e-3) && close(o.get(45, 20)[0], clean.get(45, 20)[0], 2e-3));
}

/// The sliding window counts the same pixels as sorting the square around every pixel does.
#[test]
fn dust_and_scratches_uses_the_median_of_the_square() {
    let img = picture(37, 23);
    for r in [1usize, 4, 30] {
        let o = applied("dust_scratches", &[("radius", fl(r as f64))], &img);
        for (x, y) in [(0usize, 0usize), (5, 9), (18, 11), (36, 22), (36, 0), (3, 22)] {
            for k in 0..3 {
                let mut v: Vec<f32> = (y.saturating_sub(r)..(y + r + 1).min(23))
                    .flat_map(|yy| (x.saturating_sub(r)..(x + r + 1).min(37)).map(move |xx| (xx, yy)))
                    .map(|(xx, yy)| enc_px(&img, xx, yy)[k])
                    .collect();
                v.sort_by(f32::total_cmp);
                let (got, want) = (enc_px(&o, x, y)[k], v[v.len() / 2]);
                assert!(close(got, want, 1.5e-3), "radius {r} at {x},{y}: {got}, sorted {want}");
            }
        }
    }
}

const SHUTTER: (usize, usize, f64) = (160, 120, 24.0);

/// The scene at `time`, panning with a drop: 9 px to the right and 3 px down each frame.
fn pan(x: f64, y: f64, time: f64) -> [f32; 3] {
    let f = time * SHUTTER.2;
    texture(x - 9.0 * f, y - 3.0 * f)
}
/// `pan` filmed by a sensor that takes 60 % of a frame to read its lines from top to bottom.
fn filmed_down(x: f64, y: f64, time: f64) -> [f32; 3] {
    pan(x, y, time + 0.6 * (y / SHUTTER.1 as f64 - 0.5) / SHUTTER.2)
}
/// The same, read from right to left.
fn filmed_left(x: f64, y: f64, time: f64) -> [f32; 3] {
    pan(x, y, time + 0.6 * (0.5 - x / SHUTTER.0 as f64) / SHUTTER.2)
}

/// How far two pictures differ away from the borders, where the camera has not seen what is missing.
fn inner_diff(a: &Image, b: &Image) -> f32 {
    let (mut s, mut n) = (0.0, 0);
    for y in a.h / 8..a.h * 7 / 8 {
        for x in a.w / 8..a.w * 7 / 8 {
            s += (a.get(x, y)[0] - b.get(x, y)[0]).abs();
            n += 1;
        }
    }
    s / n as f32
}

/// A picture that leans because its lines were read one after the other stands straight again, as if
/// all had been read at once; the wrong settings do not do that.
#[test]
fn rolling_shutter_repair_straightens_the_picture() {
    let (w, h, fps) = SHUTTER;
    let now = 10.0 / fps;
    for (pic, scan, opposite) in [(filmed_down as fn(f64, f64, f64) -> [f32; 3], 0, 1), (filmed_left, 3, 2)] {
        let env = |pic| ClipEnv { w, h, fps, secs: 1.0, now, key: 7, seq: (w as u32, h as u32), pic };
        let clip = env(pic);
        let img = clip.render(now, 1.0);
        let straight = env(pan).render(now, 1.0);
        let off = |method: u32, scan: u32, rate: f64| {
            let e = with("rolling_shutter_repair", &[("method", pick(method)), ("scan", pick(scan)), ("rate", fl(rate))]);
            inner_diff(&run("r", &e, &img, &FxCtx { seconds: now, env: Some(&clip), ..cx() }), &straight)
        };
        let before = inner_diff(&img, &straight);
        for method in [0, 1] {
            let after = off(method, scan, 60.0);
            // What stays is the softness of moving pixels by parts of one: exact motion leaves as much.
            assert!(after < before * 0.3, "method {method}, scan {scan}: {before} to {after}");
            assert!(off(method, scan, 20.0) > after * 1.5, "too low a rate repairs less");
            assert!(off(method, opposite, 60.0) > before, "the other way round makes it worse");
        }
        assert_eq!(off(0, scan, 0.0), before, "a rate of 0 leaves the picture alone");
    }
}

/// Pixel Motion follows what moves on its own past a still background, which the motion of the
/// whole picture cannot, and the few lines in a plain sky, which hold little to follow.
#[test]
fn rolling_shutter_repair_by_pixel_motion() {
    fn passing(x: f64, y: f64, time: f64) -> [f32; 3] {
        let u = x - 9.0 * time * SHUTTER.2 + 90.0;
        if (40.0..120.0).contains(&u) && (15.0..105.0).contains(&y) { texture(u + 300.0, y) } else { texture(x, y) }
    }
    fn posts(x: f64, y: f64, time: f64) -> [f32; 3] {
        let u = x - 9.0 * time * SHUTTER.2;
        if y > 80.0 {
            texture(u, y)
        } else if u.rem_euclid(50.0) < 8.0 {
            [0.1; 3]
        } else {
            [0.3, 0.5, 0.8]
        }
    }
    fn late(y: f64) -> f64 {
        0.6 * (y / SHUTTER.1 as f64 - 0.5) / SHUTTER.2
    }
    let (w, h, fps) = SHUTTER;
    let now = 10.0 / fps;
    let scenes: [[fn(f64, f64, f64) -> [f32; 3]; 2]; 2] = [[passing, |x, y, t| passing(x, y, t + late(y))], [posts, |x, y, t| posts(x, y, t + late(y))]];
    for (i, [scene, filmed]) in scenes.into_iter().enumerate() {
        let env = |pic| ClipEnv { w, h, fps, secs: 1.0, now, key: 7, seq: (w as u32, h as u32), pic };
        let clip = env(filmed);
        let (img, straight) = (clip.render(now, 1.0), env(scene).render(now, 1.0));
        let e = with("rolling_shutter_repair", &[("method", pick(1)), ("rate", fl(60.0))]);
        let o = run("r", &e, &img, &FxCtx { seconds: now, env: Some(&clip), ..cx() });
        let (before, after) = (inner_diff(&img, &straight), inner_diff(&o, &straight));
        assert!(after < before * 0.6, "scene {i}: {before} to {after}");
    }
}

/// Without motion, or without other frames to see it in, there is nothing to repair.
#[test]
fn rolling_shutter_repair_leaves_a_still_picture() {
    fn still(x: f64, y: f64, _: f64) -> [f32; 3] {
        texture(x, y)
    }
    let clip = ClipEnv { w: 96, h: 64, fps: 24.0, secs: 1.0, now: 0.5, key: 7, seq: (96, 64), pic: still };
    let img = clip.render(0.5, 1.0);
    for method in [0, 1] {
        let e = with("rolling_shutter_repair", &[("method", pick(method)), ("rate", fl(100.0))]);
        assert_eq!(run("r", &e, &img, &FxCtx { env: Some(&clip), ..cx() }).px, img.px);
        assert_eq!(run("r", &e, &img, &cx()).px, img.px);
    }
}

/// `filmed_down` as a clip's media.
struct Filmed(filmcraft_media::generators::GeneratorSource);
impl filmcraft_media::MediaSource for Filmed {
    fn info(&self) -> &filmcraft_media::MediaInfo {
        self.0.info()
    }
    fn video_frame(&self, req: filmcraft_media::FrameRequest) -> filmcraft_media::Result<Arc<filmcraft_frame::VideoFrame>> {
        let (w, h, fps) = SHUTTER;
        let frame = self.0.info().frame_rate().frame_at(req.time) as f64;
        let px = (0..w * h)
            .flat_map(|i| {
                let c = enc(filmed_down((i % w) as f64 + 0.5, (i / w) as f64 + 0.5, frame / fps));
                [c[0], c[1], c[2], 1.0].map(|v| (v * 255.0).round() as u8)
            })
            .collect();
        Ok(Arc::new(filmcraft_frame::VideoFrame {
            width: w as u32,
            height: h as u32,
            data: filmcraft_frame::PixelData::Rgba8(Arc::new(px)),
            color: filmcraft_color::ColorInfo::REC709,
            par: (1, 1),
            pts: Tick::ZERO,
        }))
    }
    fn audio(&self, start: i64, frames: usize, sample_rate: u32) -> filmcraft_media::Result<filmcraft_frame::AudioBuffer> {
        self.0.audio(start, frames, sample_rate)
    }
}

/// On the timeline the motion is taken between frames of the clip's own media, in the order they were
/// filmed: a faster sequence shows each of them more than once, and a reversed clip backwards.
#[test]
fn rolling_shutter_repair_goes_by_the_media_frames() {
    use filmcraft_media::{Generator, MediaSource};
    use filmcraft_project::{ItemKind, Label, MediaClip, MediaRef, SequenceSettings};
    use filmcraft_time::{FrameRate, TICKS_PER_SECOND, TimeRange};
    let (w, h, _) = SHUTTER;
    let (film, rate) = (FrameRate::FPS_24, FrameRate::FPS_60);
    let source = || {
        let matte = Generator::ColorMatte { color: [0.0; 4] };
        filmcraft_media::generators::GeneratorSource::new(matte, w as u32, h as u32, film, Tick(4 * TICKS_PER_SECOND))
    };
    for reverse in [false, true] {
        for speed in [1.0, 2.0] {
            let mut p = Project::new("p");
            let source = source();
            let media = MediaClip {
                media: MediaRef::Generator(source.generator.clone()),
                info: source.info().clone(),
                interpret: Default::default(),
                mark_in: None,
                mark_out: None,
                markers: vec![],
                offline: false,
                proxy: None,
                proxy_made_from: None,
                identity: None,
                last_read: None,
            };
            let item = p.add_item("shot", Label::Iris, ItemKind::Media(Box::new(media)), None);
            let mut map = crate::SourceMap::default();
            map.0.insert(item, Arc::new(Filmed(source)));
            let seq = p.new_sequence("s", SequenceSettings { width: w as u32, height: h as u32, frame_rate: rate, ..Default::default() }, 1, 0, None);
            let mut clip = p.make_track_item(item, TrackKind::Video, Tick::ZERO, TimeRange::new(Tick::ZERO, rate.tick_of(60)), rate).unwrap();
            (clip.reverse, clip.speed) = (reverse, speed);
            clip.effects.insert(0, with("rolling_shutter_repair", &[("rate", fl(60.0))]));
            p.sequence_mut(seq).unwrap().video_tracks[0].items.push(clip);
            for t in [20, 21, 22, 23].map(|f| rate.tick_of(f)) {
                let show = |effects: bool| crate::render_sequence(&p, seq, t, RenderOptions { effects, ..RenderOptions::default() }, &map);
                let frame = film.frame_at(p.sequence(seq).unwrap().video_tracks[0].items[0].source_time_at(t)) as f64 / SHUTTER.2;
                let straight = ClipEnv { w, h, fps: 1e6, secs: 1.0, now: frame, key: 1, seq: (1, 1), pic: pan }.render(frame, 1.0);
                let (before, after) = (inner_diff(&show(false), &straight), inner_diff(&show(true), &straight));
                assert!(after < before * 0.25, "reverse {reverse}, speed {speed}, at {t:?}: {before} to {after}");
            }
        }
    }
}

/// A flat picture gets the whole range from black to white, its colours in their proportions when
/// only the brightness is spread; a picture of one colour stays.
#[test]
fn equalize_spreads_the_tones() {
    let mut flat = picture(64, 48);
    flat.map_rgb(|c, _, _| dec(enc(c).map(|v| 0.45 + v * 0.1)));
    let range = |img: &Image, k: usize| {
        let v: Vec<f32> = (0..64 * 48).map(|i| enc_px(img, i % 64, i / 64)[k]).collect();
        (v.iter().copied().fold(1.0, f32::min), v.iter().copied().fold(0.0, f32::max), v.iter().sum::<f32>() / v.len() as f32)
    };
    let rgb = applied("equalize", &[], &flat);
    for k in 0..3 {
        let (lo, hi, mean) = range(&rgb, k);
        assert!(lo < 0.02 && hi > 0.98 && close(mean, 0.5, 0.05), "channel {k}: {lo}..{hi}, mean {mean}");
    }
    let (lo, hi, _) = range(&applied("equalize", &[("amount", fl(50.0))], &flat), 0);
    assert!(lo > 0.1 && hi < 0.9 && hi - lo > 0.3, "half way: {lo}..{hi}");

    let brightness = applied("equalize", &[("method", pick(1))], &flat);
    let (a, b) = (enc_px(&flat, 40, 30), enc_px(&brightness, 40, 30));
    assert!(max_diff(&flat, &brightness) > 0.1 && close(a[0] / a[2], b[0] / b[2], 0.01), "{a:?} {b:?}");

    let one = solid(8, 8, [0.2, 0.6, 0.4]);
    assert!(max_diff(&applied("equalize", &[], &one), &one) < 1e-3);
    assert_eq!(applied("equalize", &[("amount", fl(0.0))], &flat).px, flat.px);
}

/// Only colours like the chosen one change; the mask shows which.
#[test]
fn change_color_changes_similar_colours_only() {
    let colours = [[0.9, 0.1, 0.1], [0.5, 0.05, 0.05], [0.1, 0.2, 0.9], [0.5, 0.5, 0.5]];
    let mut img = Image::new(4, 1);
    for (p, c) in img.px.as_chunks_mut::<4>().0.iter_mut().zip(colours) {
        let l = dec(c);
        *p = [l[0], l[1], l[2], 1.0];
    }
    let red = ("color", ParamValue::Color([0.9, 0.1, 0.1, 1.0]));
    let run = |params: &[(&str, ParamValue)]| {
        let o = applied("change_color", &[std::slice::from_ref(&red), params].concat(), &img);
        [0, 1, 2, 3].map(|x| enc_px(&o, x, 0))
    };
    let same = |a: [f32; 4], b: [f32; 3]| (0..3).all(|k| close(a[k], b[k], 2e-3));
    // red to green: by RGB the dark red is another colour, by hue it is the same one
    let turn = ("hue", fl(120.0));
    let by_rgb = run(std::slice::from_ref(&turn));
    assert!(same(by_rgb[0], [0.1, 0.9, 0.1]) && same(by_rgb[1], colours[1]) && same(by_rgb[2], colours[2]) && same(by_rgb[3], colours[3]), "{by_rgb:?}");
    let by_hue = run(&[turn.clone(), ("match", pick(1))]);
    assert!(same(by_hue[0], [0.1, 0.9, 0.1]) && same(by_hue[1], [0.05, 0.5, 0.05]) && same(by_hue[2], colours[2]) && same(by_hue[3], colours[3]), "{by_hue:?}");
    let inverted = run(&[turn, ("invert", ParamValue::Bool(true))]);
    assert!(same(inverted[0], colours[0]) && !same(inverted[2], colours[2]));
    let mask = run(&[("view", pick(1)), ("match", pick(1))]);
    assert_eq!(mask.map(|p| p[0].round()), [1.0, 1.0, 0.0, 0.0]);
    // lightness and saturation move towards their ends
    assert!(run(&[("lightness", fl(100.0))])[0][1] > 0.99 && run(&[("lightness", fl(-100.0))])[0][0] < 0.01);
    let grey = run(&[("saturation", fl(-100.0))])[0];
    assert!(close(grey[0], grey[1], 1e-3) && close(grey[1], grey[2], 1e-3), "{grey:?}");
}

/// A picture saved over white or over black and shown with its alpha again has a fringe of it; taking
/// it out gives the colour back.
#[test]
fn remove_matte_gives_the_colour_back() {
    let colour = [0.8, 0.3, 0.5];
    for (choice, matte) in [(0, 1.0f32), (1, 0.0)] {
        for a in [1.0f32, 0.7, 0.2] {
            let saved = dec(colour.map(|c| c * a + matte * (1.0 - a)));
            let img = Image::filled(2, 2, [saved[0] * a, saved[1] * a, saved[2] * a, a]);
            let p = enc_px(&applied("remove_matte", &[("matte", pick(choice))], &img), 0, 0);
            assert!((0..3).all(|k| close(p[k], colour[k], 2e-3)) && p[3] == a, "matte {matte}, alpha {a}: {p:?}");
        }
    }
}
