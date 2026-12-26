//! What one frame of a window shows, read from its accessibility tree: every part with its role and name, the place it
//! is laid out at and the part of that place the clips around it leave in view.

use std::collections::HashMap;

use egui::accesskit::{Node, NodeId, Role, Toggled, TreeUpdate};
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::{Pos2, Rect, Shape, pos2};

use super::names;

/// Points a part may stick out and still count as whole: bounds are rounded to pixels.
pub(super) const CLOSE: f32 = 1.0;

/// What egui writes beside a box that stands between two pixels, in a build with debug assertions only.
const DEBUG_MARK: &str = "Unaligned";

/// The parts a person operates.
const CONTROLS: &[Role] = &[
    Role::Button,
    Role::DefaultButton,
    Role::CheckBox,
    Role::RadioButton,
    Role::Switch,
    Role::Slider,
    Role::SpinButton,
    Role::ComboBox,
    Role::EditableComboBox,
    Role::TextInput,
    Role::MultilineTextInput,
    Role::SearchInput,
    Role::NumberInput,
    Role::PasswordInput,
    Role::Link,
    Role::ColorWell,
    Role::Tab,
];

/// The controls a person types in: what stands in them may be longer than they are.
const FIELDS: &[Role] =
    &[Role::SpinButton, Role::EditableComboBox, Role::TextInput, Role::MultilineTextInput, Role::SearchInput, Role::NumberInput, Role::PasswordInput];

/// The rows of a list, a tree or a table. A list scrolls through its rows by itself, so what stands in a row is not
/// looked for one by one.
const ROWS: &[Role] = &[Role::ListBoxOption, Role::ListItem, Role::TreeItem, Role::Row, Role::MenuListOption];

/// The lists, trees and tables themselves.
const LISTS: &[Role] = &[Role::ListBox, Role::List, Role::Tree, Role::TreeGrid, Role::Grid, Role::Table];

/// One node of the tree.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub(super) id: NodeId,
    parent: Option<usize>,
    pub(super) role: Role,
    pub(super) name: String,
    /// Where it is laid out, in view or not.
    pub(super) laid: Rect,
    /// The part of `laid` in view; not positive when nothing of it is.
    pub(super) shown: Rect,
    pub(super) enabled: bool,
    /// It holds a number.
    pub(super) numeric: bool,
    /// It opens a menu or a list.
    pub(super) opens: bool,
    /// It is ticked, pressed in, or the chosen one of its kind.
    pub(super) on: bool,
    /// It is pressed in or let out, and stays so.
    pub(super) toggles: bool,
    /// It is a section that is folded.
    pub(super) folded: bool,
    /// The text or the number that stands in it.
    pub(super) value: String,
}

impl Part {
    pub(super) fn is_control(&self) -> bool {
        CONTROLS.contains(&self.role)
    }

    pub(super) fn is_field(&self) -> bool {
        FIELDS.contains(&self.role)
    }

    pub(super) fn is_row(&self) -> bool {
        ROWS.contains(&self.role)
    }

    pub(super) fn is_list(&self) -> bool {
        LISTS.contains(&self.role)
    }

    /// The whole part is in view.
    pub(super) fn whole(&self) -> bool {
        self.laid.is_positive() && self.shown.expand(CLOSE).contains_rect(self.laid)
    }

    /// It reaches past the end of its view (right or bottom), at its start (left or top).
    pub(super) fn cut(&self) -> (bool, bool) {
        let end = self.shown.max.x < self.laid.max.x - CLOSE || self.shown.max.y < self.laid.max.y - CLOSE;
        let start = self.shown.min.x > self.laid.min.x + CLOSE || self.shown.min.y > self.laid.min.y + CLOSE;
        (end, start)
    }

    /// `role "name"`, for a report.
    pub(super) fn title(&self) -> String {
        format!("{:?} \"{}\"", self.role, self.name)
    }
}

/// The parts of one window's last frame, parents before their children, in reading order.
#[derive(Clone, Debug)]
pub(super) struct Look {
    /// The window's content.
    pub(super) window: Rect,
    pub(super) parts: Vec<Part>,
    index: HashMap<NodeId, usize>,
    /// What has the keyboard; the root where nothing has.
    focus: Option<NodeId>,
    /// The texts, tooltips included, that are not for the person at the app.
    pub(super) originals: Vec<String>,
}

/// `bounds` as egui has them.
pub(super) fn rect(bounds: egui::accesskit::Rect) -> Rect {
    Rect::from_min_max(pos2(bounds.x0 as f32, bounds.y0 as f32), pos2(bounds.x1 as f32, bounds.y1 as f32))
}

