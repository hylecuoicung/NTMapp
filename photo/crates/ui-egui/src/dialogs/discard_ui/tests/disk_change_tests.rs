// NTMapp:
//! Save in the unsaved-changes question while another app changed the document's file: the question whether to
//! replace that file is answered first, with nothing on top of it, and the close goes on once the file is written.

use super::*;
use crate::disk_change_prompt::HeldSave;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Written = Rc<RefCell<Vec<String>>>;

/// An unsaved document whose file another app changed since it was opened, and one more unsaved document with a file
/// nobody else changed. Their writes are recorded.
fn changed_on_disk() -> (Box<PhotocraftApp>, Written) {
    let mut app = app_with_docs(2);
    let stamp = Rc::new(Cell::new(1));
    let on_disk = stamp.clone();
    app.services.file_stamp = Some(Box::new(move |_| Some(crate::FileStamp { len: on_disk.get(), modified: None })));
    app.session.set_active(0);
    app.opened_from("/pics/shared.psd");
    stamp.set(2);
    app.session.set_active(1);
    app.opened_from("/pics/own.psd");
    make_dirty(&mut app, 1);
    make_dirty(&mut app, 0);
    let written = Written::default();
    let w = written.clone();
    app.services.export = Some(Box::new(|_: &photocraft_doc::Document, _: &str, _: &crate::ExportSettings| Ok((b"out".to_vec(), Vec::new()))));
    app.services.write = Some(Box::new(move |path: &str, _: &[u8]| {
        w.borrow_mut().push(path.to_string());
        Ok(())
    }));
    (app, written)
}

/// The question whether to replace the changed file.
fn replace_question(h: &Prompted) -> Option<DialogId> {
    crate::dialogs::alerts::prompt_tagged::<HeldSave>(h.state())
}

#[test]
fn a_close_with_save_goes_on_after_the_answer_about_a_file_another_app_changed() {
    for (command, params) in [("file.close", json!({"document": 0})), (EXIT, Value::Null)] {
        let (app, written) = changed_on_disk();
        let ctx = app.ctx().clone();
        let shared = doc_id(&app, 0);
        let mut h = prompt_for_params(app, command, &params, craft::host::target::Os::Windows);
        assert!(asks_about(&h, shared), "{command}");
        answer(&mut h, "save", false);
        h.run_steps(3);
        let replace = replace_question(&h).expect("asks whether to replace the file");
        assert!(!question_open(&h), "{command}: nothing opens over that question");
        // Cancel leaves the file alone; the document is asked about again.
        crate::dialogs::cancel(h.state_mut(), &ctx, replace).unwrap();
        h.run_steps(3);
        assert!(asks_about(&h, shared), "{command}: the close is still pending");
        assert!(written.borrow().is_empty(), "{command}");
        // Replace writes it, and its document closes.
        answer(&mut h, "save", false);
        h.run_steps(3);
        let replace = replace_question(&h).expect("asks again");
        crate::dialogs::confirm(h.state_mut(), &ctx, replace).unwrap();
        h.run_steps(3);
        assert_eq!(*written.borrow(), ["/pics/shared.psd"], "{command}");
        assert!(index_of(h.state(), shared).is_none(), "{command}: saved, then closed");
        assert_eq!(docs_left(&h), (command == EXIT).then_some(1), "{command}: a quit goes on with the other document");
    }
}

/// One Save for all documents goes on with the others once the file is replaced.
#[test]
fn save_for_all_goes_on_after_the_file_is_replaced() {
    let (app, written) = changed_on_disk();
    let ctx = app.ctx().clone();
    let mut h = prompt_for(app, "file.closeAll", craft::host::target::Os::Windows);
    answer(&mut h, "save", true);
    h.run_steps(3);
    assert!(!question_open(&h));
    let replace = replace_question(&h).expect("asks whether to replace the file");
    crate::dialogs::confirm(h.state_mut(), &ctx, replace).unwrap();
    h.run_steps(5);
    assert_eq!(*written.borrow(), ["/pics/shared.psd", "/pics/own.psd"]);
    assert!(h.state().discard.is_none() && h.state().session.documents().is_empty());
}
