//! NTMapp: the tests of the patches in this copy. The crate's own tests are not here.

use std::time::{Duration, Instant};

use egui_wgpu::frame_slots::{
    Ask, FrameSlots, POINTER_RESTS_AFTER, REST, STARVED_WAIT, WindowLook, pointed_at, unpaced,
};
use egui_wgpu::slow_paints::{Lines, PaintTimes};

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
        assert_eq!(
            slots.ask(now, &shown(), true),
            Ask::Frame,
            "a due surface is asked"
        );
        let pause = slots.asked(now, STARVED_WAIT, shown(), true);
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
    assert_eq!(slots.asked(now, Duration::ZERO, hidden(), true), None);
    slots.presented();
    // nothing but showing again brings it back: there is no time to wait for
    assert_eq!(slots.ask(now, &hidden(), true), Ask::Leave { again: None });
    let much_later = now + Duration::from_secs(3600);
    assert_eq!(
        slots.ask(much_later, &hidden(), true),
        Ask::Leave { again: None }
    );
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
    assert!(
        left < again,
        "the time left shrinks: {left:?} after {again:?}"
    );
    assert_eq!(slots.ask(at + pause, &shown(), true), Ask::Frame);
}

#[test]
fn the_pause_grows_with_every_wait_in_a_row_and_stops_growing() {
    let (slots, _, pauses) = starved(12);
    assert_eq!(slots.times_starved(), 12);
    assert!(
        pauses.windows(2).all(|pair| pair[0] <= pair[1]),
        "{pauses:?}"
    );
    assert!(pauses[0] < pauses[pauses.len() - 1], "{pauses:?}");
    // a window that comes back is not left stale for ever longer
    assert_eq!(
        pauses[pauses.len() - 2],
        pauses[pauses.len() - 1],
        "{pauses:?}"
    );
}

#[test]
fn a_frame_that_came_in_time_ends_it() {
    let (mut slots, at, pauses) = starved(3);
    let due = at + pauses[2];
    assert_eq!(slots.ask(due, &shown(), true), Ask::Frame);
    assert_eq!(slots.asked(due, STARVED_WAIT / 2, shown(), true), None);
    assert_eq!(slots.times_starved(), 0);
    assert_eq!(slots.ask(due, &shown(), true), Ask::Frame);
    // and the next wait starts from the shortest pause again
    assert_eq!(
        slots.asked(due, STARVED_WAIT, shown(), true),
        Some(pauses[0])
    );
}

#[test]
fn a_window_the_user_works_in_is_asked_in_every_pass() {
    let (mut slots, at, _) = starved(4);
    assert!(matches!(
        slots.ask(at, &shown(), true),
        Ask::Leave { again: Some(_) }
    ));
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
    for look in [focused, pointed_at] {
        assert!(slots.asked(at, STARVED_WAIT, look, true).is_some());
        assert_eq!(slots.ask(at, &look, true), Ask::Frame, "{look:?}");
        // the user leaving it is no reason to ask: that would cost one more wait
        assert!(
            matches!(slots.ask(at, &shown(), true), Ask::Leave { again: Some(_) }),
            "{look:?}"
        );
    }
}

#[test]
fn a_window_that_changes_is_asked_at_once() {
    let (slots, at, _) = starved(4);
    assert!(matches!(
        slots.ask(at, &shown(), true),
        Ask::Leave { again: Some(_) }
    ));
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
        .asked(at, STARVED_WAIT, moved, true)
        .expect("it still takes no frame");
    assert!(
        pause >= pauses[1],
        "a change does not start the pauses over: {pause:?} after {pauses:?}"
    );
    assert!(matches!(
        slots.ask(at, &moved, true),
        Ask::Leave { again: Some(_) }
    ));
    // back where it was is a change again
    assert_eq!(slots.ask(at, &shown(), true), Ask::Frame);
}

#[test]
fn while_the_user_is_away_from_the_app_no_window_is_left_alone_for_long() {
    // often enough for the longest pause
    let (mut slots, at, pauses) = starved(12);
    let pause = pauses[pauses.len() - 1];
    // away, the window is due long before the pause is over that holds while the user is there
    let away = left_alone_for(&slots, at, false).expect("the last wait is a moment ago");
    assert!(away < pause / 4, "{away:?} of {pause:?}");
    assert_eq!(left_alone_for(&slots, at, true), Some(pause));
    assert_eq!(slots.ask(at + away, &shown(), false), Ask::Frame);
    assert!(left_alone_for(&slots, at + away, true).is_some());
    // so a window whose last wait is that old is asked in the pass in which the user leaves
    assert!(left_alone_for(&slots, at + away + away, true).is_some());
    assert_eq!(slots.ask(at + away + away, &shown(), false), Ask::Frame);
    // the pass that asks is told the pause in force: nothing else may wake the app meanwhile
    let now = at + pause;
    assert_eq!(slots.asked(now, STARVED_WAIT, shown(), false), Some(away));
    assert_eq!(left_alone_for(&slots, now, false), Some(away));
    assert_eq!(slots.asked(now, STARVED_WAIT, shown(), true), Some(pause));
    assert_eq!(left_alone_for(&slots, now, true), Some(pause));
    // being away makes no pause longer
    let (first, at, _) = starved(1);
    assert!(left_alone_for(&first, at, false) <= left_alone_for(&first, at, true));
}

