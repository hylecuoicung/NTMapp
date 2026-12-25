//! Every menu at the sizes of a 1366x768 laptop: those of the menu bar with their submenus, and those under the right mouse
//! button. Each lies in the window, and its rows show or come into view with the wheel.

use std::collections::BTreeSet;

use craft::ui::contract::PopupKind;
use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::Role as Kind;
use egui::{Pos2, pos2};
use filmcraft_ui_egui::dock::{LayoutExt as _, PanelKind};
use serde_json::json;

use super::look::{Look, Scope, is_menu_item, look_through, place, roll_to};
use super::{Laptop, Size, guarded};
use crate::support::Drive;

/// The click that opens a menu.
#[derive(Clone, Copy)]
struct Click {
    at: Pos2,
    button: &'static str,
}

/// The faults of the menu bar's menus and of all their submenus.
pub fn of_the_bar(size: Size) -> Vec<String> {
    let mut d = Laptop::demo(size);
    let clip = d.video(0);
    d.select(&clip);
    d.frames(3);
    let look = d.look();
    let Some(bar) = look.nodes().iter().copied().find(|node| look.kind(*node) == Some(Kind::MenuBar)) else {
        return vec![format!("no menu bar at {size}")];
    };
    let titles: Vec<(String, Pos2)> = look.under(bar).into_iter().map(|node| (look.name(node).to_owned(), look.full(node).center())).collect();
    let mut faults = Vec::new();
    for (title, at) in titles {
        let click = Click { at, button: "left" };
        let found = guarded(&title, || with_submenus(&mut d, click, &mut Vec::new(), 0));
        faults.extend(found.into_iter().map(|fault| format!("the menu {title} at {size}: {fault}")));
    }
    faults
}

/// The faults of the menus under the right mouse button and of the panels' own menus.
pub fn of_the_panels(size: Size) -> Vec<String> {
    let mut d = Laptop::demo(size);
    let mut faults = Vec::new();
    for (name, spot) in CONTEXT {
        let found = guarded(name, || {
            d.workspace("Editing");
            let clip = d.video(1);
            d.select(&clip);
            let at = spot(&mut d);
            with_submenus(&mut d, Click { at, button: "right" }, &mut Vec::new(), 0)
        });
        faults.extend(found.into_iter().map(|fault| format!("the menu of {name} at {size}: {fault}")));
    }
    d.workspace("Editing");
    for panel in d.app().ui.dock.visible_panels() {
        let name = panel.context_name();
        let found = guarded(name, || {
            let (x, y) = d.middle(&format!("panel.menu.{}", panel.id()));
            with_submenus(&mut d, Click { at: pos2(x as f32, y as f32), button: "left" }, &mut Vec::new(), 0)
        });
        faults.extend(found.into_iter().map(|fault| format!("the menu of the panel {name} at {size}: {fault}")));
    }
    faults
}

/// What has a menu under the right mouse button, and where to click it.
const CONTEXT: [(&str, fn(&mut Laptop) -> Pos2); 9] = [
    ("a video clip", |d| {
        let clip = d.video(1).id.0;
        middle(d, &format!("timeline.clip.{clip}"))
    }),
    ("a sound clip", |d| {
        let clip = d.audio(0).id.0;
        middle(d, &format!("timeline.clip.{clip}"))
    }),
    ("a track header", |d| {
        let [x, y, _, height] = d.expect_rect("timeline.track.V1.sourcePatch").map(|v| v as f32);
        pos2(x - 4.0, y + height / 2.0)
    }),
    ("the time ruler", |d| middle(d, "timeline.ruler")),
    ("a sequence's tab", |d| {
        let sequence = d.app().session.state.active_sequence.unwrap().0;
        middle(d, &format!("timeline.tab.{sequence}"))
    }),
    ("a project item", |d| {
        let item = d.video(0).item.0;
        middle(d, &format!("project.item.{item}"))
    }),
    ("the program picture", |d| middle(d, "program.picture")),
    ("the program timecode", |d| middle(d, "program.timecode")),
    ("an effect of a clip", |d| {
        d.workspace("Effects");
        d.ok("ui.panel.show", json!({"panel": PanelKind::EffectControls.id()}));
        d.frames(3);
        middle(d, "effectControls.effect.motion")
    }),
];

