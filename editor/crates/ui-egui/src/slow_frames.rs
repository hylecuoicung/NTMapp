//! NTMapp: what a slow frame of the window spent its time on, written to the log.
//!
//! A frame in which the app's own code runs for [`SLOW`] or longer, or one that began that late although it had been
//! asked for at once, makes one line in the log: how long the app ran, the parts of it that took the longest (the
//! frame's stages, the steps of the logic, the panels by name, the windows of floated panels by their panel) and how
//! the app stood (its screen, its windows). A machine that is slow where no test machine is can then say where: the
//! lines are in `<data folder>/Logs`, and `perf.stats` carries their count and the last one.
//!
//! Parts overlap: a panel runs inside the dock, the dock inside the UI pass. Each is given the whole time it ran.
//!
//! Whether a frame was asked for at once is what the context's repaint observer hears ([`watch`]): a request with no
//! delay, made while the frame before ran its pass or after that frame. A frame that follows a timer (the poll of the
//! auto-save, a status text that goes away) or the user's next move comes when it comes, and is never late.
//!
//! Nothing here names what the user named: a window is named by its panel and the digits of its viewport, never by
//! its title (the window of a bin carries the bin's name).

use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, PoisonError};

use web_time::{Duration, Instant};

/// A frame this long keeps the hand waiting: a few of them in a row are what a user calls an app that hangs.
pub(crate) const SLOW: Duration = Duration::from_millis(150);
/// Lines are at least this far apart, so an app that is slow all the time does not fill its log.
const APART: Duration = Duration::from_secs(2);
/// After this many lines the further ones are [`RARELY`] apart.
const MOST_LINES: u32 = 200;
/// How far apart the lines are after the first [`MOST_LINES`]: a run of days still says what goes on in it, and its
/// log stays small.
const RARELY: Duration = Duration::from_secs(60);
/// The parts a line names, the longest first.
const NAMED: usize = 12;

/// What one frame took.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Frame {
    /// The app's own code: its input hook, its logic and its UI passes together.
    pub busy: Duration,
    /// How long after it had been asked for at once the frame began: the time the framework and the system took
    /// (painting the frame before, the wait for the screen). `None` for a frame nobody had asked for at once.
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
            let _ = write!(line, ", it began {} ms after it had been asked for", waited.as_millis());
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

/// Where the window's frames stand, for what a request for a repaint means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    /// No frame runs: a request asks for the next one.
    #[default]
    Between,
    /// A frame began and its pass has not (the input hook runs): the frame itself answers a request.
    Begun,
    /// The frame's pass runs: a request asks for the frame after this one.
    Running,
}

/// The requests for a frame at once, as the context's repaint observer hears them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Asked {
    phase: Phase,
    /// The frame that runs, or the one that ran last, asked for another at once.
    by_frame: bool,
    /// When the first request for a frame at once came since the last frame ended.
    since: Option<Instant>,
}

impl Asked {
    /// A request for a repaint with no delay, heard at `now`.
    fn at_once(&mut self, now: Instant) {
        match self.phase {
            Phase::Between => {
                if self.since.is_none() {
                    self.since = Some(now);
                }
            }
            Phase::Begun => {}
            Phase::Running => self.by_frame = true,
        }
    }

    /// A frame begins, the one before it having `ended` then (`None`: it was not drawn, or there was none). Returns
    /// since when this frame was asked for at once, if it was: since the frame before ended when that one asked, else
    /// since the first request after it. Nothing is late after a frame that was not drawn.
    fn begins(&mut self, ended: Option<Instant>) -> Option<Instant> {
        let since = ended.and_then(|ended| if self.by_frame { Some(ended) } else { self.since.map(|since| since.max(ended)) });
        *self = Self { phase: Phase::Begun, by_frame: false, since: None };
        since
    }

    /// The frame's pass runs from here on.
    fn runs(&mut self) {
        if self.phase == Phase::Begun {
            self.phase = Phase::Running;
        }
    }

