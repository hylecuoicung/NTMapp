//! NTMapp: in the running app every text names this build's product. The sources, the catalogs and the engine's
//! messages keep the original project's name, which the other tests read; `i18n::show_product_names` is the switch
//! the desktop app turns on as it starts.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use crate::PhotocraftApp;

/// The status bar with the dialog layer over it.
fn harness() -> Harness<'static, Box<PhotocraftApp>> {
    let app = PhotocraftApp::new(photocraft_engine::Session::new(), Default::default());
    let h = Harness::builder().with_size(egui::vec2(1200.0, 800.0)).with_max_steps(64).with_context(app.ctx().clone()).build_ui_state(
        |ui, app: &mut Box<PhotocraftApp>| {
            crate::panels::status_bar::status_bar(app, ui);
            crate::dialogs::run(app, ui);
        },
        app,
    );
    PhotocraftApp::setup_context(&h.ctx, Default::default());
    h
}

#[test]
fn messages_and_alerts_name_this_builds_product() {
    // the switch holds for the whole process, which this test has to itself under cargo nextest
    if std::env::var_os("NEXTEST").is_none() {
        eprintln!("skipped: run with cargo nextest");
        return;
    }
    let product = ntm_brand::photo::PRODUCT;
    let mut h = harness();
    let engine = "the profile has no colour transform PhotoCraft can use";
    h.state_mut().ui.status = engine.into();
    h.run_steps(3);
    assert!(h.query_by_label(engine).is_some(), "the engine's words, before the switch");
    crate::i18n::show_product_names();
    h.run_steps(3);
    let named = format!("the profile has no colour transform {product} can use");
    assert!(h.query_by_label(&named).is_some(), "the status bar names the product");
    assert_eq!(h.state().ui.status, engine, "only what is shown changes");
    // a path keeps the folder it names
    let path = "Saved /pictures/PhotoCraft/a.psd";
    h.state_mut().ui.status = path.into();
    h.run_steps(3);
    assert!(h.query_by_label(path).is_some(), "a folder's name is left alone");

    // an alert with the engine's words: its title is the app's name
    crate::dialogs::alerts::alert(h.state_mut(), "There were no source files that could be opened by PhotoCraft.");
    h.run_steps(4);
    h.get_by_role_and_label(Role::AlertDialog, product);
    h.get_by_role_and_label(Role::Heading, product);
    h.get_by_label(&format!("There were no source files that could be opened by {product}."));

    // translated text, in English and counted
    assert_eq!(crate::i18n::t("PhotoCraft Manages Colors"), format!("{product} Manages Colors"));
    let steps = |n| crate::i18n::trn(crate::i18n::current(), n, "{n} step has no PhotoCraft equivalent yet", "{n} steps have no PhotoCraft equivalent yet");
    assert_eq!(steps(1), format!("1 step has no {product} equivalent yet"));
    assert_eq!(steps(3), format!("3 steps have no {product} equivalent yet"));
}
