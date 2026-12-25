//! NTMapp: the Print dialog never waits on the window's thread for a printer or its driver (a printer shared from
//! another computer held the window for seconds, or for good; upstream #18223). Properties… is asked for on the
//! asking thread (`print_cmds::asking`). While the answer is out the dialog says what it waits for and keeps Print
//! back, and no pass of the dialog waits for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use craft::print::ui::HostedPrint;
use craft::ui::dialog::{DialogId, StackDialog as _};
use photocraft_engine::print_cmds::{ChosenSettings, PrintExt as _};
use serde_json::Value;

use super::print::{open_properties, print_params, properties_ask, settings_note, take_properties, wait_note, waiting_note};
use super::tests::{app, pass};
use super::{open_print, take};
use crate::PhotocraftApp;

/// Holds the spooler lock on another thread until released, as a driver call that is out holds it: no question to
/// a printer is answered meanwhile.
struct HeldSpooler {
    release: std::sync::mpsc::Sender<()>,
    released: Arc<AtomicBool>,
    holder: std::thread::JoinHandle<()>,
}

impl HeldSpooler {
    fn hold() -> Self {
        let (held_tx, held) = std::sync::mpsc::channel();
        let (release, released_rx) = std::sync::mpsc::channel::<()>();
        let released = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&released);
        let holder = std::thread::spawn(move || {
            photocraft_engine::print_cmds::with_spooler(|| {
                let _ = held_tx.send(());
                let _ = released_rx.recv_timeout(Duration::from_secs(20));
                done.store(true, Ordering::SeqCst);
            });
        });
        held.recv().expect("the spooler is held");
        HeldSpooler { release, released, holder }
    }

    /// Whether the holder gave the lock up by itself: a caller that waited for it saw this.
    fn timed_out(&self) -> bool {
        self.released.load(Ordering::SeqCst)
    }

    fn release(self) {
        let _ = self.release.send(());
        self.holder.join().expect("the holder ends");
    }
}

/// Print opened over two listed printers, "Studio" the default and chosen.
fn opened() -> (Box<PhotocraftApp>, DialogId) {
    let mut app = app();
    let listed = |name: &str, default| craft::print::Printer { name: name.into(), default, two_sided: None, description: String::new() };
    *app.session.printer_source_mut() = Some(Arc::new(move || vec![listed("Studio", true), listed("Office", false)]));
    let id = open_print(&mut app);
    turn(&mut app);
    (app, id)
}

/// One pass of the dialogs and of the app's taker, with the spooler held around the taker only: the stand-in's list
/// is asked for there, and between passes the asking thread gets the spooler for its answer.
fn turn(app: &mut PhotocraftApp) {
    let ctx = app.ctx().clone();
    pass(app);
    photocraft_engine::print_cmds::with_spooler(|| take(app, &ctx));
    pass(app);
}

/// Whether the open Print dialog's Print would start a job.
fn print_ready(app: &mut PhotocraftApp, id: DialogId) -> bool {
    let ctx = app.ctx().clone();
    app.framework.dialogs.get_mut_by_id::<HostedPrint>(id).expect("Print is open").confirm(&ctx).is_some()
}

/// The driver settings the print would hand the driver.
fn printed_settings(app: &mut PhotocraftApp, id: DialogId) -> Value {
    let dialog = app.framework.dialogs.get_mut_by_id::<HostedPrint>(id).expect("Print is open");
    print_params(dialog.fields())["printerSettings"].clone()
}

/// The paper the print would be laid out on.
fn paper_shown(app: &mut PhotocraftApp, id: DialogId) -> Value {
    let dialog = app.framework.dialogs.get_mut_by_id::<HostedPrint>(id).expect("Print is open");
    print_params(dialog.fields())["paper"].clone()
}

