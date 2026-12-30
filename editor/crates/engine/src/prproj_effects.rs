//! NTMapp: the effects on the clips of a Premiere Pro project (`.prproj`).
//!
//! `craft-prproj` reads the timeline, Lumetri and the sound levels. This reads the rest of what a
//! clip carries in the project XML: Motion, Opacity with its blend mode, Scale to Frame Size, and
//! the effects of its component chain with their settings, keyframes and masks. The effects and
//! their controls are mapped as those of an effect preset are ([`crate::prfpset`]), which stores
//! the same components.
//!
//! What has no counterpart is left out and named in the import's report. Nothing is guessed: an
//! effect whose mask cannot be read is put on the clip switched off, since without the mask it would
//! change the whole picture.
//!
//! Where the layout comes from: `craft-prproj`'s format notes, and the sample projects of
//! `Pouf/py-premiere` (MIT) at `726283686e`, each named where it is used. The file is untrusted:
//! references are followed one step at a time and every list is bounded by the document.

use std::cell::Cell;
use std::collections::HashMap;

use filmcraft_geom::{Affine, Vec2};
use filmcraft_interchange::{PremiereClips, Report};
use filmcraft_project::effect::{EffectKind, TRACK_CHOICES};
use filmcraft_project::mask::{MaskPath, MaskVertex, mask_param_defs};
use filmcraft_project::{EffectInstance, ItemId, ItemKind, Keyframe, Mask, Param, ParamKind, ParamValue, Project, TrackItem, TrackKind, find_effect};
use filmcraft_time::Tick;
use roxmltree::{Document, Node, ParsingOptions};

use crate::prfpset::{
    CHANGES, Objects, Origin, RawParam, child_text, component_display_name, parse_bool, parse_component, parse_param, resolve_effect, unsupported_name,
};

/// As many nodes as `craft-prproj` accepts.
const MAX_NODES: u32 = 16_000_000;
/// How much one import reads from its clips, counted in components, their controls, keyframes and mask
/// points: a small file can name one component any number of times. (16 000 clips with Motion,
/// Opacity and an effect each come to a quarter of it.)
const MAX_WORK: usize = 2_000_000;
/// The most masks on one effect.
const MAX_MASKS: usize = 64;
/// The most points one mask path may have.
const MAX_POINTS: usize = 10_000;

const MASK: &str = "AE.ADBE AEMask2";

/// Put on the clips of a freshly read project the effects they have in its XML. `clips` says which
/// object of the document each clip is.
pub(crate) fn carry(xml: &str, clips: &PremiereClips, project: &mut Project, report: &mut Report) {
    // `craft-prproj` has read this very text, so it parses.
    let Ok(doc) = Document::parse_with_options(xml, ParsingOptions { nodes_limit: MAX_NODES, ..Default::default() }) else {
        report.warn("the effects on the clips could not be read");
        return;
    };
    let source = Source::index(&doc);
    let sequences: Vec<ItemId> = project.items.values().filter(|i| matches!(i.kind, ItemKind::Sequence(_))).map(|i| i.id).collect();
    for id in sequences {
        let Some(sequence) = project.sequence(id) else { continue };
        let frame = Vec2::new(f64::from(sequence.settings.width), f64::from(sequence.settings.height));
        let sizes: HashMap<ItemId, Vec2> = sequence
            .all_tracks()
            .flat_map(|t| &t.items)
            .filter_map(|c| project.source_size(c.item).map(|(w, h)| (c.item, Vec2::new(f64::from(w), f64::from(h)))))
            .collect();
        let Some(sequence) = project.sequence_mut(id) else { continue };
        for track in sequence.all_tracks_mut() {
            let kind = track.kind;
            for clip in &mut track.items {
                let Some(item) = clips.get(&clip.id).and_then(|object| source.objects.get(object.as_str())).copied() else { continue };
                match kind {
                    TrackKind::Video => {
                        let size = stored_size(item).or_else(|| sizes.get(&clip.item).copied()).unwrap_or(frame);
                        source.picture(item, clip, frame, size, report);
                    }
                    TrackKind::Audio => source.sound(item, clip, report),
                }
            }
        }
    }
    if source.left.get() == 0 {
        report.warn("the project has more effects than can be carried; the last ones were left out");
    }
}

