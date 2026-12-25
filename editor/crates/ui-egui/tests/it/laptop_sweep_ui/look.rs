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
/// A taller control than this (a text area, a picture) counts as shown once this much of its height is.
const TALL: f32 = 60.0;
/// The same for the width of a wide one, such as a search field across a whole panel, and for a list's row.
const WIDE: f32 = 320.0;
const ROW_WIDE: f32 = 40.0;
/// The most wheel turns spent on one control, and on one dialog or panel.
const TURNS_EACH: usize = 30;
const TURNS_ALL: usize = 220;
/// The most pages turned to find controls a list lays out only once they are near its view.
const PAGES: usize = 14;
/// The most controls looked for in vain: a dialog or panel with this many is broken as a whole.
const LOST: usize = 12;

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

    /// How far the wheel has to turn for the side of `node` that `frame` or a view in it cuts off.
    fn hidden_side(&self, node: NodeKey, frame: Rect) -> Vec2 {
        let (full, part) = (self.full(node), self.part(node, frame));
        // a list's row may be wider than its list, which cuts its text
        let wide = if self.kind(node).is_some_and(is_row) { ROW_WIDE } else { WIDE };
        let along = |full: Rangef, part: Rangef, enough: f32| {
            if part.span() >= full.span().min(enough) - ROUNDING {
                0.0
            } else if full.max > part.max + 0.5 {
                // the wheel moves the content: up, for what lies below
                part.max - full.max - 2.0
            } else {
                part.min - full.min + 2.0
            }
        };
        vec2(along(full.x_range(), part.x_range(), wide), along(full.y_range(), part.y_range(), TALL))
    }

    /// `node` for a list of faults: its role, name, key and place.
    pub fn describe(&self, node: NodeKey) -> String {
        let kind = self.kind(node).map_or_else(String::new, |kind| format!("{kind:?} "));
        let name = self.name(node);
        let key = self.tree.key_of(node).map_or_else(String::new, |key| format!(" [{key}]"));
        format!("{kind}“{}”{key} at {}", brief(name), place(self.full(node)))
    }

    /// The text of every label and message of the window, to tell whether a dialog answered a key with words.
    pub fn words(&self) -> Vec<String> {
        let says =
            |node: &NodeKey| self.kind(*node).is_some_and(is_text).then(|| format!("{}{}", self.name(*node), self.tree.value_of(*node).unwrap_or_default()));
        self.order.iter().filter_map(says).collect()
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
            if full.width() < 1.0 || full.height() < 1.0 {
                self.lost.insert(id);
                self.reach.faults.push(format!("{} has no size", look.describe(node)));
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

/// Looks for the controls of `scope`, turning the wheel to those that do not show. `Err` when what is looked at is not
/// there.
pub fn look_through(d: &mut Laptop, scope: &Scope<'_>) -> Result<Reach, String> {
    let mut search = Search::default();
    let mut pages = 0;
    for _ in 0..TURNS_ALL {
        let look = d.look();
        let Some((root, frame)) = scope.frame(&look) else {
            if search.rows.is_none() {
                return Err("it is not on screen".to_owned());
            }
            search.reach.faults.push("it closed while the wheel turned over it".to_owned());
            return Ok(search.reach);
        };
        if search.lost.len() >= LOST {
            search.reach.faults.push("the rest was not looked at".to_owned());
            break;
        }
        if let Some(node) = search.look(&look, scope, root, frame) {
            if !roll_to(d, scope, node.raw()) {
                let now = d.look();
                let part = scope.frame(&now).map_or(Rect::NOTHING, |(_, frame)| now.part(node, frame));
                search.lost.insert(node.raw());
                search.reach.faults.push(format!("{} is out of reach, only {} shows", now.describe(node), place(part)));
            }
        } else if pages >= PAGES || !turn_page(d, root, frame) {
            break;
        } else {
            pages += 1;
        }
    }
    d.rest_pointer();
    Ok(search.reach)
}

/// Turns the wheel until the control `raw` shows, with the pointer beside the edge that cuts it, over the list or form
/// it scrolls in. False when no turn moves it into view.
pub fn roll_to(d: &mut Laptop, scope: &Scope<'_>, raw: u64) -> bool {
    for turn in 0..TURNS_EACH {
        let look = d.look();
        let Some((_, frame)) = scope.frame(&look) else { return false };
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
        if !turn_wheel(d, raw, full, &beside(look.part(node, frame), frame, by), by) {
            return false;
        }
    }
    false
}

/// Points to hold the pointer at while the wheel turns by `by`: just inside the edge that cuts `part`.
fn beside(part: Rect, frame: Rect, by: Vec2) -> Vec<Pos2> {
    let inside = frame.shrink(2.0);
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
        if (now.full(node).min - full.min).length() > 0.5 {
            return true;
        }
    }
    false
}

/// Turns the wheel over the middle of `frame` by most of its height; whether that moved or added anything under `root`.
pub fn turn_page(d: &mut Laptop, root: NodeKey, frame: Rect) -> bool {
    let places = |look: &Look| look.under(root).into_iter().map(|node| (node.raw(), look.full(node).min.round())).collect::<Vec<_>>();
    let before = places(&d.look());
    for x in [frame.center().x, frame.min.x + 8.0] {
        d.wheel(pos2(x, frame.center().y), vec2(0.0, -frame.height() * 0.7));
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
    let sides = |text: &Written| text.shown.width() < text.letters.width() - ROUNDING;
    texts.iter().filter(|text| text.shortened || sides(text)).map(|text| format!("the text “{}” is cut at {}", brief(&text.text), place(text.shown))).collect()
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

fn brief(text: &str) -> String {
    let line = text.replace('\n', " ");
    if line.chars().count() > 60 { line.chars().take(59).chain(['…']).collect() } else { line }
}
