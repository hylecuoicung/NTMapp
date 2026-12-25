//! What a user can see of the window, read from its access tree: where each control was laid out, the part of it that
//! shows once the views around it have cut it, and whether the wheel brings the rest into view.

use std::collections::{BTreeMap, HashMap, HashSet};

use craft::ui::runtime::access::Role;
use craft::ui::runtime::egui::access::{AccessTree, NodeKey, name};
use craft::ui::runtime::windows::WindowHost;
use egui::accesskit::Role as Kind;
use egui::{Pos2, Rangef, Rect, Vec2, pos2, vec2};
use egui_kittest::kittest::NodeT as _;

use super::Laptop;
use crate::support::AppHarness;

/// How far a control may stick out of its view and still count as shown: layouts round to whole pixels.
const ROUNDING: f32 = 1.5;
/// The part of a control's height that has to show: Effect Controls has fields of 24 points in rows of 20.
const MOST: f32 = 0.8;
/// A taller control than this (a text area, a picture) counts as shown once this much of its height is.
const TALL: f32 = 60.0;
/// The same for a switch of a track's header, which is as tall as its track.
const TRACK_SWITCH: f32 = 16.0;
/// The same for the width of a wide one, such as a search field across a whole panel, and for a list's row.
const WIDE: f32 = 320.0;
const ROW_WIDE: f32 = 40.0;
/// The least rows a list shows at once, when it has that many.
const LEAST_ROWS: usize = 3;
/// The least width of the words in a field that has no room for all of them: about seven letters.
const LEAST_WORDS: f32 = 44.0;
/// The buttons that may show only the start of their name. A caption on the Timeline is as wide as its time is long, and
/// the keys of the drawn keyboard are as narrow as the dialog leaves them; a bar shortens its buttons before it goes on
/// in a second row (craft-ui's rule), which the script's toolbar does in the narrowest panel.
const SHORTENED: [&str; 3] = ["timeline.caption.", "shortcuts.key.", "script.import"];
/// The most wheel turns spent on one control, and on one dialog or panel.
const TURNS_EACH: usize = 30;
const TURNS_ALL: usize = 220;
/// The most pages turned to find controls that are laid out only once they are near the view, and how many of them in a
/// row may show none.
const PAGES: usize = 14;
const IDLE_PAGES: usize = 2;
/// The most controls looked for in vain: a dialog or panel with this many is broken as a whole.
const LOST: usize = 12;
/// The buttons of a take beside the lines of a script. One is as tall as the lines it stands for, so it has no height
/// for a line that the view hides.
const TAKE: &str = "script.take.";
/// The controls of a track header. The Timeline lays out only the part of a header that is in view: one that is cut to
/// less than this has to be scrolled to, by a good part of a track.
const TRACK: &str = "timeline.track.";
const TRACK_CUT: f32 = 4.0;
const TRACK_TURN: f32 = 40.0;

/// What a user clicks, drags or types into.
pub fn is_control(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Button
            | Kind::DefaultButton
            | Kind::CheckBox
            | Kind::RadioButton
            | Kind::Switch
            | Kind::Slider
            | Kind::SpinButton
            | Kind::TextInput
            | Kind::MultilineTextInput
            | Kind::SearchInput
            | Kind::ComboBox
            | Kind::EditableComboBox
            | Kind::ColorWell
            | Kind::Link
            | Kind::Tab
    )
}

/// A row of a list, which its list may lay out only while it is near the view.
pub fn is_row(kind: Kind) -> bool {
    matches!(kind, Kind::ListItem | Kind::ListBoxOption | Kind::TreeItem | Kind::Row | Kind::Cell | Kind::GridCell)
}

/// A row that is a line of its list, not one cell of it.
fn is_line(kind: Kind) -> bool {
    is_row(kind) && !matches!(kind, Kind::Cell | Kind::GridCell)
}

/// What holds the rows of a list.
pub fn is_list(kind: Kind) -> bool {
    matches!(kind, Kind::List | Kind::ListBox | Kind::Tree | Kind::TreeGrid | Kind::Table | Kind::Grid | Kind::ListGrid)
}

