//! The one drain of the commands the framework fired: every command a key, a menu row, the palette or the automation
//! interface runs reaches `menus::invoke_with_paste` from here, once per frame. The rules a key press adds on top
//! apply to `FireSource::Key` only.

use craft::keymap::{Chord, Key, Mods};
use craft::ui::runtime::commands::{FirePhase, FireSource, Fired};
use serde_json::{Value, json};

use super::{FilmcraftApp, PanelKind, menus, state::Mode};
use crate::dock::LayoutExt as _;

impl FilmcraftApp {
    /// Runs the commands fired since the last frame, in order. Called on the first logic pass only: that pass owns the
    /// frame's input, and a later pass of the same frame finds `fired` empty, so nothing runs twice.
    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Esc exits cinema mode unconditionally, even when a dialog or text field has focus.
        if self.ui.fullscreen_program && crate::framework::take_window_cancel(ctx) {
            self.ui.fullscreen_program = false;
            let restore = self.ui.cinema_was_fullscreen;
            if let Some(prev) = self.ui.cinema_prev_focus.take() {
                self.ui.focused = prev;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(restore));
        }
        // Esc cancels a dynamic trim in progress.
        if self.session.trim_play.dynamic.is_some() && crate::framework::take_window_cancel(ctx) {
            let _ = self.session.execute("trim.cancelDynamic", json!({}));
        }
        for fired in std::mem::take(&mut self.fired) {
            self.run_fired(ctx, fired);
        }
        crate::panels::multicam::after_input(self, ctx);
    }

    /// Runs one fired command through the route chain, after the rules of its source.
    fn run_fired(&mut self, ctx: &egui::Context, mut fired: Fired) {
        // NTMapp: the command of a panel that neither is in use nor has the keys, on a key whose own command cannot run now. The
        // key does what it has in the panel in use, or nothing. One that clears is the panel's own there in any case.
        let clears_here = is_delete_key(&fired) && self.clears_its_own();
        if fired.source == FireSource::Key
            && !clears_here
            && let Some(chord) = fired.key.map(|key| Chord::new(fired.mods, key))
        {
            let panels: Vec<PanelKind> = std::iter::once(self.ui.focused).chain(self.key_panel(ctx)).collect();
            if self.strays(ctx, &chord, &fired.command, &panels) {
                let Some(command) = self.key_command(ctx, &chord) else { return };
                fired.command = command;
            }
        }
        // The framework's Edit ▸ Delete (bound to Delete and Backspace) is the app's Clear; the engine has no
        // `edit.delete`. Its Select All (`edit.select_all`, Cmd+A when a focused component takes no edit) is the app's
        // `edit.selectAll`, which the panel in focus routes (`menus::invoke`).
        let id = match fired.command.id.as_str() {
            "edit.delete" => "edit.clear".to_string(),
            // NTMapp: a set of shortcuts, Final Cut's for one, can give Backspace to Ripple Delete.
            "edit.rippleDelete" if clears_here => "edit.clear".to_string(),
            // NTMapp: Project's Clear has Delete everywhere in the app, and its list keeps the keys after a click on the tab of
            // another panel. What is in use there has nothing to do with the items.
            "project.delete" if is_delete_key(&fired) && !self.project_in_use() => "edit.clear".to_string(),
            "edit.select_all" => "edit.selectAll".to_string(),
            other => other.to_string(),
        };
        let pasted = fired.pasted.take();
        let mut params = if fired.command.params.is_null() { json!({}) } else { fired.command.params.clone() };
        if fired.source == FireSource::Key && self.apply_key_rules(ctx, &id, fired.phase, &mut params) {
            return;
        }
        // The Text panel toolbar's Extract and Lift clear the transcript
        // selection once they ran, as production's toolbar did; a shortcut, the palette and automation leave it.
        let from_toolbar = matches!(fired.source, FireSource::Pointer | FireSource::Access);
        match menus::invoke_with_paste(self, ctx, &id, params, pasted) {
            Ok(done) => {
                if from_toolbar && matches!(id.as_str(), "transcript.extract" | "transcript.lift") {
                    self.ui.transcript_sel = None;
                }
                // NTMapp: what the command left as it was, like a locked music track
                if let Some(warnings) = menus::messages(&done, "warnings") {
                    self.ui.status = warnings;
                }
                // NTMapp: a panel shown by its key takes the keys from what was clicked in another one: Delete went on working
                // there. It gives them to none of its own controls: the first one can be a list whose choice the arrows change.
                // One that is maximized gives way to it, as to an item opened in Source.
                if fired.source == FireSource::Key
                    && let Some(panel) = id.strip_prefix("window.panel.").and_then(PanelKind::from_name)
                {
                    if self.key_panel(ctx) != Some(panel)
                        && let Some(left) = ctx.memory(|memory| memory.focused())
                    {
                        ctx.memory_mut(|memory| memory.surrender_focus(left));
                    }
                    if self.ui.keys.maximized.is_some_and(|shown| shown != panel) {
                        self.ui.keys.maximized = None;
                    }
                }
            }
            Err(e) => self.ui.status = e,
        }
    }

    /// The rules of a key press. Returns true when the press is consumed here and the command must not run.
    fn apply_key_rules(&mut self, ctx: &egui::Context, id: &str, phase: FirePhase, params: &mut Value) -> bool {
        // NTMapp: while previews render or an export runs, no shortcut edits the sequence under the dialog.
        if crate::job_dialog::blocks_input(self) {
            return true;
        }
        match phase {
            // No FilmCraft command is momentary: the release of a key runs nothing.
            FirePhase::Release => return true,
            // Transport commands start, stop or toggle playback, so the OS repeats of a held Space would flip
            // Play/Stop many times a second; they run once per press. Stepping, nudging and the rest keep repeating.
            FirePhase::Repeat if is_transport(id) => return true,
            // A held Ctrl+V pastes once: a repeat would paste the same clips again.
            FirePhase::Repeat if id.starts_with("edit.paste") => return true,
            _ => {}
        }
        // NTMapp: the Edit page's panels are hidden on the other pages, but one of them still counts as the panel in
        // focus: Delete, Cut, Paste or a nudge there would change clips nobody sees. The menus still run everything.
        if self.ui.mode != Mode::Edit && !leaves_the_edit_alone(id) {
            return true;
        }
        // Backspace in the History panel is its Delete Redoable Actions (it asks first), not the timeline's Clear.
        if self.ui.focused == PanelKind::History && id == "edit.clear" {
            if let Err(e) = menus::invoke(self, ctx, "history.deleteRedoable", json!({})) {
                self.ui.status = e;
            }
            return true;
        }
        // Clear in the Project panel removes the selected bin when no item is selected (#587).
        // NTMapp: Clear is the panel's own while it, or the window of a bin, is in use, and leaves the clips alone: one that was
        // clicked before has the keys still after a click on the panel's tab.
        if self.project_in_use() && matches!(id, "project.delete" | "edit.clear") {
            self.ui.project_panel.rename = None;
            let selected = crate::panels::project::to_clear(self, crate::panels::project::shown_panel(self));
            if id == "edit.clear" {
                if let Some(p) = selected
                    && let Err(e) = menus::invoke(self, ctx, "project.delete", p)
                {
                    self.ui.status = e;
                }
                return true;
            }
            match selected {
                Some(p) => *params = p,
                // NTMapp: what is selected is in another tab or window
                None if !self.session.state.project_selection.is_empty() => return true,
                None => {}
            }
        }
        // Clear and Ripple Delete in Effect Controls never reach the clip (#1354). They remove the selected effect,
        // or the selected mask when no effect is selected; Motion and the other fixed effects cannot be removed. A
        // selection made on a clip the panel no longer shows is stale and removes nothing (#1400 review). With nothing
        // removable selected the key is consumed and does nothing, so a repeated Backspace cannot fall through to
        // `edit.clear` and delete the timeline clip. A transition shown in the panel is the exception: `edit.clear`
        // removes it, as it does from the Timeline, and Ripple Delete is consumed.
        if self.ui.focused == PanelKind::EffectControls && matches!(id, "edit.clear" | "edit.rippleDelete") {
            // NTMapp: from upstream #6445, down to the selected keyframes' delete.
            // Holding Delete after removing keys must not also delete their effect.
            if matches!(phase, FirePhase::Repeat) {
                return true;
            }
            // Select All from a heading leaves focus outside the keyframe lane. Consume the
            // press even if pruning drops every stale key, so it cannot remove the effect.
            if !self.ui.keyframe_selection.is_empty() {
                crate::panels::effect_controls::keys::delete_selection(self);
                return true;
            }
            // the clips the panel shows: the selected video clip and its linked audio clip
            let shown = crate::panels::effect_controls::selected_clips(self);
            let remove = match (&self.session.state.selected_effect, &self.session.state.selected_mask) {
                (Some(e), _) if shown.iter().any(|(c, _, _)| *c == e.clip) => self.session.active_sequence().and_then(|s| {
                    let (_, it) = s.find_item(e.clip)?;
                    let idx = e.index(&it.effects)?;
                    if it.effects.get(idx)?.def().is_some_and(|d| d.intrinsic) {
                        None
                    } else {
                        Some(("effects.remove", json!({"clip": e.clip.0, "index": idx})))
                    }
                }),
                (None, Some(m)) if shown.iter().any(|(c, _, _)| *c == m.clip) => {
                    Some(("masks.remove", json!({"clip": m.clip.0, "effect": m.effect, "mask": m.mask})))
                }
                _ => None,
            };
            let remove = remove.or_else(|| {
                (id == "edit.clear" && shown.is_empty() && crate::panels::transition_controls::selected(self).is_some()).then(|| ("edit.clear", json!({})))
            });
            if let Some((cmd, params)) = remove
                && let Err(e) = menus::invoke(self, ctx, cmd, params)
            {
                self.ui.status = e;
            }
            return true;
        }
        // Mark In/Out and the split marks go to the Source monitor when it has focus.
        if self.ui.focused == PanelKind::Source
            && (matches!(id, "markers.markIn" | "markers.markOut" | "markers.clearInOut")
                || id.starts_with("markers.markSplit")
                || id.starts_with("markers.goToSplit"))
        {
            *params = json!({"target": "source"});
        }
        false
    }

    /// NTMapp: whether the Project panel or the window of a bin is in use. One that was closed is so until another panel is
    /// clicked, but nobody sees what is selected there.
    pub(super) fn project_in_use(&self) -> bool {
        matches!(self.ui.focused, PanelKind::Project | PanelKind::Bin(_)) && self.ui.dock.is_visible(self.ui.focused)
    }

    /// NTMapp: whether Clear is for what is selected in the panel in use itself, and never for a clip.
    fn clears_its_own(&self) -> bool {
        matches!(self.ui.focused, PanelKind::History | PanelKind::Script) || self.project_in_use()
    }
}

