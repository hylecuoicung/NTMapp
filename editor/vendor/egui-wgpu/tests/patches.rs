//! NTMapp: the tests of the patches in this copy. The crate's own tests are not here.

use std::time::{Duration, Instant};

use egui_wgpu::frame_slots::{Ask, FrameSlots, STARVED_WAIT, WindowLook, rest};
use egui_wgpu::slow_paints::{PaintTimes, SLOW, SlowPaints};

/// A window that is seen and that nobody works in.
fn shown() -> WindowLook {
    WindowLook {
        position: Some((100, 100)),
        size: (800, 600),
        ..WindowLook::default()
    }
}

fn hidden() -> WindowLook {
    WindowLook {
        hidden: true,
        ..shown()
    }
}

/// A surface that presented a frame and then kept a pass waiting `times` times in a row, each
/// time asked as soon as it was due. Returns it with the time of the last wait and the pauses.
fn starved(times: usize) -> (FrameSlots, Instant, Vec<Duration>) {
    let mut slots = FrameSlots::default();
    slots.presented();
    let mut now = Instant::now();
    let mut pauses = Vec::new();
    for _ in 0..times {
        assert_eq!(slots.ask(now, &shown(), true), Ask::Frame, "a due surface is asked");
        let pause = slots.asked(now, STARVED_WAIT, shown());
        pauses.push(pause.expect("a wait that long is the surface taking no frame"));
        now += pauses[pauses.len() - 1];
    }
    let last = now - pauses.last().copied().unwrap_or_default();
    (slots, last, pauses)
}

#[test]
fn a_new_window_is_drawn_before_it_shows_and_a_hidden_one_is_left_alone() {
    let mut slots = FrameSlots::default();
    let now = Instant::now();
    assert_eq!(slots.ask(now, &hidden(), true), Ask::Frame);
    assert_eq!(slots.asked(now, Duration::ZERO, hidden()), None);
    slots.presented();
    // nothing but showing again brings it back: there is no time to wait for
    assert_eq!(slots.ask(now, &hidden(), true), Ask::Leave { again: None });
    let much_later = now + Duration::from_secs(3600);
    assert_eq!(slots.ask(much_later, &hidden(), true), Ask::Leave { again: None });
    // not even the focus: a hidden window can hold it
    let focused = WindowLook {
        focused: true,
        ..hidden()
    };
    assert_eq!(slots.ask(now, &focused, true), Ask::Leave { again: None });
    assert_eq!(slots.ask(now, &shown(), true), Ask::Frame);
}

#[test]
fn a_surface_that_kept_the_pass_waiting_is_left_alone_until_it_is_due() {
    let (slots, at, pauses) = starved(1);
    let pause = pauses[0];
    let Ask::Leave { again: Some(again) } = slots.ask(at, &shown(), true) else {
        panic!("the surface was asked again in the next pass");
    };
    assert_eq!(again, pause, "the pass is told when the surface is due");
    let later = at + pause / 2;
    let Ask::Leave { again: Some(left) } = slots.ask(later, &shown(), true) else {
        panic!("the surface was asked before it was due");
    };
    assert!(left < again, "the time left shrinks: {left:?} after {again:?}");
    assert_eq!(slots.ask(at + pause, &shown(), true), Ask::Frame);
}

#[test]
fn the_pause_grows_with_every_wait_in_a_row_and_stops_growing() {
    let (slots, _, pauses) = starved(12);
    assert_eq!(slots.times_starved(), 12);
    assert!(pauses.windows(2).all(|pair| pair[0] <= pair[1]), "{pauses:?}");
    assert!(pauses[0] < pauses[pauses.len() - 1], "{pauses:?}");
    // a window that comes back is not left stale for ever longer
    assert_eq!(pauses[pauses.len() - 2], pauses[pauses.len() - 1], "{pauses:?}");
}

#[test]
fn a_frame_that_came_in_time_ends_it() {
    let (mut slots, at, pauses) = starved(3);
    let due = at + pauses[2];
    assert_eq!(slots.ask(due, &shown(), true), Ask::Frame);
    assert_eq!(slots.asked(due, STARVED_WAIT / 2, shown()), None);
    assert_eq!(slots.times_starved(), 0);
    assert_eq!(slots.ask(due, &shown(), true), Ask::Frame);
    // and the next wait starts from the shortest pause again
    assert_eq!(slots.asked(due, STARVED_WAIT, shown()), Some(pauses[0]));
}

#[test]
fn a_window_the_user_works_in_is_asked_in_every_pass() {
    let (mut slots, at, _) = starved(4);
    assert!(matches!(slots.ask(at, &shown(), true), Ask::Leave { again: Some(_) }));
    let focused = WindowLook {
        focused: true,
        ..shown()
    };
    let pointed_at = WindowLook {
        pointed_at: true,
        ..shown()
    };
    for look in [focused, pointed_at] {
        assert_eq!(slots.ask(at, &look, true), Ask::Frame, "{look:?}");
    }
    // also when it kept the pass waiting again while the user was in it
    assert!(slots.asked(at, STARVED_WAIT, focused).is_some());
    assert_eq!(slots.ask(at, &focused, true), Ask::Frame);
    // once the user has left, it is asked one more time and then left alone
    assert_eq!(slots.ask(at, &shown(), true), Ask::Frame);
    assert!(slots.asked(at, STARVED_WAIT, shown()).is_some());
    assert!(matches!(slots.ask(at, &shown(), true), Ask::Leave { again: Some(_) }));
}

