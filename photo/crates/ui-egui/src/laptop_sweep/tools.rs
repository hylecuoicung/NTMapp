//! Every tool can be used on a small laptop: the toolbar's buttons and the controls of each tool's options bar can be
//! reached, and what a tool leaves pending shows its Apply and Cancel, ends in a change at Enter and without one at Esc.

use craft::ui::runtime::overlay;
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, Pos2, Vec2, ViewportId, vec2};
use serde_json::json;

use super::desk::{Desk, Kept};
use super::dialogs::{Hidden, texts};
use super::keys::Touch;
use super::look::{CLOSE, Look, Part};
use super::report::{Report, place};
use super::scenes::PICTURE;
use super::{LAPTOP, LARGE, SMALL, Screen, TINY, WIDE};
use crate::PhotocraftApp;
use crate::state::Tool;

/// Turns of the wheel before a bar or a panel is taken to be at its end.
const TURNS: usize = 60;

/// Frames a changed document or tool takes to be laid out.
const SETTLING: usize = 4;

/// The tests the pending operations are shared out to for their keys.
const PARTS: usize = 4;

/// What Esc ends without taking it back, and why that is right.
const ESC_KEEPS: &[(&str, &str)] = &[
    ("type", "Preferences ▸ Type ▸ Use Esc Key to Commit Text is on as the app is delivered"),
    ("pen path", "each point is a step of its own; Esc ends the path and leaves it drawn, as in Photoshop"),
];

/// What Enter ends without a change to the picture, and why that is right.
const ENTER_KEEPS: &[(&str, &str)] = &[("symmetry", "the line the strokes are mirrored at is an option of the brush, not a part of the picture")];

/// Whether `pending` is one of `known`.
fn is_one(known: &[(&str, &str)], pending: &Pending) -> bool {
    known.iter().any(|(name, _)| *name == pending.name)
}

/// An operation a tool or a command leaves open until it is applied or cancelled.
pub(super) struct Pending {
    pub(super) name: &'static str,
    /// The tool it is begun with.
    tool: Tool,
    /// It is begun on a selection.
    selected: bool,
    /// Begins it on [`PICTURE`].
    start: fn(&mut Desk) -> Result<(), String>,
    open: fn(&PhotocraftApp) -> bool,
    /// The options bar offers to apply and to cancel it.
    buttons: bool,
    /// Enter applies it; text is applied with Ctrl+Enter, since Enter begins a new line.
    ctrl: bool,
}

impl Pending {
    pub(super) fn is_open(&self, app: &PhotocraftApp) -> bool {
        (self.open)(app)
    }
}

/// Runs a menu command.
fn invoke(desk: &mut Desk, id: &str) -> Result<(), String> {
    let ctx = desk.ctx();
    crate::menus::invoke(desk.state(), &ctx, id, json!({})).map(drop)
}

pub(super) fn take(desk: &mut Desk, tool: Tool) {
    crate::tool_memory::select(desk.state(), tool);
    desk.frames(SETTLING);
}

/// Selects a part of the picture's active layer.
fn select(desk: &mut Desk) -> Result<(), String> {
    desk.state().run("select.rect", json!({"x": 500, "y": 350, "width": 80, "height": 60}))?;
    desk.frames(1);
    Ok(())
}

/// Where the picture's point `at` is on the screen.
fn on_screen(desk: &mut Desk, at: [f64; 2]) -> Pos2 {
    crate::canvas::testing::to_screen(desk.state(), at)
}

/// Drags over the picture from `from` to `to`.
fn drag(desk: &mut Desk, from: [f64; 2], to: [f64; 2]) {
    let (first, last) = (on_screen(desk, from), on_screen(desk, to));
    desk.drag(ViewportId::ROOT, &[first, first.lerp(last, 0.3), first.lerp(last, 0.7), last]);
}

/// Clicks on the picture at each of `points`.
fn clicks(desk: &mut Desk, points: &[[f64; 2]]) {
    for &point in points {
        let at = on_screen(desk, point);
        desk.click(ViewportId::ROOT, at);
    }
}

