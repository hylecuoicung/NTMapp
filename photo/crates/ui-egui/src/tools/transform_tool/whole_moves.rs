//! NTMapp: a Free Transform whose box is dragged from its inside goes by whole pixels while Preferences > Tools > Snap
//! Vector Tools and Transforms to Pixel Grid is on. Where a point of the screen is several pixels of the document, the
//! pointer nearly always rests between two of them, and every pixel of a layer let go there was mixed with its
//! neighbours: the picture got softer, and one pixel wider and higher.
//!
//! The way is rounded, never the corners: the box of a scaled smart object, and one that was scaled or turned before it is
//! moved, lies between the pixels where it likes, and keeps its size. Where such a box snaps with a side or its middle to a
//! line, it stays there, wherever the line lies: rounded, it ended beside the line, and what is behind the picture showed
//! through its outermost pixels. A box on whole pixels stays on them, beside a line that lies between two. Shapes and paths
//! alone have the canvas's own rounding (`snap_ui::pixel_grid`).
//!
//! The library's box stays at the pointer for as long as its drag runs, whatever box it is given, and gives the drag up
//! when that is another one than it told last. So it goes on over a session of its own that has that box, the open
//! session gets the box where the layer lands, and what was painted at the pointer is moved there.

use craft::behavior::geometry::SnapLine;
use craft::behavior::geometry::quad::{BoxPart, BoxState};
use craft::behavior::kurbo::Vec2;
use craft::behavior::{Axis, EditEvent, Mixed};
use craft::draw::ui::transform::{TransformBoxWords, TransformEdit, TransformOverlayOutput, TransformSession};
use craft::ui::canvas::canvas_space;
use craft::ui::contract::ghost;
use craft::ui::primitives::PaintSlot;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::measure;

use crate::PhotocraftApp;
use crate::state::{FreeTransform, SessionWarp};

/// What the last digits of a place on the canvas may be off by, in pixels.
const HAIR: f64 = 1e-6;

type Session = TransformSession<SessionWarp>;
type Output = TransformOverlayOutput<SessionWarp>;

/// A running drag from inside the box: whose it is, where the box was, and where the pointer has it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Move {
    of: egui::Id,
    from: BoxState,
    to: BoxState,
    /// Whether the box lies between the pixels and snapped to a line, across x and across y.
    at_line: [bool; 2],
}

impl Move {
    /// How far the box goes: whole pixels, but all the way to a line it snapped to. A half goes up on both sides of zero;
    /// the hair more keeps a box in its place that snapped half a pixel off, whatever the last digits are.
    fn way(&self) -> Vec2 {
        let whole = |v: f64| (v + 0.5 + HAIR).floor();
        // From one whole pixel to another the way is whole but for its last digits, and a layer that is moved by it keeps
        // its pixels.
        let step = |v: f64, at_line: bool| if at_line && (v - v.round()).abs() > HAIR { v } else { whole(v) };
        let way = self.to.pivot - self.from.pivot;
        Vec2::new(step(way.x, self.at_line[0]), step(way.y, self.at_line[1]))
    }

    /// Where the layer lands.
    fn landing(&self) -> BoxState {
        self.from.moved(self.way())
    }
}

/// Whether the box `at` snapped to one of `lines` with a side or its middle, and lay between the pixels `from` where it came,
/// across x and across y.
fn at_line(from: &BoxState, at: &BoxState, lines: &[SnapLine]) -> [bool; 2] {
    let ends = |corners: [f64; 4]| corners.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(*v), high.max(*v)));
    let across = |along: Axis, from: [f64; 4], at: [f64; 4]| {
        let ((first, last), (low, high)) = (ends(from), ends(at));
        let between = [first, last].iter().any(|side| (side - side.round()).abs() > HAIR);
        let on = |line: &SnapLine| [low, (low + high) / 2.0, high].iter().any(|place| (place - line.position).abs() < HAIR);
        between && lines.iter().any(|line| line.along == along && on(line))
    };
    let (x, y) = (|state: &BoxState| state.quad.map(|corner| corner.x), |state: &BoxState| state.quad.map(|corner| corner.y));
    [across(Axis::Y, x(from), x(at)), across(Axis::X, y(from), y(at))]
}

