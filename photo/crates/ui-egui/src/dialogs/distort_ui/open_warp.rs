//! NTMapp: an open Puppet Warp or Perspective Warp has the keys, the commands and the canvas until it is committed or
//! cancelled.
//!
//! The canvas shows the warp's own copy of the document, so whatever reached the document behind it changed something
//! nobody saw: Ctrl+Z took back an earlier step instead of the last pin, Delete removed the layer, the arrows moved it
//! and the picked tool painted beside the mesh. So Undo, Redo, Delete and the arrows are the warp's. The commands that
//! wait for a pending crop ([`crate::crop_ui::available_while_pending`]) wait for the warp too, and so do the saves,
//! which would write the document without it. Of the tools only the ones that move the view run on its canvas.

use craft::behavior::kurbo::Vec2;
use photocraft_doc::DocId;
use photocraft_engine::jobs::{JobEvent, JobId, JobOutcome};
use serde_json::Value;

use crate::PhotocraftApp;

/// The commands that open the warps. The control channel drives an open one through the same ids (`{"ui": …}`).
const OPENERS: [&str; 4] = ["edit.puppetWarp", "edit.perspectiveWarp", "layer.smartObjects.puppetWarp", "layer.smartObjects.perspectiveWarp"];

/// Whether a warp is open on document `id`.
pub(crate) fn on(app: &PhotocraftApp, id: DocId) -> bool {
    let warp = &app.distort;
    warp.puppet.as_ref().is_some_and(|p| p.document == id) || warp.perspective.as_ref().is_some_and(|p| p.document == id)
}

/// Whether a warp is open on the active document.
pub(crate) fn open(app: &PhotocraftApp) -> bool {
    super::active_doc(app).is_some_and(|id| on(app, id))
}

/// Whether the open warp has a step to undo and one to redo.
pub(crate) fn steps(app: &PhotocraftApp) -> Option<(bool, bool)> {
    if !open(app) {
        return None;
    }
    let pins = app.distort.puppet.as_ref().map(|p| (p.warp.can_undo(), p.warp.can_redo()));
    pins.or_else(|| app.distort.perspective.as_ref().map(|p| (p.warp.can_undo(), p.warp.can_redo())))
}

/// The document whose open warp moved something: what closing it would lose.
pub(crate) fn unsaved(app: &PhotocraftApp) -> Option<DocId> {
    let warp = &app.distort;
    let moved = warp.puppet.as_ref().is_some_and(|p| p.warp.result().is_some()) || warp.perspective.as_ref().is_some_and(|p| p.warp.result().is_some());
    super::active_doc(app).filter(|id| moved && on(app, *id))
}

/// Whether command `id` runs while a warp is open: Undo and Redo do, on the warp's steps.
fn available(id: &str) -> bool {
    crate::crop_ui::available_while_pending(id) && !matches!(id, "image.crop" | "edit.toggleLastState") && !crate::transform_tool::saves_document(id)
}

/// Whether the open warp keeps command `id` back.
pub(crate) fn blocks(app: &PhotocraftApp, id: &str) -> bool {
    !available(id) && open(app)
}

/// Whether the menus' gate lets command `id` through while a warp is open. A save goes on to the refusal that says why
/// ([`disabled_reason`]): one that does nothing without a word looks like a saved file.
pub(crate) fn passes(id: &str) -> bool {
    available(id) || OPENERS.contains(&id) || crate::transform_tool::saves_document(id)
}

/// Whether the open warp drops command `id` of a key without a word.
pub(crate) fn holds_key(app: &PhotocraftApp, id: &str) -> bool {
    blocks(app, id) && !crate::transform_tool::saves_document(id)
}

/// Why command `id` is greyed while a warp is open, in English.
pub(crate) fn disabled_reason(app: &PhotocraftApp, id: &str) -> Option<String> {
    blocks(app, id).then(|| WAIT.into())
}

/// The menu state of command `id` while a warp is open; `None` where the command's own rules decide.
pub(crate) fn is_enabled(app: &PhotocraftApp, id: &str) -> Option<bool> {
    let (undo, redo) = steps(app)?;
    match id {
        "edit.undo" => Some(undo),
        "edit.redo" => Some(redo),
        _ => (!available(id)).then_some(false),
    }
}

