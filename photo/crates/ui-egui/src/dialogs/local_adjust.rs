//! NTMapp: Filter ▸ Local Adjustments…: the Linear and Radial Gradient masks of Camera Raw, edited in a window of
//! their own, with their handles on the picture and the result previewed on the canvas.
//!
//! Since PhotoCraft 0.24 the RAW Develop dialog comes from craft-libs and has no place for masks, so this window is
//! the fork's, outside it and modelled on the Blur Gallery's (`blur_pins`). The masks keep the stored form the engine
//! reads: a list under `masks` beside the settings in `filter.cameraRaw`'s parameters
//! ([`photocraft_algo::camera_raw::masks`], `photocraft_engine::lens_cmds::raw_masks`), so a picture saved with the
//! 0.23 panel opens here with the same masks and renders as before.
//!
//! What OK changes ([`Target`]):
//!
//! * a **Camera Raw Smart Filter** (the active Smart Object's, or the row picked in the Layers panel): its `masks`
//!   are replaced with `layer.smartFilter.setParams`, one undoable step that leaves its other settings alone;
//! * any other layer `filter.cameraRaw` can run on: `filter.cameraRaw` with these masks and default settings, which
//!   changes nothing outside the masks. On a pixel layer that applies them; on a Smart Object without a Camera Raw
//!   filter it adds one, which this window edits from then on.
//!
//! The dialog's fields hold the whole state, so its own Cmd+Z steps through it: the list under [`MASKS`], the picked
//! mask's id under [`MASK`], and the picked mask's values in rows of their own (see [`masks_now`]). The canvas handles
//! are in [`overlay`].

use craft::ui::contract::Bind;
use craft::ui::dialog::{DialogId, StackDialog as _};
use craft::ui::patterns::form_dialogs::{DialogFields, FieldValue, HostedParamDialog, Param, ParamDialog, ParamKind, ParamResult};
use craft::ui::runtime::env::Label;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::value_drag::SliderScale;
use photocraft_algo::camera_raw::masks::{self, LocalMask, MAX_MASKS, MaskShape};
use photocraft_doc::{DocId, LayerContent, LayerId};
use serde_json::{Value, json};

use crate::PhotocraftApp;
use crate::dialogs::camera_raw_ui::kept;
use crate::dialogs::params::ParamFamily;

pub mod overlay;
#[cfg(test)]
mod tests;

/// The menu command (Filter ▸ Local Adjustments…), a command of the app's shell.
pub const COMMAND: &str = "filter.localAdjustments";
/// The window's key. Not a `filter.*` key: the generic filter family and the preview pane leave it alone, and the
/// canvas under it takes the handles, as under the Blur Gallery.
pub const KEY: &str = "localAdjustments";
/// The Camera Raw filter command whose masks this window edits.
const RAW: &str = "filter.cameraRaw";
/// The parameter of `filter.cameraRaw` the masks are stored under.
const STORED: &str = "masks";

/// The list of masks, as stored (a JSON array).
pub(crate) const MASKS: &str = "masks";
/// The picked mask: its index, as the id of the Mask choice.
pub(crate) const MASK: &str = "mask";
/// The mask whose values the rows hold now; -1 for none (the next pass loads the picked one).
const EDITING: &str = "editing";
/// The line that says what OK changes.
const STATUS: &str = "status";
/// The line shown while there is no mask.
const EMPTY: &str = "empty";

pub(crate) const ON: &str = "maskOn";
pub(crate) const AMOUNT: &str = "amount";
pub(crate) const INVERT: &str = "invert";
pub(crate) const START_X: &str = "startX";
pub(crate) const START_Y: &str = "startY";
pub(crate) const END_X: &str = "endX";
pub(crate) const END_Y: &str = "endY";
pub(crate) const CENTER_X: &str = "centerX";
pub(crate) const CENTER_Y: &str = "centerY";
pub(crate) const WIDTH: &str = "width";
pub(crate) const HEIGHT: &str = "height";
pub(crate) const ANGLE: &str = "angle";
pub(crate) const FEATHER: &str = "feather";

