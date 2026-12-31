//! NTMapp: when a window's surface is asked for a frame, and when it is left alone.
//!
//! Asking a surface for its next frame can wait. wgpu's DX12 backend waits until the window's
//! swap chain takes another frame, for a second at most, and goes on without saying that the
//! second ran out. A window whose swap chain takes no frames therefore holds up the app's whole
//! pass for a second, once per such window, and an app with a few panels in windows of their own
//! answers every click seconds late while its processor rests.
//!
//! A window that shows nowhere has nothing to draw into either, so:
//!
//! - a window the system reports as hidden or minimized is not asked at all, once it has shown a
//!   first frame (a new window is drawn before it is shown);
//! - a surface that kept its pass waiting for about that second is left alone for a while, longer
//!   each time it happens again, and is asked at once when its window changes in a way a window
//!   nobody sees does not: it moved, changed size, took or lost the focus, or the pointer came
//!   over it or left it.
//!
//! The second rule needs no knowledge of why the surface takes no frames.

use core::time::Duration;

use web_time::Instant;

/// A wait this long for a frame is the surface taking none: wgpu gives up after one second.
pub const STARVED_WAIT: Duration = Duration::from_millis(900);

/// How long a surface is left alone after the first such wait.
const FIRST_PAUSE: Duration = Duration::from_secs(1);

/// The longest a surface is left alone, however often it kept its pass waiting.
const LONGEST_PAUSE: Duration = Duration::from_secs(30);

/// What a surface's window looked like when its frame was asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowLook {
    /// The system reports the window as hidden or minimized.
    pub hidden: bool,
    /// The window has the keyboard focus.
    pub focused: bool,
    /// The pointer is over the window.
    pub pointed_at: bool,
    /// Where the window is on the desktop, where the system tells.
    pub position: Option<(i32, i32)>,
    /// The size of the window's content.
    pub size: (u32, u32),
}

/// What to do about a surface's next frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Ask the surface for a frame.
    Frame,
    /// Leave the surface alone in this pass. `again` is when to ask next, where time alone
    /// decides that; a hidden window is asked when it shows again.
    Leave { again: Option<Duration> },
}

/// A surface that kept its pass waiting.
#[derive(Clone, Copy, Debug)]
struct Starved {
    /// How many times in a row.
    times: u32,
    /// When the surface is asked again.
    again: Instant,
    /// What its window looked like at the last wait.
    look: WindowLook,
}

/// Decides, pass by pass, whether one surface is asked for a frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameSlots {
    /// A frame of this surface was presented.
    presented: bool,
    starved: Option<Starved>,
}

impl FrameSlots {
    /// Whether to ask the surface for a frame at `now`, its window looking like `look`.
    pub fn ask(&self, now: Instant, look: &WindowLook) -> Ask {
        if !self.presented {
            return Ask::Frame;
        }
        if look.hidden {
            return Ask::Leave { again: None };
        }
        match &self.starved {
            Some(starved) if starved.look == *look && now < starved.again => Ask::Leave {
                again: Some(starved.again - now),
            },
            _ => Ask::Frame,
        }
    }

    /// The surface was asked for a frame at `now` and answered after `waited`. Returns for how
    /// long the surface is left alone from now on, when it kept the pass waiting.
    pub fn asked(&mut self, now: Instant, waited: Duration, look: WindowLook) -> Option<Duration> {
        if waited < STARVED_WAIT {
            self.starved = None;
            return None;
        }
        let times = self.starved.map_or(0, |starved| starved.times).saturating_add(1);
        let pause = FIRST_PAUSE
            .saturating_mul(1_u32.checked_shl(times - 1).unwrap_or(u32::MAX))
            .min(LONGEST_PAUSE);
        self.starved = Some(Starved {
            times,
            again: now + pause,
            look,
        });
        Some(pause)
    }

    /// A frame of the surface was presented.
    pub fn presented(&mut self) {
        self.presented = true;
    }

    /// How many times in a row the surface kept its pass waiting.
    pub fn times_starved(&self) -> u32 {
        self.starved.map_or(0, |starved| starved.times)
    }
}
