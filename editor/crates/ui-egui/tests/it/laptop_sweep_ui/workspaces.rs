//! Every panel of the built-in workspaces, and every page, at every laptop size: it keeps some room, no text in it lies over
//! another, no field cuts its value, and each control it has in a big window shows, comes into view with the wheel, or stands
//! in a menu of the panel. So does what stands behind a tab or in a closed section of a panel.

use std::collections::{BTreeMap, BTreeSet};

use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::{Action, Role as Kind};
use egui::{Pos2, Vec2, vec2};
use egui_kittest::HarnessBuilder;
use filmcraft_ui_egui::FilmcraftApp;
use filmcraft_ui_egui::dock::{self, LayoutExt as _, PanelKind};
use serde_json::json;

use super::look::{Look, Scope, crossed_texts, is_control, is_menu_item, is_row, look_through, place, written};
use super::pictures::{self, folder, note};
use super::{EXTREME, Laptop, ROOMY, SIZES, Size, cases, guarded, menus};
use crate::support::{Drive, builder};

/// The least room in which a panel is of use. The Tools and the Audio Meters are a narrow column.
const LEAST: Vec2 = vec2(100.0, 60.0);
const LEAST_COLUMN: Vec2 = vec2(24.0, 60.0);

/// The controls of a track header, by the end of their keys: the Timeline's other nodes under `timeline.track.` are drawn
/// at their times, wherever those are.
const HEADER: [&str; 8] = [".target", ".sourcePatch", ".syncLock", ".locked", ".enabled", ".muted", ".solo", ".voiceover"];
const TIMELINE: [&str; 3] = ["timeline.tab.", "timeline.toggle.", "timeline.timecode"];

/// The pages, and what the control channel calls them.
pub const PAGES: [&str; 3] = ["home", "import", "export"];

/// What a page is opened for: these show at once, whatever has to be scrolled to.
const MAIN: [&str; 2] = ["export.sendToQueue", "export.button"];

/// The panels that show a part of their controls at first, by the workspace that fills them: the others stand behind a tab
/// in the panel or in a closed section.
const IN_PARTS: [(&str, &[PanelKind]); 3] = [
    ("Color", &[PanelKind::LumetriColor]),
    ("Audio", &[PanelKind::EssentialSound, PanelKind::AudioTrackMixer]),
    ("Captions and Graphics", &[PanelKind::EssentialGraphics, PanelKind::Properties, PanelKind::Text]),
];

/// The types of a sound clip; each has sections of its own in Essential Sound.
const SOUNDS: [&str; 4] = ["dialogue", "music", "sfx", "ambience"];

/// The most sections opened in one panel.
const SECTIONS: usize = 24;

/// The names of controls by their keys, as `Reach::seen` has them.
type Names = BTreeMap<String, String>;

/// Whether the extreme size is looked at too, for its note beside the pictures.
fn told() -> bool {
    folder().is_some()
}

/// Puts the faults `found` at `size` where they belong: in a note for the extreme size.
fn file(faults: &mut Vec<String>, size: Size, found: Vec<String>) {
    if size == EXTREME { note("panels-at-911x460.txt", &found) } else { faults.extend(found) }
}

/// The workspaces the sweep goes through; the others are laid out as one of these.
const SWEPT: [&str; 9] = ["Editing", "Assembly", "Vertical", "Color", "Effects", "Audio", "Captions and Graphics", "Lined Script", "All Panels"];

/// The built-in workspaces with a layout of their own that the sweep passes over.
pub fn missing() -> Vec<String> {
    let known = |name: &str| SWEPT.iter().any(|swept| dock::workspace(swept) == dock::workspace(name));
    dock::WORKSPACES.iter().filter(|name| !known(name)).map(|name| format!("the workspace {name} is not in the sweep")).collect()
}

/// The faults of the workspace `name` at `sizes`.
pub fn sweep(name: &str, sizes: &[Size]) -> Vec<String> {
    guarded(name, || workspace(name, sizes))
}

fn workspace(name: &str, sizes: &[Size]) -> Vec<String> {
    let mut d = Laptop::demo(ROOMY);
    d.workspace(name);
    fill_panels(&mut d, name);
    let panels = d.app().ui.dock.visible_panels();
    let mut parts: Vec<Part> = panels.into_iter().map(Part::Panel).collect();
    parts.push(Part::Header);
    let big: Vec<Names> = parts.iter().map(|part| part.reach(&mut d).0).collect();
    let mut faults = Vec::new();
    for size in sizes.iter().copied().chain((told() && sizes.contains(&SIZES[0])).then_some(EXTREME)) {
        d.resize(size);
        let mut found = Vec::new();
        for (part, big) in parts.iter().zip(&big) {
            found.extend(part.check(&mut d, big).into_iter().map(|fault| format!("{name} at {size}: {}: {fault}", part.name())));
        }
        if !found.is_empty() && size != EXTREME {
            pictures::fault_of(&format!("workspace {name}"), size, |d| {
                d.workspace(name);
                fill_panels(d, name);
            });
        }
        file(&mut faults, size, found);
    }
    faults
}