/// The footer buttons.
pub(crate) const ADD_LINEAR: &str = "addLinear";
pub(crate) const ADD_RADIAL: &str = "addRadial";
pub(crate) const DELETE: &str = "delete";

/// A mask's sliders: the field key (the stored name), the label, and the range.
const ADJUSTMENTS: [(&str, &str, f64, f64); 13] = [
    ("exposure", "Exposure", -5.0, 5.0),
    ("contrast", "Contrast", -100.0, 100.0),
    ("highlights", "Highlights", -100.0, 100.0),
    ("shadows", "Shadows", -100.0, 100.0),
    ("whites", "Whites", -100.0, 100.0),
    ("blacks", "Blacks", -100.0, 100.0),
    ("temperature", "Temperature", -100.0, 100.0),
    ("tint", "Tint", -100.0, 100.0),
    ("vibrance", "Vibrance", -100.0, 100.0),
    ("saturation", "Saturation", -100.0, 100.0),
    ("texture", "Texture", -100.0, 100.0),
    ("clarity", "Clarity", -100.0, 100.0),
    ("dehaze", "Dehaze", -100.0, 100.0),
];

/// What OK changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    /// The Camera Raw Smart Filter `index` of Smart Object `layer`; `snapshot` is the Smart Filter target
    /// (`smart_filter_dialog::target`) that says it has not changed since the window opened.
    Smart { layer: LayerId, index: usize, snapshot: Value },
    /// A layer the masks are applied to with `filter.cameraRaw`.
    Layer(LayerId),
}

impl Target {
    fn captured(&self, doc: DocId) -> Value {
        match self {
            Target::Smart { layer, index, snapshot } => json!({"doc": doc.0, "layer": layer.0, "index": index, "smart": snapshot}),
            Target::Layer(layer) => json!({"doc": doc.0, "layer": layer.0}),
        }
    }

    fn of(captured: &Value) -> Option<Target> {
        let layer = LayerId(captured.get("layer")?.as_u64()?);
        match captured.get("smart") {
            Some(snapshot) => {
                let index = usize::try_from(captured.get("index")?.as_u64()?).ok()?;
                Some(Target::Smart { layer, index, snapshot: snapshot.clone() })
            }
            None => Some(Target::Layer(layer)),
        }
    }

    pub(crate) fn layer(&self) -> LayerId {
        match self {
            Target::Smart { layer, .. } | Target::Layer(layer) => *layer,
        }
    }

    /// The Smart Filter it edits.
    fn filter(&self) -> Option<usize> {
        match self {
            Target::Smart { index, .. } => Some(*index),
            Target::Layer(_) => None,
        }
    }
}

/// The window's target, from what it was opened with.
pub(crate) fn target(app: &PhotocraftApp) -> Option<Target> {
    Target::of(&crate::dialogs::params::captured(app, KEY))
}

/// A number made safe for its range: what is not a number takes `default`.
fn bounded(v: f32, lo: f32, hi: f32, default: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { default }
}

/// `mask` within the ranges new settings must keep (a stored list is read leniently, so an old or hand-made file may
/// hold anything): what OK writes always passes the engine's check. The angle is brought into −180…180, the same turn.
pub(crate) fn tidy(mut m: LocalMask) -> LocalMask {
    let d = LocalMask::new(m.shape);
    let place = |p: [f32; 2], d: [f32; 2]| [bounded(p[0], -1.0, 2.0, d[0]), bounded(p[1], -1.0, 2.0, d[1])];
    m.start = place(m.start, d.start);
    m.end = place(m.end, d.end);
    m.center = place(m.center, d.center);
    m.radius = [bounded(m.radius[0], 0.001, 2.0, d.radius[0]), bounded(m.radius[1], 0.001, 2.0, d.radius[1])];
    let angle = bounded(m.angle, -360.0, 360.0, 0.0);
    m.angle = (angle + 180.0).rem_euclid(360.0) - 180.0;
    m.feather = bounded(m.feather, 0.0, 100.0, d.feather);
    m.amount = bounded(m.amount, 0.0, 100.0, d.amount);
    let a = &mut m.adjust;
    a.exposure = bounded(a.exposure, -5.0, 5.0, 0.0);
    for v in [
        &mut a.temperature,
        &mut a.tint,
        &mut a.contrast,
        &mut a.highlights,
        &mut a.shadows,
        &mut a.whites,
        &mut a.blacks,
        &mut a.texture,
        &mut a.clarity,
        &mut a.dehaze,
        &mut a.vibrance,
        &mut a.saturation,
    ] {
        *v = bounded(*v, -100.0, 100.0, 0.0);
    }
    m
}

