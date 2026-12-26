//! The Properties panel for each kind of layer: every adjustment and fill of the Layer menu, a type layer, a shape, a smart
//! object, a mask and what else can be active. Its controls are in view or can be scrolled to, also after each choice in
//! it.

use egui::ViewportId;
use serde_json::{Value, json};

use super::choices::{Ended, Round};
use super::desk::Desk;
use super::dialogs::Known;
use super::look::Look;
use super::panels::{as_it_stands, shown};
use super::report::{Report, place};
use super::scenes::{SCENES, Scene};
use super::{LAPTOP, SMALL, Screen};
use crate::PhotocraftApp;

/// The tests the kinds are shared out to.
const PARTS: usize = 4;

/// Frames the panel takes to show another layer.
const SETTLING: usize = 6;

/// The panel's name, as its group has it.
const NAME: &str = "Properties";

/// The scenes whose active layer the panel is looked at with.
const WITH: &[&str] = &[
    "a background alone",
    "a type layer",
    "a smart object with a filter",
    "a shape",
    "several layers selected",
    "a group",
    "an artboard",
    "a layer mask",
    "a video layer",
    "CMYK",
];

/// The menus whose commands make the other kinds of layers.
const MAKE: [&str; 2] = ["New Fill Layer", "New Adjustment Layer"];

/// One kind of layer, the documents it is active in, and the command that makes it.
struct Kind {
    name: String,
    scene: &'static Scene,
    make: Option<(String, Value)>,
    /// The layer's mask is what the panel is about.
    mask: bool,
}

/// What `id` needs that it would ask for.
fn asked(id: &str) -> Value {
    match id {
        "layer.newFillLayer.solidColor" => json!({"color": "#336699"}),
        "layer.newFillLayer.pattern" => json!({"pattern": "Checkerboard"}),
        _ => json!({}),
    }
}

fn kinds(app: &PhotocraftApp) -> Vec<Kind> {
    let of = |scene: &'static Scene, mask: bool| Kind { name: if mask { "the mask" } else { scene.name }.to_owned(), scene, make: None, mask };
    let mut kinds: Vec<Kind> = SCENES.iter().filter(|scene| WITH.contains(&scene.name)).map(|scene| of(scene, false)).collect();
    kinds.extend(SCENES.iter().filter(|scene| scene.name == "a layer mask").map(|scene| of(scene, true)));
    for row in crate::menus::base_rows(app) {
        let id = row.command.id;
        if !id.is_empty() && row.path.last().is_some_and(|menu| MAKE.contains(&menu.as_str())) {
            let params = asked(&id);
            kinds.push(Kind { name: row.label, scene: &SCENES[0], make: Some((id, params)), mask: false });
        }
    }
    kinds
}

/// Shows the panel for `kind` on the desk's screen.
fn show(desk: &mut Desk, kind: &Kind, report: &mut Report) -> Result<(), String> {
    desk.stage(kind.scene, report);
    if let Some((id, params)) = &kind.make {
        desk.state().run(id, params.clone())?;
    }
    desk.state().ui.mask_target = kind.mask;
    crate::panel_docking::show_panel(desk.state(), "properties", Some(true))?;
    desk.frames(SETTLING);
    Ok(())
}

/// The panel as it stands now.
fn stands(desk: &mut Desk) -> Option<(ViewportId, Look, usize)> {
    let look = desk.rest(ViewportId::ROOT);
    let top = shown(&look, NAME)?;
    Some((ViewportId::ROOT, look, top))
}

fn every_kind(part: usize) {
    let mut report = Report::new(format!("properties_fit_for_every_kind_of_layer_{part}"));
    let mut desk = Desk::new(SMALL);
    let screens: [Screen; 2] = [LAPTOP, SMALL];
    for kind in kinds(desk.state()).into_iter().skip(part).step_by(PARTS) {
        let subject = format!("{NAME} panel, {}", kind.name);
        for screen in screens {
            desk.set_screen(screen);
            if let Err(error) = show(&mut desk, &kind, &mut report) {
                report.fault(&subject, &screen, &format!("it cannot be shown: {error}"));
                continue;
            }
            let Some((viewport, look, top)) = stands(&mut desk) else {
                report.fault(&subject, &screen, "the panel is not in view");
                continue;
            };
            let names: Vec<&str> = look.controls(top).iter().map(|part| part.name.as_str()).collect();
            report.note(&subject, &screen, &format!("at {}, with: {}", place(look.parts[top].shown), names.join(", ")));
            as_it_stands(&mut desk, &subject, viewport, &look, top, &Known::new(), &mut report);
            report.checked += 1;
        }
        let mut round = Round::in_a_panel(&subject, as_it_stands);
        if let Ended::Closed(by) = round.run(&mut desk, &mut stands, &mut report) {
            report.note(&subject, &SMALL, &format!("the panel goes away {by}"));
        }
        report.names(&subject, &desk);
    }
    report.finish(desk.frames);
}

/// One test for each share of the work.
macro_rules! shares {
    ($($name:ident $part:literal),* $(,)?) => {
        $(#[test]
        fn $name() {
            every_kind($part);
        })*
    };
}

shares! {
    properties_fit_for_every_kind_of_layer_0 0, properties_fit_for_every_kind_of_layer_1 1,
    properties_fit_for_every_kind_of_layer_2 2, properties_fit_for_every_kind_of_layer_3 3,
}
