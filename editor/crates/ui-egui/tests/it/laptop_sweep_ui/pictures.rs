//! Pictures of every dialog, page and workspace at the two sizes of a 1366x768 laptop, for a person to look through, with
//! notes on the texts that are cut. Nothing here fails, and nothing is drawn without `NTM_PICTURES`, the folder's name.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use filmcraft_ui_egui::dock::{self, PanelKind};
use serde_json::json;

use super::cases::{self, Case};
use super::look::{crossed_texts, cut_texts, turn_page, written};
use super::workspaces::{PAGES, fill_panels, open_all};
use super::{Laptop, SIZES, Size, guarded, notices};
use crate::support::{Drive, builder, save_render};

const DRAWN: [Size; 2] = [SIZES[0], SIZES[1]];
/// The most pictures of one panel with its sections open.
const OPENED_PAGES: usize = 5;

/// The folder the pictures and notes go to.
pub fn folder() -> Option<PathBuf> {
    std::env::var_os("NTM_PICTURES").map(PathBuf::from)
}

/// Adds `lines` to the note `name` of the folder: what is told and not failed.
pub fn note(name: &str, lines: &[String]) {
    let Some(dir) = folder().filter(|_| !lines.is_empty()) else { return };
    std::fs::create_dir_all(&dir).unwrap();
    let mut file = OpenOptions::new().create(true).append(true).open(dir.join(name)).unwrap();
    // in one piece: other tests write to it at the same time
    file.write_all(format!("{}\n", lines.join("\n")).as_bytes()).unwrap();
}

/// Draws the dialog `case` that has a fault at `size` into the folder.
pub fn fault(case: &Case, size: Size) {
    let Some(dir) = folder() else { return };
    let missing = guarded(case.name, || {
        let mut d = case.launch(size, true);
        let opened = case.open(&mut d, size);
        draw(&mut d, &dir, size, &format!("fault {}", case.name));
        opened.err().map(|why| format!("{}: {why}", case.name)).into_iter().collect()
    });
    note("not-drawn.txt", &missing);
}

/// Draws the demo project's window at `size` as `set` leaves it, for a fault in `what`.
pub fn fault_of(what: &str, size: Size, set: impl FnOnce(&mut Laptop)) {
    let Some(dir) = folder() else { return };
    let missing = guarded(what, || {
        let mut d = Laptop::on(cases::demo, builder().wgpu(), size);
        set(&mut d);
        draw(&mut d, &dir, size, &format!("fault {what}"));
        Vec::new()
    });
    note("not-drawn.txt", &missing);
}

/// Draws each of `cases`, and what is further down in one that scrolls.
pub fn dialogs(cases: &[Case]) {
    let Some(dir) = folder() else { return };
    for case in cases {
        let missing = guarded(case.name, || {
            let mut d = case.launch(DRAWN[0], true);
            DRAWN.into_iter().filter_map(|size| dialog(&mut d, case, size, &dir).err()).map(|why| format!("{}: {why}", case.name)).collect()
        });
        note("not-drawn.txt", &missing);
    }
}

fn dialog(d: &mut Laptop, case: &Case, size: Size, dir: &Path) -> Result<(), String> {
    case.open(d, size)?;
    for part in ["", " further down", " at the end"] {
        let file = draw(d, dir, size, &format!("{}{part}", case.name));
        let look = d.look();
        let Some(dialog) = case.find(&look) else { return Err(format!("it closed by itself at {size}")) };
        let frame = look.full(dialog);
        note_place(&file, frame, size);
        texts(d, size, case.name, frame);
        note("no-caption.txt", &lines(case.name, size, look.unnamed(dialog, frame, &written(&d.harness, frame))));
        if !turn_page(d, dialog, frame, -1.0) {
            break;
        }
    }
    if case.leave(d) { Ok(()) } else { Err(format!("it stays open at {size}")) }
}

/// Draws each built-in workspace with a clip selected, then the pages, then a sequence whose takes an AI app has trimmed.
pub fn workspaces() {
    let Some(dir) = folder() else { return };
    for size in DRAWN {
        let mut d = Laptop::on(cases::demo, builder().wgpu(), size);
        for name in dock::WORKSPACES {
            d.workspace(name);
            fill_panels(&mut d, name);
            draw(&mut d, &dir, size, &format!("workspace {name}"));
            let window = d.look().window;
            texts(&d, size, name, window);
        }
        for page in PAGES {
            d.ok("ui.set", json!({"mode": page}));
            draw(&mut d, &dir, size, &format!("page {page}"));
            let window = d.look().window;
            texts(&d, size, page, window);
        }
        let mut d = Laptop::on(cases::demo, builder().wgpu(), size);
        d.workspace("Captions and Graphics");
        cases::trim_takes(&mut d);
        wait_for_program(&mut d);
        draw(&mut d, &dir, size, "takes trimmed");
    }
}

