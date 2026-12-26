//! Enter answers every dialog with its default button and Esc cancels it without a trace: untouched, and after a click
//! into a field, on a slider, on a list, on a check box, a radio button or a tab, or on an entry of a drop-down list.

use std::collections::HashSet;

use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, ViewportId, pos2};

use super::SMALL;
use super::desk::{Desk, Front, Kept};
use super::dialogs::{answers as buttons, subject};
use super::look::{Look, Part};
use super::names::coded;
use super::openers::{asking, share, takes_enter};
use super::report::Report;
use super::tour::{Opened, Stop, open, tour};

/// The tests the dialogs are shared out to, which run side by side.
const PARTS: usize = 16;

/// Where Enter does something else than confirm: the dialog's command, after which click (`None`: always), and what.
const ENTER_ELSE: &[(&str, Option<Touch>, &str)] = &[
    ("edit.findAndReplaceText", None, "it finds the next place, as in Photoshop, and the dialog stays"),
    ("edit.keyboardShortcuts", Some(Touch::Row), "it begins to change the shortcut of the command in the row"),
];

/// The dialogs whose confirming button is off until a person chose or typed something, after which click (`None`: always),
/// and what they wait for.
const WAITS: &[(&str, Option<Touch>, &str)] = &[
    ("Delete Crop Preset (Crop bar)", None, "a preset that is picked"),
    ("Divide Slice (Slice Select bar)", Some(Touch::Tick), "one of the two ways to divide it"),
    ("Merge Channels (Channels panel)", None, "a document for each of the channels"),
    ("file.export.dataSetsAsFiles", None, "a folder"),
    ("file.import.variableDataSets", None, "a file"),
    ("file.new", Some(Touch::Tab), "a preset of one's own on the tab Saved"),
    ("file.scripts.loadFilesIntoStack", None, "files"),
    ("file.scripts.statistics", None, "files"),
    ("view.newGuideLayout", Some(Touch::Tick), "columns, rows or a margin"),
    ("workspace.delete", None, "a workspace that is not the one in use"),
    ("workspace.new", None, "a name"),
];

/// The commands that have done something by the time they ask, and what: Esc cancels the question, not that.
const ASKS_LATE: &[(&str, &str)] = &[
    ("file.closeAll", "it brings each document it asks about to the front"),
    ("file.closeOthers", "it brings each document it asks about to the front"),
    ("layer.smartObjects.editContents", "the contents are open in a tab of their own"),
];

/// The dialogs that open a window of their own. The library runs every pass of such a window in one call and answers the
/// app once, where the main window's dialogs answer in each pass.
const OWN_WINDOW: [&str; 4] = ["RAW Develop (two raw photos opened)", "edit.preferences.general", "filter.cameraRaw", "filter.vanishingPoint"];

/// What the entries of an open drop-down list are.
const ENTRIES: &[Role] = &[Role::ListBoxOption, Role::MenuListOption, Role::MenuItem, Role::MenuItemRadio, Role::MenuItemCheckBox];

/// What a person did before the key: the keyboard may be in the control since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Touch {
    Nothing,
    Number,
    Text,
    Slider,
    Choice,
    Row,
    Tick,
    Radio,
    Tab,
}

impl Touch {
    pub(super) const ALL: [Touch; 9] =
        [Touch::Nothing, Touch::Number, Touch::Text, Touch::Slider, Touch::Choice, Touch::Row, Touch::Tick, Touch::Radio, Touch::Tab];

