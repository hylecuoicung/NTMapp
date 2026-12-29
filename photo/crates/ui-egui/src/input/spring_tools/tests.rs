//! #2672 through the real key handling and canvas: a tapped tool letter switches for good, a held
//! one (or one used on the canvas) springs back on release.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::Harness;
use serde_json::json;

use super::*;

/// Frames are 1/60 s apart, so a hold is a count of frames.
const DT: f32 = 1.0 / 60.0;

/// The whole app with a 400×300 document at 100 %: the runtime takes the keys of a frame and reports the fired
/// commands to the app in the next one, so every key event runs two frames (`key_event`).
fn harness(tool: Tool) -> Harness<'static, Box<PhotocraftApp>> {
    let mut h = Harness::builder().with_size(vec2(1000.0, 700.0)).with_step_dt(DT).with_max_steps(64).build_eframe(move |cc| {
        PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"width": 400, "height": 300})).unwrap();
        app.sync_views();
        app.ui.extras.rulers = false;
        app.ui.tool = tool;
        app
    });
    h.run_steps(6);
    let v = &mut h.state_mut().ui.views[0];
    v.zoom = 1.0;
    v.center = [200.0, 150.0];
    v.clear_pending();
    h.run_steps(2);
    h
}

/// The screen point of the document point (`x`, `y`) through the view the canvas shows.
fn screen(h: &mut Harness<'static, Box<PhotocraftApp>>, x: f32, y: f32) -> Pos2 {
    crate::canvas::testing::to_screen(h.state_mut(), [f64::from(x), f64::from(y)])
}

/// One key event with its modifiers, then two frames: the pass that takes the key and the one that runs its command.
fn key_event(h: &mut Harness<'static, Box<PhotocraftApp>>, k: Key, pressed: bool, repeat: bool, m: Modifiers) {
    h.event(Event::ModifiersChanged(m));
    h.event(Event::Key { key: k, physical_key: None, pressed, repeat, modifiers: m });
    h.run_steps(2);
}

fn down(h: &mut Harness<'static, Box<PhotocraftApp>>, k: Key) {
    key_event(h, k, true, false, Modifiers::NONE);
}

fn up(h: &mut Harness<'static, Box<PhotocraftApp>>, k: Key) {
    key_event(h, k, false, false, Modifiers::NONE);
    h.run_steps(2);
}

/// Wait `secs` of input time.
fn wait(h: &mut Harness<'static, Box<PhotocraftApp>>, secs: f64) {
    h.run_steps((secs / f64::from(DT)).ceil() as usize);
}

fn button(h: &mut Harness<'static, Box<PhotocraftApp>>, p: Pos2, pressed: bool, m: Modifiers) {
    h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: m });
    h.run_steps(1);
}

fn move_to(h: &mut Harness<'static, Box<PhotocraftApp>>, x: f32, y: f32) {
    let p = screen(h, x, y);
    h.event(Event::PointerMoved(p));
    h.run_steps(1);
}

fn click(h: &mut Harness<'static, Box<PhotocraftApp>>, x: f32, y: f32, m: Modifiers) {
    move_to(h, x, y);
    let p = screen(h, x, y);
    button(h, p, true, m);
    button(h, p, false, m);
}

#[test]
fn a_tap_switches_tools_for_good() {
    let mut h = harness(Tool::Brush);
    down(&mut h, Key::E);
    assert_eq!(h.state().ui.tool, Tool::Eraser);
    assert!(h.state().ui.spring.is_some(), "the press is pending: tap or hold");
    up(&mut h, Key::E);
    assert_eq!(h.state().ui.tool, Tool::Eraser);
    assert_eq!(h.state().ui.spring, None);
}

#[test]
fn a_held_letter_gives_the_previous_tool_back() {
    let mut h = harness(Tool::Brush);
    down(&mut h, Key::E);
    wait(&mut h, SPRING_HOLD_SECS + 0.1);
    assert_eq!(h.state().ui.tool, Tool::Eraser, "the temporary tool is the tool shown meanwhile");
    up(&mut h, Key::E);
    assert_eq!(h.state().ui.tool, Tool::Brush);
    assert_eq!(h.state().ui.spring, None);
}

