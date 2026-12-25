//! Enter runs the default button of every dialog and Escape leaves the dialog and the project as they were, whatever was
//! clicked in it last.

use std::collections::HashSet;

use craft::ui::runtime::egui::access::NodeKey;
use craft::ui::runtime::focus::{self, StopRec};
use craft::ui::runtime::keys::PartRef;
use egui::accesskit::{Action, Role as Kind};
use egui::{Id, Pos2, pos2};
use filmcraft_engine::JobKind;
use serde_json::json;

use super::cases::{Case, default_button};
use super::look::{Look, is_control, is_list, is_row, is_text};
use super::menus::lists;
use super::workspaces::PAGES;
use super::{Laptop, SIZES, Size, guarded};
use crate::support::Drive;

const SIZE: Size = SIZES[0];

/// What is done in a dialog before the key is pressed: a click on the first shown control of these kinds, and the text
/// typed there.
struct Spot {
    name: &'static str,
    kinds: &'static [Kind],
    typed: &'static str,
    /// Whether Enter is pressed after it.
    enter: bool,
}

const fn click_on(name: &'static str, kinds: &'static [Kind]) -> Spot {
    Spot { name, kinds, typed: "", enter: true }
}

const TIME: &str = "a time field";
const TEXT: &str = "a text field";
const NUMBER: &str = "a number field";
const TEXTS: &[Kind] = &[Kind::TextInput, Kind::SearchInput];

const SPOTS: [Spot; 10] = [
    click_on(NUMBER, &[Kind::SpinButton]),
    Spot { name: NUMBER, kinds: &[Kind::SpinButton], typed: "12", enter: true },
    click_on(TEXT, TEXTS),
    // no Enter: the text may be the name of a file, which would be written
    Spot { name: TEXT, kinds: TEXTS, typed: "12", enter: false },
    click_on(TIME, &[Kind::SpinButton, Kind::TextInput]),
    click_on("a slider", &[Kind::Slider]),
    click_on("a row of a list", &[Kind::ListItem, Kind::ListBoxOption, Kind::TreeItem, Kind::Row]),
    click_on("a box or switch", &[Kind::CheckBox, Kind::RadioButton, Kind::Switch]),
    click_on("a drop-down list", &[Kind::ComboBox]),
    click_on("an empty place", &[]),
];

impl std::fmt::Display for Spot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let done = if self.typed.is_empty() { "a click on" } else { "typing into" };
        write!(f, " after {done} {}", self.name)
    }
}

impl Spot {
    fn place(&self, look: &Look, dialog: NodeKey) -> Option<Pos2> {
        let frame = look.full(dialog);
        let shown = |node: &NodeKey| look.shows(*node, frame) && !look.tree.is_disabled_key(*node);
        if self.kinds.is_empty() {
            return empty_place(look, dialog);
        }
        let time = |node: NodeKey| look.tree.value_of(node).is_some_and(|value| value.matches([':', ';']).count() == 3);
        let of_kind = |node: &NodeKey| look.kind(*node).is_some_and(|kind| self.kinds.contains(&kind)) && (self.name != TIME || time(*node));
        look.under(dialog).into_iter().find(|node| of_kind(node) && shown(node)).map(|node| look.part(node, frame).center())
    }
}

/// A place of the dialog without a control or text: a click there takes the focus from the control that has it.
fn empty_place(look: &Look, dialog: NodeKey) -> Option<Pos2> {
    let frame = look.full(dialog).shrink(6.0);
    let holds = |node: &NodeKey| look.kind(*node).is_some_and(|kind| is_control(kind) || is_row(kind) || is_text(kind));
    let taken: Vec<_> = look.under(dialog).into_iter().filter(holds).map(|node| look.full(node).expand(3.0)).collect();
    // from the end upwards: the title bar at the start moves the dialog
    let part = |n: u8| f32::from(n) / 24.0;
    let row = |row: u8| (0..=24).map(move |column| pos2(frame.min.x + frame.width() * part(column), frame.min.y + frame.height() * part(row)));
    (0..24).rev().flat_map(row).find(|at| !taken.iter().any(|rect| rect.contains(*at)))
}

