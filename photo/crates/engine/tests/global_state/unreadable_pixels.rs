//! NTMapp: upstream #11590, saved pictures that reopen blank although their layers are listed.
//! Pixels that can't be read back from the scratch disk read as zeros, so a save, an export or a
//! copy made of them would hold blank parts. Every one of them fails instead, and the file or the
//! clipboard that was there stays. A stroke drawn on such pixels is drawn again once they read.
use photocraft_color::{ColorMode, PixelFormat, SampleType};
use photocraft_doc::{Document, Layer, LayerId};
use photocraft_engine::Session;
use photocraft_engine::brush_cmds::{LiveStroke, LiveStrokeExt, mixer_live::LiveMixer};
use photocraft_engine::retouch_cmds::{LiveDab, LiveRetouch, LiveRetouchExt};
use photocraft_geom::{Size, TileCoord};
use photocraft_raster::{Surface, spill};
use serde_json::{Value, json};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

/// What each output path holds before an export that must fail.
const OLD: &[u8] = b"the file that was there";

/// A session with one document whose tiles all live in this test's own scratch file, which can be
/// damaged (every read of it fails) and mended.
struct Spilled {
    session: Session,
    root: PathBuf,
    /// The scratch file and its good bytes, while it is damaged.
    damaged: Option<(std::fs::File, Vec<u8>)>,
    /// Held last: the tests of this program take turns.
    _process: std::sync::MutexGuard<'static, ()>,
}

