//! Regression for #1547: a successful save back to the document's own PSD or PSB file must
//! record the current revision as saved, so the session stops reporting `dirty` (as `.pcraft`
//! already did). A flat export stays a copy and leaves the dirty state and path alone.

use photocraft_automation::Headless;
use serde_json::json;

fn tmp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pc-layered-save-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The issue's scenario: create `name`, reopen it, edit, then save with no path. The save writes
/// the document's own file and must clear `dirty`.
fn pathless_save_clears_dirty(dir: &std::path::Path, name: &str) {
    let path = dir.join(name);
    let mut headless = Headless::trusted_local();
    headless.handle("doc.new", json!({"width": 8, "height": 8, "background": "white"})).unwrap();
    headless.handle("doc.save", json!({"path": path.to_str().unwrap()})).unwrap();
    assert!(path.is_file(), "{name} was written");

    // Reopen the saved file and edit it, so the pathless save below writes back over its own file.
    headless.handle("doc.open", json!({"path": path.to_str().unwrap()})).unwrap();
    headless.handle("engine.execute", json!({"command": "image.adjustments.invert", "params": {}})).unwrap();
    assert!(headless.session.active().unwrap().is_dirty(), "{name}: the edit dirties");

    // The reported symptom: the save succeeds but the session still reports `dirty`.
    headless.handle("doc.save", json!({})).unwrap();
    assert!(!headless.session.active().unwrap().is_dirty(), "{name}: a pathless save is clean");
    let revision = headless.session.active().unwrap().revision;
    assert_eq!(headless.session.active().unwrap().saved_revision, revision, "{name}: the current revision is recorded");
    assert_eq!(headless.session.active().unwrap().path.as_deref(), path.to_str(), "{name}: the file is still the path");

    // A second save, with no further edit, stays clean.
    headless.handle("doc.save", json!({})).unwrap();
    assert!(!headless.session.active().unwrap().is_dirty(), "{name}: a repeat save stays clean");

    let bytes = std::fs::read(&path).unwrap();
    if name.ends_with("psd") {
        assert!(photocraft_io::is_psd(&bytes), "{name}: PSD magic");
    } else {
        assert_eq!(&bytes[..4], b"8BPS", "{name}: PSB magic");
    }
}

#[test]
fn pathless_psd_and_psb_saves_clear_dirty() {
    let dir = tmp("clean");
    pathless_save_clears_dirty(&dir, "a.psd");
    pathless_save_clears_dirty(&dir, "a.psb");
    std::fs::remove_dir_all(dir).unwrap();
}

