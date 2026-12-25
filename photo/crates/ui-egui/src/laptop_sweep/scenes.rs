//! The documents the commands are tried on: between them, every command that opens a dialog finds one it is enabled on.

use photocraft_engine::{DocState, Session};
use serde_json::{Value, json};

use super::report::Report;

/// One command and its parameters.
type Step = (&'static str, Value);

/// In a step's parameters, the number of the layer that is active when the step runs.
const ACTIVE: &str = "the active layer";

/// `params` with the active layer's number in place of [`ACTIVE`].
fn filled(params: Value, session: &Session) -> Value {
    match params {
        Value::String(text) if text == ACTIVE => json!(session.active().and_then(|st| st.active_layer).map(|layer| layer.0)),
        Value::Array(items) => items.into_iter().map(|item| filled(item, session)).collect(),
        Value::Object(fields) => Value::Object(fields.into_iter().map(|(key, value)| (key, filled(value, session))).collect()),
        other => other,
    }
}

/// The documents open while a set of commands is tried.
pub(super) struct Scene {
    pub(super) name: &'static str,
    steps: fn() -> Vec<Step>,
    /// Its steps leave nothing in the session but the documents (no action, no filter to fade), so that copies of the
    /// documents are the scene again.
    documents: bool,
}

impl Scene {
    /// The session with the scene's documents. A step the engine refuses is a fault: the scene is not what it says.
    pub(super) fn session(&self, report: &mut Report) -> Session {
        let mut session = Session::new();
        for (id, params) in (self.steps)() {
            let params = filled(params, &session);
            if let Err(error) = session.execute(id, params) {
                report.broken(self.name, &format!("the scene's step {id} was refused: {error}"));
            }
        }
        session
    }
}

/// A scene's documents as its steps left them. Opening copies of them takes far less time than the steps.
pub(super) struct Copies {
    documents: Vec<DocState>,
    active: Option<usize>,
}

impl Copies {
    /// Copies of what `scene` left in `session`, where they are the whole scene.
    pub(super) fn of(scene: &Scene, session: &Session) -> Option<Self> {
        scene.documents.then(|| Self { documents: session.documents().iter().map(|state| DocState::clone(state)).collect(), active: session.active_index() })
    }

    /// A session with the documents open.
    pub(super) fn session(&self) -> Session {
        let mut session = Session::new();
        for document in &self.documents {
            session.add_document((*document.doc).clone(), document.path.clone());
            if let Some(state) = session.active_mut() {
                state.clone_from(document);
            }
        }
        if let Some(active) = self.active {
            session.set_active(active);
        }
        session
    }
}

/// The scenes in the order commands are tried on them: the first one enables most of them.
pub(super) const SCENES: &[Scene] = &[
    Scene { name: "layers of several kinds", steps: layers, documents: true },
    Scene { name: "a background alone", steps: background, documents: true },
    Scene { name: "a type layer", steps: text, documents: true },
    Scene { name: "a smart object with a filter", steps: smart, documents: true },
    Scene { name: "a shape", steps: shape, documents: true },
    Scene { name: "a fill layer", steps: fill, documents: true },
    Scene { name: "an adjustment layer", steps: adjustment, documents: true },
    Scene { name: "several layers selected", steps: several, documents: true },
    Scene { name: "a group", steps: group, documents: true },
    Scene { name: "an artboard", steps: artboard, documents: true },
    Scene { name: "a layer mask", steps: masked, documents: true },
    Scene { name: "after a filter", steps: filtered, documents: false },
    Scene { name: "grayscale", steps: gray, documents: true },
    Scene { name: "indexed color", steps: indexed, documents: true },
    Scene { name: "CMYK", steps: cmyk, documents: true },
    Scene { name: "32 bits per channel", steps: deep, documents: true },
    Scene { name: "a video layer", steps: video, documents: true },
    Scene { name: "slices, notes and layer comps", steps: marks, documents: true },
    Scene { name: "variables", steps: variables, documents: true },
    Scene { name: "a layer with an effect and a recorded action", steps: recorded, documents: false },
    Scene { name: "no document", steps: Vec::new, documents: true },
];

/// What the tools are used on: a picture larger than a laptop's canvas shows, with layers over it. None of them is a type
/// layer or a smart object, which Perspective Crop refuses.
pub(super) const PICTURE: Scene = Scene { name: "a picture", steps: picture, documents: true };

fn new(width: u32, height: u32) -> Step {
    ("file.new", json!({"width": width, "height": height, "background": "white"}))
}

fn layer(name: &str, color: &str) -> [Step; 2] {
    [("layer.new.layer", json!({"name": name})), ("edit.fill", json!({"color": color}))]
}

fn layers() -> Vec<Step> {
    let mut steps = vec![new(120, 80), ("edit.fill", json!({"color": "#7799bb"})), new(240, 160), ("edit.fill", json!({"color": "#d19980"}))];
    steps.push(("type.create", json!({"text": "Photo", "x": 20, "y": 70, "size": 36})));
    steps.push(("shape.create", json!({"kind": "rect", "rect": [120, 20, 80, 50], "fill": "#336699"})));
    steps.extend(layer("Object", "#aabb77"));
    steps.push(("layer.smartObjects.convertToSmartObject", json!({})));
    steps.push(("layer.newAdjustmentLayer.levels", json!({})));
    steps.extend(layer("Masked", "#aa6655"));
    steps.push(("select.rect", json!({"x": 30, "y": 90, "width": 90, "height": 50})));
    steps.push(("layer.layerMask.revealSelection", json!({})));
    steps.push(("channel.new", json!({"name": "Alpha 1", "fill": "white"})));
    steps.push(("channel.target", json!({"channel": "composite"})));
    steps.push(("path.set", json!({"name": "Path 1", "path": {"subpaths": [{"closed": true, "knots": [[10, 10], [60, 10], [60, 40], [10, 40]]}]}})));
    steps.push(("view.newGuide", json!({"orientation": "vertical", "position": 60})));
    steps.push(("layer.new.layer", json!({"name": "Pixels"})));
    steps.push(("select.rect", json!({"x": 40, "y": 30, "width": 120, "height": 90})));
    steps.push(("edit.fill", json!({"color": "#cc8866"})));
    steps
}

fn background() -> Vec<Step> {
    vec![new(240, 160), ("edit.fill", json!({"color": "#d19980"}))]
}

fn text() -> Vec<Step> {
    vec![new(240, 160), ("type.create", json!({"text": "Photo", "x": 20, "y": 70, "size": 36}))]
}

fn smart() -> Vec<Step> {
    let mut steps = vec![new(240, 160)];
    steps.extend(layer("Object", "#aabb77"));
    steps.push(("layer.smartObjects.convertToSmartObject", json!({})));
    steps.push(("filter.blur.gaussianBlur", json!({"radius": 2.0})));
    steps
}

fn shape() -> Vec<Step> {
    vec![new(240, 160), ("shape.create", json!({"kind": "rect", "rect": [40, 30, 120, 80], "fill": "#336699"}))]
}

fn fill() -> Vec<Step> {
    vec![new(240, 160), ("layer.newFillLayer.solidColor", json!({"color": "#336699"}))]
}

fn adjustment() -> Vec<Step> {
    vec![new(240, 160), ("edit.fill", json!({"color": "#d19980"})), ("layer.newAdjustmentLayer.levels", json!({}))]
}

fn several() -> Vec<Step> {
    let mut steps = vec![new(240, 160)];
    steps.extend(layer("One", "#aabb77"));
    steps.extend(layer("Two", "#aa6655"));
    steps.push(("select.allLayers", json!({})));
    steps
}

fn group() -> Vec<Step> {
    let mut steps = vec![new(240, 160)];
    steps.extend(layer("One", "#aabb77"));
    steps.push(("layer.groupLayers", json!({})));
    steps
}

fn artboard() -> Vec<Step> {
    vec![new(240, 160), ("layer.new.artboard", json!({"rect": [0, 0, 200, 140], "background": "white"}))]
}

fn masked() -> Vec<Step> {
    let mut steps = vec![new(240, 160)];
    steps.extend(layer("Masked", "#aa6655"));
    steps.push(("select.rect", json!({"x": 40, "y": 30, "width": 120, "height": 90})));
    steps.push(("layer.layerMask.revealSelection", json!({})));
    steps
}

fn filtered() -> Vec<Step> {
    let mut steps = vec![new(240, 160)];
    steps.extend(layer("Pixels", "#aa6655"));
    steps.push(("filter.blur.gaussianBlur", json!({"radius": 2.0})));
    steps
}

fn gray() -> Vec<Step> {
    vec![new(240, 160), ("edit.fill", json!({"color": "#d19980"})), ("image.mode.grayscale", json!({}))]
}

fn indexed() -> Vec<Step> {
    vec![
        new(240, 160),
        ("edit.fill", json!({"color": "#d19980"})),
        ("image.mode.indexedColor", json!({"palette": "exact", "forced": "none", "dither": "none"})),
    ]
}

fn cmyk() -> Vec<Step> {
    vec![new(240, 160), ("edit.fill", json!({"color": "#d19980"})), ("image.mode.cmyk", json!({}))]
}

fn deep() -> Vec<Step> {
    vec![new(240, 160), ("edit.fill", json!({"color": "#d19980"})), ("image.mode.bits32", json!({}))]
}

fn video() -> Vec<Step> {
    vec![new(240, 160), ("layer.videoLayers.newBlankVideoLayer", json!({}))]
}

fn marks() -> Vec<Step> {
    vec![
        new(240, 160),
        ("edit.fill", json!({"color": "#d19980"})),
        ("slice.new", json!({"rect": [20, 20, 90, 60]})),
        ("notes.add", json!({"x": 150, "y": 40})),
        ("layerComp.new", json!({"name": "Comp 1"})),
        ("count.add", json!({"x": 60, "y": 90})),
    ]
}

fn variables() -> Vec<Step> {
    let mut steps = vec![new(240, 160)];
    steps.extend(layer("Badge", "#aabb77"));
    steps.push(("image.variables.define", json!({"defs": [{"name": "show", "layer": ACTIVE, "type": "visibility"}]})));
    let values = json!([{"variable": "show", "kind": "visibility", "value": true}]);
    steps.push(("image.variables.dataSets", json!({"dataSets": [{"name": "Set 1", "values": values}]})));
    steps
}

fn recorded() -> Vec<Step> {
    let mut steps = vec![new(240, 160)];
    steps.extend(layer("Styled", "#aa6655"));
    steps.push(("actions.record", json!({"name": "Shadow"})));
    steps.push(("layer.layerStyle.dropShadow", json!({"distance": 10, "size": 4})));
    steps.push(("actions.stop", json!({})));
    steps
}

fn picture() -> Vec<Step> {
    let mut steps = vec![new(1600, 1000), ("edit.fill", json!({"color": "#d19980"}))];
    steps.push(("shape.create", json!({"kind": "rect", "rect": [1100, 120, 320, 260], "fill": "#336699"})));
    steps.push(("shape.create", json!({"kind": "ellipse", "rect": [1080, 560, 300, 240], "fill": "#aabb77"})));
    steps.push(("layer.new.layer", json!({"name": "Pixels"})));
    steps.push(("select.rect", json!({"x": 300, "y": 200, "width": 700, "height": 500})));
    steps.push(("edit.fill", json!({"color": "#cc8866"})));
    steps.push(("select.deselect", json!({})));
    steps
}
