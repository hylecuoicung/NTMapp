//! Each case asks what a saved and reopened PSD holds, and that [`losses`] says the same.

use std::sync::Arc;

use photocraft_doc::effects::{Effect, FxCommon};
use photocraft_doc::text::TextShape;
use photocraft_doc::vector::{Path, Subpath};
use photocraft_doc::{Affine, BlendMode, Color, ColorMode, SampleType, Size, SmartFilter, TextLayer};
use serde_json::json;

use super::*;

fn document() -> Document {
    Document::new("losses", Size::new(8, 8), ColorMode::Rgb, SampleType::U8)
}

/// `doc` as its PSD opens again.
fn reopened(doc: &Document) -> Document {
    let saved = crate::export(doc, "x.psd", &crate::ExportOptions::default()).unwrap();
    crate::import("x.psd", &saved.bytes).unwrap().document
}

fn lost(doc: &Document) -> Vec<String> {
    losses(doc, &|command| format!("<{command}>"))
}

fn filter(command: &str, params: serde_json::Value, blend: BlendMode) -> SmartFilter {
    SmartFilter { command: command.into(), params, blend, opacity: 1.0, visible: true }
}

/// A smart object with one filter, its contents a layered document.
fn filtered(filter: SmartFilter) -> Layer {
    let mut contents = document();
    contents.layers.push(Layer::raster("contents", contents.pixel_format()));
    let bytes = photocraft_format::save_to_bytes(&contents, &Default::default()).unwrap();
    let source = SmartSource::Embedded { file_name: "contents.pcraft".into(), bytes: Arc::new(bytes) };
    let mut sm = SmartObject::new(source, Affine::IDENTITY, Some(photocraft_doc::Surface::new(contents.pixel_format())));
    sm.smart_filters.push(filter);
    Layer::new("Art", LayerContent::Smart(sm))
}

fn filters(layer: &Layer) -> &[SmartFilter] {
    let LayerContent::Smart(sm) = &layer.content else { panic!("the smart object itself is kept") };
    &sm.smart_filters
}

/// Every blend mode in `doc`: of its layers, of their effects and of their smart filters.
fn blends(doc: &Document) -> Vec<BlendMode> {
    let mut found = Vec::new();
    for (_, _, l) in doc.walk() {
        found.push(l.blend);
        found.extend(l.effects.items.iter().flat_map(effect_blends).flatten());
        if let LayerContent::Smart(sm) = &l.content {
            found.extend(sm.smart_filters.iter().map(|f| f.blend));
        }
    }
    found
}

#[test]
fn a_blend_mode_is_lost_when_the_psd_opens_with_another() {
    for mode in BlendMode::layer_modes() {
        let mut doc = document();
        let mut paint = Layer::raster("Paint", doc.pixel_format());
        paint.blend = mode;
        let mut hidden = Layer::group("Hidden", vec![paint]);
        hidden.visible = false;
        doc.layers.push(hidden);
        let mut styled = Layer::raster("Styled", doc.pixel_format());
        styled.effects.enabled = true;
        styled.effects.items.push(Effect::ColorOverlay { common: FxCommon::new(mode, 1.0), color: Color::BLACK });
        doc.layers.push(styled);
        doc.layers.push(filtered(filter("filter.blur.gaussianBlur", json!({"radius": 2.0}), mode)));

        let back = reopened(&doc);
        let (lost, kept) = (lost(&doc), blends(&back) == blends(&doc));
        assert_eq!(lost.is_empty(), kept, "{}: {lost:?}", mode.label());
        let named = |layer: &str| lost.iter().any(|l| l.contains(layer) && l.contains(mode.label()));
        assert!(kept || ["Paint", "Styled"].into_iter().all(named), "{}: {lost:?}", mode.label());
        assert_eq!(kept, mode.has_psd_equivalent(), "{}", mode.label());
        // NTMapp: a smart filter's is kept beside what PSD can say of it (`own_filters`).
        assert!(!named("Art") && filters(&back.layers[2]).iter().all(|f| f.blend == mode), "{}: {lost:?}", mode.label());
    }
}

/// NTMapp: also a filter PSD has no form for is there again, unless its settings are too large for our own block.
#[test]
fn a_smart_filter_is_lost_when_the_psd_opens_without_it() {
    let masked = json!({"exposure": 0.5, "masks": [{"shape": "linear", "exposure": 1.0}]});
    for (command, params, holds) in [
        ("filter.blur.gaussianBlur", json!({"radius": 2.0}), true),
        ("filter.cameraRaw", json!({"exposure": 0.5, "encodingGamma": 1.8}), true),
        ("filter.cameraRaw", masked.clone(), true),
        ("filter.smoothSkin", json!({"amount": 60}), true),
        ("image.adjustments.vibrance", json!({"vibrance": 20}), true),
        ("filter.smoothSkin", json!({"note": "x".repeat(17 << 20)}), false),
    ] {
        let mut doc = document();
        doc.layers.push(filtered(filter(command, params.clone(), BlendMode::Normal)));
        let back = reopened(&doc);
        assert_eq!(filters(&back.layers[0]).iter().any(|f| f.command == command), holds, "{command}");
        if [&json!({"amount": 60}), &masked].contains(&&params) {
            assert_eq!(filters(&back.layers[0])[0].params, params, "{command}");
        }
        let lost = lost(&doc);
        assert_eq!(lost.is_empty(), holds, "{command}: {lost:?}");
        // The list says which filter, by the name it was given.
        assert!(holds || lost.iter().any(|l| l.contains("Art") && l.contains(&format!("<{command}>"))), "{lost:?}");
        assert!(super::losses(&back, &str::to_owned).is_empty(), "{command}: an opened PSD holds what came from it");
    }
}

