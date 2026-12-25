//! Every panel of the built-in workspaces, and every page, at every laptop size: it keeps some room, and each control it has
//! in a big window shows, comes into view with the wheel, or stands in a menu of the panel.

use std::collections::{BTreeMap, BTreeSet};

use craft::ui::contract::PopupKind;
use craft::ui::runtime::egui::access::NodeKey;
use egui::{Pos2, Vec2, vec2};
use filmcraft_ui_egui::dock::{LayoutExt as _, PanelKind};
use serde_json::json;

use super::look::{Look, Scope, is_control, is_menu_item, look_through, place};
use super::pictures::{folder, note};
use super::{EXTREME, Laptop, ROOMY, SIZES, Size, guarded};
use crate::support::Drive;

/// The least room in which a panel is of use. The Tools and the Audio Meters are a narrow column.
const LEAST: Vec2 = vec2(100.0, 60.0);
const LEAST_COLUMN: Vec2 = vec2(24.0, 60.0);

/// The controls of a track header, by the end of their keys: the Timeline's other nodes under `timeline.track.` are drawn
/// at their times, wherever those are.
const HEADER: [&str; 8] = [".target", ".sourcePatch", ".syncLock", ".locked", ".enabled", ".muted", ".solo", ".voiceover"];
const TIMELINE: [&str; 3] = ["timeline.tab.", "timeline.toggle.", "timeline.timecode"];

/// The pages, and what the control channel calls them.
const PAGES: [&str; 3] = ["home", "import", "export"];

/// The names of controls by their keys, as `Reach::seen` has them.
type Names = BTreeMap<String, String>;

/// The sizes to check, and with the pictures the one that is only told.
fn sizes() -> impl Iterator<Item = Size> {
    SIZES.into_iter().chain(folder().is_some().then_some(EXTREME))
}

/// Puts the faults `found` at `size` where they belong: in a note for the extreme size.
fn file(faults: &mut Vec<String>, size: Size, found: Vec<String>) {
    if size == EXTREME { note("panels-at-911x460.txt", &found) } else { faults.extend(found) }
}

/// The faults of the workspaces `names`.
pub fn sweep(names: &[&str]) -> Vec<String> {
    names.iter().flat_map(|name| guarded(name, || workspace(name))).collect()
}

fn workspace(name: &str) -> Vec<String> {
    let mut d = Laptop::demo(ROOMY);
    d.workspace(name);
    fill_panels(&mut d, name);
    let panels = d.app().ui.dock.visible_panels();
    let mut parts: Vec<Part> = panels.into_iter().map(Part::Panel).collect();
    parts.push(Part::Header);
    let big: Vec<Names> = parts.iter().map(|part| part.reach(&mut d).0).collect();
    let mut faults = Vec::new();
    for size in sizes() {
        d.resize(size);
        for (part, big) in parts.iter().zip(&big) {
            let found = part.check(&mut d, big).into_iter().map(|fault| format!("{name} at {size}: {}: {fault}", part.name())).collect();
            file(&mut faults, size, found);
        }
    }
    faults
}

/// Selects what the panels in front of the workspace `name` show the settings of.
fn fill_panels(d: &mut Laptop, name: &str) {
    let item = d.video(0).item.0;
    d.exec("source.open", json!({"item": item}));
    let clip = if name == "Audio" { d.audio(0) } else { d.video(0) };
    if name == "Captions and Graphics" {
        d.exec("captions.add", json!({"text": "Ocean at sunset", "seconds": 1.0}));
        let title = d.exec("graphics.newText", json!({"text": "Title", "time": clip.start.0}))["clip"].clone();
        d.exec("timeline.select", json!({"clips": [title]}));
    } else {
        d.select(&clip);
    }
    d.frames(4);
}

/// Every panel in turn at one size, those behind the tabs of others too.
pub fn behind_tabs(size: Size) -> Vec<String> {
    let mut d = Laptop::demo(size);
    d.workspace("All Panels");
    fill_panels(&mut d, "All Panels");
    let mut faults = Vec::new();
    for panel in PanelKind::ALL {
        d.ok("ui.panel.show", json!({"panel": panel.id()}));
        d.frames(3);
        let part = Part::Panel(panel);
        faults.extend(part.check(&mut d, &Names::new()).into_iter().map(|fault| format!("{} at {size}: {fault}", part.name())));
    }
    faults
}