#[test]
fn a_window_that_changes_is_asked_at_once() {
    let (slots, at, _) = starved(4);
    assert!(matches!(slots.ask(at, &shown(), true), Ask::Leave { again: Some(_) }));
    let changes = [
        WindowLook {
            position: Some((101, 100)),
            ..shown()
        },
        WindowLook {
            position: None,
            ..shown()
        },
        WindowLook {
            size: (801, 600),
            ..shown()
        },
        // another window of the app takes frames again
        WindowLook {
            recoveries: 1,
            ..shown()
        },
    ];
    for look in changes {
        assert_eq!(slots.ask(at, &look, true), Ask::Frame, "{look:?}");
    }
    // hiding it is no reason to draw it
    assert_eq!(slots.ask(at, &hidden(), true), Ask::Leave { again: None });
}

#[test]
fn a_window_that_changed_and_still_takes_no_frame_waits_from_its_new_look() {
    let (mut slots, at, pauses) = starved(2);
    let moved = WindowLook {
        position: Some((500, 100)),
        ..shown()
    };
    assert_eq!(slots.ask(at, &moved, true), Ask::Frame);
    let pause = slots
        .asked(at, STARVED_WAIT, moved)
        .expect("it still takes no frame");
    assert!(
        pause >= pauses[1],
        "a change does not start the pauses over: {pause:?} after {pauses:?}"
    );
    assert!(matches!(slots.ask(at, &moved, true), Ask::Leave { again: Some(_) }));
    // back where it was is a change again
    assert_eq!(slots.ask(at, &shown(), true), Ask::Frame);
}

#[test]
fn while_the_user_is_away_from_the_app_no_window_is_left_alone_for_long() {
    // often enough for the longest pause
    let (slots, at, pauses) = starved(12);
    let pause = pauses[pauses.len() - 1];
    // the user leaving the app is no reason to ask at once: the wait is as long as before
    assert!(matches!(slots.ask(at, &shown(), false), Ask::Leave { again: Some(_) }));
    // but the window is asked long before the pause is over, which holds while the user works in the app
    let Ask::Leave { again: Some(away) } = slots.ask(at, &shown(), false) else {
        panic!("left alone");
    };
    assert!(away < pause / 4, "{away:?} of {pause:?}");
    assert_eq!(slots.ask(at + away, &shown(), false), Ask::Frame);
    assert!(matches!(slots.ask(at + away, &shown(), true), Ask::Leave { again: Some(_) }));
    // a first wait is short already: being away makes none longer
    let (first, at, pauses) = starved(1);
    assert_eq!(slots_again(&first, at, false), slots_again(&first, at, true));
    assert_eq!(slots_again(&first, at, true), Some(pauses[0]));
}

/// For how long the surface is left alone at `at`.
fn slots_again(slots: &FrameSlots, at: Instant, in_use: bool) -> Option<Duration> {
    match slots.ask(at, &shown(), in_use) {
        Ask::Leave { again } => again,
        Ask::Frame => None,
    }
}

#[test]
fn a_pass_that_presents_nothing_rests_only_while_no_window_paces_the_app() {
    // another window of the app was presented a moment ago: its frames pace the passes
    assert_eq!(rest(Some(Duration::ZERO)), None);
    assert_eq!(rest(Some(Duration::from_millis(5))), None);
    // nothing was presented for a long time, or ever: the pass rests instead of spinning
    let long = rest(Some(Duration::from_secs(5))).expect("an unpaced pass rests");
    assert!(long > Duration::ZERO);
    assert_eq!(rest(None), Some(long));
    // and far shorter than the wait it replaces
    assert!(long < STARVED_WAIT / 10, "{long:?}");
}

#[test]
fn a_paint_that_held_up_the_app_is_written_down_and_not_every_one_of_a_row() {
    let mut paints = SlowPaints::default();
    let now = Instant::now();
    assert!(!paints.note(now, SLOW / 10), "a paint in time is none to write");
    assert!(paints.note(now, SLOW));
    // the paints right after it are as slow: the log has said so
    assert!(!paints.note(now + SLOW, SLOW));
    assert!(!paints.note(now + SLOW * 2, SLOW * 4));
    // a later one is news again
    assert!(paints.note(now + Duration::from_secs(60), SLOW));
    // and no run fills its log, however long it is slow
    let written = (2..100_000u32)
        .filter(|at| paints.note(now + Duration::from_secs(60) * *at, SLOW))
        .count();
    assert!(written < 1_000, "{written} lines");
    assert!(!paints.note(now + Duration::from_secs(60) * 200_000, SLOW));
}

#[test]
fn a_slow_paint_names_the_call_it_waited_in() {
    let times = PaintTimes {
        frame: Duration::from_millis(1001),
        present: Duration::from_millis(7),
        ..PaintTimes::default()
    };
    let line = times.line(Duration::from_millis(1012));
    let at = |word: &str| line.find(word).unwrap_or_else(|| panic!("no {word:?} in {line:?}"));
    assert!(at("1012 ms") < at("1001 ms"), "the whole comes first: {line}");
    // each time stands before what it was spent on
    assert!(at("1001 ms") < at("gave a frame") && at("gave a frame") < at("7 ms"), "{line}");
    assert!(at("7 ms") < at("presenting"), "{line}");
}
