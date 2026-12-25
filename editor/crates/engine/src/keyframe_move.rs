//! Atomic edits of keys across effect/mask parameters: movement, where the common timeline delta
//! keeps relative timing intact, including at the clip boundaries, and interpolation. Selection
//! itself is a UI concern.
use std::collections::{BTreeMap, HashSet};

use filmcraft_project::{ClipId, Keyframe, Param, ParamKind, ParamValue, Sequence, TrackItem};
use filmcraft_time::Tick;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Result, Session, commands::bad};

const COMMAND: &str = "effects.moveKeyframes";
const MAX_KEYS: usize = 4096;
const DELETE: &str = "effects.deleteKeyframes";

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
struct Key {
    clip: u64,
    effect: usize,
    param: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mask: Option<usize>,
    time: Tick,
}

// NTMapp: a copied key on its way to the parameter it is pasted on; its time is media time there already.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PastedKey {
    clip: u64,
    effect: usize,
    param: String,
    #[serde(default)]
    mask: Option<usize>,
    keyframe: Keyframe,
}

type Lane = (u64, usize, Option<usize>, String);

fn param_mut<'a>(sequence: &'a mut Sequence, lane: &Lane, command: &str) -> Result<&'a mut Param> {
    let (_, it) = sequence.find_item_mut(ClipId(lane.0)).ok_or_else(|| bad(command, "clip does not exist"))?;
    let effect = it.effects.get_mut(lane.1).ok_or_else(|| bad(command, "effect does not exist"))?;
    if command != DELETE {
        crate::commands::refuse_time_remap(effect, command)?;
    }
    match lane.2 {
        Some(mask) => effect.masks.get_mut(mask).and_then(|m| m.param_mut(&lane.3)),
        None => effect.params.get_mut(&lane.3),
    }
    .ok_or_else(|| bad(command, "parameter does not exist"))
}

fn direction(it: &TrackItem) -> f64 {
    it.speed.abs() * if it.reverse { -1.0 } else { 1.0 }
}

