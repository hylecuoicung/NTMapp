//! NTMapp: what a slow frame of the window spent its time on, written to the log.
//!
//! A frame in which the app's own code runs for [`SLOW`] or longer, or one that began that late although the frame
//! before it had asked for it at once, makes one line in the log: how long the app ran, the parts of it that took the
//! longest (the frame's stages, the steps of the logic, the panels by name, the windows of floated panels by title)
//! and how the app stood (its screen, its windows). A machine that is slow where no test machine is can then say
//! where: the lines are in `<data folder>/Logs`, and `perf.stats` carries their count and the last one.
//!
//! Parts overlap: a panel runs inside the dock, the dock inside the UI pass. Each is given the whole time it ran.

use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt::Write as _;

use web_time::{Duration, Instant};

/// A frame this long keeps the hand waiting: a few of them in a row are what a user calls an app that hangs.
pub(crate) const SLOW: Duration = Duration::from_millis(150);
/// Lines are at least this far apart, so an app that is slow all the time does not fill its log.
const APART: Duration = Duration::from_secs(2);
/// A run writes no more lines than this.
const MOST_LINES: u32 = 200;
/// The parts a line names, the longest first.
const NAMED: usize = 12;

/// What one frame took.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Frame {
    /// The app's own code: its input hook, its logic and its UI passes together.
    pub busy: Duration,
    /// How long after the frame before this one began, when that one had asked for it at once: the time the
    /// framework and the system took between the two (painting, the wait for the screen).
    pub waited: Option<Duration>,
    /// What the framework measured for the frame before: the app's code and the painting, without the wait for the
    /// screen.
    pub before: Option<Duration>,
    /// The named parts with the time each ran, in the order they first ran.
    pub parts: Vec<(Cow<'static, str>, Duration)>,
}

impl Frame {
    /// Adds `took` to the part `name`: a part that runs twice in a frame (a second pass) counts once, with both.
    pub(crate) fn add(&mut self, name: Cow<'static, str>, took: Duration) {
        match self.parts.iter_mut().find(|(known, _)| *known == name) {
            Some((_, time)) => *time += took,
            None => self.parts.push((name, took)),
        }
    }

    /// Whether the frame is one to write down.
    pub(crate) fn slow(&self) -> bool {
        self.busy >= SLOW || self.waited.is_some_and(|waited| waited >= SLOW)
    }

