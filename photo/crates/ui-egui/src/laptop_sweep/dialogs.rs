//! Every dialog fits the screen of a small laptop: it lies inside the window, the buttons that answer it are whole and
//! free, and its other controls can be scrolled to.

use egui::accesskit::Role;
use egui::{Rect, ViewportId, vec2};

use super::desk::{Desk, Front};
use super::look::{CLOSE, Look, Part, Text};
use super::openers::{self, Opener, asking, running, share};
use super::report::{Report, place};
use super::tools::turned;
use super::tour::{Closed, Opened, Stop, open, tour};
use super::{SCREENS, SMALL, Screen, keys};

/// The tests the dialogs are shared out to, which run side by side.
const PARTS: usize = 12;

/// The tests the commands that ask nothing by their name are shared out to.
const PROMPT_PARTS: usize = 6;

/// Scenes a command is tried on whose name does not say that it asks something.
const PROMPT_TRIES: usize = 2;

/// Frames a window of its own may take to move and grow to its place.
const SETTLING: usize = 12;

/// Controls out of view that are scrolled to, one after the other, before the rest is taken to follow.
const TURNS: usize = 12;

/// Points one turn of the wheel scrolls by: less than the lowest panel shows of its content, so that nothing is jumped
/// over.
const WHEEL: f32 = 40.0;

/// Where on a dialog or panel the wheel turns, as parts of its height: a low panel has its fixed head in the middle.
const WHEEL_AT: [f32; 2] = [0.5, 0.8];

/// The least height of a list that a person can choose from, in points: two rows.
const LIST: f32 = 36.0;

/// Points the ink of a text may be higher than its place: accents and tails.
const TALLER: f32 = 4.0;

/// Points a window of its own may reach over the screen's free area: `window_fit` leaves one alone that hangs over by no
/// more, since a window's borders are empty space.
pub(super) const OVERHANG: f32 = 10.0;

/// What the buttons that answer a dialog are called, where they stand outside its footer. "Export…" is one too.
const ANSWERS: &[&str] = &["OK", "Cancel", "Close", "Done", "Save", "Open", "Apply", "Print", "Export", "Create", "Yes", "No"];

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
/// in view: as the keyboard does it, and with the wheel for what that leaves out. Tells the ones that never were.
pub(super) fn reach(desk: &mut Desk, viewport: ViewportId, subject: &str, first: &Look, top: usize, report: &mut Report) {
    let mut lost = by_keyboard(desk, viewport, first, top);
    if lost.is_empty() {
        return;
    }
    let (screen, panel) = (desk.screen, first.parts[top].shown);
    let left: Vec<String> = lost.iter().map(Part::title).collect();
    // A number field with the keyboard takes the wheel wherever the pointer is, and it counts then.
    desk.leave_field();
    for down in WHEEL_AT {
        let at = panel.center_top() + vec2(0.0, down * panel.height());
        for step in [vec2(0.0, WHEEL), vec2(0.0, -WHEEL)] {
            lost = turned(desk, viewport, at, step, lost);
        }
    }
    let wheeled = left.into_iter().filter(|title| !lost.iter().any(|part| part.title() == *title)).collect::<Vec<_>>();
    if !wheeled.is_empty() {
        report.note(subject, &screen, &format!("only the wheel brings it into view: {}", wheeled.join(", ")));
    }
    let last = desk.look(viewport);
    for part in lost {
        let now = last.find(part.id).map(|at| &last.parts[at]);
        let now = now.map_or_else(|| "it is gone".to_owned(), |now| format!("it ended at {}, in view {}", place(now.laid), place(now.shown)));
        report.part(subject, &screen, &part, &format!("it cannot be scrolled into view: {now}"));
    }
}

/// The controls of the dialog or panel at `top` that do not come into view as the keyboard goes to them.
fn by_keyboard(desk: &mut Desk, viewport: ViewportId, first: &Look, top: usize) -> Vec<Part> {
    let controls = first.controls(top);
    let mut hidden: Vec<Hidden> = controls.into_iter().filter(|part| !part.whole()).cloned().map(Hidden::new).collect();
    let mut lost = Vec::new();
    for _ in 0..TURNS {
        let Some(target) = hidden.last().map(|hidden| hidden.part.id) else { break };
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
            report.note(subject, &desk.screen, &format!("the text \"{words}\" is shortened at {}", place(text.laid)));
        }
        for other in texts[at + 1..].iter().filter(|other| other.overlaps(text)) {
            let over: String = other.words.chars().take(60).collect();
            report.fault(subject, &desk.screen, &format!("the text \"{over}\" {} is written over \"{words}\" {}", place(other.shown), place(text.shown)));
        }
    }
}

/// Checks the dialog `front` as it stands on the desk's screen.
fn fits_here(desk: &mut Desk, subject: &str, front: Front, report: &mut Report) {
    let screen = desk.screen;
    let viewport = desk.window_of(front);
    let look = desk.rest(viewport);
    let top = desk.part_of(front, &look);
    let Some(dialog) = look.parts.get(top) else { return report.fault(subject, &screen, "its window shows nothing") };
    if let Some(outer) = desk.outer(viewport) {
        if !screen.work().expand(OVERHANG).contains_rect(outer) {
            report.fault(subject, &screen, &format!("its own window {} reaches out of the screen's free area {}", place(outer), place(screen.work())));
        }
    } else if !look.window.expand(CLOSE).contains_rect(dialog.laid) {
        report.fault(subject, &screen, &format!("the dialog {} reaches out of the window {}", place(dialog.laid), place(look.window)));
    }
    if answers(&look, top).is_empty() && front != Front::Palette {
        report.fault(subject, &screen, "it has no button that answers it");
    }
    contents(desk, subject, viewport, &look, top, report);
}

/// Checks what the dialog at `top` of `look` holds: the buttons that answer it are whole and free, its texts can be read,
/// and the rest can be scrolled to. `look` is the window `viewport` at rest.
pub(super) fn contents(desk: &mut Desk, subject: &str, viewport: ViewportId, look: &Look, top: usize, report: &mut Report) {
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
    reach(desk, viewport, subject, look, top, report);
}

/// Tells the lists of the dialog or panel at `top` that show less of themselves than a person can choose from.
pub(super) fn lists(subject: &str, screen: &Screen, look: &Look, top: usize, report: &mut Report) {
    for list in look.below(top).iter().filter(|part| part.is_list() && part.shown.is_positive()) {
        if list.shown.height() < LIST && list.laid.height() > list.shown.height() + CLOSE {
            report.note(subject, screen, &format!("{} shows only {:.0} points of its {:.0}", list.title(), list.shown.height(), list.laid.height()));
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
    desk.clear();
    desk.set_screen(SCREENS[0]);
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
    let (_, frames) = tour(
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
    report.note("all", &SMALL, &format!("{asked} commands were run"));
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