/// The masks stored in Camera Raw parameters `params`, read as the engine renders them (cut to [`MAX_MASKS`], each
/// tidied). `Err` when they cannot be read at all.
pub(crate) fn stored(params: &Value) -> Result<Vec<LocalMask>, String> {
    let list = photocraft_engine::lens_cmds::raw_masks::stored(RAW, params).map_err(|e| e.to_string())?;
    Ok(list.into_iter().map(tidy).collect())
}

/// The list under [`MASKS`] as the fields hold it (a JSON array, or the list an untagged read makes of one).
fn listed(fields: &DialogFields) -> Result<Vec<LocalMask>, String> {
    let Some(value) = fields.get(MASKS) else { return Ok(Vec::new()) };
    let value = serde_json::to_value(value).map_err(|e| e.to_string())?;
    if value.as_array().is_some_and(|list| list.len() > MAX_MASKS) {
        return Err(crate::i18n::fmt(tl!("At most {count} masks"), &[("count", &MAX_MASKS.to_string())]));
    }
    serde_json::from_value(value).map_err(|e| crate::i18n::fmt(tl!("The masks cannot be read: {why}"), &[("why", &e.to_string())]))
}

fn index_of(fields: &DialogFields, key: &str) -> Option<usize> {
    match fields.get(key)? {
        FieldValue::Text(t) => t.parse().ok(),
        _ => fields.int(key).and_then(|i| usize::try_from(i).ok()),
    }
}

/// The mask the rows show: the picked one, else the first; `None` without masks.
pub(crate) fn picked(fields: &DialogFields, len: usize) -> Option<usize> {
    (len > 0).then(|| index_of(fields, MASK).filter(|i| *i < len).unwrap_or(0))
}

fn editing(fields: &DialogFields) -> Option<usize> {
    fields.int(EDITING).and_then(|i| usize::try_from(i).ok())
}

fn num(fields: &DialogFields, key: &str, default: f32) -> f32 {
    fields.number(key).map_or(default, |v| v as f32)
}

/// The values of the rows read into `m`: positions are shown in percent of the picture, the radial size as a width
/// and a height (twice the stored half-axes).
fn read_rows(fields: &DialogFields, m: &mut LocalMask) {
    m.enabled = fields.bool(ON).unwrap_or(m.enabled);
    m.amount = num(fields, AMOUNT, m.amount);
    m.invert = fields.bool(INVERT).unwrap_or(m.invert);
    match m.shape {
        MaskShape::Linear => {
            m.start = [num(fields, START_X, m.start[0] * 100.0) / 100.0, num(fields, START_Y, m.start[1] * 100.0) / 100.0];
            m.end = [num(fields, END_X, m.end[0] * 100.0) / 100.0, num(fields, END_Y, m.end[1] * 100.0) / 100.0];
        }
        MaskShape::Radial => {
            m.center = [num(fields, CENTER_X, m.center[0] * 100.0) / 100.0, num(fields, CENTER_Y, m.center[1] * 100.0) / 100.0];
            m.radius = [num(fields, WIDTH, m.radius[0] * 200.0) / 200.0, num(fields, HEIGHT, m.radius[1] * 200.0) / 200.0];
            m.angle = num(fields, ANGLE, m.angle);
            m.feather = num(fields, FEATHER, m.feather);
        }
    }
    let mut adjust = serde_json::to_value(&m.adjust).unwrap_or(Value::Null);
    for (key, ..) in ADJUSTMENTS {
        if let (Some(v), Some(slot)) = (fields.number(key), adjust.get_mut(key)) {
            *slot = json!(v);
        }
    }
    if let Ok(read) = serde_json::from_value(adjust) {
        m.adjust = read;
    }
}

