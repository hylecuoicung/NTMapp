//! NTMapp: Space, the arrows, Home and End work the transport wherever the mouse clicked last (upstream issues #6444 and
//! #6310). A click puts the keys on what it lands on, and that control used to read Space as another press of itself
//! and to swallow the rest. That a control reached with Tab keeps its Space is `ui_keyboard_focus.rs`'s, that a list
//! keeps its arrows is `keyboard_ui.rs`'s; a floating window's keys are `native_windows_ui.rs`'s, and what moves on the
//! Program picture with the arrows is `transform_handles_ui.rs`'s and `masks_ui.rs`'s.

use std::sync::Arc;

use crate::support::{Drive, Launch, click_an_empty_place, demo_footage, driver, egui_rect};
use egui_kittest::kittest::{By, Queryable as _};
use filmcraft_ui_egui::dock::{LayoutExt as _, PanelKind};
use filmcraft_ui_egui::state::Mode;
use serde_json::json;

driver!(Driver);

/// The keys that move, and what the keymap has them do wherever a panel has no use of its own for them.
const MOVES: [(&str, &str); 8] = [
    ("Down", "playhead.nextEdit"),
    ("Up", "playhead.prevEdit"),
    ("Right", "playhead.stepForward"),
    ("Left", "playhead.stepBack"),
    ("Shift+Right", "playhead.stepForward5"),
    ("Shift+Left", "playhead.stepBack5"),
    ("End", "playhead.end"),
    ("Home", "playhead.start"),
];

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

    /// The element that has the keys; empty while none has them.
    fn keys_on(&mut self) -> String {
        self.ok("ui.inspect", json!({}))["keyboardFocus"]["elementIds"][0].as_str().unwrap_or_default().to_owned()
    }

    /// Clicks with the mouse on the first clip of V1, which takes the keys.
    fn press_clip(&mut self) {
        let clip = format!("timeline.clip.{}", self.first_clip().id.0);
        self.press(&clip, 0.0);
        assert_eq!(self.keys_on(), clip, "premise: the clicked clip has the keys");
    }

    /// Clicks with the mouse on the tab of `panel`, which takes no keys.
    fn press_tab(&mut self, panel: PanelKind) {
        self.press(&format!("panel.tab.{}", panel.id()), 0.0);
        assert_eq!(self.app().ui.focused, panel, "premise: the panel of the tab is in use");
    }

    fn press_clip_then_tab(&mut self, panel: PanelKind) {
        self.press_clip();
        self.press_tab(panel);
    }

    /// Holds the key down that `key` names: a press, and three more as the keyboard repeats it.
    fn hold(&mut self, key: egui::Key) {
        for (pressed, repeat) in [(true, false), (true, true), (true, true), (true, true), (false, false)] {
            let modifiers = egui::Modifiers::NONE;
            self.harness.input_mut().events.push(egui::Event::Key { key, physical_key: Some(key), pressed, repeat, modifiers });
            self.frames(2);
        }
    }

    /// Whether the project has the item `item`.
    fn has_item(&mut self, item: u64) -> bool {
        self.app().session.project.items.contains_key(&filmcraft_project::ItemId(item))
    }

    /// Closes every sequence and makes some items, the last one of them undone.
    fn without_a_sequence(&mut self) -> Vec<u64> {
        while self.app().session.active_sequence().is_some() {
            self.exec("sequence.close", json!({}));
        }
        let items = [4, 5, 6].map(|seconds| self.exec("file.newBarsAndTone", json!({"seconds": seconds}))["item"].as_u64().expect("a new item"));
        self.exec("edit.undo", json!({}));
        self.frames(4);
        items.to_vec()
    }

    /// How many steps can be undone and redone.
    fn steps(&mut self) -> (usize, usize) {
        let history = &self.app().session.history;
        (history.undo.len(), history.redo.len())
    }

    /// How many menus are open.
    fn menus(&self) -> usize {
        craft::ui::runtime::overlay::open_popups(&self.harness.ctx).len()
    }

    /// Clicks with the right button of the mouse at `at`, some frames between the move, the press and the release.
    fn right_click(&mut self, at: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
        for event in [egui::Event::PointerMoved(at), button(true), button(false)] {
            self.harness.input_mut().events.push(event);
            self.frames(4);
        }
    }

    /// Opens the menu of the element `id` with the right button.
    fn open_the_menu(&mut self, id: &str) {
        let at = egui_rect(self.expect_rect(id)).center();
        self.right_click(at);
        assert_eq!(self.menus(), 1, "premise: the menu of {id} is open");
    }

    fn close_the_menu(&mut self) {
        self.key("Escape");
        self.frames(6);
        assert_eq!(self.menus(), 0, "premise: the menu is closed");
    }

    /// Drags with the mouse from `from` to the place `x`, `y` of the way across the panel `over`.
    fn drag_over(&mut self, from: &str, over: PanelKind, (x, y): (f32, f32), modifiers: egui::Modifiers) {
        let from = egui_rect(self.expect_rect(from)).center();
        let to = egui_rect(self.expect_rect(&format!("panel.{}", over.id()))).lerp_inside(egui::vec2(x, y));
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
        let then = |d: &mut Self, events: Vec<egui::Event>, frames: usize| {
            d.harness.input_mut().events.extend(events);
            d.frames(frames);
        };
        then(self, vec![egui::Event::PointerMoved(from)], 1);
        then(self, vec![egui::Event::ModifiersChanged(modifiers), button(from, true)], 1);
        for step in 1..=8 {
            then(self, vec![egui::Event::PointerMoved(from.lerp(to, step as f32 / 8.0))], 1);
        }
        self.frames(3);
        then(self, vec![button(to, false)], 4);
        then(self, vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)], 1);
    }

    /// Drags the tab of `panel` with the mouse to the left third of Program, where it gets a frame of its own.
    fn dock_beside_program(&mut self, panel: PanelKind) {
        let frames = self.app().ui.dock.visible_panels().len();
        self.drag_over(&format!("panel.tab.{}", panel.id()), PanelKind::Program, (0.2, 0.5), egui::Modifiers::NONE);
        assert_eq!(self.app().ui.dock.visible_panels().len(), frames + 1, "premise: {panel:?} has a frame of its own");
    }

    /// Checks that every key of [`MOVES`] does what its command does and nothing else, `after` something.
    fn moves_the_playhead(&mut self, after: &str) {
        let from = self.app().session.sequence_rate().tick_of(170);
        let seek = |d: &mut Driver| {
            d.app().session.set_playhead(from);
            d.frames(2);
        };
        for (key, command) in MOVES {
            seek(self);
            self.exec(command, json!({}));
            let expected = self.app().session.playhead();
            assert_ne!(expected, from, "premise: {command} moves the playhead");
            seek(self);
            let project = self.app().session.project.clone();
            self.key(key);
            assert_eq!(self.app().session.playhead(), expected, "{key} after {after} is {command}");
            assert!(Arc::ptr_eq(&project, &self.app().session.project), "{key} after {after} changes no clip");
        }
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

/// Three clips of a second each on the one video track of a sequence, where Ripple Delete is free to close a gap, and the id
/// of an item of the project that no clip uses.
fn three_mattes() -> (Driver, u64) {
    let (mut d, _) = demo();
    d.exec("file.newSequence", json!({"fps": 30, "video": 1, "audio": 1}));
    let [used, spare] = [(); 2].map(|()| d.exec("file.newColorMatte", json!({"seconds": 1, "color": "#408080"}))["item"].as_u64().expect("a new item"));
    for second in 0..3 {
        d.exec("timeline.place", json!({"item": used, "track": "V1", "seconds": second}));
    }
    d.frames(2);
    (d, spare)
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
    d.ok("ui.panel.show", json!({"panel": "Effect Controls"}));
    for (id, down) in clicks {
        d.press(&id, down);
        d.moves_the_playhead(&format!("a click on {id}"));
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

/// A click on the tab of a panel leaves the keys with the clip clicked before it, which has no use for them any more now
/// that another panel is in use.
#[test]
fn move_keys_move_the_playhead_after_a_click_on_the_tab_of_another_panel() {
    let (mut d, _) = demo();
    for panel in [PanelKind::EffectControls, PanelKind::Project, PanelKind::Effects, PanelKind::Info] {
        d.press_clip_then_tab(panel);
        d.moves_the_playhead(&format!("a clip and the tab of {panel:?}"));
    }
}

/// So does the Window menu, which brings a panel to the front as its shortcut does.
#[test]
fn move_keys_move_the_playhead_after_a_panel_was_picked_in_the_window_menu() {
    let (mut d, _) = demo();
    for panel in [PanelKind::EffectControls, PanelKind::Effects] {
        d.press_clip();
        d.press("menu.Window", 0.0);
        d.frames(3);
        d.press(&format!("menu.window.panel.{}", panel.id()), 0.0);
        d.frames(3);
        assert_eq!(d.app().ui.focused, panel, "premise: the picked panel is in use");
        d.moves_the_playhead(&format!("a clip and {panel:?} in the Window menu"));
    }
}

/// So does a panel dragged by its tab to a place of its own.
#[test]
fn move_keys_move_the_playhead_after_a_panel_was_docked_with_the_mouse() {
    for panel in [PanelKind::EffectControls, PanelKind::Project] {
        let (mut d, _) = demo();
        d.press_clip_then_tab(panel);
        d.dock_beside_program(panel);
        d.moves_the_playhead(&format!("a clip and a drag of {panel:?}"));
        d.press_clip_then_tab(panel);
        d.moves_the_playhead(&format!("a clip and the tab of {panel:?} in its new place"));
    }
}

/// And one torn off with Ctrl into a window, and docked again by the bar of that window.
#[test]
fn move_keys_move_the_playhead_after_a_panel_was_torn_off_and_docked_again() {
    let (mut d, _) = demo();
    d.press_clip_then_tab(PanelKind::EffectControls);
    let ctrl = egui::Modifiers { ctrl: true, command: true, ..egui::Modifiers::NONE };
    d.drag_over("panel.tab.EffectControls", PanelKind::Program, (0.5, 0.5), ctrl);
    assert_eq!(d.app().ui.dock.floating.len(), 1, "premise: the panel has a window");
    d.moves_the_playhead("a clip and a panel that was torn off");
    d.drag_over("panel.float.0.move", PanelKind::Program, (0.2, 0.5), egui::Modifiers::NONE);
    assert!(d.app().ui.dock.floating.is_empty(), "premise: it is docked again");
    d.moves_the_playhead("a clip and a panel that was docked again");
}

/// So does a page picked in the header, whose tab takes the keys.
#[test]
fn move_keys_move_the_playhead_after_a_page_was_picked_in_the_header() {
    let (mut d, _) = demo();
    for page in ["import", "edit"] {
        d.press(&format!("header.mode.{page}"), 0.0);
        assert_eq!(d.keys_on(), format!("header.mode.{page}"), "premise: the tab of the page has the keys");
    }
    d.press_tab(PanelKind::Project);
    d.moves_the_playhead("the Edit page and the tab of Project");
    assert_eq!(d.app().ui.mode, Mode::Edit, "the page stays");
}

/// So does a click on a disabled control, the pan knob of a track with no clip under the playhead: the framework gives the
/// keys to the first gutter between the panels, which moved with them.
#[test]
fn move_keys_move_the_playhead_after_a_click_on_a_disabled_control() {
    let (mut d, _) = demo();
    d.press_tab(PanelKind::AudioClipMixer);
    d.press("clipMixer.A3.pan", 0.0);
    let gutter = "dock.gutter.";
    assert_eq!(d.keys_on(), gutter, "premise: a gutter has the keys");
    let place = d.expect_rect(gutter);
    d.moves_the_playhead("a disabled knob");
    assert_eq!(d.expect_rect(gutter), place, "the panels keep their size");
}

/// Without a sequence there is no playhead to step, and the arrows do nothing: they never run what History has on them.
#[test]
fn arrows_without_a_sequence_undo_nothing() {
    for place in ["nothing", "Project", "Program", "Timeline"] {
        let (mut d, _) = demo();
        d.without_a_sequence();
        if let Some(panel) = [PanelKind::Project, PanelKind::Program, PanelKind::Timeline].into_iter().find(|panel| panel.id() == place) {
            let at = egui_rect(d.expect_rect(&format!("panel.{}", panel.id()))).center();
            d.ok("ui.click", json!({"x": at.x, "y": at.y}));
            d.frames(2);
        }
        let steps = d.steps();
        assert!(steps.0 > 1 && steps.1 > 0, "premise: there are steps to undo and to redo: {steps:?}");
        for key in ["Left", "Right", "Shift+Left", "Shift+Right"] {
            d.key(key);
            assert_eq!(d.steps(), steps, "{key} after a click on {place}");
        }
        d.hold(egui::Key::ArrowLeft);
        assert_eq!(d.steps(), steps, "Left held after a click on {place}");
    }
}

/// An item that is open in Source is stepped through without a sequence too.
#[test]
fn arrows_step_through_an_item_in_source_without_a_sequence() {
    for click in [None, Some("source.picture"), Some("panel.tab.Source")] {
        let (mut d, _) = demo();
        let item = d.without_a_sequence()[0];
        d.exec("source.open", json!({"item": item}));
        d.frames(4);
        assert_eq!(d.app().ui.focused, PanelKind::Source, "premise: Source is in use");
        d.exec("source.setPlayhead", json!({"seconds": 2}));
        d.frames(2);
        if let Some(id) = click {
            d.press(id, 0.0);
        }
        let steps = d.steps();
        let playhead = |d: &mut Driver| d.app().session.state.source_playhead;
        let from = playhead(&mut d);
        d.key("Left");
        let back = playhead(&mut d);
        assert!(back < from, "{click:?}: Left steps back: {from:?} to {back:?}");
        d.key("Right");
        assert_eq!(playhead(&mut d), from, "{click:?}: Right steps forward again");
        d.key("Shift+Left");
        assert!(playhead(&mut d) < back, "{click:?}: Shift+Left goes back further");
        assert_eq!(d.steps(), steps, "{click:?}: nothing is undone");
    }
}

/// The keys go to the commands of the panel in use: in History, Left undoes and Right redoes.
#[test]
fn arrows_after_a_clip_undo_and_redo_in_history() {
    let (mut d, _) = demo();
    let clip = d.first_clip();
    d.press_clip();
    d.key("Cmd+Right");
    let start = |d: &mut Driver| d.app().session.active_sequence().unwrap().find_item(clip.id).unwrap().1.start;
    let nudged = start(&mut d);
    assert_ne!(nudged, clip.start, "premise: the clip moved");
    d.ok("ui.panel.show", json!({"panel": "History"}));
    d.frames(2);
    let playhead = d.app().session.playhead();
    d.key("Left");
    assert_eq!(start(&mut d), clip.start, "Left undoes the move");
    d.key("Right");
    assert_eq!(start(&mut d), nudged, "Right redoes it");
    assert_eq!(d.app().session.playhead(), playhead, "the playhead stays");
}

/// What was clicked in the panel that is in use keeps its keys, although a clip had them before: a keyframe goes to the next
/// one with Right, a row of an effect to the last one with End.
#[test]
fn a_keyframe_and_a_row_of_effect_controls_that_were_clicked_keep_their_keys() {
    let (mut d, _) = demo();
    let clip = d.first_clip().id.0;
    for seconds in [1.0, 2.0, 3.0] {
        d.exec("playhead.set", json!({"seconds": seconds}));
        d.exec("effects.addKeyframe", json!({"clip": clip, "effect": "motion", "param": "scale"}));
    }
    d.press_clip_then_tab(PanelKind::EffectControls);
    let keyframes = d.ids("effectControls.motion.scale.keyframe.");
    d.press(&keyframes[1], 0.0);
    let times: Vec<_> = d.first_clip().effect("motion").unwrap().param("scale").unwrap().keyframes.iter().map(|key| key.time).collect();
    let selected = |d: &mut Driver| d.app().ui.keyframe_selection.iter().map(|key| key.time).collect::<Vec<_>>();
    assert_eq!(selected(&mut d), [times[1]], "premise: the click selects the keyframe");
    let playhead = d.app().session.playhead();
    d.key("Right");
    assert_eq!(selected(&mut d), [times[2]], "Right selects the next keyframe");
    d.key("Left");
    assert_eq!(selected(&mut d), [times[1]], "Left selects the one before");
    let row = "effectControls.effect.motion";
    d.press(row, 0.0);
    assert_eq!(d.keys_on(), row, "premise: the clicked row has the keys");
    d.key("End");
    assert_ne!(d.keys_on(), row, "End goes to the last row");
    d.key("Home");
    assert_eq!(d.app().session.playhead(), playhead, "the playhead stays");
}

/// So does an item in Project.
#[test]
fn a_bin_that_was_clicked_in_project_keeps_its_arrows() {
    let (mut d, _) = demo();
    let bin = format!("project.bin.{}", demo_footage(d.app()).0);
    d.press_clip_then_tab(PanelKind::Project);
    d.press(&bin, 0.0);
    let playhead = d.app().session.playhead();
    d.key("Down");
    let next = d.keys_on();
    assert!(next.starts_with("project.bin.") && next != bin, "Down goes from {bin} to the next bin: {next}");
    d.key("Up");
    assert_eq!(d.keys_on(), bin, "and Up back");
    d.press_tab(PanelKind::Project);
    d.key("Down");
    assert_eq!(d.keys_on(), next, "also after a click on the tab of Project itself");
    assert_eq!(d.app().session.playhead(), playhead, "the playhead stays");
    d.press_tab(PanelKind::EffectControls);
    d.moves_the_playhead("a bin and the tab of Effect Controls");
}

/// Delete and Backspace clear what is selected in the Project panel while it is in use, and nothing where nothing is. The
/// clip that was clicked before stays, though a click on the tab of the panel leaves the keys on it.
#[test]
fn a_key_that_clears_spares_the_clip_while_the_project_panel_is_in_use() {
    for key in ["Delete", "Backspace"] {
        for selected in [true, false] {
            let (mut d, _) = demo();
            let matte = d.exec("file.newColorMatte", json!({"seconds": 1, "color": "#408080"}))["item"].as_u64().expect("a new item");
            let chosen = if selected { vec![matte] } else { Vec::new() };
            d.exec("project.select", json!({"items": chosen}));
            d.press_clip_then_tab(PanelKind::Project);
            let chosen_now: Vec<u64> = d.app().session.state.project_selection.iter().map(|item| item.0).collect();
            assert_eq!(chosen_now, chosen, "premise: the clicks leave the selection of the panel");
            let sequence = d.app().session.active_sequence().unwrap().clone();
            d.key(key);
            assert!(d.app().session.active_sequence().unwrap() == &sequence, "{key}, selected {selected}: no clip goes");
            let there = d.app().session.project.items.contains_key(&filmcraft_project::ItemId(matte));
            assert_eq!(there, !selected, "{key}, selected {selected}: the panel's own item goes if it is selected");
        }
    }
}

/// So does Backspace where it is Ripple Delete, by the Final Cut set or the user's own choice: in a panel with something of
/// its own to clear it still clears that.
#[test]
fn backspace_given_to_ripple_delete_spares_the_clip_while_a_panel_that_clears_is_in_use() {
    let given = [
        ("shortcuts.loadPreset", json!({"name": "Final Cut Pro Compatible"})),
        ("shortcuts.set", json!({"command": "edit.rippleDelete", "keys": "Backspace"})),
    ];
    for (how, what) in given {
        let (mut d, spare) = three_mattes();
        d.exec(how, what);
        let sequence = d.app().session.active_sequence().unwrap().clone();
        for panel in [PanelKind::Project, PanelKind::Script, PanelKind::History] {
            d.ok("ui.panel.show", json!({"panel": panel.id()}));
            d.frames(3);
            d.exec("project.select", json!({"items": [spare]}));
            d.press_clip_then_tab(panel);
            d.key("Backspace");
            d.frames(3);
            assert!(d.app().session.active_sequence().unwrap() == &sequence, "{how}: no clip goes while {panel:?} is in use");
            let there = d.app().session.project.items.contains_key(&filmcraft_project::ItemId(spare));
            assert_eq!(there, panel != PanelKind::Project, "{how}: the selected item goes while Project is in use, not {panel:?}");
            if !there {
                // the undone step is what History has to clear
                d.exec("edit.undo", json!({}));
            }
        }
        assert!(d.has("history.deleteRedoable.ok"), "{how}: History asks about the steps after the current one");
    }
}

/// A key that clears nothing by itself clears nothing in Project because Ripple Delete has it.
#[test]
fn ripple_delete_on_another_key_spares_the_item_that_is_selected_in_project() {
    let (mut d, spare) = three_mattes();
    for key in ["Shift+Delete", "X"] {
        d.exec("shortcuts.set", json!({"command": "edit.rippleDelete", "keys": key}));
        d.exec("project.select", json!({"items": [spare]}));
        d.press_clip_then_tab(PanelKind::Project);
        d.key(key);
        assert!(d.app().session.project.items.contains_key(&filmcraft_project::ItemId(spare)), "{key}");
    }
}

/// A press that finds nothing more to clear in the Timeline goes no further: Ripple Delete, which has the key, cannot run then,
/// and Clear of the Project panel has it too.
#[test]
fn ripple_delete_held_on_a_clip_spares_the_item_that_is_selected_in_project() {
    for keep in [false, true] {
        for held in [false, true] {
            let (mut d, spare) = three_mattes();
            if !keep {
                d.exec("shortcuts.set", json!({"command": "edit.rippleDelete", "keys": "Backspace"}));
            }
            d.exec("shortcuts.set", json!({"command": "edit.rippleDelete", "keys": "Delete", "add": true, "keepConflicts": keep}));
            d.exec("project.select", json!({"items": [spare]}));
            d.press_clip();
            let clip = d.first_clip().id;
            if held {
                d.hold(egui::Key::Delete);
            } else {
                d.key("Delete");
                d.key("Delete");
            }
            let how = format!("both commands keep the key: {keep}, held: {held}");
            assert!(d.app().session.active_sequence().unwrap().find_item(clip).is_none(), "{how}: the clip goes");
            assert!(d.has_item(spare), "{how}: the item stays");
        }
    }
}

/// A bin that is opened in a tab or a window stays selected in the list it was opened from. There it is what is shown, not
/// what is selected, so a key that clears takes an item in it, and never the whole bin.
#[test]
fn delete_in_an_open_bin_spares_the_bin() {
    for how in ["newTab", "newWindow"] {
        for key in ["Delete", "Backspace"] {
            let (mut d, _) = demo();
            let (bin, items) = demo_footage(d.app());
            d.exec("project.view.set", json!({"view": "list"}));
            d.frames(2);
            d.press(&format!("project.bin.{bin}"), 0.0);
            assert_eq!(d.app().ui.project_panel.selected_bin, Some(bin), "premise: the bin is selected");
            d.ok("ui.menu.invoke", json!({"id": "projectPanel.openBin", "params": {"bin": bin, "how": how}}));
            d.frames(4);
            let window = d.app().ui.dock.panels().into_iter().copied().find(|panel| matches!(panel, PanelKind::Bin(_)));
            assert_eq!(window.is_some(), how == "newWindow", "premise: it is open as asked");
            d.press_clip_then_tab(window.unwrap_or(PanelKind::Project));
            let sequence = d.app().session.active_sequence().unwrap().clone();
            let bin_there = |d: &mut Driver| d.app().session.project.root.find_bin(filmcraft_project::BinId(bin)).is_some();
            d.key(key);
            assert!(bin_there(&mut d) && items.iter().all(|item| d.has_item(*item)), "{how}, {key}: the open bin stays with all that is in it");
            assert!(d.app().session.active_sequence().unwrap() == &sequence, "{how}, {key}: and so do the clips");
            let matte = d.exec("file.newColorMatte", json!({"seconds": 1, "color": "#408080", "bin": bin}))["item"].as_u64().expect("a new item");
            d.exec("project.select", json!({"items": [matte]}));
            d.frames(3);
            d.key(key);
            assert!(!d.has_item(matte), "{how}, {key}: an item that is selected in it goes");
            assert!(bin_there(&mut d) && d.app().session.active_sequence().unwrap() == &sequence, "{how}, {key}: and nothing else");
        }
    }
}

/// A panel that was closed is still the one in use, but it shows nothing that a key could clear.
#[test]
fn delete_after_the_project_panel_was_closed_clears_the_clip() {
    let (mut d, spare) = three_mattes();
    d.exec("project.select", json!({"items": [spare]}));
    d.press_clip_then_tab(PanelKind::Project);
    let clip = d.first_clip().id;
    d.ok("ui.menu.invoke", json!({"id": "window.closePanel"}));
    d.frames(4);
    assert!(!d.app().ui.dock.contains(&PanelKind::Project), "premise: the panel is closed");
    d.key("Delete");
    assert!(d.app().session.active_sequence().unwrap().find_item(clip).is_none(), "the clip goes");
    assert!(d.has_item(spare), "the item stays");
}

/// A click on the tab of a panel leaves the keys on what was clicked before, and a key does what it did there: one that has a
/// command in that panel and another one everywhere else, and Delete in each set of shortcuts, which is for the panel in use.
#[test]
fn keys_of_the_panel_clicked_before_work_after_a_click_on_the_tab_of_another() {
    for set in ["FilmCraft Default", "Premiere Pro Compatible", "Final Cut Pro Compatible", "Avid Media Composer Compatible"] {
        let (mut d, spare) = three_mattes();
        d.exec("shortcuts.loadPreset", json!({"name": set}));
        d.exec("project.view.set", json!({"view": "list"}));
        d.press_clip();
        let clip = d.first_clip().id;
        d.press(&format!("project.item.{spare}"), 0.0);
        d.press_tab(PanelKind::Timeline);
        let marked = |d: &mut Driver| d.app().session.active_sequence().unwrap().mark_in;
        assert_eq!(marked(&mut d), None, "premise: nothing is marked");
        d.key("I");
        assert!(marked(&mut d).is_some(), "{set}: I marks the sequence");
        d.key("Delete");
        assert!(d.has_item(spare), "{set}: Delete leaves the item alone while the Timeline is in use");
        assert!(d.app().session.active_sequence().unwrap().find_item(clip).is_none(), "{set}: and clears the clip");

        d.exec("project.select", json!({"items": [spare]}));
        d.press_clip_then_tab(PanelKind::Project);
        let sequence = d.app().session.active_sequence().unwrap().clone();
        d.key("Delete");
        assert!(!d.has_item(spare), "{set}: Delete clears the item while Project is in use");
        assert!(d.app().session.active_sequence().unwrap() == &sequence, "{set}: and leaves the clips alone");
    }
    let (mut d, _) = three_mattes();
    let sequence = d.app().session.state.active_sequence;
    assert!(sequence.is_some(), "premise: a sequence is open");
    d.press_clip_then_tab(PanelKind::Project);
    d.key("Cmd+W");
    assert_ne!(d.app().session.state.active_sequence, sequence, "Cmd+W closes the sequence");
}

/// The arrows of History are for History, also where a set of shortcuts steps the playhead with other keys.
#[test]
fn arrows_undo_nothing_outside_history_in_the_set_for_avid() {
    let (mut d, _) = three_mattes();
    d.exec("shortcuts.loadPreset", json!({"name": "Avid Media Composer Compatible"}));
    d.exec("edit.undo", json!({}));
    d.press_clip();
    let steps = d.steps();
    assert!(steps.0 > 0 && steps.1 > 0, "premise: there is something to undo and to redo");
    for panel in [None, Some(PanelKind::Project), Some(PanelKind::Program)] {
        if let Some(panel) = panel {
            d.press_tab(panel);
        }
        for key in ["Left", "Right"] {
            d.key(key);
            assert_eq!(d.steps(), steps, "{key}, the tab of {panel:?} clicked");
        }
    }
}

/// A panel shown by its key leaves the arrows to the playhead, as a click on its tab does. They change nothing in it: the first
/// control of a mixer is a list, and the arrows pick another mode there.
#[test]
fn move_keys_move_the_playhead_after_a_panel_was_shown_by_its_key() {
    let (mut d, _) = demo();
    for (key, panel) in [
        ("Shift+1", PanelKind::Project),
        ("Shift+3", PanelKind::Timeline),
        ("Shift+4", PanelKind::Program),
        ("Shift+5", PanelKind::EffectControls),
        ("Shift+6", PanelKind::AudioTrackMixer),
        ("Shift+7", PanelKind::Effects),
        ("Shift+8", PanelKind::MediaBrowser),
        ("Shift+9", PanelKind::AudioClipMixer),
    ] {
        d.press_clip();
        d.key(key);
        d.frames(3);
        assert_eq!(d.app().ui.focused, panel, "premise: {key} shows {panel:?}");
        d.moves_the_playhead(key);
    }
}

/// A panel that its key shows takes the keys from the list that was clicked before, and shows where another one filled the
/// window: Delete clears there, not in the list.
#[test]
fn delete_after_a_panel_was_shown_by_its_key_clears_there() {
    for maximized in [false, true] {
        let (mut d, spare) = three_mattes();
        d.exec("project.view.set", json!({"view": "list"}));
        d.press_clip();
        let clip = d.first_clip().id;
        d.press(&format!("project.item.{spare}"), 0.0);
        assert_eq!(d.app().ui.focused, PanelKind::Project, "premise: the list is in use");
        if maximized {
            d.ok("ui.menu.invoke", json!({"id": "window.maximizeFrame"}));
            d.frames(4);
            assert!(!d.has("panel.Timeline"), "premise: the list fills the window");
        }
        d.key("Shift+3");
        d.frames(3);
        assert_eq!(d.app().ui.focused, PanelKind::Timeline, "premise: Shift+3 shows the Timeline");
        assert!(d.has("panel.Timeline"), "maximized before: {maximized}: the Timeline is on show");
        d.key("Delete");
        assert!(d.has_item(spare), "maximized before: {maximized}: the item stays");
        assert!(d.app().session.active_sequence().unwrap().find_item(clip).is_none(), "maximized before: {maximized}: the clip goes");
        d.app().session.set_playhead(filmcraft_time::Tick(0));
        d.key("Right");
        assert!(d.app().session.playhead().0 > 0, "maximized before: {maximized}: the arrows step the playhead");
    }
}

/// A click of the right button puts its panel in use as one of the left does, also where that panel has the keys already,
/// as the Timeline does after a click on the tab of Project: Delete clears the clip then and leaves the project alone.
#[test]
fn delete_after_a_right_click_on_a_clip_clears_the_clip() {
    for selected in [true, false] {
        let (mut d, _) = demo();
        let clip = d.first_clip().id;
        let matte = d.exec("file.newColorMatte", json!({"seconds": 1, "color": "#408080"}))["item"].as_u64().expect("a new item");
        let chosen = if selected { vec![matte] } else { Vec::new() };
        d.exec("project.select", json!({"items": chosen}));
        d.press_clip_then_tab(PanelKind::Project);
        d.open_the_menu(&format!("timeline.clip.{}", clip.0));
        d.close_the_menu();
        let items = d.app().session.project.items.len();
        d.key("Delete");
        assert!(d.app().session.active_sequence().unwrap().find_item(clip).is_none(), "an item selected: {selected}: the clip goes");
        assert_eq!(d.app().session.project.items.len(), items, "an item selected: {selected}: the project keeps its items");
    }
}

/// And a list keeps its arrows, also after a name was typed in it.
#[test]
fn a_bin_that_was_right_clicked_keeps_its_arrows() {
    for rename in [false, true] {
        let (mut d, _) = demo();
        let bin = format!("project.bin.{}", demo_footage(d.app()).0);
        d.press_clip_then_tab(PanelKind::EffectControls);
        d.open_the_menu(&bin);
        if rename {
            d.press("project.binMenu.rename", 0.0);
            d.frames(6);
            assert!(d.harness.ctx.text_edit_focused(), "premise: the name is typed");
            d.key("Enter");
            d.frames(6);
        } else {
            d.close_the_menu();
        }
        let (keys, playhead) = (d.keys_on(), d.app().session.playhead());
        d.key("Down");
        let next = d.keys_on();
        assert!(next.starts_with("project.bin.") && next != keys, "renamed: {rename}: Down goes from {keys} to another bin: {next}");
        assert_eq!(d.app().session.playhead(), playhead, "renamed: {rename}: the playhead stays");
    }
}

/// A click of the right button on a menu is none in the panel that the menu covers.
#[test]
fn a_right_click_on_a_menu_leaves_the_panel_under_it_alone() {
    let (mut d, _) = demo();
    let clip = format!("timeline.clip.{}", d.first_clip().id.0);
    d.open_the_menu(&clip);
    let timeline = egui_rect(d.expect_rect("panel.Timeline"));
    let rows = d.ids("timeline.clipMenu.");
    let over_another = rows.iter().map(|row| egui_rect(d.expect_rect(row)).center()).find(|at| !timeline.contains(*at));
    d.right_click(over_another.expect("premise: the menu reaches over another panel"));
    assert_eq!(d.app().ui.focused, PanelKind::Timeline);
}

/// Text that is typed in one panel keeps the arrows after a click on the tab of another.
#[test]
fn arrows_stay_with_a_text_field_after_a_click_on_the_tab_of_another_panel() {
    let (mut d, _) = demo();
    d.press("project.search", 0.0);
    d.press_tab(PanelKind::EffectControls);
    assert!(d.harness.ctx.text_edit_focused(), "premise: the field still has the keys");
    let from = d.app().session.sequence_rate().tick_of(170);
    d.app().session.set_playhead(from);
    for (key, _) in MOVES {
        d.key(key);
        assert_eq!(d.app().session.playhead(), from, "{key} is the text's");
    }
}

/// A strip of tabs that Tab or a screen reader went to walks its tabs with the arrows, until a click in another group of
/// panels.
#[test]
fn a_tab_strip_reached_without_the_mouse_keeps_its_arrows() {
    let (mut d, _) = demo();
    d.press_clip();
    let reached = (0..60).any(|_| {
        d.key("Tab");
        d.keys_on() == "panel.tab.Source"
    });
    assert!(reached, "premise: Tab gets to the tabs");
    let playhead = d.app().session.playhead();
    d.key("Right");
    assert_eq!(d.keys_on(), "panel.tab.EffectControls", "after Tab, Right goes to the next tab");
    d.press_clip();
    d.harness.get(By::new().predicate(|node| node.author_id() == Some("panel.tab.Source"))).focus();
    d.frames(3);
    assert_eq!(d.keys_on(), "panel.tab.Source", "premise: a screen reader goes to the tab");
    d.key("Right");
    assert_eq!(d.keys_on(), "panel.tab.EffectControls", "and Right to the next one");
    assert_eq!(d.app().session.playhead(), playhead, "the playhead stays");
    d.press_tab(PanelKind::Project);
    d.moves_the_playhead("a strip of tabs and a click on a tab of another");
}

/// So does a control of the header that Tab went to from a panel that floats inside the main window: the panel is no dialog
/// in which Tab says nothing about what gets the keys after it.
#[test]
fn a_control_of_the_header_reached_from_a_floating_panel_keeps_its_arrows() {
    let (mut d, _) = demo();
    d.ok("ui.menu.invoke", json!({"id": "window.floatPanel", "params": {"panel": "Project", "rect": [300.0, 120.0, 680.0, 420.0]}}));
    d.frames(4);
    let bin = format!("project.bin.{}", demo_footage(d.app()).0);
    d.press(&bin, 0.0);
    assert_eq!(d.keys_on(), bin, "premise: the clicked bin has the keys");
    let reached = (0..200).any(|_| {
        d.key("Tab");
        d.keys_on().starts_with("header.")
    });
    assert!(reached, "premise: Tab gets to the header");
    let playhead = d.app().session.playhead();
    d.key("Right");
    assert_eq!(d.app().session.playhead(), playhead, "the playhead stays");
}

/// Where a click lands on nothing that takes the keys, no control has them. The framework gives the arrows to the first
/// canvas of the window then, a monitor's picture or the Timeline, which has no use for them.
#[test]
fn move_keys_move_the_playhead_while_no_control_has_the_keys() {
    let (mut d, _) = demo();
    let nobody = |d: &mut Driver, after: &str| {
        assert!(d.harness.ctx.memory(|memory| memory.focused()).is_none(), "premise: no control has the keys after {after}");
        d.moves_the_playhead(after);
    };
    nobody(&mut d, "the start");
    d.press_tab(PanelKind::EffectControls);
    nobody(&mut d, "the start and the tab of Effect Controls");
    d.press_clip();
    click_an_empty_place(&mut d);
    nobody(&mut d, "a clip and an empty place of Info");
    d.press_tab(PanelKind::Project);
    let bin = demo_footage(d.app()).0;
    d.press(&format!("project.bin.{bin}"), 0.0);
    d.press_tab(PanelKind::Effects);
    nobody(&mut d, "a bin that another tab covers");
    // without a monitor the Timeline is the first canvas
    d.ok("ui.panel.close", json!({"panel": "Program"}));
    d.press_tab(PanelKind::EffectControls);
    let empty = egui_rect(d.expect_rect("timeline.tracks")).lerp_inside(egui::vec2(0.95, 0.95));
    d.ok("ui.click", json!({"x": empty.x, "y": empty.y}));
    d.frames(2);
    nobody(&mut d, "an empty place of the tracks, with no monitor");
}

/// Alt or F10 puts the keys on the menu bar, where the arrows open and walk the menus.
#[test]
fn an_arrow_after_f10_opens_a_menu_and_leaves_the_playhead() {
    let (mut d, _) = demo();
    let clip = d.first_clip().id.0;
    d.press(&format!("timeline.clip.{clip}"), 0.0);
    d.key("Right");
    let playhead = d.app().session.playhead();
    assert_eq!(d.menus(), 0, "premise: no menu is open");
    d.key("F10");
    d.key("Right");
    d.key("Down");
    assert_eq!(d.app().session.playhead(), playhead, "the arrows are the menu bar's");
    assert_eq!(d.menus(), 1, "Down opens the menu");
    d.key("Escape");
    d.key("Escape");
    d.press(&format!("timeline.clip.{clip}"), 0.0);
    d.key("Left");
    assert!(d.app().session.playhead() < playhead, "after a click on a clip they are the transport's again");
}

/// So it does while no control had the keys before.
#[test]
fn an_arrow_after_f10_opens_a_menu_while_no_control_has_the_keys() {
    let (mut d, _) = demo();
    click_an_empty_place(&mut d);
    let from = d.app().session.sequence_rate().tick_of(170);
    d.app().session.set_playhead(from);
    for key in ["F10", "Right", "Down", "Down", "Up"] {
        d.key(key);
        assert_eq!(d.app().session.playhead(), from, "{key} is the menu bar's");
    }
    assert_eq!(d.menus(), 1, "a menu is open");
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
