//! NTMapp: the fixes the copies of the craft-libs crates in `photo/vendor/` carry, each met the way users meet it.
//! The copies leave the crates' own tests out, so what a fix is there for is held here. The README.md of each copy
//! lists the fixes with the pull request of storytold/craft-libs each comes from.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{Point, Size};
use craft::behavior::{CancelReason, CanvasView, PointerEvent, PointerSample};
use craft::layers::ui::mock::FakeLayers;
use craft::layers::ui::panel::{LayersEvent, LayersPanel};
use craft::ui::buttons::Button;
use craft::ui::canvas::{
    Canvas, CanvasTool, Momentary, MomentaryCommands, NavigationOptions, ToolAction, ToolContext, ToolHost, ToolPath, ToolPointer, tool_pass,
};
use craft::ui::contract::{Entry, MemoProps, MemoView, Props as _, Scroll, Show as _, ShowContainer as _, Tracked};
use craft::ui::layout::RowAlign;
use craft::ui::layout_components::{Row, Stack};
use craft::ui::primitives::Draw;
use craft::ui::runtime::access::Role;
use craft::ui::runtime::keys::{claim_alt_tap, take_alt_tap};
use craft::ui::runtime::pen::PenSource;
use craft::ui::runtime::pointer::with_pass_pointer;
use craft::ui::runtime::windows::{WindowHit, WindowHost};
use craft::ui::testing::focus::{key_release, named_id};
use craft::ui::testing::input::{key_press, key_repeat, text};
use craft::ui::testing::layout::{allocate, in_region};
use craft::ui::testing::windows::{FakeSystem, HeldButtons, install_spec, set_os};
use craft::ui::testing::{Fixture, Frames, MemoRun, audit_replays, is_measuring, last_pass_memo_runs, pointer};
use craft::window::native::{CaptionEvent, Hits as _};
use egui::{Event, Key, Modifiers, Pos2, Rect, TouchPhase, Vec2, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use photocraft_ui_egui::PhotocraftApp;
use serde_json::json;

/// A tool that takes every press and counts them.
#[derive(Default)]
struct Presses(usize);

impl CanvasTool for Presses {
    fn press(&mut self, _: &ToolPointer, _: &mut ToolContext<'_>) -> ToolAction {
        self.0 += 1;
        ToolAction::Claimed
    }

    fn drag(&mut self, _: &ToolPointer, _: &mut ToolContext<'_>) {}

    fn release(&mut self, _: &ToolPointer, _: &mut ToolContext<'_>) {}

    fn cancel(&mut self, _: CancelReason, _: &mut ToolContext<'_>) {}

    fn paint(&self, _: &Draw<'_>, _: &ToolContext<'_>) {}

    fn command_form(&self) -> ToolPath {
        ToolPath::Freehand("a test tool")
    }
}

/// Holds Space, pans with a drag during which the key repeats, as a held key does, and lets Space go after the drag
/// or during it. The next drag is the selected tool's again and moves no view.
fn pan_with_space(up_after_drag: bool) {
    const BY: Vec2 = Vec2::new(60.0, 40.0);
    let tool = Rc::new(RefCell::new(Presses::default()));
    let view = Rc::new(Cell::new(None::<CanvasView>));
    let mut options = NavigationOptions::default();
    options.flick_panning = false;
    let set = Rc::new(RefCell::new(Momentary::new(options)));
    let (host_tool, host_view, host_set) = (Rc::clone(&tool), Rc::clone(&view), Rc::clone(&set));
    let mut fixture = Fixture::new(move |ui| {
        let room = ui.available_rect_before_wrap();
        let current = host_view.get().unwrap_or_else(|| CanvasView::new(room, Point::new(600.0, 450.0), 4.0));
        let mut reply = None;
        let output = Canvas::new("Document").document(Size::new(1200.0, 900.0)).view(current).show(ui, |ui, cx| {
            if let Some(pass) = tool_pass(&cx.env) {
                reply = Some(ToolHost::new().momentary(&mut host_set.borrow_mut()).run(ui, &pass, &mut *host_tool.borrow_mut()));
            }
        });
        host_view.set(Some(reply.unwrap_or_default().view.or(output.output.view).unwrap_or(current)));
    });
    fixture.settle();
    let centre = || view.get().expect("the canvas ran").center;
    let at = fixture.by_role(Role::CANVAS)[0].rect.center();

    let start = centre();
    fixture.frame(vec![pointer::moved(at)]).frame(vec![key_press(Key::Space, Modifiers::NONE)]).settle();
    assert_eq!(set.borrow().held(), Some(MomentaryCommands::Hand), "Space holds the Hand");
    fixture.frame(vec![pointer::press(at)]).frame(vec![pointer::moved(at + BY * 0.5)]).settle();
    fixture.frame(vec![key_repeat(Key::Space, Modifiers::NONE), text(" ")]).frame(vec![pointer::moved(at + BY)]).settle();
    if up_after_drag {
        fixture.frame(vec![pointer::release(at + BY)]).frame(vec![key_release(Key::Space, Modifiers::NONE)]).settle();
    } else {
        fixture.frame(vec![key_release(Key::Space, Modifiers::NONE)]).frame(vec![pointer::release(at + BY)]).settle();
    }
    fixture.frame(vec![pointer::moved(at)]).settle();
    assert_ne!(centre(), start, "the drag with Space down panned");
    assert_eq!(set.borrow().held(), None, "the Hand ends with the key");

    let before = centre();
    fixture.frame(vec![pointer::press(at)]).frame(vec![pointer::moved(at + BY)]).frame(vec![pointer::release(at + BY)]).settle();
    assert_eq!(centre(), before, "a drag after the key is up pans nothing");
    assert_eq!(tool.borrow().0, 1, "the selected tool takes the press");
}

/// craft-libs #7253: the Hand tool stayed on after a pan with Space.
#[test]
fn the_hand_ends_with_space_after_a_pan() {
    pan_with_space(true);
    pan_with_space(false);
}

fn alt(down: bool) -> Event {
    Event::ModifiersChanged(if down { Modifiers::ALT } else { Modifiers::NONE })
}

/// A window that counts the taps of Alt alone, the ones that would move the keyboard to the menu bar.
struct AltTaps {
    frames: Frames,
    taps: usize,
}

impl AltTaps {
    fn new(system: Arc<FakeSystem>) -> Self {
        let mut spec = install_spec();
        spec.window_system = system;
        let frames = Frames::uninstalled();
        craft::ui::install(&frames.ctx, spec).expect("the runtime installs once");
        let mut taps = AltTaps { frames, taps: 0 };
        taps.after(vec![vec![], vec![pointer::moved(Pos2::new(20.0, 20.0))]]);
        taps
    }

    /// Runs one frame per entry of `frames` and one after them; the taps counted since the start.
    fn after(&mut self, frames: Vec<Vec<Event>>) -> usize {
        let tool = named_id("the menu bar");
        for events in frames.into_iter().chain([vec![]]) {
            let taps = &mut self.taps;
            self.frames.frame(events, |ui| {
                *taps += usize::from(take_alt_tap(ui.ctx(), tool));
                claim_alt_tap(ui.ctx(), tool);
            });
        }
        self.taps
    }
}

/// craft-libs #7767: Alt pressed during a drag (to copy, or to draw from the centre) moved the keyboard to the menu
/// bar when it was let go, and the keys after it went there.
#[test]
fn alt_during_a_drag_is_no_tap_of_alt() {
    let at = Pos2::new(20.0, 20.0);
    let (press, release) = (|| pointer::press(at), || pointer::release(at));
    let mut window = AltTaps::new(Arc::new(FakeSystem::new()));
    assert_eq!(window.after(vec![vec![alt(true)], vec![alt(false)]]), 1, "Alt alone is a tap");
    for drag in [
        vec![vec![press()], vec![alt(true)], vec![release()], vec![alt(false)]],
        vec![vec![press()], vec![alt(true)], vec![alt(false)], vec![release()]],
        vec![vec![press()], vec![alt(true)], vec![release(), alt(false)]],
        vec![vec![alt(true)], vec![press()], vec![release()], vec![alt(false)]],
    ] {
        let before = window.taps;
        assert_eq!(window.after(drag.clone()), before, "Alt with {drag:?} is no tap");
        assert_eq!(window.after(vec![vec![alt(true)], vec![alt(false)]]), before + 1, "Alt alone after {drag:?} is one again");
    }
}

/// craft-libs #7767, the other side: a button the system took the release of holds no drag, so Alt alone after it
/// still reaches the menu bar.
#[test]
fn alt_after_a_drag_the_system_ended_is_a_tap() {
    let system = Arc::new(FakeSystem::new());
    let mut window = AltTaps::new(Arc::clone(&system));
    system.set_buttons_held(Some(HeldButtons::PRIMARY));
    window.after(vec![vec![pointer::press(Pos2::new(20.0, 20.0))]]);
    assert_eq!(window.after(vec![vec![alt(true)], vec![alt(false)]]), 0, "the button is down");
    system.set_buttons_held(Some(HeldButtons::NONE));
    assert_eq!(window.after(vec![vec![alt(true)], vec![alt(false)]]), 1, "the system has the button up");
}

/// craft-libs #8567: at 125, 150 or 200 % a dialog's last button (Export) could go to a second line that the dialog
/// does not show. Buttons that fit a row placed at its end stay on one line, whatever fractions their widths have.
#[test]
fn buttons_that_fit_a_row_at_its_end_stay_on_one_line() {
    let widths = Rc::new(Cell::new((0.0_f32, 0.0_f32)));
    let seen = Rc::new(Cell::new((Rect::NOTHING, Rect::NOTHING)));
    let (asked, shown) = (Rc::clone(&widths), Rc::clone(&seen));
    let mut fixture = Fixture::new(move |ui| {
        let (first, second) = asked.get();
        Row::new().wrap(true).align(RowAlign::End).fill_width().show(ui, |ui, _| {
            let rects = (allocate(ui, Vec2::new(first, 27.3)), allocate(ui, Vec2::new(second, 27.3)));
            if !is_measuring(ui.ctx()) {
                shown.set(rects);
            }
        });
    });
    let mut wrapped = Vec::new();
    for (first, second) in [(87.8, 98.4), (84.3, 93.1), (91.7, 102.9), (66.6, 133.3)] {
        widths.set((first, second));
        for step in 0..40 {
            let band = 300.0 + step as f32 * 7.3;
            fixture.room(Vec2::new(band, 200.0)).settle();
            let (a, b) = seen.get();
            assert!(a.width() > 0.0 && b.width() > 0.0, "the row shows both in {band}: {a:?}, {b:?}");
            if (a.center().y - b.center().y).abs() > 0.1 {
                wrapped.push(format!("{first} + {second} in {band}: {a:?}, {b:?}"));
            }
        }
    }
    assert!(wrapped.is_empty(), "went on two lines: {wrapped:#?}");
}

/// craft-libs #9497: a pen that Windows also reports as touch pressed in steps, because every move of a frame took
/// the frame's newest force. Each move takes the tablet's own reading.
#[test]
fn a_pen_presses_smoothly_through_the_moves_of_one_frame() {
    let pen = PenSource::default();
    let mut frames = Frames::uninstalled();
    craft::ui::install(&frames.ctx, install_spec().pen(pen.clone())).expect("the runtime installs once");
    frames.idle(2, |_| {});
    let at = |x: f32| Pos2::new(x, 10.0);
    let touch = |phase, x, force| Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(5), phase, pos: at(x), force };

    pen.set(Some(PointerSample::new(0.2)));
    frames.frame(vec![touch(TouchPhase::Start, 10.0, Some(0.2)), pointer::moved(at(10.0)), pointer::press(at(10.0))], |_| {});
    for pressure in [0.4, 0.6, 0.8] {
        pen.set(Some(PointerSample::new(pressure)));
    }
    let moves = [20.0, 30.0, 40.0].into_iter().flat_map(|x| [touch(TouchPhase::Move, x, Some(0.8)), pointer::moved(at(x))]).collect();
    let mut pressures = Vec::new();
    frames.frame(moves, |ui| {
        pressures = with_pass_pointer(ui.ctx(), |pass| {
            pass.events
                .iter()
                .filter_map(|event| match event {
                    PointerEvent::Moved { sample, .. } => Some(sample.map(|sample| sample.pressure)),
                    _ => None,
                })
                .collect()
        });
    });
    assert_eq!(pressures.len(), 3, "{pressures:?}");
    assert!(pressures.windows(2).all(|pair| pair[0] < pair[1]), "each move has its own pressure: {pressures:?}");
}

#[derive(MemoProps)]
struct Label(&'static str);

fn label(props: &mut Label, ui: &mut egui::Ui) {
    Button::new(props.0).show(ui);
}

/// craft-libs #10019: merging layers while a program reads the screen through Windows accessibility closed the app.
/// A kept part of a scrolling panel named a container that no longer shows as its parent; it runs again there now.
#[test]
fn a_kept_part_of_a_panel_names_the_container_it_shows_in() {
    let above = Rc::new(Cell::new(false));
    let shown = Rc::clone(&above);
    let mut fixture = Fixture::new(move |ui| {
        in_region(ui, Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(160.0, 40.0)), |ui| {
            Stack::new().fill().scroll(Scroll::vertical()).id_salt("area").show(ui, |ui, _| {
                if shown.get() {
                    Stack::new().show(ui, |ui, _| allocate(ui, Vec2::new(1.0, 10.0)));
                } else {
                    allocate(ui, Vec2::new(1.0, 10.0));
                }
                Stack::new().show(ui, |ui, _| MemoView::new("part", Label("Zoom"), label).show(ui));
            });
        });
    });
    fixture.room(Vec2::new(400.0, 200.0)).settle();
    // Runs a kept part again wherever it would be replayed, and fails the frame where the two differ.
    audit_replays(fixture.ctx(), true);
    let runs = |fixture: &Fixture| last_pass_memo_runs(fixture.ctx()).into_iter().map(|(_, _, run)| run).collect::<Vec<_>>();
    for on in [true, false] {
        above.set(on);
        fixture.frame(vec![]);
        assert_eq!(runs(&fixture), [MemoRun::Ran], "it runs in its new container");
        fixture.frame(vec![]);
        assert_eq!(runs(&fixture), [MemoRun::Replayed], "and is kept from the next frame on");
    }
}

/// The Layers panel over the library's sample layers with a row menu, and the events it reports.
fn layers_panel() -> (Fixture, Rc<RefCell<Vec<LayersEvent<u32>>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    let tree = Tracked::new(FakeLayers::sample());
    let mut fixture = Fixture::new(move |ui| {
        let out = LayersPanel::new(&tree).row_menu(|_| vec![Entry::new(String::from("rename"), "Rename Layer…").into()]).show(ui);
        sink.borrow_mut().extend(out.events);
    });
    fixture.room(Vec2::new(420.0, 560.0));
    fixture.settle();
    (fixture, seen)
}

fn centre_of(fixture: &Fixture, label: &str) -> Pos2 {
    fixture.by_label(label).unwrap_or_else(|| panic!("no node named {label:?}")).center()
}

/// Presses the secondary button at `at` and lets it go at `up`.
fn right_click(fixture: &mut Fixture, at: Pos2, up: Pos2) {
    fixture.frame(vec![pointer::moved(at)]).frame(vec![pointer::secondary(at, true)]).frame(vec![pointer::moved(up)]);
    fixture.frame(vec![pointer::secondary(up, false)]).idle(3);
}

/// The rows the Red of the open row menu's Label Color goes to; none when no row menu is open.
fn colour_red(fixture: &mut Fixture, seen: &RefCell<Vec<LayersEvent<u32>>>) -> Vec<u32> {
    seen.borrow_mut().clear();
    if let Some(submenu) = fixture.by_label("Label Color") {
        fixture.click(&submenu).idle(3);
        let red = fixture.by_label("Red").expect("the submenu lists the colours");
        fixture.click(&red).idle(2);
    }
    let seen = seen.borrow();
    seen.iter().flat_map(|event| if let LayersEvent::LabelColor { rows, .. } = event { rows.clone() } else { Vec::new() }).collect()
}

/// craft-libs #7808: a right-click that moves a little before the button comes up opened the menu of the row that was
/// right-clicked before it, so Delete Layer hit another layer.
#[test]
fn a_moved_right_click_in_layers_never_opens_another_rows_menu() {
    let (mut fixture, seen) = layers_panel();
    let group = centre_of(&fixture, "Group 1");
    right_click(&mut fixture, group, group);
    assert!(fixture.by_label("Rename Layer…").is_some(), "the group's menu opened");
    fixture.key(Key::Escape, Modifiers::NONE).settle();
    assert!(fixture.by_label("Rename Layer…").is_none(), "Escape closed it");

    let title = centre_of(&fixture, "Title");
    right_click(&mut fixture, title, title + Vec2::new(12.0, 0.0));
    let rows = colour_red(&mut fixture, &seen);
    assert!(!rows.contains(&1), "the menu acts on the group right-clicked before: {rows:?}");
}

/// The other side of craft-libs #7808: a right-click on a row while another row's menu is open opens its own menu.
#[test]
fn a_right_click_on_another_row_opens_that_rows_menu() {
    let (mut fixture, seen) = layers_panel();
    for name in ["Group 1", "Title"] {
        let at = centre_of(&fixture, name);
        right_click(&mut fixture, at, at);
    }
    assert_eq!(colour_red(&mut fixture, &seen), [4], "the colour reaches the row right-clicked last");
}

type App = Harness<'static, Box<PhotocraftApp>>;

/// The whole app with one document, in a window whose title bar the app draws, as it is on Windows.
fn app() -> App {
    app_on(Arc::new(FakeSystem::new()))
}

/// [`app`] on the desktop `system`. The platform's own has no place in a test: Windows tells which mouse buttons are
/// down, a scripted press is none of them, and the library ends such a press at its first move, as one whose release
/// the window never received.
fn app_on(system: Arc<FakeSystem>) -> App {
    let mut h = Harness::builder().with_size(egui::vec2(1500.0, 950.0)).with_step_dt(1.0 / 60.0).build_eframe(move |cc| {
        use craft::window::policy::{CaptionFamily, Captions, Decision, Desktop, DesktopKind, Frame};
        let desktop = Desktop { kind: DesktopKind::Other, ssd: None, gtk_theme: None, icon_theme: None };
        let frame = Frame::Integrated(Captions { family: CaptionFamily::Windows, layout: craft::window::Layout::default() });
        PhotocraftApp::setup_window_on(&cc.egui_ctx, Default::default(), Decision { frame, overridden: None, desktop }, None, system);
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), Default::default());
        app.session.prefs.edit(|p| p.interface.language = "en".into());
        app.run("file.new", json!({"width": 1200, "height": 900})).unwrap();
        app.run("layer.new.layer", json!({})).unwrap();
        app
    });
    h.run_steps(8);
    h
}

fn primary(h: &App, at: Pos2, pressed: bool) {
    h.event(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
}

/// Windows takes both presses of a double-click on the title bar and reports it to the app through the window's hit
/// test. craft-libs #10026 repairs this for a later revision; the revision used here has no such fault.
#[test]
fn a_double_click_on_the_title_bar_maximizes_the_window() {
    let mut h = app();
    set_os(&h.ctx, craft::host::target::Os::Windows);
    let host = WindowHost::of(&h.ctx);
    let sink = host.install_hit_sink(ViewportId::ROOT);
    h.run_steps(2);
    let regions = host.caption_regions(ViewportId::ROOT).expect("the app draws the title bar");
    let mut bar = (0..150).map(|step| Pos2::new(step as f32 * 10.0, 12.0));
    let free = bar.find(|at| matches!(regions.hit(*at), Some(WindowHit::Move))).expect("a free part of the bar");
    sink.caption(CaptionEvent::BandDouble([free.x, free.y]));
    let maximized = (0..4).any(|_| {
        h.step();
        let output = h.output().viewport_output.get(&ViewportId::ROOT);
        output.is_some_and(|viewport| viewport.commands.contains(&egui::ViewportCommand::Maximized(true)))
    });
    assert!(maximized, "the double-click maximizes the window");
}

/// Opens the dialog of `command`, clicks its Cancel `after` that many more frames and says whether that closed it.
fn cancel_closes_a_dialog(command: &str, after: usize) -> bool {
    let mut h = app();
    let ctx = h.ctx.clone();
    photocraft_ui_egui::menus::invoke(h.state_mut(), &ctx, command, json!({})).unwrap();
    let shows = (0..12).any(|_| {
        h.step();
        h.query_by_label("Cancel").is_some()
    });
    assert!(shows, "the dialog shows");
    h.run_steps(after);
    let cancel = h.get_by_label("Cancel").rect().center();
    assert!(h.state().last_canvas_rect.contains(cancel), "the dialog lies over the canvas");
    // No frame runs in between, not even for a move: the app rests after a dialog opens by its shortcut.
    primary(&h, cancel, true);
    h.step();
    primary(&h, cancel, false);
    h.run_steps(60);
    h.query_by_label("Cancel").is_none()
}

/// craft-libs #9407: the first click into a dialog that had just opened over the canvas was ignored.
#[test]
fn the_first_click_into_a_dialog_that_just_opened_counts() {
    let mut lost = Vec::new();
    for command in ["image.adjustments.levels", "image.adjustments.exposure", "filter.blur.gaussianBlur"] {
        lost.extend([0, 1, 2, 3, 30].into_iter().filter(|after| !cancel_closes_a_dialog(command, *after)).map(|after| (command, after)));
    }
    assert!(lost.is_empty(), "the click after that many frames closes the dialog: {lost:?}");
}

/// The rect of the open brush picker.
fn picker(h: &App) -> Option<Rect> {
    h.query_all_by_role(egui::accesskit::Role::Dialog).find(|node| !node.accesskit_node().is_hidden()).map(|node| node.rect())
}

/// craft-libs #10034: with a size the user gave it, the brush picker closed the app when it opened from the options
/// bar, whose row has no end the picker could be fitted to.
#[test]
fn the_brush_picker_opens_from_the_options_bar_at_the_size_it_was_given() {
    let system = Arc::new(FakeSystem::new());
    let mut h = app_on(Arc::clone(&system));
    h.state_mut().ui.tool = photocraft_ui_egui::state::Tool::Brush;
    h.run_steps(4);
    let field = h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Brush Preset picker").rect().center();
    let click = |h: &mut App| {
        h.event(Event::PointerMoved(field));
        primary(h, field, true);
        h.step();
        primary(h, field, false);
        h.run_steps(6);
    };
    click(&mut h);
    let first = picker(&h).expect("the picker opens");
    let corner = first.right_bottom() - Vec2::splat(1.0);
    h.event(Event::PointerMoved(corner));
    h.step();
    // The system tells the button is down for as long as the drag lasts, as Windows does.
    system.set_buttons_held(Some(HeldButtons::PRIMARY));
    primary(&h, corner, true);
    h.step();
    for part in [0.5, 1.0] {
        h.event(Event::PointerMoved(corner + Vec2::new(60.0, 40.0) * part));
        h.step();
    }
    system.set_buttons_held(Some(HeldButtons::NONE));
    primary(&h, corner + Vec2::new(60.0, 40.0), false);
    h.run_steps(4);
    let resized = picker(&h).expect("the picker stays open");
    assert!(resized.width() > first.width() + 50.0, "the corner follows the whole drag: {first:?} -> {resized:?}");
    h.key_press(Key::Escape);
    h.run_steps(20);
    assert!(picker(&h).is_none(), "Escape closes it");
    click(&mut h);
    let reopened = picker(&h).expect("the picker opens again");
    assert!((reopened.size() - resized.size()).abs().max_elem() < 1.0, "at the size it was given: {resized:?} -> {reopened:?}");
}