/// Gives `set` the row values of `m` ([`read_rows`] in reverse).
pub(crate) fn write_rows(m: &LocalMask, mut set: impl FnMut(&'static str, FieldValue)) {
    let n = |v: f32| FieldValue::Number(f64::from(v));
    set(ON, FieldValue::Bool(m.enabled));
    set(AMOUNT, n(m.amount));
    set(INVERT, FieldValue::Bool(m.invert));
    write_geometry(m, &mut set);
    let adjust = serde_json::to_value(&m.adjust).unwrap_or(Value::Null);
    for (key, ..) in ADJUSTMENTS {
        set(key, FieldValue::Number(adjust.get(key).and_then(Value::as_f64).unwrap_or(0.0)));
    }
}

/// Gives `set` the place and size rows of `m`: what a handle on the canvas changes.
pub(crate) fn write_geometry(m: &LocalMask, mut set: impl FnMut(&'static str, FieldValue)) {
    let n = |v: f32| FieldValue::Number(f64::from(v));
    match m.shape {
        MaskShape::Linear => {
            set(START_X, n(m.start[0] * 100.0));
            set(START_Y, n(m.start[1] * 100.0));
            set(END_X, n(m.end[0] * 100.0));
            set(END_Y, n(m.end[1] * 100.0));
        }
        MaskShape::Radial => {
            set(CENTER_X, n(m.center[0] * 100.0));
            set(CENTER_Y, n(m.center[1] * 100.0));
            set(WIDTH, n(m.radius[0] * 200.0));
            set(HEIGHT, n(m.radius[1] * 200.0));
            set(ANGLE, n(m.angle));
            set(FEATHER, n(m.feather));
        }
    }
}

/// The masks as the window shows them now: the list, with the mask the rows hold read from the rows. `Err` when the
/// list cannot be read (a value an automation client put there).
pub(crate) fn masks_now(fields: &DialogFields) -> Result<Vec<LocalMask>, String> {
    let mut list = listed(fields)?;
    if let Some(m) = editing(fields).and_then(|i| list.get_mut(i)) {
        read_rows(fields, m);
    }
    Ok(list)
}

/// Stores `list` with `pick` picked; the next pass loads the picked mask's values into the rows.
pub(crate) fn store(list: &[LocalMask], pick: Option<usize>, mut set: impl FnMut(&'static str, FieldValue)) {
    set(MASKS, FieldValue::Json(serde_json::to_value(list).unwrap_or_else(|_| json!([]))));
    set(MASK, FieldValue::Text(pick.unwrap_or(0).to_string()));
    set(EDITING, FieldValue::Int(-1));
}

/// Each pass: when another mask was picked (or the list changed), the rows' mask goes back into the list and the
/// picked one's values into the rows.
fn sync(fields: &mut DialogFields) {
    let Ok(list) = masks_now(fields) else { return };
    let pick = picked(fields, list.len());
    if editing(fields) == pick {
        return;
    }
    fields.set(MASKS, FieldValue::Json(serde_json::to_value(&list).unwrap_or_else(|_| json!([]))));
    if let Some(i) = pick
        && let Some(m) = list.get(i)
    {
        write_rows(m, |k, v| fields.set(k, v));
        fields.set(MASK, FieldValue::Text(i.to_string()));
    }
    fields.set(EDITING, FieldValue::Int(pick.map_or(-1, |i| i as i64)));
}

fn shape_name(shape: MaskShape) -> &'static str {
    match shape {
        MaskShape::Linear => tl!("Linear Gradient"),
        MaskShape::Radial => tl!("Radial Gradient"),
    }
}

/// The list's names: "Linear Gradient 1", "Radial Gradient 1", "Linear Gradient 2", …
pub(crate) fn names(list: &[LocalMask]) -> Vec<String> {
    let (mut linear, mut radial) = (0, 0);
    list.iter()
        .map(|m| {
            let n = match m.shape {
                MaskShape::Linear => &mut linear,
                MaskShape::Radial => &mut radial,
            };
            *n += 1;
            let template = match m.shape {
                MaskShape::Linear => tl!("Linear Gradient {number}"),
                MaskShape::Radial => tl!("Radial Gradient {number}"),
            };
            crate::i18n::fmt(template, &[("number", &n.to_string())])
        })
        .collect()
}

fn position(key: &'static str, label: &'static str) -> Param {
    Param::new(key, Label::from(label), ParamKind::number(Some(-100.0), Some(200.0), 50.0, 1.0, 1))
}

/// The rows for `list` with `pick` picked, under the line `status`.
fn rows(list: &[LocalMask], pick: Option<usize>, status: &str) -> Vec<Param> {
    let mut rows = vec![Param::content_line(STATUS, Label::from(status.to_owned()))];
    let Some(m) = pick.and_then(|i| list.get(i)) else {
        rows.push(Param::content_line(EMPTY, Label::from(tl!("Add a Linear Gradient or a Radial Gradient, then drag its handles on the picture."))));
        return rows;
    };
    let options = names(list).into_iter().enumerate().map(|(i, name)| (i.to_string(), Label::from(name))).collect();
    rows.push(Param::new(MASK, Label::from(tl!("Mask")), ParamKind::choice(options, Some("0".into()))));
    rows.push(Param::new(ON, Label::from(tl!("On")), ParamKind::bool(true)));
    rows.push(Param::new(AMOUNT, Label::from(tl!("Amount")), ParamKind::range(0.0, 100.0, 100.0, SliderScale::Linear)).decimals(0));
    rows.push(Param::new(INVERT, Label::from(tl!("Invert")), ParamKind::bool(false)));
    rows.push(Param::section(Label::from(shape_name(m.shape))));
    match m.shape {
        MaskShape::Linear => {
            rows.push(position(START_X, tl!("Start X (%)")));
            rows.push(position(START_Y, tl!("Start Y (%)")));
            rows.push(position(END_X, tl!("End X (%)")));
            rows.push(position(END_Y, tl!("End Y (%)")));
        }
        MaskShape::Radial => {
            rows.push(position(CENTER_X, tl!("Center X (%)")));
            rows.push(position(CENTER_Y, tl!("Center Y (%)")));
            rows.push(Param::new(WIDTH, Label::from(tl!("Width (%)")), ParamKind::number(Some(0.2), Some(400.0), 60.0, 1.0, 1)));
            rows.push(Param::new(HEIGHT, Label::from(tl!("Height (%)")), ParamKind::number(Some(0.2), Some(400.0), 60.0, 1.0, 1)));
            rows.push(Param::new(ANGLE, Label::from(tl!("Angle")), ParamKind::range(-180.0, 180.0, 0.0, SliderScale::Linear)).decimals(0));
            rows.push(Param::new(FEATHER, Label::from(tl!("Feather")), ParamKind::range(0.0, 100.0, 50.0, SliderScale::Linear)).decimals(0));
        }
    }
    rows.push(Param::section(Label::from(tl!("Adjustments"))));
    for (key, label, lo, hi) in ADJUSTMENTS {
        let decimals = if key == "exposure" { 2 } else { 0 };
        rows.push(Param::new(key, Label::from(tl!(label)), ParamKind::range(lo, hi, 0.0, SliderScale::Linear)).decimals(decimals));
    }
    rows
}

/// The window over `fields`, saying `status` on top.
fn form<'a>(fields: &'a mut DialogFields, status: &str) -> ParamDialog<'a> {
    sync(fields);
    let list = masks_now(fields).unwrap_or_default();
    let pick = picked(fields, list.len());
    let room = list.len() < MAX_MASKS;
    let mut buttons = Vec::new();
    if room {
        buttons.push((ADD_LINEAR.to_owned(), FooterButton::new(tl!("Add Linear Gradient"), DialogRole::Other).stays_open(true)));
        buttons.push((ADD_RADIAL.to_owned(), FooterButton::new(tl!("Add Radial Gradient"), DialogRole::Other).stays_open(true)));
    }
    if pick.is_some() {
        buttons.push((DELETE.to_owned(), FooterButton::new(tl!("Delete Mask"), DialogRole::Other).stays_open(true)));
    }
    ParamDialog::new(KEY, Label::from(tl!("Local Adjustments")), rows(&list, pick, status))
        .values(Bind::bound(fields))
        .previews(true)
        .alt_resets(false)
        .extra_buttons(buttons)
}

