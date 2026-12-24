//! NTMapp: Space plays and stops wherever the mouse clicked last (upstream issue #6444).
//!
//! The framework gives the keys to whatever a click lands on (a clip, its volume line, a track button, a list row), and
//! that control reads a plain Space as another press of itself. An editor expects the transport there, so the Space of
//! a clicked control is claimed for Play/Stop. Text being typed keeps its Space, and so does a control that Tab or a
//! screen reader went to.

use craft::keymap::{Chord, CommandRef, Key};
use craft::ui::runtime::commands::{self, FirePhase, FireSource, Fired};
use craft::ui::runtime::focus::{self, StopRec};
use craft::ui::runtime::keys::{self, PartRef};
use craft::ui::runtime::overlay::{self, OpenFilter};
use egui::accesskit::Action;

use super::{FilmcraftApp, state::Mode};

const SPACE: Chord = Chord::plain(Key::Space);

/// How many passes after a Tab a focus move is still that Tab's: the focus lands a pass or two later.
const TAB_LANDS_WITHIN: u8 = 3;

/// What the last pass of a window saw of its key focus.
#[derive(Clone, Copy, Default)]
struct KeyFocus {
    /// The control that had the keys.
    stop: Option<(egui::Id, Option<PartRef>)>,
    /// Tab or a screen reader brought them there: the control keeps its Space.
    by_keys: bool,
    /// The passes left in which a focus move is a Tab's.
    tabbing: u8,
    /// The pass and its time. A second call in one pass changes nothing, nor do the ticks of a hidden window, which
    /// run no pass.
    pass: Option<(u64, f64)>,
}

impl KeyFocus {
    /// Notes where the keys are now and whether Tab or a screen reader took them there.
    fn follow(&mut self, ctx: &egui::Context, stop: Option<(egui::Id, Option<PartRef>)>) {
        let events = keys::pass_events(ctx);
        let clicked = events.iter().any(|(_, event)| matches!(event, egui::Event::PointerButton { pressed: true, .. }));
        let tabbed = events.iter().any(|(_, event)| matches!(event, egui::Event::Key { key: egui::Key::Tab, pressed: true, .. }));
        let asked = ctx
            .input(|input| input.events.iter().any(|event| matches!(event, egui::Event::AccessKitActionRequest(request) if request.action == Action::Focus)));
        if clicked {
            (self.by_keys, self.tabbing) = (false, 0);
        } else if tabbed {
            self.tabbing = TAB_LANDS_WITHIN;
        }
        self.by_keys |= asked || (self.tabbing > 0 && stop != self.stop);
        self.tabbing = self.tabbing.saturating_sub(1);
        self.stop = stop;
    }
}

/// The command the keymap gives Space, while it can run.
fn command(ctx: &egui::Context) -> Option<CommandRef> {
    commands::holder(ctx, &SPACE).filter(|command| commands::resolve(ctx, command.clone()).enabled)
}

impl FilmcraftApp {
    /// Runs the Space presses this pass claimed and claims the next one. Every pass of a window calls it: the main
    /// window's before its fired commands run, a floating window's from the panels it shows.
    pub(crate) fn space_plays(&mut self, ctx: &egui::Context) {
        let at = egui::Id::new("filmcraft.space_key").with(ctx.viewport_id());
        let mut held = ctx.data(|data| data.get_temp::<KeyFocus>(at)).unwrap_or_default();
        let pass = Some((ctx.cumulative_pass_nr(), ctx.input(|input| input.time)));
        if held.pass == pass {
            return;
        }
        held.pass = pass;
        let focused = focus::focused_rec(ctx);
        let stop = focused.as_ref().map(|rec| (rec.stop.id, rec.stop.part));
        // The claim is the control's that had the keys when it was made.
        let owners = [held.stop, stop.filter(|_| stop != held.stop)];
        for (owner, _) in owners.into_iter().flatten() {
            while let Some((_, place)) = keys::take_first_claimed_placed(ctx, owner, &[SPACE]) {
                self.fire_space(ctx, place);
            }
        }
        held.follow(ctx, stop);
        if let Some(rec) = focused.filter(|rec| !held.by_keys && self.space_is_plays(ctx, rec)) {
            keys::claim(ctx, rec.stop.id, SPACE);
        }
        ctx.data_mut(|data| data.insert_temp(at, held));
    }

    /// Whether Space is Play/Stop's although the clicked control `rec` would take it: nobody types, and no dialog, menu
    /// or drag has the keys.
    fn space_is_plays(&self, ctx: &egui::Context, rec: &StopRec) -> bool {
        let stop = &rec.stop;
        (stop.role.space || stop.keys.activate.space())
            && !(stop.host || stop.text || focus::takes_letters(&stop.keys))
            && !ctx.text_edit_focused()
            && self.ui.gfx_edit.is_none()
            && matches!(self.ui.mode, Mode::Edit | Mode::Export)
            && !ctx.input(|input| input.pointer.any_down())
            && !overlay::any_open(ctx, OpenFilter::AnyModal)
            && overlay::open_popups(ctx).is_empty()
            && command(ctx).is_some()
    }

    /// Fires Space's command for the claimed press at `place` among the pass's events.
    fn fire_space(&mut self, ctx: &egui::Context, place: Option<usize>) {
        let Some(command) = command(ctx) else { return };
        let repeats = place.and_then(|place| keys::key_repeat_at(ctx, place)) == Some(true);
        let phase = if repeats { FirePhase::Repeat } else { FirePhase::Press };
        self.fired.push(Fired::new(command, FireSource::Key, phase, ctx.input(|input| input.time)));
        if ctx.viewport_id() != egui::ViewportId::ROOT {
            // The main window runs it, and nothing else may be waiting to wake that window.
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }
}
