//! Every dialog at every laptop size: it lies in the window, its answers can be clicked, and the rest of it shows or comes
//! into view with the wheel. So do the lists of its drop-down fields, and what its boxes, choices and tabs bring.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::Role as Kind;
use egui::{Pos2, Rect, Vec2, pos2};

use super::cases::Case;
use super::look::{Look, Scope, crossed_texts, is_control, is_row, is_text, look_through_pages, place, roll_to, written};
use super::pictures::{self, folder, note};
use super::{EXTREME, Laptop, SIZES, Size, guarded, menus};

/// More boxes, choices and tabs than any dialog has: one that comes to so many makes new ones with every click.
const CHOICES: usize = 60;
/// The least length of a slider.
const SLIDE: f32 = 40.0;

/// The faults of all `cases`. What only shows at the extreme size goes to a note beside the pictures.
pub fn sweep(cases: &[Case]) -> Vec<String> {
    cases.iter().flat_map(|case| guarded(case.name, || at_every_size(case))).collect()
}

fn at_every_size(case: &Case) -> Vec<String> {
    let mut d = case.launch(SIZES[0], false);
    let mut faults = Vec::new();
    let mut looked_at = None;
    let mut held = Vec::new();
    for size in SIZES.into_iter().chain(folder().is_some().then_some(EXTREME)) {
        let found: Vec<String> =
            at(&mut d, case, size, &mut looked_at, &mut held).into_iter().map(|fault| format!("{} at {size}: {fault}", case.name)).collect();
        if size == EXTREME {
            note("dialogs-at-911x460.txt", &found);
        } else {
            if !found.is_empty() {
                pictures::fault(case, size);
            }
            faults.extend(found);
        }
    }
    faults.extend(left_out(case, &held).into_iter().map(|fault| format!("{} {fault}", case.name)));
    faults
}

/// The controls a dialog has at one size, by their key or else by their name.
type Held = BTreeMap<String, String>;

/// What the keys or names of the drawn keyboard in Keyboard Shortcuts start with: a low window has the rows of the list in its
/// place, where every shortcut can be changed as well.
const DRAWN_KEYBOARD: [&str; 6] = ["shortcuts.key.", "shortcuts.mod.", "Keyboard", "Alt", "Ctrl", "Shift"];

/// What the dialog has at one size and not at another: a control that a smaller window leaves out is in nobody's reach.
fn left_out(case: &Case, held: &[(Size, Held)]) -> Vec<String> {
    let all: Held = held.iter().flat_map(|(_, held)| held.clone()).collect();
    let on_purpose = |key: &str| case.name == "Keyboard Shortcuts" && DRAWN_KEYBOARD.iter().any(|start| key.starts_with(start));
    let missing = |(size, held): &(Size, Held)| {
        let lacks = |key: &str| !held.contains_key(key) && !on_purpose(key);
        let missing: Vec<String> = all.iter().filter(|(key, _)| lacks(key)).map(|(_, control)| control.clone()).collect();
        missing.into_iter().map(|control| format!("at {size}: it has no {control}")).collect::<Vec<_>>()
    };
    held.iter().flat_map(missing).collect()
}

/// The controls of the dialog that are not in the rows of a list, which has only those near its view.
fn controls(look: &Look, dialog: NodeKey) -> Held {
    let own = |node: &NodeKey| look.kind(*node).is_some_and(is_control) && !look.in_row(*node);
    let named = |node: NodeKey| {
        let (key, name) = (look.key(node), look.name(node));
        (if key.is_empty() { name.to_owned() } else { key.to_owned() }, look.describe(node))
    };
    look.under(dialog).into_iter().filter(own).map(named).filter(|(key, _)| !key.is_empty()).collect()
}

