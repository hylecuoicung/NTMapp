//! NTMapp: a Smart Filter with local adjustments (gradient masks, made by an earlier version of this app or by a
//! script) goes through the RAW Develop dialog, which cannot show them: the dialog says so, and OK keeps them.

use serde_json::{Value, json};

use super::menu;
use crate::PhotocraftApp;

fn stored_filter(app: &PhotocraftApp) -> Value {
    let st = app.session.active().expect("a document");
    match &st.doc.layer(st.active_layer.expect("a layer")).expect("the layer").content {
        photocraft_doc::LayerContent::Smart(sm) => sm.smart_filters[0].params.clone(),
        _ => panic!("not a smart object"),
    }
}

fn smart_object_with_filter(params: Value) -> Box<PhotocraftApp> {
    let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), Default::default());
    app.run("file.new", json!({"width": 64, "height": 48})).unwrap();
    app.run("layer.new.layer", json!({})).unwrap();
    app.run("edit.fill", json!({"color": "#808080"})).unwrap();
    app.run("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
    app.run("filter.cameraRaw", params).unwrap();
    app.ui.status.clear();
    app
}

fn open_filter(app: &mut PhotocraftApp) {
    let ctx = app.ctx().clone();
    let layer = app.session.active().unwrap().active_layer.unwrap();
    menu(app, &ctx, "filter.cameraRaw", &json!({"smartFilter": {"layer": layer.0, "index": 0}})).unwrap().unwrap();
}

#[test]
fn a_filter_with_local_adjustments_says_so_and_keeps_them_on_ok() {
    let masks = json!([{"shape": "linear", "start": [0.5, 0.1], "end": [0.5, 0.5], "exposure": 1.0}, {"shape": "radial"}]);
    let mut app = smart_object_with_filter(json!({"contrast": 20, "masks": masks}));
    let ctx = app.ctx().clone();

    open_filter(&mut app);
    assert!(app.ui.status.contains("Local adjustments") && app.ui.status.contains(": 1."), "only the mask that does something is counted: {:?}", app.ui.status);
    assert!(!app.ui.status_error);

    let r = menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"set": {"exposure": 0.5}, "commit": true}})).unwrap();
    assert!(r.is_ok(), "{r:?}");
    let stored = stored_filter(&app);
    assert_eq!(stored["exposure"], 0.5, "the dialog's edit landed");
    assert_eq!(stored["masks"], masks, "the masks it cannot show are still the filter's");
}

/// The preview develops with the transfer curve stored in the filter, as the filter itself does, also in a file where
/// the document's is another one. Assign Profile changes both.
#[test]
fn an_edited_filter_previews_with_its_own_transfer_curve() {
    let previewed = |app: &mut PhotocraftApp| {
        open_filter(app);
        app.raw.as_ref().expect("the dialog is open").source.inputs.encoding_gamma
    };
    let mut app = smart_object_with_filter(json!({"whites": 40, "encodingGamma": 1.8}));
    assert_eq!(previewed(&mut app), 1.8, "set on a ProPhoto picture, now in an sRGB one");
    let mut app = smart_object_with_filter(json!({"whites": 40}));
    let prophoto = craft::cms::Builtin::from_id("prophoto-compat").unwrap().profile().to_bytes();
    app.session
        .edit("Profile", |doc, _| {
            doc.icc_profile = Some(prophoto);
            Ok(())
        })
        .unwrap();
    assert_eq!(previewed(&mut app), 0.0, "set on an sRGB picture, now in a ProPhoto one");
    let mut app = smart_object_with_filter(json!({"whites": 40}));
    app.run("edit.assignProfile", json!({"profile": "prophoto-compat"})).unwrap();
    assert_eq!(previewed(&mut app), 1.8, "the filter follows the assigned profile");
}

#[test]
fn a_filter_without_local_adjustments_opens_without_the_note() {
    let mut app = smart_object_with_filter(json!({"contrast": 20, "masks": [{"shape": "radial"}]}));
    open_filter(&mut app);
    assert!(!app.ui.status.contains("Local adjustments"), "{:?}", app.ui.status);
}
