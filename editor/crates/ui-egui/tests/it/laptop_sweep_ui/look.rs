//! What a user can see of the window, read from its access tree: where each control was laid out, the part of it that
//! shows once the views around it have cut it, and whether the wheel brings the rest into view.

use std::collections::{BTreeMap, HashMap, HashSet};

use craft::ui::runtime::access::Role;
use craft::ui::runtime::egui::access::{AccessTree, Declared, NodeKey, name};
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
/// The least rows a list shows at once, when it has that many: in a dialog, and in a panel.
const LEAST_ROWS: usize = 3;
const LEAST_ROWS_OF_A_PANEL: usize = 2;
/// A list with rows as high as this shows pictures: one of them at once is enough.
const PICTURE: f32 = 70.0;
/// Of a list with more rows than this it is enough that each kind of control in its rows is met once.
const LONG: usize = 60;
/// The least width of the words in a field that has no room for all of them: about seven letters.
const LEAST_WORDS: f32 = 44.0;
/// The buttons that may show only the start of their name. What lies on the Timeline is as wide as its time is long, and
/// the keys of the drawn keyboard are as narrow as the dialog leaves them; a bar shortens its buttons before it goes on
/// in a second row (craft-ui's rule), which the script's toolbar does in the narrowest panel.
const SHORTENED: [&str; 4] = ["timeline.clip.", "timeline.caption.", "shortcuts.key.", "script.import"];
/// The most wheel turns spent on one control at a time, and how often it is tried again on another page.
const TURNS_EACH: usize = 30;
const TRIES: usize = 3;
/// The most pages turned to find controls that are laid out only once they are near the view, and how many of them in a
/// row may show none: of a longer list only the start and the end are looked at.
const PAGES: usize = 40;
const IDLE_PAGES: usize = 3;
/// How much of a view a page turns, so that what the end of one page cuts is whole on the next; and the least of it.
const PAGE: f32 = 0.7;
const LEAST_PAGE: f32 = 20.0;
/// A turn of the wheel to the top or the end of anything.
const FAR: f32 = 100_000.0;
/// The most controls looked for in vain: a dialog or panel with this many is broken as a whole.
const LOST: usize = 12;
/// The buttons of a take beside the lines of a script. One is as tall as the lines it stands for, so it has no height
/// for a line that the view hides.
const TAKE: &str = "script.take.";
/// The rows of the tracks. The Timeline lays out only the part of a track's header that is in view: one that is cut to
/// less than this has to be scrolled to, by a good part of a track.
const TRACKS: [&str; 2] = ["timeline.track.", "timeline.captionTrack."];
const TRACK_CUT: f32 = 4.0;
const TRACK_TURN: f32 = 40.0;
/// What the key of a sound track's row has before its number.
const SOUND_TRACK: &str = "timeline.track.A";
/// The lists whose rows lie at their time or are as high as the user makes them: not each of them has to show some.
const MARKERS: &str = "timeline.markers";
const TIMELINE: &str = "timeline.";
/// The script, which lays out only the lines in view and does not say that it scrolls.
const SCRIPT: &str = "script";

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

/// A list as it is laid out.
#[derive(Clone, Default)]
pub struct List {
    /// What a fault calls it.
    what: String,
    /// Its rows, those of them that show, and the number it says it has.
    rows: usize,
    shown: usize,
    said: usize,
    /// The height of its highest row.
    highest: f32,
}

impl List {
    pub fn all(&self) -> usize {
        self.rows.max(self.said)
    }

    /// The fault of a list in a panel that shows too few of its rows at once to work with.
    pub fn short_in_a_panel(&self) -> Option<String> {
        self.short(LEAST_ROWS_OF_A_PANEL)
    }

    fn short(&self, least: usize) -> Option<String> {
        let least = if self.highest > PICTURE { 1 } else { least };
        (self.shown < self.all().min(least)).then(|| format!("{} shows {} of its {} rows", self.what, self.shown, self.all()))
    }

    /// Takes what another page showed of it: a list below the view shows none of its rows at first.
    fn add(&mut self, page: Self) {
        if page.shown > self.shown || self.what.is_empty() {
            self.what = page.what;
        }
        self.rows = self.rows.max(page.rows);
        self.shown = self.shown.max(page.shown);
        self.said = self.said.max(page.said);
        self.highest = self.highest.max(page.highest);
    }
}