pub(crate) fn move_many(s: &mut Session, p: &Value) -> Result<Value> {
    let raw = p.get("keyframes").and_then(Value::as_array).ok_or_else(|| bad(COMMAND, "need keyframes"))?;
    if raw.is_empty() || raw.len() > MAX_KEYS {
        return Err(bad(COMMAND, "keyframe count must be between 1 and 4096"));
    }
    let requested = p.get("delta").and_then(Value::as_i64).ok_or_else(|| bad(COMMAND, "need an integer timeline delta"))?;
    let copy = p.get("copy").and_then(Value::as_bool).unwrap_or(false);
    let mut keys: Vec<Key> = serde_json::from_value(Value::Array(raw.clone())).map_err(|_| bad(COMMAND, "invalid keyframe reference"))?;
    let mut unique = HashSet::new();
    let mut saved = Vec::with_capacity(keys.len());
    let q = s.active_sequence().ok_or(crate::EngineError::NoSequence)?;
    let frame = q.settings.frame_rate.frame_duration();
    let (mut low, mut high) = (i64::MIN, i64::MAX);
    for key in &keys {
        if key.param.len() > 256 || !unique.insert(key.clone()) {
            return Err(bad(COMMAND, "duplicate or invalid keyframe reference"));
        }
        let (_, it) = q.find_item(ClipId(key.clip)).ok_or_else(|| bad(COMMAND, "clip does not exist"))?;
        let effect = it.effects.get(key.effect).ok_or_else(|| bad(COMMAND, "effect does not exist"))?;
        let param = match key.mask {
            Some(mask) => effect.masks.get(mask).and_then(|m| m.param(&key.param)),
            None => effect.params.get(&key.param),
        }
        .ok_or_else(|| bad(COMMAND, "parameter does not exist"))?;
        let k = param.keyframes.iter().find(|k| k.time == key.time).ok_or_else(|| bad(COMMAND, "keyframe does not exist"))?;
        let speed = direction(it);
        if !speed.is_finite() || speed == 0.0 || it.duration < frame {
            return Err(bad(COMMAND, "clip has no movable keyframe range"));
        }
        let a = it.moving_source_time_at(it.start);
        let b = it.moving_source_time_at(it.end() - frame);
        if key.time < a.min(b) || key.time > a.max(b) {
            return Err(bad(COMMAND, "keyframe is outside the visible clip range"));
        }
        let da = (a - key.time).0 as f64 / speed;
        let db = (b - key.time).0 as f64 / speed;
        low = low.max(da.min(db).ceil() as i64);
        high = high.min(da.max(db).floor() as i64);
        saved.push((k.clone(), speed));
    }
    if low > high {
        return Err(bad(COMMAND, "keyframes have no common movement range"));
    }
    let delta = requested.clamp(low, high);
    if delta == 0 {
        return Ok(json!({"delta":0,"keyframes":keys}));
    }
    let mut lanes: BTreeMap<Lane, Vec<(Tick, Keyframe)>> = BTreeMap::new();
    for (key, (mut k, speed)) in keys.iter_mut().zip(saved) {
        let from = key.time;
        k.time += Tick((delta as f64 * speed).round() as i64);
        key.time = k.time;
        lanes.entry((key.clip, key.effect, key.mask, key.param.clone())).or_default().push((from, k));
    }
    let action = if copy { "Copy Keyframes" } else { "Move Keyframes" };
    s.edit_sequence(action, |sequence, _, _| {
        for (lane, moved) in lanes {
            let param = param_mut(sequence, &lane, COMMAND)?;
            let to: HashSet<_> = moved.iter().map(|(_, k)| k.time).collect();
            if copy {
                // When copying, keep originals intact and overwrite any colliding keyframes at destination.
                param.keyframes.retain(|k| !to.contains(&k.time));
            } else {
                let from: HashSet<_> = moved.iter().map(|(t, _)| *t).collect();
                // Remove all originals before inserting any destination: selected keys can move into
                // each other's old positions without overwriting a key still waiting to be moved.
                param.keyframes.retain(|k| !from.contains(&k.time) && !to.contains(&k.time));
            }
            param.keyframes.extend(moved.into_iter().map(|(_, k)| k));
            param.keyframes.sort_by_key(|k| k.time);
        }
        Ok(())
    })?;
    Ok(json!({"delta":delta,"keyframes":keys}))
}

/// The hard range of the lane's parameter, as `effects.setParam` checks it (a mask's own parameters have none).
fn hard_range(sequence: &Sequence, lane: &Lane) -> Option<(f64, f64)> {
    if lane.2.is_some() {
        return None;
    }
    let (_, it) = sequence.find_item(ClipId(lane.0))?;
    match it.effects.get(lane.1)?.def()?.param(&lane.3)?.kind {
        ParamKind::Float { min, max, .. } => Some((min, max)),
        _ => None,
    }
}