    /// The frame's line: its times, the parts that ran longest, then how the app `stood`.
    pub(crate) fn line(&self, stood: &str) -> String {
        let mut line = format!("slow frame: the app ran {} ms", self.busy.as_millis());
        if let Some(waited) = self.waited {
            let _ = write!(line, ", it began {} ms after the frame before had asked for it", waited.as_millis());
        }
        if let Some(before) = self.before {
            let _ = write!(line, ", the frame before took {} ms with its painting", before.as_millis());
        }
        let mut parts: Vec<&(Cow<'static, str>, Duration)> = self.parts.iter().filter(|(_, time)| !time.is_zero()).collect();
        parts.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
        for (at, (name, time)) in parts.iter().take(NAMED).enumerate() {
            let _ = write!(line, "{} {name} {} ms", if at == 0 { ":" } else { "," }, time.as_millis());
        }
        if !stood.is_empty() {
            let _ = write!(line, " | {stood}");
        }
        line
    }
}

/// The time between the end of the frame before and the start `now` of this one, when that frame had asked for this
/// one at once. A frame that asked for nothing waits for the user, however long: that is no wait to count.
fn waited(ended: Option<(Instant, bool)>, now: Instant) -> Option<Duration> {
    ended.filter(|(_, asked)| *asked).map(|(ended, _)| now.saturating_duration_since(ended))
}

/// Whether a line may be written at `now`, after `lines` of them, the last at `written`.
fn due(written: Option<Instant>, now: Instant, lines: u32) -> bool {
    lines < MOST_LINES && written.is_none_or(|written| now.saturating_duration_since(written) >= APART)
}

#[derive(Default)]
struct Recorder {
    frame: Frame,
    /// The frame has begun: a stage ran since the last one ended.
    begun: bool,
    /// The stages that run now: only the outermost counts as the app's time.
    stages: u32,
    /// When the frame before ended, and whether it had asked for another one at once.
    ended: Option<(Instant, bool)>,
    /// When the last line was written, and how many there are.
    written: Option<Instant>,
    lines: u32,
    /// The slow frames of this run, and the last one's line.
    seen: u64,
    last: Option<String>,
}

thread_local! {
    static RECORDER: RefCell<Recorder> = RefCell::new(Recorder::default());
}

/// A part of a frame while it runs: its time goes to the frame when it is dropped.
#[must_use = "the part ends where this is dropped"]
pub(crate) struct Part {
    name: &'static str,
    since: Instant,
    stage: bool,
}

/// One of the frame's stages (the input hook, the logic, a UI pass): the app's own time. The first one begins the
/// frame.
pub(crate) fn stage(name: &'static str) -> Part {
    let since = Instant::now();
    RECORDER.with(|recorder| {
        let Ok(mut recorder) = recorder.try_borrow_mut() else { return };
        if !std::mem::replace(&mut recorder.begun, true) {
            recorder.frame.waited = waited(recorder.ended, since);
        }
        recorder.stages += 1;
    });
    Part { name, since, stage: true }
}

/// A named part inside a stage: a step of the logic, the dock, a panel.
pub(crate) fn part(name: &'static str) -> Part {
    Part { name, since: Instant::now(), stage: false }
}

impl Drop for Part {
    fn drop(&mut self) {
        let took = self.since.elapsed();
        // No recorder (the thread ends) or one in use: the part is not counted.
        let _ = RECORDER.try_with(|recorder| {
            let Ok(mut recorder) = recorder.try_borrow_mut() else { return };
            if self.stage {
                recorder.stages = recorder.stages.saturating_sub(1);
                if recorder.stages == 0 {
                    recorder.frame.busy += took;
                }
            }
            recorder.frame.add(Cow::Borrowed(self.name), took);
        });
    }
}

/// What the framework measured for the frame before, in seconds.
pub(crate) fn note_before(seconds: Option<f32>) {
    let before = seconds.and_then(|seconds| Duration::try_from_secs_f32(seconds).ok());
    RECORDER.with(|recorder| {
        if let Ok(mut recorder) = recorder.try_borrow_mut() {
            recorder.frame.before = before;
        }
    });
}

/// Ends the frame, and writes it down when it was slow. `asked` tells whether it asked for another frame at once;
/// `windows` what each window shown in it took, by title, with whether the app's state hides it; `stood` how the app
/// stands, asked for only when the frame is written down. Without a frame begun, nothing ends.
pub(crate) fn end(asked: bool, windows: impl IntoIterator<Item = (String, bool, Duration)>, stood: impl FnOnce() -> String) {
    close(Some(asked), windows, stood);
}

/// Ends a frame that was begun and never drawn (the window is minimized or covered, and only the logic ran), so its
/// time is not added to the next one's. When it came is not counted: nothing was waiting to be seen.
pub(crate) fn begin() {
    close(None, Vec::new(), || "the window was not drawn".to_owned());
}

/// Ends the frame: `drawn` is whether a drawn frame asked for another at once, `None` for a frame that was not drawn.
fn close(drawn: Option<bool>, windows: impl IntoIterator<Item = (String, bool, Duration)>, stood: impl FnOnce() -> String) {
    let now = Instant::now();
    let taken = RECORDER.with(|recorder| {
        let mut recorder = recorder.try_borrow_mut().ok()?;
        if !std::mem::replace(&mut recorder.begun, false) {
            return None;
        }
        recorder.stages = 0;
        recorder.ended = drawn.map(|asked| (now, asked));
        Some(std::mem::take(&mut recorder.frame))
    });
    let Some(mut frame) = taken else { return };
    if drawn.is_none() {
        frame.waited = None;
    }
    for (title, hidden, took) in windows {
        frame.add(Cow::Owned(format!("window \"{title}\"{}", if hidden { " (hidden)" } else { "" })), took);
    }
    if !frame.slow() {
        return;
    }
    let line = frame.line(&stood());
    let write = RECORDER.with(|recorder| {
        let Ok(mut recorder) = recorder.try_borrow_mut() else { return None };
        recorder.seen += 1;
        recorder.last = Some(line.clone());
        if !due(recorder.written, now, recorder.lines) {
            return None;
        }
        recorder.written = Some(now);
        recorder.lines += 1;
        Some(recorder.lines == MOST_LINES)
    });
    if let Some(last) = write {
        log::warn!("{line}");
        if last {
            log::warn!("slow frame: {MOST_LINES} of them are written down, the later ones of this run are only counted");
        }
    }
}

/// Ends the frame of `app`'s window (see [`end`]) with the windows the framework showed in it.
pub(crate) fn end_frame(app: &crate::FilmcraftApp, ctx: &egui::Context) {
    let windows = craft::ui::runtime::windows::take_window_times().into_iter().map(|window| (window.title, window.hidden, window.took));
    end(ctx.has_requested_repaint(), windows, || stood(app, ctx));
}

/// How the app stands: its screen, its windows (size in points, scale, state), and what draws the monitors.
fn stood(app: &crate::FilmcraftApp, ctx: &egui::Context) -> String {
    use craft::ui::runtime::windows::{WindowFacts, WindowHost, WindowLevel};
    let host = WindowHost::of(ctx);
    let window = |facts: Option<WindowFacts>| {
        let Some(facts) = facts else { return "unknown".to_owned() };
        let scale = facts.scale.map_or_else(|| "an unknown scale".to_owned(), |scale| format!("scale {scale}"));
        let state = format!("{:?}", facts.state).to_lowercase();
        format!("{:.0}x{:.0} {scale} {state}{}", facts.inner.width(), facts.inner.height(), if facts.focused { " focused" } else { "" })
    };
    let mode = format!("{:?}", app.ui.mode).to_lowercase();
    let mut stood = format!("{mode} screen; main window {}", window(host.facts(egui::ViewportId::ROOT)));
    for (panel, viewport) in &app.dock_windows {
        let level = app.dock_levels.iter().find(|(held, _)| held == viewport).map_or(WindowLevel::Palette, |(_, level)| *level);
        let level = if level == WindowLevel::Normal { "ordinary" } else { "palette" };
        let _ = write!(stood, "; {level} window {} {}", panel.title(), window(host.facts(*viewport)));
    }
    let _ = write!(stood, "; {} pixels a point; monitors drawn on the {}", ctx.pixels_per_point(), if app.gpu.is_some() { "GPU" } else { "CPU" });
    if app.playback.playing {
        stood.push_str("; playing");
    }
    stood
}

/// The slow frames of this run and the last one's line, for `perf.stats`.
pub(crate) fn seen() -> (u64, Option<String>) {
    RECORDER.with(|recorder| recorder.try_borrow().map(|recorder| (recorder.seen, recorder.last.clone())).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(busy: Duration, waited: Option<Duration>) -> Frame {
        Frame { busy, waited, ..Frame::default() }
    }

    #[test]
    fn a_frame_is_slow_by_the_apps_own_time_or_by_a_start_that_came_late() {
        assert!(!frame(SLOW / 2, None).slow(), "a quick frame");
        assert!(frame(SLOW * 2, None).slow(), "the app's code ran long");
        assert!(frame(SLOW / 2, Some(SLOW * 2)).slow(), "the frame was asked for and came late");
        assert!(!frame(SLOW / 2, Some(SLOW / 2)).slow());
    }

    #[test]
    fn a_frame_that_asked_for_nothing_waits_for_the_user_and_is_not_late() {
        let ended = Instant::now();
        let later = ended + SLOW * 20;
        assert_eq!(waited(Some((ended, false)), later), None, "idle time is no wait");
        assert!(waited(Some((ended, true)), later).is_some_and(|waited| waited >= SLOW), "a frame asked for at once that came late");
        assert_eq!(waited(None, later), None, "the first frame");
    }

    #[test]
    fn the_line_names_the_parts_that_ran_longest_first_and_says_how_the_app_stood() {
        let mut slow = frame(SLOW * 30, Some(SLOW));
        slow.add("logic".into(), SLOW / 10);
        slow.add("window \"Program\" (hidden)".into(), SLOW * 20);
        slow.add("Timeline".into(), SLOW * 2);
        slow.add("idle part".into(), Duration::ZERO);
        let line = slow.line("edit, 2 windows");
        let at = |text: &str| line.find(text).unwrap_or_else(|| panic!("`{text}` is not in `{line}`"));
        assert!(at("Program") < at("Timeline") && at("Timeline") < at("logic"), "{line}");
        assert!(at("logic") < at("edit, 2 windows"), "{line}");
        assert!(!line.contains("idle part"), "a part that took no time is left out: {line}");
    }

    #[test]
    fn a_part_that_runs_in_two_passes_counts_once_with_both_times() {
        let mut two = Frame::default();
        two.add("dock".into(), SLOW);
        two.add("home".into(), SLOW);
        two.add("dock".into(), SLOW * 2);
        assert_eq!(two.parts.len(), 2);
        let dock = two.parts.iter().find(|(name, _)| name == "dock").map(|(_, time)| *time);
        assert!(dock.is_some_and(|time| time > SLOW * 2), "{:?}", two.parts);
    }

    #[test]
    fn lines_keep_apart_and_end_at_the_most() {
        let first = Instant::now();
        assert!(due(None, first, 0));
        assert!(!due(Some(first), first + APART / 2, 1), "too soon after the last line");
        assert!(due(Some(first), first + APART * 2, 1));
        assert!(!due(Some(first), first + APART * 2, MOST_LINES), "the run has its lines");
    }

    #[test]
    fn stages_and_parts_make_a_frame_that_ends_once() {
        // a thread of its own: the recorder is the thread's
        std::thread::spawn(|| {
            begin();
            {
                let _input = stage("input");
            }
            {
                let _ui = stage("ui");
                let _dock = part("dock");
            }
            let names: Vec<String> = RECORDER.with(|recorder| recorder.borrow().frame.parts.iter().map(|(name, _)| name.to_string()).collect());
            assert_eq!(names, ["input", "dock", "ui"], "each part is in the frame once it ended");
            let mut asked_how_it_stood = false;
            end(false, vec![("Program".to_owned(), true, SLOW * 3)], || {
                asked_how_it_stood = true;
                String::new()
            });
            assert!(!asked_how_it_stood, "a quick frame is not written down, however long a window in it took to show");
            assert!(RECORDER.with(|recorder| recorder.borrow().frame.parts.is_empty()), "the next frame starts empty");
            assert_eq!(seen().0, 0);
            // a frame that ran long is counted, and its line kept
            let ui = stage("ui");
            RECORDER.with(|recorder| recorder.borrow_mut().frame.busy = SLOW * 4);
            drop(ui);
            end(true, Vec::new(), || "edit".to_owned());
            let (count, last) = seen();
            assert_eq!(count, 1);
            assert!(last.is_some_and(|line| line.contains("edit")));
            // ended twice: the second end has no frame
            end(true, Vec::new(), || unreachable!("no frame was begun"));
            assert_eq!(seen().0, 1);
            // a frame of which only the logic ran ends where the next one begins, and when it came does not count
            RECORDER.with(|recorder| recorder.borrow_mut().ended = Some((Instant::now() - SLOW * 10, true)));
            drop(stage("logic"));
            assert!(RECORDER.with(|recorder| recorder.borrow().frame.waited).is_some_and(|waited| waited >= SLOW), "the frame came late");
            begin();
            assert_eq!(seen().0, 1, "a frame that was not drawn kept nobody waiting");
            assert!(RECORDER.with(|recorder| recorder.borrow().frame.parts.is_empty()), "its time is not the next frame's");
        })
        .join()
        .unwrap();
    }
}
