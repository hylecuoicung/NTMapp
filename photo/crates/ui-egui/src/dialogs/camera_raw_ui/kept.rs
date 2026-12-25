//! NTMapp: what the user set in RAW Develop or Local Adjustments, kept while its background job runs. The window has
//! closed by then, so a job that is cancelled (Esc) or fails would take minutes of work with it: the next RAW Develop
//! or Local Adjustments on the same layer starts with them instead.

use photocraft_algo::camera_raw::masks::LocalMask;
use photocraft_doc::{DocId, LayerId};
use photocraft_engine::jobs::{JobEvent, JobId, JobOutcome};
use serde_json::Value;

use super::{CameraRaw, PhotocraftApp};

/// What was set, by the window it was set in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Edit {
    Settings(Box<CameraRaw>),
    Masks(Vec<LocalMask>),
}

/// An edit and where it applies: `filter` is the Smart Filter it edits, `None` for a new one or for pixels.
#[derive(Clone, Debug)]
pub(crate) struct Sent {
    pub(crate) document: DocId,
    pub(crate) layer: LayerId,
    pub(crate) filter: Option<usize>,
    pub(crate) edit: Edit,
}

impl Sent {
    fn same_window(&self, other: &Sent) -> bool {
        (self.document, self.layer, self.filter) == (other.document, other.layer, other.filter)
            && std::mem::discriminant(&self.edit) == std::mem::discriminant(&other.edit)
    }
}

/// The edits whose jobs run, and those whose jobs ended without writing them.
#[derive(Default)]
pub(crate) struct Kept {
    running: Vec<(JobId, Sent)>,
    left: Vec<Sent>,
}

/// Remembers `edit` of the active document with the job that `reply`, the command's, says is running. An edit applied
/// at once needs no memory.
pub(crate) fn sent(app: &mut PhotocraftApp, reply: &Value, layer: LayerId, filter: Option<usize>, edit: Edit) {
    if let (Some(job), Some(st)) = (crate::jobs_ui::pending_job(reply), app.session.active()) {
        let document = st.doc.id;
        app.raw_kept.running.push((job, Sent { document, layer, filter, edit }));
    }
}

/// Keeps an edit that was not written, for [`take_settings`] or [`take_masks`]; `false` when its layer is gone.
pub(super) fn keep(app: &mut PhotocraftApp, sent: Sent) -> bool {
    let exists = |s: &Sent| app.session.documents().iter().any(|st| st.doc.id == s.document && st.doc.layer(s.layer).is_some());
    let exists_now = exists(&sent);
    let left = std::mem::take(&mut app.raw_kept.left).into_iter().filter(|s| exists(s) && !s.same_window(&sent)).collect();
    app.raw_kept.left = left;
    if exists_now {
        app.raw_kept.left.push(sent);
    }
    exists_now
}

fn take(app: &mut PhotocraftApp, matches: impl Fn(&Sent) -> bool) -> Option<Edit> {
    let at = app.raw_kept.left.iter().position(matches)?;
    Some(app.raw_kept.left.remove(at).edit)
}

/// The settings RAW Develop starts with on `layer` of the active document, once, when its last OK there was not written.
pub(super) fn take_settings(app: &mut PhotocraftApp, layer: LayerId, filter: Option<usize>) -> Option<CameraRaw> {
    let document = app.session.active()?.doc.id;
    let here = |s: &Sent| (s.document, s.layer, s.filter) == (document, layer, filter) && matches!(s.edit, Edit::Settings(_));
    match take(app, here)? {
        Edit::Settings(settings) => Some(*settings),
        Edit::Masks(_) => None,
    }
}

/// The masks Local Adjustments starts with on `layer` of the active document, as [`take_settings`].
pub(crate) fn take_masks(app: &mut PhotocraftApp, layer: LayerId, filter: Option<usize>) -> Option<Vec<LocalMask>> {
    let document = app.session.active()?.doc.id;
    let here = |s: &Sent| (s.document, s.layer, s.filter) == (document, layer, filter) && matches!(s.edit, Edit::Masks(_));
    match take(app, here)? {
        Edit::Masks(masks) => Some(masks),
        Edit::Settings(_) => None,
    }
}

/// The end of a job started with [`sent`]. `true` when it ended without writing the edit: that is reported here, with
/// where the edit is now.
pub(super) fn on_event(app: &mut PhotocraftApp, e: &JobEvent) -> bool {
    let Some(at) = app.raw_kept.running.iter().position(|(job, _)| *job == e.id) else { return false };
    let (_, edit) = app.raw_kept.running.remove(at);
    if matches!(e.outcome, JobOutcome::Done(_)) {
        return false;
    }
    let where_now = match &edit.edit {
        Edit::Settings(_) => tl!("Its settings are kept: open RAW Develop on this layer again to go on with them."),
        Edit::Masks(_) => tl!("Its masks are kept: open Local Adjustments on this layer again to go on with them."),
    };
    let document = edit.document;
    if !keep(app, edit) {
        return false;
    }
    app.sync_views();
    // With the picture's name: of raws opened together it is not always the one in front.
    let name = app.session.documents().iter().find(|st| st.doc.id == document).map(|st| st.doc.name.clone()).unwrap_or_default();
    report(app, e, format!("{name}: {where_now}"));
    true
}

fn report(app: &mut PhotocraftApp, e: &JobEvent, where_now: String) {
    use craft::theme::variant::Tone;
    let (message, tone) = match &e.outcome {
        JobOutcome::Failed(err) => (format!("{}: {err}", e.label), Tone::Bad),
        _ => (crate::i18n::fmt(tl!("Canceled {label}"), &[("label", &e.label)]), Tone::Neutral),
    };
    app.ui.status = message.clone();
    app.ui.status_error = tone == Tone::Bad;
    crate::notices::post(app, message, vec![where_now], tone, None);
}
