//! Every dialog fits the screen of a small laptop: it lies inside the window, the buttons that answer it are whole and
//! free, and its other controls can be scrolled to.

use std::collections::HashSet;

use egui::accesskit::{NodeId, Role};
use egui::{Key, Modifiers, Rect, ViewportId, vec2};

use super::desk::{Desk, Front};
use super::look::{CLOSE, Look, Part, Text};
use super::openers::{self, Opener, asking, running, share};
use super::report::{Report, place};
use super::tools::turned;
use super::tour::{Closed, Opened, Stop, open, tour};
use super::{LAPTOP, SCREENS, SMALL, Screen, keys};

/// The tests the dialogs are shared out to, which run side by side.
const PARTS: usize = 12;

/// The tests the commands that ask nothing by their name are shared out to.
const PROMPT_PARTS: usize = 6;

/// Scenes a command is tried on whose name does not say that it asks something.
const PROMPT_TRIES: usize = 2;

/// Frames a window of its own may take to move and grow to its place.
const SETTLING: usize = 12;

/// Points one turn of the wheel scrolls by: less than the lowest panel shows of its content, so that nothing is jumped
/// over.
const WHEEL: f32 = 40.0;

/// Where on a dialog or panel the wheel turns, as parts of its height: a low panel has its fixed head in the middle.
const WHEEL_AT: [f32; 2] = [0.5, 0.8];

/// The least height of a list that a person can choose from, in points: two rows.
const LIST: f32 = 36.0;

/// Letters of a shortened text, its "…" too, that say nothing any more.
const INITIALS: usize = 3;

/// The dialogs with texts shortened to so little, and why that is right there.
const SHORTENED: &[(&str, &str)] = &[("About, ", "the heading of the column that is sorted gives way to its arrow; the list Sort above names it in full")];

/// Points the ink of a text may be higher than its place: accents and tails.
const TALLER: f32 = 4.0;

/// Points a window of its own may reach over the screen's free area: `window_fit` leaves one alone that hangs over by no
/// more, since a window's borders are empty space.
pub(super) const OVERHANG: f32 = 10.0;

/// What the buttons that answer a dialog are called, where they stand outside its footer. "Export…" is one too.
const ANSWERS: &[&str] = &["OK", "Cancel", "Close", "Done", "Save", "Open", "Apply", "Print", "Export", "Create", "Run", "Yes", "No"];

/// The commands with "…" in their names that open no dialog, and why.
const OPENS_NONE: &[(&str, &str)] = &[
    ("image.duplicate", "it copies the document at once"),
    ("image.trap", "it traps at once"),
    ("layer.lockLayers", "it locks at once"),
    ("layer.newAdjustmentLayer.", "the layer is made at once; its settings are in the Properties panel"),
    ("layer.newFillLayer.gradient", "the layer is made at once; its settings are in the Properties panel"),
    ("layer.renameLayer", "the name is edited in its row of the Layers panel"),
    ("select.focusArea", "it selects at once"),
    ("type.resolveMissingFonts", "it resolves them at once"),
    ("file.import.wiaSupport", "scanners are asked for through Windows"),
    ("file.scripts.loadMultipleDicomFiles", "it says that it is not supported yet"),
];

/// The controls of a dialog or panel that were looked at before.
pub(super) type Known = HashSet<NodeId>;

/// The buttons that answer the dialog at `top`: the ones of its footer, and the ones elsewhere in it with an answer's
/// name.
pub(super) fn answers(look: &Look, top: usize) -> Vec<&Part> {
    let footer = |above: &Part| above.role == Role::Group && above.name == "Footer";
    let named = |part: &Part| matches!(part.role, Role::Button | Role::DefaultButton) && ANSWERS.contains(&part.name.trim_end_matches('…'));
    look.below(top).iter().filter(|part| part.is_control() && (named(part) || look.has_above(part, footer))).collect()
}

/// A control that was not whole in view at first.
pub(super) struct Hidden {
    pub(super) part: Part,
    /// Its end and its start were in view since.
    seen: (bool, bool),
}

impl Hidden {
    pub(super) fn new(part: Part) -> Self {
        Self { part, seen: (false, false) }
    }

