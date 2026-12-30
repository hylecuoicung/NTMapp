//! NTMapp: video effects this fork adds to the catalogue of [`super::vfx`]. They live in their own
//! file so a merge from upstream leaves them alone. Pixel implementations: the per-pixel ones are
//! `filmcraft_render::gpufx` ops, the others are in `filmcraft_render::vfx`'s `extra` module.
//!
//! Three of them share their display name with a video transition (Solarize, Radial Wipe, Venetian
//! Blinds), whose ids are taken: these ids end in `_effect`. Look a transition up with
//! [`crate::vtransition::find_transition`], never by plain name.

use super::vfx::{LEGACY, TRACK_CHOICES, pct, px};
use super::{ADJUST, COLOR_CORR, DISTORT, EffectDef, KEYING, NOISE, PERSPECTIVE, STYLIZE, ang, b, ch, col, fs, pt, video};

/// The definitions, in no particular order (the Effects panel sorts each folder by name).
pub(super) fn defs() -> Vec<EffectDef> {
    vec![
        video("solarize_effect", "Solarize", STYLIZE, vec![pct("threshold", "Threshold", 50.0)]),
        video(
            "radial_wipe_effect",
            "Radial Wipe",
            LEGACY,
            vec![
                pct("completion", "Transition Completion", 0.0),
                ang("start_angle", "Start Angle", 0.0),
                pt("center", "Wipe Center", f64::NAN, f64::NAN),
                ch("wipe", "Wipe", &["Clockwise", "Counterclockwise", "Both"], 0),
                px("feather", "Feather", 0.0, 4000.0, 400.0),
            ],
        ),
        video(
            "venetian_blinds_effect",
            "Venetian Blinds",
            LEGACY,
            vec![
                pct("completion", "Transition Completion", 0.0),
                ang("direction", "Direction", 0.0),
                fs("width", "Width", 20.0, (1.0, 4000.0), (1.0, 200.0), "", 1),
                px("feather", "Feather", 0.0, 4000.0, 100.0),
            ],
        ),
        video(
            "bevel_edges",
            "Bevel Edges",
            PERSPECTIVE,
            vec![
                fs("thickness", "Edge Thickness", 0.1, (0.0, 0.5), (0.0, 0.5), "", 2),
                ang("angle", "Light Angle", -60.0),
                col("color", "Light Color", [1.0, 1.0, 1.0, 1.0]),
                fs("intensity", "Light Intensity", 0.4, (0.0, 1.0), (0.0, 1.0), "", 2),
            ],
        ),
        video(
            "radial_shadow",
            "Radial Shadow",
            PERSPECTIVE,
            vec![
                col("color", "Shadow Color", [0.0, 0.0, 0.0, 1.0]),
                pct("opacity", "Opacity", 50.0),
                pt("light", "Light Source", f64::NAN, f64::NAN),
                fs("distance", "Projection Distance", 5.0, (0.0, 1000.0), (0.0, 50.0), "", 1),
                px("softness", "Softness", 0.0, 1000.0, 250.0),
                b("only", "Shadow Only", false),
            ],
        ),
        video(
            "difference_matte",
            "Difference Matte",
            KEYING,
            vec![
                ch("view", "View", &["Final Output", "Source Only", "Matte Only"], 0),
                ch("layer", "Difference Layer", TRACK_CHOICES, 0),
                pct("tolerance", "Matching Tolerance", 15.0),
                pct("softness", "Matching Softness", 0.0),
                px("blur", "Blur Before Difference", 0.0, 1000.0, 100.0),
            ],
        ),
        video(
            "dust_scratches",
            "Dust & Scratches",
            NOISE,
            vec![fs("radius", "Radius", 1.0, (1.0, 100.0), (1.0, 16.0), "", 0), fs("threshold", "Threshold", 0.0, (0.0, 255.0), (0.0, 255.0), "", 0)],
        ),
        video(
            "rolling_shutter_repair",
            "Rolling Shutter Repair",
            DISTORT,
            vec![
                pct("rate", "Rolling Shutter Rate", 50.0),
                ch("scan", "Scan Direction", &["Top to Bottom", "Bottom to Top", "Left to Right", "Right to Left"], 0),
                ch("method", "Method", &["Warp", "Pixel Motion"], 0),
            ],
        ),
        video("equalize", "Equalize", ADJUST, vec![ch("method", "Equalize", &["RGB", "Brightness"], 0), pct("amount", "Amount to Equalize", 100.0)]),
        video(
            "change_color",
            "Change Color",
            COLOR_CORR,
            vec![
                ch("view", "View", &["Corrected Layer", "Color Correction Mask"], 0),
                fs("hue", "Hue Transform", 0.0, (-180.0, 180.0), (-180.0, 180.0), "°", 1),
                fs("lightness", "Lightness Transform", 0.0, (-100.0, 100.0), (-100.0, 100.0), "", 1),
                fs("saturation", "Saturation Transform", 0.0, (-100.0, 100.0), (-100.0, 100.0), "", 1),
                col("color", "Color To Change", [1.0, 0.0, 0.0, 1.0]),
                pct("tolerance", "Matching Tolerance", 15.0),
                pct("softness", "Matching Softness", 0.0),
                ch("match", "Match Colors", &["Using RGB", "Using Hue", "Using Chroma"], 0),
                b("invert", "Invert Color Correction Mask", false),
            ],
        ),
        video("remove_matte", "Remove Matte", KEYING, vec![ch("matte", "Matte Type", &["White", "Black"], 1)]),
    ]
}

#[cfg(test)]
mod tests {
    use crate::effect::{find_effect, find_effect_by_name};
    use crate::vtransition::find_transition;
    use crate::{EffectKind, resolve_auto_points};

    /// A name that an effect and a transition share finds the effect by plain name and the
    /// transition through the transition lookup, and their ids stay apart.
    #[test]
    fn names_shared_with_a_transition_reach_both() {
        for (name, effect, transition) in [
            ("Solarize", "solarize_effect", "solarize"),
            ("Radial Wipe", "radial_wipe_effect", "radial_wipe"),
            ("Venetian Blinds", "venetian_blinds_effect", "venetian_blinds"),
        ] {
            assert_eq!(find_effect_by_name(name).map(|d| (d.id, d.kind)), Some((effect, EffectKind::Video)));
            assert_eq!(find_transition(name, EffectKind::VideoTransition).map(|d| d.id), Some(transition));
            assert_eq!(find_effect(transition).map(|d| d.kind), Some(EffectKind::VideoTransition), "projects store {transition}");
        }
    }

    /// Points left on auto become numbers when the effect lands on a clip: the wipe turns about the
    /// middle, the shadow's light stands off it (from the middle a full-frame picture hides it).
    #[test]
    fn auto_points_resolve_inside_the_frame() {
        let point = |id: &str, param: &str| {
            let mut e = find_effect(id).unwrap().instance();
            resolve_auto_points(&mut e, (1920, 1080), (1920, 1080));
            let v = e.param(param).unwrap().value.as_vec2().unwrap();
            (v.x, v.y)
        };
        assert_eq!(point("radial_wipe_effect", "center"), (960.0, 540.0));
        let (x, y) = point("radial_shadow", "light");
        assert!(x > 0.0 && x < 960.0 && y > 0.0 && y < 540.0, "light at {x},{y}");
    }
}
