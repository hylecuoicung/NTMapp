//! NTMapp: Space, the arrows, Home and End work the transport wherever the mouse clicked last (upstream issues #6444 and
//! #6310). A click puts the keys on what it lands on, and that control used to read Space as another press of itself
//! and to swallow the rest. That a control reached with Tab keeps its Space is `ui_keyboard_focus.rs`'s, that a list
//! keeps its arrows is `keyboard_ui.rs`'s; a floating window's keys are `native_windows_ui.rs`'s.

use crate::support::{Drive, Launch, demo_footage, driver, egui_rect};
use egui_kittest::kittest::{By, Queryable as _};
use serde_json::json;

driver!(Driver);

impl Driver {
    /// Clicks with the mouse on the element `id`, `down` points under its middle.
    fn press(&mut self, id: &str, down: f32) {
        let at = egui_rect(self.expect_rect(id)).center() + egui::vec2(0.0, down);
        self.ok("ui.click", json!({"x": at.x, "y": at.y}));
        self.frames(2);
    }

    /// Taps Space and gives whether the sequence plays then.
    fn space(&mut self) -> bool {
        self.key("Space");
        self.app().playback.playing
    }

    fn key(&mut self, key: &str) {
        self.ok("ui.key", json!({"key": key}));
        self.frames(2);
    }

    /// The first clip of V1.
    fn first_clip(&mut self) -> filmcraft_project::TrackItem {
        self.app().session.active_sequence().expect("the demo sequence").video_tracks[0].items[0].clone()
    }
}

/// The demo with the Project panel in front, and the id of the first clip on `audio_tracks[0]`.
fn demo() -> (Driver, u64) {
    let mut d = Driver::demo();
    d.ok("ui.panel.show", json!({"panel": "Project"}));
    d.frames(2);
    let clip = d.app().session.active_sequence().expect("the demo sequence").audio_tracks[0].items[0].id.0;
    (d, clip)
}

#[test]
fn space_plays_and_stops_after_a_click_on_a_control() {
    let (mut d, audio) = demo();
    let video = d.first_clip().id.0;
    let (bin, _) = demo_footage(d.app());
    let clicks = [
        (format!("timeline.clip.{video}"), 0.0),
        (format!("timeline.clip.{audio}.volume"), 0.0),
        // on the upper of the header's two lines, where its buttons are
        ("timeline.track.V1.target".to_owned(), -8.0),
        ("timeline.toggle.snap".to_owned(), 0.0),
        (format!("project.bin.{bin}"), 0.0),
        ("tools.Razor".to_owned(), 0.0),
    ];
    for (id, down) in clicks {
        d.press(&id, down);
        let pressed = (d.app().session.state.snapping, d.app().session.targeting());
        assert!(!d.app().playback.playing, "{id}: nothing plays before the key");
        assert!(d.space(), "{id}: Space plays after a click on it");
        assert!(!d.space(), "{id}: and stops");
        assert_eq!((d.app().session.state.snapping, d.app().session.targeting()), pressed, "{id}: Space pressed no button");
    }
}

/// The repeats of a held Space neither stop what its press started nor reach the control.
#[test]
fn a_held_space_plays_once_after_a_click_on_a_volume_line() {
    let (mut d, audio) = demo();
    d.press(&format!("timeline.clip.{audio}.volume"), 0.0);
    for repeat in [false, true, true] {
        let (key, modifiers) = (egui::Key::Space, egui::Modifiers::NONE);
        d.harness.input_mut().events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat, modifiers });
        d.frames(2);
        assert!(d.app().playback.playing, "repeat: {repeat}");
    }
}

#[test]
fn space_is_typed_while_a_text_field_has_the_keys() {
    let (mut d, _) = demo();
    d.press("project.search", 0.0);
    assert!(d.harness.ctx.text_edit_focused(), "premise: the click puts the keys in the field");
    assert!(!d.space(), "Space is the text's");
}

/// A number that is entered gives the keys back after a click in its field only: a field that Tab or a screen reader went
/// to keeps them, and Tab goes on from there.
#[test]
fn a_number_field_reached_without_the_mouse_keeps_the_keys_after_enter() {
    let mut d = Driver::demo();
    d.ok("ui.set", json!({"workspace": "Captions and Graphics"}));
    d.exec("captions.newTrack", json!({"format": "Subtitle"}));
    d.exec("captions.add", json!({"text": "Hello", "seconds": 1.0}));
    d.click("text.tab.Captions");
    d.frames(3);
    let focused = |d: &mut Driver| d.ok("ui.inspect", json!({}))["keyboardFocus"]["elementIds"][0].as_str().unwrap_or_default().to_owned();
    let size = "text.captions.style.size";
    d.harness.get(By::new().predicate(|node| node.author_id() == Some("text.captions.style.size"))).focus();
    d.frames(3);
    assert_eq!(focused(&mut d), size, "premise: the keys are in the field");
    d.key("Cmd+A");
    d.ok("ui.type", json!({"text": "60"}));
    d.key("Enter");
    d.frames(4);
    assert_eq!(focused(&mut d), size, "Enter leaves them there");
    d.key("Tab");
    let next = focused(&mut d);
    assert!(next != size && next.starts_with("text.captions."), "Tab goes on in the panel: {next}");
    // the same number with a click in the field first
    d.press(size, 0.0);
    d.key("Cmd+A");
    d.ok("ui.type", json!({"text": "50"}));
    d.key("Enter");
    d.frames(4);
    assert_ne!(focused(&mut d), size, "after a click they are the transport's again");
    assert!(d.space(), "and Space plays");
}