fn middle(d: &mut Laptop, key: &str) -> Pos2 {
    let (x, y) = d.middle(key);
    pos2(x as f32, y as f32)
}

fn menus(look: &Look) -> BTreeSet<u64> {
    look.nodes().iter().filter(|node| look.kind(**node) == Some(Kind::Menu)).map(|node| node.raw()).collect()
}

/// Whether `node` is a row of the menu `menu` itself, not of a submenu open beside it.
fn is_row_of(look: &Look, menu: u64, node: NodeKey) -> bool {
    let holder = look.holders(node).find(|holder| look.kind(*holder) == Some(Kind::Menu));
    look.kind(node).is_some_and(is_menu_item) && holder.is_some_and(|holder| holder.raw() == menu)
}

/// The faults of the menu that `click` and then the rows `path` open, and of its own submenus.
fn with_submenus(d: &mut Laptop, click: Click, path: &mut Vec<String>, depth: usize) -> Vec<String> {
    let at = path.iter().fold(String::new(), |at, row| format!("{at}{row} > "));
    let menu = match open(d, click, path) {
        Ok(menu) => menu,
        Err(why) => return vec![format!("{at}{why}")],
    };
    let look = d.look();
    let Some(node) = look.find(menu) else { return vec![format!("{at}it closed by itself")] };
    let mut faults = Vec::new();
    if !look.window.expand(1.0).contains_rect(look.full(node)) {
        faults.push(format!("{at}it lies outside the window, at {}", place(look.full(node))));
    }
    let deeper = |row: &NodeKey| is_row_of(&look, menu, *row) && look.tree.has_popup_of(*row) == Some(PopupKind::Menu) && !look.tree.is_disabled_key(*row);
    let submenus: Vec<String> = look.under(node).into_iter().filter(deeper).map(|row| look.name(row).to_owned()).collect();
    let scope = Scope { root: &|look| look.find(menu), wanted: &|look, node| is_row_of(look, menu, node) };
    match look_through(d, &scope) {
        Ok(reach) => faults.extend(reach.faults.into_iter().map(|fault| format!("{at}{fault}"))),
        Err(why) => faults.push(format!("{at}{why}")),
    }
    // the app's menus go three deep
    if depth < 3 {
        for submenu in submenus {
            path.push(submenu);
            faults.extend(with_submenus(d, click, path, depth + 1));
            path.pop();
        }
    }
    faults
}

/// Opens the menu under `click`, then the submenus of the rows `path`; the number of the last one's node.
fn open(d: &mut Laptop, click: Click, path: &[String]) -> Result<u64, String> {
    for _ in 0..6 {
        if menus(&d.look()).is_empty() {
            break;
        }
        d.press("Escape");
    }
    let mut before = menus(&d.look());
    d.ok("ui.click", json!({"x": click.at.x, "y": click.at.y, "button": click.button}));
    d.frames(3);
    let mut menu = newest(d, &mut before).ok_or("it does not open")?;
    for name in path {
        let look = d.look();
        let items = look.find(menu).map(|node| look.under(node)).unwrap_or_default();
        let row = items.into_iter().find(|row| is_row_of(&look, menu, *row) && look.name(*row) == name);
        let row = row.ok_or_else(|| format!("the row {name} is gone"))?.raw();
        let scope = Scope { root: &|look| look.find(menu), wanted: &|_, _| true };
        if !roll_to(d, &scope, row) {
            return Err(format!("the row {name} does not come into view"));
        }
        let look = d.look();
        let at = look.find(row).map(|row| look.full(row).center()).ok_or("the row went away")?;
        d.click_at(at);
        menu = newest(d, &mut before).ok_or("it does not open")?;
    }
    Ok(menu)
}

/// The menu that is open now and was not among `before`, which gets it.
fn newest(d: &mut Laptop, before: &mut BTreeSet<u64>) -> Option<u64> {
    let now = menus(&d.look());
    let new = now.iter().copied().rfind(|menu| !before.contains(menu));
    *before = now;
    new
}
