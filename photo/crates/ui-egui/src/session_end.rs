//! NTMapp: asking about unsaved work before the computer shuts down, restarts or signs the user out.
//!
//! Windows asks every program first and ends those that don't object without another word, so unsaved work was lost.
//! While there is some, or a save still runs, the app objects through [`Services::session_end`](crate::Services) with
//! a reason Windows shows. Once Windows asked, the work goes to crash recovery at once (the user may choose to shut
//! down anyway) and the window is asked to close, so the usual Save, Don't Save, Cancel question comes up.

use crate::PhotocraftApp;

/// Once per frame: says whether the session may end, and acts when it was about to.
pub(crate) fn tick(app: &mut PhotocraftApp, ctx: &egui::Context) {
    let reason = if app.has_unsaved_work() {
        Some(tl!("NTM Digital Photo has unsaved changes."))
    } else if app.saving() {
        Some(tl!("NTM Digital Photo is still saving a file."))
    } else {
        None
    };
    if !app.services.session_end.as_mut().is_some_and(|hold| hold(reason)) {
        return;
    }
    log::info!("the session is about to end; asking about unsaved work first");
    if let Err(e) = crate::gpu_status::save_for_recovery(app) {
        log::error!("{e}");
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;

    use super::tick;
    use crate::{PhotocraftApp, Services};

    /// One frame's call; whether it asked the window to close.
    fn closes(app: &mut PhotocraftApp) -> bool {
        let ctx = app.ctx().clone();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| tick(app, ui.ctx()));
        out.textures_delta.clear();
        let commands = out.viewport_output.remove(&egui::ViewportId::ROOT).map(|o| o.commands).unwrap_or_default();
        commands.iter().any(|c| matches!(c, egui::ViewportCommand::Close))
    }

    #[test]
    fn unsaved_work_holds_the_end_of_the_session_and_is_saved_for_recovery_before_the_question() {
        let (held, asked, recovered) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)), Rc::new(RefCell::new(Vec::new())));
        let (hold, ask, copies) = (held.clone(), asked.clone(), recovered.clone());
        let services = Services {
            session_end: Some(Box::new(move |reason| {
                hold.set(reason.is_some());
                ask.take()
            })),
            autosave: Some(Box::new(move |doc: &Arc<photocraft_doc::Document>, _: u64, _: Option<&str>| {
                copies.borrow_mut().push(doc.id);
                Ok(())
            })),
            ..Default::default()
        };
        let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), services);
        app.run("file.new", serde_json::json!({"width": 8, "height": 8})).unwrap();
        assert!(!closes(&mut app) && !held.get(), "nothing is unsaved: the session may end");

        app.run("layer.new.layer", serde_json::json!({})).unwrap();
        assert!(!closes(&mut app) && held.get(), "unsaved work holds it");
        assert!(recovered.borrow().is_empty());

        asked.set(true);
        assert!(closes(&mut app), "the window is asked to close, which asks about the work");
        assert_eq!(*recovered.borrow(), [app.session.documents()[0].doc.id], "and the work is safe meanwhile");
        assert!(!closes(&mut app), "once for each time the session was about to end");
    }
}
