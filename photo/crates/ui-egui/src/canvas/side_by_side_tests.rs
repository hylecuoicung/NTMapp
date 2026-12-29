//! NTMapp: two documents on screen, side by side. The controls of the tools stand on the active one alone and change that
//! one alone, and what is done on the other one goes to the other one.

use craft::behavior::kurbo::Point;
use craft::ui::canvas::ToolHost;
use egui::{Event, Modifiers, PointerButton, Pos2, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT as _, Queryable as _};
use photocraft_geom::Rect;
use serde_json::{Value, json};

use super::{CanvasHost, arranged_cells, canvas_view};
use crate::PhotocraftApp;
use crate::state::Tool;

type App = Harness<'static, Box<PhotocraftApp>>;

/// Where every document has a block of colour, on a layer of its own.
const BLOCK: Rect = Rect { x0: 100, y0: 90, x1: 300, y1: 210 };

fn run(app: &mut PhotocraftApp, command: &str, params: Value) {
    app.run(command, params).unwrap_or_else(|error| panic!("{command}: {error}"));
}

/// Picks `command` in the menus.
fn choose(app: &mut PhotocraftApp, command: &str) {
    let ctx = app.ctx().clone();
    crate::menus::invoke(app, &ctx, command, json!({})).unwrap_or_else(|error| panic!("{command}: {error}"));
}

/// Opens two documents of 400 × 300 and makes `active` the active one.
fn open_two(app: &mut PhotocraftApp, active: usize) {
    app.background_jobs = false;
    for name in ["Left", "Right"] {
        run(app, "file.new", json!({"width": 400, "height": 300, "name": name}));
        run(app, "layer.new.layer", json!({}));
        run(app, "select.rect", json!({"x": BLOCK.x0, "y": BLOCK.y0, "width": BLOCK.width(), "height": BLOCK.height()}));
        run(app, "edit.fill", json!({"color": "#336699"}));
        run(app, "select.deselect", json!({}));
    }
    run(app, "document.activate", json!({"document": active}));
    app.sync_views();
    app.ui.extras.snap = false;
}

fn show_at_100_percent(app: &mut PhotocraftApp) {
    for view in &mut app.ui.views {
        view.zoom = 1.0;
        view.center = [200.0, 150.0];
        view.clear_pending();
    }
}

/// The whole app with the two documents in tiles, `active` the active one, which `set_up` changes.
fn tiled(active: usize, set_up: SetUp) -> App {
    let mut h = Harness::builder().with_size(vec2(1500.0, 900.0)).with_max_steps(64).build_eframe(move |cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        open_two(&mut app, active);
        app.ui.tool = Tool::Hand;
        app
    });
    h.run_steps(4);
    choose(h.state_mut(), "window.arrange.twoUpVertical");
    h.run_steps(4);
    show_at_100_percent(h.state_mut());
    h.run_steps(2);
    set_up(h.state_mut());
    h.run_steps(8);
    assert_eq!(h.state().session.active_index(), Some(active));
    h
}

/// Where the pixel `at` of document `idx` is on the screen.
fn on_screen(h: &App, idx: usize, at: [f64; 2]) -> Pos2 {
    let shown = ToolHost::shown_space(h.state().ctx(), CanvasHost::main(idx).canvas_id()).expect("the document is on screen");
    let pos = shown.view.to_screen(Point::new(at[0], at[1]));
    assert!(shown.view.rect.contains(pos), "{at:?} of document {idx} is in its tile");
    pos
}