/// The operations, in the order their pictures are saved.
pub(super) const PENDING: &[Pending] = &[
    Pending {
        name: "crop",
        tool: Tool::Crop,
        selected: false,
        start: |desk| {
            drag(desk, [420.0, 320.0], [1100.0, 780.0]);
            Ok(())
        },
        open: crate::crop_ui::pending,
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "perspective crop",
        tool: Tool::PerspectiveCrop,
        selected: false,
        start: |desk| {
            drag(desk, [420.0, 320.0], [1100.0, 780.0]);
            Ok(())
        },
        open: crate::perspective_crop_ui::pending,
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "free transform",
        tool: Tool::Move,
        selected: false,
        start: |desk| {
            invoke(desk, "edit.freeTransform")?;
            desk.frames(SETTLING);
            drag(desk, [560.0, 380.0], [660.0, 440.0]);
            Ok(())
        },
        open: |app| app.ui.transform.is_some(),
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "warp",
        tool: Tool::Move,
        selected: false,
        start: |desk| {
            invoke(desk, "edit.transform.warp")?;
            desk.frames(SETTLING);
            drag(desk, [300.0, 200.0], [380.0, 260.0]);
            Ok(())
        },
        open: |app| app.ui.transform.is_some(),
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "content-aware scale",
        tool: Tool::Move,
        selected: false,
        start: |desk| {
            invoke(desk, "edit.contentAwareScale")?;
            desk.frames(SETTLING);
            drag(desk, [1000.0, 450.0], [900.0, 450.0]);
            Ok(())
        },
        open: |app| app.ui.transform.is_some(),
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "transform selection",
        tool: Tool::RectMarquee,
        selected: true,
        start: |desk| {
            invoke(desk, "select.transformSelection")?;
            desk.frames(SETTLING);
            drag(desk, [540.0, 380.0], [640.0, 440.0]);
            Ok(())
        },
        open: |app| app.ui.transform.is_some(),
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "puppet warp",
        tool: Tool::Move,
        selected: false,
        start: |desk| {
            invoke(desk, "edit.puppetWarp")?;
            desk.frames(SETTLING);
            clicks(desk, &[[420.0, 320.0], [860.0, 580.0]]);
            drag(desk, [860.0, 580.0], [820.0, 620.0]);
            Ok(())
        },
        open: |app| app.distort.puppet.is_some(),
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "perspective warp",
        tool: Tool::Move,
        selected: false,
        start: |desk| {
            invoke(desk, "edit.perspectiveWarp")?;
            desk.frames(SETTLING);
            drag(desk, [420.0, 320.0], [860.0, 600.0]);
            crate::perspective_ui::control(desk.state(), &json!({"mode": "warp"}))?;
            desk.frames(SETTLING);
            drag(desk, [860.0, 600.0], [910.0, 640.0]);
            Ok(())
        },
        open: |app| app.distort.perspective.is_some(),
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "symmetry",
        tool: Tool::Brush,
        selected: false,
        start: |desk| {
            desk.state().run("paint.setSymmetry", json!({"mode": "vertical"}))?;
            crate::symmetry_ui::begin_handles(desk.state())?;
            desk.frames(SETTLING);
            Ok(())
        },
        open: crate::symmetry_ui::is_open,
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "type",
        tool: Tool::Type,
        selected: false,
        start: |desk| {
            clicks(desk, &[[500.0, 500.0]]);
            desk.frames(SETTLING);
            desk.frame(ViewportId::ROOT, vec![Event::Text("Laptop".into())]);
            Ok(())
        },
        open: |app| app.ui.text_edit.is_some(),
        buttons: true,
        ctrl: true,
    },
    Pending {
        name: "pen path",
        tool: Tool::Pen,
        selected: false,
        start: |desk| {
            clicks(desk, &[[420.0, 320.0], [860.0, 380.0], [700.0, 600.0]]);
            Ok(())
        },
        open: crate::canvas_tool_menu::pen_pending,
        buttons: false,
        ctrl: false,
    },
    Pending {
        name: "polygonal lasso",
        tool: Tool::PolygonLasso,
        selected: false,
        start: |desk| {
            clicks(desk, &[[420.0, 320.0], [860.0, 380.0], [700.0, 600.0]]);
            Ok(())
        },
        open: |app| app.canvas_tools.selection.outline_open(),
        buttons: false,
        ctrl: false,
    },
    Pending {
        name: "magnetic lasso",
        tool: Tool::MagneticLasso,
        selected: false,
        start: |desk| {
            clicks(desk, &[[420.0, 320.0], [860.0, 380.0], [700.0, 600.0]]);
            Ok(())
        },
        open: |app| app.canvas_tools.selection.outline_open(),
        buttons: false,
        ctrl: false,
    },
    Pending {
        name: "remove",
        tool: Tool::Remove,
        selected: false,
        start: |desk| {
            desk.state().ui.tool_options.remove_after_each_stroke = false;
            crate::retouch_ui::remove_pending_add(desk.state(), &[[500.0, 350.0, 1.0], [530.0, 350.0, 1.0]]);
            Ok(())
        },
        open: |app| !app.remove_pending.is_empty(),
        buttons: true,
        ctrl: false,
    },
    Pending {
        name: "content-aware move",
        tool: Tool::ContentAwareMove,
        selected: true,
        start: |desk| {
            let begun = crate::cam_transform::begin(desk.state(), [60, 40]);
            begun.then_some(()).ok_or_else(|| "it did not begin".into())
        },
        open: |app| app.ui.cam_transform.is_some(),
        buttons: true,
        ctrl: false,
    },
];