    /// For a report: "Esc does not close it" + this.
    pub(super) fn after(self) -> &'static str {
        match self {
            Touch::Nothing => "",
            Touch::Number => " after a click into a number field",
            Touch::Text => " after a click into a text field",
            Touch::Slider => " after a click on a slider",
            Touch::Choice => " after a pick from a drop-down list",
            Touch::Row => " after a click on a row of a list",
            Touch::Tick => " after a click on a check box",
            Touch::Radio => " after a click on a radio button",
            Touch::Tab => " after a click on a tab",
        }
    }

    /// Whether `part` is what a person clicks.
    fn is_on(self, part: &Part) -> bool {
        match self {
            Touch::Nothing => false,
            Touch::Number => part.is_field() && part.numeric,
            Touch::Text => matches!(part.role, Role::TextInput | Role::SearchInput) && !part.numeric,
            Touch::Slider => part.role == Role::Slider,
            Touch::Choice => part.role == Role::ComboBox,
            Touch::Row => part.is_row(),
            Touch::Tick => part.role == Role::CheckBox,
            Touch::Radio => part.role == Role::RadioButton,
            Touch::Tab => part.role == Role::Tab,
        }
    }

    /// Where on `part` the click lands: at a field's text, not at the arrows beside it.
    fn at(self, part: &Part) -> Pos2 {
        let share = match self {
            Touch::Number | Touch::Text => 0.25,
            Touch::Slider => 0.6,
            _ => 0.5,
        };
        pos2(part.shown.min.x + part.shown.width() * share, part.shown.center().y)
    }

    /// The part below `top` it is done on: the second one of its kind where there is one, since the first tab or radio
    /// button is often the chosen one already.
    fn target(self, look: &Look, top: usize) -> Option<&Part> {
        let mut fit = look.below(top).iter().filter(|part| self.is_on(part) && part.enabled && part.whole());
        let first = fit.next();
        if matches!(self, Touch::Radio | Touch::Tab) { fit.next().or(first) } else { first }
    }

    /// What it is done on below `top`, for a report.
    pub(super) fn on(self, look: &Look, top: usize) -> String {
        self.target(look, top).map(Part::title).unwrap_or_default()
    }

    /// Whether there is something below `top` it can be done on.
    pub(super) fn possible(self, look: &Look, top: usize) -> bool {
        self == Touch::Nothing || self.target(look, top).is_some()
    }

    /// Does it below `top`; `false` where that is not possible.
    pub(super) fn apply(self, desk: &mut Desk, viewport: ViewportId, look: &Look, top: usize) -> bool {
        if self == Touch::Nothing {
            return true;
        }
        let Some(part) = self.target(look, top) else { return false };
        desk.click(viewport, self.at(part));
        desk.frames(1);
        if self == Touch::Choice {
            let open = desk.rest(viewport);
            // The fonts are a tree, below buttons of its own.
            let mut offered = entries(&open, look, &[Role::TreeItem]);
            if offered.is_empty() {
                offered = entries(&open, look, ENTRIES);
                // An entry with "…" asks something first, in a dialog of its own.
                offered.retain(|entry| !entry.name.ends_with('…'));
            }
            let Some(entry) = offered.get(1).or(offered.first()) else {
                // A list left open would take the key that is to be tried.
                desk.key(viewport, Key::Escape, Modifiers::NONE);
                desk.frames(2);
                return false;
            };
            desk.click(viewport, entry.shown.center());
            desk.frames(2);
        }
        true
    }
}

/// The parts of the drop-down list that is open in `look` and was not in `closed`, the ones with one of `roles`.
fn entries<'a>(look: &'a Look, closed: &Look, roles: &[Role]) -> Vec<&'a Part> {
    look.parts.iter().filter(|part| roles.contains(&part.role) && closed.find(part.id).is_none() && part.enabled && part.whole()).collect()
}

/// A dialog that is open and waits for the key.
struct Begun {
    front: Front,
    viewport: ViewportId,
    before: Kept,
    look: Look,
}

/// Opens the dialog of `stop` afresh and does `touch` in it. `None` where it has nothing of the kind, or where the click
/// itself closed it or opened something else.
fn begin(desk: &mut Desk, stop: &Stop<'_>, touch: Touch, report: &mut Report) -> Option<Begun> {
    desk.clear();
    let before = desk.kept();
    let Opened::Dialog(front) = open(desk, stop.opener) else {
        report.fault(&subject(stop.opener), &desk.screen, &format!("it did not open again on {}", stop.scene.name));
        return None;
    };
    let viewport = desk.window_of(front);
    let look = desk.rest(viewport);
    let top = desk.part_of(front, &look);
    let done = touch.apply(desk, viewport, &look, top) && desk.front() == Some(front);
    done.then_some(Begun { front, viewport, before, look })
}

/// Presses `key` and lets the app answer.
fn press(desk: &mut Desk, viewport: ViewportId, key: Key) {
    desk.key(viewport, key, Modifiers::NONE);
    desk.frames(2);
}