/// A row of a menu.
pub fn is_menu_item(kind: Kind) -> bool {
    matches!(kind, Kind::MenuItem | Kind::MenuItemCheckBox | Kind::MenuItemRadio)
}

/// A text a user reads: a label, a message or a heading.
pub fn is_text(kind: Kind) -> bool {
    matches!(kind, Kind::Label | Kind::Paragraph | Kind::Heading | Kind::Status | Kind::Alert)
}

/// `rect` for a list of faults: whole points, from the left and top edge to the right and bottom one.
pub fn place(rect: Rect) -> String {
    format!("x {:.0}..{:.0}, y {:.0}..{:.0}", rect.min.x, rect.max.x, rect.min.y, rect.max.y)
}

/// The window as its last frame drew it.
pub struct Look {
    pub tree: AccessTree,
    pub window: Rect,
    /// The reported nodes in reading order.
    order: Vec<NodeKey>,
    parents: HashMap<u64, NodeKey>,
    /// Each node's bounds as assistive technology gets them: cut by the views it scrolls in.
    cut: HashMap<u64, Rect>,
}

impl Look {
    pub fn at(h: &AppHarness) -> Self {
        let tree = WindowHost::of(&h.ctx).access_tree_view(egui::ViewportId::ROOT).expect("the window has an access tree");
        let mut order = Vec::new();
        let mut parents = HashMap::new();
        let mut pending: Vec<NodeKey> = tree.root_key().into_iter().collect();
        while let Some(node) = pending.pop() {
            if tree.is_hidden(node) || tree.role_of(node).is_none() {
                continue;
            }
            order.push(node);
            for child in tree.children_of(node).into_iter().rev() {
                if parents.insert(child.raw(), node).is_none() {
                    pending.push(child);
                }
            }
        }
        let scale = f64::from(h.ctx.pixels_per_point());
        let point = |x: f64, y: f64| pos2((x / scale) as f32, (y / scale) as f32);
        let cut = h
            .root()
            .children_recursive()
            .filter_map(|node| {
                let node = node.accesskit_node();
                let bounds = node.bounding_box()?;
                Some((node.locate().0.0, Rect::from_min_max(point(bounds.x0, bounds.y0), point(bounds.x1, bounds.y1))))
            })
            .collect();
        Self { tree, window: h.ctx.content_rect(), order, parents, cut }
    }

    pub fn kind(&self, node: NodeKey) -> Option<Kind> {
        match self.tree.role_of(node) {
            Some(Role::Node(kind)) => Some(kind),
            _ => None,
        }
    }

    /// Every reported node, in reading order.
    pub fn nodes(&self) -> &[NodeKey] {
        &self.order
    }

    /// The node with number `raw`, while it is reported.
    pub fn find(&self, raw: u64) -> Option<NodeKey> {
        let node = NodeKey::from_raw(raw);
        (self.parents.contains_key(&raw) && !self.tree.is_hidden(node) && self.tree.role_of(node).is_some()).then_some(node)
    }

    /// The first node keyed `key`.
    pub fn keyed(&self, key: &str) -> Option<NodeKey> {
        self.order.iter().copied().find(|node| self.tree.key_of(*node) == Some(key))
    }

    /// The open dialogs and popovers, the one on top last.
    pub fn dialogs(&self) -> Vec<NodeKey> {
        self.order.iter().copied().filter(|node| matches!(self.kind(*node), Some(Kind::Dialog | Kind::AlertDialog))).collect()
    }

    /// The nodes under `root`, in reading order.
    pub fn under(&self, root: NodeKey) -> Vec<NodeKey> {
        let mut under = Vec::new();
        let mut pending: Vec<NodeKey> = self.tree.children_of(root).into_iter().rev().collect();
        while let Some(node) = pending.pop() {
            if self.tree.is_hidden(node) || self.tree.role_of(node).is_none() {
                continue;
            }
            under.push(node);
            pending.extend(self.tree.children_of(node).into_iter().rev());
        }
        under
    }