    /// Whether it has been in view by now, all of it at once or one end after the other.
    pub(super) fn found(&mut self, look: &Look) -> bool {
        let Some(part) = look.find(self.part.id).map(|at| &look.parts[at]) else { return false };
        if part.shown.is_positive() {
            let (end, start) = part.cut();
            self.seen = (self.seen.0 || !end, self.seen.1 || !start);
        }
        part.whole() || self.seen == (true, true)
    }
}

/// Scrolls the dialog or panel at `top` of `first`, the look of the window `viewport`, until each of its controls has been
/// in view, the ones of `known` left out: as the keyboard does it, and with the wheel. Tells the ones that never were, and
/// the ones that only one of the two brings.
pub(super) fn reach(desk: &mut Desk, viewport: ViewportId, subject: &str, first: &Look, top: usize, known: &Known, report: &mut Report) {
    let hidden: Vec<Part> = first.controls(top).into_iter().filter(|part| !part.whole() && !known.contains(&part.id)).cloned().collect();
    if hidden.is_empty() {
        return;
    }
    let (screen, panel) = (desk.screen, first.parts[top].shown);
    let by_keyboard = by_keyboard(desk, viewport, hidden.clone());
    // A number field with the keyboard takes the wheel wherever the pointer is, and it counts then.
    desk.leave_field();
    let mut by_wheel = hidden;
    for down in WHEEL_AT {
        let at = panel.center_top() + vec2(0.0, down * panel.height());
        for step in [vec2(0.0, WHEEL), vec2(0.0, -WHEEL)] {
            by_wheel = turned(desk, viewport, at, step, by_wheel);
        }
    }
    let last = desk.look(viewport);
    for part in &by_keyboard {
        if by_wheel.iter().any(|lost| lost.id == part.id) {
            report.part(subject, &screen, part, &format!("it cannot be scrolled into view: {}", ended(&last, part)));
        } else {
            report.note(subject, &screen, &format!("only the wheel brings it into view: {}", part.title()));
        }
    }
    for part in by_wheel.iter().filter(|part| !by_keyboard.iter().any(|lost| lost.id == part.id)) {
        report.note(subject, &screen, &format!("the wheel does not bring it into view: {}", part.title()));
    }
}

/// Where `part` is in `look`, for a report.
pub(super) fn ended(look: &Look, part: &Part) -> String {
    let now = look.find(part.id).map(|at| &look.parts[at]);
    now.map_or_else(|| "it is gone".to_owned(), |now| format!("it ended at {}, in view {}", place(now.laid), place(now.shown)))
}

/// The ones of `hidden` that do not come into view as the keyboard goes to them.
fn by_keyboard(desk: &mut Desk, viewport: ViewportId, hidden: Vec<Part>) -> Vec<Part> {
    let mut hidden: Vec<Hidden> = hidden.into_iter().map(Hidden::new).collect();
    let mut lost = Vec::new();
    while let Some(target) = hidden.last().map(|hidden| hidden.part.id) {
        desk.reveal(viewport, target);
        let look = desk.rest(viewport);
        hidden.retain_mut(|hidden| !hidden.found(&look));
        if hidden.last().is_some_and(|hidden| hidden.part.id == target) {
            lost.extend(hidden.pop().map(|hidden| hidden.part));
        }
    }
    lost
}

/// The part `text` is all the words of.
fn holder<'a>(look: &'a Look, top: usize, text: &Text) -> Option<&'a Part> {
    let holds = |part: &&Part| part.name.trim() == text.words && part.laid.expand(CLOSE).contains(text.laid.min);
    look.below(top).iter().filter(holds).min_by(|a, b| a.laid.area().total_cmp(&b.laid.area()))
}

