//! NTMapp: "this is damaged" signalling for sources that go on without an error.
//!
//! A sound decoder plays silence for a packet it can't decode, and an image sequence shows the frame
//! beside one it can't decode: right for playback, which carries on, but an export has to tell the
//! user where that happened. Such a source calls [`mark`] whenever it hands out what stands in for
//! damaged data, and whoever wants to know asks [`take`] after the call. The flag travels through a
//! thread-local, like [`crate::pending`], so the [`MediaSource`](crate::MediaSource) API is unchanged.

use std::cell::Cell;

thread_local! {
    static DAMAGED: Cell<bool> = const { Cell::new(false) };
}

/// What this thread's source is about to return stands in for data it could not decode.
pub fn mark() {
    DAMAGED.with(|d| d.set(true));
}

/// Return and clear the flag.
pub fn take() -> bool {
    DAMAGED.with(|d| d.replace(false))
}
