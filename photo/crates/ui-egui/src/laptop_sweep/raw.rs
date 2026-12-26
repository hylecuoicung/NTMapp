//! The windows RAW Develop opens over itself: Save Images, Sync Settings and Copy Selected Edit Settings. They belong to the
//! workspace and not to the app's dialogs, so the rest of the sweep passes them by.

use egui::accesskit::{NodeId, Role};
use egui::{Key, Modifiers, ViewportId};
use serde_json::json;

use super::desk::{Desk, Front};
use super::dialogs::{Known, contents};
use super::keys::Touch;
use super::look::{CLOSE, Look, Part};
use super::openers::raw_photos;
use super::report::{Report, place};
use super::scenes::SCENES;
use super::{SCREENS, SMALL, Screen};
use crate::dialogs::camera_raw_ui;

/// Frames the workspace takes to open, and to come to its place in a window of its own.
const OPENING: usize = 12;

/// What a person did in the window before the key.
const TOUCHES: [Touch; 4] = [Touch::Nothing, Touch::Number, Touch::Choice, Touch::Tick];

/// Opens one of the windows from RAW Develop, which shows in the given window.
type Open = fn(&mut Desk, ViewportId);

/// The windows, the button Enter is for, and what opens them: a request of the control channel, which does what the
/// button does, or its keys.
const WINDOWS: &[(&str, &str, Open)] = &[
    ("Sync Settings", "OK", |desk, viewport| {
        desk.key(viewport, Key::A, Modifiers::CTRL.plus(Modifiers::COMMAND));
        desk.key(viewport, Key::S, Modifiers::ALT);
    }),
    ("Copy Selected Edit Settings", "Copy", |desk, viewport| desk.key(viewport, Key::C, Modifiers::CTRL.plus(Modifiers::COMMAND).plus(Modifiers::ALT))),
    ("Save Images", "Save", |desk, _| {
        let ctx = desk.ctx();
        let _reply = camera_raw_ui::menu(desk.state(), &ctx, "filter.cameraRaw", &json!({"ui": {"set": {"saveImages": true}}}));
    }),
];

/// RAW Develop with two photos, and the window it shows in.
fn develop(desk: &mut Desk, report: &mut Report) -> Option<(Front, ViewportId)> {
    desk.stage(&SCENES[0], report);
    if let Err(error) = raw_photos(desk.state()) {
        report.broken("RAW Develop", &format!("the photos do not open: {error}"));
        return None;
    }
    desk.frames(OPENING);
    let Some(front) = desk.front() else {
        report.broken("RAW Develop", "it did not open");
        return None;
    };
    Some((front, desk.window_of(front)))
}

/// The dialogs `look` shows.
fn dialogs(look: &Look) -> impl Iterator<Item = (usize, NodeId)> {
    let is_one = |(at, part): (usize, &Part)| (part.role == Role::Dialog && part.shown.is_positive()).then_some((at, part.id));
    look.parts.iter().enumerate().filter_map(is_one)
}

/// Opens the window `open` opens and gives its place in the look of `viewport`.
fn shown(desk: &mut Desk, viewport: ViewportId, open: Open) -> Option<(Look, usize)> {
    let before: Vec<NodeId> = dialogs(&desk.rest(viewport)).map(|(_, id)| id).collect();
    open(desk, viewport);
    let look = desk.rest(viewport);
    let top = dialogs(&look).find(|(_, id)| !before.contains(id)).map(|(at, _)| at)?;
    Some((look, top))
}

fn fits(desk: &mut Desk, screen: Screen, report: &mut Report) {
    desk.clear();
    desk.set_screen(screen);
    let Some((_, viewport)) = develop(desk, report) else { return };
    for &(name, _, open) in WINDOWS {
        let subject = format!("RAW Develop \u{25b8} {name}");
        let Some((look, top)) = shown(desk, viewport, open) else {
            report.fault(&subject, &screen, "it does not open");
            continue;
        };
        let window = &look.parts[top];
        if !look.window.expand(CLOSE).contains_rect(window.laid) {
            report.fault(&subject, &screen, &format!("it lies at {} and reaches out of the window {}", place(window.laid), place(look.window)));
        }
        contents(desk, &subject, viewport, &look, top, &Known::new(), report);
        desk.key(viewport, Key::Escape, Modifiers::NONE);
        report.checked += 1;
    }
}