    /// The frame ended.
    fn ends(&mut self) {
        self.phase = Phase::Between;
    }
}

/// Runs `f` on what the observer heard.
fn heard<R>(heard: &Mutex<Asked>, f: impl FnOnce(&mut Asked) -> R) -> R {
    f(&mut heard.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Which slow frames are written to the log.
#[derive(Clone, Copy, Debug, Default)]
struct Lines {
    /// When the last line was written, and how many there are.
    written: Option<Instant>,
    lines: u32,
    /// How many slow frames were not written since.
    kept_back: u32,
}

impl Lines {
    /// Whether the slow frame that ended at `now` is written down: what its line then says about the ones that were
    /// not and will not be. It counts as written when this says so.
    fn due(&mut self, now: Instant) -> Option<String> {
        let apart = if self.lines < MOST_LINES { APART } else { RARELY };
        if self.written.is_some_and(|written| now.saturating_duration_since(written) < apart) {
            self.kept_back = self.kept_back.saturating_add(1);
            return None;
        }
        self.written = Some(now);
        self.lines = self.lines.saturating_add(1);
        let mut note = String::new();
        let kept_back = std::mem::take(&mut self.kept_back);
        if kept_back > 0 {
            let _ = write!(note, " ({kept_back} more since the last such line)");
        }
        if self.lines == MOST_LINES {
            note.push_str("; from here on the log gets such a line once a minute at most");
        }
        Some(note)
    }
}

#[derive(Default)]
struct Recorder {
    frame: Frame,
    /// The frame has begun: a stage ran since the last one ended.
    begun: bool,
    /// The stages that run now: only the outermost counts as the app's time.
    stages: u32,
    /// When the frame before ended, if it was drawn.
    ended: Option<Instant>,
    /// What the repaint observer hears: it holds the other end ([`watch`]).
    heard: Arc<Mutex<Asked>>,
    /// The lines written.
    lines: Lines,
    /// The slow frames of this run, and the last one's line.
    seen: u64,
    last: Option<String>,
}

thread_local! {
    static RECORDER: RefCell<Recorder> = RefCell::new(Recorder::default());
}

/// Hears every request for a repaint with no delay that `ctx` gets, so that a frame knows whether it had been asked
/// for at once. Called once, by the thread that runs the app's frames, for the context its window runs in.
pub(crate) fn watch(ctx: &egui::Context) {
    let Some(shared) = RECORDER.with(|recorder| recorder.try_borrow().ok().map(|recorder| Arc::clone(&recorder.heard))) else { return };
    ctx.set_repaint_observer(move |info| {
        // Called by the thread that asks, with the context locked: nothing here asks the context for anything.
        if info.delay.is_zero() {
            heard(&shared, |asked| asked.at_once(Instant::now()));
        }
    });
}

/// A part of a frame while it runs: its time goes to the frame when it is dropped.
#[must_use = "the part ends where this is dropped"]
pub(crate) struct Part {
    name: &'static str,
    since: Instant,
    stage: bool,
    /// The frame's pass begins where this stage ends.
    before_pass: bool,
}

/// One of the frame's stages inside its pass (the logic, a UI pass): the app's own time. The first stage of a frame
/// begins it.
pub(crate) fn stage(name: &'static str) -> Part {
    begin_stage(name, false)
}

/// The stage before the frame's pass (the input hook): a repaint asked for while it runs is answered by this very
/// frame; from its end on, a request asks for the frame after.
pub(crate) fn stage_before_pass(name: &'static str) -> Part {
    begin_stage(name, true)
}

fn begin_stage(name: &'static str, before_pass: bool) -> Part {
    let since = Instant::now();
    RECORDER.with(|recorder| {
        let Ok(mut recorder) = recorder.try_borrow_mut() else { return };
        if !std::mem::replace(&mut recorder.begun, true) {
            let asked = heard(&recorder.heard, |asked| asked.begins(recorder.ended));
            recorder.frame.waited = asked.map(|asked| since.saturating_duration_since(asked));
        }
        if !before_pass {
            heard(&recorder.heard, Asked::runs);
        }
        recorder.stages += 1;
    });
    Part { name, since, stage: true, before_pass }
}

/// A named part inside a stage: a step of the logic, the dock, a panel.
pub(crate) fn part(name: &'static str) -> Part {
    Part { name, since: Instant::now(), stage: false, before_pass: false }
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
            if self.before_pass {
                heard(&recorder.heard, Asked::runs);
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

/// Ends the frame, and writes it down when it was slow. `windows` is what each window shown in it took, by the name
/// of its part; `stood` how the app stands, asked for only when the frame is written down. Without a frame begun,
/// nothing ends.
pub(crate) fn end(windows: impl IntoIterator<Item = (String, Duration)>, stood: impl FnOnce() -> String) {
    close(true, windows, stood);
}

/// Ends a frame that was begun and never drawn (the window is minimized or covered, and only the logic ran), so its
/// time is not added to the next one's. When it came is not counted: nothing was waiting to be seen.
pub(crate) fn begin() {
    close(false, Vec::new(), || "the window was not drawn".to_owned());
}

/// Ends the frame, `drawn` or not.
fn close(drawn: bool, windows: impl IntoIterator<Item = (String, Duration)>, stood: impl FnOnce() -> String) {
    let now = Instant::now();
    let taken = RECORDER.with(|recorder| {
        let mut recorder = recorder.try_borrow_mut().ok()?;
        if !std::mem::replace(&mut recorder.begun, false) {
            return None;
        }
        recorder.stages = 0;
        recorder.ended = drawn.then_some(now);
        heard(&recorder.heard, Asked::ends);
        Some(std::mem::take(&mut recorder.frame))
    });
    let Some(mut frame) = taken else { return };
    if !drawn {
        frame.waited = None;
    }
    for (name, took) in windows {
        frame.add(Cow::Owned(name), took);
    }
    if !frame.slow() {
        return;
    }
    let line = frame.line(&stood());
    let note = RECORDER.with(|recorder| {
        let mut recorder = recorder.try_borrow_mut().ok()?;
        recorder.seen += 1;
        recorder.last = Some(line.clone());
        recorder.lines.due(now)
    });
    if let Some(note) = note {
        log::warn!("{line}{note}");
    }
}

/// Ends the frame of `app`'s window (see [`end`]) with the windows the framework showed in it.
pub(crate) fn end_frame(app: &crate::FilmcraftApp, ctx: &egui::Context) {
    let windows = craft::ui::runtime::windows::take_window_times().into_iter().map(|window| {
        let panel = app.dock_windows.iter().find(|(_, viewport)| *viewport == window.viewport).map(|(panel, _)| panel.title());
        (window_part(panel, window.viewport, window.hidden), window.took)
    });
    end(windows, || stood(app, ctx));
}

/// The digits the log names the window of `viewport` by. The painter's lines about a window (`vendor/egui-wgpu`: it
/// took no frame, its paint was slow) carry the same ones.
fn digits(viewport: egui::ViewportId) -> String {
    format!("{viewport:?}").trim_matches('"').to_owned()
}

/// The name of the part that showing a window is: its `panel` when it is a floated panel's, and its digits. Whether
/// the app's state hides it stands with it.
fn window_part(panel: Option<&str>, viewport: egui::ViewportId, hidden: bool) -> String {
    let digits = digits(viewport);
    match (panel, hidden) {
        (Some(panel), false) => format!("window {panel} ({digits})"),
        (Some(panel), true) => format!("window {panel} ({digits}, hidden)"),
        (None, false) => format!("window {digits}"),
        (None, true) => format!("window {digits} (hidden)"),
    }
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
        let _ = write!(stood, "; {level} window {} ({}) {}", panel.title(), digits(*viewport), window(host.facts(*viewport)));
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

    /// A frame that runs its pass and ends; `asks` is whether it asks for another at once meanwhile.
    fn runs_and_ends(asked: &mut Asked, at: Instant, asks: bool) {
        asked.runs();
        if asks {
            asked.at_once(at);
        }
        asked.ends();
    }

    #[test]
    fn a_frame_is_slow_by_the_apps_own_time_or_by_a_start_that_came_late() {
        assert!(!frame(SLOW / 2, None).slow(), "a quick frame");
        assert!(frame(SLOW * 2, None).slow(), "the app's code ran long");
        assert!(frame(SLOW / 2, Some(SLOW * 2)).slow(), "the frame was asked for and came late");
        assert!(!frame(SLOW / 2, Some(SLOW / 2)).slow());
    }

    #[test]
    fn a_frame_can_only_be_late_when_it_was_asked_for_at_once() {
        let mut asked = Asked::default();
        let start = Instant::now();
        // whatever asked for the first frame: there is none before it to be late after
        asked.at_once(start);
        assert_eq!(asked.begins(None), None);
        // a frame that asks for nothing: the next one comes when the user moves, however much later
        runs_and_ends(&mut asked, start, false);
        let ended = start + SLOW;
        assert_eq!(asked.begins(Some(ended)), None, "idle time is no wait");
        // a frame that asks for another at once: that one is due when this one ends
        runs_and_ends(&mut asked, ended, true);
        let ended = ended + SLOW;
        assert_eq!(asked.begins(Some(ended)), Some(ended));
        // and the asking is used up: the frame after it was not asked for
        runs_and_ends(&mut asked, ended, false);
        assert_eq!(asked.begins(Some(ended + SLOW)), None);
    }

    #[test]
    fn a_request_that_comes_after_the_frame_counts_from_when_it_came() {
        let mut asked = Asked::default();
        let start = Instant::now();
        assert_eq!(asked.begins(None), None);
        runs_and_ends(&mut asked, start, false);
        let ended = start + SLOW;
        // a worker's wake-up long after the frame: the frame it gets is not that much late
        let woken = ended + SLOW * 20;
        asked.at_once(woken);
        asked.at_once(woken + SLOW);
        assert_eq!(asked.begins(Some(ended)), Some(woken), "the first request is the one that waits");
        // the frame's own request wins over a later one: it has waited since the frame ended
        runs_and_ends(&mut asked, woken, true);
        asked.at_once(woken + SLOW * 30);
        assert_eq!(asked.begins(Some(woken + SLOW)), Some(woken + SLOW));
    }

    #[test]
    fn what_the_input_hook_asks_for_is_answered_by_its_own_frame() {
        let mut asked = Asked::default();
        let start = Instant::now();
        assert_eq!(asked.begins(None), None);
        // before the pass: this frame draws what was asked for
        asked.at_once(start);
        runs_and_ends(&mut asked, start, false);
        assert_eq!(asked.begins(Some(start + SLOW)), None);
    }

    #[test]
    fn nothing_is_late_after_a_frame_that_was_not_drawn() {
        let mut asked = Asked::default();
        let start = Instant::now();
        assert_eq!(asked.begins(None), None);
        runs_and_ends(&mut asked, start, true);
        asked.at_once(start + SLOW);
        assert_eq!(asked.begins(None), None);
    }

    #[test]
    fn a_timer_is_no_request_for_a_frame_at_once() {
        // a thread of its own: the recorder is the thread's
        std::thread::spawn(|| {
            let ctx = egui::Context::default();
            watch(&ctx);
            let long_ago = || RECORDER.with(|recorder| recorder.borrow_mut().ended = Some(Instant::now() - SLOW * 10));
            let waited = || RECORDER.with(|recorder| recorder.borrow().frame.waited);
            // a frame that asks for the next one in a second, as the poll of the auto-save does
            drop(stage_before_pass("input"));
            {
                let _ui = stage("ui");
                ctx.request_repaint_after(Duration::from_secs(1));
            }
            end(Vec::new(), String::new);
            long_ago();
            drop(stage_before_pass("input"));
            assert_eq!(waited(), None, "the frame came when its timer ran out");
            // one that asks for it at once
            {
                let _ui = stage("ui");
                ctx.request_repaint();
            }
            end(Vec::new(), String::new);
            long_ago();
            drop(stage_before_pass("input"));
            assert!(waited().is_some_and(|waited| waited >= SLOW), "asked for at once, and late: {:?}", waited());
            // and a worker that asks while the app rests: the frame is late from then on, not from the frame before
            {
                let _ui = stage("ui");
            }
            end(Vec::new(), String::new);
            long_ago();
            ctx.request_repaint();
            drop(stage_before_pass("input"));
            assert!(waited().is_some_and(|waited| waited < SLOW * 5), "asked for just now: {:?}", waited());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn the_line_names_the_parts_that_ran_longest_first_and_says_how_the_app_stood() {
        let mut slow = frame(SLOW * 30, Some(SLOW));
        slow.add("logic".into(), SLOW / 10);
        slow.add("window Program (4F2A, hidden)".into(), SLOW * 20);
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
    fn lines_keep_apart_and_become_rare_but_never_end() {
        let mut lines = Lines::default();
        let first = Instant::now();
        assert_eq!(lines.due(first).as_deref(), Some(""), "the first line, with nothing left out");
        assert_eq!(lines.due(first + APART / 2), None, "too soon after the last line");
        let later = lines.due(first + APART * 2).expect("far enough apart");
        assert!(later.contains('1'), "it says that one was left out: {later:?}");
        // an app that is slow for days: one slow frame a second
        let second = Duration::from_secs(1);
        let day: u32 = 24 * 60 * 60;
        let written: Vec<(u32, String)> = (10..3 * day).filter_map(|at| lines.due(first + second * at).map(|note| (at, note))).collect();
        assert!(written.len() < 10_000, "{} lines", written.len());
        // the first ones come often, the later ones rarely, and the line between them says so
        let rare_from: Vec<usize> = written.iter().enumerate().filter(|(_, (_, note))| note.contains("once a minute")).map(|(at, _)| at).collect();
        assert_eq!(rare_from.len(), 1, "one line says that the lines become rare");
        let gap = |at: usize| written[at + 1].0 - written[at].0;
        assert!(gap(rare_from[0] + 1) > gap(0) * 10, "{} s after {} s", gap(rare_from[0] + 1), gap(0));
        // and the last day still has its lines
        assert!(written.iter().filter(|(at, _)| *at > 2 * day).count() > 100);
    }

    #[test]
    fn stages_and_parts_make_a_frame_that_ends_once() {
        // a thread of its own: the recorder is the thread's
        std::thread::spawn(|| {
            begin();
            {
                let _input = stage_before_pass("input");
            }
            {
                let _ui = stage("ui");
                let _dock = part("dock");
            }
            let names: Vec<String> = RECORDER.with(|recorder| recorder.borrow().frame.parts.iter().map(|(name, _)| name.to_string()).collect());
            assert_eq!(names, ["input", "dock", "ui"], "each part is in the frame once it ended");
            let mut asked_how_it_stood = false;
            end(vec![("window Program (4F2A, hidden)".to_owned(), SLOW * 3)], || {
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
            end(Vec::new(), || "edit".to_owned());
            let (count, last) = seen();
            assert_eq!(count, 1);
            assert!(last.is_some_and(|line| line.contains("edit")));
            // ended twice: the second end has no frame
            end(Vec::new(), || unreachable!("no frame was begun"));
            assert_eq!(seen().0, 1);
            // a frame of which only the logic ran ends where the next one begins, and when it came does not count
            RECORDER.with(|recorder| {
                let mut recorder = recorder.borrow_mut();
                recorder.ended = Some(Instant::now() - SLOW * 10);
                heard(&recorder.heard, |asked| *asked = Asked { by_frame: true, ..Asked::default() });
            });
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