    /// The nodes that hold `node`, the nearest first.
    pub fn holders(&self, node: NodeKey) -> impl Iterator<Item = NodeKey> + '_ {
        std::iter::successors(self.parents.get(&node.raw()).copied(), |holder| self.parents.get(&holder.raw()).copied())
    }

    /// Whether `node` is a row of a list or lies in one.
    pub fn in_row(&self, node: NodeKey) -> bool {
        std::iter::once(node).chain(self.holders(node)).any(|holder| self.kind(holder).is_some_and(is_row))
    }

    pub fn key(&self, node: NodeKey) -> &str {
        self.tree.key_of(node).unwrap_or_default()
    }

    pub fn name(&self, node: NodeKey) -> &str {
        name(&self.tree, node).unwrap_or_default()
    }

    /// Where `node` was laid out, whether it shows or not.
    pub fn full(&self, node: NodeKey) -> Rect {
        self.tree.bounds_of(node).unwrap_or(Rect::NOTHING)
    }

    /// The part of `node` that shows in `frame`, a dialog's or panel's place: without an area when none does.
    pub fn part(&self, node: NodeKey, frame: Rect) -> Rect {
        let within = |rect: Rect, by: Rect| {
            let min = rect.min.clamp(by.min, by.max);
            Rect::from_min_max(min, rect.max.clamp(min, by.max.max(min)))
        };
        within(within(self.cut.get(&node.raw()).copied().unwrap_or_else(|| self.full(node)), frame), self.window)
    }

    /// Whether all of `node` shows in `frame`.
    pub fn whole(&self, node: NodeKey, frame: Rect) -> bool {
        let (full, part) = (self.full(node), self.part(node, frame));
        full.is_positive() && part.width() >= full.width() - ROUNDING && part.height() >= full.height() - ROUNDING
    }

    /// Whether `node` shows in `frame`: wholly, or as much of it as a big control needs.
    pub fn shows(&self, node: NodeKey, frame: Rect) -> bool {
        self.hidden_side(node, frame) == Vec2::ZERO
    }

    /// Whether `node` is a control of a track header of which next to nothing is in view.
    fn is_cut_header(&self, node: NodeKey) -> bool {
        self.full(node).height() < TRACK_CUT && self.key(node).starts_with(TRACK)
    }

    /// How far the wheel has to turn for the side of `node` that `frame` or a view in it cuts off.
    fn hidden_side(&self, node: NodeKey, frame: Rect) -> Vec2 {
        let (full, part) = (self.full(node), self.part(node, frame));
        if self.is_cut_header(node) {
            return vec2(0.0, if full.center().y > frame.center().y { -TRACK_TURN } else { TRACK_TURN });
        }
        // a list's row may be wider than its list, which cuts its text
        let wide = if self.kind(node).is_some_and(is_row) { ROW_WIDE } else { WIDE };
        let tall = if self.kind(node) == Some(Kind::Switch) && full.height() > 2.0 * TRACK_SWITCH { TRACK_SWITCH } else { TALL.min(full.height() * MOST) };
        let along = |full: Rangef, part: Rangef, enough: f32| {
            if part.span() >= (full.span() - ROUNDING).min(enough) {
                0.0
            } else if full.max > part.max + 0.5 {
                // the wheel moves the content: up, for what lies below
                part.max - full.max - 2.0
            } else {
                part.min - full.min + 2.0
            }
        };
        vec2(along(full.x_range(), part.x_range(), wide), along(full.y_range(), part.y_range(), tall))
    }

    /// `frame` without the tabs at the top of `root`: the wheel over those of a panel shows the panel beside it.
    fn body(&self, root: NodeKey, frame: Rect) -> Rect {
        let tabs = self.under(root).into_iter().find(|node| self.kind(*node) == Some(Kind::TabList)).map(|node| self.full(node));
        let top = tabs.filter(|tabs| tabs.min.y < frame.min.y + 12.0).map_or(frame.min.y, |tabs| tabs.max.y.min(frame.max.y));
        Rect::from_min_max(pos2(frame.min.x, top), frame.max)
    }

    /// Whether everything under `root` shows in `frame`, so there is nothing to scroll to.
    fn fits(&self, root: NodeKey, frame: Rect) -> bool {
        self.under(root).into_iter().all(|node| !self.full(node).is_positive() || self.whole(node, frame))
    }

    /// The lists under `root` that show too few of their rows at once to work with.
    pub fn short_lists(&self, root: NodeKey, frame: Rect) -> Vec<String> {
        let sizes: HashMap<u64, usize> = self.tree.update().nodes.iter().filter_map(|(id, node)| Some((id.0, node.size_of_set()?))).collect();
        // of each list: its rows, those of them that show, and the number it says it has
        let mut lists: BTreeMap<u64, (usize, usize, usize)> = BTreeMap::new();
        for row in self.under(root).into_iter().filter(|node| self.kind(*node).is_some_and(is_line)) {
            let Some(list) = self.holders(row).find(|holder| self.kind(*holder).is_some_and(is_list)) else { continue };
            let (rows, shown, said) = lists.entry(list.raw()).or_default();
            *rows += 1;
            // a row may be wider than its list
            *shown += usize::from(self.part(row, frame).height() >= self.full(row).height() - ROUNDING);
            *said = (*said).max(sizes.get(&row.raw()).copied().unwrap_or_default());
        }
        let short = lists.into_iter().filter(|(_, (rows, shown, said))| *shown < (*rows).max(*said).min(LEAST_ROWS));
        short
            .filter_map(|(list, (rows, shown, said))| Some(format!("{} shows {shown} of its {} rows", self.describe(self.find(list)?), rows.max(said))))
            .collect()
    }

    /// The fields under `root` that cut what they show, by the texts `written` in the window: a number, or words down to a
    /// few letters. And the buttons that shorten their words.
    pub fn cut_values(&self, root: NodeKey, frame: Rect, written: &[Written]) -> Vec<String> {
        let least = |field: NodeKey| match self.kind(field)? {
            Kind::SpinButton => Some(f32::INFINITY),
            Kind::TextInput | Kind::SearchInput | Kind::EditableComboBox => Some(LEAST_WORDS),
            _ => None,
        };
        let fields = self.under(root).into_iter().filter(|node| self.whole(*node, frame)).filter_map(|field| Some((field, least(field)?)));
        let values = fields.flat_map(|(field, least)| {
            let place = self.full(field);
            let cut = written.iter().filter(move |text| place.contains(text.shown.center()) && text.is_cut() && text.shown.width() < least);
            cut.map(move |text| format!("{} cuts its text “{}”", self.describe(field), brief(&text.text)))
        });
        values.chain(self.short_buttons(root, frame, written)).collect()
    }

    /// The buttons under `root` with an ellipsis for the rest of their name, which craft-ui draws for want of room. The name
    /// of a file in one may be longer than any button.
    fn short_buttons(&self, root: NodeKey, frame: Rect, written: &[Written]) -> Vec<String> {
        let own = |node: &NodeKey| {
            matches!(self.kind(*node), Some(Kind::Button | Kind::DefaultButton))
                && !self.name(*node).contains('.')
                && !SHORTENED.iter().any(|key| self.key(*node).starts_with(key))
        };
        let short = |button: NodeKey| {
            let (place, name) = (self.full(button), self.name(button));
            let mut texts = written.iter().filter(|text| place.contains(text.shown.center())).map(|text| text.text.as_str());
            let text = texts.find(|text| *text != name && text.strip_suffix('…').is_some_and(|start| name.starts_with(start)))?;
            Some(format!("{} says only “{text}”", self.describe(button)))
        };
        self.under(root).into_iter().filter(|node| own(node) && self.whole(*node, frame)).filter_map(short).collect()
    }

    /// The fields, boxes and drop-down lists that show under `root` with no word of their name written in `frame`.
    pub fn unnamed(&self, root: NodeKey, frame: Rect, written: &[Written]) -> Vec<String> {
        let all = written.iter().map(|text| text.text.to_lowercase()).collect::<Vec<_>>().join("\n");
        let asks =
            |kind: Kind| is_control(kind) && !matches!(kind, Kind::Button | Kind::DefaultButton | Kind::Slider | Kind::ColorWell | Kind::Link | Kind::Tab);
        let said = |name: &str| name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|word| word.chars().count() > 2 && all.contains(word));
        let fields = self.under(root).into_iter().filter(|node| self.kind(*node).is_some_and(asks) && self.whole(*node, frame));
        fields.filter(|field| !said(self.name(*field))).map(|field| format!("no caption for {}", self.describe(field))).collect()
    }

    /// `node` for a list of faults: its role, name, key and place.
    pub fn describe(&self, node: NodeKey) -> String {
        let kind = self.kind(node).map_or_else(String::new, |kind| format!("{kind:?} "));
        let name = self.name(node);
        let key = self.tree.key_of(node).map_or_else(String::new, |key| format!(" [{key}]"));
        format!("{kind}“{}”{key} at {}", brief(name), place(self.full(node)))
    }

    /// The text of every label and message under `root`, to tell whether a dialog answered a key with words.
    pub fn words(&self, root: NodeKey) -> Vec<String> {
        let texts = self.under(root).into_iter().filter(|node| self.kind(*node).is_some_and(is_text));
        texts.map(|node| format!("{}{}", self.name(node), self.tree.value_of(node).unwrap_or_default())).collect()
    }
}