/// Whether the box of `t` moves by whole pixels: over layers, selected pixels, a mask or a channel. Transform Selection,
/// a path and a frame stay at the pointer, and so do shapes where the canvas rounds them.
fn applies(app: &PhotocraftApp, t: &FreeTransform) -> bool {
    app.session.prefs().tools.snap_vector_tools_and_transforms_to_pixel_grid
        && !t.selection
        && t.path.is_none()
        && !crate::frame_tool::frame_transform(t)
        && !crate::canvas::snap_ui::pixel_grid(app)
}

/// Shows the box of `t`, the control `id`, with `show`, over the session `show` is given. `moving` is the move an earlier
/// pass began. What the box reported comes back with every move where the layer lands, and with the move that still runs.
///
/// The box of one session can be on several canvases, and a canvas can run once more to be measured: a move is that of
/// the box it began on, and only a real run of it ends it.
pub(super) fn show(
    app: &PhotocraftApp,
    t: &FreeTransform,
    moving: Option<Move>,
    id: egui::Id,
    ui: &mut egui::Ui,
    show: impl FnOnce(&mut egui::Ui, &Session) -> Output,
) -> (Output, Option<Move>) {
    let other = moving.filter(|run| run.of != id);
    // A box that was put somewhere else meanwhile ends the drag, as it does without the rounding.
    let mut running = moving.filter(|run| run.of == id && run.landing() == *t.session.state());
    let at_pointer = running.map(|run| with_box(&t.session, run.to));
    let session = at_pointer.as_ref().unwrap_or(&t.session);
    if measure::active(ui.ctx()) {
        return (show(ui, session), moving);
    }
    if running.is_none() && !applies(app, t) {
        return (show(ui, session), other);
    }
    let (painted, numbers) = (PaintSlot::reserve(ui.painter()), PaintSlot::reserve(&ghost::painter(ui.ctx())));
    let mut shown = show(ui, session);
    for edit in &mut shown.edits {
        let TransformEdit::Box(event) = edit else { continue };
        match event {
            EditEvent::Begin { before: Mixed::Same(from), .. } if shown.held == Some(BoxPart::Inside) => {
                running = Some(Move { of: id, from: *from, to: *from, at_line: [false; 2] });
            }
            EditEvent::Update { value: to, .. } => {
                if let Some(run) = &mut running {
                    (run.to, run.at_line) = (*to, at_line(&run.from, to, &shown.snapped));
                    *to = run.landing();
                }
            }
            // The last step once more: the release pass has no lines.
            EditEvent::Commit { after: to, .. } => {
                if let Some(run) = &mut running {
                    run.to = *to;
                    *to = run.landing();
                }
            }
            _ => running = None,
        }
    }
    if let Some(run) = running.filter(|run| run.landing() != run.to) {
        paint_at_landing(ui, run, painted, numbers);
    }
    // Let go, the drag is over; this last pass still painted the box at the pointer.
    let held = shown.held.is_some();
    (shown, running.filter(|_| held).or(other))
}

/// `session` with its box at `to`, for the box's control alone.
fn with_box(session: &Session, to: BoxState) -> Session {
    let mut own = session.clone();
    own.apply(TransformEdit::Box(EditEvent::set(Mixed::Same(*session.state()), to, "".into(), None)), 0.0);
    own
}

/// Moves the box this pass painted from the pointer to where the layer lands, and writes the way to there beside the
/// pointer, where the box wrote its own.
fn paint_at_landing(ui: &egui::Ui, run: Move, painted: PaintSlot, numbers: PaintSlot) {
    let (ctx, env) = (ui.ctx(), Env::of(ui));
    let env = env.view();
    let Some(space) = canvas_space(&env) else { return };
    let off = space.view.map_vec(run.landing().pivot - run.to.pivot);
    let mut shapes = painted.take_after(ctx);
    for shape in &mut shapes {
        shape.translate(off);
    }
    painted.extend(ctx, shapes);
    // The release pass has no numbers, nor has any with Show Transformation Values off.
    if numbers.take_after(ctx).is_empty() {
        return;
    }
    let Some(pointer) = ctx.input(|i| i.pointer.latest_pos()) else { return };
    let (words, units, rulers, way) = (env.words::<TransformBoxWords>(), env.units(), space.rulers(), run.way());
    let along = |axis: Axis, way: f64| rulers.across(axis).0.format_value(&units, way, 0.0);
    let rows = [(words.readout_dx.clone(), along(Axis::Y, way.x)), (words.readout_dy.clone(), along(Axis::X, way.y))];
    ghost::readout(ctx, &env, pointer, &rows);
}
