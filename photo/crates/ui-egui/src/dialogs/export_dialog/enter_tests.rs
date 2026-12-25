//! NTMapp: Enter in Export As is its Export button.

use craft::host::ScriptedFiles;
use egui::accesskit::Role;
use egui::{Event, Key};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use super::*;

/// One Enter asks for the file to write, as a click on Export… does: right after the dialog opened, with a typed scale in
/// the field that has the keyboard, and after a click on a check box.
#[test]
fn enter_is_export() {
    for touched in ["nothing", "the scale", "a check box"] {
        let files = Arc::new(ScriptedFiles::new());
        let services =
            crate::Services { files: Some(files.clone()), export: Some(Box::new(|_, _, _| Ok((b"file".to_vec(), Vec::new())))), ..Default::default() };
        let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), services);
        app.run("file.new", json!({"width": 120, "height": 80, "background": "white"})).unwrap();
        let ctx = app.ctx().clone();
        let mut h = Harness::builder().with_context(ctx.clone()).with_size(egui::vec2(1100.0, 800.0)).with_max_steps(64).build_eframe(move |_cc| app);
        h.run_steps(4);
        crate::menus::invoke(h.state_mut(), &ctx, COMMAND, json!({})).unwrap();
        h.run_steps(6);
        match touched {
            "the scale" => h.event(Event::Text("50".into())),
            "a check box" => h.get_by_role_and_label(Role::CheckBox, "Convert to sRGB").click(),
            _ => {}
        }
        h.run_steps(4);
        assert!(files.requests().is_empty(), "{touched}: nothing is asked yet");
        h.key_press(Key::Enter);
        h.run_steps(4);
        assert_eq!(files.requests().len(), 1, "{touched}: one Enter asks where to save");
    }
}
