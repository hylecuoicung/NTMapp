//! NTMapp: a number being typed in Effect Controls is changed by the keys alone. The wheel scrolls what the pointer is
//! over, as in other editors, and the keyboard stays with its parameter however far the list scrolls.

use std::collections::BTreeMap;

use crate::support::{Drive, Launch, builder, demo_session, driver, egui_rect, rect_of};
use egui::{Key, MouseWheelUnit, Pos2, Rect, pos2, vec2};
use egui_kittest::kittest::{By, NodeT as _, Queryable as _};
use serde_json::json;

driver!(Driver);

const SCALE: &str = "effectControls.motion.scale";
/// About the height of a row.
const ROW: f32 = 22.0;

impl Driver {
    /// The demo in the window of a small laptop, with its first clip in Effect Controls.
    fn with_a_clip() -> Self {
        Self::at_a_step(0.25)
    }

    /// The same, with `step` seconds from one pass to the next.
    fn at_a_step(step: f32) -> Self {
        let mut d = Driver::open(demo_session(), builder().with_size(vec2(1366.0, 700.0)).with_step_dt(step));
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
        self.turn(at, unit, by, 1);
    }

    /// Turns the wheel by `by` in each of `times` frames that follow one another, with the pointer at `at`.
    fn turn(&mut self, at: Pos2, unit: MouseWheelUnit, by: f32, times: usize) {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.frames(1);
        for _ in 0..times {
            self.harness.input_mut().events.push(egui::Event::MouseWheel {
                unit,
                delta: vec2(0.0, by),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            self.frames(1);
        }
        self.frames(20);
    }

    /// The middle of the control `id`.
    fn middle(&mut self, id: &str) -> Pos2 {
        egui_rect(self.expect_rect(id)).center()
    }

    /// Where the list of the rows stands.
    fn list(&self) -> Rect {
        let lists = self.harness.query_all_by_label("Effect properties").map(|node| node.rect());
        lists.min_by(|a, b| a.area().total_cmp(&b.area())).expect("the list of the rows")
    }

    /// Presses the pointer's button at `at`, or lets go of it there.
    fn button(&mut self, at: Pos2, pressed: bool) {
        let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.harness.input_mut().events.push(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
        self.frames(1);
    }

    /// Moves the pointer to `at`.
    fn point(&mut self, at: Pos2) {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(at));
        self.frames(2);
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

/// A turn of the wheel that scrolls the number with the keyboard under the pointer scrolls on, as with no number in
/// use: the value stays, and so does what was typed.
#[test]
fn a_turn_scrolls_on_when_it_brings_the_number_under_the_pointer() {
    // The events of one turn follow one another as fast as on a screen: after a third of a second it is another turn.
    let open = || Driver::at_a_step(1.0 / 60.0);
    let turned = |d: &mut Driver| {
        let at = d.middle(SCALE) - vec2(0.0, ROW);
        d.turn(at, MouseWheelUnit::Point, -ROW / 2.0, 8);
        d.frames(20);
    };
    let below = "effectControls.motion.rotation";
    let mut free = open();
    let from = free.middle(below).y;
    turned(&mut free);
    let to = free.middle(below).y;
    assert!(to < from - 2.0 * ROW, "premise: the turn brings the number under the pointer and goes on: {from} to {to}");
    for typed in [true, false] {
        let mut d = open();
        let before = d.scale();
        if typed {
            d.type_a_scale();
        } else {
            d.click(SCALE);
        }
        turned(&mut d);
        let stands = d.middle(below).y;
        assert!((stands - to).abs() < 1.0, "typed {typed}: the list stands as after the same turn with no number in use: {stands}, {to}");
        assert_eq!(d.scale(), before, "typed {typed}");
        d.tap(Key::Enter);
        assert_eq!(d.scale(), if typed { 37.0 } else { before }, "typed {typed}, with Enter");
    }
}

/// The wheel over the number with the keyboard steps it, but not once another was typed over it: the list scrolls.
#[test]
fn the_wheel_over_a_typed_number_scrolls_the_list() {
    let below = "effectControls.motion.rotation";
    for typed in [true, false] {
        let mut d = Driver::with_a_clip();
        let before = d.scale();
        if typed {
            d.type_a_scale();
        } else {
            d.click(SCALE);
        }
        let (at, from) = (d.middle(SCALE), d.middle(below).y);
        d.wheel(at, MouseWheelUnit::Line, -1.0);
        let (stepped, moved) = (d.scale() != before, (d.middle(below).y - from).abs() > 1.0);
        assert_eq!((stepped, moved), (!typed, typed), "typed {typed}: whether the number stepped, and whether the list moved");
        d.tap(Key::Enter);
        assert_eq!(d.scale() == 37.0, typed, "typed {typed}, with Enter");
    }
}

/// A number that the list scrolled out of view does not take the wheel at the place where it would stand.
#[test]
fn a_number_out_of_view_takes_no_wheel() {
    let mut d = Driver::with_a_clip();
    let before = d.scale();
    d.click(SCALE);
    let (number, list) = (d.middle(SCALE), d.list());
    d.wheel(pos2(list.left() + 40.0, list.center().y), MouseWheelUnit::Point, -10.0 * ROW);
    assert_eq!(d.focused_key().as_deref(), Some(SCALE), "premise: the keys stay with the number");
    d.wheel(pos2(number.x, list.top() - ROW / 2.0), MouseWheelUnit::Line, -1.0);
    assert_eq!(d.scale(), before);
}

/// A click on the name of a row gives the keys to the list, not to a row of it: after a scroll, Tab goes to a control
/// that is in view.
#[test]
fn tab_after_a_click_on_a_name_goes_to_a_control_in_view() {
    let mut d = Driver::with_a_clip();
    let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[0].id;
    d.exec("effects.apply", json!({"clips": [clip.0], "effect": "ultra_key"}));
    d.frames(3);
    let list = d.list();
    let name = pos2(list.left() + 40.0, d.middle(SCALE).y);
    d.ok("ui.click", json!({"x": name.x, "y": name.y}));
    d.frames(2);
    // The list as a whole has the keys, and its middle is that of the row standing there.
    let names = d.elements("effectControls.").into_iter().filter(|e| egui_rect(rect_of(e)).y_range().contains(list.center().y));
    let middle = names.filter_map(|e| Some(e["id"].as_str()?.to_owned())).find(|id| id.ends_with(".name")).expect("a row stands in the middle of the list");
    d.wheel(pos2(name.x, list.center().y), MouseWheelUnit::Point, -list.height());
    let gone = d.element_rect(&middle).is_none_or(|rect| !list.shrink(1.0).intersects(egui_rect(rect)));
    assert!(gone, "premise: {middle} is out of view");
    d.tap(Key::Tab);
    let focused = d.harness.query(By::new().predicate(|node| node.is_focused())).expect("a control has the keys").rect();
    assert!(list.expand(1.0).contains_rect(focused), "{:?} at {focused} in the list at {list}", d.focused_key());
}

/// A selection rectangle over the keyframes goes on when the wheel scrolls the row it was begun on out of the list.
#[test]
fn a_selection_rectangle_goes_on_while_the_list_scrolls() {
    let mut d = Driver::with_a_clip();
    let clip = d.app().session.active_sequence().unwrap().video_tracks[0].items[0].id;
    let params = ["position", "scale", "rotation", "anchor"];
    d.exec("playhead.set", json!({"seconds": 1.0}));
    for param in params {
        d.exec("effects.addKeyframe", json!({"clip": clip.0, "effect": "motion", "param": param}));
    }
    d.frames(4);
    let lane = |d: &mut Driver, param: &str| egui_rect(d.expect_rect(&format!("effectControls.motion.{param}.lane")));
    let selected = |d: &mut Driver| d.app().ui.keyframe_selection.iter().map(|key| key.param.clone()).collect::<Vec<_>>();
    let (first, last) = (lane(&mut d, "position"), lane(&mut d, "scale"));
    d.button(pos2(first.left() + 3.0, first.top() + 3.0), true);
    let at = pos2(last.right() - 3.0, last.center().y);
    for part in [0.3, 0.6, 1.0] {
        d.point(first.left_top().lerp(at, part));
    }
    assert_eq!(selected(&mut d), ["position", "scale"], "premise: the rectangle takes the keys it covers");
    let list = d.list();
    d.wheel(at, MouseWheelUnit::Point, list.top() - first.top() - 2.0 * ROW);
    let hidden = d.element_rect("effectControls.motion.position.lane").is_none_or(|rect| !list.shrink(1.0).intersects(egui_rect(rect)));
    assert!(hidden, "premise: its first row is out of view");
    let rotation = lane(&mut d, "rotation");
    d.point(pos2(at.x, rotation.center().y));
    let now = selected(&mut d);
    assert!(now.iter().any(|param| param == "rotation"), "the rectangle follows the pointer: {now:?}");
    d.button(pos2(at.x, rotation.center().y), false);
    d.frames(2);
    assert_eq!(selected(&mut d), now, "and its end keeps the keys");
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
