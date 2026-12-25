//! NTMapp: headless UI tests of a track header's buttons (craft-libs #8300). At the height tracks open with, a header
//! has two lines, its buttons on the upper one and the track's name under them: every button takes a click where it is
//! drawn, and a double click on the name's line still changes the track's height.

use crate::support::{Drive, Launch, builder, demo_session, driver};
use filmcraft_project::Sequence;
use serde_json::json;

driver! {
    Driver;
    fn after_ok(&mut self) {
        self.frames(2);
    }
}

/// From the middle of a track header to the middle of either of its two lines.
const LINE: f64 = 8.0;

impl Driver {
    /// Clicks header button `id`'s column `count` times, `down` points under the header's middle.
    fn click_column(&mut self, id: &str, down: f64, count: u32) {
        let [x, y, w, h] = self.expect_rect(id);
        self.ok("ui.click", json!({"x": x + w / 2.0, "y": y + h / 2.0 + down, "count": count}));
    }

    fn read(&mut self, read: fn(&Sequence) -> bool) -> bool {
        read(self.app().session.active_sequence().expect("a sequence"))
    }
}

#[test]
fn the_buttons_on_the_upper_line_of_a_track_header_take_their_clicks() {
    let mut d = Driver::demo();
    let buttons: [(&str, fn(&Sequence) -> bool); 5] = [
        ("timeline.track.V1.enabled", |q| q.video_tracks[0].enabled),
        ("timeline.track.V1.syncLock", |q| q.video_tracks[0].sync_lock),
        ("timeline.track.A1.muted", |q| q.audio_tracks[0].muted),
        ("timeline.track.A1.solo", |q| q.audio_tracks[0].solo),
        ("timeline.track.A1.syncLock", |q| q.audio_tracks[0].sync_lock),
    ];
    for (id, state) in buttons {
        let before = d.read(state);
        d.click_column(id, -LINE, 1);
        assert_ne!(d.read(state), before, "a click on {id} toggles it");
    }
}

#[test]
fn a_double_click_under_the_buttons_of_a_track_header_changes_the_tracks_height() {
    // Frames as on a display: at the harness's own quarter of a second the two presses are two single clicks.
    let mut d = Driver::open(demo_session(), builder().with_step_dt(1.0 / 60.0));
    let (height, shown) = (d.app().ui.timeline.video_track_h, d.read(|q| q.video_tracks[0].enabled));
    d.click_column("timeline.track.V1.enabled", LINE, 2);
    assert_ne!(d.app().ui.timeline.video_track_h, height, "the track's height changes");
    assert_eq!(d.read(|q| q.video_tracks[0].enabled), shown, "and the button above the line does not");
}
