//! Enter and Escape in RAW Develop with two photos, and in the Save Images window over it: the whole app, driven as a
//! user drives it.

use egui::accesskit::Role;
use egui::{Event, Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use photocraft_raw::testgen::{DngSpec, mosaic, scene};
use serde_json::{Value, json};

use super::{PhotocraftApp, describe, menu};

type App = Harness<'static, Box<PhotocraftApp>>;

/// RAW Develop with the photos "One.dng" and "Two.dng".
fn two_photos() -> App {
    let mut h = Harness::builder().with_size(vec2(1366.0, 700.0)).with_max_steps(64).build_eframe(|cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let import = |name: &str, bytes: &[u8], options: &photocraft_io::ImportOptions| {
            photocraft_io::import_with_options(name, bytes, options).map(|read| (read.document, read.warnings)).map_err(|error| error.to_string())
        };
        let services = crate::Services { import: Some(Box::new(import)), ..Default::default() };
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), services);
        app.background_jobs = false;
        let photo = DngSpec::cfa(96, 64, mosaic(&scene(96, 64), 96, [0, 1, 1, 2], 0, 30000)).build();
        for name in ["One.dng", "Two.dng"] {
            app.open_bytes(name, &photo).expect("the photo opens");
        }
        app
    });
    h.run_steps(12);
    assert!(h.state().raw.is_some(), "RAW Develop shows the photos");
    h
}

fn press(h: &mut App, key: Key) {
    h.key_press(key);
    h.run_steps(6);
}

/// Asks RAW Develop for `set`, as the control channel does.
fn set(h: &mut App, set: &Value) {
    let ctx = h.ctx.clone();
    menu(h.state_mut(), &ctx, "filter.cameraRaw", &json!({"ui": {"set": set}})).expect("RAW Develop answers").expect("it does so");
    h.run_steps(6);
}

/// What the Save Images window holds, while it is open.
fn saving(h: &App) -> Option<Value> {
    let save = describe(h.state())["saveImages"].clone();
    (save["windowOpen"] == true).then(|| save["options"].clone())
}

/// Clicks into the field for the quality and types `quality` there.
fn type_quality(h: &mut App, quality: &str) {
    let field = h.query_all_by_role(Role::SpinButton).find(|field| field.accesskit_node().label().is_some_and(|label| label.starts_with("Quality")));
    field.expect("JPEG has a quality").click();
    h.run_steps(4);
    assert!(h.ctx.text_edit_focused(), "the field has the keyboard");
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
    h.event(Event::Text(quality.into()));
    h.run_steps(4);
}

/// A click on a photo leaves the keyboard on the filmstrip, whose own Escape is to pick one photo alone.
#[test]
fn escape_closes_raw_develop_after_a_click_on_a_photo() {
    for name in ["One.dng", "Two.dng"] {
        let mut h = two_photos();
        let tile = h.query_all_by_role(Role::ListItem).find(|tile| tile.accesskit_node().label().is_some_and(|label| label.starts_with(name)));
        tile.expect("the filmstrip shows it").click();
        h.run_steps(6);
        assert!(h.state().raw.is_some(), "a click shows the photo");
        press(&mut h, Key::Escape);
        assert!(h.state().raw.is_none(), "one Escape closes RAW Develop after a click on {name}");
    }
}

#[test]
fn enter_in_a_field_of_save_images_saves_what_was_typed() {
    let folder = tempfile::tempdir().expect("a folder");
    let mut h = two_photos();
    set(&mut h, &json!({"saveImages": true}));
    set(&mut h, &json!({"saveOptions": {"destination": "newLocation", "folder": folder.path(), "format": "jpeg", "quality": 9}}));
    type_quality(&mut h, "3");
    press(&mut h, Key::Enter);
    assert!(h.state().raw.is_some(), "RAW Develop stays open: {}", h.state().ui.status);
    assert_eq!(saving(&h), None, "the window closes");
    assert!(folder.path().join("One.jpg").is_file(), "the photo is saved: {}", h.state().ui.status);
    set(&mut h, &json!({"saveImages": true}));
    assert_eq!(saving(&h).expect("it opens again")["quality"], 3);
}

/// Save is disabled as long as it has no folder to save in. Enter went on to RAW Develop then and opened the photos.
#[test]
fn enter_in_save_images_does_nothing_while_it_cannot_save() {
    let mut h = two_photos();
    set(&mut h, &json!({"saveImages": true}));
    set(&mut h, &json!({"saveOptions": {"destination": "newLocation", "folder": "", "format": "jpeg"}}));
    type_quality(&mut h, "3");
    press(&mut h, Key::Enter);
    assert!(h.state().raw.is_some(), "RAW Develop stays open: {}", h.state().ui.status);
    assert!(saving(&h).is_some(), "and so does the window");
    press(&mut h, Key::Escape);
    assert!(h.state().raw.is_some() && saving(&h).is_none(), "one Escape closes the window alone");
}