#[test]
fn hold_z_click_zooms_then_a_quick_release_restores() {
    let mut h = harness(Tool::Brush);
    let z0 = h.state().ui.views[0].zoom;
    down(&mut h, Key::Z);
    click(&mut h, 200.0, 150.0, Modifiers::NONE);
    up(&mut h, Key::Z);
    let z1 = h.state().ui.views[0].zoom;
    assert!(z1 > z0, "{z0} -> {z1}");
    assert_eq!(h.state().ui.tool, Tool::Brush, "a canvas click makes even a short hold temporary");
    assert!(!h.state().session.active().unwrap().history.can_undo(), "nothing was painted");
    // ⌥ with a held Z zooms out, as ⌥ does with the Zoom tool.
    down(&mut h, Key::Z);
    h.event(Event::ModifiersChanged(Modifiers::ALT));
    click(&mut h, 200.0, 150.0, Modifiers::ALT);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    up(&mut h, Key::Z);
    assert!(h.state().ui.views[0].zoom < z1);
    assert_eq!(h.state().ui.tool, Tool::Brush);
}

#[test]
fn shift_letter_cycles_and_never_springs() {
    let mut h = harness(Tool::Brush);
    h.state_mut().session.edit_prefs(|p| p.tools.use_shift_key_for_tool_switch = true);
    key_event(&mut h, Key::B, true, false, Modifiers::SHIFT);
    assert_eq!(h.state().ui.tool, Tool::Pencil);
    assert_eq!(h.state().ui.spring, None);
    wait(&mut h, SPRING_HOLD_SECS + 0.1);
    key_event(&mut h, Key::B, false, false, Modifiers::SHIFT);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
    assert_eq!(h.state().ui.tool, Tool::Pencil);

    // Without the preference ⇧E is still a permanent switch, however long it is held.
    let mut h = harness(Tool::Brush);
    h.state_mut().session.edit_prefs(|p| p.tools.use_shift_key_for_tool_switch = false);
    key_event(&mut h, Key::E, true, false, Modifiers::SHIFT);
    wait(&mut h, SPRING_HOLD_SECS + 0.1);
    key_event(&mut h, Key::E, false, false, Modifiers::SHIFT);
    h.run_steps(2);
    assert_eq!(h.state().ui.tool, Tool::Eraser);
    assert_eq!(h.state().ui.spring, None);
}

#[test]
fn a_drag_keeps_the_temporary_tool_until_the_button_is_up() {
    let mut h = harness(Tool::Brush);
    down(&mut h, Key::M);
    assert_eq!(h.state().ui.tool, Tool::RectMarquee);
    move_to(&mut h, 50.0, 50.0);
    let p = screen(&mut h, 50.0, 50.0);
    button(&mut h, p, true, Modifiers::NONE);
    move_to(&mut h, 100.0, 90.0);
    up(&mut h, Key::M);
    assert_eq!(h.state().ui.tool, Tool::RectMarquee, "the drag finishes with the temporary tool");
    move_to(&mut h, 150.0, 110.0);
    let p = screen(&mut h, 150.0, 110.0);
    button(&mut h, p, false, Modifiers::NONE);
    h.run_steps(2);
    assert_eq!(h.state().ui.tool, Tool::Brush);
    assert_eq!(h.state().ui.spring, None);
    let sel = h.state().session.active().unwrap().doc.selection.as_ref().map(|s| s.content_bounds());
    assert!(sel.is_some_and(|r| r.width() > 50 && r.height() > 30), "{sel:?}");
}

#[test]
fn the_newest_letter_wins_and_release_restores_the_original() {
    let mut h = harness(Tool::Brush);
    down(&mut h, Key::E);
    down(&mut h, Key::L);
    // L picks the lasso slot's first tool, the Selection Brush (#20339).
    assert_eq!(h.state().ui.tool, Tool::SelectionBrush);
    up(&mut h, Key::E);
    assert_eq!(h.state().ui.tool, Tool::SelectionBrush, "L is still held");
    up(&mut h, Key::L);
    assert_eq!(h.state().ui.tool, Tool::Brush);
}