/// What a person reads as the name of `node`: its label, the labels it points to, else what it holds.
fn name(node: &Node, nodes: &HashMap<NodeId, &Node>) -> String {
    let own = node.label().filter(|label| !label.trim().is_empty()).map(str::to_owned);
    let from_labels = || {
        let words: Vec<&str> = node.labelled_by().iter().filter_map(|id| nodes.get(id)?.label()).filter(|label| !label.trim().is_empty()).collect();
        (!words.is_empty()).then(|| words.join(" "))
    };
    own.or_else(from_labels).or_else(|| node.value().map(str::to_owned)).or_else(|| node.placeholder().map(str::to_owned)).unwrap_or_default()
}

impl Look {
    /// The look of a window that shows nothing.
    pub(super) fn empty(window: Rect) -> Self {
        Look { window, parts: Vec::new(), index: HashMap::new(), focus: None, originals: Vec::new() }
    }

    /// The look of a window whose content is `window`. `update` has every node's place, `shown` what the clips leave of
    /// it.
    pub(super) fn of(update: &TreeUpdate, shown: &HashMap<NodeId, Rect>, window: Rect) -> Self {
        let nodes: HashMap<NodeId, &Node> = update.nodes.iter().map(|(id, node)| (*id, node)).collect();
        let mut look = Look::empty(window);
        look.focus = Some(update.focus);
        let mut pending: Vec<(NodeId, Option<usize>)> = update.tree.iter().map(|tree| (tree.root, None)).collect();
        while let Some((id, parent)) = pending.pop() {
            let Some(node) = nodes.get(&id).filter(|node| !node.is_hidden() && !look.index.contains_key(&id)) else { continue };
            let laid = node.bounds().map_or(Rect::NOTHING, rect);
            let at = look.parts.len();
            look.originals.extend(names::wrong(node));
            look.index.insert(id, at);
            look.parts.push(Part {
                id,
                parent,
                role: node.role(),
                name: name(node, &nodes),
                laid,
                shown: shown.get(&id).copied().unwrap_or(laid).intersect(window),
                enabled: !node.is_disabled(),
                numeric: node.numeric_value().is_some(),
                opens: node.has_popup().is_some(),
                on: node.is_selected() == Some(true) || node.toggled() == Some(Toggled::True),
                toggles: node.toggled().is_some(),
                folded: node.is_expanded() == Some(false),
                value: node.value().unwrap_or_default().to_owned(),
            });
            pending.extend(node.children().iter().rev().map(|child| (*child, Some(at))));
        }
        look
    }

    /// The part that has the keyboard.
    pub(super) fn focused(&self) -> Option<&Part> {
        self.focus.and_then(|id| self.find(id)).map(|at| &self.parts[at]).filter(|part| part.parent.is_some())
    }

    /// The index of the node `id`.
    pub(super) fn find(&self, id: NodeId) -> Option<usize> {
        self.index.get(&id).copied()
    }

    /// The parts below the part at `top`: they follow it.
    pub(super) fn below(&self, top: usize) -> &[Part] {
        let rest = self.parts.get(top + 1..).unwrap_or_default();
        let count = rest.iter().take_while(|part| part.parent.is_some_and(|parent| parent >= top)).count();
        &rest[..count]
    }

    /// Whether one of the parts above `part` is `wanted`.
    pub(super) fn has_above(&self, part: &Part, wanted: impl Fn(&Part) -> bool) -> bool {
        self.above(part).any(wanted)
    }

    /// The parts above `part`, the nearest first.
    pub(super) fn above(&self, part: &Part) -> impl Iterator<Item = &Part> {
        std::iter::successors(part.parent.and_then(|at| self.parts.get(at)), |part| part.parent.and_then(|at| self.parts.get(at)))
    }

    /// The last window of its own kind the tree holds (a dialog, an alert, a window), which is the one in front.
    pub(super) fn front_window(&self) -> Option<usize> {
        self.parts.iter().rposition(|part| part.parent.is_some() && matches!(part.role, Role::Dialog | Role::AlertDialog | Role::Window))
    }

    /// The controls below `top` that a person must be able to get at: the ones that work now, outside list rows.
    pub(super) fn controls(&self, top: usize) -> Vec<&Part> {
        self.below(top).iter().filter(|part| part.is_control() && part.enabled && !self.has_above(part, Part::is_row)).collect()
    }

