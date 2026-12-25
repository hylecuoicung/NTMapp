//! NTMapp: the smart filters PSD has no form for, through the bytes of a saved file.

use std::sync::Arc;

use craft_psd::{LayerRecord, PsdFile};
use photocraft_color::{BlendMode, ColorMode, SampleType};
use photocraft_doc::{Document, Layer, LayerContent, LayerMask, SmartFilter, SmartObject, SmartSource};
use photocraft_geom::{Affine, Rect, Size};
use photocraft_io::{ExportOptions, export, import, psd_losses, smart_map};
use photocraft_raster::Surface;
use serde_json::{Value, json};

use crate::common;

const KEY: &[u8; 4] = b"ntSF";

fn filter(command: &str, params: Value) -> SmartFilter {
    SmartFilter { command: command.into(), params, blend: BlendMode::Normal, opacity: 1.0, visible: true }
}

fn smooth_skin() -> SmartFilter {
    filter("filter.smoothSkin", json!({"amount": 80, "radius": 8, "skinOnly": false}))
}

/// A blur, skin smoothed over it, then a develop with a local adjustment, a mode PSD lacks and one it has no filter for.
fn stack() -> Vec<SmartFilter> {
    let masks = json!([{"shape": "linear", "exposure": 1.0, "start": [0.25, 0.5]}]);
    vec![
        filter("filter.blur.gaussianBlur", json!({"radius": 2.0})),
        smooth_skin(),
        SmartFilter { opacity: 0.5, ..filter("filter.cameraRaw", json!({"exposure": 0.5, "masks": masks})) },
        SmartFilter { blend: BlendMode::Reflect, ..filter("filter.blur.gaussianBlur", json!({"radius": 1.0})) },
    ]
}

/// One smart object, dark grey inside, that `filters` made lighter.
fn document(filters: Vec<SmartFilter>) -> Document {
    let new = |grey: f32| {
        let mut doc = Document::new("portrait", Size::new(8, 8), ColorMode::Rgb, SampleType::U8);
        let mut pixels = Surface::new(doc.pixel_format());
        pixels.fill_rect(doc.bounds(), &[grey, grey, grey, 1.0]);
        doc.layers.push(Layer::new("Portrait", LayerContent::Raster(pixels)));
        doc
    };
    let contents = photocraft_format::save_to_bytes(&new(0.2), &Default::default()).unwrap();
    let source = SmartSource::Embedded { file_name: "contents.pcraft".into(), bytes: Arc::new(contents) };
    let mut doc = new(0.6);
    let shown = doc.layers[0].surface().unwrap().clone();
    let mut sm = SmartObject::new(source, Affine::IDENTITY, Some(shown));
    sm.smart_filters = filters;
    doc.layers[0].content = LayerContent::Smart(sm);
    doc
}

fn smart(doc: &Document) -> &SmartObject {
    let LayerContent::Smart(sm) = &doc.layers[0].content else { panic!("no longer a smart object") };
    sm
}

fn smart_mut(doc: &mut Document) -> &mut SmartObject {
    let LayerContent::Smart(sm) = &mut doc.layers[0].content else { panic!("no longer a smart object") };
    sm
}

fn save(doc: &Document, extension: &str) -> Vec<u8> {
    export(doc, extension, &ExportOptions { tiff_layers: true, ..Default::default() }).unwrap().bytes
}

fn open(extension: &str, bytes: &[u8]) -> Document {
    import(extension, bytes).unwrap().document
}

