//! NTMapp: a paused app comes to rest (storytold/filmcraft#6552): once the picture of a paused
//! sequence is there, no pass asks for the next one, whatever is open. An app that keeps asking draws
//! the window at the display's rate for nothing, which costs a laptop its battery and its fan's quiet.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::support::{AppHarness, Drive, Launch, builder, demo_session, driver};
use serde_json::json;

driver!(Driver);

/// Passes a second apart or more are timers (auto-save, growing files), not a busy app.
const TIMER: Duration = Duration::from_millis(500);

/// What the last pass asked for that keeps the app from resting: another pass at once in one of its
/// windows, or the same pass run again.
pub fn unrest(h: &AppHarness) -> Option<String> {
    let output = h.output();
    let again: Vec<String> = output.platform_output.request_discard_reasons.iter().map(ToString::to_string).collect();
    if !again.is_empty() {
        return Some(format!("the pass again: {}", again.join(", ")));
    }
    let soon = output.viewport_output.values().any(|window| window.repaint_delay < TIMER);
    soon.then(|| format!("the next pass: {}", h.ctx.repaint_causes().iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")))
}

/// Animations as in the app: the harness turns them off, and one that never ends is what this looks for.
pub fn animate(h: &AppHarness) {
    h.ctx.global_style_mut(|style| style.animation_time = egui::Style::default().animation_time);
}

/// Whether the app rests for a second of its time (60 passes that ask for no more), within a minute
/// for what it still has to do; else what it asked for, and how often.
pub fn comes_to_rest(what: &str, mut frame: impl FnMut() -> Option<String>) -> Result<(), String> {
    let start = Instant::now();
    let (mut resting, mut asked) = (0, BTreeMap::<String, usize>::new());
    while resting < 60 {
        match frame() {
            Some(why) => {
                resting = 0;
                *asked.entry(why).or_default() += 1;
            }
            None => resting += 1,
        }
        if start.elapsed() > Duration::from_secs(60) {
            return Err(format!("{what} never rests, asking for {asked:#?}"));
        }
        // the frames and waveforms being made in the background get their turn
        std::thread::sleep(Duration::from_millis(3));
    }
    Ok(())
}

impl Driver {
    fn rests(&mut self, what: &str) -> Result<(), String> {
        comes_to_rest(what, || {
            self.frames(1);
            unrest(&self.harness)
        })
    }
}

#[test]
fn a_paused_app_rests_in_every_workspace_and_on_the_export_page() {
    let mut d = Driver::open(demo_session(), builder().with_step_dt(1.0 / 60.0));
    animate(&d.harness);
    d.exec("playhead.set", json!({"frame": 7}));
    let mut busy: Vec<String> = Vec::new();
    for workspace in ["editing", "assembly", "color", "effects", "audio", "captionsandgraphics", "linedscript", "allpanels", "vertical"] {
        d.menu(&format!("window.workspace.{workspace}"));
        busy.extend(d.rests(workspace).err());
    }
    d.menu("window.workspace.editing");
    d.ok("ui.menu.invoke", json!({"id": "window.floatPanel", "params": {"panel": "Program", "rect": [300.0, 120.0, 680.0, 420.0]}}));
    busy.extend(d.rests("a floated Program monitor").err());
    d.menu("mode.export");
    busy.extend(d.rests("the Export page").err());
    d.menu("mode.edit");
    busy.extend(d.rests("editing after Export").err());
    assert!(busy.is_empty(), "{}", busy.join("\n"));
}

/// A message that comes while nothing moves goes away by itself after its eight seconds: each pass that shows it asks
/// for the next.
#[test]
fn a_message_goes_away_from_a_paused_app() {
    let mut d = Driver::open(demo_session(), builder().with_step_dt(0.5));
    d.rests("before the message").unwrap();
    d.app().status("Something ended");
    for _ in 0..40 {
        d.frames(1);
        if d.app().ui.status.is_empty() {
            return;
        }
        let wait = d.harness.output().viewport_output.values().map(|window| window.repaint_delay).min();
        assert!(wait.is_some_and(|wait| wait <= Duration::from_secs(1)), "nobody wakes the app for the message: {wait:?}");
    }
    panic!("the message stays: {}", d.app().ui.status);
}