type Object<'a> = Node<'a, 'a>;

/// The document's objects, and what of them is shared.
struct Source<'a> {
    objects: Objects<'a, 'a>,
    /// Objects by `ObjectUID` (master clips).
    shared: Objects<'a, 'a>,
    /// Base64 data by its `BinaryHash`: only the first element with a hash holds the data.
    data: HashMap<&'a str, &'a str>,
    /// What is left of [`MAX_WORK`].
    left: Cell<usize>,
}

fn children<'a>(node: Object<'a>, tag: &'static str) -> impl Iterator<Item = Object<'a>> {
    node.children().filter(move |n| n.has_tag_name(tag))
}

/// The size of the picture a clip plays, as the clip stores it (`FrameRect`: `0,0,1920,1080`). It is a
/// copy of the media's, or for a graphic template the size it is drawn at (py-premiere, MIT,
/// `src/py_premiere/models/track.py`), so it comes before what is known of the media.
fn stored_size(item: Node<'_, '_>) -> Option<Vec2> {
    let text = child_text(item, "FrameRect")?;
    let mut sides = text.split(',').map(|s| s.trim().parse::<f64>().ok());
    let (x0, y0, x1, y1) = (sides.next()??, sides.next()??, sides.next()??, sides.next()??);
    let size = Vec2::new(x1 - x0, y1 - y0);
    let side = 1.0..=100_000.0;
    (side.contains(&size.x) && side.contains(&size.y)).then_some(size)
}