/// What command `id` answers when it is run while a warp is open: Undo and Redo step the warp, and a save or a step in
/// History waits for it. `None` for the other commands, and when no warp is open.
pub(crate) fn intercept(app: &mut PhotocraftApp, id: &str) -> Option<Result<Value, String>> {
    if !open(app) {
        return None;
    }
    let waits = id == "edit.toggleLastState" || crate::crop_ui::jumps_in_history(id) || crate::transform_tool::saves_document(id);
    match id {
        "edit.undo" => step(app, false),
        "edit.redo" => step(app, true),
        _ if waits => return Some(Err(wait())),
        _ => return None,
    }
    Some(Ok(Value::Null))
}

/// [`intercept`] for a command run from a menu, a key or the palette, where everything that changes the document waits.
pub(crate) fn intercept_menu(app: &mut PhotocraftApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if blocks(app, id) && params.get("ui").is_none() {
        return Some(Err(wait()));
    }
    intercept(app, id)
}

/// Whether the open warp keeps back command `id` of a panel, which runs it without the menus' gate ([`intercept_menu`]);
/// the status line then says why. Picking and folding rows of the Layers panel changes no content and goes on.
pub(crate) fn holds_panel(app: &mut PhotocraftApp, id: &str) -> bool {
    let rows = matches!(id, "layer.select" | "select.deselectLayers" | "layer.setExpanded" | "layer.setEffectsExpanded");
    if rows || !blocks(app, id) {
        return false;
    }
    app.ui.status = wait();
    app.ui.status_error = true;
    true
}

/// What a save answers that does not come from a menu or a key, as the one of the unsaved-changes prompt: it would write
/// the document without the warp, and the prompt then closes it.
pub(crate) fn before_save(app: &PhotocraftApp, id: &str) -> Option<Result<Value, String>> {
    (crate::transform_tool::saves_document(id) && open(app)).then(|| Err(wait()))
}

const WAIT: &str = "Commit or cancel the warp first";

pub(crate) fn wait() -> String {
    tl!(WAIT).into()
}

/// Takes one step of the open warp back or forward; nothing during a drag or with no step to take.
fn step(app: &mut PhotocraftApp, redo: bool) {
    if app.distort.puppet.is_some() {
        let _ = if redo { crate::puppet_ui::redo(app) } else { crate::puppet_ui::undo(app) };
    } else if let Some(planes) = app.distort.perspective.as_mut() {
        let _ = if redo { planes.warp.redo() } else { planes.warp.undo() };
    }
}

/// Delete and Backspace remove the picked pins; Perspective Warp has nothing for them. `false` when no warp is open.
pub(crate) fn delete_key(app: &mut PhotocraftApp) -> bool {
    if !open(app) {
        return false;
    }
    if app.distort.puppet.as_ref().is_some_and(|p| !p.warp.dragging()) {
        let _ = crate::puppet_ui::delete_selected(app);
    }
    true
}

/// An arrow key moves the picked pins; `toward` is its direction in document units. `false` when no warp is open.
pub(crate) fn arrow_key(app: &mut PhotocraftApp, toward: Vec2, far: bool) -> bool {
    if !open(app) {
        return false;
    }
    if app.distort.puppet.as_ref().is_some_and(|p| !p.warp.dragging()) {
        crate::puppet_ui::nudge_selected(app, toward, far);
    }
    true
}

/// A warp another document took the front from, with what was placed.
pub(super) struct Left {
    puppet: Option<crate::puppet_ui::PuppetSession>,
    perspective: Option<crate::perspective_ui::PerspSession>,
}

/// Another document is at the front (a tab, File › New or Open, a dropped file): the warp is no longer open there. What
/// it moved waits for [`apply_left`]; a warp that moved nothing just ends.
pub(super) fn leave(app: &mut PhotocraftApp) {
    let front = super::active_doc(app);
    let warp = &mut app.distort;
    let puppet = warp.puppet.take_if(|p| Some(p.document) != front).filter(|p| p.warp.result().is_some());
    let perspective = warp.perspective.take_if(|p| Some(p.document) != front).filter(|p| p.warp.result().is_some());
    if puppet.is_some() || perspective.is_some() {
        warp.left.push(Left { puppet, perspective });
        app.ctx().request_repaint();
    }
}

