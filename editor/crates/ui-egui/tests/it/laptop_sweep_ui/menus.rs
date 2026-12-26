//! Every menu at the sizes of a 1366x768 laptop: those of the menu bar with their submenus, those under the right mouse
//! button, and the lists of drop-down fields. Each lies in the window, and its rows show or come into view with the wheel.

use std::collections::BTreeSet;

use craft::ui::contract::PopupKind;
use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::Role as Kind;
use egui::{Pos2, Rect, pos2};
use filmcraft_ui_egui::dock::{LayoutExt as _, PanelKind};
use serde_json::json;

use super::look::{Control, Look, Scope, controls, is_menu_item, is_row, look_through, place, roll_to, roll_to_control};
use super::{Laptop, Size, guarded, pictures};
use crate::support::{Drive, demo_footage};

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

/// The faults of the menus under the right mouse button and of the panels' own menus: those of the panels in front in the
/// workspace the app starts with, and those of all panels.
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
    let in_front = d.app().ui.dock.visible_panels().into_iter().map(|panel| ("Editing", panel));
    for (workspace, panel) in in_front.chain(PanelKind::ALL.into_iter().map(|panel| ("All Panels", panel))) {
        let name = panel.context_name();
        let button = |d: &mut Laptop| {
            d.workspace(workspace);
            d.ok("ui.panel.show", json!({"panel": panel.id()}));
            d.frames(3);
            Click { at: middle(d, &format!("panel.menu.{}", panel.id())), button: "left" }
        };
        let found = guarded(name, || {
            let click = button(&mut d);
            with_submenus(&mut d, click, &mut Vec::new(), 0)
        });
        if !found.is_empty() {
            pictures::fault_of(&format!("menu of {name} in {workspace}"), size, |d| {
                let click = button(d);
                // the picture shows how far it got
                let _ = open(d, click, &[]);
            });
        }
        faults.extend(found.into_iter().map(|fault| format!("the menu of the panel {name} in {workspace} at {size}: {fault}")));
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
    ("a project bin", |d| {
        let (bin, _) = demo_footage(d.app());
        middle(d, &format!("project.bin.{bin}"))
    }),
    ("a project item", |d| {
        let (bin, items) = demo_footage(d.app());
        d.ok("ui.menu.invoke", json!({"id": "projectPanel.openBin", "params": {"bin": bin, "how": "inPlace"}}));
        d.frames(3);
        middle(d, &format!("project.item.{}", items[0]))
    }),
    ("the program timecode", |d| middle(d, "program.timecode")),
    ("an effect of a clip", |d| {
        d.workspace("Effects");
        d.ok("ui.panel.show", json!({"panel": PanelKind::EffectControls.id()}));
        d.frames(3);
        middle(d, "effectControls.effect.motion")
    }),
];

/// The tools that hide others under them: a click picks the tool, and the menu of the others takes a long press.
const TOOL: &str = "tools.";

/// The list of the scripts of a project, which has none before one is imported.
const SCRIPTS: &str = "script.document";

/// Whether a click on `node` opens a list or menu. Fields for text and numbers and a bar of tabs have a menu too, under the
/// right mouse button.
pub fn opens(look: &Look, node: NodeKey) -> bool {
    let popup = matches!(look.tree.has_popup_of(node), Some(PopupKind::Menu | PopupKind::Listbox));
    let clicked = matches!(look.kind(node), Some(Kind::Button | Kind::DefaultButton | Kind::ComboBox));
    popup && clicked && !look.tree.is_disabled_key(node) && !look.key(node).starts_with(TOOL)
}

/// The faults of the lists and menus that the drop-down fields and buttons under `root` open with a click, those further
/// down too.
pub fn of_the_fields(d: &mut Laptop, root: &dyn Fn(&Look) -> Option<NodeKey>) -> Vec<String> {
    let fields = controls(d, &Scope { root, wanted: &opens });
    let of_one = |field: Control| of_a_field(d, root, &field).unwrap_or_else(|| vec![format!("{} does not come into view to open its list", field.what)]);
    fields.into_iter().flat_map(of_one).collect()
}

