//! Tab goes round the controls of every dialog, each of them in view when it has the keyboard, and never leaves it.

use egui::accesskit::{NodeId, Role};
use egui::{Key, Modifiers};

use super::SMALL;
use super::desk::{Desk, Front};
use super::dialogs::subject;
use super::look::{Look, Part};
use super::openers::{asking, share};
use super::report::Report;
use super::tour::{Stop, tour};

/// The tests the dialogs are shared out to.
const PARTS: usize = 6;

/// The most stops of Tab in one dialog.
const STOPS: usize = 250;

/// What is one stop of Tab as a whole: the arrows go from one of its parts to the next.
const ONE_STOP: &[Role] = &[
    Role::RadioGroup,
    Role::TabList,
    Role::Toolbar,
    Role::ListBox,
    Role::List,
    Role::Tree,
    Role::TreeGrid,
    Role::Grid,
    Role::Table,
    Role::MenuBar,
    Role::ScrollBar,
];

/// The controls below `top` that Tab came to neither by themselves nor in a group.
fn missed(look: &Look, top: usize, stops: &[NodeId]) -> Vec<String> {
    let came = |part: &Part| stops.contains(&part.id);
    let in_group = |part: &Part| look.has_above(part, |above| ONE_STOP.contains(&above.role) || came(above));
    look.controls(top).into_iter().filter(|part| !came(part) && !in_group(part)).map(Part::title).collect()
}

/// Presses Tab in the dialog of `stop` until it has come round.
fn round(desk: &mut Desk, stop: &Stop<'_>, report: &mut Report) {
    let (subject, screen) = (subject(stop.opener), desk.screen);
    if matches!(stop.front, Front::Palette | Front::FindReplace) {
        return report.note(&subject, &screen, "Tab was not tried: a search has the arrows for what it finds, and a person works on beside this window");
    }
    let viewport = desk.window_of(stop.front);
    let mut stops: Vec<NodeId> = Vec::new();
    let mut hidden: Vec<String> = Vec::new();
    loop {
        desk.key(viewport, Key::Tab, Modifiers::NONE);
        desk.frames(1);
        if desk.front() != Some(stop.front) {
            return report.fault(&subject, &screen, &format!("Tab closes it after {} stops", stops.len()));
        }
        let look = desk.look(viewport);
        let top = desk.part_of(stop.front, &look);
        let Some(on) = look.focused() else {
            return report.fault(&subject, &screen, &format!("Tab puts the keyboard nowhere after {} stops", stops.len()));
        };
        if !look.below(top).iter().any(|part| part.id == on.id) && look.parts[top].id != on.id {
            return report.fault(&subject, &screen, &format!("Tab leaves it for {} after {} stops", on.title(), stops.len()));
        }
        if stops.contains(&on.id) || stops.len() == STOPS {
            if stops.len() == STOPS {
                report.fault(&subject, &screen, &format!("Tab does not come round in {STOPS} stops"));
            }
            if let Some(back) = stops.iter().position(|stop| *stop == on.id).filter(|back| *back > 0) {
                report.note(&subject, &screen, &format!("Tab comes back to {}, stop {} of {}, and not to the first", on.title(), back + 1, stops.len()));
            }
            for part in missed(&look, top, &stops) {
                report.note(&subject, &screen, &format!("Tab does not come to {part}"));
            }
            for part in hidden {
                report.note(&subject, &screen, &format!("Tab comes to {part}, which is not in view"));
            }
            return;
        }
        if !on.shown.is_positive() {
            hidden.push(on.title());
        }
        stops.push(on.id);
    }
}

fn every_dialog(part: usize) {
    let mut report = Report::new(format!("tab_goes_round_{part}"));
    let openers = share(asking(Desk::new(SMALL).state()), part, PARTS);
    let (_, frames) = tour(|| Desk::new(SMALL), openers, usize::MAX, &mut report, round);
    report.finish(frames);
}

/// One test for each share of the work.
macro_rules! shares {
    ($($name:ident $part:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            every_dialog($part);
        })*
    };
}

shares! { tab_goes_round_0 0, tab_goes_round_1 1, tab_goes_round_2 2, tab_goes_round_3 3, tab_goes_round_4 4, tab_goes_round_5 5 }