/// The dialog, panel or page whose controls are looked at, and which of its controls.
pub struct Scope<'a> {
    pub root: &'a dyn Fn(&Look) -> Option<NodeKey>,
    pub wanted: &'a dyn Fn(&Look, NodeKey) -> bool,
}

impl Scope<'_> {
    /// The root and the place it shows in: the whole window for a root without bounds.
    fn frame(&self, look: &Look) -> Option<(NodeKey, Rect)> {
        let root = (self.root)(look)?;
        let full = look.full(root);
        Some((root, if full.is_positive() { look.part(root, look.window) } else { look.window }))
    }
}

/// What the wheel showed of a [`Scope`].
#[derive(Default)]
pub struct Reach {
    /// The controls a user cannot bring into view, each with its place and the part that shows.
    pub faults: Vec<String>,
    /// The names of the controls that showed, by their key or else by the name; not of those in the rows of a list.
    pub seen: BTreeMap<String, String>,
}

/// The way to a [`Reach`].
#[derive(Default)]
struct Search {
    seen: HashSet<u64>,
    lost: HashSet<u64>,
    /// The rows of the first look: a long list lays out others as it scrolls, all like these.
    rows: Option<HashSet<u64>>,
    reach: Reach,
}

impl Search {
    /// Notes the controls that show now; the first one that does not.
    fn look(&mut self, look: &Look, scope: &Scope<'_>, root: NodeKey, frame: Rect) -> Option<NodeKey> {
        let controls: Vec<NodeKey> = look.under(root).into_iter().filter(|node| (scope.wanted)(look, *node)).collect();
        let first = self.rows.is_none();
        let rows = self.rows.get_or_insert_with(|| controls.iter().filter(|node| look.in_row(**node)).map(|node| node.raw()).collect());
        let mut next = None;
        for node in controls {
            let id = node.raw();
            if self.seen.contains(&id) || self.lost.contains(&id) || (!first && look.in_row(node) && !rows.contains(&id)) {
                continue;
            }
            let full = look.full(node);
            if (full.width() < 1.0 || full.height() < 1.0) && !look.is_cut_header(node) {
                self.lost.insert(id);
                if !look.key(node).starts_with(TAKE) {
                    self.reach.faults.push(format!("{} has no size", look.describe(node)));
                }
            } else if look.shows(node, frame) {
                self.seen.insert(id);
                if !look.in_row(node) {
                    let (key, name) = (look.key(node), look.name(node).to_owned());
                    self.reach.seen.insert(if key.is_empty() { name.clone() } else { key.to_owned() }, name);
                }
            } else if next.is_none() {
                next = Some(node);
            }
        }
        next
    }
}

