//! What a test of the sweep found: every fault is written down and the test fails once, at its end, with all of them.

use std::any::Any;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::Rect;

use super::Screen;
use super::desk::Desk;
use super::look::Part;

/// The folder the pictures and the reports go to, where one is named.
pub(super) fn folder() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("NTM_PICTURES")?);
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

/// `rect` in whole points: left, top, right, bottom.
pub(super) fn place(rect: Rect) -> String {
    if rect.is_positive() { format!("[{:.0} {:.0} {:.0} {:.0}]", rect.min.x, rect.min.y, rect.max.x, rect.max.y) } else { "[not in view]".into() }
}

pub(super) struct Report {
    test: String,
    started: Instant,
    /// What makes the test fail.
    faults: Vec<String>,
    /// What is only told: faults at the extreme size, and what is for a person to judge.
    notes: Vec<String>,
    /// What was looked at.
    pub(super) checked: usize,
    /// How often the app was started over with a scene's documents, and the time that took.
    stagings: (usize, Duration),
}

impl Report {
    pub(super) fn new(test: impl Into<String>) -> Self {
        Self { test: test.into(), started: Instant::now(), faults: Vec::new(), notes: Vec::new(), checked: 0, stagings: (0, Duration::ZERO) }
    }

    /// `subject` (a command, a tool) is wrong at `screen`: `what`.
    pub(super) fn fault(&mut self, subject: &str, screen: &Screen, what: &str) {
        let line = format!("{subject} | {} | {what}", screen.name());
        let list = if screen.strict { &mut self.faults } else { &mut self.notes };
        // The same dialog can be opened by more than one command.
        if !list.contains(&line) {
            list.push(line);
        }
    }

    /// [`fault`](Self::fault) of one part of `subject`.
    pub(super) fn part(&mut self, subject: &str, screen: &Screen, part: &Part, why: &str) {
        self.fault(subject, screen, &format!("{} laid out at {}, in view {} | {why}", part.title(), place(part.laid), place(part.shown)));
    }

    /// Something to look at that need not be wrong.
    pub(super) fn note(&mut self, subject: &str, screen: &Screen, what: &str) {
        let line = format!("{subject} | {} | {what}", screen.name());
        if !self.notes.contains(&line) {
            self.notes.push(line);
        }
    }

    /// Tells the texts `subject` showed on `desk` that name an original project where people should read the product's
    /// name.
    pub(super) fn names(&mut self, subject: &str, desk: &Desk) {
        for text in desk.originals() {
            let words: String = text.chars().take(120).collect();
            self.fault(subject, &desk.screen, &format!("the text \"{words}\" gives the original project's name"));
        }
    }

    /// The app was started over, which took `time`.
    pub(super) fn staged(&mut self, time: Duration) {
        self.stagings = (self.stagings.0 + 1, self.stagings.1 + time);
    }

    /// `subject` is wrong at every size: `what`.
    pub(super) fn broken(&mut self, subject: &str, what: &str) {
        self.faults.push(format!("{subject} | any size | {what}"));
    }

    /// Says that `subject` ended in a panic with `cause`.
    pub(super) fn panicked(&mut self, subject: &str, cause: &(dyn Any + Send)) {
        let text = cause.downcast_ref::<String>().map(String::as_str).or_else(|| cause.downcast_ref::<&str>().copied()).unwrap_or("no message");
        self.broken(subject, &format!("panicked: {text}"));
    }

    /// Ends the test: fails with every fault there is.
    pub(super) fn finish(self, frames: usize) {
        let seconds = self.started.elapsed().as_secs_f32();
        let each = seconds * 1000.0 / frames.max(1) as f32;
        let (count, staging) = (self.stagings.0, self.stagings.1.as_secs_f32());
        let mut text = format!(
            "{}: {} checked, {frames} frames in {seconds:.1} s ({each:.0} ms each), {staging:.1} s of it for {count} fresh starts\n",
            self.test, self.checked
        );
        for (title, lines) in [("notes", &self.notes), ("faults", &self.faults)] {
            let _ = writeln!(text, "{} {title}:", lines.len());
            for line in lines {
                let _ = writeln!(text, "  {line}");
            }
        }
        eprintln!("{text}");
        if let Some(folder) = folder() {
            let _ = std::fs::write(folder.join(format!("{}.txt", self.test)), &text);
        }
        assert!(self.faults.is_empty(), "{} faults, listed above", self.faults.len());
    }
}