/// Whether one of `answers` can confirm the dialog now. "Done" beside a button that does more, as in Print, only puts
/// the dialog away.
pub(super) fn able(answers: &[&Part]) -> bool {
    let confirming: Vec<&&Part> = answers.iter().filter(|part| !matches!(part.name.as_str(), "Cancel" | "Close")).collect();
    confirming.iter().any(|part| part.enabled && (part.name != "Done" || confirming.len() == 1))
}

/// Everything the window tells a person in words: where a refusal shows. Without "Preview 40 ms", which RAW Develop says
/// whenever a preview is done: it is no answer to a key.
pub(super) fn told(desk: &mut Desk, viewport: ViewportId) -> HashSet<String> {
    let words = [Role::Label, Role::Heading, Role::Paragraph, Role::Status, Role::Alert];
    let look = desk.look(viewport);
    let mut told: HashSet<String> = look.parts.into_iter().filter(|part| words.contains(&part.role)).map(|part| part.name).collect();
    told.retain(|text| !(text.starts_with("Preview ") && text.contains(" ms")));
    told.insert(desk.says());
    told
}

/// Esc closes the dialog at once and leaves everything as it was.
fn esc(desk: &mut Desk, begun: &Begun, touch: Touch, stop: &Stop<'_>, report: &mut Report) {
    let (screen, after, subject) = (desk.screen, touch.after(), &subject(stop.opener));
    press(desk, begun.viewport, Key::Escape);
    if desk.is_open(begun.front) && desk.front() != Some(begun.front) {
        report.note(subject, &screen, &format!("Esc asks first{after}"));
    } else if desk.is_open(begun.front) {
        press(desk, begun.viewport, Key::Escape);
        let what = if desk.is_open(begun.front) { "Esc does not close it" } else { "Esc closes it only when it is pressed twice" };
        report.fault(subject, &screen, &format!("{what}{after}"));
    } else if let Some(change) = begun.before.difference(&desk.kept())
        && !ASKS_LATE.iter().any(|(id, _)| stop.opener.id == *id)
    {
        report.fault(subject, &screen, &format!("Esc closes it{after}, but {change}"));
    }
}

/// Enter closes the dialog at once, brings up what follows it (another dialog or the system's file window), or leaves it
/// open and says why.
fn enter(desk: &mut Desk, begun: &Begun, touch: Touch, stop: &Stop<'_>, report: &mut Report) {
    let (screen, after, subject) = (desk.screen, touch.after(), &subject(stop.opener));
    let (open, before, handed) = (desk.popups(begun.viewport), told(desk, begun.viewport), desk.handed_over());
    press(desk, begun.viewport, Key::Enter);
    if desk.front() != Some(begun.front) || desk.handed_over() > handed {
        if desk.state().ui.status_error {
            let said = desk.says();
            let line = format!("Enter runs it{after}, and the app says: {said}");
            if coded(&said) { report.fault(subject, &screen, &line) } else { report.note(subject, &screen, &line) }
        }
        return;
    }
    let look = desk.look(begun.viewport);
    if desk.popups(begun.viewport).iter().any(|(id, _)| !open.iter().any(|(before, _)| before == id)) {
        return report.fault(subject, &screen, &format!("Enter opens a list or a menu instead of confirming{after}"));
    }
    let now = told(desk, begun.viewport);
    let new: Vec<&str> = now.difference(&before).map(String::as_str).collect();
    let answering = buttons(&look, desk.part_of(begun.front, &look));
    let states: Vec<String> = answering.iter().map(|part| format!("{} {}", part.title(), if part.enabled { "on" } else { "off" })).collect();
    let able = able(&answering);
    let keyboard = look.focused().map_or_else(|| "nothing".to_owned(), Part::title);
    press(desk, begun.viewport, Key::Enter);
    if desk.front() != Some(begun.front) {
        report.fault(subject, &screen, &format!("Enter confirms it only when it is pressed twice{after}"));
    } else if !able {
        let states = states.join(", ");
        let line = format!("Enter does nothing{after}; the button that confirms it is disabled; the keyboard is on {keyboard}; {states}");
        let waits = WAITS.iter().any(|(id, only, _)| stop.opener.id == *id && only.is_none_or(|only| only == touch));
        if waits { report.note(subject, &screen, &line) } else { report.fault(subject, &screen, &line) }
    } else if new.is_empty() {
        report.fault(subject, &screen, &format!("Enter does nothing{after}; the keyboard is on {keyboard}"));
    } else {
        report.note(subject, &screen, &format!("Enter leaves it open{after}; new in it: {}", new.join(" / ")));
    }
}