fn match_name(component: Node<'_, '_>) -> String {
    child_text(component, "MatchName").or_else(|| child_text(component, "FilterMatchName")).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// How many keyframes an effect has.
fn keyframes(effect: &EffectInstance) -> usize {
    effect.params.values().map(|p| p.keyframes.len()).sum()
}

fn is_off(component: Node<'_, '_>) -> bool {
    component.descendants().find(|n| n.has_tag_name("Bypass")).and_then(|n| n.text()).is_some_and(parse_bool)
}

impl<'a> Source<'a> {
    fn index(doc: &'a Document<'a>) -> Self {
        let mut source = Source { objects: HashMap::new(), shared: HashMap::new(), data: HashMap::new(), left: Cell::new(MAX_WORK) };
        for node in doc.root_element().children() {
            if let Some(id) = node.attribute("ObjectID") {
                source.objects.insert(id, node);
            }
            if let Some(id) = node.attribute("ObjectUID") {
                source.shared.insert(id, node);
            }
        }
        for node in doc.descendants() {
            if let Some(hash) = node.attribute("BinaryHash")
                && let Some(text) = node.text().map(str::trim).filter(|t| !t.is_empty())
            {
                source.data.entry(hash).or_insert(text);
            }
        }
        source
    }

    /// The object that `node`'s child `tag` refers to.
    fn referred(&self, node: Object<'a>, tag: &'static str) -> Option<Object<'a>> {
        self.object(node.descendants().find(|n| n.has_tag_name(tag))?)
    }

    fn object(&self, reference: Object<'a>) -> Option<Object<'a>> {
        match reference.attribute("ObjectRef") {
            Some(id) => self.objects.get(id).copied(),
            None => self.shared.get(reference.attribute("ObjectURef")?).copied(),
        }
    }

    /// Take `work` from what is left; whether it was enough.
    fn spend(&self, work: usize) -> bool {
        let left = self.left.get().saturating_sub(work);
        self.left.set(left);
        left > 0
    }

    /// The components of a chain, in the order they are applied.
    fn chain(&self, chain: Option<Object<'a>>) -> Vec<Object<'a>> {
        let Some(chain) = chain else { return Vec::new() };
        let components = chain.descendants().filter(|n| n.has_tag_name("Component")).filter_map(|c| self.object(c));
        components.take_while(|c| self.spend(1 + c.descendants().filter(|n| n.has_tag_name("Param")).count())).collect()
    }

    /// The controls of a component with their places in it.
    fn controls(&self, component: Object<'a>) -> Vec<(i32, RawParam)> {
        let Some(params) = component.descendants().find(|n| n.has_tag_name("Params")) else { return Vec::new() };
        children(params, "Param")
            .enumerate()
            .filter_map(|(at, p)| {
                let raw = RawParam::read(self.object(p)?)?;
                // projects that After Effects writes number every control -1; they are in the order of the numbers
                let id = if raw.id == -1 { i32::try_from(at).ok()?.checked_add(1)? } else { raw.id };
                Some((id, raw))
            })
            .collect()
    }

    /// Everything a video clip carries.
    fn picture(&self, item: Object<'a>, clip: &mut TrackItem, frame: Vec2, size: Vec2, report: &mut Report) {
        let played = self.referred(item, "SubClip").and_then(|sub| self.referred(sub, "Clip"));
        if let Some(played) = played {
            // seen on a master clip in `70_scale_to_frame.prproj`; a clip placed from it is a copy
            clip.scale_to_frame |= child_text(played, "ScaleToFramePolicy").is_some_and(|s| s.trim() == "1");
            if played.descendants().any(|n| n.has_tag_name("TimeRemapping")) {
                report.warn("the speed changes inside a clip (time remapping) were left out: it plays at one speed");
            }
            // py-premiere (MIT) names the switch; what its in and out points then count from is not known
            if played.descendants().any(|n| n.has_tag_name("PlayBackwards") && n.text().is_some_and(parse_bool)) {
                report.warn("a clip that plays backwards came playing forwards: turn on Reverse Speed in its Speed/Duration and check its part of the footage");
            }
        }
        // Lumetri came with the clip, in the order of the chain
        let (own, mut graded): (Vec<_>, Vec<_>) = std::mem::take(&mut clip.effects).into_iter().partition(|e| e.def().is_none_or(|d| d.intrinsic));
        clip.effects = own.into();
        graded.reverse();
        let master = self.referred(item, "SubClip").and_then(|sub| self.referred(sub, "MasterClip")).and_then(|m| self.referred(m, "VideoComponentChain"));
        let owned = item.descendants().find(|n| n.has_tag_name("ComponentOwner")).and_then(|n| self.referred(n, "Components"));
        let mut crop = None;
        let (master, owned) = (self.chain(master), self.chain(owned));
        for (component, on_master) in master.into_iter().map(|c| (c, true)).chain(owned.into_iter().map(|c| (c, false))) {
            let name = match_name(component);
            match name.strip_prefix("AE.").unwrap_or(&name) {
                "ADBE Motion" => crop = self.motion(component, clip, frame, size, report),
                "ADBE Opacity" => self.opacity(component, clip, size, report),
                // `craft-prproj` reads, and names in the report, only the clip's own
                "ADBE Lumetri" if on_master => {}
                "ADBE Lumetri" => {
                    if let Some(mut effect) = graded.pop() {
                        self.mask(component, "Lumetri Color", &mut effect, size, report);
                        clip.effects.push(effect);
                    }
                }
                // the layers of a graphic, which has its own note
                "ADBE Text" | "ADBE Shape" => {}
                _ => self.effect(component, &name, clip, EffectKind::Video, size, report),
            }
        }
        graded.reverse();
        clip.effects.extend(graded);
        // Motion's own crop cuts what Motion moves: the picture as the effects leave it
        clip.effects.extend(crop);
        let selection = children(item, "SelectionComponents").next().and_then(|n| self.object(n));
        let masks: Vec<_> = self.chain(selection);
        if !masks.is_empty()
            && let Some(opacity) = clip.effect_mut("opacity")
        {
            self.put_masks(&masks, "Opacity", opacity, size, report);
        }
    }

    /// What a sound clip carries beside its levels.
    fn sound(&self, item: Object<'a>, clip: &mut TrackItem, report: &mut Report) {
        let owned = item.descendants().find(|n| n.has_tag_name("ComponentOwner")).and_then(|n| self.referred(n, "Components"));
        for component in self.chain(owned) {
            let name = match_name(component);
            if !name.starts_with("Internal Volume") && !name.starts_with("Internal Channel Volume") {
                self.effect(component, &name, clip, EffectKind::Audio, Vec2::ZERO, report);
            }
        }
    }

    /// An effect that a user has put on the clip.
    fn effect(&self, component: Object<'a>, name: &str, clip: &mut TrackItem, kind: EffectKind, size: Vec2, report: &mut Report) {
        let display = component_display_name(component).unwrap_or_default();
        let shown = if display.is_empty() { unsupported_name(name, "") } else { display.clone() };
        let found = resolve_effect(name, &display, &[kind]).filter(|id| find_effect(id).is_some_and(|d| !d.intrinsic));
        let origin = Origin { time: 0, size, clip: true };
        let Some((mut effect, dropped)) = found.and_then(|id| parse_component(id, name, component, origin, &self.objects).ok()) else {
            report.warn(format!("effect {} has no counterpart here and was left out", unsupported_name(name, &display)));
            return;
        };
        if !self.spend(keyframes(&effect)) {
            return;
        }
        for control in dropped {
            report.info(format!("effect {shown}: its setting \"{control}\" has no counterpart here and was left out"));
        }
        // How a project numbers the tracks is not known: none is better than the wrong one.
        for def in effect.def().into_iter().flat_map(|d| &d.params).filter(|p| p.kind == ParamKind::Choice(TRACK_CHOICES)) {
            effect.params.insert(def.id.to_string(), Param::new(def.default.clone()));
            report.warn(format!("effect {shown}: choose its track again (\"{}\" in Effect Controls)", def.label));
        }
        if effect.effect == "warp_stabilizer" {
            report.info(format!("effect {shown}: press Stabilize in Effect Controls to analyse the clip here"));
        }
        self.mask(component, &shown, &mut effect, size, report);
        clip.effects.push(effect);
    }

    /// Motion, and the crop it can hold as an effect of its own.
    fn motion(&self, component: Object<'a>, clip: &mut TrackItem, frame: Vec2, size: Vec2, report: &mut Report) -> Option<EffectInstance> {
        let (def, crop) = (find_effect("motion")?, find_effect("crop")?);
        let mut cropped = crop.instance();
        let mut crops = false;
        let motion = clip.effect_mut("motion")?;
        motion.enabled = !is_off(component);
        for (id, raw) in self.controls(component) {
            let (target, def) = match id {
                1 => ("position", def),
                2 => ("scale", def),
                3 => ("scale_width", def),
                4 => ("uniform_scale", def),
                5 => ("rotation", def),
                6 => ("anchor", def),
                7 => ("anti_flicker", def),
                8 => ("left", crop),
                9 => ("top", crop),
                10 => ("right", crop),
                11 => ("bottom", crop),
                _ => continue,
            };
            let Some(control) = def.param(target) else { continue };
            // the middle is what a clip without the setting has, also once its media is found to have another size
            let middle = matches!(id, 1 | 6) && !raw.is_animated() && raw.static_value().is_none_or(|v| matches!(v.trim(), "0.5:0.5" | ""));
            if middle {
                continue;
            }
            // the position is one in the sequence's frame, every other point one in the clip's picture
            let origin = Origin { time: 0, size: if id == 1 { frame } else { size }, clip: true };
            let Some(value) = parse_param(control, def.id, id, &raw, origin) else { continue };
            if (8..=11).contains(&id) {
                crops |= !value.keyframes.is_empty() || value.value.as_f64().is_some_and(|v| v > 0.0);
                cropped.params.insert(target.to_string(), value);
            } else {
                if matches!(id, 2 | 3) && raw.static_value().is_some_and(|v| v.trim().starts_with('-')) {
                    report.warn("a clip that is mirrored by a negative scale could not be carried so; its scale is at the lowest value");
                }
                motion.params.insert(target.to_string(), value);
            }
        }
        cropped.enabled = motion.enabled;
        crops.then_some(cropped)
    }

    /// Opacity with its blend mode and masks.
    fn opacity(&self, component: Object<'a>, clip: &mut TrackItem, size: Vec2, report: &mut Report) {
        let origin = Origin { time: 0, size, clip: true };
        let Ok((mut effect, dropped)) = parse_component("opacity", "AE.ADBE Opacity", component, origin, &self.objects) else { return };
        if !self.spend(keyframes(&effect)) {
            return;
        }
        if dropped.iter().any(|control| control.ends_with(CHANGES)) {
            report.warn("a blend mode that changes over time keeps its first one");
        }
        self.mask(component, "Opacity", &mut effect, size, report);
        if let Some(own) = clip.effect_mut("opacity") {
            *own = effect;
        }
    }

    /// The masks a component has.
    fn mask(&self, component: Object<'a>, name: &str, effect: &mut EffectInstance, size: Vec2, report: &mut Report) {
        let Some(list) = children(component, "SubComponents").next() else { return };
        let masks: Vec<_> = children(list, "SubComponent").filter_map(|n| self.object(n)).collect();
        self.put_masks(&masks, name, effect, size, report);
    }

    fn put_masks(&self, masks: &[Object<'a>], name: &str, effect: &mut EffectInstance, size: Vec2, report: &mut Report) {
        for (at, mask) in masks.iter().take(MAX_MASKS).enumerate() {
            match self.read_mask(*mask, at + 1, size, report) {
                Ok(Some(mask)) => effect.masks.push(mask),
                // a mask with no shape drawn yet covers nothing and changes nothing
                Ok(None) => {}
                Err(()) if effect.effect == "opacity" => report.warn("a mask on a clip's opacity could not be read and was left out"),
                Err(()) => {
                    effect.enabled = false;
                    report.warn(format!("effect {name}: its mask could not be read, so the effect is on the clip but switched off"));
                }
            }
        }
    }

    /// One mask (`26_effect_mask.prproj`, `76_two_masks.prproj`): `None` when no shape is drawn.
    fn read_mask(&self, mask: Object<'a>, number: usize, size: Vec2, report: &mut Report) -> Result<Option<Mask>, ()> {
        if match_name(mask) != MASK {
            return Err(());
        }
        let params = mask.descendants().find(|n| n.has_tag_name("Params")).ok_or(())?;
        let shape =
            children(params, "Param").filter_map(|p| self.object(p)).find(|p| child_text(*p, "ParameterID").is_some_and(|id| id.trim() == "7")).ok_or(())?;
        let stored = children(shape, "StartKeyframeValue").next().ok_or(())?;
        let text = match stored.text().map(str::trim).filter(|t| !t.is_empty()) {
            Some(text) => text,
            None => stored.attribute("BinaryHash").and_then(|hash| self.data.get(hash)).copied().ok_or(())?,
        };
        let bytes = filmcraft_project::gtemplate::base64_decode(&text.split_whitespace().collect::<String>()).ok_or(())?;
        let Some(path) = read_path(&bytes, size)? else { return Ok(None) };
        if children(shape, "Keyframes").next().is_some_and(|k| k.text().is_some_and(|t| !t.trim().is_empty())) {
            report.warn("a mask whose shape changes over time keeps its first shape");
        }
        let mut out = Mask::new(format!("Mask ({number})"), path.clone());
        let mut place = Place::default();
        let origin = Origin { time: 0, size, clip: true };
        for (id, raw) in self.controls(mask) {
            let own = |target: &str| mask_param_defs().iter().find(|d| d.id == target).and_then(|d| parse_param(d, "mask", id, &raw, origin));
            let float = |target: &str| find_effect("motion").and_then(|d| d.param(target)).and_then(|d| parse_param(d, "mask", id, &raw, origin));
            match id {
                9 => place.position = float("position"),
                10 => place.anchor = float("position"),
                12 => place.rotation = float("rotation"),
                26 => place.height = float("scale"),
                27 => place.width = float("scale"),
                14 => out.feather = own("feather").unwrap_or(out.feather),
                15 => out.opacity = own("opacity").unwrap_or(out.opacity),
                16 => out.expansion = own("expansion").unwrap_or(out.expansion),
                // the switch that follows Expansion, without a name in the file
                17 => out.inverted = raw.static_value().is_some_and(parse_bool),
                21 if raw.static_value().is_some_and(|v| !matches!(v.trim(), "0" | "")) => {
                    report.warn("a mask that is not added to the others was carried as one that is");
                }
                _ => {}
            }
        }
        if !self.spend(path.vertices.len() * (1 + place.times().len())) {
            return Err(());
        }
        out.path = place.apply(&path);
        Ok(Some(out))
    }
}

/// Where a mask's shape is put: it is stored as drawn, and moved, scaled and turned about its anchor.
#[derive(Default)]
struct Place {
    position: Option<Param>,
    anchor: Option<Param>,
    rotation: Option<Param>,
    width: Option<Param>,
    height: Option<Param>,
}

impl Place {
    fn at(&self, path: &MaskPath, t: Tick) -> MaskPath {
        let point = |p: &Option<Param>| p.as_ref().map(|p| p.vec2_at(t)).filter(|v| v.x.is_finite() && v.y.is_finite());
        let number = |p: &Option<Param>, default: f64| p.as_ref().map_or(default, |p| p.f64_at(t));
        let (Some(position), Some(anchor)) = (point(&self.position), point(&self.anchor)) else { return path.clone() };
        let scale = Vec2::new(number(&self.width, 100.0) / 100.0, number(&self.height, 100.0) / 100.0);
        path.transformed(&Affine::motion(position, scale, number(&self.rotation, 0.0), anchor))
    }

    /// The keyframes of the placing, one for each time that has any.
    fn times(&self) -> Vec<(Tick, &Keyframe)> {
        let all = [&self.position, &self.anchor, &self.rotation, &self.width, &self.height];
        let mut keys: Vec<(Tick, &Keyframe)> = all.into_iter().flatten().flat_map(|p| p.keyframes.iter().map(|k| (k.time, k))).collect();
        keys.sort_by_key(|(time, _)| *time);
        keys.dedup_by_key(|(time, _)| *time);
        keys
    }

    /// The shape where it is put, with a keyframe at each time the placing has one.
    fn apply(&self, path: &MaskPath) -> Param {
        let keys = self.times();
        let first = keys.first().map_or(Tick::ZERO, |(time, _)| *time);
        let mut out = Param::new(ParamValue::Path(self.at(path, first)));
        out.keyframes = keys.into_iter().map(|(time, k)| Keyframe { value: ParamValue::Path(self.at(path, time)), ..k.clone() }).collect();
        out
    }
}

/// A mask's shape in the pixels of a picture of `size`. As `76_two_masks.prproj` has it, numbers
/// little-endian: version 2; how many shapes; four unknown bytes; a zero byte; 2; how many points;
/// then per point whether it is smooth, and the point with the ends of its two handles, each as
/// fractions of the picture; last a byte that is 1. `None` for no shape.
fn read_path(bytes: &[u8], size: Vec2) -> Result<Option<MaskPath>, ()> {
    let int = |at: usize| bytes.get(at..at.checked_add(4)?).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
    let float = |at: usize| int(at).map(|v| f64::from(f32::from_bits(v))).filter(|v| v.is_finite() && v.abs() <= 1000.0);
    let point = |at: usize| Some(Vec2::new(float(at)? * size.x, float(at + 4)? * size.y));
    match (int(0), int(4)) {
        (Some(2), Some(0)) => return Ok(None),
        (Some(2), Some(1)) => {}
        _ => return Err(()),
    }
    let count = int(17).and_then(|n| usize::try_from(n).ok()).filter(|n| (3..=MAX_POINTS).contains(n)).ok_or(())?;
    if int(13) != Some(2) || bytes.len() != 21 + count * 28 + 1 {
        return Err(());
    }
    let vertex = |i: usize| {
        let at = 21 + i * 28 + 4;
        let p = point(at)?;
        Some(MaskVertex { p, t_in: point(at + 8)? - p, t_out: point(at + 16)? - p })
    };
    let vertices = (0..count).map(vertex).collect::<Option<Vec<_>>>().ok_or(())?;
    Ok(Some(MaskPath { vertices, closed: true }))
}
