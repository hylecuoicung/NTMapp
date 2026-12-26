//! What the right mouse button opens lies inside the window and can be scrolled to its end: on the canvas with each tool,
//! in its middle and in its lower right corner, on the buttons of the toolbar, and on the tab and the last row of each panel.

use egui::accesskit::Role;
use egui::{Pos2, ViewportId, vec2};

use super::SMALL;
use super::desk::Desk;
use super::lists::{Before, judge};
use super::look::{Look, Part};
use super::panels;
use super::report::{Report, place};
use super::tools;
use crate::state::Tool;

/// Points from the canvas's corner to where the lowest click lands.
const CORNER: f32 = 30.0;

/// Ends the test. The right button opens something for some of what was clicked: which, a person reads in the notes.
fn finish(mut report: Report, frames: usize) {
    if report.checked == 0 {
        report.fault("the right button", &SMALL, "it opens nothing anywhere");
    }
    report.finish(frames);
}

/// Clicks at `at` of the window `viewport` with the right button, and checks what that opens.
fn check(desk: &mut Desk, viewport: ViewportId, subject: &str, at: Pos2, report: &mut Report) {
    let before = Before::of(desk, viewport);
    desk.right_click(viewport, at);
    match before.opened(desk) {
        Some(opened) => judge(desk, subject, &opened, report),
        None => report.note(subject, &desk.screen, "the right button opens nothing"),
    }
    desk.clear();
    desk.point_away(viewport);
}

#[test]
fn every_canvas_menu_fits() {
    let mut report = Report::new("every_canvas_menu_fits");
    let mut desk = Desk::new(SMALL);
    tools::picture(&mut desk, &mut report);
    let clean = desk.kept();
    for &tool in Tool::ALL.iter() {
        if desk.kept() != clean {
            tools::picture(&mut desk, &mut report);
        }
        tools::take(&mut desk, tool);
        let Some(canvas) = crate::canvas::testing::view(desk.state()).map(|view| view.rect) else {
            report.fault(tool.id(), &SMALL, "the canvas shows no picture");
            continue;
        };
        for (at, how) in [(canvas.center(), "in the middle"), (canvas.right_bottom() - vec2(CORNER, CORNER), "in the corner")] {
            check(&mut desk, ViewportId::ROOT, &format!("{} \u{25b8} the right button {how} of the canvas", tool.id()), at, &mut report);
        }
        report.names(tool.id(), &desk);
    }
    finish(report, desk.frames);
}

/// The toolbar in `look`.
fn toolbar(look: &Look) -> Option<usize> {
    let swatch = look.parts.iter().find(|part| part.name == "Set foreground color")?;
    look.above(swatch).find(|above| above.role == Role::Toolbar).and_then(|part| look.find(part.id))
}

#[test]
fn every_toolbar_flyout_fits() {
    let mut report = Report::new("every_toolbar_flyout_fits");
    let mut desk = Desk::new(SMALL);
    tools::picture(&mut desk, &mut report);
    let look = desk.rest(ViewportId::ROOT);
    let buttons: Vec<Part> = toolbar(&look).map(|top| look.controls(top).into_iter().cloned().collect()).unwrap_or_default();
    if buttons.is_empty() {
        report.fault("toolbar", &SMALL, "it has no buttons");
    }
    for button in buttons {
        let subject = format!("toolbar \u{25b8} {}", button.title());
        check(&mut desk, ViewportId::ROOT, &subject, button.shown.center(), &mut report);
    }
    finish(report, desk.frames);
}

#[test]
fn every_panel_s_context_menu_fits() {
    let mut report = Report::new("every_panel_s_context_menu_fits");
    let mut desk = Desk::new(SMALL);
    for panel in panels::all() {
        let name = (panel.label)();
        let subject = format!("{name} panel");
        let viewport = match panels::open(&mut desk, panel, &mut report) {
            Ok(viewport) => viewport,
            Err(error) => {
                report.fault(&subject, &SMALL, &format!("it cannot be opened: {error}"));
                continue;
            }
        };
        let look = desk.rest(viewport);
        let tab = look.parts.iter().find(|part| part.role == Role::Tab && part.name == name && part.whole()).cloned();
        if tab.is_none() {
            report.note(&subject, &SMALL, "its tab is not whole in view, and was not clicked");
        }
        let row = panels::shown(&look, &name).and_then(|top| look.below(top).iter().rfind(|part| part.is_row() && part.whole())).cloned();
        for (part, what) in [(tab, "its tab"), (row, "its last row")] {
            let Some(part) = part else { continue };
            let subject = format!("{subject} \u{25b8} {what} {} {}", part.title(), place(part.shown));
            check(&mut desk, viewport, &subject, part.shown.center(), &mut report);
        }
        report.names(&subject, &desk);
    }
    finish(report, desk.frames);
}
