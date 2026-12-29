//! NTMapp: the keys a clicked control gives up (upstream issues #6444 and #6310).
//!
//! The framework gives the keys to whatever a click lands on: a clip, its volume line, a track button, the time ruler,
//! a list row. That control reads a plain Space as another press of itself, and in the Timeline and the monitors it
//! takes the arrows, Home, End and the page keys too, mostly to do nothing with them. An editor expects the transport
//! there, so a clicked control's Space, and in those panels its move keys, are claimed for the commands the keymap
//! gives them. So are the move keys of any control outside the panel in use, in another panel, in the header or between the
//! panels: a click on a panel's tab, its shortcut and a move of it leave the keys where they were, and a click on a
//! disabled control gives them to a gutter. While no control has the keys, as after a click on an empty place, the
//! framework gives the arrows to the first canvas of the window, a monitor's picture, which does nothing with them: those
//! are claimed too. Text being typed keeps its keys, and so does a control that Tab or a screen reader went to, the menu
//! bar, and the arrows of a control that moves something with them ([`ArrowControls`]).

use std::sync::LazyLock;

use craft::behavior::Preview;
use craft::font_manager::picker::FontPickerOutput;
use craft::keymap::{Active, Chord, CommandRef, Key, Lookup, Mods, PressKind, Scope};
use craft::ui::form::SliderFieldOutput;
use craft::ui::runtime::commands::{self, FirePhase, FireSource, Fired};
use craft::ui::runtime::focus::{self, ActivateKeys, FocusTarget, KeepKeys, NudgeMods, StopRec};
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

    /// [`note`](Self::note) for one that moves with the arrows while no control has the keys, too.
    pub(crate) fn note_unfocused(&mut self, ctx: &egui::Context, id: egui::Id, uses: bool) {
        self.note(id, uses);
        with_key_focus(ctx, |held| held.arrows_used |= uses);
    }
}

/// Notes the canvas `id` that this pass shows, for the arrows the framework gives it while no control has the keys.
pub(crate) fn note_canvas(ctx: &egui::Context, id: egui::Id) {
    with_key_focus(ctx, |held| {
        if !held.canvases.contains(&id) {
            held.canvases.push(id);
        }
    });
}

/// The passes after a pick in which the framework may still give the keys back to the field of the list.
const FOCUS_SETTLES: u8 = 3;

/// Takes the keys from `field` of a panel once its number is `entered`: nobody types there any more, but a field with a
/// frame keeps them, and Space wrote into it instead of playing. A field that Tab or a screen reader went to keeps them, as
/// every control does. Says whether the keys are being taken.
pub(crate) fn let_go(ctx: &egui::Context, field: &egui::Response, entered: bool) -> bool {
    hand_on(ctx, field, entered, None)
}

/// [`let_go`], with the control `to` that gets the keys.
fn hand_on(ctx: &egui::Context, field: &egui::Response, entered: bool, to: Option<egui::Id>) -> bool {
    let at = field.id.with("filmcraft.let_go");
    let left = if entered && !by_keys(ctx) { FOCUS_SETTLES } else { ctx.data(|data| data.get_temp(at)).unwrap_or_default() };
    if left == 0 {
        return false;
    }
    if let Some(typing) = focused_in(ctx, field).filter(|typing| to != Some(*typing)) {
        match to {
            Some(to) => {
                focus::request(ctx, FocusTarget::Id(to));
            }
            None => ctx.memory_mut(|memory| memory.surrender_focus(typing)),
        }
    }
    ctx.data_mut(|data| data.insert_temp(at, left - 1));
    ctx.request_repaint();
    true
}

/// What has the keys inside `field`. Its place alone does not tell: the field of a window above can stand there too, and
/// that of another panel where `field` is scrolled out of view. What is out of view itself has the keys as well, until its
/// number is entered.
fn focused_in(ctx: &egui::Context, field: &egui::Response) -> Option<egui::Id> {
    let focused = ctx.memory(|memory| memory.focused())?;
    let text = ctx.read_response(focused)?;
    let shows_elsewhere = text.interact_rect.is_positive() && !field.interact_rect.contains_rect(text.interact_rect);
    (text.layer_id == field.layer_id && !shows_elsewhere && field.rect.contains_rect(text.rect)).then_some(focused)
}

/// [`let_go`] for the number beside a slider.
pub(crate) fn let_go_of_number(ctx: &egui::Context, row: &SliderFieldOutput) {
    let_go(ctx, &row.edit.response, is_entered(ctx, row));
}

/// [`let_go`] for one in a window above the panels, where the slider gets the keys: Escape closes the window only while it
/// has them.
pub(crate) fn hand_to_slider(ctx: &egui::Context, row: &SliderFieldOutput) {
    let field = &row.edit.response;
    hand_on(ctx, field, is_entered(ctx, row), Some(field.id.with("slider")));
}

