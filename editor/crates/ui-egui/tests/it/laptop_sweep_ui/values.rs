//! Space plays again once a value was set in a panel, as an editor expects: a number or a time that was typed and entered,
//! or a line that was picked in a drop-down list with the mouse.

use std::collections::HashSet;

use craft::behavior::Mixed;
use craft::font_catalog::Catalog;
use craft::ui::runtime::egui::access::NodeKey;
use egui::accesskit::Role as Kind;
use filmcraft_project::{ClipId, ParamValue};
use filmcraft_ui_egui::dock::PanelKind;
use serde_json::json;

use super::look::{Look, Scope, is_menu_item, is_row, roll_to};
use super::menus::lists;
use super::{Laptop, SIZES, cases, guarded, workspaces};
use crate::support::{Drive, builder, egui_rect};

/// What is chosen in the Timeline, and how: the panels show the settings of that.
type Choice = (&'static str, fn(&mut Laptop));
const CHOSEN: [Choice; 3] = [("a title", cases::select_title), ("a clip", cases::select_first_clip), ("a sound", cases::select_first_sound)];
/// For Lumetri Color the shot of the demo that is graded too, with its sections open: some are closed at first.
const GRADED: Choice = ("a graded clip", |d| {
    let shot = d.video(3);
    d.select(&shot);
    d.frames(3);
    workspaces::open_sections(d, workspaces::Part::Panel(PanelKind::LumetriColor));
});
/// The most controls of one kind that are tried in a panel for each of them: the others are of the same make.
const OF_A_KIND: usize = 4;
/// The panels that have numbers for one of these.
const WITH_NUMBERS: [PanelKind; 4] = [PanelKind::EffectControls, PanelKind::EssentialSound, PanelKind::LumetriColor, PanelKind::Properties];

/// How a value is set.
#[derive(Clone, Copy, Debug)]
enum Set {
    /// Typed over the old one, with Enter.
    Typed,
    /// Picked in the list of a drop-down field, with the mouse.
    Picked,
}

/// The faults of `panels`.
pub fn sweep(panels: &[PanelKind]) -> Vec<String> {
    let mut d = Laptop::showing(Some(PanelKind::Timeline), cases::demo, builder(), SIZES[0]);
    d.exec("captions.newTrack", json!({"format": "Subtitle"}));
    d.exec("captions.add", json!({"text": "Ocean at sunset", "seconds": 1.0}));
    // Essential Sound has no settings for a sound without a type
    let sound = d.audio(0).id.0;
    d.exec("essentialSound.setType", json!({"clips": [sound], "type": "dialogue"}));
    workspaces::switch_sound_on(&mut d);
    panels.iter().flat_map(|panel| guarded(panel.context_name(), || in_panel(&mut d, *panel))).collect()
}

/// What goes wrong with a title that is typed on the Program while its font is picked in Properties: the next letters go
/// into it, and Backspace takes one of them, not its clip.
pub fn typing_goes_on() -> Vec<String> {
    guarded("a title", || {
        let mut d = Laptop::on(cases::demo, builder(), SIZES[0]);
        d.workspace("Captions and Graphics");
        d.ok("ui.panel.show", json!({"panel": PanelKind::Properties.id()}));
        // its list is empty until then
        d.wait_until("the font catalog's scan", |_| Catalog::global().is_ready());
        d.exec("playhead.set", json!({"seconds": 2}));
        d.ok("ui.set", json!({"tool": "Type"}));
        d.frames(3);
        let picture = egui_rect(d.expect_rect("program.picture"));
        d.click_at(picture.min + picture.size() * 0.3);
        d.ok("ui.type", json!({"text": "Night"}));
        d.frames(3);
        let clip = ClipId(d.app().ui.gfx_edit.as_ref().expect("premise: the click makes a title and opens it").clip);
        let title = |d: &mut Laptop| {
            let (_, item) = d.app().session.active_sequence()?.find_item(clip)?;
            let layer = item.effects.iter().find(|layer| layer.effect == "graphic_text")?;
            let text = |param: &str| match &layer.param(param)?.value {
                ParamValue::Text(text) => Some(text.clone()),
                _ => None,
            };
            Some((text("text")?, text("font")?))
        };
        let (text, font) = title(&mut d).expect("premise: the title has a text and a font");
        assert_eq!(text, "Night", "premise: it is typed in");
        let field = d.look().keyed("graphics.prop.font").expect("Properties shows the font").raw();
        let picked = Set::Picked.change(&mut d, &format!("panel.{}", PanelKind::Properties.id()), field);
        assert!(picked.is_some() && title(&mut d).is_some_and(|(_, now)| now != font), "premise: the title gets another font than {font}");
        d.ok("ui.type", json!({"text": " Drives"}));
        d.press("Backspace");
        let typed = title(&mut d).map(|(text, _)| text);
        if typed.as_deref() == Some("Night Drive") {
            Vec::new()
        } else {
            vec![format!("“ Drives” and Backspace after a font was picked made it {typed:?}")]
        }
    })
}

fn in_panel(d: &mut Laptop, panel: PanelKind) -> Vec<String> {
    let mut faults = Vec::new();
    let mut tried = HashSet::new();
    let mut typed = 0;
    let root = format!("panel.{}", panel.id());
    d.ok("ui.panel.show", json!({"panel": panel.id()}));
    let graded = (panel == PanelKind::LumetriColor).then_some(GRADED);
    for (what, choose) in CHOSEN.into_iter().chain(graded) {
        choose(d);
        d.frames(4);
        for set in [Set::Typed, Set::Picked] {
            for _ in 0..OF_A_KIND {
                let look = d.look();
                let Some(whole) = look.keyed(&root) else { return vec![format!("the panel {} does not show", panel.context_name())] };
                let fresh = |node: &NodeKey| {
                    set.takes(&look, *node) && !look.tree.is_disabled_key(*node) && !look.is_read_only(*node) && !tried.contains(look.key(*node))
                };
                let Some(control) = look.under(whole).into_iter().find(fresh) else { break };
                tried.insert(look.key(control).to_owned());
                let done = set.change(d, &root, control.raw());
                typed += usize::from(done.is_some() && matches!(set, Set::Typed));
                let plays = done.is_some() && plays(d);
                if let Some(done) = done.filter(|_| !plays) {
                    faults.push(format!("{} with {what}: Space plays nothing once {done} {}", panel.context_name(), look.describe(control)));
                }
            }
        }
    }
    if typed == 0 && WITH_NUMBERS.contains(&panel) {
        faults.push(format!("{}: no number was typed in it", panel.context_name()));
    }
    faults
}

impl Set {
    fn takes(self, look: &Look, node: NodeKey) -> bool {
        let time = || look.tree.value_of(node).is_some_and(|value| value.matches([':', ';']).count() == 3);
        match self {
            Set::Typed => look.kind(node) == Some(Kind::SpinButton) || (look.kind(node) == Some(Kind::TextInput) && time()),
            Set::Picked => matches!(look.kind(node), Some(Kind::ComboBox | Kind::EditableComboBox)),
        }
    }

    /// Gives the control `raw` of the panel `root` another value, and says what was done; None when that is not possible.
    fn change(self, d: &mut Laptop, root: &str, raw: u64) -> Option<&'static str> {
        if !roll_to(d, &Scope { root: &|look| look.keyed(root), wanted: &|_, _| true }, raw) {
            return None;
        }
        let look = d.look();
        let before = lists(&look);
        d.click_at(look.part(look.find(raw)?, look.window).center());
        let done = match self {
            Set::Typed => {
                d.press("Cmd+A");
                d.ok("ui.type", json!({"text": "12"}));
                d.press("Enter");
                "12 was typed and entered in"
            }
            Set::Picked => {
                let look = d.look();
                let list = look.find(*lists(&look).difference(&before).next()?)?;
                let line = |node: &NodeKey| look.kind(*node).is_some_and(|kind| is_row(kind) || is_menu_item(kind)) && look.shows(*node, look.full(list));
                let is_on = |node: NodeKey| look.tree.selected_of(node) == Some(true) || look.tree.toggled_of(node) == Some(Mixed::Same(true));
                let mut others = look.under(list).into_iter().filter(|node| line(node) && !look.tree.is_disabled_key(*node) && !is_on(*node));
                let first = others.next();
                let Some(row) = others.next().or(first) else {
                    d.press("Escape");
                    return None;
                };
                d.click_at(look.part(row, look.full(list)).center());
                "a line was picked for"
            }
        };
        d.frames(4);
        // some ask for more
        if d.look().dialogs().is_empty() {
            return Some(done);
        }
        d.press("Escape");
        None
    }
}

/// Whether Space starts something; it is stopped again.
fn plays(d: &mut Laptop) -> bool {
    d.exec("playhead.set", json!({"time": 0}));
    d.press("Space");
    let app = d.app();
    let playing = app.playback.playing || app.source_playback.clock.playing;
    let plays = playing || app.session.playhead().0 != 0;
    if playing {
        d.press("Space");
    }
    // what is still open would hide the next control
    d.press("Escape");
    d.exec("playhead.set", json!({"time": 0}));
    plays
}
