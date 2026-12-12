//! The picked mask's guides and handles over the canvas while the Local Adjustments window is the top dialog.
//!
//! The handles are those of the 0.23 panel: a filled handle at a Linear Gradient's start and an open one at its end,
//! with the full-effect and no-effect lines across the picture; a Radial Gradient's centre, and open handles on its
//! axes for the width and the height, with a second outline where the feather begins. Positions are fractions of the
//! area the engine develops (the canvas and the layer's content together), mapped through the canvas's view, so they
//! follow a zoom, a pan and a turned view.
//!
//! Keyboard: Tab reaches each handle; the arrow keys move the focused one by a screen point, ten with Shift.
//! Every value also has its own row in the window.

use craft::behavior::CanvasView;
use craft::behavior::kurbo::Point;
use egui::{Color32, Key, Modifiers, Pos2, Rect, Sense, Shape, Stroke, Vec2, vec2};
use photocraft_algo::camera_raw::masks::{LocalMask, MaskShape};
use photocraft_doc::{Document, LayerId};
use photocraft_geom::Rect as DRect;

use super::{KEY, masks_now, picked, top_window, write_geometry};
use crate::PhotocraftApp;
use crate::theme::Tokens;
use craft::ui::dialog::StackDialog as _;
use craft::ui::patterns::form_dialogs::HostedParamDialog;

/// How far (points) from a handle's centre a press grabs it.
pub(crate) const HANDLE_RADIUS: f32 = 7.0;

/// The area mask positions are fractions of, in document pixels: the canvas and `layer`'s content together, as the
/// engine develops it (`lens_cmds::raw_masks::surface`).
pub(crate) fn area(doc: &Document, layer: LayerId) -> DRect {
    let canvas = doc.bounds();
    doc.layer(layer).and_then(|l| l.surface()).map_or(canvas, |s| canvas.union(&s.content_bounds()))
}

/// Maps picture fractions to the screen and back through the canvas's view.
#[derive(Clone, Copy)]
pub(crate) struct Mapping {
    pub view: CanvasView,
    pub area: DRect,
}

impl Mapping {
    fn size(&self) -> [f64; 2] {
        [f64::from(self.area.width()).max(1.0), f64::from(self.area.height()).max(1.0)]
    }

    /// The document point of fraction `f`.
    fn doc(&self, f: [f32; 2]) -> [f64; 2] {
        let s = self.size();
        [f64::from(self.area.x0) + f64::from(f[0]) * s[0], f64::from(self.area.y0) + f64::from(f[1]) * s[1]]
    }

    pub(crate) fn to_screen(&self, f: [f32; 2]) -> Pos2 {
        let d = self.doc(f);
        self.view.to_screen(Point::new(d[0], d[1]))
    }

    /// The document point under screen point `p`.
    fn doc_of(&self, p: Pos2) -> [f64; 2] {
        let d = self.view.to_doc(p);
        [d.x, d.y]
    }

    /// The fraction under screen point `p`, kept where a mask may sit (a picture's size outside it).
    pub(crate) fn to_fraction(&self, p: Pos2) -> [f32; 2] {
        let d = self.doc_of(p);
        let s = self.size();
        let f = |v: f64, lo: i32, size: f64| {
            let v = ((v - f64::from(lo)) / size) as f32;
            if v.is_finite() { v.clamp(-1.0, 2.0) } else { 0.5 }
        };
        [f(d[0], self.area.x0, s[0]), f(d[1], self.area.y0, s[1])]
    }

    /// The document point of a radial mask's ellipse at `(u, v)` in its own axes (1 on the edge).
    fn ellipse_doc(&self, m: &LocalMask, u: f32, v: f32) -> [f64; 2] {
        let c = self.doc(m.center);
        let s = self.size();
        let (sin, cos) = f64::from(m.angle.clamp(-360.0, 360.0)).to_radians().sin_cos();
        let (ax, ay) = (f64::from(m.radius[0].clamp(0.001, 2.0)) * s[0], f64::from(m.radius[1].clamp(0.001, 2.0)) * s[1]);
        let (x, y) = (f64::from(u) * ax, f64::from(v) * ay);
        [c[0] + x * cos - y * sin, c[1] + x * sin + y * cos]
    }

