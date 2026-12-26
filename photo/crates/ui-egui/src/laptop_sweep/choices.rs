//! What a dialog shows after a person's choice fits like what it opened with. Each of its check boxes, switches, radio
//! buttons, tabs and folded sections is clicked once and each entry of its drop-down lists is picked once, the lists
//! themselves are checked, and the dialog is looked at after each choice. So is a dialog one of its buttons brings up.

use std::collections::HashSet;

use egui::accesskit::{NodeId, Role};
use egui::{ViewportId, vec2};

use super::SMALL;
use super::desk::{Desk, Front};
use super::dialogs::{Known, answers, as_it_stands, asked, subject};
use super::lists::{self, Before, in_view};
use super::look::{Look, Part};
use super::openers::{Opener, asking, share};
use super::panels;
use super::report::Report;
use super::tools::turned;
use super::tour::{Opened, Stop, open, tour};

/// The tests the dialogs are shared out to, which run side by side.
const PARTS: usize = 28;

/// Choices tried in one dialog.
const MOST: usize = 60;

/// The dialog with a test of its own, and the choices tried in it: each takes seconds.
const RAW: (&str, usize) = ("filter.cameraRaw", 30);

/// Entries tried of one drop-down list. A longer one lists names of one kind (blend modes, fonts, profiles, presets):
/// two of them stand for the others.
const ENTRIES: usize = 12;

/// How often a dialog that a choice closes is opened again to go on.
const AGAIN: usize = 4;

/// Points of a wheel's turn in a list.
const WHEEL: f32 = 100.0;

/// Finds what is looked at: its window, how that looks at rest, and its place in it. `None` once it is closed.
pub(super) type Place<'a> = &'a mut dyn FnMut(&mut Desk) -> Option<(ViewportId, Look, usize)>;

/// Looks at a dialog or a panel that stands at a place of a window's look, but for the controls that were in view before.
type Check = fn(&mut Desk, &str, ViewportId, &Look, usize, &Known, &mut Report);

/// How a round through the choices ended.
pub(super) enum Ended {
    /// There are no more.
    Done,
    /// This one closed what they stand in.
    Closed(String),
}

/// A person who tries every choice of one dialog or panel.
pub(super) struct Round<'a> {
    subject: &'a str,
    check: Check,
    /// The controls that were used.
    used: HashSet<NodeId>,
    /// The controls that were looked at.
    known: Known,
    /// What was told.
    told: HashSet<String>,
    /// Choices it makes, and the ones that are left.
    most: usize,
    left: usize,
    in_panel: bool,
}

/// The one of `look`'s controls below `top` to use next. Tabs come last: each brings controls of its own. The ones `in_panel`
/// that have a panel's name bring another panel to the front.
fn next<'a>(look: &'a Look, top: usize, used: &HashSet<NodeId>, in_panel: bool) -> Option<&'a Part> {
    let answering: Vec<NodeId> = answers(look, top).into_iter().map(|part| part.id).collect();
    let ticks = |part: &Part| matches!(part.role, Role::CheckBox | Role::Switch) || (part.role == Role::RadioButton && !part.on) || part.toggles;
    let folded = |part: &Part| part.folded && !lists::opens(part);
    let asks = |part: &Part| part.role == Role::ColorWell || (part.role == Role::Button && part.name.ends_with('…') && !answering.contains(&part.id));
    let another = |part: &Part| in_panel && panels::all().any(|panel| (panel.label)() == part.name);
    let tab = |part: &Part| part.role == Role::Tab && !part.on && !another(part);
    let kinds: [&dyn Fn(&Part) -> bool; 5] = [&ticks, &folded, &lists::opens, &asks, &tab];
    let free: Vec<&Part> = look.controls(top).into_iter().filter(|part| !used.contains(&part.id)).collect();
    kinds.into_iter().find_map(|kind| free.iter().copied().find(|&part| kind(part)))
}

impl<'a> Round<'a> {
    pub(super) fn new(subject: &'a str, check: Check) -> Self {
        Self { subject, check, used: HashSet::new(), known: Known::new(), told: HashSet::new(), most: MOST, left: MOST, in_panel: false }
    }

    /// [`new`](Self::new) for a panel, whose group has a tab for each of its panels.
    pub(super) fn in_a_panel(subject: &'a str, check: Check) -> Self {
        Self { in_panel: true, ..Self::new(subject, check) }
    }

