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
//!   each time it happens again. It is asked in every pass all the same while the user works in
//!   its window (it has the focus, or the pointer is over it and moved or pressed lately), and at
//!   once when the window moves or changes size, or when another window of the app that took no
//!   frames takes them again (the screen was locked, the display slept). While the user works in
//!   none of the app's windows it is never left alone for long: the second then costs nobody
//!   anything, and a window that comes into sight again (another program stood in front of it)
//!   soon shows what the app does now.
//!
//! The second rule needs no knowledge of why the surface takes no frames.
//!
//! Presenting a frame is also what paces an app that draws without a break (playback): a pass
//! that presents nothing ends at once and the next begins. A pass that leaves a surface alone
//! therefore rests for a moment when no frame of any window was presented since that surface's
//! turn in the pass before ([`unpaced`]).

use core::time::Duration;

use web_time::Instant;

/// A wait this long for a frame is the surface taking none: wgpu gives up after one second, and
/// the system's clock may end that second a tick early.
pub const STARVED_WAIT: Duration = Duration::from_millis(950);

/// How long a surface is left alone after the first such wait.
const FIRST_PAUSE: Duration = Duration::from_secs(2);

/// How many times longer it is left alone after each further one in a row.
const PAUSE_GROWTH: u32 = 3;

/// The longest a surface is left alone, however often it kept its pass waiting. Each ask of a
/// surface that takes no frames costs the app a second, and a window that did so this often is
/// one nobody sees.
const LONGEST_PAUSE: Duration = Duration::from_secs(300);

/// The longest a surface is left alone while no window of the app has the focus.
const LONGEST_PAUSE_AWAY: Duration = Duration::from_secs(15);

/// The rest of a pass that leaves a surface alone while nothing paces the app.
pub const REST: Duration = Duration::from_millis(10);

/// A pointer that neither moved nor pressed for this long rests: the user is not working in the
/// window under it.
pub const POINTER_RESTS_AFTER: Duration = Duration::from_secs(3);

/// Whether nothing paces the app's passes, so that one which leaves a surface alone must rest:
/// no frame of any window was `presented` and no pass `rested` since the surface had its `turn`
/// in the pass before. `None` is never. One rest a pass is enough, and a pass in which another
/// window presents needs none.
pub fn unpaced(turn: Option<Instant>, presented: Option<Instant>, rested: Option<Instant>) -> bool {
    let Some(turn) = turn else {
        return true;
    };
    presented.is_none_or(|at| at <= turn) && rested.is_none_or(|at| at <= turn)
}

/// Whether the user works in a window with the pointer: it is `over` the window, and it moved
/// `since_moved` ago, or the window gets `input` now (a wheel turn or a press in this pass, a
/// button held down).
pub fn pointed_at(over: bool, since_moved: Duration, input: bool) -> bool {
    over && (input || since_moved < POINTER_RESTS_AFTER)
}

/// What a surface's window looked like when its frame was asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowLook {
    /// The system reports the window as hidden or minimized.
    pub hidden: bool,
    /// The window has the keyboard focus.
    pub focused: bool,
    /// The user works in the window with the pointer ([`pointed_at`]).
    pub pointed_at: bool,
    /// Where the window is on the desktop, where the system tells.
    pub position: Option<(i32, i32)>,
    /// The size of the window's content.
    pub size: (u32, u32),
    /// How many times a surface of the app that took no frames has taken them again.
    pub recoveries: u32,
}

impl WindowLook {
    /// What changes when the window may take frames again: where it is, how large it is, and
    /// how many surfaces of the app have taken frames again. The user coming to the window is
    /// answered in [`FrameSlots::ask`]; the user leaving it is no reason to ask.
    fn standing(&self) -> (Option<(i32, i32)>, (u32, u32), u32) {
        (self.position, self.size, self.recoveries)
    }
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
    /// When it last did, and for how long the surface is left alone since then.
    at: Instant,
    pause: Duration,
    /// What its window looked like at the last wait.
    look: WindowLook,
}

impl Starved {
    /// When the surface is asked again; `in_use` as in [`FrameSlots::ask`].
    fn again(&self, in_use: bool) -> Instant {
        let pause = if in_use {
            self.pause
        } else {
            self.pause.min(LONGEST_PAUSE_AWAY)
        };
        self.at + pause
    }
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
    /// `in_use`: the user works in the app, one of its windows has the keyboard focus.
    pub fn ask(&self, now: Instant, look: &WindowLook, in_use: bool) -> Ask {
        if !self.presented {
            return Ask::Frame;
        }
        if look.hidden {
            return Ask::Leave { again: None };
        }
        // The user works in this window: a picture that comes late is better than none.
        if look.focused || look.pointed_at {
            return Ask::Frame;
        }
        match &self.starved {
            Some(starved)
                if starved.look.standing() == look.standing() && now < starved.again(in_use) =>
            {
                Ask::Leave {
                    again: Some(starved.again(in_use) - now),
                }
            }
            _ => Ask::Frame,
        }
    }

    /// The surface was asked for a frame at `now` and answered after `waited`. Returns for how
    /// long at most the surface is left alone from now on, when it kept the pass waiting;
    /// `in_use` as in [`Self::ask`].
    pub fn asked(
        &mut self,
        now: Instant,
        waited: Duration,
        look: WindowLook,
        in_use: bool,
    ) -> Option<Duration> {
        if waited < STARVED_WAIT {
            self.starved = None;
            return None;
        }
        let times = self.times_starved().saturating_add(1);
        let pause = FIRST_PAUSE
            .saturating_mul(PAUSE_GROWTH.saturating_pow(times - 1))
            .min(LONGEST_PAUSE);
        let starved = Starved {
            times,
            at: now,
            pause,
            look,
        };
        self.starved = Some(starved);
        Some(starved.again(in_use).saturating_duration_since(now))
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