/// For how long the surface is left alone at `at`, when it is.
fn left_alone_for(slots: &FrameSlots, at: Instant, in_use: bool) -> Option<Duration> {
    match slots.ask(at, &shown(), in_use) {
        Ask::Leave { again } => again,
        Ask::Frame => None,
    }
}

#[test]
fn a_pass_that_leaves_a_window_alone_rests_only_while_nothing_paces_the_app() {
    let before = Instant::now();
    let turn = before + Duration::from_millis(100);
    let after = turn + Duration::from_millis(100);
    // a frame of some window was presented since this one's last turn: the passes are paced,
    // however long ago that was
    assert!(!unpaced(Some(turn), Some(after), None));
    assert!(!unpaced(Some(turn), Some(after), Some(before)));
    // nothing was presented since, or ever: the pass rests instead of spinning
    assert!(unpaced(Some(turn), Some(before), None));
    assert!(unpaced(Some(turn), None, None));
    // one rest a pass: the next window left alone in it does not rest again
    assert!(!unpaced(Some(turn), Some(before), Some(after)));
    // the window that rested in the pass before rests again when nothing else did since
    assert!(unpaced(Some(turn), None, Some(turn)));
    assert!(unpaced(Some(turn), None, Some(before)));
    // a surface without a turn yet cannot tell: it rests
    assert!(unpaced(None, Some(after), Some(after)));
    // the rest is far shorter than the wait it stands in for
    assert!(
        REST > Duration::ZERO && REST < STARVED_WAIT / 10,
        "{REST:?}"
    );
}

#[test]
fn a_pointer_that_rests_over_a_window_is_not_the_user_working_in_it() {
    let lately = POINTER_RESTS_AFTER / 2;
    let long_ago = POINTER_RESTS_AFTER * 2;
    assert!(pointed_at(true, lately, false));
    assert!(!pointed_at(true, long_ago, false), "it rests");
    assert!(!pointed_at(true, Duration::MAX, false), "it never moved");
    // a wheel turn or a press under a resting pointer is work in the window
    assert!(pointed_at(true, long_ago, true));
    // a pointer elsewhere is not over it, whatever the window is told
    assert!(!pointed_at(false, lately, true));
}

#[test]
fn lines_about_a_window_keep_apart_and_become_rare_but_never_end() {
    let mut lines = Lines::default();
    let now = Instant::now();
    let first = lines.due(now).expect("the first line is written");
    assert_eq!(first.kept_back, 0);
    assert_eq!(
        first.note(),
        "",
        "a line with nothing left out says nothing more"
    );
    // the ones right after it say the same: the log has it
    let soon = Duration::from_millis(300);
    assert_eq!(lines.due(now + soon), None);
    assert_eq!(lines.due(now + soon * 2), None);
    // a later one is news again, and says how many were left out
    let later = lines
        .due(now + Duration::from_secs(60))
        .expect("a later line");
    assert_eq!(later.kept_back, 2);
    assert!(later.note().contains('2'), "{:?}", later.note());
    // a window that is slow for days: one try every second
    let second = Duration::from_secs(1);
    let day: u32 = 24 * 60 * 60;
    let mut written = Vec::new();
    for at in 61..3 * day {
        if let Some(due) = lines.due(now + second * at) {
            written.push((at, due));
        }
    }
    assert!(written.len() < 10_000, "{} lines", written.len());
    // the first ones come often, the later ones rarely, and the line between them says so
    let last_often = written.iter().position(|(_, due)| due.last_often);
    let last_often = last_often.expect("one line says that the lines become rare");
    assert_eq!(written.iter().filter(|(_, due)| due.last_often).count(), 1);
    assert!(written[last_often].1.note().contains("once a minute"));
    let gap = |at: usize| written[at + 1].0 - written[at].0;
    assert!(
        gap(last_often + 1) > gap(0) * 10,
        "{} s after {} s",
        gap(last_often + 1),
        gap(0)
    );
    // and the last day still has its lines, each with the number of those left out
    let last_day: Vec<_> = written.iter().filter(|(at, _)| *at > 2 * day).collect();
    assert!(
        last_day.len() > 100,
        "{} lines on the last day",
        last_day.len()
    );
    assert!(last_day.iter().all(|(_, due)| due.kept_back > 0));
}

#[test]
fn a_slow_paint_names_each_call_with_its_own_time() {
    let times = PaintTimes {
        configure: Duration::from_millis(31),
        frame: Duration::from_millis(1001),
        submit: Duration::from_millis(52),
        present: Duration::from_millis(7),
    };
    let line = times.line(Duration::from_millis(1099));
    let (whole, calls) = line
        .split_once(": ")
        .expect("the whole time, then the calls");
    assert_eq!(whole, "1099 ms");
    let calls: Vec<&str> = calls.split(", ").collect();
    let call = |words: &str| {
        let found: Vec<&&str> = calls.iter().filter(|call| call.contains(words)).collect();
        assert_eq!(found.len(), 1, "{words:?} in {line:?}");
        found[0].split_once(" ms ").map(|(time, _)| time.to_owned())
    };
    // a time swapped with another call's would blame the wrong call
    assert_eq!(call("surface up").as_deref(), Some("31"));
    assert_eq!(call("gave a frame").as_deref(), Some("1001"));
    assert_eq!(call("graphics card").as_deref(), Some("52"));
    assert_eq!(call("presenting").as_deref(), Some("7"));
}