/// Shows [`PICTURE`] whole on the canvas.
pub(super) fn picture(desk: &mut Desk, report: &mut Report) {
    desk.stage(&PICTURE, report);
    desk.frames(SETTLING);
    let Some(shown) = crate::canvas::testing::view(desk.state()) else { return report.broken(PICTURE.name, "the canvas shows no picture") };
    let zoom = 0.9 * (shown.rect.width() / 1600.0).min(shown.rect.height() / 1000.0);
    if let Some(view) = desk.state().ui.views.first_mut() {
        view.zoom = zoom;
        view.center = [800.0, 500.0];
        view.clear_pending();
    }
    desk.frames(SETTLING);
}

/// Begins `pending` on the picture as it was opened, and gives what there was right before. `None` where it did not begin.
pub(super) fn begin(desk: &mut Desk, pending: &Pending, report: &mut Report) -> Option<Kept> {
    picture(desk, report);
    take(desk, pending.tool);
    let ready = if pending.selected { select(desk) } else { Ok(()) };
    let before = desk.kept();
    let begun = ready.and_then(|()| (pending.start)(desk));
    desk.frames(2);
    let error = match begun {
        Ok(()) if pending.is_open(desk.state()) => return Some(before),
        Ok(()) => desk.state().ui.status.clone(),
        Err(error) => error,
    };
    report.fault(pending.name, &desk.screen, &format!("it could not be begun: {error}"));
    None
}

/// The options bar. A bar for what is pending stands inside it.
pub(super) fn options(look: &Look) -> Option<usize> {
    look.parts.iter().position(|part| part.role == Role::Group && part.name == "Options")
}

/// Turns the wheel by `step` over `at` in the window `viewport` until each of `hidden` was in view or nothing moves any
/// more. Gives the ones that never were.
pub(super) fn turned(desk: &mut Desk, viewport: ViewportId, at: Pos2, step: Vec2, hidden: Vec<Part>) -> Vec<Part> {
    let mut hidden: Vec<Hidden> = hidden.into_iter().map(Hidden::new).collect();
    let mut look = desk.look(viewport);
    // What is in view now would go out of it with the first turn.
    hidden.retain_mut(|hidden| !hidden.found(&look));
    for _ in 0..TURNS {
        if hidden.is_empty() {
            break;
        }
        desk.wheel(viewport, at, step);
        let next = desk.rest(viewport);
        hidden.retain_mut(|hidden| !hidden.found(&next));
        if next.same_places(&look) {
            break;
        }
        look = next;
    }
    hidden.into_iter().map(|hidden| hidden.part).collect()
}

/// The controls of the bar at `bar` that are not whole in view.
fn hidden(look: &Look, bar: usize) -> Vec<Part> {
    look.controls(bar).into_iter().filter(|part| !part.whole()).cloned().collect()
}

/// Whether `part` applies or cancels what is pending.
fn ends(part: &Part) -> bool {
    ["Commit", "Apply", "Cancel"].iter().any(|word| part.name.starts_with(word)) || matches!(part.name.as_str(), "Done" | "OK")
}

