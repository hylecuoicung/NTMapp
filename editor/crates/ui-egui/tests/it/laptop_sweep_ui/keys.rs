//! Enter runs the default button of every dialog and Escape leaves the dialog and the project as they were, whatever was
//! clicked in it last.

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::Duration;

use craft::ui::runtime::egui::access::NodeKey;
use craft::ui::runtime::focus::{self, StopRec};
use craft::ui::runtime::keys::PartRef;
use egui::accesskit::{Action, Role as Kind};
use egui::{Id, Pos2, pos2};
use filmcraft_engine::JobKind;
use filmcraft_ui_egui::dock::{self, PanelKind};
use serde_json::{Value, json};

use super::cases::Case;
use super::look::{Look, Scope, brief, is_control, is_list, is_row, is_text, roll_to};
use super::menus::lists;
use super::workspaces::PAGES;
use super::{Laptop, SIZES, Size, guarded};
use crate::support::Drive;

const SIZE: Size = SIZES[0];

/// What is done in a dialog before the key is pressed: a click on the first control of these kinds, and the text typed
/// there.
struct Spot {
    name: &'static str,
    kinds: &'static [Kind],
    typed: &'static str,
}

const fn click_on(name: &'static str, kinds: &'static [Kind]) -> Spot {
    Spot { name, kinds, typed: "" }
}

const fn type_into(name: &'static str, kinds: &'static [Kind]) -> Spot {
    Spot { name, kinds, typed: "12" }
}

const TIME: &str = "a time field";
const TEXT: &str = "a text field";
const NUMBER: &str = "a number field";
const TEXTS: &[Kind] = &[Kind::TextInput, Kind::SearchInput];

