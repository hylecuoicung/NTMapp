//! The picked mask's guides and handles over the canvas while the Local Adjustments window is the top dialog: a
//! canvas control ([`MaskHandles`]) shown among the canvas body's controls, as the Blur Gallery's pins are.
//!
//! The handles are those of the 0.23 panel: a filled handle at a Linear Gradient's start and an open one at its end,
//! with the full-effect and no-effect lines across the picture; a Radial Gradient's centre, and open handles on its
//! axes for the width and the height, with a second outline where the feather begins. Positions are fractions of the
//! area the engine develops (the canvas and the layer's content together), mapped through the canvas's view, so they
//! follow a zoom, a pan and a turned view.
//!
//! Keyboard: Tab reaches each handle; the arrow keys move the focused one a document pixel, ten with Shift. Every
//! value also has its own row in the window.

use craft::behavior::kurbo::Point;
use craft::behavior::{CanvasView, CursorIcon, HitLevel, HitPriority, HitShape, Metrics, PartKey, PartRef, PointerButton, PressPhase, Sense};
use craft::ui::canvas::canvas_space;
use craft::ui::contract::{
    Access, Bind, BindMut, Common, Component, Cx, Edit as _, EditResponse, Focus as _, MeasureCx, Name, PaintUi, PartsCx, Pointer as _, Props as _,
    Remember as _, Role, Show as _,
};
use craft::ui::dialog::StackDialog as _;
use craft::ui::patterns::form_dialogs::HostedParamDialog;
use craft::ui::primitives::{PaintShape, StrokeWidth};
use craft::ui::runtime::env::Label;
use craft::ui::runtime::focus::KeyUse;
use craft::ui::style::{ComponentStyle, StyleColor, StyleCx};
use egui::{Pos2, Rect, Vec2, vec2};
use photocraft_algo::camera_raw::masks::{LocalMask, MaskShape};
use photocraft_doc::{Document, LayerId};
use photocraft_geom::Rect as DRect;

use super::{KEY, masks_now, picked, top_window, write_geometry};
use crate::PhotocraftApp;

/// A handle's radius in screen points; a press a little outside it still grabs it.
pub(crate) const HANDLE_RADIUS: f32 = 6.0;
/// What an arrow key moves the focused handle by, in document pixels; Shift moves it ten times as far.
const NUDGE: f64 = 1.0;
const NUDGE_FAR: f64 = 10.0;
/// Segments of a radial mask's outline.
const RING_SEGMENTS: u32 = 96;

/// The area mask positions are fractions of, in document pixels: the canvas and `layer`'s content together, as the
/// engine develops it (`lens_cmds::raw_masks::surface`).
pub(crate) fn area(doc: &Document, layer: LayerId) -> DRect {
    let canvas = doc.bounds();
    doc.layer(layer).and_then(|l| l.surface()).map_or(canvas, |s| canvas.union(&s.content_bounds()))
}

fn size(area: DRect) -> [f64; 2] {
    [f64::from(area.width()).max(1.0), f64::from(area.height()).max(1.0)]
}

/// The document point of picture fraction `f`.
pub(crate) fn doc_point(area: DRect, f: [f32; 2]) -> Point {
    let s = size(area);
    Point::new(f64::from(area.x0) + f64::from(f[0]) * s[0], f64::from(area.y0) + f64::from(f[1]) * s[1])
}

/// The picture fraction of document point `p`, kept within a picture's size of it, as the masks store.
fn fraction(area: DRect, p: Point) -> [f32; 2] {
    let s = size(area);
    let f = |v: f64, lo: i32, size: f64| {
        let v = ((v - f64::from(lo)) / size) as f32;
        if v.is_finite() { v.clamp(-1.0, 2.0) } else { 0.5 }
    };
    [f(p.x, area.x0, s[0]), f(p.y, area.y0, s[1])]
}

fn turn(m: &LocalMask) -> (f64, f64) {
    f64::from(m.angle.clamp(-360.0, 360.0)).to_radians().sin_cos()
}

/// The document point of a radial mask's ellipse at `(u, v)` in its own axes (1 on the edge).
fn ellipse(area: DRect, m: &LocalMask, u: f64, v: f64) -> Point {
    let c = doc_point(area, m.center);
    let s = size(area);
    let (sin, cos) = turn(m);
    let (x, y) = (u * f64::from(m.radius[0].clamp(0.001, 2.0)) * s[0], v * f64::from(m.radius[1].clamp(0.001, 2.0)) * s[1]);
    Point::new(c.x + x * cos - y * sin, c.y + x * sin + y * cos)
}

