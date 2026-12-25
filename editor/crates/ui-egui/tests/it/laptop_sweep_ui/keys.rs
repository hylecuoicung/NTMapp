//! Enter runs the default button of every dialog and Escape leaves the dialog and the project as they were, whatever was
//! clicked in it last.

use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::Role as Kind;
use egui::{Pos2, pos2};
use serde_json::json;

use super::cases::{Case, default_button};
use super::look::{Look, is_control, is_row, is_text};
use super::{Laptop, SIZES, Size, guarded};
use crate::support::Drive;

const SIZE: Size = SIZES[0];

/// What is clicked in a dialog before the key is pressed: the first shown control of these kinds.
struct Spot {
    name: &'static str,
    kinds: &'static [Kind],
}

const SPOTS: [Spot; 7] = [
    Spot { name: "a number field", kinds: &[Kind::SpinButton] },
    Spot { name: "a text field", kinds: &[Kind::TextInput, Kind::SearchInput] },
    Spot { name: "a slider", kinds: &[Kind::Slider] },
    Spot { name: "a row of a list", kinds: &[Kind::ListItem, Kind::ListBoxOption, Kind::TreeItem, Kind::Row] },
    Spot { name: "a box or switch", kinds: &[Kind::CheckBox, Kind::RadioButton, Kind::Switch] },
    Spot { name: "a drop-down list", kinds: &[Kind::ComboBox] },
    Spot { name: "an empty place", kinds: &[] },
];

impl Spot {
    fn place(&self, look: &Look, dialog: NodeKey) -> Option<Pos2> {
        let frame = look.full(dialog);
        let shown = |node: &NodeKey| look.shows(*node, frame) && !look.tree.is_disabled_key(*node);
        if self.kinds.is_empty() {
            return empty_place(look, dialog);
        }
        let of_kind = |node: &NodeKey| look.kind(*node).is_some_and(|kind| self.kinds.contains(&kind));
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

/// What a pressed button changes: the open dialogs, the words in the window, the files asked for, the project and the
/// work that runs.
#[derive(PartialEq)]
struct State {
    dialogs: Vec<String>,
    words: Vec<String>,
    asked: usize,
    kept: Kept,
}

/// The part of it that a dialog leaves behind.
#[derive(PartialEq)]
struct Kept {
    project: String,
    page: String,
    undo: usize,
    dirty: bool,
    jobs: usize,
}

impl State {
    fn of(d: &mut Laptop) -> Self {
        let look = d.look();
        let dialogs = look.dialogs().into_iter().map(|dialog| look.describe(dialog)).collect();
        let mut words = look.words();
        let asked = d.files.requests().len();
        let app = d.app();
        words.push(app.ui.status.clone());
        let (session, page) = (&app.session, format!("{:?}", app.ui.mode));
        let project = format!("{} {:?}", session.project.name, session.path);
        let kept = Kept { project, page, undo: session.history.undo.len(), dirty: session.is_dirty(), jobs: session.jobs.len() };
        Self { dialogs, words, asked, kept }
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
    let there = SPOTS.iter().filter(|spot| spot.place(&look, dialog).is_some()).map(Some);
    let mut faults = Vec::new();
    for spot in std::iter::once(None).chain(there) {
        let after = spot.map_or(String::new(), |spot| format!(" after a click on {}", spot.name));
        if case.no_escape.is_none() {
            faults.extend(escape(&mut d, case, spot).map(|fault| format!("{}: Escape{after} {fault}", case.name)));
        }
        if case.no_enter.is_none() {
            faults.extend(enter(&mut d, case, spot).map(|fault| format!("{}: Enter{after} {fault}", case.name)));
        }
    }
    faults
}

/// What is wrong with Escape after a click on `spot`.
fn escape(d: &mut Laptop, case: &Case, spot: Option<&Spot>) -> Option<String> {
    if let Err(why) = case.open(d, SIZE) {
        *d = case.launch(SIZE, false);
        return Some(format!("was not pressed: {why}"));
    }
    let before = d.document();
    let default = default_name(d, case);
    if let Some(fault) = click(d, case, spot) {
        *d = case.launch(SIZE, false);
        return Some(fault);
    }
    d.press("Escape");
    d.frames(3);
    // a page of a dialog that Escape turned back, as a new colour's in the list of colours, was left as well
    let left = case.find(&d.look()).is_none() || default_name(d, case) != default;
    let same = d.document() == before;
    if !left || !same {
        *d = case.launch(SIZE, false);
    }
    match (left, same) {
        (false, _) => Some("leaves it open".to_owned()),
        (true, false) => Some("closes it, but the project is not as it was".to_owned()),
        (true, true) => None,
    }
}

/// What is wrong with Enter after a click on `spot`.
fn enter(d: &mut Laptop, case: &Case, spot: Option<&Spot>) -> Option<String> {
    if let Err(why) = case.open(d, SIZE) {
        *d = case.launch(SIZE, false);
        return Some(format!("was not pressed: {why}"));
    }
    if let Some(fault) = click(d, case, spot) {
        *d = case.launch(SIZE, false);
        return Some(fault);
    }
    let look = d.look();
    // a popover has no default, a button that is off has nothing to run, and a click on a row may have answered it all
    let default = case.find(&look).and_then(|dialog| default_button(&look, dialog)).filter(|button| !look.tree.is_disabled_key(*button))?;
    let name = look.name(default).to_owned();
    let before = State::of(d);
    d.press("Enter");
    let mut after = State::of(d);
    for _ in 0..10 {
        if after != before {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        d.frames(2);
        after = State::of(d);
    }
    let nothing = after == before;
    if after.kept != before.kept || !after.dialogs.is_empty() {
        d.stop_jobs();
        *d = case.launch(SIZE, false);
    }
    nothing.then(|| format!("does not press “{name}”"))
}

/// The words on the button Enter runs in the open dialog.
fn default_name(d: &Laptop, case: &Case) -> Option<String> {
    let look = d.look();
    let button = case.find(&look).and_then(|dialog| default_button(&look, dialog))?;
    Some(look.name(button).to_owned())
}

/// Clicks `spot`, and closes the list a drop-down opened with Escape, which must leave the dialog open.
fn click(d: &mut Laptop, case: &Case, spot: Option<&Spot>) -> Option<String> {
    let spot = spot?;
    let look = d.look();
    let at = case.find(&look).and_then(|dialog| spot.place(&look, dialog))?;
    let lists = |look: &Look| look.nodes().iter().filter(|node| matches!(look.kind(**node), Some(Kind::ListBox | Kind::Menu))).count();
    let before = lists(&look);
    d.click_at(at);
    if spot.kinds.contains(&Kind::ComboBox) && lists(&d.look()) > before {
        d.press("Escape");
        if case.find(&d.look()).is_none() {
            return Some("closes the dialog with the list that is open in it".to_owned());
        }
    }
    None
}

/// After each dialog, left with Escape while the focus went round its controls, Space plays the sequence again.
pub fn space_after(cases: &[Case]) -> Vec<String> {
    cases.iter().flat_map(|case| guarded(case.name, || space(case).into_iter().collect())).collect()
}

fn space(case: &Case) -> Option<String> {
    let mut d = case.launch(SIZE, false);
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
    d.press("Space");
    (!d.app().playback.playing).then(|| format!("{}: Space does not play the sequence once it is closed", case.name))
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