/// Looks for the controls of `scope`: page by page down from where it stands, then with a turn of the wheel to each one
/// that did not show on a page. `Err` when what is looked at is not there.
pub fn look_through(d: &mut Laptop, scope: &Scope<'_>) -> Result<Reach, String> {
    let mut search = Search::default();
    let (mut pages, mut idle, mut turned) = (0, 0, false);
    for _ in 0..TURNS_ALL {
        let look = d.look();
        let Some((root, frame)) = scope.frame(&look) else {
            if search.rows.is_none() {
                return Err("it is not on screen".to_owned());
            }
            let pointer = d.harness.ctx.input(|input| input.pointer.latest_pos());
            search.reach.faults.push(format!("it closed while the wheel turned over it, last at {pointer:?}"));
            return Ok(search.reach);
        };
        if search.lost.len() >= LOST {
            search.reach.faults.push("the rest was not looked at".to_owned());
            break;
        }
        let known = search.seen.len();
        let next = search.look(&look, scope, root, frame);
        // what lies further down, and what is laid out only near the view, comes with the next page
        let further = next.is_none_or(|node| {
            let by = look.hidden_side(node, frame);
            by.x == 0.0 && by.y < 0.0
        });
        if idle <= IDLE_PAGES {
            idle = if search.seen.len() > known { 0 } else { idle + 1 };
        }
        let more = pages < PAGES && idle <= IDLE_PAGES && !(next.is_none() && pages == 0 && look.fits(root, frame));
        if further && more && turn_page(d, root, frame, -1.0) {
            (pages, turned) = (pages + 1, true);
            continue;
        }
        let Some(node) = next else { break };
        turned = true;
        if !roll_to(d, scope, node.raw()) {
            let now = d.look();
            let part = scope.frame(&now).map_or(Rect::NOTHING, |(_, frame)| now.part(node, frame));
            search.lost.insert(node.raw());
            search.reach.faults.push(format!("{} is out of reach, only {} shows", now.describe(node), place(part)));
        }
    }
    // the next look at it starts from the top
    for _ in 0..if turned { PAGES } else { 0 } {
        let Some((root, frame)) = scope.frame(&d.look()) else { break };
        if !turn_page(d, root, frame, 1.0) {
            break;
        }
    }
    d.rest_pointer();
    Ok(search.reach)
}