/// What a pressed button changes in the window: the open dialogs with the words in them, and the files asked for.
#[derive(PartialEq)]
struct Shown {
    dialogs: Vec<String>,
    words: Vec<String>,
    asked: usize,
}

impl Shown {
    fn of(d: &Laptop) -> Self {
        let look = d.look();
        let open = look.dialogs();
        let dialogs = open.iter().map(|dialog| look.describe(*dialog)).collect();
        Self { dialogs, words: open.into_iter().flat_map(|dialog| look.words(dialog)).collect(), asked: d.files.requests().len() }
    }
}

/// What it changes behind the dialog.
#[derive(PartialEq)]
struct Kept {
    project: String,
    page: String,
    undo: usize,
    jobs: usize,
}

impl Kept {
    fn of(d: &mut Laptop) -> Self {
        let app = d.app();
        let (session, page) = (&app.session, format!("{:?}", app.ui.mode));
        let project = format!("{} {:?}", session.project.name, session.path);
        Self { project, page, undo: session.history.undo.len(), jobs: session.jobs.len() }
    }

    /// Takes back what a key changed behind the dialog; false when that is not all of it.
    fn restore(&self, d: &mut Laptop) -> bool {
        for _ in self.undo..d.app().session.history.undo.len() {
            d.exec("edit.undo", json!({}));
        }
        d.look().dialogs().is_empty() && Self::of(d) == *self
    }
}

/// The faults of all `cases`.
pub fn sweep(cases: &[Case]) -> Vec<String> {
    cases.iter().flat_map(|case| guarded(case.name, || both_keys(case))).collect()
}

fn both_keys(case: &Case) -> Vec<String> {
    let mut d = case.launch(SIZE, false);
    if let Err(why) = case.open(&mut d, SIZE) {
        return vec![format!("{}: {why}", case.name)];
    }
    let look = d.look();
    let Some(dialog) = case.find(&look) else { return Vec::new() };
    // what a popover that works at once keeps of a half-typed text is its own affair
    let there = SPOTS.iter().filter(|spot| spot.place(&look, dialog).is_some() && !(case.live && !spot.typed.is_empty())).map(Some);
    let mut faults = Vec::new();
    for spot in std::iter::once(None).chain(there) {
        let after = spot.map_or_else(String::new, Spot::to_string);
        if case.no_escape.is_none() {
            faults.extend(escape(&mut d, case, spot).map(|fault| format!("{}: Escape{after} {fault}", case.name)));
        }
        if case.no_enter.is_none() && spot.is_none_or(|spot| spot.enter) {
            faults.extend(enter(&mut d, case, spot).map(|fault| format!("{}: Enter{after} {fault}", case.name)));
        }
    }
    faults
}

/// Opens `case` in `d`, or in a new app when the last key left `d` in a state it does not open in. The reason when it opens
/// in neither.
fn open(d: &mut Laptop, case: &Case) -> Option<String> {
    if case.open(d, SIZE).is_ok() {
        return None;
    }
    *d = case.launch(SIZE, false);
    case.open(d, SIZE).err().map(|why| format!("was not pressed: {why}"))
}

/// What is wrong with Escape after a click on `spot`.
fn escape(d: &mut Laptop, case: &Case, spot: Option<&Spot>) -> Option<String> {
    if let Some(fault) = open(d, case) {
        return Some(fault);
    }
    let mut before = d.document();
    let default = default_name(d, case);
    if let Some(fault) = click(d, case, spot) {
        *d = case.launch(SIZE, false);
        return Some(fault);
    }
    if case.live {
        before = d.document();
    }
    d.press("Escape");
    if spot.is_some_and(|spot| !spot.typed.is_empty()) && in_empty_search(&d.look()) {
        d.press("Escape");
    }
    d.frames(3);
    // a page of a dialog that Escape turned back, as a new colour's in the list of colours, was left as well
    let left = case.find(&d.look()).is_none() || default_name(d, case) != default;
    let same = d.document() == before;
    if !left || !same || case.live {
        *d = case.launch(SIZE, false);
    }
    match (left, same) {
        (false, _) => Some("leaves it open".to_owned()),
        (true, false) => Some("closes it, but the project is not as it was".to_owned()),
        (true, true) => None,
    }
}