/// Tells the texts on `panel` that have too little room, are cut off, shortened or written over one another.
pub(super) fn texts(desk: &Desk, viewport: ViewportId, subject: &str, look: &Look, top: usize, panel: Rect, report: &mut Report) {
    let texts = desk.texts(viewport, panel);
    let in_field = |text: &Text| look.under(top, text.shown.center()).is_some_and(Part::is_field);
    // Where a view that scrolls ends in a control, its text ends there, too: whether it can be scrolled to is asked apart.
    let at_the_end = |text: &Text| look.under(top, text.shown.center()).is_some_and(|part| part.is_control() && !part.whole());
    // A shortened text ends in "…" where the name of its part goes on; "Browse…" is the whole name.
    let shortened = |text: &Text| text.words.ends_with('…') && !look.parts.iter().any(|part| part.name.trim() == text.words);
    for (at, text) in texts.iter().enumerate() {
        let words: String = text.words.chars().take(60).collect();
        // The last row a list has room for may stand in it in part.
        let in_row = |part: &Part| part.is_row() || look.has_above(part, Part::is_row);
        if let Some(part) = holder(look, top, text).filter(|part| text.laid.height() > part.laid.height() + TALLER && !in_row(part)) {
            let (needs, has) = (text.laid.height(), part.laid.height());
            report.fault(
                subject,
                &desk.screen,
                &format!("the text \"{words}\" needs a height of {needs:.0} points, its place at {} has {has:.0}", place(part.laid)),
            );
        }
        if text.cut() && !in_field(text) && !at_the_end(text) {
            report.fault(subject, &desk.screen, &format!("the text \"{words}\" is cut off: written at {}, in view {}", place(text.laid), place(text.shown)));
        } else if shortened(text) && !in_field(text) {
            let on = look.below(top).iter().rev().find(|part| part.shown.contains(text.shown.center())).map_or_else(|| "nothing".into(), Part::title);
            let said = format!("the text \"{words}\" is shortened at {}, on {on}", place(text.laid));
            let said_nothing = words.chars().count() <= INITIALS && !SHORTENED.iter().any(|(known, _)| subject.starts_with(known));
            if said_nothing { report.fault(subject, &desk.screen, &said) } else { report.note(subject, &desk.screen, &said) }
        }
        for other in texts[at + 1..].iter().filter(|other| other.overlaps(text)) {
            let over: String = other.words.chars().take(60).collect();
            report.fault(subject, &desk.screen, &format!("the text \"{over}\" {} is written over \"{words}\" {}", place(other.shown), place(text.shown)));
        }
    }
}

/// Checks the dialog `front` as it stands on the desk's screen.
fn fits_here(desk: &mut Desk, subject: &str, front: Front, report: &mut Report) {
    let viewport = desk.window_of(front);
    let look = desk.rest(viewport);
    let top = desk.part_of(front, &look);
    if look.parts.get(top).is_none() {
        return report.fault(subject, &desk.screen, "its window shows nothing");
    }
    if answers(&look, top).is_empty() && front != Front::Palette {
        report.fault(subject, &desk.screen, "it has no button that answers it");
    }
    as_it_stands(desk, subject, viewport, &look, top, &Known::new(), report);
}

/// Checks the dialog at `top` of `look`, the window `viewport` at rest: where it lies, and what it holds.
pub(super) fn as_it_stands(desk: &mut Desk, subject: &str, viewport: ViewportId, look: &Look, top: usize, known: &Known, report: &mut Report) {
    let screen = desk.screen;
    let dialog = &look.parts[top];
    if let Some(outer) = desk.outer(viewport) {
        if !screen.work().expand(OVERHANG).contains_rect(outer) {
            report.fault(subject, &screen, &format!("its own window {} reaches out of the screen's free area {}", place(outer), place(screen.work())));
        }
    } else if !look.window.expand(CLOSE).contains_rect(dialog.laid) {
        report.fault(subject, &screen, &format!("the dialog {} reaches out of the window {}", place(dialog.laid), place(look.window)));
    }
    contents(desk, subject, viewport, look, top, known, report);
}

/// Checks the dialog `over`, which came up over another one as `subject` says, and puts it away with Esc.
pub(super) fn asked(desk: &mut Desk, over: Front, subject: &str, report: &mut Report) {
    let viewport = desk.window_of(over);
    let look = desk.rest(viewport);
    let top = desk.part_of(over, &look);
    if look.parts.get(top).is_some() {
        as_it_stands(desk, subject, viewport, &look, top, &Known::new(), report);
    }
    report.checked += 1;
    desk.key(viewport, Key::Escape, Modifiers::NONE);
    desk.frames(2);
    if desk.is_open(over) {
        report.fault(subject, &desk.screen, "Esc does not close it");
    }
}

