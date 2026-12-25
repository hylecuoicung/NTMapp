use std::sync::mpsc;

use serde_json::json;

use super::*;

/// A printer that holds its answer until the test lets it go, as a driver waiting on a server
/// that does not answer holds its caller.
struct Held {
    entered: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
}

/// The settings question for `printer`: a question with a printer's name in it, as a payload.
fn of(printer: &str) -> Question {
    Question::Settings(SettingsAsk { printer: Some(printer.to_string()), current: None, copies: 1, collate: false })
}

/// The answer of a driver's dialog closed with the settings `hex`.
fn chosen(hex: &str) -> Answer {
    Answer::Settings(Ok(Some(ChosenSettings { settings: hex.to_string(), paper: None })))
}

/// Puts `question` to a printer that answers `answer` only once the test lets it go.
fn held_question(desk: &'static Mutex<Desk>, question: Question, answer: Answer) -> (Held, Option<Answered>) {
    let (entered_tx, entered) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let first = ask_at(desk, question, move |_| {
        let _ = entered_tx.send(());
        let _ = released.recv_timeout(Duration::from_secs(20));
        answer
    });
    (Held { entered, release }, first)
}

fn held_settings(desk: &'static Mutex<Desk>, printer: &str) -> (Held, Option<Answered>) {
    held_question(desk, of(printer), chosen("0a0b"))
}