/// Applies a warp that was left in its own document, in one step, as an open Free Transform is applied
/// (`transform_tool::end_if_left`): it was gone without a word. Runs once a frame. The warp is open again when its
/// document is back at the front by then: another one was there only for its save. A refused warp, or one whose document
/// or layer went away, ends as Esc would.
pub(crate) fn apply_left(app: &mut PhotocraftApp) {
    for Left { puppet, perspective } in std::mem::take(&mut app.distort.left) {
        let of = puppet.as_ref().map(|p| (p.document, p.layer)).or_else(|| perspective.as_ref().map(|p| (p.document, p.layer)));
        let Some((document, layer)) = of else { continue };
        let home = app.session.documents().iter().position(|st| st.doc.id == document && st.doc.layer(layer).is_some());
        let (Some(home), Some(front)) = (home, app.session.active_index()) else { continue };
        if home == front {
            if !app.distort.active() {
                (app.distort.puppet, app.distort.perspective) = (puppet, perspective);
            }
            continue;
        }
        // The commit's view sync sees the warp's document at the front again. The user did not go back to it, so what a
        // switch resets stays as the document at the front had it, and so does a warp opened there meanwhile.
        let (fill, viewed) = (app.ui.tool_options.crop.fill, app.path_document.clone());
        let opened = (app.distort.puppet.take(), app.distort.perspective.take());
        app.session.set_active(home);
        (app.distort.puppet, app.distort.perspective) = (puppet, perspective);
        finish(app, true);
        (app.distort.puppet, app.distort.perspective) = opened;
        app.session.set_active(front);
        app.ui.tool_options.crop.fill = fill;
        app.path_document = viewed;
    }
}

/// A committed warp whose job still runs, with what was placed.
pub(super) struct Applying {
    job: JobId,
    document: DocId,
    puppet: Option<crate::puppet_ui::PuppetSession>,
    perspective: Option<crate::perspective_ui::PerspSession>,
}

/// Takes what the command of a commit answered: a refused warp stays open. In the desktop app the command is a background
/// job, which is where the engine meets a locked layer, so the warp is kept until that has ended ([`on_job_event`]).
pub(crate) fn committed(
    app: &mut PhotocraftApp,
    reply: &Result<Value, String>,
    document: DocId,
    puppet: Option<crate::puppet_ui::PuppetSession>,
    perspective: Option<crate::perspective_ui::PerspSession>,
) {
    let warp = &mut app.distort;
    match reply.as_ref().map(crate::jobs_ui::pending_job) {
        Err(_) => (warp.puppet, warp.perspective) = (puppet, perspective),
        Ok(Some(job)) => warp.applying.push(Applying { job, document, puppet, perspective }),
        Ok(None) => {}
    }
}

/// The job of a committed warp ended: failed or cancelled opens the warp again with what was placed, unless its document
/// is no longer at the front or something else was opened on it meanwhile.
pub(crate) fn on_job_event(app: &mut PhotocraftApp, e: &JobEvent) {
    let Some(at) = app.distort.applying.iter().position(|a| a.job == e.id) else { return };
    let Applying { document, puppet, perspective, .. } = app.distort.applying.swap_remove(at);
    let taken = app.distort.active()
        || app.ui.transform.is_some()
        || app.ui.text_edit.is_some()
        || crate::crop_ui::pending(app)
        || super::modal_workspace(app).is_some();
    if !matches!(e.outcome, JobOutcome::Done(_)) && super::on_doc(app, document) && !taken {
        (app.distort.puppet, app.distort.perspective) = (puppet, perspective);
    }
}

/// Enter commits the open warp and Escape drops it, as the options bar's check mark and cancel button do.
pub(crate) fn finish(app: &mut PhotocraftApp, commit: bool) {
    if !commit {
        app.distort.puppet = None;
        app.distort.perspective = None;
    } else if app.distort.puppet.is_some() {
        crate::puppet_ui::commit(app);
    } else {
        crate::perspective_ui::commit(app);
    }
}