#[test]
fn stack_modes_video_frames_and_data_sets_are_lost() {
    let plain = |doc: &Document| {
        let back = reopened(doc);
        assert!(lost(&back).is_empty(), "an opened PSD holds what came from it");
        back
    };
    let mut doc = document();
    let mut stacked = filtered(filter("filter.blur.gaussianBlur", json!({"radius": 2.0}), BlendMode::Normal));
    doc.layers.push(stacked.clone());
    assert!(lost(&doc).is_empty(), "{:?}", lost(&doc));
    let LayerContent::Smart(sm) = &mut stacked.content else { panic!("made as a smart object") };
    sm.stack_mode = Some(photocraft_doc::StackMode::Median);
    let mut doc = document();
    doc.layers.push(stacked);
    assert!(lost(&doc).iter().any(|l| l.contains("Art") && l.contains("Stack Mode")), "{:?}", lost(&doc));
    assert!(matches!(&plain(&doc).layers[0].content, LayerContent::Smart(sm) if sm.stack_mode.is_none()));

    for (frames, holds) in [(1, true), (3, false)] {
        let mut doc = document();
        let mut clip = Layer::raster("Clip", doc.pixel_format());
        let frame = photocraft_doc::Surface::new(doc.pixel_format());
        clip.video = Some(photocraft_doc::VideoData::new(vec![frame; frames], 25.0));
        doc.layers.push(clip);
        assert_eq!(lost(&doc).is_empty(), holds, "{:?}", lost(&doc));
        assert!(plain(&doc).layers[0].video.is_none());
    }

    let mut doc = document();
    let name = Layer::raster("Name", doc.pixel_format());
    let def = photocraft_doc::VariableDef { name: "shown".into(), layer: name.id, kind: photocraft_doc::VarKind::Visibility };
    doc.layers.push(name);
    doc.variables.defs.push(def);
    assert!(lost(&doc).iter().any(|l| l.contains("data sets")), "{:?}", lost(&doc));
    assert!(plain(&doc).variables.defs.is_empty());
}

#[test]
fn an_adjustment_is_lost_only_when_the_psd_opens_without_it() {
    // Every Color Lookup layer made here is tetrahedral, which PSD can't say. The layer stays, so
    // that alone must not turn a save away.
    let identity = (0..8).flat_map(|i| [i & 1, (i >> 1) & 1, (i >> 2) & 1]).map(|v| v as f32).collect();
    let look = Adjustment::ColorLookup { name: "look".into(), lut: Some(Arc::new(identity)), size: 2, tetrahedral: true, dither: true, source: None };
    let unknown = |key: &str| Adjustment::Unsupported { psd_key: key.into(), raw: vec![1, 2, 3, 4].into() };
    for (adjustment, holds) in [(look, true), (unknown("zzzz"), true), (unknown("no key"), false)] {
        let mut doc = document();
        doc.layers.push(Layer::new("Look", LayerContent::Adjustment(adjustment)));
        assert_eq!(matches!(reopened(&doc).layers[0].content, LayerContent::Adjustment(_)), holds);
        assert_eq!(lost(&doc).is_empty(), holds, "{:?}", lost(&doc));
    }
}

/// A click with the Type tool in a shape makes type that fills it. It stays editable type in the
/// PSD, in the shape's box, so an ordinary picture with such a label still saves in place.
#[test]
fn type_in_a_shape_stays_type_and_is_no_loss() {
    let label = Path::new(vec![Subpath::polygon(&[(0.0, 0.0), (60.0, 0.0), (60.0, 30.0), (0.0, 30.0)])]);
    let mut doc = document();
    let shape = TextShape::Area { path: label };
    doc.layers.push(Layer::new("Label", LayerContent::Text(TextLayer { text: "words".into(), shape, ..Default::default() })));
    let back = reopened(&doc);
    assert!(matches!(&back.layers[0].content, LayerContent::Text(t) if t.text == "words"), "{:?}", back.layers[0].content);
    assert!(lost(&doc).is_empty(), "{:?}", lost(&doc));
}