/// Selects what the panels in front of the workspace `name` show the settings of.
pub fn fill_panels(d: &mut Laptop, name: &str) {
    let item = d.video(0).item.0;
    d.exec("source.open", json!({"item": item}));
    // the demo's fourth shot is graded, so Lumetri has its sections
    let clip = match name {
        "Audio" => d.audio(0),
        "Color" => d.video(3),
        _ => d.video(0),
    };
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
        let show = |d: &mut Laptop| {
            d.ok("ui.panel.show", json!({"panel": panel.id()}));
            d.frames(3);
        };
        show(&mut d);
        let part = Part::Panel(panel);
        let found = part.check(&mut d, &Names::new());
        if !found.is_empty() {
            pictures::fault_of(&format!("panel {}", part.name()), size, |d| {
                d.workspace("All Panels");
                fill_panels(d, "All Panels");
                show(d);
            });
        }
        faults.extend(found.into_iter().map(|fault| format!("{} at {size}: {fault}", part.name())));
    }
    faults
}

/// The faults of the lists and menus in every panel, at the size with the least room for them.
pub fn lists_of_panels() -> Vec<String> {
    let mut d = Laptop::demo(SIZES[1]);
    d.workspace("All Panels");
    fill_panels(&mut d, "All Panels");
    let mut faults = Vec::new();
    for panel in PanelKind::ALL {
        let part = Part::Panel(panel);
        let found = guarded(part.name(), || {
            d.ok("ui.panel.show", json!({"panel": panel.id()}));
            d.frames(3);
            menus::of_the_fields(&mut d, &|look| part.root(look))
        });
        faults.extend(found.into_iter().map(|fault| format!("{}: {fault}", part.name())));
    }
    faults
}

/// The faults of the lists and menus in the header and on the pages, at the same size.
pub fn lists_of_pages() -> Vec<String> {
    let mut faults = Vec::new();
    for page in PAGES {
        let found = guarded(page, || {
            let mut d = Laptop::demo(SIZES[1]);
            d.ok("ui.set", json!({"mode": page}));
            d.frames(4);
            menus::of_the_fields(&mut d, &|look| Part::Page.root(look))
        });
        faults.extend(found.into_iter().map(|fault| format!("the {page} page: {fault}")));
    }
    faults
}

/// The faults of the pages Home, Import and Export.
pub fn pages() -> Vec<String> {
    let mut faults = Vec::new();
    for page in PAGES {
        let open = |size: Size| {
            let mut d = Laptop::demo(size);
            d.ok("ui.set", json!({"mode": page}));
            d.frames(4);
            d
        };
        let big = Part::Page.reach(&mut open(ROOMY)).0;
        for size in SIZES.into_iter().chain(told().then_some(EXTREME)) {
            let found: Vec<String> = Part::Page.check(&mut open(size), &big).into_iter().map(|fault| format!("the {page} page at {size}: {fault}")).collect();
            if !found.is_empty() && size != EXTREME {
                pictures::fault_of(&format!("page {page}"), size, |d| {
                    d.ok("ui.set", json!({"mode": page}));
                });
            }
            file(&mut faults, size, found);
        }
    }
    faults
}

/// The faults of the panels in [`IN_PARTS`] and of the pages, with every tab shown in turn and every section open.
pub fn opened(size: Size) -> Vec<String> {
    let mut faults = Vec::new();
    let mut sections = 0;
    open_all(size, builder, &mut |d, part, name, opened| {
        sections += opened;
        faults.extend(part.check(d, &Names::new()).into_iter().map(|fault| format!("{name} at {size}: {fault}")));
    });
    if sections == 0 {
        faults.push(format!("no section was opened at {size}"));
    }
    faults
}