/// NTMapp: a slow frame takes in everything that happened since the last one: `events` in one frame, then the frame that
/// runs the commands of their keys.
fn in_one_frame(h: &mut Harness<'static, Box<PhotocraftApp>>, events: Vec<Event>) {
    h.input_mut().events.extend(events);
    h.run_steps(2);
}

fn letter(key: Key, pressed: bool) -> Event {
    Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
}

/// `harness` with the Move tool on a layer that can be painted, and the pointer resting on it.
fn over_a_layer() -> (Harness<'static, Box<PhotocraftApp>>, Event) {
    let mut h = harness(Tool::Move);
    h.state_mut().run("layer.new.layer", json!({"name": "Paint"})).unwrap();
    h.run_steps(2);
    move_to(&mut h, 150.0, 120.0);
    let pos = screen(&mut h, 150.0, 120.0);
    (h, Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE })
}

/// The rest of a stroke whose press is down: a way, and the button up. Returns the tool afterwards.
fn finish_stroke(h: &mut Harness<'static, Box<PhotocraftApp>>) -> Tool {
    move_to(h, 180.0, 140.0);
    move_to(h, 210.0, 150.0);
    let p = screen(h, 210.0, 150.0);
    button(h, p, false, Modifiers::NONE);
    h.run_steps(3);
    assert_eq!(h.state().ui.spring, None, "nothing is left to give back");
    h.state().ui.tool
}

/// NTMapp: the letter was up before the canvas was pressed, however few frames there were for it: a tap.
#[test]
fn a_letter_let_go_before_the_press_was_tapped() {
    // The whole tap and the press in one frame.
    let (mut h, press) = over_a_layer();
    in_one_frame(&mut h, vec![letter(Key::B, true), letter(Key::B, false), press]);
    assert_eq!(h.state().ui.tool, Tool::Brush);
    let steps = |h: &Harness<'static, Box<PhotocraftApp>>| format!("{:?}", h.state().session.active().unwrap().history.entries());
    let tool = finish_stroke(&mut h);
    assert_eq!(tool, Tool::Brush, "tapped, then pressed, in one frame; history {}", steps(&h));

    // The letter came down in a frame of its own.
    let (mut h, press) = over_a_layer();
    down(&mut h, Key::B);
    in_one_frame(&mut h, vec![letter(Key::B, false), press]);
    assert_eq!(h.state().ui.tool, Tool::Brush);
    let tool = finish_stroke(&mut h);
    assert_eq!(tool, Tool::Brush, "let go, then pressed, in one frame; history {}", steps(&h));
}

/// NTMapp: a stroke that was under way when the letter came down is no use of the letter's tool.
#[test]
fn a_letter_tapped_during_a_stroke_was_tapped() {
    let (mut h, press) = over_a_layer();
    in_one_frame(&mut h, vec![press]);
    down(&mut h, Key::B);
    up(&mut h, Key::B);
    assert_eq!(finish_stroke(&mut h), Tool::Brush);
}

/// NTMapp: a slow frame takes in more than one tap, as when a letter is tapped again because nothing happens: each of them is
/// one, and the last letter has the tool. A letter that was held before gives its tool back first.
#[test]
fn letters_tapped_one_after_the_other_in_a_slow_frame_were_tapped() {
    let tap = |key| [letter(key, true), letter(key, false)];
    for (second, tool) in [(Key::B, Tool::Brush), (Key::E, Tool::Eraser)] {
        let (mut h, _) = over_a_layer();
        in_one_frame(&mut h, [tap(Key::B), tap(second)].concat());
        h.run_steps(2);
        assert_eq!(h.state().ui.tool, tool, "B, then {second:?}");
        assert_eq!(h.state().ui.spring, None, "B, then {second:?}");
    }

    let (mut h, _) = over_a_layer();
    down(&mut h, Key::B);
    wait(&mut h, SPRING_HOLD_SECS + 0.1);
    in_one_frame(&mut h, [vec![letter(Key::B, false)], tap(Key::E).to_vec()].concat());
    h.run_steps(2);
    assert_eq!(h.state().ui.tool, Tool::Eraser, "B held, then E tapped");
    assert_eq!(h.state().ui.spring, None);

    // The hold is the last letter's: what comes back is the tool that the first one picked.
    let (mut h, _) = over_a_layer();
    in_one_frame(&mut h, [tap(Key::B).to_vec(), vec![letter(Key::E, true)]].concat());
    wait(&mut h, SPRING_HOLD_SECS + 0.1);
    assert_eq!(h.state().ui.tool, Tool::Eraser);
    up(&mut h, Key::E);
    assert_eq!(h.state().ui.tool, Tool::Brush, "B tapped, then E held");
}

