//! Every panel of the built-in workspaces, and every page, at every laptop size: it keeps some room, no text in it lies over
//! another, no field cuts its value, its lists show some rows, and each control it has in a big window shows, comes into view
//! with the wheel, or stands in a menu of the panel. So does what stands behind a tab or in a closed section of a panel.

use std::collections::{BTreeMap, BTreeSet};

use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::{Action, Role as Kind};
use egui::{Pos2, Vec2, pos2, vec2};
use egui_kittest::HarnessBuilder;
use filmcraft_ui_egui::FilmcraftApp;
use filmcraft_ui_egui::dock::{self, LayoutExt as _, PanelKind};
use serde_json::json;

use super::look::{
    Control, List, Look, Page, Reach, Scope, controls, crossed_texts, is_control, is_menu_item, is_row, look_through_pages, place, roll_to_control, to_the_top,
    written,
};
use super::pictures::{self, folder, note};
use super::{EXTREME, Laptop, ROOMY, SIZES, Size, cases, guarded, menus};
use crate::support::{Drive, builder};

/// The least room in which a panel is of use. The Tools and the Audio Meters are a narrow column.
const LEAST: Vec2 = vec2(100.0, 60.0);
const LEAST_COLUMN: Vec2 = vec2(24.0, 60.0);

/// What the Timeline draws at its time, wherever that is: all that stands from its ruler down beside the headers of the
/// tracks, but for the bar that zooms.
const LANES: &str = "timeline.tracks";
const RULER: [&str; 2] = ["timeline.ruler", "timeline.markers"];
const ZOOM: &str = "timeline.zoomBar";

/// The pages, and what the control channel calls them.
pub const PAGES: [&str; 3] = ["home", "import", "export"];

/// What the Export page is opened for: these show at once, whatever has to be scrolled to.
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

/// The number fields of a panel or page a number is typed into.
const NUMBERS: usize = 4;
/// Those that are longer than their room in the small window: the wheel takes a typed number out of view there.
const LONG: [Part; 4] = [Part::Panel(PanelKind::LumetriColor), Part::Panel(PanelKind::EssentialSound), Part::Panel(PanelKind::Properties), Part::Page];
/// The switches of Essential Sound that are off at first: the numbers beside them take no value until then.
const SWITCHES: [&str; 13] = [
    "repair.noise.on",
    "repair.rumble.on",
    "repair.dehum.on",
    "repair.deess.on",
    "repair.reverb.on",
    "clarity.dynamics.on",
    "clarity.eq.on",
    "clarity.enhance.on",
    "creative.reverb.on",
    "creative.width.on",
    "ducking.enabled",
    "pan.enabled",
    "volume.on",
];
/// What gives the Export page a size and a rate to type, which follow the source at first.
const OF_ITS_OWN: [&str; 2] = ["export.video.matchSize", "export.video.fixedBitrate"];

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