/// Draws the question about the speech model where it has much and little room, and the cards over the window.
pub fn notices() {
    let Some(dir) = folder() else { return };
    for size in DRAWN {
        let mut d = Laptop::on(cases::demo, builder().wgpu(), size);
        for workspace in ["Editing", "Captions and Graphics"] {
            notices::ask(&mut d, workspace);
            draw(&mut d, &dir, size, &format!("speech model {workspace}"));
        }
        notices::show_cards(&mut d);
        draw(&mut d, &dir, size, "cards");
    }
}

/// Lets the Program monitor make the picture of an edit, for some seconds at most: the one from before it stands in until
/// then.
fn wait_for_program(d: &mut Laptop) {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        let app = d.app();
        let revision = app.session.render_revision();
        if app.program_picture().is_some_and(|shown| shown.revision == revision) {
            return;
        }
        d.frames(1);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Draws every panel in the workspace that has them all, with those behind the tabs of others.
pub fn panels() {
    let Some(dir) = folder() else { return };
    for size in DRAWN {
        let mut d = Laptop::on(cases::demo, builder().wgpu(), size);
        d.workspace("All Panels");
        fill_panels(&mut d, "All Panels");
        for panel in PanelKind::ALL {
            let name = panel.context_name();
            d.ok("ui.panel.show", json!({"panel": panel.id()}));
            let file = draw(&mut d, &dir, size, &format!("panel {name}"));
            let look = d.look();
            if let Some(frame) = look.keyed(&format!("panel.{}", panel.id())).map(|panel| look.full(panel)) {
                note_place(&file, frame, size);
                texts(&d, size, name, frame);
            }
        }
    }
}

/// Draws what stands behind the tabs and in the closed sections of the panels and pages, one picture after the other down.
pub fn opened() {
    let Some(dir) = folder() else { return };
    for size in DRAWN {
        let missing = guarded("the opened sections", || {
            open_all(size, || builder().wgpu(), &mut |d, part, name, _| {
                for page in 1..=OPENED_PAGES {
                    let file = draw(d, &dir, size, &format!("opened {name} {page}"));
                    let look = d.look();
                    let Some(root) = part.root(&look) else { break };
                    let full = look.full(root);
                    let frame = if full.is_positive() { full } else { look.window };
                    note_place(&file, frame, size);
                    texts(d, size, name, frame);
                    if !turn_page(d, root, frame, -1.0) {
                        break;
                    }
                }
            });
            Vec::new()
        });
        note("not-drawn.txt", &missing);
    }
}

/// Notes where in the picture `file` the thing it is of stands, in pixels.
fn note_place(file: &str, frame: egui::Rect, size: Size) {
    let px = frame * size.scale;
    note("places.txt", &[format!("{file} {:.0} {:.0} {:.0} {:.0}", px.min.x, px.min.y, px.max.x, px.max.y)]);
}

/// Notes the texts of `what` in `frame` that are cut or lie over each other.
fn texts(d: &Laptop, size: Size, what: &str, frame: egui::Rect) {
    let written = written(&d.harness, frame);
    note("texts.txt", &lines(what, size, [cut_texts(&written), crossed_texts(&written)].concat()));
}

fn lines(what: &str, size: Size, found: Vec<String>) -> Vec<String> {
    found.into_iter().map(|line| format!("{what} at {size}: {line}")).collect()
}

/// Lets the pictures behind the interface arrive, then saves the window as `<size> <name>.png`; the file's name.
fn draw(d: &mut Laptop, dir: &Path, size: Size, name: &str) -> String {
    d.rest_pointer();
    for _ in 0..16 {
        d.frames(1);
        std::thread::sleep(Duration::from_millis(15));
    }
    let file = format!("{}x{}-{}.png", size.width, size.height, name.to_lowercase().replace(' ', "-"));
    save_render(&mut d.harness, dir, &file);
    file
}