impl Spilled {
    fn new(name: &str, mode: ColorMode) -> Self {
        spill::use_test_volume_space();
        let process = crate::lock(&crate::PROCESS);
        let root = std::env::temp_dir().join(format!("photocraft-unreadable-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("out")).unwrap();
        let mut session = Session::new();
        let scratch = root.join("scratch").to_string_lossy().into_owned();
        session.edit_prefs(|p| {
            p.scratch_disks.disks = vec![photocraft_engine::prefs::ScratchDisk { path: scratch, enabled: true }];
            p.performance.memory_usage_mb = 1;
        });
        assert!(spill::enabled());
        // Transparent on the left, so a trimmed export moves the pixels off the tile grid.
        let mut doc = Document::new("Unreadable", Size::new(600, 300), mode, SampleType::U8);
        let fmt = doc.pixel_format();
        for layer in ["Below", "art.png"] {
            let mut pixels = Layer::raster(layer, fmt);
            let px: Vec<f32> = (0..300)
                .flat_map(|y| (0..537).flat_map(move |x| photocraft_raster::from_rgba(&fmt, [(x % 31) as f32 / 31.0, (y % 17) as f32 / 17.0, 0.6, 1.0])))
                .collect();
            pixels.surface_mut().unwrap().write_region(photocraft_geom::Rect::new(63, 0, 600, 300), &px);
            doc.layers.push(pixels);
        }
        let id = doc.layers.last().unwrap().id;
        session.add_document(doc, None);
        session.select_layer(id).unwrap();
        Spilled { session, root, damaged: None, _process: process }
    }

    fn out(&self, name: &str) -> String {
        self.root.join("out").join(name).to_string_lossy().into_owned()
    }

    /// Every tile goes to disk, then every read of the scratch file fails.
    fn damage(&mut self) {
        // The memory worker refreshes the budget from the preferences every two seconds, so set the
        // one-byte budget again until a settle has emptied memory (`artboard_export_scratch`).
        let scratch = self.root.join("scratch");
        for _ in 0..20 {
            spill::configure(Some(&scratch), 1).unwrap();
            spill::settle();
            if spill::stats().resident_bytes == 0 {
                break;
            }
        }
        assert_eq!(spill::stats().resident_bytes, 0);
        let mut file = spill::scratch_handle_for_tests().unwrap();
        let mut good = Vec::new();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.read_to_end(&mut good).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(&vec![0; good.len()]).unwrap();
        file.sync_all().unwrap();
        self.damaged = Some((file, good));
    }

    /// The scratch file reads again; nothing has read a tile yet.
    fn repair(&mut self) {
        let (mut file, good) = self.damaged.take().expect("damaged");
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(&good).unwrap();
        file.sync_all().unwrap();
    }

    /// The scratch file reads again, and so does every tile of the document.
    fn mend(&mut self) {
        self.repair();
        let doc = &self.session.active().unwrap().doc;
        for surface in doc.walk().into_iter().filter_map(|(_, _, layer)| layer.surface()).chain(&doc.selection) {
            for (_, tile) in surface.tiles() {
                tile.try_bytes().unwrap();
            }
        }
        assert!(self.session.active().unwrap().doc.scratch_health().is_ok());
    }

    fn pixels(&self) -> Surface {
        let st = self.session.active().unwrap();
        st.doc.layer(st.active_layer.unwrap()).unwrap().surface().unwrap().clone()
    }

    /// `cmd` writes `file` from readable pixels, and with unreadable ones fails, also when asked
    /// again, and leaves the file that was there. What went wrong, if anything.
    fn refuses(&mut self, cmd: &str, params: &Value, file: &str) -> Result<(), String> {
        let path = self.out(file);
        self.session.execute(cmd, params.clone()).map_err(|e| format!("{cmd} {params} with readable pixels: {e}"))?;
        std::fs::metadata(&path).map_err(|e| format!("{cmd} {params} wrote no {file}: {e}"))?;
        std::fs::write(&path, OLD).unwrap();
        self.damage();
        let results: Vec<_> = (0..2).map(|_| self.session.execute(cmd, params.clone())).collect();
        let kept = std::fs::read(&path).unwrap() == OLD;
        self.mend();
        std::fs::remove_file(&path).unwrap();
        match (results.iter().all(Result::is_err), kept) {
            (true, true) => Ok(()),
            (failed, kept) => Err(format!("{cmd} {params}: failed {failed}, old file kept {kept}")),
        }
    }
}

impl Drop for Spilled {
    fn drop(&mut self) {
        let _ = spill::configure(None, 0);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn all_refused(results: Vec<Result<(), String>>) {
    let failures: Vec<String> = results.into_iter().filter_map(Result::err).collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_saved_format_refuses_unreadable_pixels() {
    let mut t = Spilled::new("formats", ColorMode::Rgb);
    let mut results = Vec::new();
    for ext in ["psd", "psb", "pcraft", "ora", "tif", "png", "jpg", "webp", "gif", "bmp", "tga", "exr", "pdf"] {
        let file = format!("copy.{ext}");
        let path = t.out(&file);
        results.push(t.refuses("file.saveACopy", &json!({"path": path}), &file));
    }
    all_refused(results);
}

#[test]
fn exports_from_a_flattened_copy_refuse_unreadable_pixels() {
    let mut t = Spilled::new("exports", ColorMode::Rgb);
    let mut results = Vec::new();
    // Save a Copy without its layers.
    for ext in ["psd", "png", "jpg"] {
        let file = format!("flat.{ext}");
        let path = t.out(&file);
        results.push(t.refuses("file.saveACopy", &json!({"path": path, "layers": false}), &file));
    }
    for ext in ["png", "jpg", "gif", "webp", "exr"] {
        let file = format!("quick.{ext}");
        let path = t.out(&file);
        results.push(t.refuses("file.export.quickExport", &json!({"path": path}), &file));
    }
    let path = t.out("shared.jpg");
    results.push(t.refuses("file.export.share", &json!({"path": path}), "shared.jpg"));
    for (format, ext) in [("png24", "png"), ("jpeg", "jpg"), ("gif", "gif")] {
        let file = format!("web.{ext}");
        let path = t.out(&file);
        results.push(t.refuses("file.export.saveForWebLegacy", &json!({"path": path, "format": format}), &file));
    }
    // A page that is printed, here to a PDF.
    let path = t.out("page.pdf");
    results.push(t.refuses("file.print", &json!({"output": path, "send": false}), "page.pdf"));
    all_refused(results);
}

/// Pictures and snapshots made from a flattened copy inside the app.
#[test]
fn merged_copies_refuse_unreadable_pixels() {
    let mut t = Spilled::new("merged", ColorMode::Rgb);
    let snapshots = t.session.active().unwrap().snapshots().len();
    t.damage();
    let merged = t.session.execute("history.newSnapshot", json!({"from": "mergedLayers"}));
    assert_eq!((merged.is_err(), t.session.active().unwrap().snapshots().len()), (true, snapshots));
    t.mend();
    t.damage();
    let error = t.session.execute("file.automate.cropAndStraightenPhotos", json!({})).unwrap_err().to_string();
    assert!(error.contains("scratch read failed"), "{error}");
    t.mend();
    t.session.execute("history.newSnapshot", json!({"from": "mergedLayers"})).unwrap();
}

/// A failure that has passed (memory was short, the disk was busy) no longer blocks the document,
/// also when nothing has drawn the tiles since: the next save writes the file, the next edit is made.
#[test]
fn a_document_that_reads_again_is_saved_and_edited_again() {
    let mut t = Spilled::new("passed", ColorMode::Rgb);
    let doc = t.session.active().unwrap().doc.clone();
    for ext in ["psd", "pcraft", "png"] {
        let path = t.out(&format!("copy.{ext}"));
        t.damage();
        assert!(t.session.execute("file.saveACopy", json!({"path": path})).is_err(), "{ext}");
        assert!(doc.scratch_health().is_err(), "{ext}");
        t.repair();
        t.session.execute("file.saveACopy", json!({"path": path})).unwrap_or_else(|e| panic!("{ext} once the disk reads again: {e}"));
        assert!(std::fs::metadata(&path).unwrap().len() > 0);
    }
    // File > Save of the app is a job of its own, not a command.
    t.damage();
    let _ = photocraft_compose::render(&doc, doc.bounds());
    assert!(doc.scratch_health().is_err());
    t.repair();
    let started = t.session.start_job("file.save", json!({}), "Saving", true, |_| Ok(()), |_, ()| Ok(json!(null))).unwrap();
    if let photocraft_engine::jobs::Started::Job(id) = started {
        t.session.wait_job(id).unwrap();
    }
    assert!(doc.scratch_health().is_ok());

    let stroke = json!({"points": [[300, 60, 1], [345, 120, 1]], "size": 24, "color": "#ff0000", "seed": 5});
    t.session.execute("paint.stroke", stroke.clone()).unwrap();
    let want = t.pixels();
    assert!(t.session.undo());
    t.damage();
    assert!(t.session.execute("paint.stroke", stroke.clone()).is_err());
    // This one is begun while the tiles still count as unreadable.
    let live = LiveStroke::begin(&t.session, &stroke).unwrap();
    t.repair();
    t.session.offer_live_stroke(live).unwrap();
    t.session.execute("paint.stroke", stroke).unwrap();
    assert!(t.pixels() == want, "the stroke is drawn on the picture's own pixels");
}

#[test]
fn layer_exports_refuse_unreadable_pixels() {
    let mut t = Spilled::new("layers", ColorMode::Rgb);
    let dir = t.root.join("out").to_string_lossy().into_owned();
    let mut results = Vec::new();
    let path = t.out("one.png");
    results.push(t.refuses("layer.quickExportAsPng", &json!({"path": path}), "one.png"));
    let path = t.out("one.jpg");
    results.push(t.refuses("layer.exportAs", &json!({"path": path}), "one.jpg"));
    // The top layer is written first; trimmed, its pixels are copied off the tile grid.
    let params = json!({"dir": dir, "format": "png", "prefix": "x", "trim": true});
    results.push(t.refuses("file.export.layersToFiles", &params, "x_0000_art.png.png"));
    all_refused(results);

    // Generate › Image Assets, which runs after a save, reports the layer instead of writing it.
    let doc = t.session.active().unwrap().doc.clone();
    let assets = t.out("assets");
    let (files, errors) = photocraft_engine::web_cmds::generate_assets(&doc, &assets);
    assert_eq!((files.len(), errors.len()), (1, 0), "{errors:?}");
    std::fs::remove_dir_all(&assets).unwrap();
    t.damage();
    let (files, errors) = photocraft_engine::web_cmds::generate_assets(&doc, &assets);
    assert!(files.is_empty() && errors.len() == 1, "{files:?} {errors:?}");
    assert!(!errors[0]["error"].as_str().unwrap().contains("empty"), "an unreadable layer is not an empty one: {errors:?}");
    t.mend();
}

#[test]
fn a_comp_converted_for_png_24_refuses_unreadable_pixels() {
    let mut t = Spilled::new("comps", ColorMode::Grayscale);
    t.session.execute("layerComp.new", json!({"name": "One"})).unwrap();
    let dir = t.root.join("out").to_string_lossy().into_owned();
    let params = json!({"dir": dir, "format": "png24", "prefix": "x"});
    let r = t.session.execute("file.export.layerCompsToFiles", params.clone()).unwrap();
    let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().file_name().to_string_lossy().into_owned();
    assert!(file.ends_with(".png"), "{r}");
    all_refused(vec![t.refuses("file.export.layerCompsToFiles", &params, &file)]);
}

#[test]
fn an_animated_gif_refuses_unreadable_pixels() {
    let mut t = Spilled::new("gif", ColorMode::Rgb);
    let render = |s: &Session| {
        let mut written = 0;
        let write = |_: &str, _: &[u8]| {
            written += 1;
            Ok(())
        };
        let ok = photocraft_engine::render_video_with(s, &json!({"format": "gif"}), write, |_, _| true).is_ok();
        (written, ok)
    };
    assert_eq!(render(&t.session), (1, true));
    t.damage();
    assert_eq!(render(&t.session), (0, false));
    t.mend();
}

/// Copy and Cut keep the clipboard they would have replaced with blank pixels.
#[test]
fn a_copy_of_unreadable_pixels_keeps_the_clipboard() {
    let mut t = Spilled::new("copy", ColorMode::Rgb);
    t.session.execute("select.rect", json!({"x": 100, "y": 40, "width": 120, "height": 60})).unwrap();
    let mut failures = Vec::new();
    for cmd in ["edit.copy", "edit.copyMerged", "edit.cut"] {
        t.session.execute("edit.copy", json!({})).unwrap();
        let before = t.session.clipboard.as_ref().unwrap().surface.clone();
        let doc = t.session.active().unwrap().doc.clone();
        t.damage();
        for _ in 0..2 {
            if t.session.execute(cmd, json!({})).is_ok() {
                failures.push(format!("{cmd} took unreadable pixels"));
            }
        }
        t.mend();
        if t.session.clipboard.as_ref().unwrap().surface != before {
            failures.push(format!("{cmd} replaced the clipboard"));
        }
        assert!(std::sync::Arc::ptr_eq(&t.session.active().unwrap().doc, &doc), "{cmd} left the document alone");
        t.session.execute(cmd, json!({})).unwrap();
        assert!(t.session.clipboard.as_ref().unwrap().surface.pixel(110, 50)[3] > 0.9, "{cmd} works again");
        if cmd == "edit.cut" {
            assert!(t.session.undo());
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Copy Merged without a selection, whose own tiles would refuse the copy, and Copy of a group: both copy a flattened
/// picture, which reads well where the layers did not.
#[test]
fn a_copy_of_a_flattened_picture_refuses_unreadable_pixels() {
    let mut t = Spilled::new("copy-merged", ColorMode::Rgb);
    t.session.execute("select.rect", json!({"x": 100, "y": 40, "width": 120, "height": 60})).unwrap();
    t.session.execute("edit.copy", json!({})).unwrap();
    t.session.execute("select.deselect", json!({})).unwrap();
    let before = t.session.clipboard.as_ref().unwrap().surface.clone();
    let mut failures = Vec::new();
    for cmd in ["edit.copyMerged", "edit.copy"] {
        if cmd == "edit.copy" {
            t.session.execute("layer.groupLayers", json!({})).unwrap();
            assert!(t.session.active().unwrap().doc.layer(t.session.active().unwrap().active_layer.unwrap()).unwrap().is_group());
        }
        let clip = (*t.session.clipboard).clone();
        t.damage();
        for _ in 0..2 {
            // With every tile missing the flattened picture is blank, and is refused as empty without the check.
            match t.session.execute(cmd, json!({})) {
                Ok(_) => failures.push(format!("{cmd} took unreadable pixels")),
                Err(e) if e.to_string().contains("empty") => failures.push(format!("{cmd} took unreadable pixels for blank ones")),
                Err(_) => {}
            }
        }
        t.mend();
        if t.session.clipboard.as_ref().unwrap().surface != before {
            failures.push(format!("{cmd} replaced the clipboard"));
        }
        t.session.execute(cmd, json!({})).unwrap();
        assert!(t.session.clipboard.as_ref().unwrap().surface.pixel(400, 200)[3] > 0.9, "{cmd} works again");
        *t.session.clipboard = clip;
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Image > Duplicate of the merged layers makes a new document, whose own tiles read well whatever is missing in them.
#[test]
fn a_merged_duplicate_refuses_unreadable_pixels() {
    let mut t = Spilled::new("duplicate", ColorMode::Rgb);
    let original = t.pixels();
    t.damage();
    for _ in 0..2 {
        let copied = t.session.execute("image.duplicate", json!({"mergedOnly": true}));
        assert_eq!((copied.is_err(), t.session.documents().len()), (true, 1));
    }
    t.mend();
    t.session.execute("image.duplicate", json!({"mergedOnly": true})).unwrap();
    assert_eq!(t.session.documents().len(), 2);
    let copy = t.pixels();
    for (x, y) in [(20, 20), (100, 50), (400, 200), (590, 290)] {
        for (got, want) in copy.pixel(x, y).iter().zip(original.pixel(x, y)) {
            assert!((got - want).abs() < 0.01, "({x}, {y}): {got} instead of {want}");
        }
    }
}

/// A live stroke drawn while the layer's tiles could not be read, released once they can: the
/// preview painted on zeros, and committing it left those tiles blank around the stroke.
#[test]
fn a_stroke_drawn_on_unreadable_pixels_is_drawn_again() {
    let mut t = Spilled::new("stroke", ColorMode::Rgb);
    let points = json!([[300, 60, 1], [330, 80, 1], [345, 120, 1]]);
    let p = |extra: Value| {
        let mut p = json!({"points": points, "size": 24, "hardness": 80, "seed": 5});
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        p
    };
    let cases = [
        ("paint.stroke", p(json!({"color": "#ff0000"}))),
        ("paint.mixerBrush", p(json!({"color": "#00ff00"}))),
        ("paint.cloneStamp", p(json!({"source": [120, 40]}))),
        ("paint.dodge", p(json!({}))),
    ];
    let original = t.pixels();
    let mut failures = Vec::new();
    for (cmd, params) in cases {
        let load = t.session.tools.mixer.clone();
        t.session.execute(cmd, params.clone()).unwrap();
        let want = t.pixels();
        assert!(want != original, "{cmd} paints");
        assert!(t.session.undo());
        t.session.tools.mixer = load;

        t.damage();
        let params = match cmd {
            "paint.stroke" => {
                let live = LiveStroke::begin(&t.session, &params).unwrap();
                t.mend();
                t.session.offer_live_stroke(live).unwrap();
                params
            }
            "paint.mixerBrush" => {
                let live = LiveMixer::begin(&t.session, &params).unwrap();
                t.mend();
                live.prepare_commit(&mut t.session).unwrap()
            }
            "paint.cloneStamp" => {
                let live = LiveRetouch::begin(&t.session, cmd, &params).unwrap();
                t.mend();
                t.session.offer_live_retouch(live).unwrap();
                params
            }
            _ => {
                let live = LiveDab::begin(&t.session, cmd, &params).unwrap();
                t.mend();
                t.session.offer_live_dab(live).unwrap();
                params
            }
        };
        assert!(t.pixels() == original, "{cmd}: the preview changed the document");
        t.session.execute(cmd, params).unwrap();
        if t.pixels() != want {
            failures.push(format!("{cmd} committed pixels it could not read"));
        }
        assert!(t.session.undo());
        assert!(t.pixels() == original, "{cmd}: undo brings the picture back");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The document of these tests is what they say: two layers, spilled as whole tiles.
#[test]
fn the_document_spills_and_reads_back() {
    let mut t = Spilled::new("self-check", ColorMode::Rgb);
    let before = t.pixels();
    let ids: Vec<LayerId> = t.session.active().unwrap().doc.layers.iter().map(|l| l.id).collect();
    assert_eq!(ids.len(), 2);
    t.damage();
    assert!(before.tile(TileCoord::new(1, 0)).unwrap().try_bytes().is_err());
    t.mend();
    assert!(t.pixels() == before);
    assert_eq!(before.format(), PixelFormat::RGBA8);
}