/// One handle of a mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Start,
    End,
    Center,
    Width,
    Height,
}

impl Part {
    /// The handles of `shape`, in Tab order.
    pub(crate) fn of(shape: MaskShape) -> &'static [Part] {
        match shape {
            MaskShape::Linear => &[Part::Start, Part::End],
            MaskShape::Radial => &[Part::Center, Part::Width, Part::Height],
        }
    }

    fn key(self) -> PartKey {
        PartKey::new(match self {
            Part::Start => "start",
            Part::End => "end",
            Part::Center => "center",
            Part::Width => "width",
            Part::Height => "height",
        })
    }

    fn of_part(part: PartRef, shape: MaskShape) -> Option<Part> {
        Part::of(shape).iter().copied().find(|p| part.key == p.key())
    }

    fn name(self) -> &'static str {
        match self {
            Part::Start => tl!("Start"),
            Part::End => tl!("End"),
            Part::Center => tl!("Center"),
            Part::Width => tl!("Width"),
            Part::Height => tl!("Height"),
        }
    }

    /// Whether the handle is drawn filled (where the effect is full) rather than open.
    fn filled(self) -> bool {
        matches!(self, Part::Start | Part::Center)
    }
}

/// Where handle `part` of `m` is, in document pixels.
pub(crate) fn handle_doc(area: DRect, m: &LocalMask, part: Part) -> Point {
    match part {
        Part::Start => doc_point(area, m.start),
        Part::End => doc_point(area, m.end),
        Part::Center => doc_point(area, m.center),
        Part::Width => ellipse(area, m, 1.0, 0.0),
        Part::Height => ellipse(area, m, 0.0, 1.0),
    }
}

/// `m` with handle `part` moved to document point `to`.
pub(crate) fn moved(area: DRect, m: &LocalMask, part: Part, to: Point) -> LocalMask {
    let mut m = m.clone();
    match part {
        Part::Start => m.start = fraction(area, to),
        Part::End => m.end = fraction(area, to),
        Part::Center => m.center = fraction(area, to),
        Part::Width | Part::Height => {
            // A size handle slides along its own axis: its distance from the centre along it, over the picture's
            // width (or height).
            let c = doc_point(area, m.center);
            let (sin, cos) = turn(&m);
            let (dx, dy) = (to.x - c.x, to.y - c.y);
            let s = size(area);
            if part == Part::Width {
                m.radius[0] = ((dx * cos + dy * sin) / s[0]).clamp(0.001, 2.0) as f32;
            } else {
                m.radius[1] = ((-dx * sin + dy * cos) / s[1]).clamp(0.001, 2.0) as f32;
            }
        }
    }
    m
}

/// The handles' look: the overlay ink over its halo, as the canvas's other handles.
#[derive(Clone, Debug, PartialEq, ComponentStyle)]
#[non_exhaustive]
pub(crate) struct HandleStyle {
    #[style(metrics)]
    metrics: Metrics,
    ink: StyleColor,
    halo: StyleColor,
    fill: StyleColor,
}

/// The press the handles hold: the handle, the mask at the press and whether a drag began.
#[derive(Clone, Default)]
struct HeldSlot(Option<(Part, LocalMask, bool)>);

/// The picked mask's guides and handles over a canvas. A press on a handle and a drag move it, one gesture; each
/// handle is a Tab stop and the arrow keys move the focused one.
#[derive(craft::ui::contract::Component, craft::ui::contract::Props)]
#[component(canvas_control)]
pub(crate) struct MaskHandles<'a> {
    #[common]
    common: Common,
    mask: Bind<'a, LocalMask>,
    area: DRect,
    name: String,
}

impl<'a> MaskHandles<'a> {
    pub(crate) fn new(label: impl Into<Label>, mask: Bind<'a, LocalMask>, area: DRect, name: String) -> Self {
        MaskHandles { common: Common::new(), mask, area, name }.label(label)
    }

