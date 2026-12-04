//! NTMapp: the Print dialog's questions to the printers, asked off the thread that draws it.
//!
//! Listing the printers and reading a printer's page call into the system's spooler and the
//! printer's driver. For a printer shared from another computer those calls go over the network:
//! they can take seconds, and with the server slow or gone they do not come back for minutes, or
//! at all. Made on the UI thread they stopped the whole window, which then could not even be
//! closed (upstream #18223, open). So the dialog puts each question here: it runs on a thread of
//! its own, and the dialog, which asks again on later frames, gets the answer once there is one.
//!
//! One question is out at a time. They all hold the spooler lock (`with_spooler`) anyway, and a
//! driver that never answers must not gather a thread for every frame the dialog asked on.
//! While it is out every other question waits; [`waiting`] says for how long, so the dialog can
//! tell the user which wait this is.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
// The browser's clock on wasm, where the standard one is missing.
use web_time::Instant;

use super::{RgbPrinters, Session};

/// A question the Print dialog puts to the printers.
#[derive(Debug, Clone, PartialEq)]
pub enum Question {
    /// The system's printers: `file.printers`' and the driver route's.
    Lists,
    /// `file.print.page` with these parameters: a printer's paper and printable area for its
    /// driver settings, turned when the parameters ask for an orientation.
    Page(Value),
}

/// The printers' answer to a [`Question`].
#[derive(Debug, Clone)]
pub enum Answer {
    Lists(Lists),
    /// `file.print.page`'s answer, or why the driver gave none.
    Page(std::result::Result<Value, String>),
}

/// Both printer lists the Print dialog shows.
#[derive(Debug, Clone)]
pub struct Lists {
    /// `file.printers`' `printers`.
    pub system: Value,
    /// The driver route's printers (Windows), or why there are none.
    pub rgb: RgbPrinters,
}

/// An answer and how long the printers took to give it.
#[derive(Debug, Clone)]
pub struct Answered {
    pub answer: Answer,
    pub took: Duration,
}

/// The questions out and answered. A desk of its own lets a test ask without the system's.
pub(super) struct Desk {
    /// The question with the printers now, and when it was put.
    asking: Option<(Question, Instant)>,
    /// Answers not taken yet, oldest first.
    answered: Vec<(Question, Answered)>,
}

impl Desk {
    pub(super) const fn new() -> Self {
        Desk { asking: None, answered: Vec::new() }
    }
}

/// The app's desk.
static DESK: Mutex<Desk> = Mutex::new(Desk::new());

/// Untaken answers kept; an older one is dropped. A dialog closed before its answer came leaves
/// one behind, and nothing else does.
const KEPT_ANSWERS: usize = 8;

fn lock(desk: &Mutex<Desk>) -> std::sync::MutexGuard<'_, Desk> {
    desk.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The answer to `question` when the printers have given it, which takes it; `None` while they
/// have not. The first call puts the question to them on a thread of its own and returns at once,
/// and so does every later call: nothing here waits for a printer.
pub(super) fn ask_at(desk: &'static Mutex<Desk>, question: Question, work: impl FnOnce(&Question) -> Answer + Send + 'static) -> Option<Answered> {
    let mut d = lock(desk);
    if let Some(i) = d.answered.iter().position(|(q, _)| *q == question) {
        return Some(d.answered.remove(i).1);
    }
    if d.asking.is_some() {
        return None;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let started = Instant::now();
        d.asking = Some((question.clone(), started));
        drop(d);
        let asked = question.clone();
        let spawned = std::thread::Builder::new().name("print-ask".into()).spawn(move || {
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&asked)))
                .unwrap_or_else(|_| failed(&asked, "asking the printer failed with an internal error"));
            let mut d = lock(desk);
            d.asking = None;
            d.answered.push((asked, Answered { answer, took: started.elapsed() }));
            let extra = d.answered.len().saturating_sub(KEPT_ANSWERS);
            d.answered.drain(..extra);
        });
        match spawned {
            Ok(_) => None,
            Err(e) => {
                lock(desk).asking = None;
                Some(Answered { answer: failed(&question, &format!("could not start a thread to ask the printer: {e}")), took: Duration::ZERO })
            }
        }
    }
    // The browser has no threads and no printers: its answers come at once.
    #[cfg(target_arch = "wasm32")]
    {
        drop(d);
        Some(Answered { answer: work(&question), took: Duration::ZERO })
    }
}