/// NTMapp: the drag of a held letter goes on after it, and another letter is held meanwhile: the tool from before both comes
/// back.
#[test]
fn a_letter_held_while_the_drag_of_another_goes_on_gives_the_first_tool_back() {
    let (mut h, press) = over_a_layer();
    down(&mut h, Key::B);
    in_one_frame(&mut h, vec![press]);
    move_to(&mut h, 180.0, 140.0);
    up(&mut h, Key::B);
    assert_eq!(h.state().ui.tool, Tool::Brush, "premise: the stroke goes on");
    down(&mut h, Key::E);
    assert_eq!(h.state().ui.tool, Tool::Eraser, "premise: the letter picks its tool");
    let at = screen(&mut h, 180.0, 140.0);
    button(&mut h, at, false, Modifiers::NONE);
    wait(&mut h, SPRING_HOLD_SECS + 0.1);
    up(&mut h, Key::E);
    assert_eq!(h.state().ui.tool, Tool::Move);
    assert_eq!(h.state().ui.spring, None);
}

/// NTMapp: the other order in the same few frames: the canvas was pressed while the letter was down.
#[test]
fn a_letter_let_go_after_the_press_was_held() {
    // The whole hold and the press in one frame.
    let (mut h, press) = over_a_layer();
    in_one_frame(&mut h, vec![letter(Key::B, true), press, letter(Key::B, false)]);
    assert_eq!(h.state().ui.tool, Tool::Brush);
    assert_eq!(finish_stroke(&mut h), Tool::Move, "down, pressed, up, in one frame");

    // The letter came down in a frame of its own.
    let (mut h, press) = over_a_layer();
    down(&mut h, Key::B);
    in_one_frame(&mut h, vec![press, letter(Key::B, false)]);
    assert_eq!(h.state().ui.tool, Tool::Brush);
    assert_eq!(finish_stroke(&mut h), Tool::Move, "pressed, then let go, in one frame");

    // The letter goes up in a frame of its own.
    let (mut h, press) = over_a_layer();
    in_one_frame(&mut h, vec![letter(Key::B, true), press]);
    up(&mut h, Key::B);
    assert_eq!(h.state().ui.tool, Tool::Brush);
    assert_eq!(finish_stroke(&mut h), Tool::Move, "down and pressed in one frame, then up");
}

/// NTMapp: the last frame took `secs`: the next one, which reads `events`, begins that much after it.
fn after_a_slow_frame(h: &mut Harness<'static, Box<PhotocraftApp>>, secs: f64, events: Vec<Event>) {
    let began = h.ctx.input(|i| i.time);
    h.input_mut().time = Some(began + secs);
    h.input_mut().events.extend(events);
    h.run_steps(1);
    h.input_mut().time = None;
}

/// NTMapp: a tapped letter comes up while a frame takes long, and the release is read when that one has ended: the frame that
/// read the press, the one that ran its command, or a later one.
#[test]
fn a_letter_tapped_during_a_slow_frame_was_tapped() {
    for frames in 1..=4 {
        let mut h = harness(Tool::Brush);
        h.input_mut().events.push(letter(Key::E, true));
        h.run_steps(frames);
        after_a_slow_frame(&mut h, SPRING_HOLD_SECS + 0.2, vec![letter(Key::E, false)]);
        h.run_steps(3);
        assert_eq!(h.state().ui.tool, Tool::Eraser, "let go during frame {frames}");
        assert_eq!(h.state().ui.spring, None);
    }
}