/// Whether a key may run the command `id` while the Edit page is hidden: one that changes neither the clips nor what is
/// selected there, or none of the app's own (the framework's, such as those of a list on the page).
// NTMapp: a list of what may run, so that a command added later is held back until somebody thinks of it.
fn leaves_the_edit_alone(id: &str) -> bool {
    const RUNS: [&str; 24] = [
        "app.",
        "audio.toggleScrubbing",
        "edit.copy",
        "edit.find",
        "export.",
        "file.",
        "help.",
        "markers.clearIn",
        "markers.clearOut",
        "markers.goNext",
        "markers.goPrev",
        "markers.goTo",
        "markers.mark",
        "mediaBrowser.",
        "mode.",
        "panel.",
        "playback.",
        "playhead.",
        "sequence.goTo",
        "sequence.render",
        "source.playback.",
        "tool.",
        "view.",
        "window.",
    ];
    // Close takes the sequence's tab away, New Bin From Selection moves the clips selected in the Project panel.
    const HELD: [&str; 2] = ["file.close", "file.newBinFromSelection"];
    RUNS.iter().any(|runs| id.starts_with(runs)) && !HELD.contains(&id)
        || !(filmcraft_engine::find_command(id).is_some() || menus::frontend_commands().any(|command| command.id == id))
}

