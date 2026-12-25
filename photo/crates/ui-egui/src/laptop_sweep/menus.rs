//! Every menu of the menu bar and every submenu lies inside the window, and each of its commands can be scrolled to.

use egui::accesskit::{NodeId, Role};
use egui::{Event, Key, Modifiers, Pos2, ViewportId, vec2};

use super::desk::Desk;
use super::look::{CLOSE, Look, Part};
use super::report::{Report, place};
use super::scenes::SCENES;
use super::tools::turned;
use super::{LAPTOP, SMALL, Screen, TINY};

/// What the rows of a menu are.
const ROWS: &[Role] = &[Role::MenuItem, Role::MenuItemCheckBox, Role::MenuItemRadio];

/// Frames the pointer rests on a row before its submenu is open.
const OPENING: usize = 3;

/// The menu `look` shows that is none of `known`.
pub(super) fn opened(known: &[NodeId], look: &Look) -> Option<usize> {
    look.parts.iter().rposition(|part| part.role == Role::Menu && part.shown.is_positive() && !known.contains(&part.id))
}

/// Moves the pointer to `at` and waits for what opens there.
fn point(desk: &mut Desk, at: Pos2) -> Look {
    desk.frame(ViewportId::ROOT, vec![Event::PointerMoved(at)]);
    desk.frames(OPENING);
    desk.rest(ViewportId::ROOT)
}

/// Checks the menu at `top` of `look`, called `path`, and gives its rows that open a submenu.
pub(super) fn level(desk: &mut Desk, path: &str, look: &Look, top: usize, report: &mut Report) -> Vec<Part> {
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
    for row in turned(desk, ViewportId::ROOT, middle, vec2(0.0, -150.0), hidden) {
        report.part(path, &screen, &row, "the menu cannot be scrolled to it");
    }
    if scrolls {
        desk.wheel(ViewportId::ROOT, middle, vec2(0.0, 5000.0));
        desk.rest(ViewportId::ROOT);
    }
    report.checked += 1;
    rows.into_iter().filter(|part| part.opens && part.enabled).cloned().collect()
}

/// Opens the menu whose title is at `at`, and each of its submenus.
fn menu(desk: &mut Desk, title: &str, at: Pos2, report: &mut Report) {
    let screen = desk.screen;
    let closed = desk.look(ViewportId::ROOT);
    let mut known: Vec<NodeId> = closed.parts.iter().filter(|part| part.role == Role::Menu).map(|part| part.id).collect();
    desk.click(ViewportId::ROOT, at);
    let open = desk.rest(ViewportId::ROOT);
    let Some(top) = opened(&known, &open) else { return report.fault(title, &screen, "a click opens no menu") };
    known.push(open.parts[top].id);
    let middle = open.parts[top].shown.center();
    for row in level(desk, title, &open, top, report) {
        let path = format!("{title} ▸ {}", row.name);
        if !row.whole() {
            turned(desk, ViewportId::ROOT, middle, vec2(0.0, -150.0), vec![row.clone()]);
        }
        let before = desk.look(ViewportId::ROOT);
        let Some(shown) = before.find(row.id).map(|at| before.parts[at].shown).filter(|shown| shown.is_positive()) else { continue };
        // The submenu may be open already: the pointer rested on the row while the menu was scrolled.
        let after = point(desk, shown.center());
        match opened(&known, &after) {
            Some(top) => {
                known.push(after.parts[top].id);
                level(desk, &path, &after, top, report);
            }
            None => report.fault(&path, &screen, "the submenu does not open under the pointer"),
        }
        // The next row takes the place of this submenu.
        point(desk, shown.center());
    }
    for _ in 0..3 {
        desk.key(ViewportId::ROOT, Key::Escape, Modifiers::NONE);
    }
    desk.frame(ViewportId::ROOT, vec![Event::PointerGone]);
    desk.rest(ViewportId::ROOT);
}

fn every_menu(screen: Screen) {
    let mut report = Report::new(format!("every_menu_fits_{}", screen.name()));
    let mut desk = Desk::new(screen);
    desk.stage(&SCENES[0], &mut report);
    let look = desk.rest(ViewportId::ROOT);
    let bar = look.parts.iter().position(|part| part.role == Role::MenuBar).expect("the window has a menu bar");
    let titles: Vec<Part> = look.below(bar).iter().filter(|part| part.role == Role::MenuItem).cloned().collect();
    assert!(titles.len() > 5, "the menu bar shows its menus: {titles:?}");
    for title in titles {
        if !title.whole() {
            report.part("menu bar", &screen, &title, "the menu's title is not in view");
        }
        menu(&mut desk, &title.name, title.shown.center(), &mut report);
        report.names(&title.name, &desk);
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
