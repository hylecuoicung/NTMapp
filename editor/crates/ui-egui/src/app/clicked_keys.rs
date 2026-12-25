//! NTMapp: the keys a clicked control gives up (upstream issues #6444 and #6310).
//!
//! The framework gives the keys to whatever a click lands on: a clip, its volume line, a track button, the time ruler,
//! a list row. That control reads a plain Space as another press of itself, and in the Timeline and the monitors it
//! takes the arrows, Home, End and the page keys too, mostly to do nothing with them. An editor expects the transport
//! there, so a clicked control's Space, and in those panels its move keys, are claimed for the commands the keymap
//! gives them. Text being typed keeps its keys, and so does a control that Tab or a screen reader went to, the menu
//! bar, and the arrows of a control that moves something with them ([`ArrowControls`]).

use std::sync::LazyLock;

use craft::keymap::{Active, Chord, CommandRef, Key, Lookup, Mods};
use craft::ui::runtime::commands::{self, FirePhase, FireSource, Fired};
use craft::ui::runtime::focus::{self, ActivateKeys, KeepKeys, StopRec};
use craft::ui::runtime::keys::{self, PartRef};
use craft::ui::runtime::overlay::{self, OpenFilter};
use egui::accesskit::Action;

use super::{FilmcraftApp, PanelKind, state::Mode};

const SPACE: Chord = Chord::plain(Key::Space);

/// The keys that move the playhead or the view.
const MOVES: [Key; 8] = [Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End, Key::PageUp, Key::PageDown];

/// Space, and each of [`MOVES`] with every mix of Shift, Alt and Ctrl (Cmd on a Mac).
static CHORDS: LazyLock<Vec<Chord>> = LazyLock::new(|| {
    let mix = |bits: u8| Mods { shift: bits & 1 != 0, alt: bits & 2 != 0, cmd: bits & 4 != 0, ctrl: false };
    let moves = MOVES.into_iter().flat_map(|key| (0..8).map(move |bits| Chord { mods: mix(bits), key }));
    std::iter::once(SPACE).chain(moves).collect()
});

/// How many passes after a Tab a focus move is still that Tab's: the focus lands a pass or two later.
const TAB_LANDS_WITHIN: u8 = 3;

/// The controls on the Program canvas whose arrows move what was clicked: a mask's points and handles, the boxes of the
/// Transform effect and Corner Pin. The panel that shows one says so in every pass.
#[derive(Default)]
pub(crate) struct ArrowControls(std::collections::HashSet<egui::Id>);

impl ArrowControls {
    /// Whether the control `id` has a use for the arrows now.
    pub(crate) fn note(&mut self, id: egui::Id, uses: bool) {
        if uses {
            self.0.insert(id);
        } else {
            self.0.remove(&id);
        }
    }
}

/// What the last pass of a window saw of its key focus.
#[derive(Clone, Default)]
struct KeyFocus {
    /// The control that had the keys.
    stop: Option<(egui::Id, Option<PartRef>)>,
    /// The presses claimed from it.
    claimed: Vec<Chord>,
    /// Tab or a screen reader brought them there: the control keeps its keys.
    by_keys: bool,
    /// While a dialog has the keys: what `by_keys` was before it, which holds again once it gave them back.
    before_dialog: Option<bool>,
    /// The passes left in which a focus move is a Tab's.
    tabbing: u8,
    /// The pass and its time. A second call in one pass changes nothing, nor do the ticks of a hidden window, which
    /// run no pass.
    pass: Option<(u64, f64)>,
}

impl KeyFocus {
    /// Notes where the keys are now and whether Tab or a screen reader took them there.
    fn follow(&mut self, ctx: &egui::Context, stop: Option<(egui::Id, Option<PartRef>)>) {
        let modal = overlay::any_open(ctx, OpenFilter::AnyModal);
        if modal || in_window_above(ctx) {
            self.before_dialog.get_or_insert(self.by_keys);
        } else if let Some(before) = self.before_dialog.take() {
            // A Tab in the dialog says nothing about the control the keys go back to.
            (self.by_keys, self.tabbing) = (before, 0);
            self.stop = stop;
        }
        let events = keys::pass_events(ctx);
        let clicked = events.iter().any(|(_, event)| matches!(event, egui::Event::PointerButton { pressed: true, .. }));
        let tabbed = events.iter().any(|(_, event)| matches!(event, egui::Event::Key { key: egui::Key::Tab, pressed: true, .. }));
        let asked = ctx
            .input(|input| input.events.iter().any(|event| matches!(event, egui::Event::AccessKitActionRequest(request) if request.action == Action::Focus)));
        if clicked {
            (self.by_keys, self.tabbing) = (false, 0);
            // A window that is not modal may lose the keys to this very click.
            if !modal {
                self.before_dialog = self.before_dialog.map(|_| false);
            }
        } else if tabbed {
            self.tabbing = TAB_LANDS_WITHIN;
        }
        self.by_keys |= asked || (self.tabbing > 0 && stop != self.stop);
        self.tabbing = self.tabbing.saturating_sub(1);
        self.stop = stop;
    }
}

/// Whether the keys are in a window that stands above the panels without blocking them, an audio effect's editor. A
/// floating panel's own window is no such window, though it counts as a layer.
fn in_window_above(ctx: &egui::Context) -> bool {
    ctx.viewport_id() == egui::ViewportId::ROOT && overlay::top(ctx).is_some_and(|window| focus::focus_in_scope(ctx, window) == Some(true))
}