    /// A control below `top` that is drawn over `part` and is neither around it nor in it.
    pub(super) fn covering(&self, top: usize, part: &Part) -> Option<&Part> {
        self.below(top).iter().find(|other| {
            let common = other.shown.intersect(part.shown);
            other.is_control()
                && other.id != part.id
                && common.width() > CLOSE
                && common.height() > CLOSE
                && !self.has_above(other, |above| above.id == part.id)
                && !self.has_above(part, |above| above.id == other.id)
        })
    }

    /// The innermost control or row of a list below `top` that `at` lies on.
    pub(super) fn under(&self, top: usize, at: Pos2) -> Option<&Part> {
        self.below(top).iter().rev().find(|part| (part.is_control() || part.is_row()) && part.shown.expand(CLOSE).contains(at))
    }

    /// Whether the two looks have the same parts at the same places.
    pub(super) fn same_places(&self, other: &Look) -> bool {
        self.moved(other).is_none()
    }

    /// What is at another place than in `before`, or was not there.
    pub(super) fn moved(&self, before: &Look) -> Option<String> {
        let near = |a: Rect, b: Rect| a == b || (a.min.distance(b.min) < 0.5 && a.max.distance(b.max) < 0.5);
        if self.window != before.window {
            return Some(format!("the window, from {:?} to {:?}", before.window, self.window));
        }
        let other = self.parts.iter().zip(&before.parts).find(|(a, b)| a.id != b.id || !near(a.laid, b.laid) || !near(a.shown, b.shown));
        match other {
            Some((now, then)) => Some(format!("{} at {:?}, where {} was at {:?}", now.title(), now.shown, then.title(), then.shown)),
            None if self.parts.len() != before.parts.len() => Some(format!("{} parts, where there were {}", self.parts.len(), before.parts.len())),
            None => None,
        }
    }
}

/// A text as it is painted.
#[derive(Clone, Debug)]
pub(super) struct Text {
    pub(super) words: String,
    /// The ink's place.
    pub(super) laid: Rect,
    /// The part of `laid` the clip leaves.
    pub(super) shown: Rect,
}

impl Text {
    /// Points of a letter's side a clip may take: nobody sees them missing.
    const SIDE: f32 = 2.0;

    /// The clip cuts it off at its left or right.
    pub(super) fn cut(&self) -> bool {
        self.shown.min.x > self.laid.min.x + Self::SIDE || self.shown.max.x < self.laid.max.x - Self::SIDE
    }

    /// Whether `self` and `other` are written over one another.
    pub(super) fn overlaps(&self, other: &Text) -> bool {
        let common = self.shown.intersect(other.shown);
        // A shadow is the same text a point away.
        let shadow = self.words == other.words && self.laid.min.distance(other.laid.min) < 3.0;
        common.width() > 3.0 && common.height() > 4.0 && !shadow
    }
}

/// The texts `shapes` paint on `panel`, in painting order, without the ones a filled rectangle is painted over. An empty
/// field paints an empty text over its hint; that is none.
pub(super) fn texts(shapes: &[ClippedShape], panel: Rect) -> Vec<Text> {
    let mut texts = Vec::new();
    for clipped in shapes {
        gather(&clipped.shape, clipped.clip_rect.intersect(panel), clipped.transform_after_tessellation, &mut texts);
    }
    texts
}

/// Adds the texts of `shape`, seen through `clip` and moved by `place`, and takes away the ones it hides.
fn gather(shape: &Shape, clip: Rect, place: TSTransform, texts: &mut Vec<Text>) {
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| gather(shape, clip, place, texts)),
        Shape::PaintChunk(shapes) => {
            for clipped in shapes.iter() {
                gather(&clipped.shape, clip.intersect(place * clipped.clip_rect), place * clipped.transform_after_tessellation, texts);
            }
        }
        Shape::Rect(filled) if filled.fill.a() == u8::MAX && filled.blur_width == 0.0 => {
            let hides = clip.intersect(place * filled.rect).expand(CLOSE);
            texts.retain(|text| !hides.contains_rect(text.shown));
        }
        Shape::Text(text) if text.opacity_factor > 0.0 => {
            let laid = place * text.visual_bounding_rect();
            let shown = laid.intersect(clip);
            let words = text.galley.job.text.trim();
            if !words.is_empty() && words != DEBUG_MARK && shown.width() > 0.5 && shown.height() > 0.5 {
                texts.push(Text { words: words.to_owned(), laid, shown });
            }
        }
        _ => {}
    }
}