/// Puts `name` under `label`, or with a number under it when that is taken.
fn add(labels: &mut BTreeMap<String, String>, label: String, name: String) {
    let mut taken = 1;
    let mut free = label.clone();
    while labels.contains_key(&free) {
        taken += 1;
        free = format!("{label} ({taken})");
    }
    labels.insert(free, name);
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

    /// Whether the field `node` shows its value and takes no other.
    pub fn is_read_only(&self, node: NodeKey) -> bool {
        self.tree.update().nodes.iter().any(|(id, of)| id.0 == node.raw() && of.is_read_only())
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
        !self.is_flat(node) && self.hidden_side(node, frame) == Vec2::ZERO
    }

    /// Whether `node` was laid out without a size.
    fn is_flat(&self, node: NodeKey) -> bool {
        let full = self.full(node);
        (full.width() < 1.0 || full.height() < 1.0) && !self.is_cut_header(node)
    }

    /// Whether `node` is a control of a track header of which next to nothing is in view.
    fn is_cut_header(&self, node: NodeKey) -> bool {
        self.full(node).height() < TRACK_CUT && self.is_of_a_track(node)
    }

    /// Whether `node` is the header of a track or a part of it.
    fn is_of_a_track(&self, node: NodeKey) -> bool {
        let is_track = |node: NodeKey| TRACKS.iter().any(|start| self.key(node).starts_with(start));
        std::iter::once(node).chain(self.holders(node)).any(is_track)
    }

    /// Whether `node` is what a double click in the header of a sound track folds the track with. Known and left as it is:
    /// headers of the width they start with have no room for it beside the buttons of a sound track, so a folded one opens
    /// with its edge or with Expand All Tracks.
    fn gave_way(&self, node: NodeKey) -> bool {
        let of_sound = |holder: NodeKey| self.key(holder).strip_prefix(SOUND_TRACK).is_some_and(|number| number.parse::<u32>().is_ok());
        self.kind(node) == Some(Kind::Button) && self.key(node).is_empty() && self.full(node).width() < 1.0 && self.holders(node).any(of_sound)
    }

    /// How far the wheel has to turn for the side of `node` that `frame` or a view in it cuts off.
    fn hidden_side(&self, node: NodeKey, frame: Rect) -> Vec2 {
        let (full, part) = (self.full(node), self.part(node, frame));
        if self.is_cut_header(node) {
            // the video and the audio tracks scroll in a list each
            let view = self.list_of(node).map_or(frame, |list| self.part(list, frame));
            return vec2(0.0, if full.center().y > view.center().y { -TRACK_TURN } else { TRACK_TURN });
        }
        let unseen = self.unseen_side(node, frame);
        if unseen != Vec2::ZERO {
            return unseen;
        }
        let view = self.view_of(node, frame);
        // a list's row may be wider than its list, which cuts its text
        let wide = if self.kind(node).is_some_and(is_row) { ROW_WIDE } else { WIDE };
        let tall = if self.kind(node) == Some(Kind::Switch) && full.height() > 2.0 * TRACK_SWITCH { TRACK_SWITCH } else { TALL.min(full.height() * MOST) };
        let along = |full: Rangef, part: Rangef, view: Rangef, enough: f32| {
            if part.span() >= (full.span() - ROUNDING).min(enough) {
                return 0.0;
            }
            let (before, after) = (part.min - full.min, full.max - part.max);
            // a row lower than its field cuts that too: the side is where the view ends, or else where more is cut
            let (above, below) = (full.min < view.min - 0.5, full.max > view.max + 0.5);
            let on = if above == below { after >= before } else { below };
            // the wheel moves the content: up, for what lies below
            if on { -after - 2.0 } else { before + 2.0 }
        };
        vec2(along(full.x_range(), part.x_range(), view.x_range(), wide), along(full.y_range(), part.y_range(), view.y_range(), tall))
    }

    /// How far the wheel has to turn for a control in a row of which nothing shows: the library leaves it no place but its
    /// middle then, so what the row lies in tells the side. Zero for any other control.
    fn unseen_side(&self, node: NodeKey, frame: Rect) -> Vec2 {
        let (full, part) = (self.full(node), self.part(node, frame));
        if !full.is_positive() || part.size().length() > 0.5 || (part.center() - full.center()).length() > 0.5 {
            return Vec2::ZERO;
        }
        let view = self.view_of(node, frame);
        let toward = |full: Rangef, view: Rangef| {
            if view.min <= full.min && full.max <= view.max {
                0.0
            } else if full.center() > view.center() {
                -full.span() - 2.0
            } else {
                full.span() + 2.0
            }
        };
        vec2(toward(full.x_range(), view.x_range()), toward(full.y_range(), view.y_range()))
    }

    /// The part of `frame` that `node` scrolls in: what shows of the nearest thing around it that is taller and wider.
    fn view_of(&self, node: NodeKey, frame: Rect) -> Rect {
        let full = self.full(node);
        let around = self.holders(node).filter(|holder| self.full(*holder).height() > full.height() && self.full(*holder).width() > full.width());
        around.map(|holder| self.part(holder, frame)).find(|shown| shown.is_positive()).unwrap_or(frame)
    }

    /// `frame` without the tabs at the top of `root`: the wheel over those of a panel shows the panel beside it.
    fn body(&self, root: NodeKey, frame: Rect) -> Rect {
        let tabs = self.under(root).into_iter().find(|node| self.kind(*node) == Some(Kind::TabList)).map(|node| self.full(node));
        let top = tabs.filter(|tabs| tabs.min.y < frame.min.y + 12.0).map_or(frame.min.y, |tabs| tabs.max.y.min(frame.max.y));
        Rect::from_min_max(pos2(frame.min.x, top), frame.max)
    }

    /// Whether the panel `root` shows anything in `frame` beside its tabs and its menu, which each panel has: a control, or
    /// something with a name or a value.
    pub fn says_something(&self, root: NodeKey, frame: Rect) -> bool {
        let body = self.body(root, frame);
        let own = |node: NodeKey| !self.key(node).starts_with("panel.") && self.part(node, body).is_positive();
        let says = |node: NodeKey| {
            let value = self.tree.value_of(node).is_some_and(|value| !value.is_empty());
            value || !self.name(node).is_empty() || self.kind(node).is_some_and(is_control)
        };
        self.under(root).into_iter().any(|node| own(node) && says(node))
    }

    /// Whether everything under `root` shows in `frame`, so there is nothing to scroll to.
    fn fits(&self, root: NodeKey, frame: Rect) -> bool {
        // a list lays out only the rows near its view, and the script only the lines in it
        self.lists(root, frame).values().all(|list| list.said <= list.rows)
            && self.under(root).into_iter().all(|node| self.key(node) != SCRIPT && (!self.full(node).is_positive() || self.whole(node, frame)))
    }

    /// What scrolls up and down under `root`, with the part of it that shows in `frame`.
    fn scrollers(&self, root: NodeKey, frame: Rect) -> Vec<(NodeKey, Rect)> {
        let scrolls =
            |node: &NodeKey| self.kind(*node).is_some_and(is_list) || self.key(*node) == SCRIPT || self.tree.declares_key(*node, Declared::ScrollDown);
        self.in_view(root, frame, scrolls)
    }

    /// The part of `scope` that shows of the view `node` scrolls up and down in, the innermost of them; all that shows of
    /// `scope` when there is none.
    pub fn scroller_of(&self, node: NodeKey, scope: &Scope<'_>) -> Option<Rect> {
        let (root, frame) = scope.frame(self)?;
        let views = self.scrollers(root, frame);
        let own = self.holders(node).find_map(|holder| views.iter().find(|(view, _)| view.raw() == holder.raw()));
        Some(own.map_or(frame, |(_, shown)| *shown))
    }

    /// What scrolls to the side under `root`, but for the Timeline, which goes along its time: on for a `way` of -1, back
    /// for 1.
    fn wide_ones(&self, root: NodeKey, frame: Rect, way: f32) -> Vec<(NodeKey, Rect)> {
        let action = if way < 0.0 { Declared::ScrollRight } else { Declared::ScrollLeft };
        self.in_view(root, frame, |node| self.tree.declares_key(*node, action) && !self.key(*node).starts_with(TIMELINE))
    }

    /// The nodes `wanted` under `root` that show in `frame`, with the part that does.
    fn in_view(&self, root: NodeKey, frame: Rect, wanted: impl Fn(&NodeKey) -> bool) -> Vec<(NodeKey, Rect)> {
        self.under(root).into_iter().filter(wanted).map(|node| (node, self.part(node, frame))).filter(|(_, part)| part.is_positive()).collect()
    }

    /// The lists under `root`, by their nodes' numbers.
    fn lists(&self, root: NodeKey, frame: Rect) -> BTreeMap<u64, List> {
        let sizes: HashMap<u64, usize> = self.tree.update().nodes.iter().filter_map(|(id, node)| Some((id.0, node.size_of_set()?))).collect();
        let mut lists: BTreeMap<u64, List> = BTreeMap::new();
        for node in self.under(root) {
            let kind = self.kind(node);
            if kind.is_some_and(is_list) {
                lists.entry(node.raw()).or_default().said = self.tree.grid_of(node).row_count.unwrap_or_default();
            }
            if !kind.is_some_and(is_line) {
                continue;
            }
            let Some(holder) = self.list_of(node) else { continue };
            let list = lists.entry(holder.raw()).or_default();
            list.rows += 1;
            // a row may be wider than its list
            let height = self.full(node).height();
            list.shown += usize::from(self.part(node, frame).height() >= height - ROUNDING);
            list.highest = list.highest.max(height);
            list.said = list.said.max(sizes.get(&node.raw()).copied().unwrap_or_default());
        }
        for (raw, list) in &mut lists {
            list.what = self.find(*raw).map(|node| self.describe(node)).unwrap_or_default();
        }
        lists
    }

    /// The list that `node` is in.
    fn list_of(&self, node: NodeKey) -> Option<NodeKey> {
        self.holders(node).find(|holder| self.kind(*holder).is_some_and(is_list))
    }

    /// Whether the rows of `list` stand where the user wants them: the tracks of the Timeline and its markers.
    fn is_free(&self, list: NodeKey) -> bool {
        self.key(list) == MARKERS || self.under(list).into_iter().any(|node| self.is_of_a_track(node))
    }

    /// The lists under `root`, a dialog, that show too few of their rows at once to work with.
    pub fn short_lists(&self, root: NodeKey, frame: Rect) -> Vec<String> {
        self.lists(root, frame).values().filter_map(|list| list.short(LEAST_ROWS)).collect()
    }

    /// What tells the control `node` of a row from the others in its list: its key or name, so of what each row has the first
    /// one counts. In a long list with a control for every command it is the place in the row.
    fn of_its_row(&self, node: NodeKey, lists: &BTreeMap<u64, List>) -> String {
        let kind = self.kind(node);
        if kind.is_some_and(is_row) {
            return format!("{kind:?}");
        }
        let long = |list: NodeKey| lists.get(&list.raw()).is_some_and(|list| list.all() > LONG);
        let line = self.holders(node).find(|holder| self.kind(*holder).is_some_and(is_line)).filter(|line| self.list_of(*line).is_some_and(long));
        let place = line.and_then(|line| self.under(line).into_iter().position(|other| other == node));
        place.map_or_else(|| self.identity(node), |place| format!("{kind:?} {place}"))
    }

    /// What `node` is whatever its number: a list may lay out a row again as other nodes.
    fn identity(&self, node: NodeKey) -> String {
        format!("{:?} {} {}", self.kind(node), self.key(node), self.name(node))
    }

    /// What a control is called when windows of two sizes are compared: its key, or else its name.
    fn label(&self, node: NodeKey) -> String {
        let label = if self.key(node).is_empty() { self.name(node) } else { self.key(node) };
        if label.is_empty() { self.kind(node).map_or_else(String::new, |kind| format!("a {kind:?} without a name")) } else { label.to_owned() }
    }

    /// The controls among `nodes` by what they are called, with their names. Of those called the same each has a number.
    pub fn labels(&self, nodes: impl IntoIterator<Item = NodeKey>) -> BTreeMap<String, String> {
        let mut labels = BTreeMap::new();
        for node in nodes {
            add(&mut labels, self.label(node), self.name(node).to_owned());
        }
        labels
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

    /// Where everything under `root` lies, to tell whether the wheel moved any of it.
    fn places(&self, root: NodeKey) -> Vec<(u64, Pos2)> {
        self.under(root).into_iter().map(|node| (node.raw(), self.full(node).min.round())).collect()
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

/// What gets every page of a [`Scope`] the wheel turns to: its root, and the part of it that shows.
pub type Page<'a> = dyn FnMut(&Laptop, &Look, NodeKey, Rect) + 'a;

/// What the wheel showed of a [`Scope`].
#[derive(Default)]
pub struct Reach {
    /// The controls a user cannot bring into view, each with its place and the part that shows.
    pub faults: Vec<String>,
    /// The names of the controls that showed, by what [`Look::labels`] calls them; not of those in the rows of a list.
    pub seen: BTreeMap<String, String>,
    /// The lists by their key or name, with the most rows that showed at once; not those with rows where the user wants them.
    pub lists: BTreeMap<String, List>,
}

/// The way to a [`Reach`].
#[derive(Default)]
struct Search {
    /// The controls met so far, in the order they came into the tree.
    met: Vec<u64>,
    /// What each of them is and the part of it that showed last, for a fault.
    was: HashMap<u64, (String, Rect)>,
    seen: HashSet<u64>,
    lost: HashSet<u64>,
    /// The controls in rows by [`Look::of_its_row`]: a long list has the same ones in every row.
    in_rows: HashSet<String>,
    /// The [`Look::identity`] of those that were met, and of all that showed.
    identities: HashMap<u64, String>,
    shown: HashSet<String>,
    /// The keys the nodes had, and the controls that took the node of another one.
    keys: HashMap<u64, String>,
    swapped: Vec<String>,
    reach: Reach,
}

impl Search {
    /// Notes the controls of `scope` that show now, and shows it to `page`. How many of them were not there before; `None`
    /// when it is gone.
    fn look(&mut self, d: &mut Laptop, scope: &Scope<'_>, page: &mut Page<'_>) -> Option<usize> {
        let look = d.look();
        let (root, frame) = scope.frame(&look)?;
        page(d, &look, root, frame);
        let lists = look.lists(root, frame);
        for (raw, list) in &lists {
            if let Some(node) = look.find(*raw).filter(|node| !look.is_free(*node)) {
                self.reach.lists.entry(look.label(node)).or_default().add(list.clone());
            }
        }
        let known = self.met.len();
        for node in look.under(root).into_iter().filter(|node| (scope.wanted)(&look, *node) && !look.gave_way(*node)) {
            let id = node.raw();
            self.note_key(&look, node);
            let in_row = look.in_row(node);
            if in_row && look.shows(node, frame) {
                self.shown.insert(look.identity(node));
            }
            if !self.was.contains_key(&id) {
                if in_row {
                    // of a long list the first rows are enough, and of what each row has the first one
                    if !self.in_rows.insert(look.of_its_row(node, &lists)) && known > 0 {
                        continue;
                    }
                    self.identities.insert(id, look.identity(node));
                }
                self.met.push(id);
            } else if self.seen.contains(&id) || self.lost.contains(&id) {
                continue;
            }
            self.was.insert(id, (look.describe(node), look.part(node, frame)));
            if look.is_flat(node) {
                if !look.key(node).starts_with(TAKE) {
                    self.lost.insert(id);
                    self.reach.faults.push(format!("{} has no size", look.describe(node)));
                }
            } else if look.shows(node, frame) {
                self.seen.insert(id);
                if !in_row {
                    add(&mut self.reach.seen, look.label(node), look.name(node).to_owned());
                }
            }
        }
        Some(self.met.len() - known)
    }

    /// Notes the key of `node`. A node that takes another key was given to another control: its number goes by its place in
    /// the view, and the keyboard and what is half typed go with the number.
    fn note_key(&mut self, look: &Look, node: NodeKey) {
        let key = look.key(node);
        if key.is_empty() {
            return;
        }
        let before = self.keys.insert(node.raw(), key.to_owned());
        if let Some(before) = before.filter(|before| before != key) {
            self.swapped.push(format!("{} got the place of [{before}]", look.describe(node)));
        }
    }

    /// The controls that were met, did not show and were not given up.
    fn left(&self) -> impl Iterator<Item = u64> + '_ {
        let showed = |id: &u64| self.seen.contains(id) || self.identities.get(id).is_some_and(|identity| self.shown.contains(identity));
        self.met.iter().copied().filter(move |id| !showed(id) && !self.lost.contains(id))
    }

    /// Goes down everything that scrolls in `scope`. `None` when it goes away.
    fn pages(&mut self, d: &mut Laptop, scope: &Scope<'_>, page: &mut Page<'_>) -> Option<()> {
        self.down(d, scope, None, page)?;
        // then what scrolls beside the middle, such as the sound tracks under the video tracks
        let mut gone_down = HashSet::new();
        loop {
            let look = d.look();
            let (root, frame) = scope.frame(&look)?;
            let beside = |(node, part): &(NodeKey, Rect)| !part.contains(frame.center()) && !gone_down.contains(&node.raw());
            let Some((next, _)) = look.scrollers(root, frame).into_iter().find(beside) else { break };
            gone_down.insert(next.raw());
            self.down(d, scope, Some(next.raw()), page)?;
        }
        // and what scrolls to the side, such as the tracks of the mixer
        let mut gone_across = HashSet::new();
        loop {
            let look = d.look();
            let (root, frame) = scope.frame(&look)?;
            let Some((next, _)) = look.wide_ones(root, frame, -1.0).into_iter().find(|(node, _)| gone_across.insert(node.raw())) else { return Some(()) };
            for _ in 0..PAGES {
                if !turn_across(d, scope, next.raw(), -PAGE)? {
                    break;
                }
                self.look(d, scope, page)?;
            }
            turn_across(d, scope, next.raw(), FAR)?;
        }
    }

    /// Goes down page by page with the pointer over the middle of `over`, or else of `scope`; from the end of a long one up
    /// again, as long as that shows something new.
    fn down(&mut self, d: &mut Laptop, scope: &Scope<'_>, over: Option<u64>, page: &mut Page<'_>) -> Option<()> {
        let turn = |d: &mut Laptop, turn: fn(&mut Laptop, NodeKey, Rect, f32) -> bool, way: f32| {
            let look = d.look();
            let (root, frame) = scope.frame(&look)?;
            let place = over.map_or(Some(frame), |over| Some(look.part(look.find(over)?, frame)).filter(|part| part.is_positive()));
            Some(place.is_some_and(|place| turn(d, root, place, way)))
        };
        let (mut pages, mut idle) = (0, 0);
        while pages < PAGES && idle < IDLE_PAGES && turn(d, turn_page, -1.0)? {
            pages += 1;
            idle = if self.look(d, scope, page)? > 0 { 0 } else { idle + 1 };
        }
        if pages == PAGES || idle == IDLE_PAGES {
            let mut moved = turn(d, turn_far, -1.0)?;
            for _ in 0..PAGES {
                if !moved || self.look(d, scope, page)? == 0 {
                    break;
                }
                moved = turn(d, turn_page, 1.0)?;
            }
        }
        Some(())
    }

    /// Turns the wheel to each control that did not show on a page. `None` when `scope` goes away.
    fn hunt(&mut self, d: &mut Laptop, scope: &Scope<'_>) -> Option<()> {
        loop {
            let next = self.left().next();
            let Some(id) = next else { return Some(()) };
            let (what, part) = self.was.get(&id).cloned()?;
            if self.lost.len() >= LOST {
                self.reach.faults.push(format!("{} more were not looked for, the first of them: {what}", self.left().count()));
                return Some(());
            }
            let shows = roll_to(d, scope, id);
            self.look(d, scope, &mut |_, _, _, _| ())?;
            if shows {
                self.seen.insert(id);
            } else if self.left().any(|left| left == id) {
                self.lost.insert(id);
                self.reach.faults.push(format!("{what} is out of reach, only {} shows", place(part)));
            }
        }
    }
}

/// Looks for the controls of `scope`: page by page down from where it stands, then with a turn of the wheel to each one
/// that did not show on a page. `Err` when what is looked at is not there.
pub fn look_through(d: &mut Laptop, scope: &Scope<'_>) -> Result<Reach, String> {
    look_through_pages(d, scope, &mut |_, _, _, _| ())
}

/// The same with `page` for each page, what shows at first among them.
pub fn look_through_pages(d: &mut Laptop, scope: &Scope<'_>, page: &mut Page<'_>) -> Result<Reach, String> {
    let mut search = Search::default();
    if search.look(d, scope, page).is_none() {
        return Err("it is not on screen".to_owned());
    }
    let look = d.look();
    let fits = scope.frame(&look).is_some_and(|(root, frame)| look.fits(root, frame));
    if !fits || search.left().next().is_some() {
        if search.pages(d, scope, page).and_then(|()| search.hunt(d, scope)).is_none() {
            let pointer = d.harness.ctx.input(|input| input.pointer.latest_pos());
            search.reach.faults.push(format!("it closed while the wheel turned over it, last at {pointer:?}"));
            return Ok(search.reach);
        }
        to_the_top(d, scope);
    }
    if let Some(first) = search.swapped.first() {
        let all = search.swapped.len();
        search.reach.faults.push(format!("the keyboard goes from one control to another as it scrolls, {all} times, the first: {first}"));
    }
    d.rest_pointer();
    Ok(search.reach)
}

/// A control to go back to: its node's number, its key and what a fault calls it.
#[derive(Clone)]
pub struct Control {
    pub raw: u64,
    pub key: String,
    pub what: String,
}

/// Every control that `scope` lays out on some page.
pub fn controls(d: &mut Laptop, scope: &Scope<'_>) -> Vec<Control> {
    let mut search = Search::default();
    let nothing: &mut Page<'_> = &mut |_, _, _, _| ();
    if search.look(d, scope, nothing).is_some() && search.pages(d, scope, nothing).is_some() {
        to_the_top(d, scope);
    }
    let Search { met, mut was, mut keys, .. } = search;
    met.into_iter().filter_map(|raw| Some(Control { raw, key: keys.remove(&raw).unwrap_or_default(), what: was.remove(&raw)?.0 })).collect()
}

/// Turns the wheel until `control` shows, as another node too when its panel was laid out anew. Its number then.
pub fn roll_to_control(d: &mut Laptop, scope: &Scope<'_>, control: &Control) -> Option<u64> {
    if roll_to(d, scope, control.raw) {
        return Some(control.raw);
    }
    if control.key.is_empty() {
        return None;
    }
    to_the_top(d, scope);
    for _ in 0..PAGES {
        let look = d.look();
        let (root, frame) = scope.frame(&look)?;
        if let Some(node) = look.keyed(&control.key).map(NodeKey::raw).filter(|raw| *raw != control.raw) {
            return roll_to(d, scope, node).then_some(node);
        }
        if !turn_page(d, root, frame, -1.0) {
            break;
        }
    }
    None
}

/// Turns everything in `scope` that scrolls to its top, where the next look at it starts, and back from the side.
pub fn to_the_top(d: &mut Laptop, scope: &Scope<'_>) {
    let mut back = HashSet::new();
    for _ in 0..PAGES {
        let look = d.look();
        let wide = scope.frame(&look).map(|(root, frame)| look.wide_ones(root, frame, 1.0)).unwrap_or_default();
        let Some((next, _)) = wide.into_iter().find(|(node, _)| back.insert(node.raw())) else { break };
        turn_across(d, scope, next.raw(), FAR);
    }
    let mut up = HashSet::new();
    for _ in 0..PAGES {
        let look = d.look();
        let Some((root, frame)) = scope.frame(&look) else { return };
        // the middle at last: what scrolls there may hold the others, and hide some of them until then
        let next = look.scrollers(root, frame).into_iter().find(|(node, _)| up.insert(node.raw()));
        let moved = turn_far(d, root, next.map_or(frame, |(_, part)| part), 1.0);
        if next.is_none() && !moved {
            return;
        }
    }
}

/// Turns the wheel until the control `raw` shows; from the top of `scope` and page by page when it is not laid out where
/// that stands, as a list lets go of its rows. Whether it shows then.
pub fn roll_to(d: &mut Laptop, scope: &Scope<'_>, raw: u64) -> bool {
    if let Some(shows) = roll_near(d, scope, raw) {
        return shows;
    }
    // down first, then to the right of what scrolls to the side
    for across in [false, true] {
        to_the_top(d, scope);
        let mut tries = 0;
        for _ in 0..PAGES {
            let look = d.look();
            let Some((root, frame)) = scope.frame(&look) else { return false };
            if look.find(raw).is_some_and(|node| !look.is_flat(node)) {
                if let Some(shows) = roll_near(d, scope, raw) {
                    return shows;
                }
                tries += 1;
            }
            let moved = if across {
                let wide = look.wide_ones(root, frame, -1.0).first().map(|(node, _)| node.raw());
                wide.is_some_and(|wide| turn_across(d, scope, wide, -PAGE) == Some(true))
            } else {
                turn_page(d, root, frame, -1.0)
            };
            if tries == TRIES || !moved {
                break;
            }
        }
    }
    false
}

/// Turns the wheel until the control `raw` shows, with the pointer beside the edge that cuts it, over the list or form it
/// scrolls in. `None` when it is not laid out or does not come from here; false when it is cut at a side, where no page
/// up or down helps.
fn roll_near(d: &mut Laptop, scope: &Scope<'_>, raw: u64) -> Option<bool> {
    for _ in 0..TURNS_EACH {
        let look = d.look();
        let (root, frame) = scope.frame(&look)?;
        let node = look.find(raw).filter(|node| !look.is_flat(*node))?;
        if look.shows(node, frame) {
            return Some(true);
        }
        let (full, part, by) = (look.full(node), look.part(node, frame), look.hidden_side(node, frame));
        if !turn_wheel(d, raw, full, &beside(part, look.body(root, frame), by), by) {
            return (by.y == 0.0).then_some(false);
        }
    }
    None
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

/// Turns the wheel over the middle of `frame` by most of the lowest thing that scrolls there: on for a `way` of -1, back for
/// 1. Whether that moved or added anything under `root`.
pub fn turn_page(d: &mut Laptop, root: NodeKey, frame: Rect, way: f32) -> bool {
    turn(d, root, frame, |look, at| {
        let views = look.scrollers(root, frame).into_iter().map(|(_, view)| view).filter(|view| view.contains(at));
        way * (views.map(|view| view.height()).fold(frame.height(), f32::min) * PAGE).max(LEAST_PAGE)
    })
}

/// The same to the end or the top.
fn turn_far(d: &mut Laptop, root: NodeKey, frame: Rect, way: f32) -> bool {
    turn(d, root, frame, |_, _| way * FAR)
}

/// Turns the wheel by `by` over the middle of `frame`, or at its start when nothing under `root` moves there.
fn turn(d: &mut Laptop, root: NodeKey, frame: Rect, by: impl Fn(&Look, Pos2) -> f32) -> bool {
    let look = d.look();
    let before = look.places(root);
    for x in [frame.center().x, frame.min.x + 8.0] {
        let at = pos2(x, frame.center().y);
        d.wheel(at, vec2(0.0, by(&look, at)));
        if d.look().places(root) != before {
            return true;
        }
    }
    false
}

/// Turns the wheel to the side over the middle of the node `wide`, by `way` of its width: on for less than nothing. Whether
/// that moved anything; `None` when `scope` is gone.
fn turn_across(d: &mut Laptop, scope: &Scope<'_>, wide: u64, way: f32) -> Option<bool> {
    let look = d.look();
    let (root, frame) = scope.frame(&look)?;
    let Some(part) = look.find(wide).map(|node| look.part(node, frame)).filter(|part| part.is_positive()) else { return Some(false) };
    let before = look.places(root);
    d.wheel(part.center(), vec2(way * part.width(), 0.0));
    Some(d.look().places(root) != before)
}

/// A text as the last frame drew it.
pub struct Written {
    pub text: String,
    /// Where its letters lie, and the part of them its view lets through.
    letters: Rect,
    shown: Rect,
    shortened: bool,
    /// What was drawn over a part of it later, such as a menu or a tooltip.
    covers: Vec<Rect>,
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
        egui::Shape::Rect(rect) if rect.fill.is_opaque() => {
            let cover = rect.rect.intersect(clip);
            texts.retain(|text| !cover.contains_rect(text.shown));
            texts.iter_mut().filter(|text| cover.intersect(text.shown).is_positive()).for_each(|text| text.covers.push(cover));
        }
        egui::Shape::Text(text) => {
            let letters = text.visual_bounding_rect();
            let shown = letters.intersect(clip);
            if shown.is_positive() && !text.galley.text().trim().is_empty() {
                texts.push(Written { text: text.galley.text().to_owned(), letters, shown, shortened: text.galley.elided, covers: Vec::new() });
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
            // the same words twice are a text and its shadow; what covers the first is drawn before the second or over both
            let covered = one.covers.iter().any(|cover| cover.contains_rect(both));
            if both.width() > 3.0 && both.height() > 3.0 && one.text != other.text && !covered {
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