fn take(desk: &'static Mutex<Desk>, question: &Question) -> Answered {
    for _ in 0..2000 {
        if let Some(a) = ask_at(desk, question.clone(), |_| Answer::Settings(Err("asked a second time".into()))) {
            return a;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no answer to {question:?}");
}

/// The freeze this module is for: a driver that does not come back. Asking must return at once,
/// however often the dialog asks, and the question is put to the driver once.
#[test]
fn asking_never_waits_for_a_printer_that_does_not_answer() {
    static DESK: Mutex<Desk> = Mutex::new(Desk::new());
    let shared = "\\\\server\\shared";
    let began = Instant::now();
    let (held, first) = held_settings(&DESK, shared);
    assert!(first.is_none(), "the first call has no answer yet");
    held.entered.recv_timeout(Duration::from_secs(20)).expect("the question reached the printer");
    for _ in 0..200 {
        let again = ask_at(&DESK, of(shared), |_| panic!("the driver was asked again while it still held the first question"));
        assert!(again.is_none());
    }
    assert!(began.elapsed() < Duration::from_secs(10), "asking waited for the printer: {:?}", began.elapsed());
    assert!(waiting_at(&DESK).is_some(), "the question is out");
    held.release.send(()).unwrap();
    let answered = take(&DESK, &of(shared));
    assert!(matches!(answered.answer, Answer::Settings(Ok(Some(ref c))) if c.settings == "0a0b"));
    assert!(waiting_at(&DESK).is_none(), "nothing is out once the printer answered");
    // Taken: the same question is put again, not answered from the last time.
    assert!(ask_at(&DESK, of(shared), |_| Answer::Settings(Err("fresh".into()))).is_none());
}

/// One question is out at a time: another question does not start a second thread behind a
/// driver that holds the first, and gets its own answer once the first is back.
#[test]
fn a_second_question_waits_its_turn_and_is_then_answered() {
    static DESK: Mutex<Desk> = Mutex::new(Desk::new());
    let (held, _) = held_settings(&DESK, "A");
    held.entered.recv_timeout(Duration::from_secs(20)).expect("the question reached the printer");
    let other = of("B");
    for _ in 0..50 {
        assert!(ask_at(&DESK, other.clone(), |_| panic!("asked while another question was out")).is_none());
    }
    held.release.send(()).unwrap();
    // A's answer arrives; B is then put and answered with its own.
    let mut b = None;
    for _ in 0..2000 {
        b = ask_at(&DESK, other.clone(), |_| chosen("0b"));
        if b.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(b.expect("B was answered").answer, Answer::Settings(Ok(Some(ref c))) if c.settings == "0b"));
    // A's answer was kept for whoever asked it, until a new dialog forgets it.
    forget_at(&DESK);
    let (again, first) = held_settings(&DESK, "A");
    assert!(first.is_none(), "a forgotten answer is not handed out: the question is put again");
    again.release.send(()).unwrap();
}

/// A panic while asking is an answer that says so, and the desk takes the next question.
#[test]
fn a_panic_while_asking_is_an_error_answer_and_frees_the_desk() {
    static DESK: Mutex<Desk> = Mutex::new(Desk::new());
    let question = of("panics");
    assert!(ask_at(&DESK, question.clone(), |_| panic!("driver wrapper bug")).is_none());
    let answered = take(&DESK, &question);
    assert!(matches!(answered.answer, Answer::Settings(Err(ref why)) if why.contains("internal error")), "{:?}", answered.answer);
    assert!(waiting_at(&DESK).is_none());
    let lists = Question::Lists;
    assert!(ask_at(&DESK, lists.clone(), |_| panic!("listing bug")).is_none());
    let answered = take(&DESK, &lists);
    assert!(matches!(answered.answer, Answer::Lists(Lists { ref rgb, .. }) if rgb.is_err()));
}

/// Answers nobody takes do not pile up.
#[test]
fn untaken_answers_are_bounded() {
    static DESK: Mutex<Desk> = Mutex::new(Desk::new());
    for i in 0..KEPT_ANSWERS + 5 {
        let q = of(&format!("printer {i}"));
        assert!(ask_at(&DESK, q, |_| Answer::Settings(Err("unused".into()))).is_none());
        for _ in 0..2000 {
            if waiting_at(&DESK).is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert_eq!(lock(&DESK).answered.len(), KEPT_ANSWERS);
}

/// The system's lists come from the asking thread: the caller gets `None` first and the lists
/// on a later call, whatever this host has for printers.
#[test]
fn the_systems_printers_are_listed_off_the_calling_thread() {
    let mut s = Session::new();
    assert!(s.printer_source().is_none());
    let before = crate::print_cmds::system_printer_listings();
    let mut listed = None;
    for _ in 0..6000 {
        listed = dialog_lists(&mut s);
        if listed.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let listed = listed.expect("the system's printers were listed");
    assert!(matches!(listed.answer, Answer::Lists(_)));
    // The listing kept its lists for the dialog's next opening.
    let kept = kept_lists(&s);
    assert!(kept.system.is_array() || kept.system.is_null());
    assert!(crate::print_cmds::system_printer_listings() >= before);
}

/// A session's stand-in answers on the calling thread, and not while another thread holds the
/// spooler lock.
#[test]
fn a_stand_in_answers_at_once_unless_the_spooler_is_held() {
    let mut s = Session::new();
    *s.printer_source_mut() =
        Some(std::sync::Arc::new(|| vec![craft_print::Printer { name: "Stand-in".into(), default: true, two_sided: None, description: String::new() }]));
    let (held_tx, held) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        crate::print_cmds::with_spooler(|| {
            held_tx.send(()).unwrap();
            let _ = released.recv_timeout(Duration::from_secs(20));
        });
    });
    held.recv().unwrap();
    let busy = dialog_lists(&mut s);
    release.send(()).unwrap();
    holder.join().unwrap();
    assert!(busy.is_none(), "the stand-in was listed while the spooler was held");
    let listed = crate::print_cmds::with_spooler(|| dialog_lists(&mut s)).expect("listed");
    let Answer::Lists(lists) = listed.answer else { panic!("not lists") };
    assert_eq!(lists.system, json!([{"name": "Stand-in", "default": true}]));
    assert_eq!(kept_lists(&s).system, json!([{"name": "Stand-in", "default": true}]));
}

/// Print One Copy starts on the UI thread. It checks the remembered printer against the list
/// only when the spooler is free: held by a driver that is not answering, the lock would hold
/// the window with it.
#[test]
fn print_one_copy_does_not_wait_for_a_held_spooler() {
    crate::install().unwrap();
    let mut s = Session::new();
    s.execute("file.new", json!({"width": 60, "height": 40, "name": "One copy"})).unwrap();
    *s.printer_source_mut() =
        Some(std::sync::Arc::new(|| vec![craft_print::Printer { name: "Listed".into(), default: true, two_sided: None, description: String::new() }]));
    s.execute("file.print", json!({"dryRun": true, "printer": "Remembered", "paper": "a5"})).unwrap();
    let (held_tx, held) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let timed_out = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = timed_out.clone();
    let holder = std::thread::spawn(move || {
        crate::print_cmds::with_spooler(|| {
            held_tx.send(()).unwrap();
            if released.recv_timeout(Duration::from_secs(20)).is_err() {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });
    });
    held.recv().unwrap();
    let r = s.execute("file.printOneCopy", json!({"dryRun": true}));
    let waited = timed_out.load(std::sync::atomic::Ordering::SeqCst);
    release.send(()).unwrap();
    holder.join().unwrap();
    assert!(!waited, "Print One Copy waited for the spooler lock");
    assert_eq!(r.unwrap()["copies"], 1);
    // The list could not be read, which decides nothing: the remembered printer stays.
    assert_eq!(crate::print_cmds::last_print(&s).unwrap()["printer"], "Remembered");
    // With the spooler free the vanished printer is dropped, as before.
    crate::print_cmds::with_spooler(|| s.execute("file.printOneCopy", json!({"dryRun": true}))).unwrap();
    assert!(crate::print_cmds::last_print(&s).unwrap().get("printer").is_none());
}

/// Properties…: the driver's own dialog is a question that stays out for as long as the
/// dialog is open. Asking for it never waits, the desk says a settings dialog is open (so the
/// wait is not taken for a printer that fails to answer), and closing it gives the settings.
#[test]
fn the_settings_dialog_is_out_until_it_is_closed_and_asking_for_it_never_waits() {
    static DESK: Mutex<Desk> = Mutex::new(Desk::new());
    let question = Question::Settings(SettingsAsk { printer: Some("Shared".into()), current: Some("00ff".into()), copies: 2, collate: true });
    let (opened_tx, opened) = mpsc::channel();
    let (close, closed) = mpsc::channel::<()>();
    let began = Instant::now();
    let first = ask_at(&DESK, question.clone(), move |_| {
        let _ = opened_tx.send(());
        // The user, choosing a paper in the driver's dialog.
        let _ = closed.recv_timeout(Duration::from_secs(20));
        chosen("0a0b")
    });
    assert!(first.is_none());
    opened.recv_timeout(Duration::from_secs(20)).expect("the dialog opened");
    for _ in 0..200 {
        assert!(ask_at(&DESK, question.clone(), |_| panic!("a second settings dialog was opened")).is_none());
        // A listing waits for the dialog to close, and asks nothing.
        assert!(ask_at(&DESK, Question::Lists, |_| panic!("asked while the dialog was open")).is_none());
    }
    assert!(began.elapsed() < Duration::from_secs(10), "asking waited for the dialog: {:?}", began.elapsed());
    assert!(settings_open_at(&DESK));
    close.send(()).unwrap();
    let answered = take(&DESK, &question);
    assert!(matches!(answered.answer, Answer::Settings(Ok(Some(ref c))) if c.settings == "0a0b"));
    assert!(!settings_open_at(&DESK));
    // A listing that is out is no settings dialog.
    let (held, _) = held_question(&DESK, Question::Lists, Answer::Lists(Lists { system: json!([]), rgb: Ok(Vec::new()) }));
    held.entered.recv_timeout(Duration::from_secs(20)).expect("the question reached the printer");
    assert!(!settings_open_at(&DESK));
    held.release.send(()).unwrap();
}

/// A settings dialog that cannot open (no such printer; no driver route off Windows) is an
/// error answer from the asking thread, and leaves no dialog open.
#[test]
fn a_settings_dialog_that_cannot_open_says_why() {
    let mut chosen = None;
    for _ in 0..6000 {
        chosen = dialog_settings(&SettingsAsk { printer: Some("photocraft-no-such-printer".into()), current: None, copies: 1, collate: false });
        if chosen.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let why = chosen.expect("answered").0.expect_err("no such printer");
    assert!(!why.is_empty());
}