/// The Camera Raw Smart Filter the window would edit on Smart Object `layer`: the picked row's when it is one, else
/// the top one.
fn raw_filter(app: &PhotocraftApp, layer: LayerId) -> Option<usize> {
    let st = app.session.active()?;
    let LayerContent::Smart(sm) = &st.doc.layer(layer)?.content else { return None };
    let picked = crate::smart_ui::selected(&app.smart_filter_picks, &st.doc, st.active_layer).filter(|(l, _)| *l == layer.0).and_then(|(_, index)| index);
    picked.filter(|i| sm.smart_filters.get(*i).is_some_and(|f| f.command == RAW)).or_else(|| sm.smart_filters.iter().rposition(|f| f.command == RAW))
}

/// The prefix of the Layers panel row menu's Local Adjustments… entry; the filter's index follows.
const ROW_MENU: &str = "localAdjustments:";

/// The index of the Camera Raw Smart Filter shown `row`-th among `layer`'s filter rows, or `None` for another filter.
pub(crate) fn raw_filter_row(doc: &photocraft_doc::Document, layer: &LayerId, row: usize) -> Option<usize> {
    let index = crate::panels::layers_tree::filter_index(doc, layer, row)?;
    let LayerContent::Smart(sm) = &doc.layer(*layer)?.content else { return None };
    sm.smart_filters.get(index).is_some_and(|f| f.command == RAW).then_some(index)
}