/// NTMapp: whether `fired` is a press of Delete or Backspace alone.
fn is_delete_key(fired: &Fired) -> bool {
    fired.mods == Mods::NONE && matches!(fired.key, Some(Key::Delete | Key::Backspace))
}

/// Whether `id` is a transport command.
fn is_transport(id: &str) -> bool {
    id.starts_with("playback.") || id.starts_with("source.playback.")
}

#[cfg(test)]
mod tests {
    use craft::keymap::CommandRef;
    use craft::ui::runtime::commands::{FirePhase, FireSource, Fired};
    use serde_json::json;

    use crate::FilmcraftApp;

    fn press(app: &mut FilmcraftApp, ctx: &egui::Context, id: &str, phase: FirePhase) {
        app.fired.push(Fired::new(CommandRef::new(id), FireSource::Key, phase, 0.0));
        app.handle_shortcuts(ctx);
    }

    fn demo_app() -> FilmcraftApp {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        FilmcraftApp::new(session, &egui::Context::default())
    }

    /// Holding Space sends one press and then OS key repeats: Play/Stop runs once, not once per repeat, or playback
    /// flickers between playing and paused. Frame stepping is meant to be held: its repeats keep running.
    #[test]
    fn held_space_toggles_playback_once() {
        let ctx = egui::Context::default();
        let mut app = demo_app();
        let before = app.playback.playing;
        press(&mut app, &ctx, "playback.toggle", FirePhase::Press);
        let started = app.playback.playing;
        assert_ne!(started, before, "the press toggles playback");
        press(&mut app, &ctx, "playback.toggle", FirePhase::Repeat);
        assert_eq!(app.playback.playing, started, "the first repeat toggles nothing");
        press(&mut app, &ctx, "playback.toggle", FirePhase::Repeat);
        assert_eq!(app.playback.playing, started, "repeats toggle nothing");

        let start = app.session.playhead();
        press(&mut app, &ctx, "playhead.stepForward", FirePhase::Press);
        let first = app.session.playhead();
        assert!(first > start, "the press steps");
        press(&mut app, &ctx, "playhead.stepForward", FirePhase::Repeat);
        assert!(app.session.playhead() > first, "a repeat steps again");
    }
}