/// The faults of the list that the drop-down field `control` opens, or why it opens none. `None` when it is out of reach.
fn of_a_field(d: &mut Laptop, root: &dyn Fn(&Look) -> Option<NodeKey>, control: &Control) -> Option<Vec<String>> {
    let raw = roll_to_control(d, &Scope { root, wanted: &|_, _| true }, control)?;
    let look = d.look();
    let field = look.find(raw)?;
    let name = look.describe(field);
    let mut before = lists(&look);
    d.click_at(look.part(field, look.window).center());
    let look = d.look();
    let Some(list) = newest_of(lists(&look), &mut before) else { return Some(vec![format!("{name} opens no list")]) };
    let mut faults = Vec::new();
    let at = look.find(list).map_or(Rect::NOTHING, |list| look.full(list));
    if !look.window.expand(1.0).contains_rect(at) {
        faults.push(format!("the list of {name} lies outside the window, at {}", place(at)));
    }
    let row = |look: &Look, node: NodeKey| look.kind(node).is_some_and(|kind| is_menu_item(kind) || is_row(kind));
    let empty = !look.find(list).is_some_and(|list| look.under(list).into_iter().any(|node| row(&look, node)));
    if empty && look.find(raw).is_none_or(|field| look.key(field) != SCRIPTS) {
        faults.push(format!("the list of {name} is empty"));
    }
    match look_through(d, &Scope { root: &|look| look.find(list), wanted: &row }) {
        Ok(reach) => faults.extend(reach.faults.into_iter().map(|fault| format!("the list of {name}: {fault}"))),
        Err(why) => faults.push(format!("the list of {name}: {why}")),
    }
    d.press("Escape");
    if d.look().find(list).is_some() {
        faults.push(format!("the list of {name} stays open after Escape"));
    }
    Some(faults)
}

/// The open menus and lists, those that are part of a panel or dialog among them.
pub fn lists(look: &Look) -> BTreeSet<u64> {
    look.nodes().iter().filter(|node| matches!(look.kind(**node), Some(Kind::Menu | Kind::ListBox))).map(|node| node.raw()).collect()
}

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
    if !look.under(node).into_iter().any(|row| is_row_of(&look, menu, row)) {
        faults.push(format!("{at}it is empty"));
    }
    let deeper = |row: &NodeKey| is_row_of(&look, menu, *row) && look.tree.has_popup_of(*row) == Some(PopupKind::Menu) && !look.tree.is_disabled_key(*row);
    let submenus: Vec<String> = look.under(node).into_iter().filter(deeper).map(|row| look.name(row).to_owned()).collect();
    let scope = Scope { root: &|look| look.find(menu), wanted: &|look, node| is_row_of(look, menu, node) };
    match look_through(d, &scope) {
        Ok(reach) => faults.extend(reach.faults.into_iter().map(|fault| format!("{at}{fault}"))),
        Err(why) => faults.push(format!("{at}{why}")),
    }
    // the app's menus go three deep
    if depth == 3 {
        faults.extend(submenus.iter().map(|submenu| format!("{at}{submenu} opens a menu deeper than the sweep goes")));
        return faults;
    }
    for submenu in submenus {
        path.push(submenu);
        faults.extend(with_submenus(d, click, path, depth + 1));
        path.pop();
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
    let clicked = |d: &mut Laptop, before: &mut BTreeSet<u64>| {
        d.ok("ui.click", json!({"x": click.at.x, "y": click.at.y, "button": click.button}));
        d.frames(3);
        newest(d, before)
    };
    let Some(mut menu) = clicked(d, &mut before) else {
        let there = under(&d.look(), click.at);
        let next = if clicked(d, &mut before).is_some() { ", only with the next one" } else { "" };
        return Err(format!("it does not open with a click on {there}{next}"));
    };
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

/// The smallest thing at `at`.
fn under(look: &Look, at: Pos2) -> String {
    let there = look.nodes().iter().copied().filter(|node| look.full(*node).contains(at));
    there.min_by(|one, other| look.full(*one).area().total_cmp(&look.full(*other).area())).map_or_else(|| "nothing".to_owned(), |node| look.describe(node))
}

/// The menu that is open now and was not among `before`, which gets it.
fn newest(d: &mut Laptop, before: &mut BTreeSet<u64>) -> Option<u64> {
    newest_of(menus(&d.look()), before)
}

/// What is in `now` and was not among `before`, which gets it.
pub fn newest_of(now: BTreeSet<u64>, before: &mut BTreeSet<u64>) -> Option<u64> {
    let new = now.iter().copied().rfind(|menu| !before.contains(menu));
    *before = now;
    new
}
