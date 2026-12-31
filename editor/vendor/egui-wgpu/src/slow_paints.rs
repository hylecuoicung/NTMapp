//! NTMapp: a paint that held up the app is written to the log, with what it waited for.
//!
//! Painting a window makes a few calls that can wait for the graphics card or the screen: the
//! surface is set up again after a resize, it is asked for its next frame, the drawing is handed
//! over, the frame is presented. On a machine that is well each returns within milliseconds. On
//! one where a call waits, the app answers late while its processor rests, and nothing else says
//! which call it was: the app's own code ran no longer than usual.

use core::time::Duration;

use web_time::Instant;

/// A paint this long is felt as a hitch.
pub const SLOW: Duration = Duration::from_millis(300);

/// Lines are at least this far apart, so an app whose every paint is slow does not fill its log.
const APART: Duration = Duration::from_secs(2);

/// A run writes no more lines than this.
const MOST_LINES: u32 = 200;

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

/// Which slow paints are written down.
#[derive(Clone, Copy, Debug, Default)]
pub struct SlowPaints {
    /// When the last line was written, and how many there are.
    written: Option<Instant>,
    lines: u32,
}

impl SlowPaints {
    /// Whether the paint that ended at `now` after `took` is written down. It counts as
    /// written when this says so.
    pub fn note(&mut self, now: Instant, took: Duration) -> bool {
        let due = took >= SLOW
            && self.lines < MOST_LINES
            && self
                .written
                .is_none_or(|written| now.saturating_duration_since(written) >= APART);
        if due {
            self.written = Some(now);
            self.lines += 1;
        }
        due
    }
}
