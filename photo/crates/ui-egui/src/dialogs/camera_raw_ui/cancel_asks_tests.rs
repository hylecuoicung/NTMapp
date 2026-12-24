//! NTMapp: Cancel and Escape while RAW Develop opens raws (upstream issue #27671): edits nothing stored are asked about
//! once, and without any the raws close at once.

use craft::ui::dialog::{PromptChoice, StandardPrompt};
use egui::{Key, Modifiers};
use serde_json::{Value, json};

use super::close::question;
use super::{PhotocraftApp, filmstrip, menu, settings};
use crate::canvas::testing;

/// Two raws in RAW Develop, the first shown.
fn two_raws() -> (Box<PhotocraftApp>, egui::Context) {
    let (mut app, dng) = super::tests::raw_app();
    let ctx = app.ctx().clone();
    for name in ["one.dng", "two.dng"] {
        app.open_bytes(name, &dng).unwrap();
    }
    filmstrip::open_held(&mut app, &ctx, 0).unwrap();
    frames(&mut app);
    (app, ctx)
}

/// Frames in which the workspace reports what a request did and the app takes it.
fn frames(app: &mut PhotocraftApp) {
    for _ in 0..3 {
        testing::frame(app);
    }
}

/// Sets `fields` of the workspace, as its controls do.
fn set(app: &mut PhotocraftApp, ctx: &egui::Context, fields: &Value) {
    menu(app, ctx, "filter.cameraRaw", &json!({"ui": {"set": fields}})).unwrap().unwrap();
    frames(app);
}

/// Escape on the workspace, again while something inside it (a field, a menu) takes the key first.
fn escape(app: &mut PhotocraftApp) {
    for _ in 0..4 {
        testing::key(app, Key::Escape, Modifiers::NONE);
        testing::frame(app);
        if question(app).is_some() || app.raw.is_none() {
            return;
        }
    }
    panic!("Escape neither closed RAW Develop nor asked");
}

#[test]
fn escape_asks_once_and_only_discard_loses_the_edits() {
    let (mut app, ctx) = two_raws();
    set(&mut app, &ctx, &json!({"exposure": 1.5}));
    // Neither Escape nor Enter in the question loses the edits.
    for key in [Key::Escape, Key::Enter] {
        escape(&mut app);
        assert!(question(&app).is_some(), "the edits are asked about");
        assert_eq!(app.session.documents().len(), 2, "nothing closes before the answer");
        testing::key(&mut app, key, Modifiers::NONE);
        testing::frame(&mut app);
        assert!(question(&app).is_none(), "{key:?} answers the question");
        assert_eq!(settings(&app).map(|s| s.exposure), Some(1.5), "{key:?} keeps the edits");
    }
    // The workspace is the same one, with its history.
    menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"undo": true}})).unwrap().unwrap();
    assert_eq!(settings(&app).map(|s| s.exposure), Some(0.0), "undo still takes the edit back");
    menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"redo": true}})).unwrap().unwrap();

    escape(&mut app);
    let id = question(&app).expect("the edits are asked about again");
    app.framework.dialogs.get_mut_by_id::<StandardPrompt>(id).unwrap().set_choice(PromptChoice::Proceed);
    crate::dialogs::testing::confirm(&mut app, id).unwrap();
    assert!(app.raw.is_none() && app.raw_shelf.is_empty(), "Discard closes RAW Develop");
    assert!(app.session.documents().is_empty(), "and every raw in it");
}

#[test]
fn a_rating_and_an_edit_of_a_raw_no_longer_shown_are_asked_about() {
    for edits in [vec![json!({"rating": 3})], vec![json!({"exposure": 1.0}), json!({"show": 1})]] {
        let (mut app, ctx) = two_raws();
        for fields in &edits {
            set(&mut app, &ctx, fields);
        }
        escape(&mut app);
        assert!(question(&app).is_some(), "{edits:?}");
    }
}

#[test]
fn nothing_to_lose_and_a_scripted_cancel_close_without_a_question() {
    let (mut app, ctx) = two_raws();
    // An edit taken back leaves nothing to lose.
    set(&mut app, &ctx, &json!({"exposure": 1.0}));
    menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"undo": true}})).unwrap().unwrap();
    frames(&mut app);
    escape(&mut app);
    assert!(app.raw.is_none() && question(&app).is_none(), "nothing changed: it closes at once");
    assert!(app.session.documents().is_empty(), "with its raws");

    let (mut app, ctx) = two_raws();
    set(&mut app, &ctx, &json!({"exposure": 1.0}));
    let reply = menu(&mut app, &ctx, "filter.cameraRaw", &json!({"ui": {"cancel": true}})).unwrap().unwrap();
    assert_eq!(reply, json!({"cancelled": true}));
    assert!(app.raw.is_none() && question(&app).is_none(), "a script's cancel is its answer");
}
