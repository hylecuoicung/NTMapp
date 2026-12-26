//! What a person types into a dialog is answered in plain words: a name, nothing at all, or a number that is 0 or far too
//! large. Enter then does it, or says what is wrong while the dialog is still there to put it right, and without a
//! command's or a parameter's name. An Enter that does nothing and says nothing is a note: in some dialogs a value is
//! still missing. One that works only at the second press is a fault, but in a search field: there the first goes to the
//! list that is searched.

use std::collections::BTreeSet;

use egui::accesskit::NodeId;
use egui::{Key, Modifiers, ViewportId, pos2};

use super::SMALL;
use super::desk::{Desk, Front};
use super::dialogs::{answers as footer, subject};
use super::keys::{able, told};
use super::lists::in_view;
use super::names::coded;
use super::openers::{asking, share, takes_enter};
use super::report::Report;
use super::tour::{Opened, Stop, open, tour};

/// The tests the dialogs are shared out to, for each kind of wrong value.
const PARTS: usize = 10;

/// Fields a person fills in one dialog.
const FIELDS: usize = 8;

/// How often Enter is pressed while a note over the dialog answers it.
const PRESSES: usize = 3;

/// The dialogs that close before what they start can fail, and why it fails here.
const FAILS: &[(&str, &str)] = &[
    ("JPEG Options (Save As)", "the tests have nothing that writes files"),
    ("RAW Develop (two raw photos opened)", "no camera wrote the test's photos, and it says that their white balance is a guess"),
    ("Raw Options (Open As)", "its file is only a name"),
    ("file.automate.mergeToHdrPro", "the documents of the tests are no exposures of one picture"),
    ("file.print", "printing is switched off in the tests"),
    ("file.printOneCopy", "printing is switched off in the tests"),
    ("image.analysis.placeScaleMarker", "the command finds only then that the bar does not fit the picture, and says so in plain words"),
];

/// The fields a value goes into.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fields {
    /// The ones for text.
    Texts,
    /// The ones for text that have none yet.
    Empty,
    Numbers,
}

/// A value for a dialog's fields, and how a report says it.
struct Typed {
    fields: Fields,
    text: &'static str,
    how: &'static str,
    /// The commands it is not tried on, and why.
    not: &'static [(&'static str, &'static str)],
}

/// OK is off in some dialogs until there is a name.
const NAME: Typed = Typed {
    fields: Fields::Empty,
    text: "Abc",
    how: "with a name in its empty fields",
    not: &[("file.export.dataSetsAsFiles", "it waits for a folder"), ("file.import.variableDataSets", "it waits for a file")],
};
const EMPTY: Typed = Typed { fields: Fields::Texts, text: "", how: "with its text fields empty", not: &[] };
const ZERO: Typed = Typed { fields: Fields::Numbers, text: "0", how: "with 0 in its number fields", not: &[] };
const HUGE: Typed = Typed {
    fields: Fields::Numbers,
    text: "99999999",
    how: "with 99999999 in its number fields",
    not: &[
        ("file.new", "it makes the largest document there is"),
        ("image.imageSize", "it makes the largest document there is"),
        ("image.canvasSize", "it makes the largest document there is"),
        ("file.automate.fitImage", "it makes the largest document there is"),
        ("file.automate.contactSheet", "it makes the largest document there is"),
        ("file.scripts.imageProcessor", "it makes the largest document there is"),
        ("layer.new.artboard", "it makes the largest document there is"),
        ("filter.sharpen.unsharpMask", "the largest radius takes minutes in a test"),
        ("filter.other.highPass", "the largest radius takes minutes in a test"),
    ],
};

/// Puts away with Enter what came up over the dialog `front`, and gives its words: a number out of range is told in a note
/// of its own as soon as the keyboard leaves the field.
fn noted(desk: &mut Desk, front: Front) -> BTreeSet<String> {
    let mut said = BTreeSet::new();
    for _ in 0..PRESSES {
        let Some(over) = desk.front().filter(|over| *over != front && desk.is_open(front)) else { break };
        let viewport = desk.window_of(over);
        said.extend(told(desk, viewport));
        desk.key(viewport, Key::Enter, Modifiers::NONE);
        desk.frames(2);
    }
    said
}

