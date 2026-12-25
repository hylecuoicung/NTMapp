//! NTMapp: the keypad's Enter ends a type edit in a document floated in a window of its own, as in the main window. The
//! app's input hook runs for the main window only, so the key goes in here as the other window's own input.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Key, Modifiers, Pos2, Rect, ViewportId, ViewportIdMap, ViewportInfo, vec2};
use egui_kittest::Harness;
use photocraft_doc::LayerContent;
use serde_json::json;

use crate::{PhotocraftApp, Services};

type App = Harness<'static, Box<PhotocraftApp>>;

/// The document's own window: the system's focus is on it, and `events` are its next frame's.
#[derive(Default)]
struct Window {
    id: Option<ViewportId>,
    events: Vec<Event>,
}

/// The open windows as the system reports them to both.
fn windows(document: ViewportId, rect: Rect) -> ViewportIdMap<ViewportInfo> {
    let info = |focused| ViewportInfo {
        inner_rect: Some(rect),
        outer_rect: Some(rect),
        focused: Some(focused),
        native_pixels_per_point: Some(1.0),
        ..Default::default()
    };
    [(ViewportId::ROOT, info(false)), (document, info(true))].into_iter().collect()
}

/// The app with a text layer being edited in a document floated in its own window.
fn floated() -> (App, Rc<RefCell<Window>>) {
    let window: Rc<RefCell<Window>> = Rc::default();
    let shown = Rc::clone(&window);
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
        let id = viewport.ids.this;
        let rect = Rect::from_min_size(Pos2::ZERO, viewport.builder.inner_size.unwrap_or(vec2(500.0, 400.0)));
        let events = {
            let mut shown = shown.borrow_mut();
            shown.id = Some(id);
            std::mem::take(&mut shown.events)
        };
        let input = egui::RawInput { viewport_id: id, viewports: windows(id, rect), screen_rect: Some(rect), focused: true, events, ..Default::default() };
        ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui)).textures_delta.clear();
    });
    let size = vec2(1100.0, 780.0);
    let mut h = Harness::builder().with_size(size).with_max_steps(64).build_eframe(|cc| {
        use craft::window::policy::{CaptionFamily, Captions, Decision, Desktop, DesktopKind, Frame};

        let frame = Frame::Integrated(Captions { family: CaptionFamily::Windows, layout: craft::window::Layout::default() });
        let desktop = Desktop { kind: DesktopKind::Other, ssd: None, gtk_theme: None, icon_theme: None };
        PhotocraftApp::setup_window(&cc.egui_ctx, Default::default(), Decision { frame, overridden: None, desktop }, None);
        cc.egui_ctx.set_embed_viewports(false);
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), Services::default());
        app.run("file.new", json!({"width": 400, "height": 200})).unwrap();
        app.run("type.create", json!({"text": "16", "size": 18})).unwrap();
        app.ui.tool = crate::state::Tool::Type;
        app.background_jobs = false;
        app
    });
    h.run_steps(4);
    let ctx = h.ctx.clone();
    crate::menus::invoke(h.state_mut(), &ctx, "window.arrange.floatAllInWindows", json!({})).unwrap();
    h.run_steps(4);
    assert_eq!(h.state().ui.document_windows.floating.len(), 1, "the document has a window of its own");
    // As eframe gives them to the main window's frame: every open window, and no focus on this one.
    let document = window.borrow().id.expect("the document's window is shown");
    h.input_mut().viewports = windows(document, Rect::from_min_size(Pos2::ZERO, size));
    h.input_mut().focused = false;
    h.run_steps(2);
    super::edit_active(h.state_mut(), &ctx).unwrap();
    h.run_steps(4);
    assert!(h.state().ui.text_edit.is_some(), "the text is being edited");
    (h, window)
}

/// Presses and lets go of an Enter in the document's window.
fn enter(h: &mut App, window: &RefCell<Window>, physical: Key) {
    for pressed in [true, false] {
        let event = Event::Key { key: Key::Enter, physical_key: Some(physical), pressed, repeat: false, modifiers: Modifiers::NONE };
        window.borrow_mut().events.push(event);
        h.run_steps(2);
    }
}

fn text(h: &App) -> String {
    let open = h.state().session.active().unwrap();
    match &open.doc.layer(open.active_layer.unwrap()).unwrap().content {
        LayerContent::Text(text) => text.text.clone(),
        _ => panic!("a text layer"),
    }
}

#[test]
fn the_keypad_enter_commits_in_a_floated_window() {
    let (mut h, window) = floated();
    window.borrow_mut().events.push(Event::Text("7".into()));
    h.run_steps(2);
    assert!(text(&h).contains('7'), "the window's keys reach the editor: {:?}", text(&h));
    enter(&mut h, &window, Key::Enter);
    assert!(h.state().ui.text_edit.is_some(), "the main Enter keeps editing");
    let lines = text(&h);
    assert!(lines.contains(['\n', '\r']), "and starts a new line: {lines:?}");
    enter(&mut h, &window, Key::NumpadEnter);
    assert!(h.state().ui.text_edit.is_none(), "the keypad's Enter ends the edit");
    assert_eq!(text(&h), lines, "and starts no line");
}