const SPOTS: [Spot; 10] = [
    click_on(NUMBER, &[Kind::SpinButton]),
    type_into(NUMBER, &[Kind::SpinButton]),
    click_on(TEXT, TEXTS),
    type_into(TEXT, TEXTS),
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
    /// The first control of its kinds, before all one that shows.
    fn control(&self, look: &Look, dialog: NodeKey) -> Option<NodeKey> {
        let time = |node: NodeKey| look.tree.value_of(node).is_some_and(|value| value.matches([':', ';']).count() == 3);
        let of_kind = |node: &NodeKey| look.kind(*node).is_some_and(|kind| self.kinds.contains(&kind)) && (self.name != TIME || time(*node));
        let mut all = look.under(dialog).into_iter().filter(|node| of_kind(node) && !look.tree.is_disabled_key(*node)).peekable();
        let first = all.peek().copied();
        all.find(|node| look.shows(*node, look.full(dialog))).or(first)
    }

    fn is_in(&self, look: &Look, dialog: NodeKey) -> bool {
        if self.kinds.is_empty() { empty_place(look, dialog).is_some() } else { self.control(look, dialog).is_some() }
    }

    /// Where to click for it in the open dialog, which the wheel has turned to it.
    fn place(&self, d: &mut Laptop, case: &Case) -> Option<Pos2> {
        let look = d.look();
        let dialog = case.find(&look)?;
        if self.kinds.is_empty() {
            return empty_place(&look, dialog);
        }
        let control = self.control(&look, dialog)?.raw();
        if !roll_to(d, &Scope { root: &|look| case.find(look), wanted: &|_, _| true }, control) {
            return None;
        }
        d.rest_pointer();
        let look = d.look();
        Some(look.part(look.find(control)?, look.full(case.find(&look)?)).center())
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
    let mut faults = Vec::new();
    // the keys on a button are its own: Enter would answer No
    let (default, out) = (case.default_button(&look), case.way_out(&look));
    if case.no_enter.is_none() && default != out && out == Some(look.tree.focused_key()) {
        faults.extend(out.map(|out| format!("{}: it opens with the keys on {}", case.name, look.describe(out))));
    }
    // what a popover that works at once keeps of a half-typed text is its own affair
    let there = SPOTS.iter().filter(|spot| spot.is_in(&look, dialog) && !(case.live && !spot.typed.is_empty())).map(Some);
    let mut entered = case.live || case.no_enter.is_some();
    for spot in std::iter::once(None).chain(there) {
        let after = spot.map_or_else(String::new, Spot::to_string);
        if case.no_escape.is_none() {
            faults.extend(escape(&mut d, case, spot).map(|fault| format!("{}: Escape{after} {fault}", case.name)));
        }
        if case.no_enter.is_none() {
            match enter(&mut d, case, spot) {
                Ok(pressed) => entered |= pressed,
                Err(fault) => {
                    entered = true;
                    faults.push(format!("{}: Enter{after} {fault}", case.name));
                }
            }
        }
    }
    if !entered {
        faults.push(format!("{}: Enter was never pressed: its default button is off or missing", case.name));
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
    if let Err(fault) = click(d, case, spot) {
        *d = case.launch(SIZE, false);
        return Some(fault);
    }
    if case.live {
        before = d.document();
    }
    // the click may have turned to another page of the dialog
    let default = default_name(d, case);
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
    is_search(look, field) && look.tree.value_of(field).is_none_or(str::is_empty)
}

fn is_search(look: &Look, field: NodeKey) -> bool {
    [look.name(field), look.key(field)].iter().any(|name| name.to_lowercase().contains("search"))
}

/// Whether there was a button for Enter to press after a click on `spot`; what is wrong with it otherwise.
fn enter(d: &mut Laptop, case: &Case, spot: Option<&Spot>) -> Result<bool, String> {
    if let Some(fault) = open(d, case) {
        return Err(fault);
    }
    let own = |spot: &Spot| !spot.typed.is_empty() && OWN_ENTER.iter().any(|(name, field, _)| *name == case.name && *field == spot.name);
    if spot.is_some_and(|spot| own(spot) || types_over_a_path(&d.look(), case, spot)) {
        return Ok(false);
    }
    if let Err(fault) = click(d, case, spot) {
        *d = case.launch(SIZE, false);
        return Err(fault);
    }
    let look = d.look();
    // a popover has no default, a button that is off has nothing to run, and a click on a row may have answered it all
    let Some(default) = case.default_button(&look).filter(|button| !look.tree.is_disabled_key(*button)) else { return Ok(false) };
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
        std::thread::sleep(Duration::from_millis(5));
        d.frames(2);
    }
    // Enter does that in the Timeline
    let renders = d.app().session.jobs.iter().skip(kept.jobs).any(|job| matches!(job.kind, JobKind::Preview | JobKind::AudioPreview));
    if !answered || !kept.restore(d) {
        d.stop_jobs();
        *d = case.launch(SIZE, false);
    }
    match (answered, renders) {
        (false, _) => Err(format!("does not press “{name}”")),
        (true, true) => Err("renders the previews too".to_owned()),
        (true, false) => Ok(true),
    }
}

/// Whether `spot` types over a folder or file: the new name would be one anywhere on this machine.
fn types_over_a_path(look: &Look, case: &Case, spot: &Spot) -> bool {
    let field = case.find(look).and_then(|dialog| spot.control(look, dialog)).filter(|_| !spot.typed.is_empty());
    field.and_then(|field| look.tree.value_of(field)).is_some_and(|text| text.contains(['/', '\\']))
}

/// The words on the button Enter runs in the open dialog.
fn default_name(d: &Laptop, case: &Case) -> Option<String> {
    let look = d.look();
    case.default_button(&look).map(|button| look.name(button).to_owned())
}

/// Clicks `spot` and types its text there, and closes the list a drop-down opened with Escape, which must leave the dialog
/// open.
fn click(d: &mut Laptop, case: &Case, spot: Option<&Spot>) -> Result<(), String> {
    let Some(spot) = spot else { return Ok(()) };
    let Some(at) = spot.place(d, case) else { return Err("was not pressed: that is not there when the dialog is opened again".to_owned()) };
    let before = lists(&d.look()).len();
    d.click_at(at);
    if spot.kinds.contains(&Kind::ComboBox) && lists(&d.look()).len() > before {
        d.press("Escape");
        if case.find(&d.look()).is_none() {
            return Err("closes the dialog with the list that is open in it".to_owned());
        }
    }
    if !spot.typed.is_empty() {
        d.ok("ui.type", json!({"text": spot.typed}));
        d.frames(2);
    }
    Ok(())
}

/// The dialogs whose first field of a kind keeps the Enter after some typing, and why.
const OWN_ENTER: [(&str, &str, &str); 1] = [("Export Preset Manager", TEXT, "it goes from the search to the presets it found")];

/// Enter does in every dialog what a click on its default button does.
pub fn enter_as_a_click(cases: &[Case]) -> Vec<String> {
    let compare = |case: &Case| -> Vec<String> {
        let (Some((_, entered)), Some((button, clicked))) = (answered(case, true), answered(case, false)) else { return Vec::new() };
        let apart = entered.iter().zip(&clicked).find(|(entered, clicked)| entered != clicked);
        apart.map(|(entered, clicked)| format!("{}: {}", case.name, differ(&button, entered, clicked))).into_iter().collect()
    };
    cases.iter().filter(|case| case.no_enter.is_none()).flat_map(|case| guarded(case.name, || compare(case))).collect()
}

/// Where the texts `entered` and `clicked` part.
fn differ(button: &str, entered: &str, clicked: &str) -> String {
    let same = entered.chars().zip(clicked.chars()).take_while(|(one, other)| one == other).count();
    let part = |text: &str| brief(&text.chars().skip(same.saturating_sub(20)).collect::<String>());
    format!("Enter leaves “{}”, a click on “{button}” “{}”", part(entered), part(clicked))
}

/// The default button of `case` and what the app shows and holds once it was pressed, with Enter or with a click. None when it
/// has no default button that is on.
fn answered(case: &Case, by_key: bool) -> Option<(String, Vec<String>)> {
    let mut d = case.launch(SIZE, false);
    case.open(&mut d, SIZE).unwrap_or_else(|why| panic!("{why}"));
    let look = d.look();
    let button = case.default_button(&look).filter(|button| !look.tree.is_disabled_key(*button))?;
    let name = look.name(button).to_owned();
    if by_key {
        d.press("Enter");
    } else {
        d.click_at(look.full(button).center());
        d.rest_pointer();
    }
    // the work it started comes to its end, but for a long export; a message is gone after some seconds, which the work may
    // take, so the last one counts
    let mut works = true;
    let mut message = String::new();
    for _ in 0..200 {
        let app = d.app();
        if !app.ui.status.is_empty() {
            message.clone_from(&app.ui.status);
        }
        d.frames(1);
        works = d.app().session.jobs.iter().any(|job| !job.progress.finished.load(Ordering::Relaxed));
        if !works {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    d.frames(4);
    let own = d.dir.path().to_string_lossy().into_owned();
    // each app has a folder of its own, and a JSON text doubles the backslashes of its name
    let hide = |text: &str| text.replace(&own.replace('\\', "\\\\"), "…").replace(&own, "…");
    let look = d.look();
    let words = |dialog: NodeKey| {
        let words = hide(&look.words(dialog).join(" / "));
        if works { without_numbers(&words) } else { words }
    };
    let dialogs: Vec<String> = look.dialogs().into_iter().map(|dialog| format!("{}: {}", look.name(dialog), words(dialog))).collect();
    let asked: Vec<String> = d.files.requests().into_iter().map(|request| format!("{} {:?}", request.purpose, request.file_name)).collect();
    let kept = Kept::of(&mut d);
    let (mut project, _) = d.document();
    forget_times(&mut project);
    let app = d.app();
    let behind = format!("page {}, project {}, unsaved: {}, {} steps to undo, {} jobs", kept.page, kept.project, app.session.is_dirty(), kept.undo, kept.jobs);
    let last = if app.ui.status.is_empty() { &message } else { &app.ui.status };
    let said = format!("the message {:?}", without_numbers(&hide(last)));
    let preferences = format!("the workspaces {:?} {}", dock::names(&app.workspaces), serde_json::to_string(&app.session.prefs).unwrap());
    let texts = [format!("the dialogs {dialogs:?}"), format!("the file windows {asked:?}"), behind, said, project.to_string(), preferences];
    Some((name, texts.map(|text| hide(&text)).into()))
}

/// `text` without its digits: how far a job is, or the time in a message, is another one at every start.
fn without_numbers(text: &str) -> String {
    text.chars().filter(|letter| !letter.is_ascii_digit()).collect()
}

/// Takes the times of the files out of a project: every start writes its files anew.
fn forget_times(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.remove("modified");
            fields.values_mut().for_each(forget_times);
        }
        Value::Array(items) => items.iter_mut().for_each(forget_times),
        _ => {}
    }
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

/// How a dialog is closed before Space is pressed.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// With Escape, while the focus went round its controls.
    Escape,
    /// With a click on its Cancel or Close.
    No,
    /// With a click on its default button.
    Yes,
}

impl Way {
    /// The window the dialog opens in. For the keys it is a whole workspace, where any panel may take one of them; for the
    /// clicks the Timeline alone, which is laid out much faster.
    fn window(self, case: &Case) -> Laptop {
        match self {
            Self::Escape => case.launch_in_a_workspace(SIZE),
            Self::No | Self::Yes => case.launch_over(PanelKind::Timeline, SIZE),
        }
    }
}

/// Space plays again after each dialog, whichever way it was closed; until then the Timeline's keys do nothing.
pub fn space_after(cases: &[Case]) -> Vec<String> {
    let each = |case: &Case| -> Vec<String> {
        let by_key: &[Way] = if case.no_escape.is_none() { &[Way::Escape] } else { &[] };
        let by_click: &[Way] = if case.no_enter.is_none() { &[Way::No, Way::Yes] } else { &[Way::No] };
        let in_one_window = |ways: &[Way]| -> Vec<String> {
            let Some(mut d) = ways.first().map(|way| way.window(case)) else { return Vec::new() };
            ways.iter().filter_map(|way| space(&mut d, case, *way).err().map(|fault| format!("{}: {fault}", case.name))).collect()
        };
        [by_key, by_click].into_iter().flat_map(in_one_window).collect()
    };
    cases.iter().filter(|case| case.no_space.is_none()).flat_map(|case| guarded(case.name, || each(case))).collect()
}

fn space(d: &mut Laptop, case: &Case, way: Way) -> Result<(), String> {
    d.ok("ui.set", json!({"focused": "Timeline"}));
    if case.open(d, SIZE).is_err() {
        *d = way.window(case);
        d.ok("ui.set", json!({"focused": "Timeline"}));
        case.open(d, SIZE)?;
    }
    let closed = match way {
        Way::Escape => {
            if let Some(key) = reaches_behind(d, case) {
                *d = way.window(case);
                return Err(format!("{key} changes the timeline behind it"));
            }
            d.press("Tab");
            d.press("Tab");
            d.press("Escape");
            if case.find(&d.look()).is_some() {
                return Err("Escape after Tab leaves it open".to_owned());
            }
            case.finish(d);
            "Escape"
        }
        Way::No => {
            if !case.leave(d) {
                return Err("a click on its Cancel or Close leaves it open".to_owned());
            }
            "a click on its Cancel or Close"
        }
        Way::Yes => {
            let look = d.look();
            let button = case.default_button(&look).filter(|button| !look.tree.is_disabled_key(*button) && case.way_out(&look) != Some(*button));
            let Some(button) = button else { return Ok(()) };
            d.click_at(look.full(button).center());
            d.frames(4);
            // what it does then may be another question, work that holds the keys, or a project with nothing to play
            let session = &d.app().session;
            let plays = session.active_sequence().is_some_and(|sequence| sequence.duration().0 > 0);
            let works = session.jobs.iter().any(|job| !job.progress.finished.load(Ordering::Relaxed));
            if !plays || works || !d.look().dialogs().is_empty() {
                d.stop_jobs();
                *d = way.window(case);
                return Ok(());
            }
            "a click on its default button"
        }
    };
    // the dialog it was opened from
    if !d.look().dialogs().is_empty() {
        d.press("Escape");
    }
    d.exec("playhead.set", json!({"time": 0}));
    d.press("Space");
    // a dialog about the clip in the Source monitor gives the keys back to that one, and the Export page plays no more
    // than the part it exports, which may be over
    let app = d.app();
    let playing = app.playback.playing || app.source_playback.clock.playing;
    if !playing && app.session.playhead().0 == 0 {
        return Err(format!("Space plays nothing once {closed} closed it"));
    }
    if playing {
        d.press("Space");
    }
    Ok(())
}

/// The first of some keys of the Timeline that works there while the open dialog holds the window.
fn reaches_behind(d: &mut Laptop, case: &Case) -> Option<&'static str> {
    if !case.is_modal(&d.look()) {
        return None;
    }
    let behind = |d: &mut Laptop| (d.document(), d.app().session.playhead());
    let before = behind(d);
    ["Delete", "Cmd+K", "ArrowRight"].into_iter().find(|key| {
        d.press(key);
        behind(d) != before
    })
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