/// Whether the keys are in a search field without words. The first Escape in one with words empties it (craft-ui's rule),
/// the next one is the dialog's.
fn in_empty_search(look: &Look) -> bool {
    let field = look.tree.focused_key();
    let search = [look.name(field), look.key(field)].iter().any(|name| name.to_lowercase().contains("search"));
    search && look.tree.value_of(field).is_none_or(str::is_empty)
}

/// What is wrong with Enter after a click on `spot`.
fn enter(d: &mut Laptop, case: &Case, spot: Option<&Spot>) -> Option<String> {
    if let Some(fault) = open(d, case) {
        return Some(fault);
    }
    if let Some(fault) = click(d, case, spot) {
        *d = case.launch(SIZE, false);
        return Some(fault);
    }
    let look = d.look();
    // a popover has no default, a button that is off has nothing to run, and a click on a row may have answered it all
    let default = case.find(&look).and_then(|dialog| default_button(&look, dialog)).filter(|button| !look.tree.is_disabled_key(*button))?;
    let name = look.name(default).to_owned();
    let (kept, before, unsaved) = (Kept::of(d), Shown::of(d), d.app().session.is_dirty());
    d.press("Enter");
    // it closes, or says why not, or asks something else, or saves the project (the error message, which stays open then)
    let mut answered = false;
    for _ in 0..10 {
        answered = case.find(&d.look()).is_none() || Shown::of(d) != before || (unsaved && !d.app().session.is_dirty());
        if answered {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        d.frames(2);
    }
    // Enter does that in the Timeline
    let renders = d.app().session.jobs.iter().skip(kept.jobs).any(|job| matches!(job.kind, JobKind::Preview | JobKind::AudioPreview));
    if !answered || !kept.restore(d) {
        d.stop_jobs();
        *d = case.launch(SIZE, false);
    }
    match (answered, renders) {
        (false, _) => Some(format!("does not press “{name}”")),
        (true, true) => Some("renders the previews too".to_owned()),
        (true, false) => None,
    }
}

/// The words on the button Enter runs in the open dialog.
fn default_name(d: &Laptop, case: &Case) -> Option<String> {
    let look = d.look();
    let button = case.find(&look).and_then(|dialog| default_button(&look, dialog))?;
    Some(look.name(button).to_owned())
}

/// Clicks `spot` and types its text there, and closes the list a drop-down opened with Escape, which must leave the dialog
/// open.
fn click(d: &mut Laptop, case: &Case, spot: Option<&Spot>) -> Option<String> {
    let spot = spot?;
    let look = d.look();
    let at = case.find(&look).and_then(|dialog| spot.place(&look, dialog))?;
    let before = lists(&look).len();
    d.click_at(at);
    if spot.kinds.contains(&Kind::ComboBox) && lists(&d.look()).len() > before {
        d.press("Escape");
        if case.find(&d.look()).is_none() {
            return Some("closes the dialog with the list that is open in it".to_owned());
        }
    }
    if !spot.typed.is_empty() {
        d.ok("ui.type", json!({"text": spot.typed}));
        d.frames(2);
    }
    None
}

/// The most stops of Tab in one dialog or page.
const STOPS: usize = 160;

/// Tab goes round the controls of every dialog, and each of them takes the keys at one of its stops.
pub fn tab_rounds(cases: &[Case]) -> Vec<String> {
    let round = |case: &Case| {
        let mut d = case.launch(SIZE, false);
        if let Err(why) = case.open(&mut d, SIZE) {
            return vec![format!("{}: {why}", case.name)];
        }
        tab_round(&mut d, case.name, &|look| case.find(look), &|look| case.is_modal(look))
    };
    cases.iter().filter(|case| case.no_tab.is_none()).flat_map(|case| guarded(case.name, || round(case))).collect()
}

/// And so it does on every page.
pub fn tab_rounds_of_pages() -> Vec<String> {
    let round = |page: &str| {
        let mut d = Laptop::demo(SIZE);
        d.ok("ui.set", json!({"mode": page}));
        d.frames(4);
        tab_round(&mut d, &format!("the {page} page"), &|look| look.tree.root_key(), &|_| true)
    };
    PAGES.iter().flat_map(|page| guarded(page, || round(page))).collect()
}

/// The control the keys are at and its part, as the interface keeps them, and its node.
type Stop = (Option<(Id, Option<PartRef>)>, NodeKey);

/// What the stops of a round give the keys to.
#[derive(Default)]
struct Reached {
    /// The nodes the keys were at, with all that holds them.
    held: HashSet<NodeKey>,
    /// What is one stop of Tab as a whole: the arrows go from one of its controls to the next.
    one_stop: HashSet<NodeKey>,
}

impl Reached {
    /// The keys are at `node` in `whole`, of which the interface knows `rec`.
    fn add(&mut self, look: &Look, whole: NodeKey, node: NodeKey, rec: Option<&StopRec>) {
        self.held.extend(std::iter::once(node).chain(look.holders(node)));
        let Some(rec) = rec else { return };
        // the parts of a control: the arrow of a font's name, the keys of the drawn keyboard, the sliders of a colour field,
        // whose node stands for the picker in it that has the keys
        self.one_stop.extend([NodeKey::of(rec.stop.id), node].into_iter().filter(|control| *control != whole));
        // a group of controls, which has no node itself: the nearest thing that holds another one of it
        let others = |holder: &NodeKey| look.under(*holder).into_iter().any(|other| other != node && look.kind(other).is_some_and(is_control));
        let group = rec.stop.group.and_then(|_| look.holders(node).take_while(|holder| *holder != whole).find(others));
        self.one_stop.extend(group);
    }

    fn has(&self, look: &Look, node: NodeKey) -> bool {
        let goes_through = |holder: NodeKey| self.one_stop.contains(&holder) || (self.held.contains(&holder) && moves(look, holder));
        self.held.contains(&node) || look.holders(node).any(goes_through)
    }
}

fn is_in(look: &Look, node: NodeKey, whole: NodeKey) -> bool {
    node == whole || look.holders(node).any(|holder| holder == whole)
}

/// Presses Tab. A window that floats beside the panels comes after all of theirs, so the `first` Tab goes to its first
/// control instead.
fn tab(d: &mut Laptop, first: bool, find: &dyn Fn(&Look) -> Option<NodeKey>, modal: &dyn Fn(&Look) -> bool) -> Look {
    d.press("Tab");
    let now = d.look();
    let control = |node: &NodeKey| now.kind(*node).is_some_and(is_control) && !now.tree.is_disabled_key(*node);
    let floats = find(&now).filter(|whole| first && !modal(&now) && !is_in(&now, now.tree.focused_key(), *whole));
    let Some(start) = floats.and_then(|whole| now.under(whole).into_iter().find(control)) else { return now };
    d.ask(start, Action::Focus);
    d.look()
}

/// The faults of Tab in the part of the window that `find` finds, called `name`. The keys may leave it when it is not `modal`.
fn tab_round(d: &mut Laptop, name: &str, find: &dyn Fn(&Look) -> Option<NodeKey>, modal: &dyn Fn(&Look) -> bool) -> Vec<String> {
    let mut look = d.look();
    let mut stops: Vec<Stop> = Vec::new();
    let mut reached = Reached::default();
    let mut round = false;
    while !round && stops.len() < STOPS {
        let now = tab(d, stops.is_empty(), find, modal);
        let Some(whole) = find(&now) else {
            // a popover closes when the keys leave it
            if !stops.is_empty() && !modal(&look) {
                break;
            }
            return vec![format!("{name}: Tab closes it")];
        };
        let node = now.tree.focused_key();
        if !is_in(&now, node, whole) {
            if modal(&now) {
                return vec![format!("{name}: Tab leaves it for {}", now.describe(node))];
            }
            break;
        }
        let rec = focus::focused_rec(&d.harness.ctx);
        reached.add(&now, whole, node, rec.as_ref());
        let stop = (rec.map(|rec| (rec.stop.id, rec.stop.part)), node);
        round = stops.contains(&stop);
        stops.push(stop);
        look = now;
    }
    let mut faults = Vec::new();
    if !round && stops.len() == STOPS {
        faults.push(format!("{name}: Tab does not come round in {STOPS} stops"));
    }
    let Some(whole) = find(&look) else { return faults };
    let wanted = |node: &NodeKey| look.kind(*node).is_some_and(|kind| is_control(kind) || is_list(kind)) && !look.tree.is_disabled_key(*node);
    let missed = look.under(whole).into_iter().filter(|node| wanted(node) && !reached.has(&look, *node));
    faults.extend(missed.map(|node| format!("{name}: Tab does not come to {}", look.describe(node))));
    faults
}

/// Whether the arrows take the keys from one control of `group` to the next, or through its rows: it is one stop of Tab.
fn moves(look: &Look, group: NodeKey) -> bool {
    look.kind(group).is_some_and(|kind| is_list(kind) || matches!(kind, Kind::RadioGroup | Kind::TabList | Kind::Toolbar))
}

/// After each dialog, left with Escape while the focus went round its controls, Space plays again.
pub fn space_after(cases: &[Case]) -> Vec<String> {
    cases.iter().flat_map(|case| guarded(case.name, || space(case).into_iter().collect())).collect()
}

fn space(case: &Case) -> Option<String> {
    let mut d = case.launch_with_panels(SIZE);
    d.ok("ui.set", json!({"focused": "Timeline"}));
    if let Err(why) = case.open(&mut d, SIZE) {
        return Some(format!("{}: {why}", case.name));
    }
    d.press("Tab");
    d.press("Tab");
    d.press("Escape");
    if case.find(&d.look()).is_some() {
        return Some(format!("{}: Escape after Tab leaves it open", case.name));
    }
    // the dialog it was opened from
    if !d.look().dialogs().is_empty() {
        d.press("Escape");
    }
    d.press("Space");
    // a dialog about the clip in the Source monitor gives the keys back to that one
    let app = d.app();
    let plays = app.playback.playing || app.source_playback.clock.playing;
    (!plays).then(|| format!("{}: Space plays nothing once it is closed", case.name))
}

/// The keys that change clips in the Timeline, pressed on the pages that hide it.
pub fn on_other_pages() -> Vec<String> {
    const KEYS: [&str; 12] =
        ["Delete", "Backspace", "Shift+Delete", "Cmd+X", "Cmd+V", "Cmd+Shift+V", "Alt+ArrowLeft", "Alt+ArrowRight", "Cmd+K", "Cmd+D", "Q", "W"];
    let mut faults = Vec::new();
    for page in ["import", "export"] {
        let mut d = Laptop::demo(SIZE);
        let clip = d.video(1);
        d.select(&clip);
        d.exec("edit.copy", json!({}));
        d.ok("ui.set", json!({"focused": "Timeline"}));
        d.ok("ui.set", json!({"mode": page}));
        d.frames(3);
        let selection = d.app().session.state.selection.clone();
        for key in KEYS {
            let before = d.document();
            d.press(key);
            if d.document() != before {
                faults.push(format!("the {page} page: {key} changes the timeline behind it"));
                d.exec("edit.undo", json!({}));
            }
            if d.app().session.state.selection != selection {
                faults.push(format!("the {page} page: {key} changes the selection behind it"));
                d.exec("timeline.select", json!({"clips": selection.iter().map(|clip| clip.0).collect::<Vec<_>>()}));
            }
        }
    }
    faults
}