impl FilmcraftApp {
    /// Runs the presses this pass claimed and claims the next ones. Every pass of a window calls it: the main window's
    /// before its fired commands run, a floating window's from the panels it shows.
    pub(crate) fn clicked_keys(&mut self, ctx: &egui::Context) {
        let at = egui::Id::unique("filmcraft.clicked_keys").with(ctx.viewport_id());
        let mut held = ctx.data(|data| data.get_temp::<KeyFocus>(at)).unwrap_or_default();
        let pass = Some((ctx.cumulative_pass_nr(), ctx.input(|input| input.time)));
        if held.pass == pass {
            return;
        }
        held.pass = pass;
        let claimed = std::mem::take(&mut held.claimed);
        if let Some((owner, _)) = held.stop {
            while let Some((chord, place)) = keys::take_first_claimed_placed(ctx, owner, &claimed) {
                self.fire_key(ctx, &chord, place);
            }
        }
        let focused = focus::focused_rec(ctx);
        held.follow(ctx, focused.as_ref().map(|rec| (rec.stop.id, rec.stop.part)));
        if let Some(rec) = focused.filter(|rec| !held.by_keys && self.gives_up_keys(ctx, rec)) {
            held.claimed = self.given_up(ctx, &rec);
            for chord in &held.claimed {
                keys::claim(ctx, rec.stop.id, *chord);
            }
        }
        ctx.data_mut(|data| data.insert_temp(at, held));
    }

    /// Whether the clicked control `rec` gives up keys at all: nobody types, and no dialog, menu or drag has them. An
    /// audio effect's editor stands open while the sound plays, so its Space is the transport's.
    fn gives_up_keys(&self, ctx: &egui::Context, rec: &StopRec) -> bool {
        let stop = &rec.stop;
        !(stop.host || stop.text || focus::takes_letters(&stop.keys))
            && !ctx.text_edit_focused()
            && self.ui.gfx_edit.is_none()
            && matches!(self.ui.mode, Mode::Edit | Mode::Export)
            && !ctx.input(|input| input.pointer.any_down())
            && !overlay::any_open(ctx, OpenFilter::AnyModal)
            && overlay::open_popups(ctx).is_empty()
            && !craft::ui::menu::bar::is_focused(ctx)
    }

    /// The presses of the clicked control `rec` that go to the keymap's commands: its Space, and its moves where it
    /// gives them up. One it declares for itself stays with it.
    fn given_up(&self, ctx: &egui::Context, rec: &StopRec) -> Vec<Chord> {
        let keys = &rec.stop.keys;
        let space = rec.stop.role.space || keys.activate.space();
        let moves = self.gives_up_moves(rec) && !in_window_above(ctx);
        let arrows = moves && !self.arrow_controls.0.contains(&rec.stop.id);
        let asked = CHORDS.iter().filter(|chord| match chord.key {
            Key::Space => space,
            Key::Left | Key::Right | Key::Up | Key::Down => arrows,
            _ => moves,
        });
        asked.filter(|chord| !keys.claims_chord(chord) && self.key_command(ctx, chord).is_some()).copied().collect()
    }

    /// Whether the clicked control `rec` gives up the keys that move: in the Timeline, the monitors and the tools it
    /// has no use for them that an editor expects. In Effect Controls the rows and the keyframes have one, the time
    /// ruler has not.
    fn gives_up_moves(&self, rec: &StopRec) -> bool {
        let keys = &rec.stop.keys;
        let ruler = keys.moves && keys.keep == KeepKeys::None && keys.activate == ActivateKeys::Neither;
        self.ui.mode == Mode::Edit
            && match self.ui.focused {
                PanelKind::Timeline | PanelKind::Program | PanelKind::Source | PanelKind::Tools => true,
                PanelKind::EffectControls => ruler,
                _ => false,
            }
    }

    /// The command the keymap gives `chord` in the focused panel. One that cannot run now is passed over, as it is for
    /// any key press.
    fn key_command(&self, ctx: &egui::Context, chord: &Chord) -> Option<CommandRef> {
        let focused = Active::panel(self.ui.focused.context_name());
        let runs = |command: &CommandRef| commands::resolve(ctx, command.clone()).enabled;
        match commands::keymap(ctx)?.lookup_where(chord, false, &focused, &[], &runs) {
            Lookup::Run(command) => Some(command),
            Lookup::Cycle(commands) => commands.into_iter().next(),
            _ => None,
        }
    }

    /// Fires the command of `chord` for the claimed press at `place` among the pass's events.
    fn fire_key(&mut self, ctx: &egui::Context, chord: &Chord, place: Option<usize>) {
        let Some(command) = self.key_command(ctx, chord) else { return };
        let repeats = place.and_then(|place| keys::key_repeat_at(ctx, place)) == Some(true);
        let phase = if repeats { FirePhase::Repeat } else { FirePhase::Press };
        self.fired.push(Fired::new(command, FireSource::Key, phase, ctx.input(|input| input.time)).mods(chord.mods));
        if ctx.viewport_id() != egui::ViewportId::ROOT {
            // The main window runs it, and nothing else may be waiting to wake that window.
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }
}