/// Fills the fields of the dialog of `stop` with `typed` and presses Enter.
fn answers(desk: &mut Desk, stop: &Stop<'_>, typed: &Typed, report: &mut Report) {
    let id = stop.opener.id.as_str();
    let subject = subject(stop.opener);
    if !takes_enter(id) {
        return report.note(&subject, &SMALL, "Enter was not pressed: it would change more than the documents of the tests");
    }
    if let Some((_, why)) = typed.not.iter().find(|(not, _)| *not == id) {
        return report.note(&subject, &SMALL, &format!("it was not tried {}: {why}", typed.how));
    }
    desk.stage(stop.scene, report);
    let Opened::Dialog(front) = open(desk, stop.opener) else { return report.fault(&subject, &SMALL, "it did not open again") };
    let viewport = desk.window_of(front);
    let look = desk.rest(viewport);
    let top = desk.part_of(front, &look);
    let fits = look.controls(top).into_iter().filter(|part| match typed.fields {
        Fields::Texts => part.is_field() && !part.numeric,
        Fields::Empty => part.is_field() && !part.numeric && part.value.is_empty(),
        Fields::Numbers => part.is_field() && part.numeric,
    });
    let mut fields: Vec<(NodeId, String)> = fits.map(|part| (part.id, part.title())).collect();
    if fields.is_empty() {
        return;
    }
    let past = fields.split_off(fields.len().min(FIELDS));
    if !past.is_empty() {
        report.note(&subject, &SMALL, &format!("{} more fields were left as they are {}", past.len(), typed.how));
    }
    let mut said = BTreeSet::new();
    let mut searched = false;
    for (id, title) in fields {
        // The keyboard goes to a field out of view, and the note about the one before comes over the dialog.
        let mut stands = in_view(desk, viewport, id);
        let note = noted(desk, front);
        if !note.is_empty() {
            said.extend(note);
            stands = in_view(desk, viewport, id);
        }
        let Some(part) = stands else {
            report.note(&subject, &SMALL, &format!("{title} was left as it is {}: it did not come into view", typed.how));
            continue;
        };
        let at = pos2(part.shown.min.x + 0.25 * part.shown.width(), part.shown.center().y);
        desk.click(viewport, at);
        let note = noted(desk, front);
        if !note.is_empty() {
            said.extend(note);
            desk.click(viewport, at);
        }
        desk.write(viewport, typed.text);
        searched = title.contains("\"Search");
    }
    said.extend(noted(desk, front));
    let before = told(desk, viewport);
    for _ in 0..PRESSES {
        desk.key(viewport, Key::Enter, Modifiers::NONE);
        desk.frames(2);
        // What was wrong is put right now, or the same note comes again.
        let note = noted(desk, front);
        if note.is_empty() {
            break;
        }
        said.extend(note);
    }
    let state = match desk.front() {
        Some(now) if now == front => "it stays",
        Some(_) => "another dialog comes up",
        None => "it closes",
    };
    let now = told(desk, if desk.front().is_some() { viewport } else { ViewportId::ROOT });
    let status = if desk.state().ui.status_error { desk.says() } else { String::new() };
    if desk.front().is_some() {
        said.extend(now.difference(&before).cloned());
    }
    said.insert(status.clone());
    said.remove("");
    let words = said.into_iter().collect::<Vec<_>>().join(" / ");
    let line = format!("Enter {}: {state}; it says: {words}", typed.how);
    if desk.front() == Some(front) && words.is_empty() && !searched && works_again(desk, front) {
        return report.fault(&subject, &SMALL, &format!("Enter {} works only when it is pressed twice", typed.how));
    }
    if coded(&words) {
        report.fault(&subject, &SMALL, &format!("{line} (a developer's words)"));
    } else if desk.front().is_none() && !status.is_empty() && !FAILS.iter().any(|(known, _)| *known == id) {
        report.fault(&subject, &SMALL, &format!("{line} (only once it is closed)"));
    } else {
        report.note(&subject, &SMALL, &line);
    }
}

/// Whether a second Enter closes the dialog `front`, which the first left as it was, or brings something up over it.
fn works_again(desk: &mut Desk, front: Front) -> bool {
    let viewport = desk.window_of(front);
    let look = desk.look(viewport);
    let top = desk.part_of(front, &look);
    let (ready, asked) = (able(&footer(&look, top)), desk.handed_over());
    desk.key(viewport, Key::Enter, Modifiers::NONE);
    desk.frames(2);
    ready && desk.front() != Some(front) && desk.handed_over() == asked
}

fn every_dialog(name: &str, typed: &Typed, part: usize) {
    let mut report = Report::new(format!("{name}_{part}"));
    let openers = share(asking(Desk::new(SMALL).state()), part, PARTS);
    let (_, frames) = tour(|| Desk::new(SMALL), openers, usize::MAX, &mut report, |desk, stop, report| answers(desk, stop, typed, report));
    report.finish(frames);
}

/// One test for each share of the work.
macro_rules! shares {
    ($typed:ident $what:literal: $($name:ident $part:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            every_dialog($what, &$typed, $part);
        })*
    };
}

shares! { NAME "names_are_answered":
    names_are_answered_0 0, names_are_answered_1 1, names_are_answered_2 2, names_are_answered_3 3,
    names_are_answered_4 4, names_are_answered_5 5, names_are_answered_6 6, names_are_answered_7 7,
    names_are_answered_8 8, names_are_answered_9 9,
}

shares! { EMPTY "empty_fields_are_answered":
    empty_fields_are_answered_0 0, empty_fields_are_answered_1 1, empty_fields_are_answered_2 2, empty_fields_are_answered_3 3,
    empty_fields_are_answered_4 4, empty_fields_are_answered_5 5, empty_fields_are_answered_6 6, empty_fields_are_answered_7 7,
    empty_fields_are_answered_8 8, empty_fields_are_answered_9 9,
}

shares! { ZERO "zeros_are_answered":
    zeros_are_answered_0 0, zeros_are_answered_1 1, zeros_are_answered_2 2, zeros_are_answered_3 3,
    zeros_are_answered_4 4, zeros_are_answered_5 5, zeros_are_answered_6 6, zeros_are_answered_7 7,
    zeros_are_answered_8 8, zeros_are_answered_9 9,
}

shares! { HUGE "huge_numbers_are_answered":
    huge_numbers_are_answered_0 0, huge_numbers_are_answered_1 1, huge_numbers_are_answered_2 2, huge_numbers_are_answered_3 3,
    huge_numbers_are_answered_4 4, huge_numbers_are_answered_5 5, huge_numbers_are_answered_6 6, huge_numbers_are_answered_7 7,
    huge_numbers_are_answered_8 8, huge_numbers_are_answered_9 9,
}