/// Enter runs the button of the window, unless it is disabled, and Esc puts it away; RAW Develop stays open behind it.
fn answers(desk: &mut Desk, (name, button, open): (&str, &str, Open), report: &mut Report) {
    let subject = format!("RAW Develop \u{25b8} {name}");
    let screen = desk.screen;
    let Some((front, viewport)) = develop(desk, report) else { return };
    for (key, what) in [(Key::Escape, "Esc does not close it"), (Key::Enter, "Enter does not confirm it")] {
        for touch in TOUCHES {
            let Some((look, top)) = shown(desk, viewport, open) else { return report.fault(&subject, &screen, "it does not open again") };
            let id = look.parts[top].id;
            if !touch.possible(&look, top) || !touch.apply(desk, viewport, &look, top) {
                desk.key(viewport, Key::Escape, Modifiers::NONE);
                desk.frames(2);
                continue;
            }
            let ready = desk.look(viewport);
            let keyboard = ready.focused().map_or_else(|| "nothing".to_owned(), Part::title);
            let confirming: Vec<&Part> =
                ready.find(id).map_or(Vec::new(), |at| ready.below(at).iter().filter(|part| part.is_control() && part.name == button).collect());
            if confirming.is_empty() {
                report.fault(&subject, &screen, &format!("it has no button {button}{}", touch.after()));
            }
            let answers = key == Key::Escape || confirming.iter().any(|part| part.enabled);
            desk.key(viewport, key, Modifiers::NONE);
            desk.frames(2);
            let gone = desk.look(viewport).find(id).is_none();
            if !desk.is_open(front) {
                let how = format!("{key:?}{} closes RAW Develop, with the keyboard on {keyboard}, able: {answers}, status: {}", touch.after(), desk.says());
                return report.fault(&subject, &screen, &how);
            }
            if gone != answers {
                let what = if answers { what } else { "Enter runs its button, which is disabled" };
                report.fault(&subject, &screen, &format!("{what}{}; the keyboard is on {keyboard}", touch.after()));
            }
            if desk.look(viewport).find(id).is_some() {
                desk.key(viewport, Key::Escape, Modifiers::NONE);
                desk.frames(2);
            }
        }
    }
}

#[test]
fn raw_develop_s_own_windows_fit() {
    let mut report = Report::new("raw_develop_s_own_windows_fit");
    let mut desk = Desk::new(SMALL);
    for screen in SCREENS {
        fits(&mut desk, screen, &mut report);
    }
    report.names("RAW Develop's own windows", &desk);
    report.finish(desk.frames);
}

#[test]
fn raw_develop_s_own_windows_answer() {
    let mut report = Report::new("raw_develop_s_own_windows_answer");
    let mut desk = Desk::new(SMALL);
    for &window in WINDOWS {
        answers(&mut desk, window, &mut report);
        report.checked += 1;
    }
    report.finish(desk.frames);
}

/// Each button of RAW Develop's footer answers a click, also in a frame its window draws twice.
#[test]
fn raw_develop_s_buttons_answer_in_a_frame_drawn_twice() {
    let mut report = Report::new("raw_develop_s_buttons_answer_in_a_frame_drawn_twice");
    let mut desk = Desk::new(SMALL);
    desk.draw_twice();
    for name in ["Open", "Done", "Save Settings\u{2026}", "Load Settings\u{2026}", "Cancel"] {
        let Some((front, viewport)) = develop(&mut desk, &mut report) else { break };
        let look = desk.rest(viewport);
        // The footer comes last.
        let button = look.parts.iter().rev().find(|part| part.is_control() && part.name == name && part.enabled && part.whole());
        let Some(button) = button else {
            report.fault("RAW Develop", &desk.screen, &format!("it has no button {name} to click"));
            continue;
        };
        let before = desk.handed_over();
        desk.click(viewport, button.shown.center());
        desk.frames(2);
        // Open, Done and Cancel put it away; Save Settings and Load Settings ask for a file.
        if desk.is_open(front) && desk.handed_over() == before {
            report.fault("RAW Develop", &desk.screen, &format!("a click on {name} does nothing"));
        }
        report.checked += 1;
    }
    report.finish(desk.frames);
}
