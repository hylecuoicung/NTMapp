//! NTMapp: in the running app every text names this build's product. The sources, the catalogs and the engine's
//! messages keep the original project's name, which the other tests read; `show_product_names` is the switch the
//! desktop app turns on as it starts.

use crate::support::{Drive, Launch, driver};
use egui_kittest::kittest::Queryable;
use filmcraft_ui_egui::i18n::show_product_names;
use serde_json::json;

driver! {
    Driver
}

/// What the main window shows of `text`: the engine's words before the switch, the product's after it.
#[test]
fn messages_and_dialogs_name_this_builds_product() {
    // the switch holds for the whole process, which this test has to itself under cargo nextest
    if std::env::var_os("NEXTEST").is_none() {
        eprintln!("skipped: run with cargo nextest");
        return;
    }
    let product = ntm_brand::editor::PRODUCT;
    let mut d = Driver::demo();
    let engine = "12-bit Motion JPEG is not supported by FilmCraft frames";
    d.app().ui.status = engine.into();
    d.frames(2);
    assert!(d.harness.query_by_label(engine).is_some(), "the engine's words, before the switch");
    show_product_names();
    d.frames(2);
    let named = format!("12-bit Motion JPEG is not supported by {product} frames");
    assert!(d.harness.query_by_label(&named).is_some(), "the status bar still says {:?}", d.find_element("status.text"));
    assert_eq!(d.app().ui.status, engine, "only what is shown changes");
    // a path keeps the folder it names
    let path = "Exporting /media/FilmCraft/cut.mp4";
    d.app().ui.status = path.into();
    d.frames(2);
    assert!(d.harness.query_by_label(path).is_some(), "a folder's name is left alone");

    // the window that opens when a panel fails: its title is translated text, its message the engine's
    d.app().ui_error = Some("no FilmCraft panel".into());
    d.frames(3);
    for text in [format!("{product} hit an error"), format!("no {product} panel")] {
        assert!(d.harness.query_all_by_label(&text).next().is_some(), "{text:?} is not on the window");
    }
}

/// The app's own set of shortcuts goes by the product's name in the dialog, and is kept under its own. So do the commands.
#[test]
fn the_apps_own_shortcuts_are_named_after_the_product() {
    if std::env::var_os("NEXTEST").is_none() {
        eprintln!("skipped: run with cargo nextest");
        return;
    }
    show_product_names();
    let mut d = Driver::demo();
    let kept = d.exec("shortcuts.presets", json!({}))["active"].clone();
    let own = format!("{} Default", ntm_brand::editor::PRODUCT);
    assert_ne!(kept, json!(own), "the premise");
    d.menu("app.keyboardShortcuts");
    assert!(d.harness.query_all_by_value(&own).next().is_some(), "the dialog does not say {own}");
    let help = format!("{} Help…", ntm_brand::editor::PRODUCT);
    assert!(d.harness.query_all_by_label_contains(&help).next().is_some(), "no command is called {help}");
    assert!(d.harness.query_all_by_label_contains("FilmCraft Help…").next().is_none(), "one goes by another name");
    d.ok("ui.key", json!({"key": "Enter"}));
    d.frames(3);
    assert!(d.harness.query_all_by_value(&own).next().is_none(), "the dialog is closed");
    assert_eq!(d.exec("shortcuts.presets", json!({}))["active"], kept);
}