    fn run_pointer(&mut self, cx: &mut Cx<'_, Self>, view: &CanvasView, m: &LocalMask) {
        let mut held = cx.memory::<HeldSlot>().0.take();
        for &part in Part::of(m.shape) {
            let Some(result) = cx.part_if_declared(part.key()) else { continue };
            match result.press.phase {
                PressPhase::Down { start, .. } if start.button == PointerButton::Primary => held = Some((part, m.clone(), false)),
                PressPhase::DragStart { start, pos, .. } | PressPhase::Drag { start, pos, .. } if start.button == PointerButton::Primary => {
                    let Some((grab, base, began)) = held.as_mut().filter(|h| h.0 == part) else { continue };
                    if !*began {
                        cx.begin();
                        *began = true;
                    }
                    cx.propose(moved(self.area, base, *grab, view.to_doc(pos)));
                }
                PressPhase::Release { start, .. } if start.button == PointerButton::Primary => {
                    if held.take().is_some_and(|h| h.2) {
                        cx.commit();
                    }
                }
                PressPhase::Cancel { .. } => held = None,
                _ => {}
            }
        }
        cx.memory::<HeldSlot>().0 = held;
    }

    fn run_keys(&mut self, cx: &mut Cx<'_, Self>, view: &CanvasView, m: &LocalMask) {
        let Some(part) = cx.active_part().and_then(|p| Part::of_part(p, m.shape)) else { return };
        let Some((direction, mods)) = cx.intents().take_nudge() else { return };
        let by = view.unmap_vec(direction);
        let length = by.x.hypot(by.y);
        if length <= 0.0 {
            return;
        }
        let step = if mods.shift { NUDGE_FAR } else { NUDGE };
        let at = handle_doc(self.area, m, part);
        cx.set(moved(self.area, m, part, Point::new(at.x + by.x / length * step, at.y + by.y / length * step)));
    }
}

