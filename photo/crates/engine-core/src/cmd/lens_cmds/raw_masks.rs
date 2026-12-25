//! NTMapp: Camera Raw's Local Adjustments (Linear and Radial Gradient masks) for the engine.
//!
//! The settings type and the develop come from craft-libs, which know no masks, so the masks are a
//! list of their own in the same parameters (`masks`), developed after the settings over the same
//! area ([`photocraft_algo::camera_raw::masks`]). `filter.cameraRaw` and a stored Smart Filter both
//! go through [`surface`], so a document saved with masks renders with them. The Camera Raw dialog
//! does not show or edit them; it keeps a filter's stored masks ([`KEY`]) when it writes the filter.

use photocraft_algo::camera_raw::masks::{self, LocalMask, MAX_MASKS};
use photocraft_algo::camera_raw::{self, CameraRaw};
use photocraft_color::SampleType;
use photocraft_geom::Rect;
use photocraft_raster::{Surface, from_rgba_into};
use serde_json::Value;

use super::{bad, raw_pixels, rgba_region};
use crate::Result;

/// The parameter the masks are stored under, beside Camera Raw's settings.
pub const KEY: &str = "masks";

/// The masks in Camera Raw parameters `p`, read the lenient way stored Smart Filters need: a list
/// longer than one develop runs is cut to the cap (each mask costs a develop pass), and every
/// number is bounded when it is used.
pub fn stored(cmd: &str, p: &Value) -> Result<Vec<LocalMask>> {
    let Some(list) = p.get(KEY).filter(|v| !v.is_null()) else { return Ok(Vec::new()) };
    // Bound the list before deserialization allocates it.
    let list = match list.as_array() {
        Some(a) if a.len() > MAX_MASKS => Value::Array(a.iter().take(MAX_MASKS).cloned().collect()),
        _ => list.clone(),
    };
    serde_json::from_value(list).map_err(|e| bad(cmd, format!("bad params: {KEY}: {e}")))
}

/// The masks new settings carry: [`stored`], but strict. More masks than one develop runs, or a
/// mask out of its ranges, is an error.
pub fn new(cmd: &str, p: &Value) -> Result<Vec<LocalMask>> {
    if p.get(KEY).and_then(Value::as_array).is_some_and(|m| m.len() > MAX_MASKS) {
        return Err(bad(cmd, format!("{KEY}: at most {MAX_MASKS} masks")));
    }
    let list = stored(cmd, p)?;
    masks::validate(&list).map_err(|e| bad(cmd, e))?;
    Ok(list)
}

/// How many masks of `p` change the picture.
pub fn active_count(p: &Value) -> usize {
    stored(super::RAW, p).map_or(0, |list| list.iter().filter(|m| !m.is_neutral()).count())
}

/// Camera Raw on a surface over `area` ([`super::camera_raw_surface`]), then `list` developed over
/// the same area. Mask positions are fractions of `area`. `stop` is asked between the stages of every
/// develop: `None` when it ended them early.
pub fn surface(surf: &Surface, area: Rect, p: &CameraRaw, list: &[LocalMask], inputs: &camera_raw::DevelopInputs, stop: &dyn Fn() -> bool) -> Option<Surface> {
    let developed = match super::camera_raw_surface_until(surf, area, p, inputs, stop) {
        Some(developed) => developed,
        None if stop() => return None,
        // Settings the develop cannot run leave the picture as it is, as in `camera_raw_surface`.
        None => surf.clone(),
    };
    if !masks::active(list) || area.is_empty() {
        return Some(developed);
    }
    // Above the cap the command has refused already; as for the settings, the surface is left as it is.
    let Some(len) = raw_pixels(area) else { return Some(developed) };
    let fmt = developed.format();
    let (w, h) = (area.width() as usize, area.height() as usize);
    let mut px = rgba_region(&developed, area, len);
    if !masks::apply_until(&mut px, w, h, list, inputs, fmt.sample == SampleType::F32, stop) {
        return None;
    }
    let n = fmt.channels();
    let orig = developed.read_region(area);
    let mut data = vec![0.0f32; w * h * n];
    for (i, (q, o)) in px.iter().zip(data.chunks_exact_mut(n)).enumerate() {
        from_rgba_into(&fmt, *q, o);
        if fmt.alpha {
            // Alpha is untouched.
            o[n - 1] = orig[i * n + n - 1];
        }
    }
    let mut out = developed;
    out.write_region(area, &data);
    out.prune();
    Some(out)
}