/// Checks the options bar as it stands: whole in the window, every control in reach. With `buttons`, Apply and Cancel are
/// in view without scrolling.
fn bar(desk: &mut Desk, subject: &str, buttons: bool, report: &mut Report) {
    let screen = desk.screen;
    let look = desk.rest(ViewportId::ROOT);
    let Some(top) = options(&look) else { return report.fault(subject, &screen, "there is no options bar") };
    let bar = look.parts[top].clone();
    if !bar.whole() {
        report.part(subject, &screen, &bar, "the options bar reaches out of the window");
    }
    if buttons {
        let ending: Vec<&Part> = look.controls(top).into_iter().filter(|part| ends(part)).collect();
        if ending.len() < 2 {
            report.fault(subject, &screen, "the options bar does not offer both to apply it and to cancel it");
        }
        for part in ending.into_iter().filter(|part| !part.whole()) {
            report.part(subject, &screen, part, "it is not in view before the options bar is scrolled");
        }
    }
    texts(desk, ViewportId::ROOT, subject, &look, top, bar.shown, report);
    let hidden = hidden(&look, top);
    if hidden.is_empty() {
        return;
    }
    let names: Vec<&str> = hidden.iter().map(|part| part.name.as_str()).collect();
    report.note(subject, &screen, &format!("only by scrolling the options bar: {}", names.join(", ")));
    let middle = bar.shown.center();
    for part in turned(desk, ViewportId::ROOT, middle, vec2(-250.0, 0.0), hidden) {
        report.part(subject, &screen, &part, "the options bar cannot be scrolled to it");
    }
    desk.wheel(ViewportId::ROOT, middle, vec2(250.0 * TURNS as f32, 0.0));
    desk.frame(ViewportId::ROOT, vec![Event::PointerGone]);
}

/// Checks that every button of the toolbar can be reached.
fn toolbar(desk: &mut Desk, report: &mut Report) {
    let screen = desk.screen;
    let look = desk.rest(ViewportId::ROOT);
    let swatch = look.parts.iter().find(|part| part.name == "Set foreground color");
    let Some(top) = swatch.and_then(|part| look.above(part).find(|above| above.role == Role::Toolbar)).and_then(|part| look.find(part.id)) else {
        return report.fault("toolbar", &screen, "there is no toolbar");
    };
    let rail = look.parts[top].clone();
    if !look.window.expand(CLOSE).contains_rect(rail.laid) {
        report.part("toolbar", &screen, &rail, "the toolbar reaches out of the window");
    }
    let tools = look.controls(top).len();
    report.note("toolbar", &screen, &format!("{tools} buttons, the toolbar at {}", place(rail.laid)));
    let hidden = hidden(&look, top);
    for part in &hidden {
        report.part("toolbar", &screen, part, "the button is not in view before the toolbar is scrolled");
    }
    for part in turned(desk, ViewportId::ROOT, rail.shown.center(), vec2(0.0, -120.0), hidden) {
        report.part("toolbar", &screen, &part, "the toolbar cannot be scrolled to it");
    }
}

/// Checks that the Layers panel shows a layer and not only its own controls.
fn layers(desk: &mut Desk, report: &mut Report) {
    let screen = desk.screen;
    let look = desk.rest(ViewportId::ROOT);
    let Some(top) = look.parts.iter().position(|part| part.is_list() && part.name == "Layers") else {
        return report.fault("Layers panel", &screen, "there is no list of layers");
    };
    let whole = look.below(top).iter().filter(|part| part.is_row() && part.whole()).count();
    report.note("Layers panel", &screen, &format!("{whole} whole layers in view, the list at {}", place(look.parts[top].shown)));
    if whole == 0 {
        report.part("Layers panel", &screen, &look.parts[top], "the list shows not one whole layer");
    }
}

fn every_tool(screen: Screen) {
    let mut report = Report::new(format!("every_tool_fits_{}", screen.name()));
    let mut desk = Desk::new(screen);
    picture(&mut desk, &mut report);
    toolbar(&mut desk, &mut report);
    layers(&mut desk, &mut report);
    report.names("main window", &desk);
    for &tool in Tool::ALL.iter() {
        take(&mut desk, tool);
        bar(&mut desk, tool.id(), false, &mut report);
        report.names(tool.id(), &desk);
        report.checked += 1;
    }
    report.finish(desk.frames);
}