/// The row menu's entry for Camera Raw Smart Filter `index`.
pub(crate) fn row_menu_entry(app: &PhotocraftApp, index: usize) -> craft::ui::contract::Entry<String> {
    let open = app.framework.dialogs.open_dialogs().iter().any(|d| d.key.as_deref() == Some(KEY));
    craft::ui::contract::Entry::new(format!("{ROW_MENU}{index}"), tl!("Local Adjustments…").to_string()).enabled(!open)
}

/// The filter index a row menu pick names, when it is the Local Adjustments… entry.
pub(crate) fn row_menu_index(command: &str) -> Option<usize> {
    command.strip_prefix(ROW_MENU)?.parse().ok()
}

/// What the menu item would edit now, or why it cannot.
pub(crate) fn find_target(app: &PhotocraftApp, layer: Option<LayerId>, index: Option<usize>) -> Result<Target, String> {
    let st = app.session.active().ok_or("no document open")?;
    let layer = layer.or(st.active_layer).ok_or("no layer selected")?;
    let is_raw = |i: usize| matches!(st.doc.layer(layer).map(|l| &l.content), Some(LayerContent::Smart(sm)) if sm.smart_filters.get(i).is_some_and(|f| f.command == RAW));
    if let Some(index) = index.filter(|i| is_raw(*i)).or_else(|| raw_filter(app, layer)) {
        let snapshot = crate::smart_filter_dialog::target(app, layer, index)?;
        return Ok(Target::Smart { layer, index, snapshot });
    }
    if index.is_some() {
        return Err("the smart filter is not a RAW Develop filter".into());
    }
    if st.active_layer == Some(layer) && app.session.is_enabled(RAW) {
        return Ok(Target::Layer(layer));
    }
    Err(tl!("Local Adjustments works on a RAW Develop Smart Filter, or on a layer RAW Develop can change: select one first.").into())
}

/// Whether Filter ▸ Local Adjustments… can open now.
pub(crate) fn enabled(app: &PhotocraftApp) -> bool {
    // NTMapp: greyed as other filters on a raw whose last RAW Develop step still waits.
    !app.session.active_held() && find_target(app, None, None).is_ok()
}