/// The layer's record as a file holds it.
fn record(extension: &str, bytes: &[u8]) -> LayerRecord {
    if extension != "tif" {
        assert_eq!(common::strict_block_errors(bytes), Vec::<String>::new());
        return PsdFile::from_bytes(bytes).unwrap().layers()[0].clone();
    }
    let (_, data) = photocraft_codecs::tiff_photoshop_tags(bytes);
    let (data, warnings) = craft_psd::tiff::ImageSourceData::from_bytes(data.unwrap()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    data.layer_info.unwrap().layers[0].clone()
}

/// What a program that doesn't know our block reads.
fn standard(record: &LayerRecord) -> Vec<SmartFilter> {
    smart_map::parse_sold(&record.block(b"SoLd").unwrap().data).unwrap().stack.unwrap().filters
}

/// The whole stack comes back, in order. Other programs find the filters PSD has a form for, a Camera Raw filter with
/// its normal settings among them. The untouched document is written again as it was.
#[test]
fn filters_without_a_psd_form_come_back_from_the_file() {
    for extension in ["psd", "psb", "tif"] {
        let doc = document(stack());
        let saved = save(&doc, extension);
        let layer = record(extension, &saved);
        let others = standard(&layer);
        let commands: Vec<&str> = others.iter().map(|f| f.command.as_str()).collect();
        assert_eq!(commands, ["filter.blur.gaussianBlur", "filter.cameraRaw", "filter.blur.gaussianBlur"], "{extension}");
        assert_eq!((&others[1].params["exposure"], others[1].params.get("masks"), others[1].opacity), (&json!(0.5), None, 0.5), "{extension}");

        let back = open(extension, &saved);
        assert_eq!(smart(&back).smart_filters, stack(), "{extension}");
        for doc in [&doc, &back] {
            assert_eq!(psd_losses(doc, &str::to_owned), Vec::<String>::new(), "{extension}: a save to the file saves the document");
        }

        let saved = save(&back, extension);
        let again = record(extension, &saved);
        for key in [b"SoLd", KEY] {
            assert_eq!(again.block(key).unwrap().data, layer.block(key).unwrap().data, "{extension}");
        }
        assert_eq!(smart(&open(extension, &saved)).smart_filters, stack(), "{extension}");
    }
}

/// A raw develops with the transfer curve of its ProPhoto picture. Without it the reopened filter would show other tones
/// at its next render. The filter is an ordinary one to everybody, so the save has nothing to say about it.
#[test]
fn a_camera_raw_filter_keeps_its_transfer_curve() {
    let filters = vec![filter("filter.cameraRaw", json!({"shadows": 40, "encodingGamma": 1.8})), filter("filter.blur.gaussianBlur", json!({"radius": 2.0}))];
    for extension in ["psd", "tif"] {
        let doc = document(filters.clone());
        let saved = export(&doc, extension, &ExportOptions { tiff_layers: true, ..Default::default() }).unwrap();
        assert!(!saved.warnings.iter().any(|w| w.contains("cameraRaw")), "{extension}: {:?}", saved.warnings);
        assert_eq!(psd_losses(&doc, &str::to_owned), Vec::<String>::new(), "{extension}");
        let others = standard(&record(extension, &saved.bytes));
        assert_eq!((others.len(), others[0].params["shadows"].as_f64()), (2, Some(40.0)), "{extension}: other programs find both filters");
        let back = open(extension, &saved.bytes);
        assert_eq!(smart(&back).smart_filters[0].params, filters[0].params, "{extension}");
        assert_eq!(smart(&back).smart_filters[1].params["radius"], json!(2.0), "{extension}");
        assert_eq!(smart(&open(extension, &save(&back, extension))).smart_filters, smart(&back).smart_filters, "{extension}: saved again");
    }
}

#[test]
fn an_edited_stack_replaces_the_files_block() {
    let reopen = |doc: &Document| open("psd", &save(doc, "psd"));
    let mut doc = reopen(&document(stack()));
    let edited = smart_mut(&mut doc);
    edited.smart_filters[1].params["amount"] = json!(10);
    edited.transform = Affine { m: [1.0, 0.0, 0.0, 1.0, 3.0, 1.0] };
    let expected = edited.smart_filters.clone();
    let mut doc = reopen(&doc);
    assert_eq!(smart(&doc).smart_filters, expected);

    // Moved only: the file's own list and block go on together.
    smart_mut(&mut doc).transform = Affine::IDENTITY;
    let mut doc = reopen(&doc);
    assert_eq!(smart(&doc).smart_filters, expected);

    // Nothing left that PSD can't say, or no smart object any more: no block.
    let mut plain = doc.clone();
    smart_mut(&mut plain).smart_filters.truncate(1);
    let pixels = smart(&doc).cache.clone().unwrap();
    doc.layers[0].content = LayerContent::Raster(pixels);
    for doc in [plain, doc] {
        assert!(record("psd", &save(&doc, "psd")).block(KEY).is_none());
    }
}

/// A program that doesn't know the block may keep it. A layer it left alone still has its whole stack; one it changed
/// opens as that program wrote it, which is what the stored pixels show, and says so.
#[test]
fn a_layer_another_app_changed_opens_as_that_app_left_it() {
    let mut file = PsdFile::from_bytes(&save(&document(stack()), "psd")).unwrap();
    file.layers_mut()[0].blocks.reverse();
    assert_eq!(smart(&open("psd", &file.to_bytes().unwrap())).smart_filters, stack());

    let block = file.layers_mut()[0].block_mut(b"SoLd").unwrap();
    let placed = smart_map::parse_sold(&block.data).unwrap();
    let mut kept = placed.stack.clone().unwrap();
    kept.filters.truncate(1);
    let spec = smart_map::PlacedSpec {
        idnt: &placed.idnt,
        placed: &placed.placed,
        transform: placed.transform,
        perspective: None,
        size: (8.0, 8.0),
        dpi: 72.0,
        warp: None,
        filter_fx: Some(smart_map::filter_fx(&kept, "Portrait", &mut Vec::new())),
    };
    block.data = smart_map::sold_bytes(Some(&placed.descriptor), &spec, &mut Vec::new());
    let opened = import("psd", &file.to_bytes().unwrap()).unwrap();
    assert_eq!(smart(&opened.document).smart_filters, stack()[..1]);
    assert!(opened.warnings.iter().any(|w| w.contains("Portrait") && w.contains("smart filters")), "{:?}", opened.warnings);
    assert!(record("psd", &save(&opened.document, "psd")).block(KEY).is_none(), "the outdated block is not saved again");
}

#[test]
fn a_damaged_block_leaves_the_records_own_filters() {
    let mut file = PsdFile::from_bytes(&save(&document(stack()), "psd")).unwrap();
    let others = standard(&file.layers()[0]);
    let good = file.layers()[0].block(KEY).unwrap().data.clone();
    let good: Value = serde_json::from_slice(good.split(|b| *b == 0).next().unwrap()).unwrap();
    let changed = |name: &str, value: Value| {
        let mut block = good.clone();
        block[name] = value;
        serde_json::to_vec(&block).unwrap()
    };
    let blocks = [
        Vec::new(),
        vec![0; 8],
        b"[[[[".to_vec(),
        b"null".to_vec(),
        changed("version", json!(99)),
        changed("record", json!("")),
        changed("filters", json!(null)),
        // A place taken twice, out of order or past the end of the record's list, and a filter that is none.
        changed("filters", json!([0, 0])),
        changed("filters", json!([1, 0])),
        changed("filters", json!([0, 1, 2, 3])),
        changed("filters", json!([-1])),
        changed("filters", json!([{"command": 5}])),
    ];
    for data in blocks {
        file.layers_mut()[0].block_mut(KEY).unwrap().data = data.clone();
        assert_eq!(smart(&open("psd", &file.to_bytes().unwrap())).smart_filters, others, "{}", String::from_utf8_lossy(&data));
    }
}

/// Skin smoothed over a selection has that selection as its filter mask. Other programs mix a filter mask in only for a
/// filter they know, so with none the stored pixels already have it. This app shows the same and has the mask back.
#[test]
fn a_filter_mask_is_applied_once_whoever_opens_the_file() {
    let shown = |doc: &Document| smart(doc).cache.as_ref().unwrap().read_region(doc.bounds());
    let hidden = SmartFilter { visible: false, ..filter("filter.blur.gaussianBlur", json!({"radius": 2.0})) };
    for filters in [vec![smooth_skin()], vec![hidden, smooth_skin()], stack()] {
        let mut doc = document(filters.clone());
        let mut mask = LayerMask::reveal_all();
        mask.surface.fill_rect(Rect::new(0, 0, 8, 4), &[0.5]);
        smart_mut(&mut doc).filter_mask = Some(mask);
        let mut saved = save(&doc, "psd");
        for resave in [false, true] {
            let back = open("psd", &saved);
            let mask = smart(&back).filter_mask.as_ref().expect("the filter mask");
            assert!((mask.value(1, 1) - 0.5).abs() < 0.01 && mask.value(1, 6) == 1.0);

            let mut file = PsdFile::from_bytes(&saved).unwrap();
            file.layers_mut()[0].blocks.retain(|b| &b.key != KEY);
            let other = open("psd", &file.to_bytes().unwrap());
            for (who, opened) in [("this app", &back), ("another one", &other)] {
                let off = shown(&doc).iter().zip(shown(opened)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                assert!(off <= 1.5 / 255.0, "{who} shows it {off} off (saved again: {resave}, {} filters)", filters.len());
            }
            saved = save(&back, "psd");
        }
    }
}
