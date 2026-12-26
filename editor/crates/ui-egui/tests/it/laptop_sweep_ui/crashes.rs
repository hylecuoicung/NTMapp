//! The panics of the app while the sweep goes through it. The app catches one in the drawing of its window and goes on with
//! a message, and only logs one of its notices: without this a test would look at a window that is whole again.

use std::panic;
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::thread::{self, ThreadId};

use super::names;

/// Each panic, with the thread it was in.
static SEEN: Mutex<Vec<(ThreadId, String)>> = Mutex::new(Vec::new());

fn seen() -> MutexGuard<'static, Vec<(ThreadId, String)>> {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Notes every panic from here on, beside what is done with it anyway.
pub fn watch() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let at = info.location().map_or_else(String::new, |at| format!(" ({}:{})", at.file(), at.line()));
            let said = format!("{}{at}", info.payload_as_str().unwrap_or("no message"));
            seen().push((thread::current().id(), said));
            before(info);
        }));
    });
}

/// The panics since the last call: all of them when this test has the process to itself, or else those of its thread.
pub fn take() -> Vec<String> {
    let (alone, here) = (names::alone(), thread::current().id());
    let mut seen = seen();
    seen.extract_if(.., |(thread, _)| alone || *thread == here).map(|(_, said)| said).collect()
}