/// NTMapp: a `.pcraft` a smart object embeds is written by the same writer, so what it leaves out there is lost too.
#[test]
fn a_stack_mode_inside_a_smart_object_is_lost() {
    let blur = || filtered(filter("filter.blur.gaussianBlur", json!({"radius": 2.0}), BlendMode::Normal));
    let inside = |layer: Layer, name: &str| {
        let mut contents = document();
        contents.layers.push(Layer::group("Group", vec![layer]));
        let bytes = photocraft_format::save_to_bytes(&contents, &Default::default()).unwrap();
        let source = SmartSource::Embedded { file_name: format!("{name}.pcraft"), bytes: Arc::new(bytes) };
        Layer::new(name, LayerContent::Smart(SmartObject::new(source, Affine::IDENTITY, Some(photocraft_doc::Surface::new(contents.pixel_format())))))
    };
    let of = |layer: Layer| {
        let mut doc = document();
        doc.layers.push(layer);
        lost(&doc)
    };
    assert!(of(inside(inside(blur(), "Middle"), "Outer")).is_empty(), "an ordinary one keeps everything");
    let mut stacked = blur();
    let LayerContent::Smart(sm) = &mut stacked.content else { panic!("made as a smart object") };
    sm.stack_mode = Some(photocraft_doc::StackMode::Median);
    assert_eq!(of(inside(stacked.clone(), "Outer")), [r#"smart object "Outer": layer "Art": its Stack Mode"#]);
    assert_eq!(of(inside(inside(stacked, "Middle"), "Outer")), [r#"smart object "Outer": smart object "Middle": layer "Art": its Stack Mode"#]);

    let mut contents = document();
    let name = Layer::raster("Name", contents.pixel_format());
    contents.variables.defs.push(photocraft_doc::VariableDef { name: "shown".into(), layer: name.id, kind: photocraft_doc::VarKind::Visibility });
    contents.layers.push(name);
    let bytes = photocraft_format::save_to_bytes(&contents, &Default::default()).unwrap();
    let source = SmartSource::Embedded { file_name: "Card.pcraft".into(), bytes: Arc::new(bytes) };
    let card = Layer::new("Card", LayerContent::Smart(SmartObject::new(source, Affine::IDENTITY, None)));
    assert_eq!(of(card), [r#"smart object "Card": the variables and data sets"#]);
}

/// NTMapp: a save that becomes the document's own file fails when a linked file is gone, also one inside another smart
/// object; a copy writes the layer's pixels and says so.
#[test]
fn a_missing_linked_file_fails_the_save_of_the_documents_own_file() {
    let format = document().pixel_format();
    let linked = |path: &str| {
        let mut pixels = photocraft_doc::Surface::new(format);
        pixels.fill_rect(photocraft_doc::Rect::new(0, 0, 4, 4), &[1.0, 0.0, 0.0, 1.0]);
        let mut sm = SmartObject::new(SmartSource::Linked { path: path.into() }, Affine::IDENTITY, Some(pixels));
        sm.smart_filters.push(filter("filter.blur.gaussianBlur", json!({"radius": 2.0}), BlendMode::Normal));
        Layer::new("Photo", LayerContent::Smart(sm))
    };
    let dir = std::env::temp_dir().join(format!("pc-linked-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let there = dir.join("there.png");
    std::fs::write(&there, crate::export(&filled(), "there.png", &Default::default()).unwrap().bytes).unwrap();
    let gone = dir.join("gone.png");
    let own = crate::ExportOptions { require_linked_files: true, tiff_layers: true, ..Default::default() };
    let copy = crate::ExportOptions { require_linked_files: false, ..own.clone() };
    for name in ["x.psd", "x.tif"] {
        for nested in [false, true] {
            let doc = |path: &std::path::Path| {
                let mut doc = document();
                doc.layers.push(linked(&path.to_string_lossy()));
                if !nested {
                    return doc;
                }
                let bytes = photocraft_format::save_to_bytes(&doc, &Default::default()).unwrap();
                let source = SmartSource::Embedded { file_name: "outer.pcraft".into(), bytes: Arc::new(bytes) };
                let mut outer = document();
                outer.layers.push(Layer::new("Outer", LayerContent::Smart(SmartObject::new(source, Affine::IDENTITY, None))));
                outer
            };
            crate::export(&doc(&there), name, &own).unwrap();
            match crate::export(&doc(&gone), name, &own) {
                Err(crate::IoError::LinkedFile(why)) => assert!(why.contains("Photo") && why.contains("gone.png"), "{why}"),
                other => panic!("{name}, nested {nested}: {:?}", other.map(|r| r.warnings)),
            }
            let written = crate::export(&doc(&gone), name, &copy).unwrap();
            assert!(written.warnings.iter().any(|w| w.contains("written as pixels")), "{:?}", written.warnings);
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A document with one layer of colour.
fn filled() -> Document {
    let mut doc = document();
    let mut layer = Layer::raster("Colour", doc.pixel_format());
    layer.surface_mut().unwrap().fill_rect(doc.bounds(), &[0.2, 0.4, 0.6, 1.0]);
    doc.layers.push(layer);
    doc
}