    fn ellipse(&self, m: &LocalMask, u: f32, v: f32) -> Pos2 {
        let d = self.ellipse_doc(m, u, v);
        self.view.to_screen(Point::new(d[0], d[1]))
    }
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
    fn name(self) -> &'static str {
        match self {
            Part::Start => tl!("Start"),
            Part::End => tl!("End"),
            Part::Center => tl!("Center"),
            Part::Width => tl!("Width"),
            Part::Height => tl!("Height"),
        }
    }

    /// The handles of `shape`, in Tab order.
    pub(crate) fn of(shape: MaskShape) -> &'static [Part] {
        match shape {
            MaskShape::Linear => &[Part::Start, Part::End],
            MaskShape::Radial => &[Part::Center, Part::Width, Part::Height],
        }
    }
}

/// The egui id of handle `part` of mask `index`.
pub(crate) fn handle_id(index: usize, part: Part) -> egui::Id {
    egui::Id::unique(("local-adjustments-handle", index, part as u8))
}

/// Where handle `part` of `m` is on the screen.
pub(crate) fn handle_at(map: &Mapping, m: &LocalMask, part: Part) -> Pos2 {
    match part {
        Part::Start => map.to_screen(m.start),
        Part::End => map.to_screen(m.end),
        Part::Center => map.to_screen(m.center),
        Part::Width => map.ellipse(m, 1.0, 0.0),
        Part::Height => map.ellipse(m, 0.0, 1.0),
    }
}

/// `m` with handle `part` moved to screen point `to`.
pub(crate) fn moved(map: &Mapping, m: &LocalMask, part: Part, to: Pos2) -> LocalMask {
    let mut m = m.clone();
    match part {
        Part::Start => m.start = map.to_fraction(to),
        Part::End => m.end = map.to_fraction(to),
        Part::Center => m.center = map.to_fraction(to),
        Part::Width | Part::Height => {
            // The size handles drag along their own axis: the distance from the centre along it, in document pixels,
            // over the picture's width (or height).
            let c = map.doc(m.center);
            let p = map.doc_of(to);
            let (sin, cos) = f64::from(m.angle.clamp(-360.0, 360.0)).to_radians().sin_cos();
            let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
            let s = map.size();
            if part == Part::Width {
                m.radius[0] = ((dx * cos + dy * sin) / s[0]).clamp(0.001, 2.0) as f32;
            } else {
                m.radius[1] = ((-dx * sin + dy * cos) / s[1]).clamp(0.001, 2.0) as f32;
            }
        }
    }
    m
}

/// A handle at `at`; returns where it was dragged or nudged to.
fn handle(ui: &mut egui::Ui, id: egui::Id, at: Pos2, filled: bool, label: String, t: &Tokens) -> Option<Pos2> {
    let hit = Rect::from_center_size(at, Vec2::splat(HANDLE_RADIUS * 2.0 + 4.0));
    let response = ui.interact(hit, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Grab);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    let painter = ui.painter();
    painter.circle_stroke(at, HANDLE_RADIUS + 1.0, Stroke::new(2.0, t.shadow));
    if filled {
        painter.circle_filled(at, HANDLE_RADIUS, t.accent);
    } else {
        painter.circle_stroke(at, HANDLE_RADIUS, Stroke::new(2.0, t.accent));
    }
    if response.has_focus() {
        painter.circle_stroke(at, HANDLE_RADIUS + 4.0, Stroke::new(2.0, t.accent_border));
        let step = if ui.input(|i| i.modifiers.shift) { 10.0 } else { 1.0 };
        let mut nudge = Vec2::ZERO;
        for (key, by) in [(Key::ArrowLeft, vec2(-step, 0.0)), (Key::ArrowRight, vec2(step, 0.0)), (Key::ArrowUp, vec2(0.0, -step)), (Key::ArrowDown, vec2(0.0, step))] {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key) || i.consume_key(Modifiers::SHIFT, key)) {
                nudge += by;
            }
        }
        if nudge != Vec2::ZERO {
            return Some(at + nudge);
        }
    }
    if response.dragged() { response.interact_pointer_pos() } else { None }
}

