//! NTMapp: the keys, the commands and the pointer while Puppet Warp or Perspective Warp is open: the whole app, driven
//! as a user drives it. They are the warp's until it is committed or cancelled, and none reaches the document behind it.

use std::sync::Arc;

use craft::imaging::ui::warp::pin::Pin;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use photocraft_doc::{DocId, Document, LayerId};
use serde_json::json;

use crate::PhotocraftApp;
use crate::canvas::testing::to_screen;
use crate::shortcut_dispatch::tests::tap;
use crate::state::Tool;

type App = Harness<'static, Box<PhotocraftApp>>;

const PUPPET: &str = "edit.puppetWarp";
const PERSPECTIVE: &str = "edit.perspectiveWarp";

/// A 400 × 300 document at 100 % whose second layer has a block from (50, 50) to (350, 250), changed by `setup`, and
/// then the warp `id` open on that layer. With `clicked` the picture has the keyboard, as after any click on it.
fn open_with(id: &str, clicked: bool, setup: fn(&mut PhotocraftApp)) -> App {
    let mut h = Harness::builder().with_size(vec2(1440.0, 900.0)).with_max_steps(64).build_eframe(move |cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"width": 400, "height": 300})).expect("a document");
        app.run("layer.new.layer", json!({})).expect("a layer");
        app.run("select.rect", json!({"x": 50, "y": 50, "width": 300, "height": 200})).expect("a block");
        app.run("edit.fill", json!({"color": "#ff0000"})).expect("a fill");
        app.run("select.deselect", json!({})).expect("no selection");
        app.ui.tool = Tool::Move;
        app.background_jobs = false;
        setup(&mut app);
        app
    });
    h.run_steps(8);
    tap(&mut h, Key::Num1, Modifiers::COMMAND);
    h.run_steps(12);
    if clicked {
        click(&mut h, [200.0, 150.0]);
    }
    let ctx = h.ctx.clone();
    crate::menus::invoke(h.state_mut(), &ctx, id, json!({})).expect("the warp opens");
    h.run_steps(4);
    assert!(warping(&h), "{id} is open");
    h
}

fn open(id: &str) -> App {
    open_with(id, true, |_| {})
}

fn warping(h: &App) -> bool {
    h.state().distort.active()
}

fn pins(h: &App) -> Vec<Pin> {
    h.state().distort.puppet.as_ref().expect("Puppet Warp is open").warp.pins().to_vec()
}

fn planes(h: &App) -> usize {
    h.state().distort.perspective.as_ref().expect("Perspective Warp is open").warp.planes().len()
}

/// The document, how many steps its history has and its active layer.
type Behind = (Arc<Document>, usize, Option<LayerId>);

fn behind(h: &App) -> Behind {
    let open = h.state().session.active().expect("a document");
    (open.doc.clone(), open.history.past_len(), open.active_layer)
}

/// The document behind the warp is the one it was: the same content, history and active layer.
fn assert_untouched(h: &App, before: &Behind, after: &str) {
    let now = behind(h);
    assert_eq!((now.1, now.2), (before.1, before.2), "{after}: the history or the active layer changed");
    assert!(Arc::ptr_eq(&now.0, &before.0), "{after}: the document changed");
}

