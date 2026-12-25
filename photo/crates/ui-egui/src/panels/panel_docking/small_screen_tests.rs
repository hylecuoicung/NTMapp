//! How the panels that have a window of their own, and the flyout of Brush Settings, open on a small laptop.

use craft::behavior::dock::{Action, Layout, PanelPlace};
use egui::{Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use photocraft_engine::presets::PresetsExt as _;
use serde_json::json;

use super::{BRUSH_SETTINGS_WIDTH, PhotocraftApp, TRANSIENT_PANEL, apply, planned, show_panel};
use crate::panels::registry::PANELS;

type App = Harness<'static, Box<PhotocraftApp>>;

/// The app with a document in a main window of `size`.
fn app(size: Vec2) -> App {
    let mut h = Harness::builder().with_size(size).with_max_steps(64).build_eframe(|cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"width": 120, "height": 80, "background": "white"})).expect("a document");
        app.background_jobs = false;
        app
    });
    h.run_steps(6);
    h
}

/// The panels that open in a window of their own.
fn floats() -> impl Iterator<Item = &'static str> {
    PANELS.iter().filter(|panel| panel.float_size.is_some()).map(|panel| panel.id)
}

/// The window of its own that `panel` has in `layout`.
fn window(layout: &Layout<String>, panel: &str) -> Option<Rect> {
    let PanelPlace::Floating { window, .. } = layout.place(&panel.to_owned())? else { return None };
    layout.floating.get(window).map(|window| window.rect)
}

/// What the laptop sweep found: Notes opened beside the screen and the Measurement Log below it.
#[test]
fn a_panel_with_a_window_of_its_own_opens_inside_a_small_main_window() {
    for locked in [false, true] {
        let mut h = app(vec2(1093.0, 560.0));
        h.state_mut().workspaces.set.locked = locked;
        let room = h.ctx.content_rect();
        for panel in floats() {
            let (usual, _) = planned(h.state(), &[Action::open(panel.to_owned(), None)]).expect("it can open");
            let size = window(usual.layout(), panel).expect("it has a window of its own").size();
            show_panel(h.state_mut(), panel, Some(true)).expect("it opens");
            h.run_steps(3);
            let window = window(h.state().ui.docking.layout(), panel).expect("it is open");
            assert!(room.expand(0.5).contains_rect(window), "{panel}, locked: {locked}: {window:?} in {room:?}");
            assert!((window.size() - size.min(room.size())).length() < 1.0, "{panel} is as large as ever: {window:?}, {size:?}");
        }
    }
}

#[test]
fn a_panel_with_a_window_of_its_own_keeps_its_place_in_a_large_main_window() {
    let mut h = app(vec2(2560.0, 1440.0));
    for panel in floats() {
        let (usual, _) = planned(h.state(), &[Action::open(panel.to_owned(), None)]).expect("it can open");
        show_panel(h.state_mut(), panel, Some(true)).expect("it opens");
        assert_eq!(window(h.state().ui.docking.layout(), panel), window(usual.layout(), panel), "{panel}");
        h.run_steps(2);
    }
}

/// In the width of the column of panels the names of its sliders had room for one letter.
#[test]
fn brush_settings_opens_wide_until_a_person_gives_it_another_width() {
    let mut h = app(vec2(1093.0, 560.0));
    let shown = |h: &App| h.query_all_by_label("Brush Settings").map(|node| node.rect().width()).fold(0.0, f32::max);
    let chosen = |h: &App| {
        let layout = h.state().ui.docking.layout();
        layout.place(&TRANSIENT_PANEL.to_owned()).and_then(|place| layout.group(&place)).and_then(|group| group.flyout_width)
    };
    show_panel(h.state_mut(), TRANSIENT_PANEL, Some(true)).expect("it opens");
    h.run_steps(6);
    assert_eq!(chosen(&h), Some(BRUSH_SETTINGS_WIDTH));
    assert!(shown(&h) > BRUSH_SETTINGS_WIDTH - 20.0, "{}", shown(&h));

    apply(h.state_mut(), vec![Action::resize_flyout_width(TRANSIENT_PANEL.to_owned(), Some(330.0))]).expect("its edge can be dragged");
    for open in [false, true] {
        show_panel(h.state_mut(), TRANSIENT_PANEL, Some(open)).expect("it closes and opens");
        h.run_steps(4);
    }
    assert_eq!(chosen(&h), Some(330.0), "the width a person chose stays");
}

/// What the pictures of the laptop sweep showed: a search row over a footer, and no swatch between them.
#[test]
fn swatches_shows_swatches_on_a_small_laptop_and_its_footer_where_there_is_room() {
    /// What only the footer has.
    const FOOTER: &str = "Larger Thumbnails";
    for (size, roomy) in [(vec2(1093.0, 560.0), false), (vec2(1366.0, 700.0), false), (vec2(1920.0, 1000.0), true)] {
        let mut h = app(size);
        show_panel(h.state_mut(), "swatches", Some(true)).expect("it opens");
        h.run_steps(8);
        // A swatch is called by its name and its color.
        let first = format!("{}, ", h.state().session.presets().swatches[0].entries[0].name);
        let shown = h.query_all_by_label_contains(&first).map(|node| node.rect()).fold(Vec2::ZERO, |most, rect| most.max(rect.size()));
        assert!(shown.y > 8.0 && shown.y > 0.5 * shown.x, "{size:?}: most of \"{first}\" is in view: {shown:?}");
        assert_eq!(h.query_all_by_label(FOOTER).next().is_some(), roomy, "{size:?}: the footer");
    }
}