/// The masks the target holds now: a Smart Filter's stored ones; none for a layer.
fn current(app: &PhotocraftApp, target: &Target) -> Result<Vec<LocalMask>, String> {
    let Target::Smart { layer, index, .. } = target else { return Ok(Vec::new()) };
    let st = app.session.active().ok_or("no document open")?;
    let Some(LayerContent::Smart(sm)) = st.doc.layer(*layer).map(|l| &l.content) else { return Err("the layer is not a Smart Object".into()) };
    let f = sm.smart_filters.get(*index).ok_or("no such smart filter")?;
    stored(&f.params)
}

fn status(app: &PhotocraftApp, target: &Target) -> String {
    let name = app.session.active().and_then(|st| st.doc.layer(target.layer())).map(|l| l.name.clone()).unwrap_or_default();
    let smart = app.session.active().and_then(|st| st.doc.layer(target.layer())).is_some_and(|l| matches!(l.content, LayerContent::Smart(_)));
    let template = match target {
        Target::Smart { .. } => tl!("The masks of the RAW Develop Smart Filter on “{layer}”. OK replaces them in one step, which Edit ▸ Undo takes back."),
        Target::Layer(_) if smart => tl!("OK adds a RAW Develop Smart Filter with these masks to “{layer}”."),
        Target::Layer(_) => tl!("OK applies these masks to the pixels of “{layer}”."),
    };
    crate::i18n::fmt(template, &[("layer", &name)])
}

/// Filter ▸ Local Adjustments…: opens the window on what [`find_target`] names (`layer` and `index` pick a Smart
/// Filter, as the Layers panel's row menu does), or names the one already open.
pub(crate) fn open(app: &mut PhotocraftApp, layer: Option<LayerId>, index: Option<usize>) -> Result<DialogId, String> {
    if let Some(open) = app.framework.dialogs.open_dialogs().into_iter().find(|d| d.key.as_deref() == Some(KEY)) {
        return Ok(open.id);
    }
    let target = find_target(app, layer, index)?;
    // The masks of an OK that was cancelled or failed come back.
    let list = match kept::take_masks(app, target.layer(), target.filter()) {
        Some(list) => list,
        None => current(app, &target)?,
    };
    let doc = app.session.active().ok_or("no document open")?.doc.id;
    let mut fields = DialogFields::new();
    store(&list, (!list.is_empty()).then_some(0), |k, v| fields.set(k, v));
    let line = status(app, &target);
    Ok(crate::dialogs::params::open_param_unsaved(app, KEY, fields, target.captured(doc), move |fields| form(fields, &line)))
}

/// The command the preview and OK run for `list` on `target`.
pub(crate) fn command_for(target: &Target, list: &[LocalMask]) -> (String, Value) {
    let stored = serde_json::to_value(list).unwrap_or_else(|_| json!([]));
    match target {
        Target::Smart { layer, index, .. } => {
            ("layer.smartFilter.setParams".into(), json!({"layer": layer.0, "index": index, "params": {STORED: stored}, "replace": false}))
        }
        Target::Layer(layer) => (RAW.into(), json!({"layer": layer.0, STORED: stored})),
    }
}

/// The canvas preview's command for the open window's `fields` (`canvas::filter_preview`).
pub(crate) fn preview_request(app: &PhotocraftApp, fields: &DialogFields) -> Option<(String, Value)> {
    let target = target(app)?;
    let list = masks_now(fields).ok()?;
    if let Target::Smart { snapshot, .. } = &target {
        crate::smart_filter_dialog::validate_target(app, snapshot).ok()?;
    }
    Some(command_for(&target, &list))
}

/// The `PARAM_FAMILIES` row of the window.
pub(crate) const fn family() -> ParamFamily {
    ParamFamily { check: Some(check), footer: Some(footer), cancel: Some(cancel), document: Some(document), ..ParamFamily::new(owns, run) }
}

fn owns(key: &str) -> bool {
    key == KEY
}

fn document(captured: &Value) -> Option<DocId> {
    captured.get("doc").and_then(Value::as_u64).map(DocId)
}

