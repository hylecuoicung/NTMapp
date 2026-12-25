//! NTMapp: work that is done once when several threads want its result at the same moment.

use std::collections::HashSet;
use std::hash::Hash;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

/// Who is at work on what. The next frames of an export all show the same photo, say, and it has to
/// be decoded first: each of them decoding it would hold as many copies in memory (300 MB for one
/// of 45 megapixels). One decodes it and the others wait for that one.
///
/// Only for work that its own thread does from start to end: a thread of a pool that waits for the
/// pool in the middle can pick up another frame there and wait for itself. A wait ends after
/// [`PATIENCE`] in any case, and the thread then does the work too.
pub struct Turns<K: Eq + Hash + Clone> {
    taken: Mutex<HashSet<K>>,
    given_back: Condvar,
}

/// Longer than decoding any photo takes.
const PATIENCE: Duration = Duration::from_secs(10);

/// What [`Turns::take`] found.
pub enum Turn<'a, K: Eq + Hash + Clone> {
    /// The work is this thread's to do, until this is dropped.
    Mine(Taken<'a, K>),
    /// Another thread has done it meanwhile: look for its result.
    Done,
    /// Another thread is still at it: do it too.
    Late,
}

pub struct Taken<'a, K: Eq + Hash + Clone> {
    turns: &'a Turns<K>,
    key: K,
}

impl<K: Eq + Hash + Clone> Default for Turns<K> {
    fn default() -> Self {
        Self { taken: Mutex::default(), given_back: Condvar::new() }
    }
}

impl<K: Eq + Hash + Clone> Turns<K> {
    /// Take the work on `key`, or wait for the thread that has it.
    pub fn take(&self, key: K) -> Turn<'_, K> {
        let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        if taken.insert(key.clone()) {
            return Turn::Mine(Taken { turns: self, key });
        }
        let (_taken, waited) = self.given_back.wait_timeout_while(taken, PATIENCE, |t| t.contains(&key)).unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() { Turn::Late } else { Turn::Done }
    }
}

impl<K: Eq + Hash + Clone> Drop for Taken<'_, K> {
    fn drop(&mut self) {
        self.turns.taken.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.key);
        self.turns.given_back.notify_all();
    }
}