/// Checks what the dialog at `top` of `look` holds: the buttons that answer it are whole and free, its texts can be read,
/// and the rest can be scrolled to, but for the controls of `known`. `look` is the window `viewport` at rest.
pub(super) fn contents(desk: &mut Desk, subject: &str, viewport: ViewportId, look: &Look, top: usize, known: &Known, report: &mut Report) {
    let screen = desk.screen;
    let dialog = &look.parts[top];
    let answers = answers(look, top);
    for part in answers {
        if !part.whole() {
            report.part(subject, &screen, part, "a button that answers the dialog is not whole in view");
        } else if let Some(other) = look.covering(top, part) {
            report.part(subject, &screen, part, &format!("a button that answers the dialog lies under {}", other.title()));
        } else if viewport == ViewportId::ROOT && covered(desk, dialog, part) {
            report.part(subject, &screen, part, "a button that answers the dialog lies under something that is not the dialog's");
        }
    }
    texts(desk, viewport, subject, look, top, dialog.shown, report);
    lists(subject, &screen, look, top, report);
    reach(desk, viewport, subject, look, top, known, report);
}

/// Tells the lists of the dialog or panel at `top` that show less of themselves than a person can choose from.
pub(super) fn lists(subject: &str, screen: &Screen, look: &Look, top: usize, report: &mut Report) {
    for list in look.below(top).iter().filter(|part| part.is_list() && part.shown.is_positive()) {
        if list.shown.height() < LIST && list.laid.height() > list.shown.height() + CLOSE {
            report.note(subject, screen, &format!("{} shows only {:.0} points of its {:.0}", list.title(), list.shown.height(), list.laid.height()));
        }
    }
    // The controls in rows are not scrolled to one by one: a row that is in view has to show the ones it has.
    let whole = |part: &Part| part.shown.is_positive() && part.shown.height() >= part.laid.height() - CLOSE;
    for part in look.below(top).iter().filter(|part| part.is_control() && whole(part) && part.shown.width() < part.laid.width() - CLOSE) {
        if look.has_above(part, |above| above.is_row() && whole(above)) {
            report.note(subject, screen, &format!("{} at {} is cut at the side of its row, in view {}", part.title(), place(part.laid), place(part.shown)));
        }
    }
}

/// Whether a click on `part` in the main window goes to something in front of `dialog`.
fn covered(desk: &Desk, dialog: &Part, part: &Part) -> bool {
    let ctx = desk.ctx();
    let title = ctx.layer_id_at(dialog.shown.left_top() + vec2(12.0, 12.0));
    title.is_some() && ctx.layer_id_at(part.shown.center()) != title
}

/// Looks at the dialog `stop` opened on every screen, and leaves the desk on the first one.
pub(super) fn fits(desk: &mut Desk, stop: &Stop<'_>, report: &mut Report) {
    let subject = subject(stop.opener);
    let mut front = stop.front;
    for screen in SCREENS {
        if desk.window_of(front) == ViewportId::ROOT {
            desk.set_screen(screen);
        } else {
            // It takes its place on the screen as it opens.
            desk.clear();
            desk.set_screen(screen);
            let Opened::Dialog(again) = open(desk, stop.opener) else {
                report.fault(&subject, &screen, "it did not open a second time");
                break;
            };
            front = again;
            desk.frames(SETTLING);
        }
        desk.frames(1);
        if !desk.is_open(front) {
            report.fault(&subject, &screen, "it closed when the window took another size");
            break;
        }
        fits_here(desk, &subject, front, report);
    }
    afresh(desk, stop, report);
    desk.clear();
    desk.set_screen(SCREENS[0]);
}