/// Shows the panels in [`IN_PARTS`] and the pages one after the other, each of their tabs with all its sections open, and
/// calls `see` with it, its name and the number of sections that were closed.
pub fn open_all(size: Size, b: fn() -> HarnessBuilder<FilmcraftApp>, see: &mut dyn FnMut(&mut Laptop, Part, &str, usize)) {
    for (workspace, panels) in IN_PARTS {
        let mut d = Laptop::on(cases::demo, b(), size);
        d.workspace(workspace);
        fill_panels(&mut d, workspace);
        for panel in panels {
            d.ok("ui.panel.show", json!({"panel": panel.id()}));
            let sounds: &[&str] = if *panel == PanelKind::EssentialSound { &SOUNDS } else { &[""] };
            for sound in sounds {
                if !sound.is_empty() {
                    let clip = d.audio(0).id.0;
                    d.exec("essentialSound.setType", json!({"clips": [clip], "type": sound}));
                }
                d.frames(3);
                let part = Part::Panel(*panel);
                for tab in part.tabs(&d.look()) {
                    if !tab.is_empty() {
                        d.click(&tab);
                    }
                    let opened = open_sections(&mut d, part);
                    see(&mut d, part, format!("{} {sound} {tab}", panel.context_name()).trim(), opened);
                }
            }
        }
    }
    for page in PAGES {
        let mut d = Laptop::on(cases::demo, b(), size);
        d.ok("ui.set", json!({"mode": page}));
        d.frames(4);
        let opened = open_sections(&mut d, Part::Page);
        see(&mut d, Part::Page, &format!("the {page} page"), opened);
    }
}

/// Opens the closed sections of `part` as a screen reader does; how many there were.
fn open_sections(d: &mut Laptop, part: Part) -> usize {
    let mut asked = BTreeSet::new();
    for _ in 0..SECTIONS {
        let look = d.look();
        let closed = |node: &NodeKey| {
            let folds = look.tree.expanded_of(*node) == Some(false) && look.tree.has_popup_of(*node).is_none() && !look.kind(*node).is_some_and(is_row);
            // the panel's own menu folds out as well
            folds && !look.key(*node).starts_with("panel.menu.") && !look.tree.is_disabled_key(*node) && !asked.contains(&node.raw())
        };
        let Some(section) = part.root(&look).and_then(|root| look.under(root).into_iter().find(closed)) else { break };
        asked.insert(section.raw());
        d.ask(section, Action::Expand);
    }
    asked.len()
}

/// A part of the window whose controls are looked at.
#[derive(Clone, Copy)]
pub enum Part {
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

    pub fn root(self, look: &Look) -> Option<NodeKey> {
        match self {
            Self::Panel(panel) => look.keyed(&format!("panel.{}", panel.id())),
            Self::Header | Self::Page => look.tree.root_key(),
        }
    }

    /// The keys of the tabs in the panel, or an empty one for a panel without.
    fn tabs(self, look: &Look) -> Vec<String> {
        let nodes = self.root(look).map(|root| look.under(root)).unwrap_or_default();
        let inner = nodes.into_iter().filter(|node| look.kind(*node) == Some(Kind::Tab)).map(|node| look.key(node)).filter(|key| !key.starts_with("panel."));
        let tabs: Vec<String> = inner.map(str::to_owned).collect();
        if tabs.is_empty() { vec![String::new()] } else { tabs }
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

    /// The names and keys of all its controls, whether they show or not.
    fn laid_out(self, look: &Look) -> BTreeSet<String> {
        let nodes = self.root(look).map(|root| look.under(root)).unwrap_or_default();
        nodes.into_iter().filter(|node| self.wants(look, *node)).flat_map(|node| [look.key(node).to_owned(), look.name(node).to_owned()]).collect()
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
        if !matches!(self, Self::Header) {
            let frame = if at.is_positive() { at } else { look.window };
            let texts = written(&d.harness, frame);
            faults.extend(crossed_texts(&texts));
            faults.extend(look.cut_values(root, frame, &texts));
        }
        if let Self::Page = self {
            let main = MAIN.iter().filter_map(|key| look.keyed(key)).filter(|button| !look.whole(*button, look.window));
            faults.extend(main.map(|button| format!("{} does not show at once", look.describe(button))));
        }
        let (seen, lost) = self.reach(d);
        faults.extend(lost);
        faults.extend(self.gone(d, big, &seen));
        faults
    }

    /// The controls of `big` that are not there now, nor in a menu of this part. One that is there and out of reach is told
    /// already.
    fn gone(self, d: &mut Laptop, big: &Names, seen: &Names) -> Vec<String> {
        let shown: BTreeSet<&String> = seen.values().collect();
        let there = self.laid_out(&d.look());
        let missing: Vec<_> =
            big.iter().filter(|(key, name)| !seen.contains_key(*key) && !shown.contains(name) && !there.contains(*key) && !there.contains(*name)).collect();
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
        // the menu bar has the titles it has no room for in one more at its end
        let rest = |node: NodeKey| look.kind(node).is_some_and(is_menu_item) && matches!(look.name(node), "…" | "Menu");
        let opens = |node: &NodeKey| self.wants(&look, *node) && (menus::opens(&look, *node) || rest(*node)) && look.whole(*node, look.window);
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