    /// Looks at what `place` finds after a choice, and tells what was not told before. `false` when it is closed.
    fn look(&mut self, desk: &mut Desk, place: Place<'_>, after: &str, report: &mut Report) -> bool {
        let Some((viewport, look, top)) = place(desk) else { return false };
        let mut found = Report::new("");
        (self.check)(desk, self.subject, viewport, &look, top, &self.known, &mut found);
        self.known.extend(look.controls(top).iter().map(|part| part.id));
        report.checked += 1;
        report.add(found, &mut self.told, after);
        true
    }

    /// Makes every choice there is.
    pub(super) fn run(&mut self, desk: &mut Desk, place: Place<'_>, report: &mut Report) -> Ended {
        // What it opened with is a matter of other tests.
        let Some((viewport, look, top)) = place(desk) else { return Ended::Closed("before the first choice".into()) };
        self.known.extend(look.controls(top).iter().map(|part| part.id));
        let mut first = Report::new("");
        (self.check)(desk, self.subject, viewport, &look, top, &self.known, &mut first);
        self.told.extend(first.lines());
        loop {
            let Some((viewport, look, top)) = place(desk) else { return Ended::Closed("by itself".into()) };
            let Some(part) = next(&look, top, &self.used, self.in_panel).cloned() else { return Ended::Done };
            self.used.insert(part.id);
            if self.left == 0 {
                report.note(self.subject, &desk.screen, &format!("it has more to choose than the {} choices that were made", self.most));
                return Ended::Done;
            }
            let title = part.title();
            if lists::opens(&part) {
                if let Some(by) = self.picks(desk, place, viewport, &part, report) {
                    return Ended::Closed(by);
                }
                continue;
            }
            self.left -= 1;
            // What cannot be brought into view is told by the look that first showed it.
            let Some(part) = in_view(desk, viewport, part.id) else { continue };
            let front = desk.front();
            let before = Before::of(desk, viewport);
            desk.click(viewport, part.shown.center());
            // Some buttons that fold something out show it in a box over the dialog.
            if let Some(opened) = before.opened(desk) {
                lists::judge(desk, &format!("{} \u{25b8} {title}", self.subject), &opened, report);
            }
            desk.point_away(viewport);
            if let Some(over) = desk.front().filter(|over| Some(*over) != front) {
                let under = front.filter(|under| desk.is_open(*under));
                asked(desk, over, &format!("{} \u{25b8} {title}", self.subject), report);
                if under.is_some_and(|under| !desk.is_open(under)) {
                    report.fault(self.subject, &desk.screen, &format!("one Esc closes it together with what a click on {title} brings up"));
                }
            }
            let after = format!("after a click on {title}");
            if !self.look(desk, place, &after, report) {
                return Ended::Closed(after);
            }
        }
    }

    /// Checks what `part` of the window `viewport` opens and picks each entry of a drop-down list. Gives the pick that
    /// closed the dialog.
    fn picks(&mut self, desk: &mut Desk, place: Place<'_>, viewport: ViewportId, part: &Part, report: &mut Report) -> Option<String> {
        self.left = self.left.saturating_sub(1);
        let opened = lists::check(desk, viewport, self.subject, part, report);
        desk.point_away(viewport);
        let title = part.title();
        if place(desk).is_none() {
            report.fault(self.subject, &desk.screen, &format!("Esc closes it together with the list of {title}"));
            return Some(format!("after Esc in the list of {title}"));
        }
        // A menu's rows are commands, and an entry with "…" asks something first.
        let picked = |entry: &Part| matches!(entry.role, Role::ListBoxOption | Role::MenuListOption | Role::MenuItemRadio) && !entry.name.ends_with('…');
        let names: Vec<String> = opened?.entries.into_iter().filter(picked).map(|entry| entry.name).collect();
        let tried: Vec<usize> = if names.len() > ENTRIES { vec![1, names.len() - 1] } else { (0..names.len()).collect() };
        for at in tried {
            let Some(again) = lists::open(desk, viewport, part.id) else {
                // The entry before took the list away or switched it off.
                report.note(self.subject, &desk.screen, &format!("{title} does not open again; \"{}\" and what follows were not picked", names[at]));
                break;
            };
            let Some(entry) = again.entries.iter().find(|entry| entry.name == names[at]).cloned() else {
                report.note(self.subject, &desk.screen, &format!("\"{}\" was not picked: {title} does not offer it again", names[at]));
                lists::put_away(desk, &again);
                continue;
            };
            let middle = again.look.parts[again.top].shown.center();
            for step in [vec2(0.0, -WHEEL), vec2(0.0, WHEEL)] {
                turned(desk, again.viewport, middle, step, vec![entry.clone()]);
            }
            let look = desk.look(again.viewport);
            let Some(shown) = look.find(entry.id).map(|at| look.parts[at].shown).filter(|shown| shown.is_positive()) else {
                report.note(self.subject, &desk.screen, &format!("\"{}\" was not picked: it is not in view in {title}", names[at]));
                lists::put_away(desk, &again);
                continue;
            };
            desk.click(again.viewport, shown.center());
            desk.point_away(viewport);
            self.left = self.left.saturating_sub(1);
            let after = format!("after the pick of \"{}\" in {title}", names[at]);
            if !self.look(desk, place, &after, report) {
                return Some(after);
            }
            let look = desk.look(viewport);
            if let Some(now) = look.find(part.id).map(|at| &look.parts[at]).filter(|now| now.value != names[at] && now.name != names[at]) {
                report.note(self.subject, &desk.screen, &format!("{after}, it shows \"{}\"", now.value));
            }
        }
        None
    }
}