/// Whether the number of `row` is entered now, which the row does not say: Enter was pressed while it had the keys. One that
/// was refused is not: it keeps them, to be corrected.
fn is_entered(ctx: &egui::Context, row: &SliderFieldOutput) -> bool {
    let enter = ctx.input(|input| input.key_pressed(egui::Key::Enter)) && ctx.text_edit_focused();
    enter && !row.rejected && focused_in(ctx, &row.edit.response).is_some()
}

/// [`let_go`] for the field of a font, where Space opened the list again.
pub(crate) fn let_go_of_font(ctx: &egui::Context, font: &FontPickerOutput) {
    let_go(ctx, &font.edit.response, is_picked(ctx, font));
}

/// Whether a font is picked now in the list of `font` with the mouse.
pub(crate) fn is_picked(ctx: &egui::Context, font: &FontPickerOutput) -> bool {
    let clicked = ctx.input(|input| input.pointer.any_released());
    // The list of a floating panel has a window of its own, which gets the click: a line picked there without a key.
    let elsewhere = || {
        let by_key = keys::pass_events(ctx).iter().any(|(_, event)| matches!(event, egui::Event::Key { pressed: true, .. }));
        let asked = ctx.input(|input| input.events.iter().any(|event| matches!(event, egui::Event::AccessKitActionRequest(_))));
        font.preview == Preview::Ended && !by_key && !asked
    };
    font.picked.is_some() && (clicked || elsewhere())
}

/// What the last pass of a window saw of its key focus.
#[derive(Clone, Default)]
struct KeyFocus {
    /// The control that had the keys.
    stop: Option<(egui::Id, Option<PartRef>)>,
    /// Whom the presses are claimed from: that control, or the canvases while no control has the keys.
    owners: Vec<egui::Id>,
    /// The presses claimed from them.
    claimed: Vec<Chord>,
    /// The canvases shown since that pass ([`note_canvas`]).
    canvases: Vec<egui::Id>,
    /// Whether something shown on them moves with the arrows while no control has the keys.
    arrows_used: bool,
    /// Tab or a screen reader brought them there: the control keeps its keys.
    by_keys: bool,
    /// While a dialog has the keys: what `by_keys` was before it, which holds again once it gave them back.
    before_dialog: Option<bool>,
    /// Whether a modal dialog was open.
    modal: bool,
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
        let events = keys::pass_events(ctx);
        let clicked = events.iter().any(|(_, event)| matches!(event, egui::Event::PointerButton { pressed: true, .. }));
        let tabbed = events.iter().any(|(_, event)| matches!(event, egui::Event::Key { key: egui::Key::Tab, pressed: true, .. }));
        if modal || in_window_above(ctx) {
            self.before_dialog.get_or_insert(self.by_keys);
        } else if let Some(before) = self.before_dialog.take() {
            // A Tab in the dialog says nothing about the control the keys go back to. One that took them out of a window
            // that stays open does: a panel that floats inside the main window is one.
            let left = !self.modal && (tabbed || self.tabbing > 0) && overlay::top(ctx).is_some();
            if !left {
                (self.by_keys, self.tabbing) = (before, 0);
                self.stop = stop;
            }
        }
        self.modal = modal;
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

/// Where a window keeps its [`KeyFocus`].
fn key_focus(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique("filmcraft.clicked_keys").with(ctx.viewport_id())
}

/// Changes the [`KeyFocus`] of the window that is drawn now.
fn with_key_focus(ctx: &egui::Context, change: impl FnOnce(&mut KeyFocus)) {
    let at = key_focus(ctx);
    ctx.data_mut(|data| change(data.get_temp_mut_or_default(at)));
}

/// Whether Tab or a screen reader took the keys of this window where they are, not a click.
fn by_keys(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<KeyFocus>(key_focus(ctx))).is_some_and(|held| held.by_keys)
}