/// The faults of the pages Home, Import and Export.
pub fn pages() -> Vec<String> {
    let mut faults = Vec::new();
    for page in PAGES {
        let mut d = Laptop::demo(ROOMY);
        d.ok("ui.set", json!({"mode": page}));
        d.frames(4);
        let big = Part::Page.reach(&mut d).0;
        for size in sizes() {
            d.resize(size);
            let found = Part::Page.check(&mut d, &big).into_iter().map(|fault| format!("the {page} page at {size}: {fault}")).collect();
            file(&mut faults, size, found);
        }
    }
    faults
}

/// A part of the window whose controls are looked at.
#[derive(Clone, Copy)]
enum Part {
    /// The body of a docked panel.
    Panel(PanelKind),
    /// The bar over the panels: the menus, the pages, the workspace and the buttons at its end.
    Header,
    /// All of the window, on a page without panels.
    Page,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Self::Panel(panel) => panel.context_name(),
            Self::Header => "the header",
            Self::Page => "the page",
        }
    }

    fn root(self, look: &Look) -> Option<NodeKey> {
        match self {
            Self::Panel(panel) => look.keyed(&format!("panel.{}", panel.id())),
            Self::Header | Self::Page => look.tree.root_key(),
        }
    }

    /// Whether `node` is one of its controls that must be in reach.
    fn wants(self, look: &Look, node: NodeKey) -> bool {
        let key = look.key(node);
        let control = look.kind(node).is_some_and(is_control);
        match self {
            Self::Panel(PanelKind::Timeline) => {
                let header = key.starts_with("timeline.track.") && HEADER.iter().any(|end| key.ends_with(end));
                control && (header || TIMELINE.iter().any(|start| key.starts_with(start)))
            }
            Self::Panel(_) | Self::Page => control,
            Self::Header => (control && key.starts_with("header.")) || look.kind(node).is_some_and(is_menu_item),
        }
    }

    /// The controls that show or come into view, and the faults of the others.
    fn reach(self, d: &mut Laptop) -> (Names, Vec<String>) {
        match look_through(d, &Scope { root: &|look| self.root(look), wanted: &|look, node| self.wants(look, node) }) {
            Ok(reach) => (reach.seen, reach.faults),
            Err(why) => (Names::new(), vec![why]),
        }
    }

    /// Its faults as the window is now; `big` are its controls in a big window.
    fn check(self, d: &mut Laptop, big: &Names) -> Vec<String> {
        let look = d.look();
        let Some(root) = self.root(&look) else { return vec!["it is not on screen".to_owned()] };
        let at = look.full(root);
        let mut faults = Vec::new();
        if let Self::Panel(panel) = self {
            let least = if matches!(panel, PanelKind::Tools | PanelKind::AudioMeters) { LEAST_COLUMN } else { LEAST };
            if !look.window.expand(1.0).contains_rect(at) {
                faults.push(format!("it lies outside the window, at {}", place(at)));
            }
            if at.width() < least.x || at.height() < least.y {
                faults.push(format!("it is squeezed to {}", place(at)));
            }
        }
        let (seen, lost) = self.reach(d);
        faults.extend(lost);
        faults.extend(self.gone(d, big, &seen));
        faults
    }

    /// The controls of `big` that neither show now nor stand in a menu of this part.
    fn gone(self, d: &mut Laptop, big: &Names, seen: &Names) -> Vec<String> {
        let shown: BTreeSet<&String> = seen.values().collect();
        let missing: Vec<_> = big.iter().filter(|(key, name)| !seen.contains_key(*key) && !shown.contains(name)).collect();
        if missing.is_empty() {
            return Vec::new();
        }
        let rows = self.menu_rows(d);
        missing.into_iter().filter(|(_, name)| !rows.contains(*name)).map(|(key, name)| format!("“{name}” [{key}] is there in a big window only")).collect()
    }

    /// The names in the menus that open from this part: a short bar keeps the buttons it has no room for in one.
    fn menu_rows(self, d: &mut Laptop) -> BTreeSet<String> {
        let look = d.look();
        let Some(root) = self.root(&look) else { return BTreeSet::new() };
        let opens = |node: &NodeKey| self.wants(&look, *node) && look.tree.has_popup_of(*node) == Some(PopupKind::Menu) && look.whole(*node, look.window);
        let buttons: Vec<Pos2> = look.under(root).into_iter().filter(opens).map(|node| look.full(node).center()).collect();
        let mut rows = BTreeSet::new();
        for at in buttons {
            d.click_at(at);
            let open = d.look();
            let items = open.nodes().iter().filter(|node| open.kind(**node).is_some_and(is_menu_item));
            rows.extend(items.map(|node| open.name(*node).to_owned()));
            d.press("Escape");
        }
        rows
    }
}
