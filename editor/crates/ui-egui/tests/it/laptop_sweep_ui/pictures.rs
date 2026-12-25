//! Pictures of every dialog, page and workspace at the two sizes of a 1366x768 laptop, for a person to look through, with
//! notes on the texts that are cut. Nothing here fails, and nothing is drawn without `NTM_PICTURES`, the folder's name.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use filmcraft_ui_egui::dock;
use serde_json::json;

use super::cases::{self, Case};
use super::look::{crossed_texts, cut_texts, turn_page, written};
use super::{Laptop, SIZES, Size, guarded};
use crate::support::{Drive, builder, save_render};

const DRAWN: [Size; 2] = [SIZES[0], SIZES[1]];
const PAGES: [&str; 3] = ["home", "import", "export"];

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
        let px = frame * size.scale;
        note("places.txt", &[format!("{file} {:.0} {:.0} {:.0} {:.0}", px.min.x, px.min.y, px.max.x, px.max.y)]);
        texts(d, size, case.name, frame);
        if !turn_page(d, dialog, frame) {
            break;
        }
    }
    if case.leave(d) { Ok(()) } else { Err(format!("it stays open at {size}")) }
}

/// Draws each built-in workspace with a clip selected, then the pages.
pub fn workspaces() {
    let Some(dir) = folder() else { return };
    for size in DRAWN {
        let mut d = Laptop::on(cases::demo, builder().wgpu(), size);
        let clip = d.video(0);
        for name in dock::WORKSPACES {
            d.workspace(name);
            d.select(&clip);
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
    }
}

/// Notes the texts of `what` in `frame` that are cut or lie over each other.
fn texts(d: &Laptop, size: Size, what: &str, frame: egui::Rect) {
    let written = written(&d.harness, frame);
    let lines: Vec<String> = cut_texts(&written).into_iter().chain(crossed_texts(&written)).map(|line| format!("{what} at {size}: {line}")).collect();
    note("texts.txt", &lines);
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
