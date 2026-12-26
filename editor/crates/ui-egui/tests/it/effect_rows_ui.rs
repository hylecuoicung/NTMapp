//! NTMapp: a number being typed in Effect Controls is changed by the keys alone. The wheel scrolls what the pointer is
//! over, as in other editors, and the keyboard stays with its parameter however far the list scrolls.

use std::collections::BTreeMap;

use crate::support::{Drive, Launch, builder, demo_session, driver};
use egui::{Key, MouseWheelUnit, Pos2, pos2, vec2};
use egui_kittest::kittest::{By, NodeT as _, Queryable as _};
use serde_json::json;

driver!(Driver);

const SCALE: &str = "effectControls.motion.scale";
/// About the height of a row.
const ROW: f32 = 22.0;

impl Driver {
    /// The demo in the window of a small laptop, with its first clip in Effect Controls.
    fn with_a_clip() -> Self {
        let mut d = Driver::open(demo_session(), builder().with_size(vec2(1366.0, 700.0)));
        let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[0].id;
        d.exec("timeline.select", json!({"clips": [clip.0]}));
        d.ok("ui.panel.show", json!({"panel": "EffectControls"}));
        d.frames(3);
        d
    }

    /// Types 37 for the Scale of the clip, and leaves the keys there.
    fn type_a_scale(&mut self) {
        self.click(SCALE);
        assert_eq!(self.focused_key().as_deref(), Some(SCALE), "premise: a click puts the keys in the field");
        self.ok("ui.key", json!({"key": "Cmd+A"}));
        self.ok("ui.type", json!({"text": "37"}));
        self.frames(2);
    }

    /// The Scale of the clip.
    fn scale(&mut self) -> f64 {
        let session = &self.app().session;
        let clip = &session.active_sequence().unwrap().video_tracks[0].items[0];
        clip.effect("motion").unwrap().param("scale").unwrap().f64_at(clip.source_time_at(session.playhead()))
    }

    /// Every other parameter in the sequence with its value.
    fn others(&mut self) -> BTreeMap<String, String> {
        let sequence = self.app().session.active_sequence().unwrap();
        let items = sequence.video_tracks.iter().chain(&sequence.audio_tracks).flat_map(|track| &track.items);
        items
            .flat_map(|item| item.effects.iter().map(move |effect| (item.id.0, effect)))
            .flat_map(|(clip, effect)| effect.params.iter().map(move |(id, param)| (format!("{clip}.{}.{id}", effect.effect), format!("{param:?}"))))
            .filter(|(id, _)| !id.ends_with(".motion.scale"))
            .collect()
    }

    /// The controls of the rows in view with their places.
    fn rows(&mut self) -> Vec<(String, String)> {
        self.elements("effectControls.").iter().map(|e| (e["id"].to_string(), e["rect"].to_string())).collect()
    }

    /// The key of the control that has the keyboard.
    fn focused_key(&self) -> Option<String> {
        self.harness.query(By::new().predicate(|node| node.is_focused())).and_then(|node| node.accesskit_node().author_id().map(str::to_owned))
    }