impl Component for MaskHandles<'_> {
    const ROLE: Role = Role::GROUP;
    const OVERLAYS: bool = false;
    const KEYS: KeyUse = KeyUse::CANVAS;
    type Style = HandleStyle;
    type Output = EditResponse<LocalMask>;

    fn style(cx: &StyleCx<'_>, _: MaskHandlesStyleKey) -> HandleStyle {
        let c = &cx.tokens.color.overlay;
        HandleStyle { metrics: Metrics::new(), ink: cx.color(c.stroke), halo: cx.color(c.halo), fill: cx.color(c.handle_fill) }
    }

    fn measure(&mut self, _: &MeasureCx<'_, Self>) -> Vec2 {
        Vec2::ZERO
    }

    fn bind(&mut self) -> Option<BindMut<'_, LocalMask>> {
        Some(self.mask.reborrow())
    }

    fn parts(&mut self, _rect: Rect, cx: &mut PartsCx<'_, Self>) {
        let (Some(space), Some(m)) = (canvas_space(&cx.env), cx.value().cloned()) else { return };
        for &part in Part::of(m.shape) {
            let at = space.view.to_screen(handle_doc(self.area, &m, part));
            cx.part(part.key(), HitShape::circle(at, HANDLE_RADIUS + 3.0))
                .sense(Sense::DRAG | Sense::CLICK | Sense::TAKE_FOCUS)
                .priority(HitPriority::new(HitLevel::Handle, 0))
                .cursor(CursorIcon::Grab)
                .drag_cursor(CursorIcon::Grabbing)
                .focusable();
        }
    }

    fn update(&mut self, cx: &mut Cx<'_, Self>) {
        let (Some(space), Some(m)) = (canvas_space(&cx.env), cx.value().cloned()) else { return };
        self.run_pointer(cx, &space.view, &m);
        let m = cx.value().cloned().unwrap_or(m);
        self.run_keys(cx, &space.view, &m);
    }

    fn paint(&mut self, ui: &mut PaintUi<'_>, cx: &Cx<'_, Self>) {
        let (Some(space), Some(m)) = (canvas_space(&cx.env), cx.value()) else { return };
        let draw = ui.draw();
        let style = &cx.style;
        let view = &space.view;
        let screen = |p: Point| view.to_screen(p);
        // A guide: the ink over a wider halo, so it shows on light and dark pictures; the no-effect side thinner.
        let line = |points: Vec<Pos2>, faint: bool| {
            draw.stroke(&PaintShape::Path(points.clone()), StrokeWidth::Medium, style.halo);
            draw.stroke(&PaintShape::Path(points), if faint { StrokeWidth::Hairline } else { StrokeWidth::Thin }, style.ink);
        };
        match m.shape {
            MaskShape::Linear => {
                let (s, e) = (screen(doc_point(self.area, m.start)), screen(doc_point(self.area, m.end)));
                let along = e - s;
                if along.length() >= 1.0 {
                    // The full-effect and no-effect lines run across the whole view.
                    let across = vec2(-along.y, along.x).normalized() * (view.rect.width() + view.rect.height());
                    line(vec![s - across, s + across], false);
                    line(vec![e - across, e + across], true);
                }
                line(vec![s, e], false);
            }
            MaskShape::Radial => {
                let ring = |k: f64| -> Vec<Pos2> {
                    (0..=RING_SEGMENTS)
                        .map(|i| {
                            let a = f64::from(i) / f64::from(RING_SEGMENTS) * std::f64::consts::TAU;
                            screen(ellipse(self.area, m, a.cos() * k, a.sin() * k))
                        })
                        .collect()
                };
                line(ring(1.0), false);
                let inner = 1.0 - f64::from(m.feather.clamp(0.0, 100.0)) / 100.0;
                if inner > 0.02 && inner < 0.98 {
                    line(ring(inner), true);
                }
            }
        }
        let focused = cx.focus_visible().then(|| cx.active_part()).flatten().and_then(|p| Part::of_part(p, m.shape));
        for &part in Part::of(m.shape) {
            let at = screen(handle_doc(self.area, m, part));
            let circle = PaintShape::Circle(at, HANDLE_RADIUS);
            draw.stroke(&PaintShape::Circle(at, HANDLE_RADIUS + 1.0), StrokeWidth::Medium, style.halo);
            draw.fill(&circle, if part.filled() { style.ink } else { style.fill });
            draw.stroke(&circle, StrokeWidth::Thin, style.ink);
            if focused == Some(part) {
                // The focus ring: a second circle outside the handle, so focus is not shown by colour alone.
                draw.stroke(&PaintShape::Circle(at, HANDLE_RADIUS + 4.0), StrokeWidth::Medium, style.halo);
                draw.stroke(&PaintShape::Circle(at, HANDLE_RADIUS + 4.0), StrokeWidth::Thin, style.ink);
            }
        }
    }

    /// One node per handle, named "Start handle of Linear Gradient 1".
    fn access(&self, access: &mut Access, cx: &Cx<'_, Self>) {
        let Some(m) = cx.value() else { return };
        for &part in Part::of(m.shape) {
            let node = access.node(part.key(), Role::BUTTON);
            node.name = Name::Text(crate::i18n::fmt(tl!("{part} handle of {mask}"), &[("part", part.name()), ("mask", &self.name)]));
        }
    }

    fn finish(self, cx: Cx<'_, Self>) -> EditResponse<LocalMask> {
        cx.edit_response()
    }
}

/// The handles over the canvas at `at` while the Local Adjustments window is the top dialog. Called among the canvas
/// body's controls; a drag writes the picked mask's place and size rows, so the window, its preview and OK follow.
pub(crate) fn overlay(app: &mut PhotocraftApp, ui: &mut egui::Ui, at: Rect) {
    let Some(id) = top_window(app) else { return };
    let Some(target) = super::target(app) else { return };
    let Some(area) = app.session.active().map(|st| area(&st.doc, target.layer())) else { return };
    let Some(dialog) = app.framework.dialogs.get_by_id::<HostedParamDialog>(id) else { return };
    let Ok(list) = masks_now(dialog.fields()) else { return };
    let Some(index) = picked(dialog.fields(), list.len()) else { return };
    let Some(m) = list.get(index) else { return };
    if !m.enabled {
        return;
    }
    let name = super::names(&list).get(index).cloned().unwrap_or_default();
    let mut edited = m.clone();
    MaskHandles::new(tl!("Mask handles"), Bind::bound(&mut edited), area, name).show_at(ui, at);
    if edited != *m
        && let Some(dialog) = app.framework.dialogs.get_mut_by_id::<HostedParamDialog>(id)
        && dialog.key() == Some(KEY)
    {
        write_geometry(&edited, |k, v| dialog.set_field(k, v));
    }
}
