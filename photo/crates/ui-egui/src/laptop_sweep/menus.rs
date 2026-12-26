//! Every menu of the menu bar and every submenu, however deep, lies inside the window, and each of its commands can be
//! scrolled to.

use std::collections::BTreeSet;

use egui::accesskit::{NodeId, Role};
use egui::{Event, Key, Modifiers, Pos2, ViewportId, vec2};

use super::desk::Desk;
use super::look::{CLOSE, Look, Part};
use super::report::{Report, place};
use super::scenes::{SCENES, Scene};
use super::tools::turned;
use super::{LAPTOP, SMALL, Screen, TINY};

/// What the rows of a menu are.
const ROWS: &[Role] = &[Role::MenuItem, Role::MenuItemCheckBox, Role::MenuItemRadio];

/// Frames the pointer rests on a row before its submenu is open.
const OPENING: usize = 3;

/// What stands between the names of a path through the menus.
const STEP: &str = " \u{25b8} ";

/// The menus that were open so far, by their nodes and by their paths.
pub(super) struct Seen {
    ids: Vec<NodeId>,
    paths: BTreeSet<String>,
}

impl Seen {
    /// The menus `look` shows before one is opened.
    pub(super) fn of(look: &Look) -> Self {
        let ids = look.parts.iter().filter(|part| part.role == Role::Menu).map(|part| part.id).collect();
        Self { ids, paths: BTreeSet::new() }
    }

    /// The menu `look` shows that was not seen before.
    pub(super) fn new_in(&self, look: &Look) -> Option<usize> {
        look.parts.iter().rposition(|part| part.role == Role::Menu && part.shown.is_positive() && !self.ids.contains(&part.id))
    }
}

/// Moves the pointer to `at` and waits for what opens there.
fn point(desk: &mut Desk, viewport: ViewportId, at: Pos2) -> Look {
    desk.frame(viewport, vec![Event::PointerMoved(at)]);
    desk.frames(OPENING);
    desk.rest(viewport)
}

/// Checks the menu at `top` of `look`, called `path`, and gives its rows that open a submenu.
fn level(desk: &mut Desk, viewport: ViewportId, path: &str, look: &Look, top: usize, report: &mut Report) -> Vec<Part> {
    let screen = desk.screen;
    let menu = &look.parts[top];
    if !look.window.expand(CLOSE).contains_rect(menu.shown) || menu.shown.width() < menu.laid.width() - CLOSE {
        report.fault(path, &screen, &format!("the menu {} reaches out of the window {}", place(menu.laid), place(look.window)));
    }
    let rows: Vec<&Part> = look.below(top).iter().filter(|part| ROWS.contains(&part.role)).collect();
    if rows.is_empty() {
        report.fault(path, &screen, "the menu is empty");
    }
    let hidden: Vec<Part> = rows.iter().filter(|part| !part.whole()).map(|part| (*part).clone()).collect();
    let scrolls = !hidden.is_empty();
    let middle = menu.shown.center();
    for row in turned(desk, viewport, middle, vec2(0.0, -150.0), hidden) {
        report.part(path, &screen, &row, "the menu cannot be scrolled to it");
    }
    if scrolls {
        desk.wheel(viewport, middle, vec2(0.0, 5000.0));
        desk.rest(viewport);
    }
    report.checked += 1;
    rows.into_iter().filter(|part| part.opens && part.enabled).cloned().collect()
}

/// Checks the menu at `top` of `open`, called `path`, and each submenu below it.
pub(super) fn whole(desk: &mut Desk, viewport: ViewportId, path: &str, open: &Look, top: usize, seen: &mut Seen, report: &mut Report) {
    let middle = open.parts[top].shown.center();
    seen.ids.push(open.parts[top].id);
    seen.paths.insert(path.to_owned());
    for row in level(desk, viewport, path, open, top, report) {
        let path = format!("{path}{STEP}{}", row.name);
        for step in [vec2(0.0, -150.0), vec2(0.0, 150.0)] {
            if turned(desk, viewport, middle, step, vec![row.clone()]).is_empty() {
                break;
            }
        }
        let before = desk.look(viewport);
        let Some(shown) = before.find(row.id).map(|at| before.parts[at].shown).filter(|shown| shown.is_positive()) else {
            report.part(&path, &desk.screen, &row, "it went out of view as the menu was scrolled to it");
            continue;
        };
        // The submenu may be open already: the pointer rested on the row while the menu was scrolled.
        let after = point(desk, viewport, shown.center());
        match seen.new_in(&after) {
            Some(top) => whole(desk, viewport, &path, &after, top, seen, report),
            None => report.fault(&path, &desk.screen, "the submenu does not open under the pointer"),
        }
        // The next row takes the place of this submenu.
        point(desk, viewport, shown.center());
    }
}

/// Opens the menu whose title is at `at`, and each of its submenus.
fn menu(desk: &mut Desk, title: &str, at: Pos2, paths: &mut BTreeSet<String>, report: &mut Report) {
    let mut seen = Seen::of(&desk.look(ViewportId::ROOT));
    desk.click(ViewportId::ROOT, at);
    let open = desk.rest(ViewportId::ROOT);
    let Some(top) = seen.new_in(&open) else { return report.fault(title, &desk.screen, "a click opens no menu") };
    whole(desk, ViewportId::ROOT, title, &open, top, &mut seen, report);
    paths.append(&mut seen.paths);
    away(desk, ViewportId::ROOT);
}

/// Closes the menus that are open in the window `viewport`, the innermost first. One left open would still be open in the
/// app that is started next.
pub(super) fn away(desk: &mut Desk, viewport: ViewportId) {
    for _ in 0..4 {
        desk.key(viewport, Key::Escape, Modifiers::NONE);
    }
    desk.point_away(viewport);
    desk.rest(viewport);
}

/// Opens every menu of the menu bar on `scene`, and gives their paths.
fn bar(desk: &mut Desk, scene: &Scene, report: &mut Report) -> BTreeSet<String> {
    desk.stage(scene, report);
    let mut paths = BTreeSet::new();
    let look = desk.rest(ViewportId::ROOT);
    let bar = look.parts.iter().position(|part| part.role == Role::MenuBar).expect("the window has a menu bar");
    let titles: Vec<Part> = look.below(bar).iter().filter(|part| part.role == Role::MenuItem).cloned().collect();
    assert!(titles.len() > 5, "the menu bar shows its menus: {titles:?}");
    for title in titles {
        if !title.whole() {
            report.part("menu bar", &desk.screen, &title, "the menu's title is not in view");
        }
        menu(desk, &title.name, title.shown.center(), &mut paths, report);
        report.names(&title.name, desk);
    }
    paths
}

/// The paths of all menus and submenus, as the app lists its commands.
fn listed(desk: &mut Desk) -> BTreeSet<String> {
    let rows = crate::menus::base_rows(desk.state());
    rows.iter().flat_map(|row| (1..=row.path.len()).map(move |end| row.path[..end].join(STEP))).collect()
}

fn every_menu(screen: Screen) {
    let mut report = Report::new(format!("every_menu_fits_{}", screen.name()));
    let mut desk = Desk::new(screen);
    let opened = bar(&mut desk, &SCENES[0], &mut report);
    for path in listed(&mut desk).difference(&opened) {
        report.note(path, &screen, "this menu was not opened");
    }
    report.finish(desk.frames);
}

#[test]
fn every_menu_fits_1366_at_100() {
    every_menu(LAPTOP);
}

#[test]
fn every_menu_fits_1366_at_125() {
    every_menu(SMALL);
}

#[test]
fn every_menu_fits_1366_at_150() {
    every_menu(TINY);
}