/// The answer that says `question` could not be put to the printers.
fn failed(question: &Question, why: &str) -> Answer {
    match question {
        Question::Lists => Answer::Lists(Lists { system: json!([]), rgb: Err(craft_print::rgb::PrintError::System(why.to_string())) }),
        Question::Page(_) => Answer::Page(Err(why.to_string())),
    }
}

/// How long the question now with the printers has been out at `desk`; `None` when none is.
pub(super) fn waiting_at(desk: &Mutex<Desk>) -> Option<Duration> {
    lock(desk).asking.as_ref().map(|(_, since)| since.elapsed())
}

/// Drops the answers nobody took at `desk`. The question that is out stays out.
pub(super) fn forget_at(desk: &Mutex<Desk>) {
    lock(desk).answered.clear();
}

/// How long the printers have had the question they are answering now; `None` when none is out.
/// A wait of many seconds is a printer, or the computer that shares it, that does not answer.
pub fn waiting() -> Option<Duration> {
    waiting_at(&DESK)
}

/// Drops the answers left untaken, as a new Print dialog does: it asks afresh.
pub fn forget_answers() {
    forget_at(&DESK);
}

/// Asks the system on the calling thread, which must be the asking thread: it waits for the
/// spooler lock, then for the spooler and the driver.
fn answer(question: &Question) -> Answer {
    match question {
        Question::Lists => Answer::Lists(super::system_lists()),
        Question::Page(params) => Answer::Page(super::printer_page_answer(params).map_err(|e| e.to_string())),
    }
}

/// Both printer lists for the Print dialog, or `None` while they are not there yet: ask again on
/// a later frame. The system's printers are listed on the asking thread. A session's stand-in
/// (`printer_source`, tests) is no spooler and answers here, unless another thread holds the
/// spooler lock.
pub fn dialog_lists(s: &mut Session) -> Option<Answered> {
    if s.printer_source.is_some() {
        let started = Instant::now();
        return super::try_with_spooler(|| {
            let system = super::printers_without_waiting(s)["printers"].clone();
            let rgb = super::rgb_printers_without_waiting(s);
            Answered { answer: Answer::Lists(Lists { system, rgb }), took: started.elapsed() }
        });
    }
    ask_at(&DESK, Question::Lists, answer)
}

/// The lists the last listing in this process found, without asking anything: what the dialog
/// shows while [`dialog_lists`] has no answer. Empty before the first listing.
pub fn kept_lists(s: &Session) -> Lists {
    let source = s.printer_source.as_ref();
    let system = super::printers_answer(super::last(&super::LAST_PRINTERS, source).unwrap_or_default())["printers"].clone();
    let rgb = super::last(&super::LAST_RGB_PRINTERS, source).unwrap_or(Err(craft_print::rgb::PrintError::Unsupported));
    Lists { system, rgb }
}

/// `file.print.page`'s answer for `params`, or `None` while the driver has not given it: ask
/// again on a later frame. The driver is asked on the asking thread, never on the caller's.
pub fn dialog_page(params: &Value) -> Option<(std::result::Result<Value, String>, Duration)> {
    let answered = ask_at(&DESK, Question::Page(params.clone()), answer)?;
    match answered.answer {
        Answer::Page(page) => Some((page, answered.took)),
        // Never the answer to a page question.
        Answer::Lists(_) => Some((Err("the printer gave no page".into()), answered.took)),
    }
}

#[cfg(test)]
#[path = "asking_tests.rs"]
mod tests;