/// A line drawn light over dark, so it reads on any picture.
fn guide(ui: &egui::Ui, points: Vec<Pos2>, color: Color32, closed: bool, t: &Tokens) {
    let painter = ui.painter();
    let (shadow, line) = (Stroke::new(3.0, t.shadow), Stroke::new(1.5, color));
    if closed {
        painter.add(Shape::closed_line(points.clone(), shadow));
        painter.add(Shape::closed_line(points, line));
    } else {
        painter.add(Shape::line(points.clone(), shadow));
        painter.add(Shape::line(points, line));
    }
}

/// Draws the guides of `m` and its handles; returns `m` changed by a drag or a nudge, if any.
pub(crate) fn show_mask(ui: &mut egui::Ui, map: &Mapping, index: usize, name: &str, m: &LocalMask, t: &Tokens) -> Option<LocalMask> {
    let color = t.accent;
    match m.shape {
        MaskShape::Linear => {
            let (s, e) = (map.to_screen(m.start), map.to_screen(m.end));
            let along = e - s;
            if along.length() >= 1.0 {
                // The full-effect and no-effect lines run across the whole view.
                let reach = map.view.rect.width() + map.view.rect.height();
                let across = vec2(-along.y, along.x).normalized() * reach;
                guide(ui, vec![s - across, s + across], color, false, t);
                guide(ui, vec![e - across, e + across], color.gamma_multiply(0.55), false, t);
            }
            guide(ui, vec![s, e], color, false, t);
        }
        MaskShape::Radial => {
            let ring = |k: f32| -> Vec<Pos2> {
                (0..96)
                    .map(|i| {
                        let a = i as f32 / 96.0 * std::f32::consts::TAU;
                        map.ellipse(m, a.cos() * k, a.sin() * k)
                    })
                    .collect()
            };
            guide(ui, ring(1.0), color, true, t);
            let inner = 1.0 - m.feather.clamp(0.0, 100.0) / 100.0;
            if inner > 0.02 && inner < 0.98 {
                guide(ui, ring(inner), color.gamma_multiply(0.5), true, t);
            }
        }
    }
    let mut changed = None;
    for &part in Part::of(m.shape) {
        let filled = matches!(part, Part::Start | Part::Center);
        let label = crate::i18n::fmt(tl!("{part} handle of {mask}"), &[("part", part.name()), ("mask", name)]);
        if let Some(to) = handle(ui, handle_id(index, part), handle_at(map, m, part), filled, label, t) {
            changed = Some(moved(map, changed.as_ref().unwrap_or(m), part, to));
        }
    }
    changed
}

/// The handles over the canvas `view` while the Local Adjustments window is the top dialog. Called among the canvas's
/// controls; a drag writes the picked mask's place and size rows, so the window, its preview and OK follow.
pub(crate) fn overlay(app: &mut PhotocraftApp, ui: &mut egui::Ui, view: &CanvasView) {
    let Some(id) = top_window(app) else { return };
    let Some(target) = super::target(app) else { return };
    let Some(area) = app.session.active().map(|st| area(&st.doc, target.layer())) else { return };
    let Some(dialog) = app.framework.dialogs.get_by_id::<HostedParamDialog>(id) else { return };
    let Ok(list) = masks_now(dialog.fields()) else { return };
    let Some(index) = picked(dialog.fields(), list.len()) else { return };
    let Some(m) = list.get(index) else { return };
    if !m.enabled || view.rect.width() < 8.0 || view.rect.height() < 8.0 {
        return;
    }
    let name = super::names(&list).get(index).cloned().unwrap_or_default();
    let map = Mapping { view: *view, area };
    let t = Tokens::get(ui.ctx());
    let Some(changed) = show_mask(ui, &map, index, &name, m, &t) else { return };
    if let Some(dialog) = app.framework.dialogs.get_mut_by_id::<HostedParamDialog>(id)
        && dialog.key() == Some(KEY)
    {
        write_geometry(&changed, |k, v| dialog.set_field(k, v));
    }
}