impl FilmcraftApp {
    /// Runs the presses this pass claimed and claims the next ones. Every pass of a window calls it: the main window's
    /// before its fired commands run, a floating window's from the panels it shows.
    pub(crate) fn clicked_keys(&mut self, ctx: &egui::Context) {
        let at = key_focus(ctx);
        let mut held = ctx.data(|data| data.get_temp::<KeyFocus>(at)).unwrap_or_default();
        let pass = Some((ctx.cumulative_pass_nr(), ctx.input(|input| input.time)));
        if held.pass == pass {
            return;
        }
        held.pass = pass;
        for owner in &held.owners {
            while let Some((chord, place)) = keys::take_first_claimed_placed(ctx, *owner, &held.claimed) {
                self.fire_key(ctx, &chord, place);
            }
        }
        let (focused, before) = (focus::focused_rec(ctx), held.stop);
        held.follow(ctx, focused.as_ref().map(|rec| (rec.stop.id, rec.stop.part)));
        // In the pass after the keys moved nobody can say in which panel they are.
        let left_behind = held.stop == before && self.left_behind(ctx);
        let (canvases, arrows_used) = (std::mem::take(&mut held.canvases), std::mem::take(&mut held.arrows_used));
        (held.owners, held.claimed) = match &focused {
            Some(rec) if !held.by_keys && self.gives_up_keys(ctx, rec) => (vec![rec.stop.id], self.given_up(ctx, rec, left_behind)),
            None if !arrows_used && self.ui.mode == Mode::Edit && self.keys_are_free(ctx) => (canvases, self.left_to_canvas(ctx)),
            _ => Default::default(),
        };
        for owner in &held.owners {
            for chord in &held.claimed {
                keys::claim(ctx, *owner, *chord);
            }
        }
        ctx.data_mut(|data| data.insert_temp(at, held));
    }

    /// Whether the clicked control `rec` gives up keys at all.
    fn gives_up_keys(&self, ctx: &egui::Context, rec: &StopRec) -> bool {
        let stop = &rec.stop;
        !(stop.host || stop.text || focus::takes_letters(&stop.keys)) && self.keys_are_free(ctx)
    }

    /// Whether nobody types, and no dialog, menu or drag has the keys. An audio effect's editor stands open while the sound
    /// plays, so its Space is the transport's.
    fn keys_are_free(&self, ctx: &egui::Context) -> bool {
        !ctx.text_edit_focused()
            && self.ui.gfx_edit.is_none()
            && matches!(self.ui.mode, Mode::Edit | Mode::Export)
            && !ctx.input(|input| input.pointer.any_down())
            && !overlay::any_open(ctx, OpenFilter::AnyModal)
            && overlay::open_popups(ctx).is_empty()
            && !craft::ui::menu::bar::is_focused(ctx)
    }

    /// The presses of the clicked control `rec` that go to the keymap's commands: its Space, and its moves where it
    /// gives them up or was `left_behind`. One it declares for itself stays with it.
    fn given_up(&self, ctx: &egui::Context, rec: &StopRec, left_behind: bool) -> Vec<Chord> {
        let keys = &rec.stop.keys;
        let beside = in_window_above(ctx);
        // A slider has no use for Space, but in a window of its own it keeps it from the commands.
        let space = rec.stop.role.space || keys.activate.space() || beside;
        let moves = (left_behind || self.gives_up_moves(rec)) && (!beside || self.in_dock(ctx));
        let arrows = moves && !self.arrow_controls.0.contains(&rec.stop.id);
        let asked = CHORDS.iter().filter(|chord| match chord.key {
            Key::Space => space,
            Key::Left | Key::Right | Key::Up | Key::Down => arrows,
            _ => moves,
        });
        asked.filter(|chord| !keys.claims_chord(chord) && self.key_command(ctx, chord).is_some()).copied().collect()
    }

    /// Whether what has the keys of this window is in a panel. One that floats counts as a window above the panels where it
    /// has no window of its own, as while the main window is in full screen.
    fn in_dock(&self, ctx: &egui::Context) -> bool {
        self.dock_groups.iter().any(|(_, shown_in, group)| *shown_in == ctx.viewport_id() && commands::focus_within(ctx, *group))
    }