/// The freeze a shared printer caused: its driver holds the call that opens its settings window. No pass of the
/// dialog waits for it, Print is kept back while the settings are out (the print would go with the settings being
/// replaced there), and the answer is taken on a pass after the driver gave it.
#[test]
fn properties_never_holds_a_pass_and_keeps_print_back_until_the_driver_answers() {
    let (mut app, id) = opened();
    let ctx = app.ctx().clone();
    assert!(print_ready(&mut app, id), "a listed printer is chosen");

    let held = HeldSpooler::hold();
    open_properties(&mut app, &ctx);
    take(&mut app, &ctx);
    let asked_again = ctx.has_requested_repaint();
    pass(&mut app);
    let waited = held.timed_out();
    let kept_back = !print_ready(&mut app, id);
    held.release();
    assert!(!waited, "a pass of Print waited for the printer's driver");
    assert!(kept_back, "Print would go out while the driver's settings are being chosen");
    assert!(asked_again, "the dialog draws again by itself to take the answer");

    // The stand-in printers have no driver, so the answer is that the settings did not open; nothing was chosen.
    let mut answered = false;
    for _ in 0..4000 {
        turn(&mut app);
        if print_ready(&mut app, id) {
            answered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(answered, "the driver's answer was never taken");
    assert_eq!(printed_settings(&mut app, id), Value::Null, "no settings were chosen");
}

/// The driver's window answers later, and the dialog can have left its printer by then: settings chosen for that
/// printer's driver are not the new printer's, and a print must not go out with them.
#[test]
fn settings_that_come_back_for_a_printer_the_dialog_has_left_are_dropped() {
    let (mut app, id) = opened();
    let ctx = app.ctx().clone();
    let asked = properties_ask(app.framework.dialogs.get_mut_by_id::<HostedPrint>(id).expect("Print is open"));
    assert_eq!(asked.printer.as_deref(), Some("Studio"));
    app.framework.dialogs.set_json_field(&ctx, id, "printer", serde_json::json!("Office")).unwrap();
    turn(&mut app);
    let chosen = ChosenSettings { settings: "0011".into(), paper: Some((283.46, 425.2)) };
    let paper = paper_shown(&mut app, id);
    take_properties(&mut app, &asked, Some(Ok(Some(chosen.clone()))));
    assert_eq!(printed_settings(&mut app, id), Value::Null, "Studio's driver settings went to Office");
    assert_eq!(paper_shown(&mut app, id), paper, "Studio's paper went to Office");

    // The same answer for the printer still chosen is taken.
    let asked = properties_ask(app.framework.dialogs.get_mut_by_id::<HostedPrint>(id).expect("Print is open"));
    take_properties(&mut app, &asked, Some(Ok(Some(chosen))));
    assert_eq!(printed_settings(&mut app, id), serde_json::json!("0011"));
    assert_ne!(paper_shown(&mut app, id), paper, "the paper comes with the settings");
}

/// The dialog says nothing while a printer answers as fast as one on this computer does, then that it waits, and
/// for a printer that does not answer for how long.
#[test]
fn the_wait_for_a_printer_is_said_once_it_is_long() {
    assert_eq!(waiting_note(None), None);
    assert_eq!(waiting_note(Some(Duration::from_millis(50))), None);
    let short = waiting_note(Some(Duration::from_secs(2))).expect("a wait of seconds is said");
    let long = waiting_note(Some(Duration::from_secs(75))).expect("a long wait is said");
    assert!(long.contains("75"), "{long}");
    assert_ne!(short, long, "an unanswered printer is told apart from a slow one");
}

/// The line under the preview: nothing when the dialog waits for nothing, the driver window's whereabouts while one
/// is open (this dialog's or one left open earlier), else the wait.
#[test]
fn the_dialog_says_what_it_waits_for() {
    let long = Some(Duration::from_secs(30));
    assert_eq!(wait_note(false, false, true, long), None, "nothing of this dialog's is out");
    assert_eq!(wait_note(true, false, true, long).as_deref(), Some(settings_note(true)));
    assert_eq!(wait_note(false, true, true, long).as_deref(), Some(settings_note(false)), "an earlier dialog's window holds the list");
    assert_ne!(settings_note(true), settings_note(false));
    assert_eq!(wait_note(true, false, false, long), waiting_note(long), "the driver's window is still to open");
    assert_eq!(wait_note(false, true, false, Some(Duration::from_millis(10))), None, "a list that comes at once is not announced");
}
