//! NTMapp: one Enter is OK and one Escape is Cancel in a dialog, whatever the mouse clicked in it last. A click gives the
//! keys to what it lands on: a closed drop-down list opened on Enter, a box in a row read the first Escape as the way
//! back to its row, and a time field needed an Enter of its own. `laptop_sweep_ui.rs` presses both keys in every dialog;
//! this is what each kind of control does with them.

use crate::support::{Drive, Launch, builder, demo_session, driver, in_browser_dir};
use egui::Key;
use egui_kittest::kittest::{By, NodeT as _, Queryable as _};
use serde_json::json;

driver!(Driver);

impl Driver {
    /// Taps `key` as the keyboard does. The app looks through the window's events before the channel adds those of a
    /// `ui.key`.
    fn tap(&mut self, key: Key) {
        for pressed in [true, false] {
            let modifiers = egui::Modifiers::NONE;
            self.harness.input_mut().events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
            self.frames(2);
        }
    }

    /// The key of the control that has the keyboard.
    fn focused_key(&self) -> Option<String> {
        self.harness.query(By::new().predicate(|node| node.is_focused())).and_then(|node| node.accesskit_node().author_id().map(str::to_owned))
    }

    /// Types `text` over what the field `id` holds.
    fn retype(&mut self, id: &str, text: &str) {
        self.click(id);
        self.ok("ui.key", json!({"key": "Cmd+A"}));
        self.ok("ui.type", json!({"text": text}));
        self.frames(2);
    }

    fn video_tracks(&mut self) -> usize {
        self.app().session.active_sequence().unwrap().video_tracks.len()
    }
}

/// The list takes Enter while it is open, and leaves it to the dialog once it is closed.
#[test]
fn enter_is_ok_after_a_click_on_a_drop_down_list() {
    let mut d = Driver::demo();
    let tracks = d.video_tracks();
    d.menu("sequence.addTracks");
    d.click("addTracks.video.placement");
    d.tap(Key::Enter);
    assert!(d.has("addTracks.ok"), "the open list takes Enter");
    assert_eq!(d.video_tracks(), tracks);
    d.tap(Key::Enter);
    assert!(!d.has("addTracks.ok"), "the next Enter is OK");
    assert!(d.video_tracks() > tracks, "which adds the track");
}

#[test]
fn a_clicked_box_in_a_row_leaves_enter_and_escape_to_its_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = Driver::open(in_browser_dir(demo_session(), dir.path()), builder());
    for (key, kept) in [(Key::Escape, false), (Key::Enter, true)] {
        let before = d.app().session.prefs.media_browser.columns.clone();
        d.menu("mediaBrowser.menu.editColumns");
        d.click("mediaBrowser.columns.Audio Info");
        d.tap(key);
        assert!(!d.has("mediaBrowser.columns.ok"), "one {key:?} closes the dialog");
        assert_eq!(d.app().session.prefs.media_browser.columns != before, kept, "{key:?}");
    }
}

/// A control that Tab went to is pressed by Enter as ever.
#[test]
fn enter_opens_a_list_that_tab_went_to() {
    let mut d = Driver::demo();
    let tracks = d.video_tracks();
    d.menu("sequence.addTracks");
    let list = "addTracks.video.placement";
    let reached = (0..12).any(|_| {
        d.tap(Key::Tab);
        d.focused_key().as_deref() == Some(list)
    });
    assert!(reached, "premise: Tab goes to the list");
    d.tap(Key::Enter);
    assert!(d.has("addTracks.ok"), "Enter is the list's");
    assert_eq!(d.video_tracks(), tracks);
}

/// One Enter takes the typed time and is the dialog's OK; a text that is no time keeps the dialog open.
#[test]
fn enter_in_a_time_field_is_ok() {
    let mut d = Driver::demo();
    let marker = d.exec("markers.add", json!({"frame": 30, "name": "Review"}))["marker"].clone();
    let start = |d: &mut Driver| d.app().session.active_sequence().unwrap().markers.iter().find(|m| marker == json!(m.id.0)).unwrap().start;
    let before = start(&mut d);
    d.ok("ui.menu.invoke", json!({"id": "markers.properties", "params": {"marker": marker}}));
    d.frames(3);
    d.retype("markerProperties.time", "later");
    d.tap(Key::Enter);
    assert!(d.has("markerProperties.time"), "a wrong time is still there to be corrected");
    assert_eq!(start(&mut d), before);
    d.retype("markerProperties.time", "00:00:03:00");
    d.tap(Key::Enter);
    assert!(!d.has("markerProperties.time"), "one Enter is OK");
    assert!(start(&mut d) > before, "with the time that was typed");
}

#[test]
fn enter_in_the_duration_of_a_transition_is_ok() {
    // frames as far apart as a display's, for the double click
    let mut d = Driver::open(demo_session(), builder().with_step_dt(1.0 / 60.0));
    let transitions = |d: &mut Driver| d.app().session.active_sequence().unwrap().video_tracks[0].transitions.clone();
    let before = transitions(&mut d).into_iter().find(|x| x.from.is_some() && x.to.is_some()).expect("a transition between two clips");
    let [x, y, width, height] = d.expect_rect(&format!("timeline.transition.{}", before.id.0));
    d.ok("ui.click", json!({"x": x + width / 2.0, "y": y + height / 2.0, "count": 2}));
    d.frames(3);
    d.retype("transitionDuration.value", "00:00:00:06");
    d.tap(Key::Enter);
    assert!(!d.has("transitionDuration.value"), "one Enter is OK");
    let after = transitions(&mut d).into_iter().find(|x| x.id == before.id).unwrap();
    assert!(after.duration < before.duration, "with the time that was typed: {:?}, {:?}", before.duration, after.duration);
}

/// Export Frame has the keys as soon as it is open: they went to the Timeline behind it.
#[test]
fn export_frame_has_the_keys_from_the_start() {
    let mut d = Driver::demo();
    d.menu("file.exportFrame");
    let playhead = d.app().session.playhead();
    for key in [Key::Space, Key::ArrowRight, Key::Home] {
        d.tap(key);
        assert!(!d.app().playback.playing, "{key:?} plays nothing");
        assert_eq!(d.app().session.playhead(), playhead, "{key:?} moves nothing");
    }
    d.tap(Key::Escape);
    assert!(!d.has("exportFrame.export"), "one Escape closes it");
}