fn every_pending(screen: Screen) {
    let mut report = Report::new(format!("everything_pending_fits_{}", screen.name()));
    let mut desk = Desk::new(screen);
    for pending in PENDING {
        if begin(&mut desk, pending, &mut report).is_some() {
            bar(&mut desk, pending.name, pending.buttons, &mut report);
            report.checked += 1;
        }
        report.names(pending.name, &desk);
    }
    report.finish(desk.frames);
}

/// Presses `key` once, and a second time where `twice` allows it and it is needed. Gives whether that ended `pending`.
fn ended(desk: &mut Desk, pending: &Pending, key: Key, modifiers: Modifiers, twice: bool) -> bool {
    for _ in 0..if twice { 2 } else { 1 } {
        desk.key(ViewportId::ROOT, key, modifiers);
        desk.frames(2);
        if !pending.is_open(desk.state()) {
            return true;
        }
    }
    false
}

/// Enter applies `pending` and Esc cancels it, untouched and after a click on something in the options bar.
fn answers(desk: &mut Desk, pending: &Pending, report: &mut Report) {
    let screen = desk.screen;
    for touch in Touch::ALL {
        for key in [Key::Escape, Key::Enter] {
            let Some(before) = begin(desk, pending, report) else { return };
            let look = desk.rest(ViewportId::ROOT);
            let Some(top) = options(&look).filter(|&top| touch.possible(&look, top)) else { break };
            if !touch.apply(desk, ViewportId::ROOT, &look, top) {
                report.fault(pending.name, &screen, &format!("nothing was picked from the drop-down list: {}", touch.on(&look, top)));
                break;
            }
            if !pending.is_open(desk.state()) {
                let change = before.difference(&desk.kept()).unwrap_or("nothing changed");
                report.fault(pending.name, &screen, &format!("it ends{}, and {change}: {}", touch.after(), touch.on(&look, top)));
                break;
            }
            // In a field of the options bar the first Enter enters the value and the first Esc gives it up. The brush
            // picker stays open after a pick, and either key closes it.
            let twice = matches!(touch, Touch::Number | Touch::Text) || !overlay::open_popups(&desk.ctx()).is_empty();
            let modifiers = if pending.ctrl && key == Key::Enter { Modifiers::CTRL.plus(Modifiers::COMMAND) } else { Modifiers::NONE };
            let ended = ended(desk, pending, key, modifiers, twice);
            let after = touch.after();
            let change = before.difference(&desk.kept());
            let fault = match (key, ended, change) {
                (Key::Escape, false, _) => format!("Esc does not cancel it{after}"),
                (Key::Escape, true, Some(change)) if !is_one(ESC_KEEPS, pending) => {
                    format!("Esc cancels it{after}, but {change}")
                }
                (Key::Enter, false, _) => format!("Enter does not apply it{after}"),
                (Key::Enter, true, None) if !is_one(ENTER_KEEPS, pending) => format!("Enter ends it{after} without a change"),
                _ => continue,
            };
            report.fault(pending.name, &screen, &fault);
        }
    }
    report.names(pending.name, desk);
    report.checked += 1;
}

fn every_answer(part: usize) {
    let mut report = Report::new(format!("everything_pending_obeys_enter_and_esc_{part}"));
    let mut desk = Desk::new(SMALL);
    for pending in PENDING.iter().skip(part).step_by(PARTS) {
        answers(&mut desk, pending, &mut report);
    }
    report.finish(desk.frames);
}

/// One test for each share of the work.
macro_rules! shares {
    ($share:ident: $($name:ident $part:expr),* $(,)?) => {
        $(#[test]
        fn $name() {
            $share($part);
        })*
    };
}

shares! { every_tool:
    every_tool_fits_1366_at_100 LAPTOP, every_tool_fits_1366_at_125 SMALL, every_tool_fits_1366_at_150 TINY,
    every_tool_fits_1920_at_125 WIDE, every_tool_fits_1920_at_150 LARGE,
}

shares! { every_pending:
    everything_pending_fits_1366_at_100 LAPTOP, everything_pending_fits_1366_at_125 SMALL, everything_pending_fits_1366_at_150 TINY,
    everything_pending_fits_1920_at_125 WIDE, everything_pending_fits_1920_at_150 LARGE,
}

shares! { every_answer:
    everything_pending_obeys_enter_and_esc_0 0, everything_pending_obeys_enter_and_esc_1 1,
    everything_pending_obeys_enter_and_esc_2 2, everything_pending_obeys_enter_and_esc_3 3,
}
