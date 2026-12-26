//! Opens one dialog after the other, each on the first documents its command is enabled on.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use egui::ViewportId;

use super::desk::{Desk, Front};
use super::dialogs::subject;
use super::names::coded;
use super::openers::Opener;
use super::report::Report;
use super::scenes::{SCENES, Scene};

/// Frames a dialog may take to open after its command.
const OPENING: usize = 12;

/// The most frames most of them take: a later one is noted.
const PROMPT: usize = 3;

/// From how many seconds on a dialog is named for the time it takes a test.
const LONG: u64 = 30;

/// The commands with "…" in their names that may be on where nothing is seen of them, and why.
const SILENT: &[(&str, &str)] = &[("layer.layerContentOptions", "it brings the Properties panel to the front, which is there already")];

/// What an opener did.
pub(super) enum Opened {
    /// A dialog of the app is in front.
    Dialog(Front),
    /// The system's file window or the browser was asked for: neither is the app's.
    Elsewhere,
    /// Neither, and what the command said.
    Nothing(String),
}

/// Runs `opener` and waits for what it opens.
pub(super) fn open(desk: &mut Desk, opener: &Opener) -> Opened {
    let before = desk.handed_over();
    let ctx = desk.ctx();
    let answer = opener.run(desk.state(), &ctx);
    for _ in 0..OPENING {
        desk.frames(1);
        if desk.front().is_some() {
            // A note over the dialog comes a frame after it.
            desk.frames(1);
            return desk.front().map_or_else(|| Opened::Nothing("the dialog closed by itself".into()), Opened::Dialog);
        }
    }
    if desk.handed_over() > before {
        return Opened::Elsewhere;
    }
    Opened::Nothing(answer.err().map_or_else(|| desk.says(), |error| crate::i18n::named(&error).into_owned()))
}

/// A dialog that is open, and how to open it again.
pub(super) struct Stop<'a> {
    pub(super) opener: &'a Opener,
    pub(super) scene: &'a Scene,
    pub(super) front: Front,
}

/// An opener that opened no dialog, and the last thing it said; `None` when it was never enabled.
pub(super) type Closed = (Opener, Option<String>);

/// Opens each of `openers` on a desk from `desks` and has `visit` look at its dialog. An opener is tried on `tries` of
/// the scenes it is enabled on until a dialog opens. Gives the openers that opened none, and the frames it took.
pub(super) fn tour(
    desks: impl Fn() -> Desk,
    openers: Vec<Opener>,
    tries: usize,
    report: &mut Report,
    mut visit: impl FnMut(&mut Desk, &Stop<'_>, &mut Report),
) -> (Vec<Closed>, usize) {
    let mut desk = desks();
    let mut frames = 0;
    let mut done = Vec::new();
    let mut left: Vec<(Opener, usize, Option<String>)> = openers.into_iter().map(|opener| (opener, 0, None)).collect();
    for scene in SCENES {
        if left.is_empty() {
            break;
        }
        desk.stage(scene, report);
        let mut clean = desk.kept();
        let mut next = Vec::new();
        for (opener, tried, said) in left {
            if desk.kept() != clean {
                desk.stage(scene, report);
                clean = desk.kept();
            }
            if !opener.enabled(desk.state()) {
                next.push((opener, tried, said));
                continue;
            }
            let started = Instant::now();
            // The line at the bottom may be an older command's.
            let ui = &mut desk.state().ui;
            ui.status.clear();
            ui.status_error = false;
            desk.frames(1);
            let before = desk.look(ViewportId::ROOT);
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                let since = desk.frames;
                let opened = open(&mut desk, &opener);
                // One of them is for a note over the dialog.
                let took = desk.frames - since - 1;
                if matches!(opened, Opened::Dialog(_)) && took > PROMPT {
                    report.note(&subject(&opener), &desk.screen, &format!("on {}, it opens {took} frames after its command", scene.name));
                }
                if let Opened::Nothing(said) = &opened {
                    if coded(said) {
                        report.fault(&subject(&opener), &desk.screen, &format!("on {}, it opens nothing and says: {said}", scene.name));
                    }
                    let same = desk.kept() == clean && said.is_empty() && desk.look(ViewportId::ROOT).same_places(&before);
                    if same && opener.label.ends_with('…') && !SILENT.iter().any(|(id, _)| opener.id == *id) {
                        report.fault(&subject(&opener), &desk.screen, &format!("on {}, it is on, and nothing opens, changes or is said", scene.name));
                    }
                    // A command that does its work without a dialog has nothing to say.
                    if same || !said.is_empty() {
                        let what = if same { "nothing opens and nothing changes" } else { "nothing opens" };
                        report.note(&subject(&opener), &desk.screen, &format!("on {}, {what}; it says: {said}", scene.name));
                    }
                }
                if let Opened::Dialog(front) = opened {
                    visit(&mut desk, &Stop { opener: &opener, scene, front }, report);
                }
                desk.clear();
                if desk.front().is_some() {
                    report.fault(&subject(&opener), &desk.screen, "it cannot be cancelled");
                }
                opened
            }));
            report.names(&subject(&opener), &desk);
            if started.elapsed().as_secs() >= LONG {
                report.note(&subject(&opener), &desk.screen, &format!("it took {} s, on {}", started.elapsed().as_secs(), scene.name));
            }
            match outcome {
                Ok(Opened::Dialog(_)) => report.checked += 1,
                Ok(Opened::Elsewhere) => {}
                Ok(Opened::Nothing(said)) if tried + 1 < tries => next.push((opener, tried + 1, Some(said))),
                Ok(Opened::Nothing(said)) => done.push((opener, Some(said))),
                Err(cause) => {
                    report.panicked(&format!("{} ({}, on {})", opener.id, opener.label, scene.name), &*cause);
                    frames += desk.frames;
                    desk = desks();
                    desk.stage(scene, report);
                    clean = desk.kept();
                }
            }
        }
        left = next;
    }
    done.extend(left.into_iter().map(|(opener, _, said)| (opener, said)));
    (done, frames + desk.frames)
}
