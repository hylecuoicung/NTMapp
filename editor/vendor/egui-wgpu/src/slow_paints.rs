//! NTMapp: a paint that held up the app is written to the log, with what it waited for.
//!
//! Painting a window makes a few calls that can wait for the graphics card or the screen: the
//! surface is set up again after a resize, it is asked for its next frame, the drawing is handed
//! over, the frame is presented. On a machine that is well each returns within milliseconds. On
//! one where a call waits, the app answers late while its processor rests, and nothing else says
//! which call it was: the app's own code ran no longer than usual.
//!
//! [`Lines`] keeps such lines, and the ones of `frame_slots`, from filling the log: each window
//! has its own count for each kind of line.

use core::time::Duration;

use web_time::Instant;

/// A paint this long is felt as a hitch.
pub const SLOW: Duration = Duration::from_millis(300);

/// Lines of one kind about one window are at least this far apart, so a window whose every
/// paint is slow does not fill the log.
const APART: Duration = Duration::from_secs(2);

/// After this many lines of one kind about one window, the further ones are [`RARELY`] apart.
const MOST_LINES: u32 = 200;

/// How far apart the lines are after the first [`MOST_LINES`]: a run of days still says what
/// goes on in it, and its log stays small.
const RARELY: Duration = Duration::from_secs(60);

/// The calls of one paint that can wait, with the time each took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintTimes {
    /// Setting the surface up again.
    pub configure: Duration,
    /// Until the surface gave its next frame.
    pub frame: Duration,
    /// Handing the drawing to the graphics card.
    pub submit: Duration,
    /// Presenting the frame.
    pub present: Duration,
}

impl PaintTimes {
    /// What a paint that took `took` in all says about itself.
    pub fn line(&self, took: Duration) -> String {
        format!(
            "{} ms: {} ms setting its surface up, {} ms until the surface gave a frame, {} ms handing the drawing to the graphics card, {} ms presenting the frame",
            took.as_millis(),
            self.configure.as_millis(),
            self.frame.as_millis(),
            self.submit.as_millis(),
            self.present.as_millis(),
        )
    }
}

/// A line that is due: what to say with it about the ones that were not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Due {
    /// How many lines were kept back since the last one written.
    pub kept_back: u32,
    /// This is the last line before the lines become rare.
    pub last_often: bool,
}

impl Due {
    /// What the line says after its own text: nothing, or what was left out and will be.
    pub fn note(&self) -> String {
        let mut note = String::new();
        if self.kept_back > 0 {
            note = format!(
                " ({} more like it since the last such line)",
                self.kept_back
            );
        }
        if self.last_often {
            note.push_str(
                "; from here on the log gets such a line about this window once a minute at most",
            );
        }
        note
    }
}

/// Which lines of one kind about one window are written to the log.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lines {
    /// When the last line was written, and how many there are.
    written: Option<Instant>,
    lines: u32,
    /// How many were kept back since.
    kept_back: u32,
}

impl Lines {
    /// Whether a line is written at `now`. It counts as written when this says so.
    pub fn due(&mut self, now: Instant) -> Option<Due> {
        let apart = if self.lines < MOST_LINES {
            APART
        } else {
            RARELY
        };
        let due = self
            .written
            .is_none_or(|written| now.saturating_duration_since(written) >= apart);
        if !due {
            self.kept_back = self.kept_back.saturating_add(1);
            return None;
        }
        self.written = Some(now);
        self.lines = self.lines.saturating_add(1);
        Some(Due {
            kept_back: core::mem::take(&mut self.kept_back),
            last_often: self.lines == MOST_LINES,
        })
    }
}

/// The lines about one window, by kind.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowLines {
    /// A paint of the window was slow.
    pub slow_paint: Lines,
    /// The window took no frame.
    pub no_frame: Lines,
    /// The window takes frames again.
    pub frames_again: Lines,
}