/// Up, Down, Home, End and the frame steps do what their commands do.
#[test]
fn move_keys_move_the_playhead_after_a_click_in_the_timeline_or_a_monitor() {
    let (mut d, audio) = demo();
    let video = d.first_clip().id.0;
    let clicks = [
        (format!("timeline.clip.{video}"), 0.0),
        // shows the clip just clicked
        ("effectControls.ruler".to_owned(), 0.0),
        (format!("timeline.clip.{audio}.volume"), 0.0),
        ("timeline.track.V1.target".to_owned(), -8.0),
        ("timeline.ruler".to_owned(), 0.0),
        ("program.picture".to_owned(), 0.0),
        ("program.scrubBar".to_owned(), 0.0),
        ("tools.Razor".to_owned(), 0.0),
    ];
    let commands = [
        ("Down", "playhead.nextEdit"),
        ("Up", "playhead.prevEdit"),
        ("Right", "playhead.stepForward"),
        ("Left", "playhead.stepBack"),
        ("End", "playhead.end"),
        ("Home", "playhead.start"),
    ];
    let from = d.app().session.sequence_rate().tick_of(170);
    let seek = |d: &mut Driver| {
        d.app().session.set_playhead(from);
        d.frames(2);
    };
    d.ok("ui.panel.show", json!({"panel": "Effect Controls"}));
    for (id, down) in clicks {
        d.press(&id, down);
        for (key, command) in commands {
            seek(&mut d);
            d.exec(command, json!({}));
            let expected = d.app().session.playhead();
            assert_ne!(expected, from, "premise: {command} moves the playhead");
            seek(&mut d);
            d.key(key);
            assert_eq!(d.app().session.playhead(), expected, "{id}: {key} after a click on it is {command}");
        }
    }
}

/// So do the arrows with a modifier: the clip the mouse selected moves a frame.
#[test]
fn a_clicked_clip_nudges_with_cmd_right() {
    let (mut d, _) = demo();
    let clip = d.first_clip();
    d.press(&format!("timeline.clip.{}", clip.id.0), 0.0);
    d.key("Cmd+Right");
    let step = d.app().session.sequence_rate().frame_duration();
    assert_eq!(d.app().session.active_sequence().unwrap().find_item(clip.id).unwrap().1.start, clip.start + step);
}

/// Alt or F10 puts the keys on the menu bar, where the arrows open and walk the menus.
#[test]
fn an_arrow_after_f10_opens_a_menu_and_leaves_the_playhead() {
    let (mut d, _) = demo();
    let clip = d.first_clip().id.0;
    d.press(&format!("timeline.clip.{clip}"), 0.0);
    d.key("Right");
    let playhead = d.app().session.playhead();
    let menus = |d: &Driver| craft::ui::runtime::overlay::open_popups(&d.harness.ctx).len();
    assert_eq!(menus(&d), 0, "premise: no menu is open");
    d.key("F10");
    d.key("Right");
    d.key("Down");
    assert_eq!(d.app().session.playhead(), playhead, "the arrows are the menu bar's");
    assert_eq!(menus(&d), 1, "Down opens the menu");
    d.key("Escape");
    d.key("Escape");
    d.press(&format!("timeline.clip.{clip}"), 0.0);
    d.key("Left");
    assert!(d.app().session.playhead() < playhead, "after a click on a clip they are the transport's again");
}

/// Tab in a dialog says nothing about the clip that has the keys again once the dialog is gone.
#[test]
fn space_and_arrows_work_after_a_dialog_in_which_tab_was_pressed() {
    let (mut d, _) = demo();
    let clip = d.first_clip().id.0;
    d.press(&format!("timeline.clip.{clip}"), 0.0);
    d.key("Cmd+R");
    let fields = |d: &mut Driver| d.elements("speedDuration").len();
    assert!(fields(&mut d) > 0, "premise: Speed/Duration is open");
    d.key("Tab");
    d.key("Tab");
    d.key("Escape");
    d.frames(10);
    assert_eq!(fields(&mut d), 0, "premise: it is closed");
    assert!(d.space(), "Space plays");
    assert!(!d.space(), "and stops");
    let (from, step) = (d.app().session.sequence_rate().tick_of(170), d.app().session.sequence_rate().frame_duration());
    d.app().session.set_playhead(from);
    d.key("Right");
    assert_eq!(d.app().session.playhead(), from + step, "Right steps a frame");
}

/// Export Frame holds the keys while it is open: no Space, arrow or Delete reaches the sequence behind it.
#[test]
fn keys_in_export_frame_leave_the_sequence_alone() {
    let (mut d, _) = demo();
    let clip = d.first_clip().id.0;
    d.press(&format!("timeline.clip.{clip}"), 0.0);
    d.ok("ui.menu.invoke", json!({"id": "file.exportFrame", "params": {"monitor": "program"}}));
    d.frames(3);
    let (sequence, playhead) = (d.app().session.active_sequence().unwrap().clone(), d.app().session.playhead());
    for id in ["exportFrame.import", "exportFrame.import"] {
        d.press(id, 0.0);
        assert!(!d.space(), "Space plays nothing");
        for key in ["Right", "Down", "Home", "Delete"] {
            d.key(key);
            assert_eq!(d.app().session.playhead(), playhead, "{key} leaves the playhead alone");
        }
    }
    assert!(d.app().session.active_sequence().unwrap() == &sequence, "and the clips stay");
    assert!(!d.elements("exportFrame").is_empty(), "the dialog is still open");
    d.key("Escape");
    d.frames(3);
    assert!(d.elements("exportFrame").is_empty(), "Escape closes it");
    assert!(d.space(), "and Space plays again");
}