/// OK is held until the masks can be stored and the Smart Filter is still the one the window opened on.
fn check(app: &mut PhotocraftApp, result: &ParamResult) -> Result<(), Label> {
    // With the Preview box off the picture shows without the masks, so OK has no preview to keep on screen (`run`).
    if app.framework.dialogs.get_by_id::<HostedParamDialog>(result.id).is_some_and(|d| !d.is_previewing()) {
        app.filter_preview = None;
    }
    let list = masks_now(&result.fields).map_err(Label::from)?;
    masks::validate(&list).map_err(Label::from)?;
    // NTMapp: refused after the window has closed, the masks would be lost.
    if let Some(why) = app.session.busy_reason() {
        return Err(Label::from(why));
    }
    match target(app) {
        Some(Target::Smart { snapshot, .. }) => crate::smart_filter_dialog::validate_target(app, &snapshot).map(|_| ()).map_err(Label::from),
        // Refused here, the window stays open with its masks; the job would be refused after it has closed.
        Some(Target::Layer(_)) if masks::active(&list) => photocraft_engine::lens_cmds::check_raw_memory(&app.session).map_err(|e| Label::from(e.to_string())),
        Some(Target::Layer(_)) => Ok(()),
        None => Err(Label::from("the window lost its target")),
    }
}

/// OK: one step that writes the masks (nothing when they did not change, or when a layer gets no mask with an effect).
fn run(app: &mut PhotocraftApp, _ctx: &egui::Context, result: ParamResult) {
    let outcome = commit(app, &result.fields);
    // The masks develop in a background job: the preview stays on screen until it lands, as after a filter dialog's OK
    // (`filter_dialog::finish`), instead of the old look flashing in between.
    let running =
        app.session.active().is_some_and(|st| app.filter_preview.as_ref().is_some_and(|p| p.key.doc == st.doc.id) && app.session.job_on(st.doc.id).is_some());
    match app.filter_preview.as_mut() {
        Some(p) if outcome == Ok(true) && running => p.committing = true,
        _ => app.filter_preview = None,
    }
    if let Err(e) = outcome {
        crate::notices::error(app, e);
    }
}

/// What OK does with `fields`; `Ok(false)` when nothing needed changing.
pub(crate) fn commit(app: &mut PhotocraftApp, fields: &DialogFields) -> Result<bool, String> {
    let target = target(app).ok_or("the window lost its target")?;
    let list = masks_now(fields)?;
    masks::validate(&list)?;
    let unchanged = match &target {
        Target::Smart { .. } => current(app, &target)? == list,
        Target::Layer(_) => !masks::active(&list),
    };
    if unchanged {
        return Ok(false);
    }
    let (command, params) = command_for(&target, &list);
    let reply = app.run(&command, params)?;
    kept::sent(app, &reply, target.layer(), target.filter(), kept::Edit::Masks(list));
    Ok(true)
}

fn cancel(app: &mut PhotocraftApp, _ctx: &egui::Context, _dialog: DialogId) {
    app.filter_preview = None;
}

/// The footer: add a Linear or a Radial Gradient (picked at once), or delete the picked mask.
pub(crate) fn footer(app: &mut PhotocraftApp, _ctx: &egui::Context, id: DialogId, action: &str) {
    let Some(dialog) = app.framework.dialogs.get_mut_by_id::<HostedParamDialog>(id) else { return };
    let Ok(mut list) = masks_now(dialog.fields()) else { return };
    let pick = picked(dialog.fields(), list.len());
    let pick = match action {
        ADD_LINEAR | ADD_RADIAL if list.len() < MAX_MASKS => {
            list.push(LocalMask::new(if action == ADD_LINEAR { MaskShape::Linear } else { MaskShape::Radial }));
            Some(list.len() - 1)
        }
        DELETE => match pick {
            Some(i) if i < list.len() => {
                list.remove(i);
                (!list.is_empty()).then(|| i.min(list.len() - 1))
            }
            _ => return,
        },
        _ => return,
    };
    store(&list, pick, |k, v| dialog.set_field(k, v));
}

/// The open window, when it is the top dialog: its id and fields.
pub(crate) fn top_window(app: &PhotocraftApp) -> Option<DialogId> {
    let top = app.framework.dialogs.stack().top()?;
    let dialog = app.framework.dialogs.get_by_id::<HostedParamDialog>(top)?;
    (dialog.key() == Some(KEY)).then_some(top)
}
