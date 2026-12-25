//! NTMapp: saves to a file with layers that can't keep all of the document.
use super::*;
use photocraft_doc::{LayerContent, StackMode};
use std::{cell::RefCell, rc::Rc};

type Written = Rc<RefCell<Vec<(String, bool)>>>;

/// A document with a smart object, in Stack Mode when `stacked`, and what each save wrote: its path, and whether the
/// exporter had to find every linked file.
fn app_with_stack(stacked: bool, files: Option<Arc<dyn Files>>) -> (Box<PhotocraftApp>, Written) {
    let mut app = app_with_docs_over(1, files);
    make_dirty(&mut app, 0);
    app.session
        .edit("paint", |doc, layer| {
            let bounds = doc.bounds();
            doc.layer_mut(layer.unwrap()).unwrap().surface_mut().unwrap().fill_rect(bounds, &[1.0, 0.0, 0.0, 1.0]);
            Ok(())
        })
        .unwrap();
    app.run("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
    app.session
        .edit("Stack Mode", |doc, layer| {
            let layer = doc.layer_mut(layer.unwrap()).unwrap();
            layer.name = "Crowd".into();
            let LayerContent::Smart(sm) = &mut layer.content else { panic!("a smart object") };
            sm.stack_mode = stacked.then_some(StackMode::Median);
            Ok(())
        })
        .unwrap();
    let written = Written::default();
    let log = written.clone();
    app.services.export = Some(Box::new(move |_: &photocraft_doc::Document, path: &str, settings: &crate::ExportSettings| {
        log.borrow_mut().push((path.into(), settings.require_linked_files));
        Ok((b"out".to_vec(), vec!["from the writer".into()]))
    }));
    app.services.write = Some(Box::new(|_: &str, _: &[u8]| Ok(())));
    (app, written)
}

fn state(app: &PhotocraftApp) -> (Option<String>, bool) {
    let st = app.session.active().unwrap();
    (st.path.clone(), st.is_dirty())
}

fn save_to(app: &mut PhotocraftApp, path: &str, tiff_layers: bool) -> String {
    let tiff = crate::tiff_options_ui::TiffChoice { layers: Some(tiff_layers), ..Default::default() };
    app.save_to(path.into(), crate::FormatChoices { tiff: Some(tiff), ..Default::default() }).unwrap()["warnings"].to_string()
}

#[test]
fn a_save_that_loses_a_stack_mode_is_a_copy_and_says_so() {
    for path in ["/pics/crowd.psd", "/pics/crowd.tif"] {
        let (mut app, written) = app_with_stack(true, None);
        let told = save_to(&mut app, path, true);
        assert!(told.contains("Crowd") && told.contains("Stack Mode") && told.contains("still has unsaved changes"), "{path}: {told}");
        assert_eq!(state(&app), (None, true), "{path}");
        let shown = &app.ui.notices.last().unwrap().lines;
        assert!(shown.iter().any(|l| l.contains("Stack Mode")) && shown.iter().any(|l| l == "from the writer"), "{path}: {shown:?}");
        // A copy may hold a lost link as pixels; the document's own file may not.
        assert_eq!(*written.borrow(), [(path.to_string(), false)]);

        // A document without unsaved changes isn't said to have some.
        let st = app.session.active_mut().unwrap();
        st.saved_revision = st.revision;
        let told = save_to(&mut app, path, true);
        assert!(told.contains("Stack Mode") && told.contains("is a copy") && !told.contains("unsaved"), "{path}: {told}");
        assert_eq!(state(&app), (None, false), "{path}");
        assert_eq!(written.borrow_mut().pop(), Some((path.to_string(), false)));

        let doc = app.session.active().unwrap().doc.clone();
        let told = crate::view_cmds::write_copy(&mut app, &doc, path, crate::FormatChoices::default()).unwrap()["warnings"].to_string();
        assert!(told.contains("Stack Mode") && !told.contains("unsaved"), "Save a Copy to {path}: {told}");

        let (mut app, written) = app_with_stack(false, None);
        assert_eq!(save_to(&mut app, path, true), r#"["from the writer"]"#, "{path}");
        assert_eq!(state(&app), (Some(path.into()), false), "{path} holds the document");
        assert_eq!(*written.borrow(), [(path.to_string(), true)]);
    }
    // Discard Layers was the user's own choice.
    let (mut app, _) = app_with_stack(true, None);
    assert_eq!(save_to(&mut app, "/pics/crowd.tif", false), r#"["from the writer"]"#);
    assert_eq!(state(&app), (None, true));
}

#[test]
fn file_save_does_not_write_over_a_layered_tiff_that_would_lose_a_stack_mode() {
    let (mut app, written) = app_with_stack(true, Some(Arc::new(ScriptedFiles::answering(vec![Picked::Paths(vec!["other.pcraft".into()])]))));
    app.session.active_mut().unwrap().path = Some("/pics/crowd.tif".into());
    let ctx = app.ctx().clone();
    let _ = crate::menus::invoke(&mut app, &ctx, "file.save", json!({}));
    assert!(written.borrow().iter().all(|(path, _)| path != "/pics/crowd.tif"), "{:?}", written.borrow());
    let shown = &app.ui.notices.first().unwrap().lines;
    assert!(shown.iter().any(|l| l.contains("Stack Mode")) && shown.iter().any(|l| l.contains(".pcraft")), "{shown:?}");
}

/// Closing, Save, a PSD: the question comes back, now with the reason.
#[test]
fn closing_with_a_lossy_save_says_why_the_document_stays_open() {
    let _gpu = photocraft_testkit::gpu_lock();
    let (app, written) = app_with_stack(true, Some(Arc::new(ScriptedFiles::answering(vec![Picked::Paths(vec!["crowd.psd".into()])]))));
    let mut h: Prompted = egui_kittest::Harness::builder().with_size(egui::vec2(800.0, 600.0)).with_context(app.ctx().clone()).build_ui_state(
        |ui, app| {
            crate::dialogs::run(app, ui);
            app.poll_file_dialog();
        },
        app,
    );
    PhotocraftApp::setup_context(&h.ctx, crate::theme::AppTheme::pro());
    craft::ui::testing::windows::set_os(&h.ctx, craft::host::target::Os::Windows);
    assert!(intercept(h.state_mut(), "file.close", &Value::Null));
    h.run_steps(3);
    h.key_press(Key::S);
    h.run_steps(4);
    assert_eq!(*written.borrow(), [("crowd.psd".to_string(), false)]);
    let app = h.state();
    assert_eq!(app.session.documents().len(), 1, "the document stays open");
    assert!(app.session.documents()[0].is_dirty());
    let shown: Vec<&String> = app.ui.notices.iter().flat_map(|n| &n.lines).collect();
    assert!(shown.iter().any(|l| l.contains("Stack Mode")) && shown.iter().any(|l| l.contains("unsaved changes")), "{shown:?}");
}