/// NTMapp: a PSD that can't hold the document any more is not written over. A save without a path
/// says what would go, one with a path writes a copy, and either way the document stays unsaved in
/// its own file (upstream #22567).
#[test]
fn a_psd_that_would_drop_something_is_left_alone() {
    let dir = tmp("losses");
    let run = |headless: &mut Headless, command: &str, params: serde_json::Value| {
        headless.handle("engine.execute", json!({"command": command, "params": params})).unwrap();
    };
    for ext in ["psd", "psb"] {
        let (own, copy) = (dir.join(format!("own.{ext}")), dir.join(format!("copy.{ext}")));
        let mut headless = Headless::trusted_local();
        headless.handle("doc.new", json!({"width": 8, "height": 8, "background": "white"})).unwrap();
        run(&mut headless, "layer.smartObjects.convertToSmartObject", json!({}));
        run(&mut headless, "filter.blur.gaussianBlur", json!({"radius": 1}));
        run(&mut headless, "layer.new.layer", json!({"mode": "Multiply"}));
        headless.handle("doc.save", json!({"path": own.to_str().unwrap()})).unwrap();
        assert!(!headless.session.active().unwrap().is_dirty(), "{ext} holds all of this");
        let saved = std::fs::read(&own).unwrap();

        run(&mut headless, "layer.new.layer", json!({"mode": "Reflect"}));
        let error = headless.handle("doc.save", json!({})).unwrap_err().to_string();
        assert!(error.contains("Reflect"), "{error}");
        assert!(std::fs::read(&own).unwrap() == saved, "the {ext} is left as it was");

        headless.handle("doc.save", json!({"path": copy.to_str().unwrap()})).unwrap();
        assert!(copy.is_file(), "a copy is written where it is asked for");
        let state = headless.session.active().unwrap();
        assert_eq!((state.is_dirty(), state.path.as_deref()), (true, own.to_str()), "{ext}: still unsaved in its own file");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// NTMapp: while the file of a linked smart object is gone, a save over the document's own PSD says so and writes
/// nothing: the layer would be plain pixels in the only copy. One under another name writes the pixels and says that.
#[test]
fn a_psd_is_not_saved_over_while_a_linked_file_is_gone() {
    let dir = tmp("linked");
    let file = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let (own, copy, photo) = (file("own.psd"), file("copy.psd"), file("photo.png"));
    let mut headless = Headless::trusted_local();
    headless.handle("doc.new", json!({"width": 8, "height": 8, "background": "white"})).unwrap();
    headless.handle("doc.save", json!({"path": photo})).unwrap();
    headless.handle("doc.new", json!({"width": 16, "height": 16, "background": "white"})).unwrap();
    headless.session.execute("file.placeLinked", json!({"path": photo})).unwrap();
    headless.handle("doc.save", json!({"path": own})).unwrap();
    assert_eq!(headless.session.active().unwrap().path.as_deref(), Some(own.as_str()));
    let saved = std::fs::read(&own).unwrap();

    std::fs::remove_file(&photo).unwrap();
    headless.handle("engine.execute", json!({"command": "layer.new.layer", "params": {}})).unwrap();
    for params in [json!({}), json!({"path": own}), json!({"path": file("./own.psd")})] {
        let error = headless.handle("doc.save", params.clone()).unwrap_err().to_string();
        assert!(error.contains("photo.png"), "{params}: {error}");
        assert!(std::fs::read(&own).unwrap() == saved, "{params}: the PSD is left as it was");
        assert!(headless.session.active().unwrap().is_dirty(), "{params}: and the document unsaved");
    }
    let written = headless.handle("doc.save", json!({"path": copy})).unwrap();
    assert!(written["warnings"].to_string().contains("written as pixels"), "{written}");

    std::fs::remove_dir_all(dir).unwrap();
}

/// The control from the issue: exporting a flat copy is not a document save, so it must neither
/// clear `dirty` nor retarget the document's path. A `.pcraft` save sets the path on both the old
/// and the new code, so this test isolates the flat-export behaviour.
#[test]
fn a_flat_export_is_a_copy_and_leaves_the_document_dirty() {
    let dir = tmp("copy");
    let native = dir.join("doc.pcraft");
    let png = dir.join("copy.png");
    let mut headless = Headless::trusted_local();
    headless.handle("doc.new", json!({"width": 8, "height": 8, "background": "white"})).unwrap();
    headless.handle("doc.save", json!({"path": native.to_str().unwrap()})).unwrap();
    headless.handle("engine.execute", json!({"command": "image.adjustments.invert", "params": {}})).unwrap();
    assert!(headless.session.active().unwrap().is_dirty(), "the edit dirties");

    headless.handle("doc.save", json!({"path": png.to_str().unwrap()})).unwrap();
    assert!(png.is_file(), "the PNG copy was written");
    assert!(headless.session.active().unwrap().is_dirty(), "a flat export leaves the document dirty");
    assert_eq!(headless.session.active().unwrap().path.as_deref(), native.to_str(), "the path is not retargeted to the copy");

    // ...and the document can still be saved back to its own native file.
    headless.handle("doc.save", json!({})).unwrap();
    assert!(!headless.session.active().unwrap().is_dirty());
    std::fs::remove_dir_all(dir).unwrap();
}

/// The control channel's `doc.save` takes the TIFF Options (#8827): compression, Save
/// Transparency and Save Image Pyramid; a bad value is an error and writes nothing.
#[test]
fn doc_save_takes_tiff_options() {
    let dir = tmp("tiff-options");
    let mut headless = Headless::trusted_local();
    headless.handle("doc.new", json!({"width": 200, "height": 100, "background": "transparent"})).unwrap();
    let path = dir.join("o.tif");
    let p = path.to_str().unwrap();
    headless.handle("doc.save", json!({"path": p, "tiffCompression": "zip", "tiffTransparency": false, "tiffPyramid": true})).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let info = photocraft_codecs::tiff_info(&bytes).unwrap();
    assert_eq!(info.pages.len(), 3);
    assert!(info.pages.iter().all(|pg| pg.compression == 8));
    assert!(!photocraft_codecs::decode(&bytes).unwrap().layout().has_alpha());
    let bad = dir.join("bad.tif");
    for params in [json!({"tiffCompression": "jpeg"}), json!({"tiffPyramid": 1}), json!({"tiffTransparency": "no"})] {
        let mut params = params;
        params["path"] = json!(bad.to_str().unwrap());
        assert!(headless.handle("doc.save", params.clone()).is_err(), "{params}");
    }
    assert!(!bad.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