/// Whether the command `id` opens Preferences: each does at another page, and [`OWN_WINDOW`] names one of them.
fn opens_preferences(id: &str) -> bool {
    id.starts_with("edit.preferences.") || id == "file.export.exportPreferences"
}

/// Presses Esc and Enter in the dialog of `stop`, each after every kind of click there is something for in it.
pub(super) fn answers(desk: &mut Desk, stop: &Stop<'_>, report: &mut Report) {
    desk.stage(stop.scene, report);
    let Some(begun) = begin(desk, stop, Touch::Nothing, report) else { return };
    let id = stop.opener.id.as_str();
    if begun.viewport != ViewportId::ROOT && !OWN_WINDOW.contains(&id) && !opens_preferences(id) {
        report.fault(&subject(stop.opener), &desk.screen, "it opened a window of its own, and OWN_WINDOW does not name it");
    }
    let top = desk.part_of(begun.front, &begun.look);
    let touches: Vec<Touch> = Touch::ALL.into_iter().filter(|touch| touch.possible(&begun.look, top)).collect();
    esc(desk, &begun, Touch::Nothing, stop, report);
    let clean = begun.before;
    for &touch in &touches[1..] {
        if desk.kept() != clean {
            desk.stage(stop.scene, report);
        }
        if let Some(begun) = begin(desk, stop, touch, report) {
            esc(desk, &begun, touch, stop, report);
        }
    }
    if !takes_enter(id) {
        return;
    }
    let else_after = |touch: Touch| ENTER_ELSE.iter().any(|(known, after, _)| *known == id && after.is_none_or(|after| after == touch));
    for touch in touches.into_iter().filter(|&touch| !else_after(touch)) {
        desk.stage(stop.scene, report);
        if let Some(begun) = begin(desk, stop, touch, report) {
            enter(desk, &begun, touch, stop, report);
        }
    }
}

fn enter_and_esc(part: usize) {
    let mut report = Report::new(format!("enter_and_esc_{part:02}"));
    let openers = share(asking(Desk::new(SMALL).state()), part, PARTS);
    // The dialogs that never open are told by the tests of `dialogs`.
    let (_, frames) = tour(|| Desk::new(SMALL), openers, usize::MAX, &mut report, answers);
    report.finish(frames);
}

/// The key counts also in a frame the dialog's own window draws twice, because a photo was read or its preview came.
#[test]
fn enter_and_esc_in_a_frame_drawn_twice() {
    let mut report = Report::new("enter_and_esc_in_a_frame_drawn_twice");
    let mut openers = asking(Desk::new(SMALL).state());
    openers.retain(|opener| OWN_WINDOW.contains(&opener.id.as_str()));
    let desks = || {
        let desk = Desk::new(SMALL);
        desk.draw_twice();
        desk
    };
    let (_, frames) = tour(desks, openers, usize::MAX, &mut report, |desk, stop, report| {
        if desk.window_of(stop.front) == ViewportId::ROOT {
            report.fault(&subject(stop.opener), &desk.screen, "it opened in the main window");
        }
        answers(desk, stop, report);
    });
    if report.checked != OWN_WINDOW.len() {
        report.broken("the dialogs in a window of their own", "one of them did not open");
    }
    report.finish(frames);
}

/// One test for each share of the work.
macro_rules! shares {
    ($($name:ident $part:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            enter_and_esc($part);
        })*
    };
}

shares! {
    enter_and_esc_00 0, enter_and_esc_01 1, enter_and_esc_02 2, enter_and_esc_03 3,
    enter_and_esc_04 4, enter_and_esc_05 5, enter_and_esc_06 6, enter_and_esc_07 7,
    enter_and_esc_08 8, enter_and_esc_09 9, enter_and_esc_10 10, enter_and_esc_11 11,
    enter_and_esc_12 12, enter_and_esc_13 13, enter_and_esc_14 14, enter_and_esc_15 15,
}