/// The faults of `case` at one size; `d` is left without its dialog. `looked_at` is the dialog's own size when it was last
/// looked through without a fault: laid out the same, it needs no second look. `held` gets the controls it has.
fn at(d: &mut Laptop, case: &Case, size: Size, looked_at: &mut Option<Vec2>, held: &mut Vec<(Size, Held)>) -> Vec<String> {
    if let Err(why) = case.open(d, size) {
        *d = case.launch(size, false);
        return vec![why];
    }
    let mut faults = answers(d, case);
    let look = d.look();
    held.extend(case.find(&look).map(|dialog| (size, controls(&look, dialog))));
    let own = case.find(&look).map(|dialog| look.full(dialog).size());
    let same = own.zip(*looked_at).is_some_and(|(own, before)| (own - before).length() < 1.5);
    if !same || !faults.is_empty() {
        faults.extend(out_of_reach(d, case));
        *looked_at = own.filter(|_| faults.is_empty());
    }
    // the lists and what a choice brings have the least room at this size
    if size == SIZES[1] {
        faults.extend(menus::of_the_fields(d, &|look| case.find(look)));
        if faults.is_empty() {
            faults.extend(after_choices(d, case));
        }
    }
    if !case.leave(d) {
        faults.push("a click on its Cancel or Close leaves it open".to_owned());
        *d = case.launch(size, false);
    }
    faults
}

/// What the wheel does not bring into view, and the texts over one another and the cut values on the pages it turns to.
fn out_of_reach(d: &mut Laptop, case: &Case) -> Vec<String> {
    let scope =
        Scope { root: &|look| case.find(look), wanted: &|look, node| look.kind(node).is_some_and(|kind| is_control(kind) || is_row(kind) || is_text(kind)) };
    let mut texts = BTreeSet::new();
    let reach = look_through_pages(d, &scope, &mut |d, look, root, frame| {
        let written = written(&d.harness, frame);
        texts.extend(crossed_texts(&written));
        texts.extend(look.cut_values(root, frame, &written));
    });
    let mut faults = reach.map_or_else(|why| vec![why], |reach| reach.faults);
    faults.extend(texts);
    faults
}

/// The faults that come with a click on a box, a choice or a tab of the dialog, each clicked in turn and left as it is then:
/// the rows it adds may push the answers out of the window. The first click with a fault ends it.
fn after_choices(d: &mut Laptop, case: &Case) -> Vec<String> {
    // what the dialog holds, without the rows of its lists: those come and go as a list scrolls
    let parts = |look: &Look| {
        let nodes = case.find(look).map_or_else(Vec::new, |dialog| look.under(dialog));
        nodes.into_iter().filter(|node| !look.in_row(*node)).map(|node| node.raw()).collect::<HashSet<_>>()
    };
    let mut seen = parts(&d.look());
    let mut clicked = HashSet::new();
    loop {
        let look = d.look();
        let Some(dialog) = case.find(&look) else { return vec!["it is gone while its boxes and choices are clicked".to_owned()] };
        let choices: Vec<NodeKey> = look.under(dialog).into_iter().filter(|node| is_choice(&look, *node) && !clicked.contains(&node.raw())).collect();
        // the tabs come last: another page takes the boxes of this one away
        let is_tab = |node: &NodeKey| look.kind(*node) == Some(Kind::Tab);
        let Some(choice) = choices.iter().copied().find(|node| !is_tab(node)).or_else(|| choices.first().copied()) else { return Vec::new() };
        let named = look.describe(choice);
        if clicked.len() == CHOICES {
            return vec![format!("it has ever more boxes and choices, {CHOICES} of them were clicked")];
        }
        clicked.insert(choice.raw());
        if !roll_to(d, &Scope { root: &|look| case.find(look), wanted: &|_, _| true }, choice.raw()) {
            return vec![format!("{named} does not come into view for a click")];
        }
        let now = d.look();
        let Some(at) = now.find(choice.raw()).map(|node| now.part(node, now.window).center()) else {
            // the list let its row go, and has it as another node
            if look.in_row(choice) {
                continue;
            }
            return vec![format!("{named} is gone when the wheel brought it into view")];
        };
        d.click_at(at);
        d.rest_pointer();
        if case.find(&d.look()).is_none() {
            return if case.live { Vec::new() } else { vec![format!("a click on {named} closes it")] };
        }
        let mut faults = answers(d, case);
        let now = parts(&d.look());
        if now != seen {
            faults.extend(out_of_reach(d, case));
            seen = parts(&d.look());
        }
        if !faults.is_empty() {
            return faults.into_iter().map(|fault| format!("after a click on {named}: {fault}")).collect();
        }
    }
}