/// NTMapp: a letter that is held is known by the frames that still find it down, however few they are.
#[test]
fn a_letter_held_over_slow_frames_was_held() {
    let mut h = harness(Tool::Brush);
    h.input_mut().events.push(letter(Key::E, true));
    h.run_steps(1);
    for _ in 0..2 {
        after_a_slow_frame(&mut h, 0.6 * SPRING_HOLD_SECS, Vec::new());
    }
    assert_eq!(h.state().ui.tool, Tool::Eraser);
    after_a_slow_frame(&mut h, 0.6 * SPRING_HOLD_SECS, vec![letter(Key::E, false)]);
    h.run_steps(3);
    assert_eq!(h.state().ui.tool, Tool::Brush);
    assert_eq!(h.state().ui.spring, None);
}

/// NTMapp: the app rests while nothing happens, and a letter is held with nothing else happening: it asks for the frame that
/// tells the hold, and rests again after it.
#[test]
fn a_held_letter_gets_the_frame_that_tells_it_is_held() {
    let mut h = harness(Tool::Brush);
    let rests = |h: &Harness<'static, Box<PhotocraftApp>>| h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay.as_secs_f64() > SPRING_HOLD_SECS;
    wait(&mut h, 2.0);
    assert!(rests(&h), "nothing happens");
    down(&mut h, Key::E);
    wait(&mut h, 0.6 * SPRING_HOLD_SECS);
    assert!(!rests(&h), "the letter is down, and it is not known yet for how long");
    wait(&mut h, 2.0);
    assert!(rests(&h), "it is held");
    up(&mut h, Key::E);
    assert_eq!(h.state().ui.tool, Tool::Brush);
}

/// A tool picked another way while a letter is held (here, as the toolbar would) stands: the release
/// doesn't take it back.
#[test]
fn a_tool_picked_while_a_letter_is_held_stands() {
    let mut h = harness(Tool::Brush);
    down(&mut h, Key::E);
    wait(&mut h, SPRING_HOLD_SECS + 0.1);
    h.state_mut().ui.tool = Tool::Lasso;
    up(&mut h, Key::E);
    assert_eq!(h.state().ui.tool, Tool::Lasso);
    assert_eq!(h.state().ui.spring, None);
}

#[test]
fn releasing_a_held_bucket_key_commits_the_shown_background_mode_without_a_drag() {
    for behind in [false, true] {
        for background in [false, true] {
            let mut h = harness(Tool::Brush);
            h.state_mut().run("file.new", json!({"width": 40, "height": 30, "background": "white"})).unwrap();
            if !background {
                h.state_mut().run("layer.new.layer", json!({"name": "Pixels"})).unwrap();
            }
            h.state_mut().ui.remember_group_tool(Tool::PaintBucket);
            h.state_mut().ui.tool_options.bucket_clear = !behind;
            h.state_mut().ui.tool_options.bucket_behind = behind;
            h.run_steps(3);
            down(&mut h, Key::G);
            wait(&mut h, SPRING_HOLD_SECS + 0.1);
            assert_eq!(h.state().ui.tool, Tool::PaintBucket);
            assert_eq!(h.state().ui.tool_options.bucket_clear, !behind);
            assert_eq!(h.state().ui.tool_options.bucket_behind, behind);
            up(&mut h, Key::G);
            assert_eq!(h.state().ui.tool, Tool::Brush);
            assert!(h.state().ui.spring.is_none());
            assert_eq!(h.state().ui.tool_options.bucket_clear, !background && !behind);
            assert_eq!(h.state().ui.tool_options.bucket_behind, !background && behind);
            if background {
                assert_eq!(h.state().ui.tool_options.bucket_blend_mode, photocraft_doc::BlendMode::Normal);
            }
        }
    }
}