/// Turns the wheel until the control `raw` shows, with the pointer beside the edge that cuts it, over the list or form
/// it scrolls in; then page by page from the top of `scope`. False when it comes into view nowhere.
pub fn roll_to(d: &mut Laptop, scope: &Scope<'_>, raw: u64) -> bool {
    for turn in 0..TURNS_EACH {
        let look = d.look();
        let Some((root, frame)) = scope.frame(&look) else { return false };
        // a list that scrolled may show the same row as another node
        let Some(node) = look.find(raw) else { return true };
        if look.shows(node, frame) {
            return true;
        }
        let full = look.full(node);
        let mut by = look.hidden_side(node, frame);
        // first a good part of a page, to show many controls at one turn; then what is still missing
        if turn == 0 && by.y < 0.0 {
            by.y -= (frame.height() * 0.4 - full.height()).max(0.0);
        }
        if !turn_wheel(d, raw, full, &beside(look.part(node, frame), look.body(root, frame), by), by) {
            break;
        }
    }
    // a form gives no true place for a control far from its view
    for way in [1.0, -1.0] {
        for _ in 0..PAGES {
            let look = d.look();
            let Some((root, frame)) = scope.frame(&look) else { return false };
            if look.find(raw).is_none_or(|node| look.shows(node, frame)) {
                return true;
            }
            if !turn_page(d, root, frame, way) {
                break;
            }
        }
    }
    false
}

/// Points of `body` to hold the pointer at while the wheel turns by `by`: just inside the edge that cuts `part`.
fn beside(part: Rect, body: Rect, by: Vec2) -> Vec<Pos2> {
    let inside = body.shrink(2.0);
    let columns = [part.center().x, inside.min.x + 4.0, inside.max.x - 14.0, inside.center().x];
    let rows: [f32; 4] = if by.y < 0.0 {
        [part.max.y - 4.0, part.max.y - 16.0, part.max.y - 34.0, inside.center().y]
    } else if by.y > 0.0 {
        [part.min.y + 4.0, part.min.y + 16.0, part.min.y + 34.0, inside.center().y]
    } else {
        [part.center().y, part.center().y - 16.0, part.center().y + 16.0, inside.center().y]
    };
    let mut points = Vec::new();
    for x in columns {
        points.extend(rows.map(|y| pos2(x, y).clamp(inside.min, inside.max.max(inside.min))));
    }
    points.dedup();
    points
}