/// A dialog of the main window only took another size so far: it has to open at one, too.
fn afresh(desk: &mut Desk, stop: &Stop<'_>, report: &mut Report) {
    desk.clear();
    desk.set_screen(LAPTOP);
    // What its command did before it asked is undone, so that the command is on again.
    desk.stage(stop.scene, report);
    let subject = subject(stop.opener);
    match open(desk, stop.opener) {
        Opened::Dialog(front) if desk.window_of(front) == ViewportId::ROOT => fits_here(desk, &subject, front, report),
        Opened::Dialog(_) => {}
        _ => report.fault(&subject, &LAPTOP, "it did not open afresh"),
    }
}

/// The command and its place in the menus, for a report.
pub(super) fn subject(opener: &Opener) -> String {
    format!("{} ({})", opener.id, opener.label)
}

/// Tells which commands that ask something never opened a dialog.
fn told_closed(closed: &[Closed], screen: &Screen, report: &mut Report) {
    for (opener, said) in closed {
        if OPENS_NONE.iter().any(|(id, _)| opener.id == *id || (id.ends_with('.') && opener.id.starts_with(id))) {
            continue;
        }
        match said {
            Some(said) => report.fault(&subject(opener), screen, &format!("it opened no dialog on any of the documents; it said: {said}")),
            None => report.fault(&subject(opener), screen, "it was enabled on none of the documents"),
        }
    }
}

fn every_dialog(part: usize) {
    let mut report = Report::new(format!("every_dialog_fits_{part:02}"));
    let openers = share(asking(Desk::new(SMALL).state()), part, PARTS);
    let (closed, frames) = tour(|| Desk::new(SMALL), openers, usize::MAX, &mut report, fits);
    told_closed(&closed, &SMALL, &mut report);
    report.finish(frames);
}

/// The commands whose names do not say that they ask: where one does, its prompt fits and answers like the others.
fn every_prompt(part: usize) {
    let mut report = Report::new(format!("every_prompt_fits_and_answers_{part:02}"));
    let openers = share(running(Desk::new(SMALL).state()), part, PROMPT_PARTS);
    let asked = openers.len();
    let (closed, frames) = tour(
        || Desk::new(SMALL),
        openers,
        PROMPT_TRIES,
        &mut report,
        |desk, stop, report| {
            report.note(&subject(stop.opener), &SMALL, &format!("it asks first, on {}", stop.scene.name));
            fits(desk, stop, report);
            keys::answers(desk, stop, report);
        },
    );
    let off: Vec<&str> = closed.iter().filter(|(_, said)| said.is_none()).map(|(opener, _)| opener.id.as_str()).collect();
    report.note("all", &SMALL, &format!("{} commands were run; on none of the documents were on: {}", asked - off.len(), off.join(", ")));
    report.finish(frames);
}

/// One test for each share of the work.
macro_rules! shares {
    ($share:ident: $($name:ident $part:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            $share($part);
        })*
    };
}

shares! { every_dialog:
    every_dialog_fits_00 0, every_dialog_fits_01 1, every_dialog_fits_02 2, every_dialog_fits_03 3,
    every_dialog_fits_04 4, every_dialog_fits_05 5, every_dialog_fits_06 6, every_dialog_fits_07 7,
    every_dialog_fits_08 8, every_dialog_fits_09 9, every_dialog_fits_10 10, every_dialog_fits_11 11,
}

shares! { every_prompt:
    every_prompt_fits_and_answers_00 0, every_prompt_fits_and_answers_01 1, every_prompt_fits_and_answers_02 2,
    every_prompt_fits_and_answers_03 3, every_prompt_fits_and_answers_04 4, every_prompt_fits_and_answers_05 5,
}

/// The shares together are the whole: a dialog no test opens would never be missed.
#[test]
fn the_shares_hold_every_command_once() {
    let mut desk = Desk::new(SMALL);
    let all = |openers: Vec<Opener>| openers.into_iter().map(|opener| opener.id).collect::<Vec<_>>();
    let commands = all(openers::asking(desk.state()));
    let mut shared: Vec<String> = (0..PARTS).flat_map(|part| all(share(openers::asking(desk.state()), part, PARTS))).collect();
    assert!(!commands.is_empty(), "the menus have commands that ask something");
    assert_eq!(commands.len(), shared.len());
    shared.retain(|id| !commands.contains(id));
    assert!(shared.is_empty(), "{shared:?}");
}
