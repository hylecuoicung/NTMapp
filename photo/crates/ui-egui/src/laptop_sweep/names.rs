//! What a person reads names this build's product. The sources, the engine's messages and the texts that come with a merge
//! say "PhotoCraft" and "FilmCraft"; `crate::i18n` puts the product's name in their place, and a text that is shown
//! without going through it still says the original one.

use std::collections::BTreeSet;

use egui::accesskit::Node;
use ntm_brand::upstream;

/// The texts that keep an original project's name, and why.
const KEPT: &[(&str, &str)] = &[
    ("Built on the open-source PhotoCraft", "the credits say what the app is built on"),
    ("PhotoCraft Actions", "the name of an action set, which is data"),
    ("PhotoCraft Basics", "the name of an action set, which is data"),
    ("PhotoCraft Defaults", "the name of a set of shortcuts, which is data"),
];

/// Puts the product's name in the app's texts, as the desktop app does when it starts. That holds for the whole process,
/// which a test has to itself under cargo nextest only. Under cargo test it is left out for the tests beside it, which
/// read the sources' words, and [`original`] finds nothing.
pub(super) fn show() {
    if alone() {
        crate::i18n::show_product_names();
    }
}

/// Whether the test has its process to itself.
fn alone() -> bool {
    std::env::var_os("NEXTEST").is_some()
}

/// Whether `text` gives an original project's name where a person should read the product's. A folder and a file keep
/// their names.
fn original(text: &str) -> bool {
    if !(text.contains(upstream::PHOTO) || text.contains(upstream::EDITOR)) || !alone() {
        return false;
    }
    let rest = KEPT.iter().fold(text.to_owned(), |rest, (kept, _)| rest.replace(kept, ""));
    ntm_brand::product_names(&rest) != rest
}

/// What `node` tells a person that gives an original project's name: its words, its hint and its tooltip.
pub(super) fn originals(node: &Node) -> Vec<String> {
    let texts = [node.label(), node.value(), node.placeholder(), node.description(), node.tooltip()];
    texts.into_iter().flatten().filter(|text| original(text)).map(str::to_owned).collect()
}

/// The texts seen so far that give an original project's name, each told once.
#[derive(Default)]
pub(super) struct Originals {
    seen: BTreeSet<String>,
    new: Vec<String>,
}

impl Originals {
    /// Takes in what a window says, and keeps the texts with an original project's name.
    pub(super) fn read<'a>(&mut self, texts: impl IntoIterator<Item = &'a str>) {
        for text in texts.into_iter().filter(|text| original(text)) {
            if self.seen.insert(text.to_owned()) {
                self.new.push(text.to_owned());
            }
        }
    }

    /// The ones found since the last call.
    pub(super) fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.new)
    }
}

#[test]
fn laptop_names_know_a_sentence_from_a_path() {
    if !alone() {
        eprintln!("skipped: run with cargo nextest");
        return;
    }
    for wrong in ["PhotoCraft can't read this file", "Import from FilmCraft\u{2026}", "PhotoCraft Defaults: the shortcuts PhotoCraft comes with"] {
        assert!(original(wrong), "{wrong}");
    }
    for right in
        ["/pictures/PhotoCraft/a.psd", "PhotoCraft.portable", "PhotoCraft Defaults", "Built on the open-source PhotoCraft (MIT)", ntm_brand::photo::PRODUCT]
    {
        assert!(!original(right), "{right}");
    }
}
