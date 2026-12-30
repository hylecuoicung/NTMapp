//! NTMapp: what the effects of `effect::extra` do to a picture.

use super::*;

/// The ids of `filmcraft_project::effect`'s `extra` module.
const OURS: &[&str] = &["solarize_effect", "radial_wipe_effect", "venetian_blinds_effect", "bevel_edges", "radial_shadow", "change_color", "remove_matte"];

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

/// Values a damaged project or a script can hold never panic, hang or give a NaN, at any
/// preview size.
#[test]
fn hostile_values_are_harmless() {
    let img = picture(48, 32);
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
                    let o = run(id, &e, &img, &FxCtx { px_scale, ..cx() });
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
