//! Pictures to look at before a release: the main window, every dialog, every panel, every tool and every pending operation
//! at the sizes of a 1366 × 768 laptop. They go to the folder `$NTM_PICTURES` names, each called after its command or tool and
//! its size. A dialog's own window is painted where it stands on the screen.

use std::panic::catch_unwind;
use std::path::{Path, PathBuf};

use egui::ViewportId;

use super::desk::Desk;
use super::openers::{asking, share};
use super::panels;
use super::report::{Report, folder, place};
use super::tools::{PENDING, begin, picture};
use super::tour::{Stop, tour};
use super::{LAPTOP, SCREENS, SMALL, Screen};
use crate::state::Tool;

/// The tests the dialogs of one size are shared out to, which run side by side.
const PARTS: usize = 4;

/// Frames a window of its own takes to come to its place, and the pictures in a dialog to be drawn.
const SETTLING: usize = 12;

/// The folder for the pictures, and whether there is a device to draw them with.
fn camera(screen: Screen) -> Option<PathBuf> {
    let folder = folder()?;
    if catch_unwind(|| desk(screen)).is_err() {
        eprintln!("skipping: no GPU adapter");
        return None;
    }
    Some(folder)
}

/// A desk that can be photographed.
fn desk(screen: Screen) -> Desk {
    Desk::build(screen, |builder| builder.wgpu_setup(crate::gpu_canvas::wgpu_setup()))
}

/// Saves what is on the screen as `name`.
fn save(desk: &mut Desk, folder: &Path, name: &str, report: &mut Report) {
    let plain: String = name.chars().map(|letter| if letter.is_ascii_alphanumeric() || " .-_@".contains(letter) { letter } else { '-' }).collect();
    let file = folder.join(format!("{plain} {}.png", desk.screen.name()));
    let saved = desk.app.render().and_then(|picture| picture.save(&file).map_err(|error| error.to_string()));
    match saved {
        Ok(()) => report.checked += 1,
        Err(error) => report.broken(name, &format!("no picture: {error}")),
    }
}

/// The dialog of `stop`, and once more scrolled to the last control that is out of view.
fn dialog(desk: &mut Desk, stop: &Stop<'_>, folder: &Path, report: &mut Report) {
    desk.frames(SETTLING);
    let viewport = desk.window_of(stop.front);
    let look = desk.rest(viewport);
    let name = format!("dialog {}", stop.opener.id);
    save(desk, folder, &name, report);
    let top = desk.part_of(stop.front, &look);
    let panel = look.parts.get(top).map_or(look.window, |part| part.shown);
    report.note(&name, &desk.screen, &format!("the dialog is at {}", place(desk.pictured(viewport, panel))));
    if let Some(last) = look.controls(top).into_iter().rfind(|part| !part.whole()) {
        desk.reveal(viewport, last.id);
        desk.rest(viewport);
        save(desk, folder, &format!("{name} scrolled"), report);
    }
}

fn dialogs(screen: Screen, part: usize) {
    let _gpu = photocraft_testkit::gpu_lock();
    let Some(folder) = camera(screen) else { return };
    let mut report = Report::new(format!("laptop_pictures_dialogs_{}_{part}", screen.name()));
    let openers = share(asking(desk(screen).state()), part, PARTS);
    let (_, frames) = tour(|| desk(screen), openers, usize::MAX, &mut report, |desk, stop, report| dialog(desk, stop, &folder, report));
    report.finish(frames);
}

fn tools(screen: Screen) {
    let _gpu = photocraft_testkit::gpu_lock();
    let Some(folder) = camera(screen) else { return };
    let mut report = Report::new(format!("laptop_pictures_tools_{}", screen.name()));
    let mut desk = desk(screen);
    picture(&mut desk, &mut report);
    for &tool in Tool::ALL.iter() {
        crate::tool_memory::select(desk.state(), tool);
        desk.rest(ViewportId::ROOT);
        save(&mut desk, &folder, &format!("tool {}", tool.id()), &mut report);
    }
    for pending in PENDING {
        if begin(&mut desk, pending, &mut report).is_some() {
            desk.rest(ViewportId::ROOT);
            save(&mut desk, &folder, &format!("pending {}", pending.name), &mut report);
        }
    }
    report.finish(desk.frames);
}

fn every_panel(screen: Screen) {
    let _gpu = photocraft_testkit::gpu_lock();
    let Some(folder) = camera(screen) else { return };
    let mut report = Report::new(format!("laptop_pictures_panels_{}", screen.name()));
    let mut desk = desk(screen);
    for panel in panels::all() {
        if panels::open(&mut desk, panel, &mut report).is_ok() {
            desk.frames(SETTLING);
            save(&mut desk, &folder, &format!("panel {}", panel.id), &mut report);
        }
    }
    report.finish(desk.frames);
}

#[test]
#[ignore = "saves pictures to look at"]
fn laptop_pictures_window() {
    let _gpu = photocraft_testkit::gpu_lock();
    let Some(folder) = camera(LAPTOP) else { return };
    let mut report = Report::new("laptop_pictures_window");
    let mut desk = desk(LAPTOP);
    picture(&mut desk, &mut report);
    for screen in SCREENS {
        desk.set_screen(screen);
        desk.frames(SETTLING);
        save(&mut desk, &folder, "window", &mut report);
    }
    report.finish(desk.frames);
}

/// One test for each share of the work.
macro_rules! shares {
    ($share:ident: $($name:ident $screen:ident $($part:literal)?),* $(,)?) => {
        $(#[test]
        #[ignore = "saves pictures to look at"]
        fn $name() {
            $share($screen $(, $part)?);
        })*
    };
}

shares! { dialogs:
    laptop_pictures_dialogs_1366_at_100_0 LAPTOP 0, laptop_pictures_dialogs_1366_at_100_1 LAPTOP 1,
    laptop_pictures_dialogs_1366_at_100_2 LAPTOP 2, laptop_pictures_dialogs_1366_at_100_3 LAPTOP 3,
    laptop_pictures_dialogs_1366_at_125_0 SMALL 0, laptop_pictures_dialogs_1366_at_125_1 SMALL 1,
    laptop_pictures_dialogs_1366_at_125_2 SMALL 2, laptop_pictures_dialogs_1366_at_125_3 SMALL 3,
}

shares! { tools:
    laptop_pictures_tools_1366_at_100 LAPTOP, laptop_pictures_tools_1366_at_125 SMALL,
}

shares! { every_panel:
    laptop_pictures_panels_1366_at_100 LAPTOP, laptop_pictures_panels_1366_at_125 SMALL,
}
