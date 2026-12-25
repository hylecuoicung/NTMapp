//! The names in the texts: the running app says this build's product wherever the sources, the translations and the
//! engine's messages spell the name of a project it comes from, and a key by its name on this system's keyboards. Every
//! text the sweep comes by is read, the tooltips and what a screen reader hears among them. Folders and files keep those
//! names, and so do the credits in the About window.

use std::cell::RefCell;
use std::collections::BTreeMap;

use craft::host::ScriptedFiles;
use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::Role as Kind;
use filmcraft_ui_egui::i18n::show_product_names;
use serde_json::json;

use super::look::{Look, brief, written};
use super::{Laptop, SIZES, cases};
use crate::support::{AppHarness, Drive};

thread_local! {
    /// The texts with a wrong name that this test came by, each with the place it saw it in first.
    static SEEN: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// The least number of the menu's commands that have to ask for a file: the others need more than a chosen clip.
const ASKING: usize = 12;

/// Whether this test has the process to itself, as cargo nextest gives it one: the names are a switch for all of it, and
/// other tests read the original ones.
fn alone() -> bool {
    std::env::var_os("NEXTEST").is_some()
}

/// Names the product from here on, as the desktop app does when it starts.
pub fn show() {
    if alone() {
        show_product_names();
    }
}

/// What the names in `text` are wrong about, if anything.
fn wrong(text: &str) -> Option<&'static str> {
    let of_a_mac = |word: &str| matches!(word, "Cmd" | "Opt") || word.contains(['⌘', '⌥']);
    if ntm_brand::product_names(text) != text {
        Some("names another app than this one")
    } else if !cfg!(target_os = "macos") && text.split([' ', '+', '-']).any(of_a_mac) {
        Some("names a key of a Mac")
    } else {
        None
    }
}

fn note(text: &str, place: impl FnOnce() -> String) {
    if wrong(text).is_some() {
        SEEN.with_borrow_mut(|seen| {
            seen.entry(text.to_owned()).or_insert_with(place);
        });
    }
}

/// Notes the texts with a wrong name in the window as it is now, and in the file windows it asked the system for.
pub fn read(look: &Look, h: &AppHarness, files: &ScriptedFiles) {
    if !alone() {
        return;
    }
    let credits = look.dialogs().into_iter().find(|dialog| look.name(*dialog).starts_with("About"));
    let in_credits = |node: NodeKey| credits.is_some() && look.holders(node).any(|holder| Some(holder) == credits);
    for node in look.nodes().iter().copied() {
        let tree = &look.tree;
        let texts = [Some(look.name(node)), tree.value_of(node), tree.description_of(node), tree.state_description_of(node)];
        for text in texts.into_iter().flatten().filter(|text| wrong(text).is_some() && !in_credits(node)) {
            note(text, || holder(look, node));
        }
    }
    for text in written(h, look.window) {
        if !credits.is_some_and(|dialog| look.full(dialog).contains(text.at())) {
            note(&text.text, || "the window".to_owned());
        }
    }
    for request in files.requests() {
        for text in request.title.iter().chain(request.filters.iter().map(|filter| &filter.name)) {
            note(text, || format!("the file window for {}", request.purpose));
        }
    }
}

/// The dialog, menu or panel that has `node`.
fn holder(look: &Look, node: NodeKey) -> String {
    let holds = |holder: &NodeKey| matches!(look.kind(*holder), Some(Kind::Dialog | Kind::AlertDialog | Kind::Menu)) || look.key(*holder).starts_with("panel.");
    std::iter::once(node).chain(look.holders(node)).find(holds).map_or_else(|| "the window".to_owned(), |holder| look.describe(holder))
}

/// The texts with a wrong name that this test came by.
pub fn found() -> Vec<String> {
    let seen = SEEN.take().into_iter();
    seen.filter_map(|(text, place)| wrong(&text).map(|wrong| format!("“{}” in {place} {wrong}", brief(&text)))).collect()
}

/// Opens the file windows of the menus, whose titles and types of files are the app's words; every one is cancelled.
pub fn in_file_windows() -> Vec<String> {
    let mut d = Laptop::demo(SIZES[0]);
    let mut asking = 0;
    for command in cases::FILE_WINDOWS {
        let clip = d.video(0);
        d.select(&clip);
        d.exec("project.select", json!({"items": [clip.item.0]}));
        let before = d.files.requests().len();
        d.call("ui.menu.invoke", json!({"id": command}));
        d.frames(3);
        d.look();
        asking += usize::from(d.files.requests().len() > before);
    }
    if asking < ASKING { vec![format!("only {asking} of {} commands ask for a file", cases::FILE_WINDOWS.len())] } else { Vec::new() }
}