/// Turns the wheel by `by` at the first of `points` where that moves the control `raw` from `full`; false at none.
fn turn_wheel(d: &mut Laptop, raw: u64, full: Rect, points: &[Pos2], by: Vec2) -> bool {
    for at in points {
        d.wheel(*at, by);
        let now = d.look();
        let Some(node) = now.find(raw) else { return true };
        let at = now.full(node);
        if (at.min - full.min).length() > 0.5 || (at.max - full.max).length() > 0.5 {
            return true;
        }
    }
    false
}

/// Turns the wheel over the middle of `frame` by most of its height: on for a `way` of -1, back for 1. Whether that moved
/// or added anything under `root`.
pub fn turn_page(d: &mut Laptop, root: NodeKey, frame: Rect, way: f32) -> bool {
    let places = |look: &Look| look.under(root).into_iter().map(|node| (node.raw(), look.full(node).min.round())).collect::<Vec<_>>();
    let before = places(&d.look());
    for x in [frame.center().x, frame.min.x + 8.0] {
        d.wheel(pos2(x, frame.center().y), vec2(0.0, way * frame.height() * 0.7));
        if places(&d.look()) != before {
            return true;
        }
    }
    false
}

/// A text as the last frame drew it.
pub struct Written {
    pub text: String,
    /// Where its letters lie, and the part of them its view lets through.
    letters: Rect,
    shown: Rect,
    shortened: bool,
}

impl Written {
    /// The middle of the part that shows.
    pub fn at(&self) -> Pos2 {
        self.shown.center()
    }

    /// Whether its view cuts it at a side, or it ends in an ellipsis for want of room.
    fn is_cut(&self) -> bool {
        self.shortened || self.shown.width() < self.letters.width() - ROUNDING
    }
}

/// The texts drawn in `frame`: those of a dialog, without the window behind it, which it covers.
pub fn written(h: &AppHarness, frame: Rect) -> Vec<Written> {
    let mut texts = Vec::new();
    for clipped in &h.output().shapes {
        read(&clipped.shape, clipped.clip_rect.intersect(frame), frame, &mut texts);
    }
    texts
}

fn read(shape: &egui::Shape, clip: Rect, frame: Rect, texts: &mut Vec<Written>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| read(shape, clip, frame, texts)),
        egui::Shape::Rect(rect) if rect.fill.is_opaque() && rect.rect.expand(4.0).contains_rect(frame) => texts.clear(),
        egui::Shape::Text(text) => {
            let letters = text.visual_bounding_rect();
            let shown = letters.intersect(clip);
            if shown.is_positive() && !text.galley.text().trim().is_empty() {
                texts.push(Written { text: text.galley.text().to_owned(), letters, shown, shortened: text.galley.elided });
            }
        }
        _ => {}
    }
}

/// The texts a view cuts at a side, or that end in an ellipsis for want of room.
pub fn cut_texts(texts: &[Written]) -> Vec<String> {
    texts.iter().filter(|text| text.is_cut()).map(|text| format!("the text “{}” is cut at {}", brief(&text.text), place(text.shown))).collect()
}

/// The texts that lie over one another.
pub fn crossed_texts(texts: &[Written]) -> Vec<String> {
    let mut crossed = Vec::new();
    for (at, one) in texts.iter().enumerate() {
        for other in &texts[at + 1..] {
            let both = one.shown.intersect(other.shown);
            // the same words twice are a text and its shadow
            if both.width() > 3.0 && both.height() > 3.0 && one.text != other.text {
                crossed.push(format!("the texts “{}” and “{}” lie over each other at {}", brief(&one.text), brief(&other.text), place(both)));
            }
        }
    }
    crossed
}

/// The first words of `text`, for a line in a list of faults.
pub fn brief(text: &str) -> String {
    let line = text.replace('\n', " ");
    if line.chars().count() > 60 { line.chars().take(59).chain(['…']).collect() } else { line }
}
