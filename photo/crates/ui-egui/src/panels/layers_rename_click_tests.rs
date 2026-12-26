//! NTMapp: a press that leaves the renaming of a layer is about the layer that was seen there. The panel can list the
//! layers by name, and one that gets another name leaves the list once it is entered: the rows under it close up.

use craft::layers::ui::tree::LayerPart;
use egui::accesskit::Role;
use egui::{Event, Modifiers, Pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use photocraft_engine::Session;
use serde_json::json;

use crate::layers_panel_nodes::{H, click, drag, harness, layer_id, name_point, row, row_drawn, thumb};

/// The real window on "Layer 5" to "Layer 1", top to bottom, with the panel listing the layers called "Layer" and "Sky"
/// typed as the new name of "Layer 4", not entered yet.
fn renaming() -> H {
    let mut s = Session::new();
    s.execute("file.new", json!({"width": 64, "height": 64})).unwrap();
    for at in 1..=5 {
        s.execute("layer.new.layer", json!({"name": format!("Layer {at}")})).unwrap();
    }
    let mut h = harness(s);
    let ctx = h.ctx.clone();
    let (request, _) = crate::control::ControlRequest::new("ui.set", json!({"layerFilter": {"by": "name", "name": "Layer"}}));
    crate::control::handle(h.state_mut(), &ctx, &request);
    h.run_steps(4);
    let renamed = layer_id(h.state(), "Layer 4");
    h.state_mut().layers_rename = Some(renamed);
    h.run_steps(4);
    h.event(Event::Text("Sky".into()));
    h.run_steps(2);
    h
}

#[test]
fn a_press_that_ends_a_rename_is_about_the_layer_it_was_made_on() {
    let mut wrong = Vec::new();
    for gesture in ["click", "drag to the top"] {
        let mut h = renaming();
        let (meant, renamed) = (layer_id(h.state(), "Layer 2"), layer_id(h.state(), "Layer 4"));
        let at = name_point(&h, "Layer 2");
        if gesture == "click" {
            click(&mut h, at, Modifiers::NONE);
        } else {
            let top = row(&h, "Layer 5").center_top() + vec2(0.0, 1.0);
            drag(&mut h, at, top, Modifiers::NONE);
        }
        h.run_steps(4);
        let st = h.state().session.active().unwrap();
        assert_eq!(st.doc.layer(renamed).unwrap().name, "Sky", "premise, {gesture}: it enters the name");
        assert!(row_drawn(&h, "Layer 1") && !row_drawn(&h, "Sky"), "premise, {gesture}: the renamed layer leaves the list");
        let taken = if gesture == "click" { st.active_layer } else { st.doc.layers.last().map(|layer| layer.id) };
        if taken != Some(meant) {
            let name = taken.and_then(|id| st.doc.layer(id)).map(|layer| layer.name.as_str());
            wrong.push(format!("the {gesture} on Layer 2 took {name:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Where the row of a layer shows a part of it, by the layer's name.
type Place = fn(&H, &str) -> Pos2;

fn eye(h: &H, name: &str) -> Pos2 {
    h.get_by_label(&format!("Visibility {name}")).rect().center()
}

fn thumbnail(h: &H, name: &str) -> Pos2 {
    thumb(h, name, LayerPart::Pixels).center()
}

/// The second click of a double click comes when the rows have closed up: it goes on with the layer of the first one, or
/// does nothing where that was on a part of its row, and never touches what stands there now.
#[test]
fn a_double_click_that_ends_a_rename_stays_with_its_layer() {
    let mut wrong = Vec::new();
    // under Layer 1 there is no other row, and the renamed layer leaves its own to Layer 3
    let cases: [(&str, &str, Place); 6] = [
        ("name", "Layer 2", name_point),
        ("name", "Layer 1", name_point),
        ("eye", "Layer 2", eye),
        ("thumbnail", "Layer 2", thumbnail),
        ("thumbnail", "Layer 1", thumbnail),
        ("thumbnail", "Layer 4", thumbnail),
    ];
    for (part, name, place) in cases {
        let mut h = renaming();
        let active = |h: &H| h.state().session.active().unwrap().active_layer;
        // a click on an eye picks no layer, and one that has left the list cannot be picked in it
        let picked = if part == "eye" || name == "Layer 4" { active(&h) } else { Some(layer_id(h.state(), name)) };
        let at = place(&h, name);
        click(&mut h, at, Modifiers::NONE);
        assert!(!row_drawn(&h, "Sky") && !row_drawn(&h, "Layer 4"), "premise, {part} of {name}: the renamed layer leaves the list");
        let hidden = |h: &H| h.state().session.active().unwrap().doc.layers.iter().filter(|layer| !layer.visible).count();
        assert_eq!(hidden(&h), usize::from(part == "eye"), "premise, {part} of {name}: a click on the eye hides the layer");
        click(&mut h, at, Modifiers::NONE);
        h.run_steps(4);
        let renamed = h.query_all_by_role(Role::TextInput).find(|node| node.accesskit_node().is_focused()).and_then(|node| node.accesskit_node().value());
        let expected = (part == "name").then_some(name);
        let window = crate::layer_style::open_layer(h.state()).is_some();
        if renamed.as_deref() != expected || window || hidden(&h) != 0 || active(&h) != picked {
            let taken = active(&h).and_then(|id| h.state().session.active()?.doc.layer(id)).map(|layer| layer.name.as_str());
            wrong.push(format!("{part} of {name}: renames {renamed:?}, Layer Style is open: {window}, hidden: {}, taken: {taken:?}", hidden(&h)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