fn pointer(h: &mut App, at: [f64; 2], button: PointerButton, pressed: bool) {
    let pos = to_screen(h.state(), at);
    h.event(Event::PointerMoved(pos));
    h.run_steps(1);
    h.event(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
    h.run_steps(1);
}

fn click_with(h: &mut App, at: [f64; 2], button: PointerButton) {
    pointer(h, at, button, true);
    pointer(h, at, button, false);
    h.run_steps(2);
}

fn click(h: &mut App, at: [f64; 2]) {
    click_with(h, at, PointerButton::Primary);
}

/// A drag from `from` to `to`, in document px.
fn drag(h: &mut App, from: [f64; 2], to: [f64; 2]) {
    pointer(h, from, PointerButton::Primary, true);
    for t in [0.25, 0.5, 0.75, 1.0] {
        let pos = to_screen(h.state(), [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]);
        h.event(Event::PointerMoved(pos));
        h.run_steps(1);
    }
    pointer(h, to, PointerButton::Primary, false);
    h.run_steps(2);
}

fn press(h: &mut App, key: Key) {
    tap(h, key, Modifiers::NONE);
    h.run_steps(5);
}

fn lists_open(h: &App) -> usize {
    craft::ui::runtime::overlay::open_popups(&h.ctx).len()
}

fn open_list(h: &mut App, list: &str) {
    h.get_by_role_and_label(Role::ComboBox, list).click();
    h.run_steps(6);
    assert_eq!(lists_open(h), 1, "{list} opens on a click");
}

/// Puppet Warp open with one pin, placed and dragged, so a commit changes the layer.
fn bent() -> App {
    let mut h = open(PUPPET);
    drag(&mut h, [100.0, 100.0], [100.0, 70.0]);
    let pins = pins(&h);
    assert!(pins.len() == 1 && pins[0].at != pins[0].rest, "the drag placed a pin and moved it");
    h
}

/// Perspective Warp open on one plane, with the Warp tab clicked last.
fn planned() -> App {
    let mut h = open(PERSPECTIVE);
    drag(&mut h, [80.0, 80.0], [300.0, 200.0]);
    assert_eq!(planes(&h), 1, "the drag drew a plane");
    h.query_all_by_label("Warp").next().expect("the Warp tab").click();
    h.run_steps(4);
    h
}

#[test]
fn undo_and_redo_step_the_pins_and_leave_the_document_alone() {
    let mut h = open(PUPPET);
    let before = behind(&h);
    let live = |h: &App, id: &str| crate::menus::is_enabled(h.state(), id);
    click(&mut h, [100.0, 100.0]);
    click(&mut h, [300.0, 200.0]);
    assert_eq!(pins(&h).len(), 2, "each click on the mesh places a pin");
    for left in [1, 0] {
        assert!(live(&h, "edit.undo"), "a pin step is left to undo");
        tap(&mut h, Key::Z, Modifiers::COMMAND);
        assert_eq!(pins(&h).len(), left, "Undo takes one pin back");
    }
    tap(&mut h, Key::Z, Modifiers::COMMAND);
    assert_untouched(&h, &before, "Undo with no pin step left");
    assert!(!live(&h, "edit.undo"), "and the menu item is greyed");
    for back in [1, 2] {
        assert!(live(&h, "edit.redo"), "a pin step is left to redo");
        tap(&mut h, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(pins(&h).len(), back, "Redo brings one pin back");
    }
    assert!(!live(&h, "edit.redo"), "no pin step is left to redo");
    assert_untouched(&h, &before, "Undo and Redo");
}

#[test]
fn undo_and_redo_step_the_planes_and_leave_the_document_alone() {
    let mut h = open(PERSPECTIVE);
    let before = behind(&h);
    drag(&mut h, [80.0, 80.0], [300.0, 200.0]);
    assert_eq!(planes(&h), 1, "the drag drew a plane");
    tap(&mut h, Key::Z, Modifiers::COMMAND);
    assert_eq!(planes(&h), 0, "Undo takes the plane back");
    tap(&mut h, Key::Z, Modifiers::COMMAND);
    assert_untouched(&h, &before, "Undo with no plane step left");
    tap(&mut h, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(planes(&h), 1, "Redo brings it back");
    assert_untouched(&h, &before, "Undo and Redo");
}

#[test]
fn delete_and_backspace_remove_the_picked_pin_and_never_the_layer() {
    for key in [Key::Delete, Key::Backspace] {
        let mut h = open(PUPPET);
        let before = behind(&h);
        click(&mut h, [100.0, 100.0]);
        click(&mut h, [300.0, 200.0]);
        tap(&mut h, key, Modifiers::NONE);
        assert_eq!(pins(&h).len(), 1, "{key:?} removes the pin just placed");
        tap(&mut h, Key::Z, Modifiers::COMMAND);
        assert_eq!(pins(&h).len(), 2, "one Undo brings it back");
        for _ in 0..4 {
            tap(&mut h, key, Modifiers::NONE);
        }
        assert_untouched(&h, &before, &format!("{key:?} with no pin picked"));
        assert!(warping(&h), "{key:?} leaves the warp open");
    }
    let mut h = open(PERSPECTIVE);
    let before = behind(&h);
    for key in [Key::Delete, Key::Backspace] {
        tap(&mut h, key, Modifiers::NONE);
        assert_untouched(&h, &before, &format!("Perspective Warp, {key:?}"));
    }
}

#[test]
fn arrows_move_the_picked_pin_and_not_the_layer() {
    let mut h = open(PUPPET);
    let before = behind(&h);
    click(&mut h, [100.0, 100.0]);
    let placed = pins(&h)[0];
    tap(&mut h, Key::ArrowRight, Modifiers::NONE);
    let near = pins(&h)[0];
    assert!(near.at.x > placed.at.x && near.rest == placed.rest, "the arrow moves the pin, not its place on the mesh");
    tap(&mut h, Key::ArrowUp, Modifiers::SHIFT);
    let far = pins(&h)[0];
    assert!(near.at.y - far.at.y > near.at.x - placed.at.x, "Shift moves it farther");
    assert_untouched(&h, &before, "the arrows");
}

/// Keys and menu items that would change the document, or put a tool of it on top, wait for the warp.
#[test]
fn the_documents_keys_and_commands_wait_for_the_warp() {
    let (none, command, alt) = (Modifiers::NONE, Modifiers::COMMAND, Modifiers::ALT);
    for id in [PUPPET, PERSPECTIVE] {
        let mut h = open(id);
        let before = behind(&h);
        let keys = [
            (Key::B, none),
            (Key::E, none),
            (Key::ArrowLeft, none),
            (Key::Num5, none),
            (Key::J, command),
            (Key::E, command),
            (Key::I, command),
            (Key::T, command),
            (Key::Delete, alt),
        ];
        for (key, mods) in keys {
            tap(&mut h, key, mods);
            let after = format!("{id}: {mods:?} {key:?}");
            assert_untouched(&h, &before, &after);
            assert_eq!(h.state().ui.tool, Tool::Move, "{after} changed the tool");
            assert!(warping(&h) && h.state().ui.transform.is_none() && !h.state().dialog_open(), "{after} opened something over the warp");
        }
        tap(&mut h, Key::S, command);
        assert_untouched(&h, &before, &format!("{id}: Save"));
        assert!(h.state().ui.status.contains("Commit or cancel the warp first"), "{id}: Save by key says why: {:?}", h.state().ui.status);
        let ctx = h.ctx.clone();
        for item in ["layer.delete", "image.adjustments.invert", "edit.freeTransform", "image.imageSize", "file.save"] {
            assert!(!crate::menus::is_enabled(h.state(), item), "{id}: {item} is greyed");
            assert!(crate::menus::invoke(h.state_mut(), &ctx, item, json!({})).is_err(), "{id}: {item} says why it does not run");
            h.run_steps(2);
            assert_untouched(&h, &before, &format!("{id}: {item}"));
        }
    }
}

#[test]
fn the_view_keys_stay_live_while_a_warp_is_open() {
    let mut h = open(PUPPET);
    let scale = |h: &App| to_screen(h.state(), [100.0, 0.0]).x - to_screen(h.state(), [0.0, 0.0]).x;
    let before = scale(&h);
    tap(&mut h, Key::Minus, Modifiers::COMMAND);
    h.run_steps(12);
    let out = scale(&h);
    assert!(out < before, "Zoom Out makes the picture smaller");
    tap(&mut h, Key::Num0, Modifiers::COMMAND);
    h.run_steps(12);
    assert!(scale(&h) > out, "Fit on Screen shows it larger again");
    assert!(warping(&h));
}

#[test]
fn a_drag_beside_the_mesh_is_not_the_tools() {
    let tools: [fn(&mut PhotocraftApp); 4] =
        [|app| app.ui.tool = Tool::Move, |app| app.ui.tool = Tool::Brush, |app| app.ui.tool = Tool::RectMarquee, |app| app.ui.tool = Tool::Crop];
    for setup in tools {
        let mut h = open_with(PUPPET, false, setup);
        let (before, tool) = (behind(&h), h.state().ui.tool);
        drag(&mut h, [6.0, 10.0], [12.0, 280.0]);
        assert_untouched(&h, &before, &format!("a drag with {tool:?}"));
        assert!(warping(&h) && !crate::crop_ui::pending(h.state()), "{tool:?}: the warp stays open, alone");
        assert!(pins(&h).is_empty(), "{tool:?}: no pin is placed off the mesh");
        click(&mut h, [100.0, 100.0]);
        assert_eq!(pins(&h).len(), 1, "{tool:?}: a click on the mesh places one");
    }
}

#[test]
fn enter_commits_a_pin_just_dragged_and_escape_drops_it() {
    let mut h = bent();
    let before = behind(&h);
    press(&mut h, Key::Enter);
    assert!(!warping(&h), "Enter commits the warp");
    assert_eq!(behind(&h).1, before.1 + 1, "in one step");

    let mut h = bent();
    let before = behind(&h);
    press(&mut h, Key::Escape);
    assert!(!warping(&h), "Escape cancels the warp");
    assert_untouched(&h, &before, "Escape");
}

/// With nothing placed yet both keys end the warp, whether the picture has the keyboard or nothing has, and Escape does
/// not go on to the selection behind it.
#[test]
fn enter_and_escape_close_a_warp_just_opened_and_keep_the_selection() {
    let select: fn(&mut PhotocraftApp) = |app| {
        app.run("select.rect", json!({"x": 60, "y": 60, "width": 200, "height": 120})).expect("a selection");
    };
    let mut left_open = Vec::new();
    for id in [PUPPET, PERSPECTIVE] {
        for clicked in [true, false] {
            for key in [Key::Enter, Key::Escape] {
                let mut h = open_with(id, clicked, select);
                let before = behind(&h);
                assert!(before.0.selection.is_some(), "something is selected");
                press(&mut h, key);
                if warping(&h) || h.state().session.active().expect("a document").doc.selection.is_none() {
                    left_open.push(format!("{id}, clicked {clicked}: {key:?}"));
                } else {
                    assert_untouched(&h, &before, &format!("{id}: {key:?}"));
                }
            }
        }
    }
    assert!(left_open.is_empty(), "the warp or the selection did not take the key as it should: {left_open:#?}");
}

#[test]
fn enter_and_escape_are_the_warps_after_a_pick_from_the_bars_list() {
    for key in [Key::Enter, Key::Escape] {
        let mut h = bent();
        let before = behind(&h);
        open_list(&mut h, "Mode");
        h.query_all_by_label("Rigid").next().expect("the entry").click();
        h.run_steps(6);
        assert!(warping(&h) && lists_open(&h) == 0, "a pick closes the list and keeps the warp open");
        press(&mut h, key);
        assert!(!warping(&h), "{key:?} ends the warp");
        assert_eq!(lists_open(&h), 0, "{key:?} opens no list");
        assert_eq!(behind(&h).1, before.1 + usize::from(key == Key::Enter), "{key:?}: only Enter adds a step");
    }
}

#[test]
fn enter_and_escape_are_perspective_warps_after_its_tab_was_clicked() {
    for key in [Key::Enter, Key::Escape] {
        let mut h = planned();
        press(&mut h, key);
        assert!(!warping(&h), "{key:?} ends the warp");

        let mut h = planned();
        let before = behind(&h);
        drag(&mut h, [300.0, 200.0], [320.0, 230.0]);
        press(&mut h, key);
        assert!(!warping(&h), "{key:?} ends the warp after a corner was dragged");
        assert_eq!(behind(&h).1, before.1 + usize::from(key == Key::Enter), "{key:?}: only Enter adds a step");
    }
}

/// Enter in a field of the bar enters the value; the next Enter commits. Escape in it puts the value back and leaves the
/// warp open.
#[test]
fn a_field_of_the_bar_keeps_its_enter_and_escape() {
    let expansion = |h: &App| h.state().distort.puppet.as_ref().expect("Puppet Warp is open").warp.options().expansion;
    let type_in = |h: &mut App, value: &str| {
        h.get_by_role_and_label(Role::SpinButton, "Expansion").click();
        h.run_steps(4);
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.run_steps(2);
        h.event(Event::Text(value.into()));
        h.run_steps(3);
    };
    let mut h = bent();
    let (before, first) = (behind(&h), expansion(&h));
    type_in(&mut h, "14");
    press(&mut h, Key::Escape);
    assert!(warping(&h), "Escape in the field keeps the warp open");
    assert_eq!(expansion(&h), first, "and puts the value back");

    type_in(&mut h, "14");
    press(&mut h, Key::Enter);
    assert!(warping(&h), "Enter in the field keeps the warp open");
    assert_eq!(expansion(&h), 14.0, "and enters the value");
    assert_untouched(&h, &before, "Enter in the field");
    press(&mut h, Key::Enter);
    assert!(!warping(&h), "the next Enter commits");
    assert_eq!(behind(&h).1, before.1 + 1, "in one step");
}

#[test]
fn an_open_list_and_the_pin_menu_keep_enter_and_escape() {
    let mut h = bent();
    let before = behind(&h);
    open_list(&mut h, "Mode");
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::Enter);
    assert!(warping(&h) && lists_open(&h) == 0, "Enter picks the row and keeps the warp open");
    open_list(&mut h, "Mode");
    press(&mut h, Key::Escape);
    assert!(warping(&h) && lists_open(&h) == 0, "Escape closes the list and keeps the warp open");

    click_with(&mut h, [200.0, 150.0], PointerButton::Secondary);
    assert!(crate::puppet_ui::menu_open(h.state()), "a right-click on the mesh opens the pin menu");
    press(&mut h, Key::Escape);
    assert!(warping(&h) && !crate::puppet_ui::menu_open(h.state()), "Escape closes the pin menu only");
    assert_untouched(&h, &before, "the list and the menu");
}

/// The panels run most of their commands without the menus' gate: they wait for the warp too, or Ctrl+Z, which steps the
/// warp, could not take them back. Picking a row still works.
#[test]
fn changes_made_in_the_panels_wait_for_the_warp() {
    for id in [PUPPET, PERSPECTIVE] {
        let mut h = open(id);
        let before = behind(&h);
        let ctx = h.ctx.clone();
        let (below, layer) = (before.0.layers[0].id, before.2.expect("a layer"));
        let actions = [
            ("layer.setProps", json!({"layer": below.0, "opacity": 0.5})),
            ("layer.setProps", json!({"layer": below.0, "visible": false})),
            ("layer.setProps", json!({"layer": layer.0, "locks": {"all": true}})),
            ("layer.renameLayer", json!({"layer": below.0, "name": "Renamed"})),
            ("select.loadSelection", json!({"channel": "transparency", "layer": layer.0, "operation": "replace"})),
        ];
        for (action, params) in actions {
            h.state_mut().ui.status.clear();
            crate::panels::layers_events::run_actions(h.state_mut(), &ctx, vec![(action.into(), params.clone())]);
            assert!(h.state().ui.status.contains("Commit or cancel the warp first"), "{id}: {action} says why: {:?}", h.state().ui.status);
            h.run_steps(2);
            assert_untouched(&h, &before, &format!("{id}: {action} {params}"));
        }
        crate::layer_props_ui::run(h.state_mut(), "layer.translate", json!({"dx": 20, "dy": 0}));
        assert_untouched(&h, &before, &format!("{id}: a position typed in Properties"));

        crate::panels::layers_events::run_actions(h.state_mut(), &ctx, vec![("layer.select".into(), json!({"layer": below.0, "mode": "replace"}))]);
        h.run_steps(2);
        assert_eq!(behind(&h).2, Some(below), "{id}: a click picks a row");
        assert!(warping(&h), "{id}: and the warp stays open");
    }
}

/// The two warps, each with something moved.
const WARPED: [fn() -> App; 2] = [bent, || {
    let mut h = planned();
    drag(&mut h, [300.0, 200.0], [320.0, 230.0]);
    h
}];

/// Runs frames until the background jobs have ended. No deadline of its own: the test runner's timeout catches a job
/// that never ends.
fn finish_jobs(h: &mut App) {
    while h.state().session.has_jobs() {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    h.run_steps(5);
}

/// A warp the engine refuses stays open with what was placed, so that it can be committed once the layer takes it: also
/// when the refusal comes from a background job, as in the desktop app.
#[test]
fn a_refused_commit_keeps_the_warp_open() {
    for (open, background) in WARPED.into_iter().flat_map(|open| [(open, false), (open, true)]) {
        let mut h = open();
        h.state_mut().background_jobs = background;
        let layer = behind(&h).2.expect("a layer");
        let placed = |h: &App| h.state().distort.describe();
        let lock = |h: &mut App, on: bool| {
            h.state_mut().session.execute("layer.setProps", json!({"layer": layer.0, "locks": {"all": on}})).expect("the lock");
            h.run_steps(2);
        };
        lock(&mut h, true);
        let (before, warp) = (behind(&h), placed(&h));
        press(&mut h, Key::Enter);
        finish_jobs(&mut h);
        assert!(warping(&h), "the refused warp stays open (background: {background})");
        assert_eq!(placed(&h), warp, "with everything placed");
        assert!(h.state().ui.status_error && h.state().ui.status.contains("locked"), "the status line says why: {:?}", h.state().ui.status);
        assert_untouched(&h, &before, "the refused commit");
        lock(&mut h, false);
        let past = behind(&h).1;
        press(&mut h, Key::Enter);
        finish_jobs(&mut h);
        assert!(!warping(&h), "Enter commits it once the layer is unlocked (background: {background})");
        assert_eq!(behind(&h).1, past + 1, "in one step");
    }
}

/// Cancel in the progress window of a committed warp gives the warp back, not the bare layer; with another document at
/// the front it is gone.
#[test]
fn a_cancelled_commit_gives_the_warp_back() {
    for open in WARPED {
        for elsewhere in [false, true] {
            let mut h = open();
            h.state_mut().background_jobs = true;
            let (before, warp) = (behind(&h), h.state().distort.describe());
            super::open_warp::finish(h.state_mut(), true);
            let job = h.state().session.active_job().expect("the warp runs as a job").id;
            assert!(!warping(&h), "the warp closes while it is applied");
            if elsewhere {
                h.state_mut().run("file.new", json!({"width": 40, "height": 30})).expect("another document");
            }
            assert!(crate::jobs_ui::cancel(h.state_mut(), job), "the job is cancelled");
            finish_jobs(&mut h);
            assert_eq!(warping(&h), !elsewhere, "the warp is open again on its own document only");
            if !elsewhere {
                assert_eq!(h.state().distort.describe(), warp, "with everything placed");
                assert_untouched(&h, &before, "the cancelled commit");
            }
        }
    }
}

/// Another document comes to the front, as by File › New, File › Open or a click on its tab. Returns the warp's own.
fn leave_for_another(h: &mut App) -> DocId {
    let home = h.state().session.active().expect("a document").doc.id;
    h.state_mut().run("file.new", json!({"width": 40, "height": 30})).expect("another document");
    h.run_steps(3);
    finish_jobs(h);
    assert!(!warping(h), "the warp does not follow to the other document");
    assert_ne!(h.state().session.active().expect("a document").doc.id, home, "which stays at the front");
    home
}

/// The document `id`, open behind another one.
fn document(h: &App, id: DocId) -> &photocraft_engine::DocState {
    h.state().session.documents().iter().find(|st| st.doc.id == id).expect("the document is open")
}

/// A warp left open for another document applies in its own, in one step and with the pixels Enter gives it, as an open
/// Free Transform does. It was gone without a word.
#[test]
fn a_warp_left_for_another_document_applies_in_its_own() {
    for (open, background) in WARPED.into_iter().flat_map(|open| [(open, false), (open, true)]) {
        let warped = |leave: bool| {
            let mut h = open();
            h.state_mut().background_jobs = background;
            let (_, past, layer) = behind(&h);
            let home = if leave {
                leave_for_another(&mut h)
            } else {
                press(&mut h, Key::Enter);
                finish_jobs(&mut h);
                h.state().session.active().expect("a document").doc.id
            };
            let state = document(&h, home);
            assert_eq!(state.history.past_len(), past + 1, "in one step (left: {leave}, background: {background})");
            state.doc.layer(layer.expect("a layer")).expect("the layer").surface().expect("its pixels").clone()
        };
        assert!(warped(true) == warped(false), "the warp left behind is the one Enter commits (background: {background})");
    }
}

/// A warp that moved nothing leaves no step in its document, and one the engine refuses neither: then the status line
/// says why.
#[test]
fn a_warp_left_with_nothing_to_apply_ends() {
    for id in [PUPPET, PERSPECTIVE] {
        let mut h = open(id);
        let before = behind(&h);
        let home = leave_for_another(&mut h);
        assert!(Arc::ptr_eq(&document(&h, home).doc, &before.0), "{id}: nothing was moved");
    }
    for (open, background) in WARPED.into_iter().flat_map(|open| [(open, false), (open, true)]) {
        let mut h = open();
        h.state_mut().background_jobs = background;
        let layer = behind(&h).2.expect("a layer");
        h.state_mut().session.execute("layer.setProps", json!({"layer": layer.0, "locks": {"all": true}})).expect("the lock");
        h.run_steps(2);
        let before = behind(&h);
        let home = leave_for_another(&mut h);
        assert!(Arc::ptr_eq(&document(&h, home).doc, &before.0), "the locked layer stays (background: {background})");
        let status = &h.state().ui;
        assert!(status.status_error && status.status.contains("locked"), "the status line says why: {:?}", status.status);
    }
}

/// Another document at the front for a moment only, as for its save from the unsaved-changes question, leaves the warp
/// open with everything placed.
#[test]
fn a_moment_at_another_document_keeps_the_warp_open() {
    for open in WARPED {
        let mut h = open();
        let (before, warp) = (behind(&h), h.state().distort.describe());
        h.state_mut().run("file.new", json!({"width": 40, "height": 30})).expect("another document");
        assert!(!warping(&h), "no warp over the other document");
        assert!(h.state_mut().session.set_active(0), "the warp's document comes back");
        h.run_steps(3);
        assert_eq!(h.state().distort.describe(), warp, "with everything placed");
        assert_untouched(&h, &before, "the moment");
        press(&mut h, Key::Enter);
        assert!(!warping(&h) && behind(&h).1 == before.1 + 1, "and Enter commits it");
    }
}