// NTMapp: after the engine half of upstream's open #5980.
/// `effects.pasteKeyframes`: puts whole keyframes on the parameters named with them, in one edit. A key that is already at the
/// time of a pasted one gives way to it; the parameter's other keys stay.
pub(crate) fn paste_many(s: &mut Session, p: &Value) -> Result<Value> {
    const PASTE: &str = "effects.pasteKeyframes";
    let raw = p.get("keyframes").and_then(Value::as_array).ok_or_else(|| bad(PASTE, "need keyframes"))?;
    if raw.is_empty() || raw.len() > MAX_KEYS {
        return Err(bad(PASTE, "keyframe count must be between 1 and 4096"));
    }
    let pasted: Vec<PastedKey> = serde_json::from_value(Value::Array(raw.clone())).map_err(|_| bad(PASTE, "invalid keyframe"))?;
    let mut keys = Vec::with_capacity(pasted.len());
    let mut lanes: BTreeMap<Lane, Vec<Keyframe>> = BTreeMap::new();
    let mut unique = HashSet::new();
    for PastedKey { clip, effect, param, mask, keyframe } in pasted {
        let key = Key { clip, effect, param, mask, time: keyframe.time };
        if key.param.len() > 256 || !unique.insert(key.clone()) {
            return Err(bad(PASTE, "duplicate or invalid keyframe"));
        }
        lanes.entry((clip, effect, mask, key.param.clone())).or_default().push(keyframe);
        keys.push(key);
    }
    s.edit_sequence("Paste Keyframes", |sequence, _, _| {
        for (lane, pasted) in lanes {
            let range = hard_range(sequence, &lane);
            let param = param_mut(sequence, &lane, PASTE)?;
            for key in &pasted {
                if std::mem::discriminant(&key.value) != std::mem::discriminant(&param.value) {
                    return Err(bad(PASTE, "value has the wrong type"));
                }
                if let (Some((min, max)), ParamValue::Float(x)) = (range, &key.value)
                    && !(min..=max).contains(x)
                {
                    return Err(bad(PASTE, format!("`{}` must be between {min} and {max}, got {x}", lane.3)));
                }
            }
            let times: HashSet<_> = pasted.iter().map(|k| k.time).collect();
            param.keyframes.retain(|k| !times.contains(&k.time));
            param.keyframes.extend(pasted);
            param.keyframes.sort_by_key(|k| k.time);
        }
        Ok(())
    })?;
    Ok(json!({"keyframes": keys}))
}

/// `effects.setInterpolation` given a `keyframes` list: every listed key changes in one undo step,
/// so a menu applies to the whole selection (#1916).
pub(crate) fn interpolate_many(s: &mut Session, p: &Value) -> Result<Value> {
    const SET: &str = "effects.setInterpolation";
    let raw = p.get("keyframes").and_then(Value::as_array).ok_or_else(|| bad(SET, "need keyframes"))?;
    if raw.is_empty() || raw.len() > MAX_KEYS {
        return Err(bad(SET, "keyframe count must be between 1 and 4096"));
    }
    let keys: Vec<Key> = serde_json::from_value(Value::Array(raw.clone())).map_err(|_| bad(SET, "invalid keyframe reference"))?;
    let kind = crate::commands::interpolation_p(p);
    s.edit_sequence("Keyframe Interpolation", |sequence, _, _| {
        for key in &keys {
            let lane = (key.clip, key.effect, key.mask, key.param.clone());
            let param = param_mut(sequence, &lane, SET)?;
            let k = param.keyframes.iter_mut().find(|k| k.time == key.time).ok_or_else(|| bad(SET, "keyframe does not exist"))?;
            k.interp = kind;
        }
        Ok(())
    })?;
    Ok(Value::Null)
}

