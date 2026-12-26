//! The laptop sweep: opens every dialog and takes every tool at the window sizes of small laptops, and checks that each
//! button is on the screen and that Enter and Esc answer. It drives the whole app through its accessibility tree, a
//! person's mouse and a person's keyboard, so a new menu command or tool is swept without a line here.
//!
//! - [`dialogs`]: each dialog lies inside the window, the buttons that answer it are in view, and everything else in it
//!   can be scrolled to.
//! - [`choices`]: that holds after each choice in it, too: a tick, a tab, a section folded out, an entry of a drop-down
//!   list, and for the dialogs its buttons bring up.
//! - [`keys`]: Enter answers each dialog with its default button and Esc cancels it without a trace, untouched and after
//!   a click into a field, on a slider, on a list, and in a frame the dialog's own window draws twice.
//! - [`tab`]: Tab goes round the controls of each dialog and does not leave it.
//! - [`values`]: Enter after a name, an empty field, a 0 or a number far too large does it or says what is wrong.
//! - [`raw`]: the same for the windows RAW Develop opens over itself, which are not dialogs of the app's.
//! - [`tools`]: each tool's options bar and the toolbar can be reached, the Layers panel shows a layer, and what a tool
//!   leaves pending (a crop, a transform, a path) shows its Apply and Cancel and obeys Enter and Esc.
//! - [`menus`]: each menu and submenu lies inside the window and can be scrolled to its last command.
//! - [`context`]: so does each menu under the right button, on the canvas, on a tool's button and in the panels.
//! - [`lists`]: so does what a click opens over a dialog, a panel or an options bar.
//! - [`panels`]: each panel opens inside the window, and its controls and its menu can be scrolled to.
//! - [`properties`]: so can the controls of the Properties panel for each kind of layer.
//! - [`names`]: whatever the others look at gives the product's own name, and not "PhotoCraft", and is written for the
//!   person at the app, and not for a developer.
//! - [`pictures_gpu_tests`]: pictures of all of it to look at, saved to the folder `$NTM_PICTURES` names. Those tests are
//!   ignored unless they are asked for, and do nothing without the folder.
//!
//! Every test goes on after a fault and fails once, at its end, with one line for each:
//! `command | screen | control, its place, the part of it in view | what is wrong`. What a person has to judge is a note
//! in the same words: `.config/nextest.toml` has a passing test print its notes, too.
//!
//! ```text
//! cargo nextest run -p photocraft-ui-egui --lib -E 'test(laptop)'
//! NTM_PICTURES=/tmp/pictures cargo nextest run -p photocraft-ui-egui --lib --run-ignored all -E 'test(laptop)'
//! ```
//!
//! What it does not see:
//! - how a thing looks (the pictures are for that), and text the app draws on the canvas;
//! - the Home screen, the documents' tabs, the status bar and the bar that floats over the canvas;
//! - the menus and submenus that are off on the documents [`menus`] opens: each is noted;
//! - the system's own file windows, which are answered with Cancel, and so what a dialog shows of a chosen file;
//! - choices that only go wrong together: [`choices`], [`keys`], [`tab`] and [`values`] make one after the other at the
//!   smallest strict size, two of the entries of a long drop-down list stand for all of them, and a dialog with more
//!   choices than are made is noted;
//! - the commands [`openers`] names as not run, the ones that have a key and no row in a menu, and what needs a device, a
//!   scanner or the network;
//! - whether what is only noted is right: a control Tab does not come to, an Enter without an answer ([`values`]), a place
//!   where the right button opens nothing.
//!
//! The faults that are known and left are listed in [`report`], and a test tells them as notes.

use craft::behavior::{Monitor, MonitorKey};
use egui::{Rect, Vec2, pos2, vec2};

mod choices;
mod context;
mod desk;
mod dialogs;
mod keys;
mod lists;
mod look;
mod menus;
mod names;
mod openers;
mod panels;
mod pictures_gpu_tests;
mod properties;
mod raw;
mod report;
mod scenes;
mod tab;
mod tools;
mod tour;
mod values;

/// A laptop's screen, and the size the content of the app's maximized window has on it.
#[derive(Clone, Copy, Debug)]
struct Screen {
    /// The window's content, in points.
    points: [f32; 2],
    /// Physical pixels per point: Windows' display scaling.
    scale: f32,
    /// The display, in physical pixels.
    display: [u32; 2],
    /// What is wrong here is a fault; elsewhere it is only told.
    strict: bool,
}

/// 1366 × 768 at 125 %: the least room a person really works in.
const SMALL: Screen = Screen { points: [1093.0, 560.0], scale: 1.25, display: [1366, 768], strict: true };
/// 1366 × 768 at 100 %.
const LAPTOP: Screen = Screen { points: [1366.0, 700.0], scale: 1.0, display: [1366, 768], strict: true };
/// 1920 × 1080 at 150 %.
const LARGE: Screen = Screen { points: [1280.0, 660.0], scale: 1.5, display: [1920, 1080], strict: true };
/// 1920 × 1080 at 125 %.
const WIDE: Screen = Screen { points: [1536.0, 800.0], scale: 1.25, display: [1920, 1080], strict: true };
/// 1366 × 768 at 150 %: less than the app is made for.
const TINY: Screen = Screen { points: [911.0, 460.0], scale: 1.5, display: [1366, 768], strict: false };

/// Every screen, the one that asks the most first.
const SCREENS: [Screen; 5] = [SMALL, LAPTOP, LARGE, WIDE, TINY];

impl Screen {
    /// The height of Windows' taskbar, in physical pixels at 100 %.
    const TASKBAR: f32 = 40.0;

    fn size(&self) -> Vec2 {
        vec2(self.points[0], self.points[1])
    }

    /// The part of the display the taskbar leaves to windows, in points.
    fn work(&self) -> Rect {
        let [width, height] = self.display.map(|pixels| pixels as f32);
        Rect::from_min_max(pos2(0.0, 0.0), pos2(width / self.scale, (height - Self::TASKBAR) / self.scale))
    }

    fn monitor(&self) -> Monitor {
        let [width, height] = self.display;
        Monitor::new(MonitorKey::new("laptop", self.display), [0, 0], self.display, self.scale).with_work_px([0, 0], [width, height - Self::TASKBAR as u32])
    }

    fn name(&self) -> String {
        format!("{}x{}@{}", self.points[0], self.points[1], self.scale)
    }
}
