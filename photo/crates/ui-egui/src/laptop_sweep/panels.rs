//! Every panel of the Window menu opens inside the window, and its controls and the commands of its menu are in view or
//! can be scrolled to.

use egui::accesskit::Role;
use egui::{Pos2, ViewportId};

use super::desk::Desk;
use super::dialogs::{Known, OVERHANG, lists, reach, texts};
use super::lists::{Before, judge};
use super::look::{CLOSE, Look, Part};
use super::menus;
use super::report::{Report, place};
use super::scenes::SCENES;
use super::{LAPTOP, SMALL, Screen};
use crate::panels::registry::{CANVAS, PANELS, PanelEntry, TOOLBAR};

/// Frames a panel takes to open and to come to its place.
const OPENING: usize = 6;

/// Frames after which a click is no second click any more.
const DOUBLE_CLICK: usize = 4;

/// The panels a person opens. The toolbar is a matter of [`tools`](super::tools), and the canvas is the picture.
pub(super) fn all() -> impl Iterator<Item = &'static PanelEntry> {
    PANELS.iter().filter(|panel| ![TOOLBAR, CANVAS].contains(&panel.id))
}

/// Opens `panel`, or brings it to the front, on the app as it starts with the first scene's documents. Gives the window
/// that shows it.
pub(super) fn open(desk: &mut Desk, panel: &PanelEntry, report: &mut Report) -> Result<ViewportId, String> {
    desk.stage(&SCENES[0], report);
    crate::panel_docking::show_panel(desk.state(), panel.id, Some(true))?;
    desk.frames(OPENING);
    let name = (panel.label)();
    desk.viewports().into_iter().find(|&viewport| shown(&desk.look(viewport), &name).is_some()).ok_or_else(|| "no window shows it".to_owned())
}

/// Where `look` shows the panel called `name`: its group has the name of the panel in front, and so has the flyout a
/// panel of an icon column opens in.
pub(super) fn shown(look: &Look, name: &str) -> Option<usize> {
    let of = |role: Role| look.parts.iter().rposition(|part| part.role == role && part.name == name && part.shown.is_positive());
    of(Role::TabPanel).or_else(|| of(Role::Group))
}

/// Checks `panel` as it stands in the window `viewport`.
fn fits(desk: &mut Desk, panel: &PanelEntry, viewport: ViewportId, report: &mut Report) {
    let name = (panel.label)();
    let subject = format!("{name} panel");
    let look = desk.rest(viewport);
    let Some(top) = shown(&look, &name) else { return report.fault(&subject, &desk.screen, "it closed by itself") };
    report.note(&subject, &desk.screen, &format!("it is at {}", place(look.parts[top].shown)));
    as_it_stands(desk, &subject, viewport, &look, top, &Known::new(), report);
}

/// Checks the panel at `top` of `look`, the window `viewport` at rest. The controls of `known` were in view before.
pub(super) fn as_it_stands(desk: &mut Desk, subject: &str, viewport: ViewportId, look: &Look, top: usize, known: &Known, report: &mut Report) {
    let screen = desk.screen;
    let body = look.parts[top].clone();
    if let Some(outer) = desk.outer(viewport) {
        if !screen.work().expand(OVERHANG).contains_rect(outer) {
            report.fault(subject, &screen, &format!("its own window {} reaches out of the screen's free area {}", place(outer), place(screen.work())));
        }
    } else if !look.window.expand(CLOSE).contains_rect(body.laid) {
        report.part(subject, &screen, &body, "the panel reaches out of the window");
    }
    texts(desk, viewport, subject, look, top, body.shown, report);
    lists(subject, &screen, look, top, report);
    reach(desk, viewport, subject, look, top, known, report);
}

/// Opens the menu of `panel`, where it has one, and checks it like the ones of the menu bar.
fn menu(desk: &mut Desk, panel: &PanelEntry, viewport: ViewportId, report: &mut Report) {
    let name = (panel.label)();
    let path = format!("{name} panel \u{25b8} its menu");
    let look = desk.rest(viewport);
    let rows = (panel.rows)(desk.state()).len();
    let opens = |part: &&Part| part.name == "Panel Menu" && part.is_control() && part.enabled && part.whole();
    let Some(at) = shown(&look, &name).and_then(|top| look.below(top).iter().find(opens)).map(|part| part.shown.center()) else {
        if rows > 0 {
            report.fault(&path, &desk.screen, &format!("it has {rows} rows, and no button to open it is in view"));
        }
        return;
    };
    if viewport != ViewportId::ROOT {
        return own_menu(desk, &path, viewport, at, report);
    }
    let mut seen = menus::Seen::of(&look);
    desk.click(viewport, at);
    let mut open = desk.rest(viewport);
    if seen.new_in(&open).is_none() {
        // The panel before had its menu button at the same place: so soon after the click there, this one was its second.
        report.note(&path, &desk.screen, &format!("the first click at {at:?} opens no menu"));
        desk.frames(DOUBLE_CLICK);
        desk.click(viewport, at);
        open = desk.rest(viewport);
    }
    match seen.new_in(&open) {
        Some(top) => menus::whole(desk, viewport, &path, &open, top, &mut seen, report),
        None => report.fault(&path, &desk.screen, &format!("a click at {at:?} opens no menu")),
    }
    menus::away(desk, viewport);
}

/// Opens the menu called `path` with a click at `at`, in a panel that stands in the window `viewport` of its own: the menu
/// comes up in another one. What is wrong with it is only told so far.
fn own_menu(desk: &mut Desk, path: &str, viewport: ViewportId, at: Pos2, report: &mut Report) {
    let before = Before::of(desk, viewport);
    desk.click(viewport, at);
    let Some(opened) = before.opened(desk) else {
        return report.note(path, &desk.screen, "it was not looked at: no other window opened for it");
    };
    let mut found = Report::new("");
    judge(desk, path, &opened, &mut found);
    report.only_tell(found);
}

fn every_panel(screen: Screen) {
    let mut report = Report::new(format!("every_panel_fits_{}", screen.name()));
    let mut desk = Desk::new(screen);
    for panel in all() {
        let subject = format!("{} panel", (panel.label)());
        match open(&mut desk, panel, &mut report) {
            Ok(viewport) => {
                fits(&mut desk, panel, viewport, &mut report);
                menu(&mut desk, panel, viewport, &mut report);
                report.checked += 1;
            }
            Err(error) => report.fault(&subject, &screen, &format!("it cannot be opened: {error}")),
        }
        report.names(&subject, &desk);
    }
    report.finish(desk.frames);
}

#[test]
fn every_panel_fits_1366_at_100() {
    every_panel(LAPTOP);
}

#[test]
fn every_panel_fits_1366_at_125() {
    every_panel(SMALL);
}