/// Deletes selected keys across lanes in one edit.
pub(crate) fn delete_many(s: &mut Session, p: &Value) -> Result<Value> {
    let raw = p.get("keyframes").and_then(Value::as_array).ok_or_else(|| bad(DELETE, "need keyframes"))?;
    if raw.is_empty() || raw.len() > MAX_KEYS {
        return Err(bad(DELETE, "keyframe count must be between 1 and 4096"));
    }
    let keys: Vec<Key> = serde_json::from_value(Value::Array(raw.clone())).map_err(|_| bad(DELETE, "invalid keyframe reference"))?;
    let mut unique = HashSet::new();
    if keys.iter().any(|key| key.param.len() > 256 || !unique.insert(key.clone())) {
        return Err(bad(DELETE, "duplicate or invalid keyframe reference"));
    }
    s.edit_sequence("Delete Keyframes", |sequence, _, _| {
        for key in &keys {
            let lane = (key.clip, key.effect, key.mask, key.param.clone());
            let param = param_mut(sequence, &lane, DELETE)?;
            if !param.remove_keyframe_at(key.time) {
                return Err(bad(DELETE, "keyframe does not exist"));
            }
        }
        Ok(())
    })?;
    Ok(json!({"removed": keys.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use filmcraft_project::Interpolation;
    use std::sync::Arc;

    fn fixture() -> (Session, Vec<Value>) {
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let clip = s.active_sequence().unwrap().video_tracks[0].items[0].id;
        let mut keys = Vec::new();
        for (param, seconds) in [("scale", 0.5), ("scale", 1.0), ("rotation", 1.5)] {
            s.execute("playhead.set", json!({"seconds":seconds})).unwrap();
            s.execute("effects.addKeyframe", json!({"clip":clip.0,"effect":"motion","param":param})).unwrap();
            let it = s.active_sequence().unwrap().find_item(clip).unwrap().1;
            let effect = it.effects.iter().position(|e| e.effect == "motion").unwrap();
            keys.push(json!({"clip":clip.0,"effect":effect,"param":param,"time":it.source_time_at(s.playhead()).0}));
        }
        (s, keys)
    }

    fn values(s: &Session, key: &Value) -> Vec<Keyframe> {
        let it = s.active_sequence().unwrap().find_item(ClipId(key["clip"].as_u64().unwrap())).unwrap().1;
        it.effects[key["effect"].as_u64().unwrap() as usize].params[key["param"].as_str().unwrap()].keyframes.clone()
    }

    /// NTMapp: speed keyframes are not played, so no command makes one; those a project holds can go.
    #[test]
    fn time_remapping_takes_no_value_and_no_keyframe() {
        let (mut s, _) = fixture();
        let clip = s.active_sequence().unwrap().video_tracks[0].items[0].id;
        let seq = s.state.active_sequence.unwrap();
        let time = s.active_sequence().unwrap().find_item(clip).unwrap().1.source_in;
        let index = s.active_sequence().unwrap().find_item(clip).unwrap().1.effects.iter().position(|e| e.is_time_remap()).unwrap();
        let speed = json!({"clip": clip.0, "effect": "time_remap", "param": "speed"});
        let with = |more: Value| {
            let mut p = speed.clone();
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            p
        };
        let refused = |s: &mut Session, command: &str, p: Value| {
            let before = (s.project.clone(), s.history.undo.len());
            let error = s.execute(command, p).unwrap_err().to_string();
            assert!(error.contains("not supported yet") && error.contains("clip.speedDuration"), "{command}: {error}");
            assert_eq!((&s.project, s.history.undo.len()), (&before.0, before.1), "{command} changes nothing");
        };
        refused(&mut s, "effects.setParam", with(json!({"value": 50.0})));
        refused(&mut s, "effects.setParam", json!({"clip": clip.0, "effect": index, "param": "speed", "value": 50.0, "keyframe": true}));
        refused(&mut s, "effects.addKeyframe", speed.clone());
        refused(&mut s, "effects.toggleAnimation", speed.clone());

        // an older project
        let param = std::sync::Arc::make_mut(&mut s.project).sequence_mut(seq).unwrap().find_item_mut(clip).unwrap().1;
        param.effects[index].param_mut("speed").unwrap().toggle_animation(time);
        let project = s.project.clone();
        let key = json!({"clip": clip.0, "effect": index, "param": "speed", "time": time.0});
        refused(&mut s, "effects.moveKeyframe", with(json!({"mediaTime": time.0, "to": time.0 + 1})));
        refused(&mut s, "effects.setKeyframe", with(json!({"mediaTime": time.0, "value": 50.0})));
        let delta = s.sequence_rate().tick_of(5).0;
        refused(&mut s, "effects.moveKeyframes", json!({"keyframes": [key], "delta": delta}));
        refused(&mut s, "effects.setInterpolation", json!({"keyframes": [key], "interp": "hold"}));
        let animated = |s: &Session| s.active_sequence().unwrap().find_item(clip).unwrap().1.effects[index].param("speed").unwrap().is_animated();
        for (command, p) in [
            ("effects.deleteKeyframes", json!({"keyframes": [key]})),
            ("effects.deleteKeyframe", with(json!({"mediaTime": time.0}))),
            ("effects.toggleAnimation", speed.clone()),
            ("effects.reset", json!({"clip": clip.0, "index": index})),
        ] {
            s.project = project.clone();
            assert!(animated(&s));
            s.execute(command, p).unwrap();
            assert!(!animated(&s), "{command}");
        }
    }

    #[test]
    fn deleting_keys_across_lanes_is_atomic_and_undoable() {
        let (mut session, keys) = fixture();
        let original = session.project.clone();
        let undo = session.history.undo.len();
        let mut missing = keys[2].clone();
        missing["param"] = json!("missing");
        for request in [json!([keys[0], missing]), json!([keys[0], keys[0]]), json!([])] {
            assert!(session.execute(DELETE, json!({"keyframes": request})).is_err());
            assert!(Arc::ptr_eq(&session.project, &original));
            assert_eq!(session.history.undo.len(), undo);
        }
        session.execute(DELETE, json!({"keyframes": [keys[0], keys[2]]})).unwrap();
        assert_eq!(values(&session, &keys[0]).len(), 1);
        assert!(values(&session, &keys[2]).is_empty());
        assert_eq!(session.history.undo.len(), undo + 1);
        session.undo();
        assert_eq!(serde_json::to_value(&session.project).unwrap(), serde_json::to_value(original).unwrap());
    }

    #[test]
    fn movement_across_lanes_is_atomic_and_one_undo_step() {
        let (mut s, keys) = fixture();
        let project = s.project.clone();
        let before = values(&s, &keys[0]);
        let undo = s.history.undo.len();
        // Scale's first key moves into the second one's old position. Both must survive.
        let delta = before[1].time - before[0].time;
        let result = s.execute(COMMAND, json!({"keyframes":keys,"delta":delta.0})).unwrap();
        let after = values(&s, &keys[0]);
        assert_eq!(after.len(), 2);
        for (old, new) in before.iter().zip(&after) {
            assert_eq!(new.time, old.time + delta);
            assert_eq!(serde_json::to_value(&new.value).unwrap(), serde_json::to_value(&old.value).unwrap());
            assert_eq!(new.interp, old.interp);
            assert_eq!(new.in_influence, old.in_influence);
            assert_eq!(new.out_influence, old.out_influence);
        }
        assert_eq!(result["keyframes"][2]["time"].as_i64().unwrap(), keys[2]["time"].as_i64().unwrap() + delta.0);
        assert_eq!(s.history.undo.len(), undo + 1);
        let moved = serde_json::to_value(&s.project).unwrap();
        s.undo();
        assert_eq!(serde_json::to_value(&s.project).unwrap(), serde_json::to_value(project).unwrap());
        s.redo();
        assert_eq!(serde_json::to_value(&s.project).unwrap(), moved);
    }

    #[test]
    fn bounds_clamp_the_group_without_changing_its_spacing() {
        let (mut s, keys) = fixture();
        let undo = s.history.undo.len();
        let result = s.execute(COMMAND, json!({"keyframes":keys,"delta":i64::MAX})).unwrap();
        let delta = result["delta"].as_i64().unwrap();
        assert!(delta > 0 && delta < i64::MAX);
        for (old, new) in keys.iter().zip(result["keyframes"].as_array().unwrap()) {
            assert_eq!(new["time"].as_i64().unwrap() - old["time"].as_i64().unwrap(), delta);
        }
        assert_eq!(s.history.undo.len(), undo + 1);
        s.execute(COMMAND, json!({"keyframes":result["keyframes"],"delta":i64::MAX})).unwrap();
        assert_eq!(s.history.undo.len(), undo + 1, "a boundary no-op creates no edit");
    }

    #[test]
    fn invalid_references_and_hostile_requests_cannot_make_partial_edits() {
        let (mut s, keys) = fixture();
        let before = s.project.clone();
        let undo = s.history.undo.len();
        let mut invalid = keys[1].clone();
        invalid["param"] = json!("missing");
        for request in [
            json!({"keyframes":[keys[0],invalid],"delta":100}),
            json!({"keyframes":[keys[0],keys[0]],"delta":100}),
            json!({"keyframes":[],"delta":100}),
            json!({"keyframes":vec![keys[0].clone();MAX_KEYS+1],"delta":100}),
            json!({"keyframes":[{"clip":keys[0]["clip"],"effect":u64::MAX,"param":"scale","time":0}],"delta":i64::MIN}),
            json!({"keyframes":keys,"delta":"fast"}),
        ] {
            assert!(s.execute(COMMAND, request).is_err());
            assert!(Arc::ptr_eq(&before, &s.project));
            assert_eq!(s.history.undo.len(), undo);
        }
    }

    #[test]
    fn interpolation_of_listed_keys_across_lanes_is_one_undo_step() {
        const SET: &str = "effects.setInterpolation";
        let (mut s, keys) = fixture();
        let project = s.project.clone();
        let undo = s.history.undo.len();
        s.execute(SET, json!({"keyframes":[keys[0],keys[2]],"interpolation":"hold"})).unwrap();
        let interps = |s: &Session, key: &Value| values(s, key).iter().map(|k| k.interp).collect::<Vec<_>>();
        assert_eq!(interps(&s, &keys[0]), [Interpolation::Hold, Interpolation::Linear], "the unlisted Scale key stays linear");
        assert_eq!(interps(&s, &keys[2]), [Interpolation::Hold]);
        assert_eq!(s.history.undo.len(), undo + 1);
        s.undo();
        assert_eq!(serde_json::to_value(&s.project).unwrap(), serde_json::to_value(&project).unwrap());

        let before = s.project.clone();
        let mut invalid = keys[1].clone();
        invalid["time"] = json!(invalid["time"].as_i64().unwrap() + 1);
        for request in [
            json!({"keyframes":[keys[0],invalid],"interpolation":"hold"}),
            json!({"keyframes":[],"interpolation":"hold"}),
            json!({"keyframes":vec![keys[0].clone();MAX_KEYS+1],"interpolation":"hold"}),
            json!({"keyframes":[{"clip":keys[0]["clip"],"effect":u64::MAX,"param":"scale","time":0}],"interpolation":"hold"}),
            json!({"keyframes":[{"clip":keys[0]["clip"],"effect":0,"param":"scale","mask":3,"time":0}],"interpolation":"hold"}),
            json!({"keyframes":"all","interpolation":"hold"}),
        ] {
            assert!(s.execute(SET, request).is_err());
            assert!(Arc::ptr_eq(&before, &s.project));
        }
    }

    /// Pasted keys keep their value and easing, land on another clip as well as on their own, take the place of a key at
    /// the same time, and go back in one undo. A request that names one bad key changes nothing.
    #[test]
    fn pasting_whole_keys_is_one_edit_on_every_clip_it_names() {
        const PASTE: &str = "effects.pasteKeyframes";
        let (mut s, keys) = fixture();
        let other = s.active_sequence().unwrap().video_tracks[0].items[1].clone();
        let mut key = values(&s, &keys[0])[0].clone();
        (key.value, key.interp, key.out_influence) = (ParamValue::Float(150.0), Interpolation::EaseIn, 0.8);
        let there = json!({"clip": other.id.0, "effect": keys[0]["effect"], "param": "scale", "time": other.source_in.0});
        let paste = |on: &Value, keyframe: &Keyframe| json!({"clip": on["clip"], "effect": on["effect"], "param": on["param"], "keyframe": keyframe});
        let moved = Keyframe { time: other.source_in, ..key.clone() };
        let (project, undo) = (s.project.clone(), s.history.undo.len());

        let reply = s.execute(PASTE, json!({"keyframes": [paste(&keys[0], &key), paste(&there, &moved)]})).unwrap();
        assert_eq!(reply["keyframes"][1]["time"], other.source_in.0);
        assert_eq!(values(&s, &keys[0]).len(), 2, "the key at that time gave way, the other stayed");
        assert_eq!(values(&s, &keys[0])[0], key);
        assert_eq!(values(&s, &there), std::slice::from_ref(&moved));
        assert_eq!(s.history.undo.len(), undo + 1);
        s.undo();
        assert_eq!(serde_json::to_value(&s.project).unwrap(), serde_json::to_value(&project).unwrap());

        let before = s.project.clone();
        let (mut missing, mut wild) = (there.clone(), moved.clone());
        missing["param"] = json!("missing");
        wild.value = ParamValue::Float(1e9);
        for bad in [paste(&missing, &moved), paste(&there, &wild), paste(&there, &Keyframe::new(moved.time, ParamValue::Bool(true))), json!({"clip": 1})] {
            assert!(s.execute(PASTE, json!({"keyframes": [paste(&keys[0], &key), bad]})).is_err());
            assert!(Arc::ptr_eq(&before, &s.project));
        }
        assert!(s.execute(PASTE, json!({"keyframes": [paste(&there, &moved), paste(&there, &moved)]})).is_err(), "one place takes one key");
        assert!(s.execute(PASTE, json!({"keyframes": []})).is_err());
        assert!(Arc::ptr_eq(&before, &s.project));
    }

    #[test]
    fn media_times_follow_clip_speed_and_reverse() {
        for reverse in [false, true] {
            let (mut s, keys) = fixture();
            let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
            s.edit_sequence("test speed", |q, _, _| {
                let it = q.find_item_mut(clip).unwrap().1;
                it.speed = 2.0;
                it.reverse = reverse;
                Ok(())
            })
            .unwrap();
            let delta = Tick::from_seconds_f64(0.1);
            let result = s.execute(COMMAND, json!({"keyframes":keys,"delta":delta.0})).unwrap();
            for (old, new) in keys.iter().zip(result["keyframes"].as_array().unwrap()) {
                let diff = new["time"].as_i64().unwrap() - old["time"].as_i64().unwrap();
                assert_eq!(diff, delta.0 * 2 * if reverse { -1 } else { 1 });
            }
        }
    }

    #[test]
    fn copy_keyframes_preserves_originals_and_creates_duplicates() {
        let (mut s, keys) = fixture();
        let clip = ClipId(keys[0]["clip"].as_u64().unwrap());
        let before_it = s.active_sequence().unwrap().find_item(clip).unwrap().1.clone();
        let scale_before = before_it.effect("motion").unwrap().param("scale").unwrap().keyframes.clone();
        assert_eq!(scale_before.len(), 2);

        let delta = Tick::from_seconds_f64(0.2);
        let result = s.execute(COMMAND, json!({"keyframes": keys[..2], "delta": delta.0, "copy": true})).unwrap();
        assert_eq!(result["delta"], delta.0);

        let after_it = s.active_sequence().unwrap().find_item(clip).unwrap().1.clone();
        let scale_after = after_it.effect("motion").unwrap().param("scale").unwrap().keyframes.clone();
        assert_eq!(scale_after.len(), 4, "both originals and copied keyframes are present");

        for orig in &scale_before {
            assert!(scale_after.iter().any(|k| k.time == orig.time && k.value == orig.value));
        }
        for orig in &scale_before {
            assert!(scale_after.iter().any(|k| k.time == orig.time + delta && k.value == orig.value));
        }

        s.execute("edit.undo", json!({})).unwrap();
        let undone_it = s.active_sequence().unwrap().find_item(clip).unwrap().1.clone();
        let scale_undone = undone_it.effect("motion").unwrap().param("scale").unwrap().keyframes.clone();
        assert_eq!(scale_undone, scale_before);
    }
}