    /// The presses the framework gives a canvas while no control has the keys: the arrows, alone or with Shift.
    fn left_to_canvas(&self, ctx: &egui::Context) -> Vec<Chord> {
        let arrows = CHORDS.iter().filter(|chord| matches!(chord.key, Key::Left | Key::Right | Key::Up | Key::Down) && NudgeMods::STEPS.contains(chord.mods));
        arrows.filter(|chord| self.key_command(ctx, chord).is_some()).copied().collect()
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

    /// Whether what has the keys of this window is outside the panel in use, so that those that move are not meant for it.
    fn left_behind(&self, ctx: &egui::Context) -> bool {
        let (panel, window) = (self.ui.focused, ctx.viewport_id());
        let mut in_use = self.dock_groups.iter().filter(|(shown, shown_in, _)| (*shown, *shown_in) == (panel, window));
        self.ui.mode == Mode::Edit && !in_use.any(|(.., group)| commands::focus_within(ctx, *group))
    }

    /// The command the keymap gives `chord` in the focused panel, unless it [strays](Self::strays). One that cannot run now is
    /// passed over, as it is for any key press. The framework holds every command back while a window above the panels has the
    /// keys: Space gets past that.
    pub(super) fn key_command(&self, ctx: &egui::Context, chord: &Chord) -> Option<CommandRef> {
        let focused = Active::panel(self.ui.focused.context_name());
        let beside = *chord == SPACE && in_window_above(ctx);
        let runs = |command: &CommandRef| commands::resolve(ctx, command.clone()).enabled || (beside && crate::menus::state_of(self, command.id.as_str()).0);
        let command = match commands::keymap(ctx)?.lookup_where(chord, false, &focused, &[], &runs) {
            Lookup::Run(command) => Some(command),
            Lookup::Cycle(commands) => commands.into_iter().next(),
            _ => None,
        };
        command.filter(|command| !self.strays(ctx, chord, command, &[self.ui.focused]))
    }

    /// The panel that has the keys of the main window. A click on the tab of another one leaves them there.
    pub(super) fn key_panel(&self, ctx: &egui::Context) -> Option<PanelKind> {
        let root = egui::ViewportId::ROOT;
        self.dock_groups.iter().find(|(_, shown_in, group)| *shown_in == root && commands::focus_within(ctx, *group)).map(|(panel, ..)| *panel)
    }

    /// Whether `command` has `chord` in none of `panels` but in another one, while a command that is for the whole app has it
    /// too. The framework passes over that one when it cannot run, and takes what another panel has: without a sequence the
    /// arrows step nothing, and those of History undid the last edit instead. Those never leave History, also where a set of
    /// shortcuts has the steps of the playhead on other keys.
    pub(super) fn strays(&self, ctx: &egui::Context, chord: &Chord, command: &CommandRef, panels: &[PanelKind]) -> bool {
        let Some(keymap) = commands::keymap(ctx) else { return false };
        // Delete and Backspace are one key to the framework.
        let keys = match chord.key {
            Key::Delete | Key::Backspace => vec![Key::Delete, Key::Backspace],
            key => vec![key],
        };
        let pressed: Vec<Chord> = keys.into_iter().map(|key| Chord { key, ..*chord }).collect();
        let same = |held: &Chord| pressed.iter().any(|chord| chord.effective(keymap.platform()) == held.effective(keymap.platform()));
        let places = |command: &CommandRef| -> Vec<Scope> {
            let bindings = keymap.bindings(command).into_iter().filter(|held| held.trigger.press == PressKind::Single && same(&held.trigger.chord));
            let home = keymap.bindable(command).map(|def| def.scope.clone());
            bindings.filter_map(|held| held.scope.or_else(|| home.clone())).collect()
        };
        let name = |panel: &PanelKind| match panel {
            PanelKind::Bin(_) => PanelKind::Project.context_name(),
            panel => panel.context_name(),
        };
        let elsewhere =
            |place: &Scope| filmcraft_engine::shortcuts::PANELS.contains(&place.as_str()) && panels.iter().all(|panel| name(panel) != place.as_str());
        let own = places(command);
        let historys = || own.iter().all(|place| place.as_str() == PanelKind::History.context_name());
        let for_the_app = || pressed.iter().flat_map(|chord| keymap.holders(chord)).any(|holder| places(&holder).iter().any(Scope::is_app));
        !own.is_empty() && own.iter().all(elsewhere) && (historys() || for_the_app())
    }

    /// The list of Project took a key that clears: gives the press to the panel in use when that is another one, and whether it
    /// did. A click on the tab of that panel leaves the keys in the list, and an item went with all its clips.
    pub(crate) fn clears_elsewhere(&mut self, ctx: &egui::Context) -> bool {
        if self.project_in_use() {
            return false;
        }
        let press = keys::pass_events(ctx).iter().find_map(|(place, event)| match event {
            egui::Event::Key { key: egui::Key::Delete, pressed: true, .. } => Some((Key::Delete, Some(*place))),
            egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. } => Some((Key::Backspace, Some(*place))),
            _ => None,
        });
        let (key, place) = press.unwrap_or((Key::Delete, None));
        self.fire_key(ctx, &Chord::new(Mods::NONE, key), place);
        ctx.request_repaint_of(egui::ViewportId::ROOT);
        true
    }

    /// Fires the command of `chord` for the claimed press at `place` among the pass's events.
    fn fire_key(&mut self, ctx: &egui::Context, chord: &Chord, place: Option<usize>) {
        let Some(command) = self.key_command(ctx, chord) else { return };
        let repeats = place.and_then(|place| keys::key_repeat_at(ctx, place)) == Some(true);
        let phase = if repeats { FirePhase::Repeat } else { FirePhase::Press };
        self.fired.push(Fired::new(command, FireSource::Key, phase, ctx.input(|input| input.time)).chord(*chord));
        if ctx.viewport_id() != egui::ViewportId::ROOT {
            // The main window runs it, and nothing else may be waiting to wake that window.
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }
}