/// The dialog `front` once more, without what came up over it.
fn in_front(desk: &mut Desk, front: Front) -> Option<(ViewportId, Look, usize)> {
    for _ in 0..3 {
        match desk.front().filter(|over| *over != front) {
            Some(over) if desk.is_open(front) => desk.cancel(over),
            _ => break,
        }
    }
    if !desk.is_open(front) {
        return None;
    }
    let viewport = desk.window_of(front);
    let look = desk.rest(viewport);
    let top = desk.part_of(front, &look);
    look.parts.get(top)?;
    Some((viewport, look, top))
}

/// Tries every choice of the dialog of `stop`.
fn tried(desk: &mut Desk, stop: &Stop<'_>, report: &mut Report) {
    let subject = subject(stop.opener);
    let most = if stop.opener.id == RAW.0 { RAW.1 } else { MOST };
    let mut round = Round { most, left: most, ..Round::new(&subject, as_it_stands) };
    let mut front = stop.front;
    for _ in 0..AGAIN {
        let Ended::Closed(by) = round.run(desk, &mut |desk: &mut Desk| in_front(desk, front), report) else { return };
        report.note(&subject, &desk.screen, &format!("it closes {by}"));
        desk.stage(stop.scene, report);
        let Opened::Dialog(again) = open(desk, stop.opener) else {
            return report.fault(&subject, &desk.screen, "it did not open again");
        };
        front = again;
    }
    report.note(&subject, &desk.screen, &format!("it closed {AGAIN} times; the choices after that were not made"));
}

fn every_choice(name: String, openers: Vec<Opener>) {
    let mut report = Report::new(name);
    // The dialogs that never open are told by the tests of `dialogs`.
    let (_, frames) = tour(|| Desk::new(SMALL), openers, usize::MAX, &mut report, tried);
    report.finish(frames);
}

fn every_share(part: usize) {
    let openers = share(asking(Desk::new(SMALL).state()), part, PARTS);
    every_choice(format!("every_choice_fits_{part:02}"), openers.into_iter().filter(|opener| opener.id != RAW.0).collect());
}

#[test]
fn every_choice_fits_in_raw_develop() {
    let openers = asking(Desk::new(SMALL).state());
    every_choice("every_choice_fits_in_raw_develop".to_owned(), openers.into_iter().filter(|opener| opener.id == RAW.0).collect());
}

/// One test for each share of the work.
macro_rules! shares {
    ($($name:ident $part:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            every_share($part);
        })*
    };
}

shares! {
    every_choice_fits_00 0, every_choice_fits_01 1, every_choice_fits_02 2, every_choice_fits_03 3, every_choice_fits_04 4,
    every_choice_fits_05 5, every_choice_fits_06 6, every_choice_fits_07 7, every_choice_fits_08 8, every_choice_fits_09 9,
    every_choice_fits_10 10, every_choice_fits_11 11, every_choice_fits_12 12, every_choice_fits_13 13, every_choice_fits_14 14,
    every_choice_fits_15 15, every_choice_fits_16 16, every_choice_fits_17 17, every_choice_fits_18 18, every_choice_fits_19 19,
    every_choice_fits_20 20, every_choice_fits_21 21, every_choice_fits_22 22, every_choice_fits_23 23, every_choice_fits_24 24,
    every_choice_fits_25 25, every_choice_fits_26 26, every_choice_fits_27 27,
}