/// Whether a click on `node` may change what its dialog shows: a box, or a choice or tab that is not the chosen one.
fn is_choice(look: &Look, node: NodeKey) -> bool {
    let chosen = look.tree.selected_of(node) == Some(true) || look.tree.toggled_of(node).and_then(|on| on.same().copied()) == Some(true);
    let changes = match look.kind(node) {
        Some(Kind::CheckBox | Kind::Switch) => true,
        Some(Kind::RadioButton | Kind::Tab) => !chosen,
        _ => false,
    };
    changes && !look.tree.is_disabled_key(node)
}

/// Whether the dialog and its answers lie in the window with nothing over them, no text over another and no value cut, and
/// whether its lists show some rows and its sliders have some length.
fn answers(d: &mut Laptop, case: &Case) -> Vec<String> {
    let look = d.look();
    let Some(dialog) = case.find(&look) else { return vec!["it closed by itself".to_owned()] };
    let frame = look.full(dialog);
    let mut faults = Vec::new();
    if !look.window.expand(1.0).contains_rect(frame) {
        faults.push(format!("it lies outside the window, at {}", place(frame)));
    }
    let on_top = |at: Pos2| d.harness.ctx.layer_id_at(at);
    // the layer most of the dialog lies on is its own; a message over a corner of it is on another
    let points: Vec<_> = spread(frame).into_iter().filter_map(on_top).collect();
    let layer = points.iter().max_by_key(|layer| points.iter().filter(|other| other == layer).count()).copied();
    let mut answers: Vec<_> = [case.default_button(&look), case.way_out(&look)].into_iter().flatten().collect();
    answers.dedup();
    if answers.is_empty() && !case.live {
        faults.push("it has no button that answers it".to_owned());
    }
    faults.extend(case.unknown_button(&look).map(|button| format!("the sweep does not know what {} answers", look.describe(button))));
    for button in answers {
        if !look.whole(button, frame) {
            faults.push(format!("{} is cut: only {} shows", look.describe(button), place(look.part(button, frame))));
        } else if on_top(look.full(button).center()) != layer {
            faults.push(format!("something lies over {}", look.describe(button)));
        }
    }
    let texts = written(&d.harness, frame);
    faults.extend(crossed_texts(&texts));
    faults.extend(look.cut_values(dialog, frame, &texts));
    faults.extend(look.short_lists(dialog, frame));
    faults.extend(short_sliders(&look, dialog));
    faults
}

/// The sliders beside a number field that have next to no length to drag along.
fn short_sliders(look: &Look, dialog: NodeKey) -> Vec<String> {
    let nodes = look.under(dialog);
    let of_kind = |kind: Kind| nodes.iter().copied().filter(move |node| look.kind(*node) == Some(kind));
    let numbers: HashSet<&str> = of_kind(Kind::SpinButton).map(|number| look.name(number)).collect();
    let short = |slider: &NodeKey| look.full(*slider).size().max_elem() < SLIDE && numbers.contains(look.name(*slider));
    of_kind(Kind::Slider).filter(short).map(|slider| format!("{} has no length to drag along", look.describe(slider))).collect()
}

/// Points all over `rect`.
fn spread(rect: Rect) -> Vec<Pos2> {
    let part = |n: u8| (f32::from(n) + 0.5) / 7.0;
    (0..7).flat_map(|row| (0..7).map(move |column| pos2(rect.min.x + rect.width() * part(column), rect.min.y + rect.height() * part(row)))).collect()
}