    /// Turns the wheel with the pointer at `at`.
    fn wheel(&mut self, at: Pos2, unit: MouseWheelUnit, by: f32) {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.frames(1);
        self.harness.input_mut().events.push(egui::Event::MouseWheel {
            unit,
            delta: vec2(0.0, by),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        self.frames(20);
    }

    /// Taps `key` as the keyboard does.
    fn tap(&mut self, key: Key) {
        for pressed in [true, false] {
            let modifiers = egui::Modifiers::NONE;
            self.harness.input_mut().events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
            self.frames(2);
        }
    }
}

/// However far the list scrolls while a number is being typed, the number and the keys stay with their parameter.
#[test]
fn a_typed_number_stays_with_its_parameter_while_the_list_scrolls() {
    let mut wrong = Vec::new();
    for rows in [1, 2, 3, 4, 5, 6, 8, 10, 12, 16, 60_u8] {
        for enter in [true, false] {
            let mut d = Driver::with_a_clip();
            let others = d.others();
            d.type_a_scale();
            let (undo, in_view) = (d.app().session.history.undo.len(), d.rows());
            // over the names of the rows
            let panel = d.expect_rect("panel.EffectControls");
            d.wheel(pos2(panel[0] as f32 + 40.0, (panel[1] + panel[3] / 2.0) as f32), MouseWheelUnit::Point, -ROW * f32::from(rows));
            let moved = d.rows() != in_view;
            let focused = d.focused_key();
            if enter {
                d.tap(Key::Enter);
            } else {
                // a press on the panel's empty footer
                d.ok("ui.click", json!({"x": panel[0] + 4.0, "y": panel[1] + panel[3] - 4.0}));
                d.frames(4);
            }
            let (entered, steps) = (d.scale(), d.app().session.history.undo.len() - undo);
            let changed: Vec<String> = d.others().into_iter().filter(|(id, value)| others.get(id) != Some(value)).map(|(id, _)| id).collect();
            if !moved || entered != 37.0 || steps != 1 || focused.as_deref() != Some(SCALE) || !changed.is_empty() {
                wrong.push(format!("{rows} rows, Enter {enter}: moved {moved}, the keys at {focused:?}, scale {entered}, {steps} steps, others {changed:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The wheel over the Timeline scrolls the Timeline, also while a number has the keyboard.
#[test]
fn the_wheel_over_the_timeline_leaves_a_typed_number_alone() {
    let mut wrong = Vec::new();
    for (unit, by) in [(MouseWheelUnit::Line, -1.0), (MouseWheelUnit::Line, -3.0), (MouseWheelUnit::Point, -40.0)] {
        let mut d = Driver::with_a_clip();
        // as on Windows, where the wheel goes along the Timeline
        d.app().session.prefs.timeline.mouse_scrolling = "horizontal".into();
        d.app().ui.timeline.time.points_per_second = 160.0;
        d.frames(3);
        d.type_a_scale();
        let start = d.app().ui.timeline.time.start;
        let [x, y, w, h] = d.expect_rect("timeline.tracks");
        d.wheel(pos2((x + w / 2.0) as f32, (y + h / 2.0) as f32), unit, by);
        let moved = d.app().ui.timeline.time.start != start;
        d.tap(Key::Enter);
        let entered = d.scale();
        if entered != 37.0 || !moved {
            wrong.push(format!("{unit:?} {by}: scale {entered}, the Timeline moved: {moved}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A number typed and left with a click is entered for its clip, wherever the click goes, also on another clip.
#[test]
fn a_click_elsewhere_enters_the_typed_number() {
    let mut wrong = Vec::new();
    for place in [
        "another clip",
        "timeline.ruler",
        "panel.Program",
        "panel.Project",
        "panel.tab.Project",
        "an empty track",
        "effectControls.motion.rotation",
        "header.home",
    ] {
        let mut d = Driver::with_a_clip();
        d.type_a_scale();
        match place {
            "another clip" => {
                let other = d.app().session.active_sequence().unwrap().video_tracks[0].items[1].id;
                let at = d.ok("ui.timeline.locate", json!({"clip": other.0}));
                d.ok("ui.click", json!({"x": at["x"], "y": at["y"]}));
            }
            "an empty track" => {
                let [x, y, w, h] = d.expect_rect("timeline.tracks");
                d.ok("ui.click", json!({"x": x + w - 6.0, "y": y + h - 6.0}));
            }
            id => {
                let [x, y, w, h] = d.expect_rect(id);
                d.ok("ui.click", json!({"x": x + w / 2.0, "y": y + h / 2.0}));
            }
        }
        d.frames(6);
        let entered = d.scale();
        if entered != 37.0 {
            wrong.push(format!("{place}: scale {entered}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