fn button(h: &mut App, pos: Pos2, pressed: bool) {
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

/// Drags from `from` by `by` points of the screen, in some steps.
fn drag(h: &mut App, from: Pos2, by: Vec2) {
    h.hover_at(from);
    h.run_steps(2);
    button(h, from, true);
    for part in [0.3, 0.7, 1.0] {
        h.hover_at(from + by * part);
        h.run_steps(2);
    }
    button(h, from + by, false);
    h.run_steps(3);
}

/// The tile of document `idx`.
fn tile(h: &App, idx: usize) -> egui::Rect {
    let app = h.state();
    let cells = arranged_cells(app, app.last_canvas_rect).expect("the documents are in tiles");
    cells.iter().find(|(shown, _)| *shown == idx).expect("the document has a tile").1
}

/// What stands on the canvas of document `idx` for a screen reader: the role and the name of every part, in order.
fn on_canvas(h: &App, idx: usize) -> Vec<String> {
    let tile = tile(h, idx);
    let mut parts: Vec<String> = h
        .query_all(By::new().predicate(|node| node.bounding_box().is_some()))
        .filter(|node| tile.contains(node.rect().center()))
        .map(|node| format!("{:?} {}", node.accesskit_node().role(), node.accesskit_node().label().unwrap_or_default()))
        .collect();
    parts.sort();
    parts
}

/// Where the layer with the block has its pixels in document `idx`.
fn block(h: &App, idx: usize) -> Rect {
    let open = &h.state().session.documents()[idx];
    open.doc.layer(open.active_layer.expect("a layer")).expect("the layer").surface().expect("its pixels").content_bounds()
}

fn steps_in_history(h: &App, idx: usize) -> usize {
    h.state().session.documents()[idx].history.past_len()
}

/// Has a tool show something over the active document.
type SetUp = fn(&mut PhotocraftApp);

/// What the tools show over a document.
const CONTROLS: [(&str, SetUp); 8] = [
    ("Free Transform", |app| {
        app.ui.tool = Tool::Move;
        choose(app, "edit.freeTransform");
    }),
    ("Show Transform Controls", |app| {
        app.ui.tool = Tool::Move;
        app.ui.tool_options.move_show_transform = true;
    }),
    ("Puppet Warp", |app| choose(app, "edit.puppetWarp")),
    ("type", |app| {
        app.ui.tool = Tool::Type;
        run(app, "type.create", json!({"x": 120, "y": 150, "text": "Pixels", "size": 40}));
        let ctx = app.ctx().clone();
        crate::type_tool::edit_active(app, &ctx).expect("the text opens");
    }),
    ("the line of a gradient", |app| {
        run(app, "layer.newFillLayer.gradient", json!({}));
        app.ui.tool = Tool::Gradient;
    }),
    ("the box of a shape", |app| {
        run(app, "shape.create", json!({"kind": "rect", "rect": [120, 100, 100, 80], "fill": "#ff0000"}));
        app.ui.tool = Tool::Rectangle;
    }),
    ("artboards", |app| {
        run(app, "layer.new.artboard", json!({"rect": [20, 20, 200, 160]}));
        app.ui.tool = Tool::Artboard;
    }),
    ("slices", |app| {
        run(app, "slice.new", json!({"rect": [20, 20, 100, 80]}));
        app.ui.tool = Tool::SliceSelect;
    }),
];

#[test]
fn the_controls_of_the_tools_stand_on_the_active_document_alone() {
    let mut wrong = Vec::new();
    for active in [0, 1] {
        let other = 1 - active;
        let plain = tiled(active, |_| {});
        let (bare, beside) = (on_canvas(&plain, active), on_canvas(&plain, other));
        for (what, set_up) in CONTROLS {
            let h = tiled(active, set_up);
            if on_canvas(&h, active) == bare {
                wrong.push(format!("{what}: nothing of it stands on document {active}, the active one"));
            }
            let there = on_canvas(&h, other);
            if there != beside {
                wrong.push(format!("{what}: {there:?} on document {other}, not {beside:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// How many things are painted on document `idx` that lie within 30 pixels of `at`: marks and outlines have no name.
fn painted(h: &App, idx: usize, at: [f64; 2]) -> usize {
    fn within(shape: &egui::Shape, around: egui::Rect) -> usize {
        match shape {
            egui::Shape::Vec(parts) => parts.iter().map(|part| within(part, around)).sum(),
            egui::Shape::PaintChunk(parts) => parts.iter().map(|part| within(&part.shape, around)).sum(),
            part => usize::from(around.contains_rect(part.visual_bounding_rect())),
        }
    }
    let around = egui::Rect::from_center_size(on_screen(h, idx, at), Vec2::splat(60.0));
    h.output().shapes.iter().map(|clipped| within(&clipped.shape, around)).sum()
}

#[test]
fn notes_and_counts_stand_on_the_active_document_alone() {
    for active in [0, 1] {
        let h = tiled(active, |app| {
            run(app, "notes.add", json!({"x": 150, "y": 40}));
            run(app, "count.add", json!({"x": 60, "y": 90}));
        });
        for (what, at) in [("a note", [150.0, 40.0]), ("a count", [60.0, 90.0])] {
            assert!(painted(&h, active, at) > 0, "{what} stands on document {active}, the active one");
            assert_eq!(painted(&h, 1 - active, at), 0, "{what} of document {active} stands on the other one");
        }
    }
}

/// So does what a tool draws while it is used: a rectangle that is being dragged, a lasso between two of its corners.
#[test]
fn an_outline_that_is_still_open_stands_on_the_active_document_alone() {
    for active in [0, 1] {
        for tool in [Tool::RectMarquee, Tool::PolygonLasso] {
            let mut h = tiled(active, |_| {});
            h.state_mut().ui.tool = tool;
            let corners = [[40.0, 40.0], [80.0, 40.0], [80.0, 70.0]].map(|at| on_screen(&h, active, at));
            let dragged = tool == Tool::RectMarquee;
            for (k, corner) in corners.into_iter().enumerate() {
                h.hover_at(corner);
                h.run_steps(2);
                if k == 0 || !dragged {
                    button(&mut h, corner, true);
                }
                if !dragged {
                    button(&mut h, corner, false);
                }
            }
            let middle = [60.0, 55.0];
            assert!(painted(&h, active, middle) > 0, "{tool:?}: the outline stands on document {active}, the active one");
            assert_eq!(painted(&h, 1 - active, middle), 0, "{tool:?}: the outline on document {active} stands on the other one");
        }
    }
}

/// What is painted on the tile of document `idx` and is at least `least` large: what each shape is, in order. One counts where
/// the middle of its visible part is.
fn shapes_on(h: &App, idx: usize, least: Vec2) -> Vec<String> {
    fn collect(shape: &egui::Shape, clip: egui::Rect, tile: egui::Rect, least: Vec2, all: &mut Vec<String>) {
        match shape {
            egui::Shape::Vec(parts) => parts.iter().for_each(|part| collect(part, clip, tile, least, all)),
            egui::Shape::PaintChunk(parts) => parts.iter().for_each(|part| collect(&part.shape, clip.intersect(part.clip_rect), tile, least, all)),
            part => {
                let whole = part.visual_bounding_rect();
                let seen = whole.intersect(clip);
                if seen.is_positive() && tile.contains(seen.center()) && whole.width() >= least.x && whole.height() >= least.y {
                    all.push(match part {
                        egui::Shape::Mesh(mesh) => format!("a mesh of {} corners at {whole:?}", mesh.vertices.len()),
                        egui::Shape::Text(text) => format!("the text {:?} at {whole:?}", text.galley.text()),
                        egui::Shape::Callback(_) => format!("a picture at {whole:?}"),
                        part => format!("{part:?}"),
                    });
                }
            }
        }
    }
    let (tile, mut all) = (tile(h, idx), Vec::new());
    h.output().shapes.iter().for_each(|clipped| collect(&clipped.shape, clipped.clip_rect, tile, least, &mut all));
    all.sort();
    all
}

/// Checks that `change` paints something of `least` size on the document `active` and nothing new on the one beside it.
fn paints_on_its_own(what: &str, h: &mut App, active: usize, least: Vec2, change: impl FnOnce(&mut App)) {
    let before = [0, 1].map(|idx| shapes_on(h, idx, least));
    change(h);
    let after = [0, 1].map(|idx| shapes_on(h, idx, least));
    assert_ne!(after[active], before[active], "{what}: it stands on document {active}, the active one");
    assert_eq!(after[1 - active], before[1 - active], "{what} of document {active} stands on the other one");
}

/// So do the marks of the brushes: the way of a stroke, what waits to be removed, the source that is cloned, the size that is
/// being changed.
#[test]
fn the_marks_of_a_brush_stand_on_the_active_document_alone() {
    for active in [0, 1] {
        for tool in [Tool::SpotHealing, Tool::Remove, Tool::CloneStamp, Tool::Brush] {
            let mut h = tiled(active, |_| {});
            let app = h.state_mut();
            app.ui.tool = tool;
            app.ui.tool_options.remove_after_each_stroke = false;
            if tool == Tool::CloneStamp {
                crate::retouch_ui::set_source(app, 250.0, 180.0);
            }
            let way = [[130.0, 120.0], [150.0, 130.0], [170.0, 140.0]].map(|at| on_screen(&h, active, at));
            h.hover_at(way[0]);
            h.run_steps(4);
            paints_on_its_own(&format!("{tool:?}"), &mut h, active, Vec2::ZERO, |h| {
                let (which, modifiers) =
                    if tool == Tool::Brush { (PointerButton::Secondary, Modifiers::ALT) } else { (PointerButton::Primary, Modifiers::NONE) };
                h.event(Event::ModifiersChanged(modifiers));
                h.event(Event::PointerButton { pos: way[0], button: which, pressed: true, modifiers });
                h.run_steps(2);
                for at in &way[1..] {
                    h.hover_at(*at);
                    h.run_steps(2);
                }
                if tool == Tool::Remove {
                    button(h, way[2], false);
                }
                h.run_steps(2);
                let app = h.state();
                let shows = match tool {
                    Tool::SpotHealing => app.trail.is_some(),
                    Tool::Remove => app.remove_trail.is_some(),
                    Tool::CloneStamp => crate::canvas::paint_tool::stroking(app).is_some(),
                    _ => app.brush_resize.active(),
                };
                assert!(shows, "premise: {tool:?} has something to show");
            });
        }
    }
}

/// And the guide that is selected: the other document can have one at the same place.
#[test]
fn a_selected_guide_is_the_active_documents_alone() {
    for active in [0, 1] {
        let mut h = tiled(active, |app| {
            let active = app.session.active_index().expect("a document");
            for idx in [1 - active, active] {
                run(app, "document.activate", json!({"document": idx}));
                run(app, "view.newGuide", json!({"orientation": "vertical", "position": 60}));
            }
            app.ui.tool = Tool::Move;
        });
        paints_on_its_own("a selected guide", &mut h, active, Vec2::ZERO, |h| {
            crate::guide_select::select(h.state_mut(), true, 0);
            h.run_steps(4);
        });
    }
}

/// And the mask that Color Range previews over the picture.
#[test]
fn the_preview_of_color_range_covers_the_active_document_alone() {
    for active in [0, 1] {
        let mut h = tiled(active, |app| choose(app, "select.colorRange"));
        // The dialog lies over one of the two: only what is as large as a document counts.
        paints_on_its_own("the preview", &mut h, active, vec2(399.0, 299.0), |h| {
            let app = h.state_mut();
            let (ctx, dialog) = (app.ctx().clone(), app.framework.dialogs.stack().top().expect("the dialog is open"));
            app.framework.dialogs.set_json_field(&ctx, dialog, "selectionPreview", json!("quickMask")).expect("the list of the dialog");
            h.run_steps(6);
        });
    }
}

/// The transform that is open applies in its own document when the other one is pressed, there also where its box would be.
#[test]
fn a_press_on_the_other_document_applies_the_open_transform_in_its_own() {
    for active in [0, 1] {
        let other = 1 - active;
        let mut h = tiled(active, |app| {
            app.ui.tool = Tool::Move;
            choose(app, "edit.freeTransform");
        });
        let before = [0, 1].map(|idx| steps_in_history(&h, idx));
        let inside = on_screen(&h, active, [160.0, 120.0]);
        drag(&mut h, inside, vec2(24.0, -16.0));
        assert_eq!(block(&h, active), BLOCK, "the box is still open");
        let there = on_screen(&h, other, [160.0, 120.0]);
        h.hover_at(there);
        h.run_steps(2);
        button(&mut h, there, true);
        button(&mut h, there, false);
        h.run_steps(4);
        assert_eq!(h.state().session.active_index(), Some(other), "the press goes to the document it is on");
        assert!(h.state().ui.transform.is_none(), "the box is applied");
        assert_eq!(block(&h, active), BLOCK.translate(24, -16), "in document {active}, its own");
        assert_eq!(block(&h, other), BLOCK, "document {other} stays as it is");
        assert_eq!(steps_in_history(&h, active), before[active] + 1);
        assert_eq!(steps_in_history(&h, other), before[other]);
    }
}

/// Two canvases as windows of their own show them, with nothing over the one that is not active: a drag there from where a
/// corner of the box would be leaves the box as it is.
#[test]
fn a_drag_on_another_documents_canvas_leaves_the_open_transform_alone() {
    let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
    open_two(&mut app, 1);
    show_at_100_percent(&mut app);
    app.ui.tool = Tool::Move;
    choose(&mut app, "edit.freeTransform");
    let other = egui::Rect::from_min_size(egui::pos2(20.0, 20.0), vec2(440.0, 340.0));
    let own = other.translate(vec2(480.0, 0.0));
    let mut h: App = Harness::builder().with_size(vec2(960.0, 400.0)).with_context(app.ctx().clone()).build_ui_state(
        move |ui, app: &mut Box<PhotocraftApp>| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                for (idx, rect) in [(1, own), (0, other)] {
                    let view = app.ui.views[idx].clone();
                    canvas_view(app, ui, CanvasHost::main(idx), rect, view, idx == 1);
                }
            });
        },
        app,
    );
    h.run_steps(4);
    let state = |h: &App| *h.state().ui.transform.as_ref().expect("the box is open").session.state();
    let from = state(&h);
    let corner = |h: &App, idx: usize| on_screen(h, idx, [f64::from(BLOCK.x1), f64::from(BLOCK.y1)]);
    let there = corner(&h, 0);
    drag(&mut h, there, vec2(-40.0, -24.0));
    assert_eq!(state(&h), from, "a drag on the other document");
    let here = corner(&h, 1);
    drag(&mut h, here, vec2(-40.0, -24.0));
    assert_ne!(state(&h), from, "the same drag on its own document changes the box");
}

/// An anchor is dragged with a document beside it, whichever of the two is drawn first.
#[test]
fn an_anchor_is_moved_with_another_document_beside_it() {
    for active in [0, 1] {
        let mut h = tiled(active, |app| {
            let path = json!({"subpaths": [{"closed": true, "knots": [[100, 100], [220, 100], [220, 200], [100, 200]]}]});
            run(app, "path.set", json!({"name": "work", "path": path}));
            app.ui.tool = Tool::DirectSelection;
        });
        let anchor = |h: &App| {
            let open = &h.state().session.documents()[active];
            open.doc.work_path.as_ref().expect("the path").subpaths[0].knots[0].anchor
        };
        let from = anchor(&h);
        let at = on_screen(&h, active, [from.x, from.y]);
        drag(&mut h, at, vec2(30.0, 20.0));
        let to = anchor(&h);
        assert!((to.x - from.x - 30.0).abs() < 1.5 && (to.y - from.y - 20.0).abs() < 1.5, "document {active}: {from:?} went to {to:?}");
    }
}