/// What is left as it is: the workspace, the size and how the fault begins. Lined Script keeps two thirds of the height for
/// the script, so the Timeline of the lowest window shows half a track, and the others with the wheel.
const LEFT: [(&str, Size, &str); 1] = [("Lined Script", SIZES[1], "List “Video”")];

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
    let mut faults = Vec::new();
    let big: Vec<Reach> = parts.iter().map(|part| part.in_a_big_window(&mut d, &format!("{name}: {}", part.name()), &mut faults)).collect();
    for size in sizes.iter().copied().chain((told() && sizes.contains(&SIZES[0])).then_some(EXTREME)) {
        d.resize(size);
        let mut found = Vec::new();
        let left = |fault: &String| LEFT.iter().any(|(workspace, at, start)| *workspace == name && *at == size && fault.starts_with(start));
        for (part, big) in parts.iter().zip(&big) {
            let faults = part.check(&mut d, big).into_iter().filter(|fault| !left(fault));
            found.extend(faults.map(|fault| format!("{name} at {size}: {}: {fault}", part.name())));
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
    let mut d = Laptop::demo(ROOMY);
    d.workspace("All Panels");
    fill_panels(&mut d, "All Panels");
    let show = |d: &mut Laptop, panel: PanelKind| {
        d.ok("ui.panel.show", json!({"panel": panel.id()}));
        d.frames(3);
    };
    let mut faults = Vec::new();
    let mut big = Vec::new();
    for panel in PanelKind::ALL {
        show(&mut d, panel);
        big.push(Part::Panel(panel).in_a_big_window(&mut d, panel.context_name(), &mut faults));
    }
    d.resize(size);
    for (panel, big) in PanelKind::ALL.into_iter().zip(&big) {
        show(&mut d, panel);
        let found = Part::Panel(panel).check(&mut d, big);
        if !found.is_empty() {
            pictures::fault_of(&format!("panel {}", panel.context_name()), size, |d| {
                d.workspace("All Panels");
                fill_panels(d, "All Panels");
                show(d, panel);
            });
        }
        faults.extend(found.into_iter().map(|fault| format!("{} at {size}: {fault}", panel.context_name())));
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

/// The faults of the lists and menus behind the tabs in a panel and in its closed sections, at the same size.
pub fn lists_of_sections() -> Vec<String> {
    let mut faults = Vec::new();
    open_all(SIZES[1], builder, &mut |d, part, name, _| {
        let found = guarded(name, || menus::of_the_fields(d, &|look| part.root(look)));
        faults.extend(found.into_iter().map(|fault| format!("{name}: {fault}")));
    });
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
        let big = Part::Page.in_a_big_window(&mut open(ROOMY), &format!("the {page} page"), &mut faults);
        for size in SIZES.into_iter().chain(told().then_some(EXTREME)) {
            let mut d = open(size);
            let mut found = Part::Page.check(&mut d, &big);
            if page == "export" {
                let look = d.look();
                let cut = MAIN.iter().filter(|key| !look.keyed(key).is_some_and(|button| look.whole(button, look.window)));
                found.extend(cut.map(|key| format!("[{key}] does not show at once")));
            }
            let found: Vec<String> = found.into_iter().map(|fault| format!("the {page} page at {size}: {fault}")).collect();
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
    let mut big = BTreeMap::new();
    open_all(ROOMY, builder, &mut |d, part, name, _| {
        big.insert(name.to_owned(), part.in_a_big_window(d, name, &mut faults));
    });
    let mut sections = 0;
    open_all(size, builder, &mut |d, part, name, opened| {
        sections += opened;
        let big = big.remove(name).unwrap_or_default();
        faults.extend(part.check(d, &big).into_iter().map(|fault| format!("{name} at {size}: {fault}")));
    });
    faults.extend(big.into_keys().map(|name| format!("{name} is there in a big window only")));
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
pub fn open_sections(d: &mut Laptop, part: Part) -> usize {
    let (mut asked, mut opened) = (BTreeSet::new(), 0);
    loop {
        let look = d.look();
        let folds = |node: &NodeKey| look.tree.expanded_of(*node).is_some() && look.tree.has_popup_of(*node).is_none() && !look.kind(*node).is_some_and(is_row);
        // the panel's own menu folds out as well
        let own = |node: &NodeKey| !look.key(*node).starts_with("panel.menu.") && !look.tree.is_disabled_key(*node);
        let sections = part.root(&look).map(|root| look.under(root)).unwrap_or_default().into_iter().filter(|node| folds(node) && own(node));
        // two of the same name are told apart by their order, as an opened one keeps its place
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut named = sections.map(|section| {
            let name = format!("{} {}", look.key(section), look.name(section));
            let count = counts.entry(name.clone()).and_modify(|count| *count += 1).or_default();
            (format!("{name} {count}"), section)
        });
        let closed = |(name, section): &(String, NodeKey)| look.tree.expanded_of(*section) == Some(false) && asked.insert(name.clone());
        let Some((_, section)) = named.find(closed) else { return opened };
        let mut before = menus::lists(&look);
        d.ask(section, Action::Expand);
        let now = d.look();
        // some of them are menus, which don't say so
        if menus::newest_of(menus::lists(&now), &mut before).is_some() {
            d.press("Escape");
            continue;
        }
        let shut = now.find(section.raw()).is_some_and(|section| now.tree.expanded_of(section) == Some(false));
        assert!(!shut, "{} does not open", look.describe(section));
        opened += 1;
    }
}

/// The faults of the number fields of every panel and page: a number typed into one stays in it while the panel scrolls far
/// away with the wheel, and is what the field shows once it is entered. In a panel no field has the keyboard then.
pub fn typed_numbers() -> Vec<String> {
    let mut faults = Vec::new();
    let mut typed = 0;
    let mut turned_away = Vec::new();
    open_all(SIZES[1], builder, &mut |d, part, name, _| {
        let_numbers(d, part);
        let takes = |look: &Look, node: NodeKey| !look.tree.is_disabled_key(node) && !look.is_read_only(node) && !look.in_row(node);
        let is_number = |look: &Look, node: NodeKey| look.kind(node) == Some(Kind::SpinButton) && takes(look, node);
        let fields = controls(d, &Scope { root: &|look| part.root(look), wanted: &is_number });
        let step = fields.len().div_ceil(NUMBERS).max(1);
        for field in fields.iter().step_by(step) {
            typed += 1;
            let found = guarded(&field.what, || match a_typed_number(d, part, field) {
                Ok(away) => {
                    turned_away.extend(away.then_some(part));
                    Vec::new()
                }
                Err(fault) => vec![fault],
            });
            faults.extend(found.into_iter().map(|fault| format!("{name}: {}: {fault}", field.what)));
        }
    });
    if typed == 0 {
        faults.push("no number was typed".to_owned());
    }
    let stayed = LONG.iter().filter(|part| !turned_away.contains(part));
    faults.extend(stayed.map(|part| format!("{}: the wheel takes no typed number out of view", part.name())));
    faults
}

/// Turns the switches of Essential Sound on, for the numbers beside them.
pub fn switch_sound_on(d: &mut Laptop) {
    let clip = d.audio(0).id.0;
    for switch in SWITCHES {
        d.exec("essentialSound.set", json!({"clips": [clip], "key": switch, "value": true}));
    }
}

/// Lets the numbers of `part` be typed that wait for a setting beside them.
fn let_numbers(d: &mut Laptop, part: Part) {
    if part == Part::Panel(PanelKind::EssentialSound) {
        switch_sound_on(d);
    }
    for own in OF_ITS_OWN {
        if part == Part::Page && d.has(own) {
            d.click(own);
        }
    }
    d.frames(3);
}

/// Types another number into `field` of `part`, scrolls it away, enters the number and scrolls back to it. Whether the
/// field was out of view when the number was entered.
fn a_typed_number(d: &mut Laptop, part: Part, field: &Control) -> Result<bool, String> {
    let scope = Scope { root: &|look| part.root(look), wanted: &|_, _| true };
    let shown = |d: &mut Laptop, field: &Control| {
        let raw = roll_to_control(d, &scope, field).ok_or("it does not come into view")?;
        let look = d.look();
        let node = look.find(raw).ok_or("it went away")?;
        Ok::<_, String>((node, look.part(node, look.window), look.tree.numeric_of(node)))
    };
    let (node, at, number) = shown(d, field)?;
    let number = number.ok_or("it tells no number")?;
    let before = number.value.ok_or("it has no value")?;
    // as whole a number as its range has a step beside the one it shows
    let step = number.step.unwrap_or(1.0).max(1.0);
    let near = [before.trunc() + step, before.trunc() - step, number.range.end().midpoint(*number.range.start())];
    let wanted = near.into_iter().find(|value| number.range.contains(value) && *value != before).ok_or("its range has one number")?;
    d.click_at(at.center());
    d.ok("ui.key", json!({"key": "Cmd+A"}));
    d.ok("ui.type", json!({"text": format!("{wanted}")}));
    d.frames(2);
    let look = d.look();
    // over the names beside the fields, at the start of the view the field scrolls in
    let view = look.find(node.raw()).and_then(|node| look.scroller_of(node, &scope)).ok_or("it went away as it was typed in")?;
    let names = pos2(view.min.x + 8.0, view.center().y);
    // there and back, and away again
    for way in [-4000.0, 4000.0, -4000.0] {
        d.wheel(names, vec2(0.0, way));
    }
    let look = d.look();
    let away = look.find(node.raw()).is_none_or(|node| !look.part(node, look.window).is_positive());
    d.press("Enter");
    if part == Part::Page {
        // a number of the Export page keeps the keyboard, and the wheel steps the one that has it: on the way back it turns over this one
        d.harness.ctx.memory_mut(|memory| memory.focused().into_iter().for_each(|id| memory.surrender_focus(id)));
    } else {
        d.frames(4);
        if d.harness.ctx.text_edit_focused() {
            return Err(format!("a field still has the keyboard once {wanted} is entered{}", if away { " out of view" } else { "" }));
        }
    }
    to_the_top(d, &scope);
    let (.., number) = shown(d, field)?;
    let after = number.and_then(|number| number.value).ok_or("it has no value any more")?;
    // a field may round what it gets, never back to what it was
    if (after - wanted).abs() < (after - before).abs() { Ok(away) } else { Err(format!("{wanted} was typed for {before}, and it shows {after}")) }
}

/// A part of the window whose controls are looked at.
#[derive(Clone, Copy, PartialEq)]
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
            Self::Header => {
                // the bar that holds all of them
                let own = |node: &NodeKey| look.key(*node).starts_with("header.") || look.kind(*node) == Some(Kind::MenuBar);
                let around: Vec<BTreeSet<u64>> = look.nodes().iter().copied().filter(own).map(|node| look.holders(node).map(NodeKey::raw).collect()).collect();
                look.holders(look.keyed("header.home")?).find(|holder| around.iter().all(|around| around.contains(&holder.raw())))
            }
            Self::Page => look.tree.root_key(),
        }
    }

    /// The keys of the tabs in the panel, or an empty one for a panel without.
    fn tabs(self, look: &Look) -> Vec<String> {
        let nodes = self.root(look).map(|root| look.under(root)).unwrap_or_default();
        let inner = nodes.into_iter().filter(|node| look.kind(*node) == Some(Kind::Tab) && !look.key(*node).starts_with("panel."));
        let tabs: Vec<NodeKey> = inner.collect();
        if let Some(tab) = tabs.iter().find(|tab| look.key(**tab).is_empty()) {
            panic!("{} has no key to click it by", look.describe(*tab));
        }
        if tabs.is_empty() { vec![String::new()] } else { tabs.into_iter().map(|tab| look.key(tab).to_owned()).collect() }
    }

    /// Whether `node` is one of its controls that must be in reach.
    fn wants(self, look: &Look, node: NodeKey) -> bool {
        let control = look.kind(node).is_some_and(is_control);
        match self {
            Self::Panel(PanelKind::Timeline) => control && !at_a_time(look, node),
            Self::Panel(_) | Self::Page => control,
            Self::Header => (control && look.key(node).starts_with("header.")) || look.kind(node).is_some_and(is_menu_item),
        }
    }

    /// The controls that show or come into view, the faults of the others, and its lists. `page` gets each page of it.
    fn reach(self, d: &mut Laptop, page: &mut Page<'_>) -> Reach {
        let scope = Scope { root: &|look| self.root(look), wanted: &|look, node| self.wants(look, node) };
        look_through_pages(d, &scope, page).unwrap_or_else(|why| Reach { faults: vec![why], ..Reach::default() })
    }

    /// What it has in the big window that `d` is now, to look for in a small one; what is out of reach even there goes to
    /// `faults`.
    fn in_a_big_window(self, d: &mut Laptop, name: &str, faults: &mut Vec<String>) -> Reach {
        let big = self.reach(d, &mut |_, _, _, _| ());
        faults.extend(big.faults.iter().map(|fault| format!("{name} at {ROOMY}: {fault}")));
        big
    }

    /// Its faults as the window is now; `big` is what it has in a big window.
    fn check(self, d: &mut Laptop, big: &Reach) -> Vec<String> {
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
            if !look.says_something(root, at) {
                faults.push("nothing in it shows".to_owned());
            }
        }
        let mut texts = BTreeSet::new();
        let small = self.reach(d, &mut |d, look, root, frame| {
            if !matches!(self, Self::Header) {
                let written = written(&d.harness, frame);
                texts.extend(crossed_texts(&written));
                texts.extend(look.cut_values(root, frame, &written));
            }
        });
        faults.extend(texts);
        if !matches!(self, Self::Header) {
            faults.extend(small.lists.values().filter_map(List::short_in_a_panel));
        }
        faults.extend(self.gone(d, big, &small));
        faults.extend(small.faults);
        faults
    }

    /// The controls and lists of `big` that are not there now, the controls not in a menu of this part either. A control that
    /// is there and out of reach is told already.
    fn gone(self, d: &mut Laptop, big: &Reach, small: &Reach) -> Vec<String> {
        let empty = big.lists.iter().filter(|(name, list)| list.all() > 0 && small.lists.get(*name).is_none_or(|list| list.all() == 0));
        let mut gone: Vec<String> = empty.map(|(name, list)| format!("the list [{name}] shows none of its {} rows", list.all())).collect();
        let look = d.look();
        let controls = self.root(&look).map(|root| look.under(root)).unwrap_or_default().into_iter().filter(|node| self.wants(&look, *node));
        let there = look.labels(controls);
        let missing: Vec<_> = big.seen.iter().filter(|(label, _)| !small.seen.contains_key(*label) && !there.contains_key(*label)).collect();
        if !missing.is_empty() {
            let rows = self.menu_rows(d);
            let nowhere = missing.into_iter().filter(|(_, name)| name.is_empty() || !rows.contains(*name));
            gone.extend(nowhere.map(|(label, name)| format!("“{name}” [{label}] is there in a big window only")));
        }
        gone
    }

    /// The names in the menus that open from this part: a short bar keeps the buttons it has no room for in one.
    fn menu_rows(self, d: &mut Laptop) -> BTreeSet<String> {
        let look = d.look();
        let Some(root) = self.root(&look) else { return BTreeSet::new() };
        // the menu bar has the titles it has no room for in one more at its end, and a bar of buttons its last ones
        let rest = |node: NodeKey| match look.kind(node) {
            Some(Kind::Button) => look.name(node) == "More",
            kind => kind.is_some_and(is_menu_item) && matches!(look.name(node), "…" | "Menu"),
        };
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

/// Whether the Timeline draws `node` at its time.
fn at_a_time(look: &Look, node: NodeKey) -> bool {
    let top = RULER.iter().filter_map(|key| look.keyed(key)).map(|strip| look.full(strip).min.y).fold(f32::INFINITY, f32::min);
    let lanes = look.keyed(LANES).map_or(f32::INFINITY, |lanes| look.full(lanes).min.x);
    let at = look.full(node).center();
    at.x > lanes && at.y > top && !look.key(node).starts_with(ZOOM)
}
