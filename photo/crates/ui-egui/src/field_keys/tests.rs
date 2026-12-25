//! Enter and Escape in the fields of the options bar and the panels, and the arrows once Free Transform opens: the whole
//! app, driven as a user drives it.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use photocraft_engine::Session;
use serde_json::json;

use crate::layers_panel_nodes::{H, click, harness, row};
use crate::shortcut_dispatch::tests::tap;
use crate::state::Tool;

/// A document whose active second layer, "Red", holds a red box, with `tool` and the Layers panel in view.
fn app(tool: Tool) -> H {
    let mut session = Session::new();
    for (command, params) in [
        ("file.new", json!({"width": 1200, "height": 800})),
        ("layer.new.layer", json!({"name": "Red"})),
        ("select.rect", json!({"x": 100, "y": 100, "width": 200, "height": 150})),
        ("edit.fill", json!({"contents": "color", "color": "#ff0000"})),
        ("select.deselect", json!({})),
    ] {
        session.execute(command, params).expect(command);
    }
    let mut h = harness(session);
    h.state_mut().ui.tool = tool;
    h.state_mut().ui.tool_options.gradient_classic = true;
    h.run_steps(4);
    h
}

/// The number field named `label`, with or without its caption's colon.
fn field<'a>(h: &'a H, label: &str) -> egui_kittest::Node<'a> {
    h.query_all_by_role(Role::SpinButton)
        .find(|node| node.accesskit_node().label().is_some_and(|name| name.trim_end_matches(':') == label))
        .unwrap_or_else(|| panic!("the {label} field"))
}

fn value(h: &H, label: &str) -> f64 {
    field(h, label).accesskit_node().numeric_value().unwrap_or_else(|| panic!("the {label} field's value"))
}

/// Whether the field shows `number`; one stored as a fraction shows it to within that fraction's rounding.
fn shows(h: &H, label: &str, number: f64) -> bool {
    (value(h, label) - number).abs() < 1e-3
}

/// Clicks into the field, selects its text and types `text` over it.
fn type_into(h: &mut H, label: &str, text: &str) {
    let at = field(h, label).rect().center();
    click(h, at, Modifiers::NONE);
    assert!(h.ctx.text_edit_focused(), "a click puts the keyboard in {label}");
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    h.event(Event::Text(text.into()));
    h.run_steps(3);
}

fn press(h: &mut H, key: Key) {
    h.key_press(key);
    h.run_steps(4);
}

/// The top left of the active layer's pixels.
fn corner(h: &H) -> (i32, i32) {
    let state = h.state().session.active().expect("a document");
    let layer = state.active_layer.and_then(|id| state.doc.layer(id)).expect("a layer");
    let bounds = layer.surface().expect("pixels").content_bounds();
    (bounds.x0, bounds.y0)
}

fn active_layer(h: &H) -> Option<photocraft_doc::LayerId> {
    h.state().session.active().expect("a document").active_layer
}

/// The report: a number typed in the options bar and entered left the keyboard in the field, so the next letter picked
/// no tool and the arrows changed the number.
#[test]
fn enter_in_a_bar_field_enters_the_value_and_the_next_letter_picks_a_tool() {
    for (tool, label) in [(Tool::Brush, "Flow"), (Tool::RectMarquee, "Feather"), (Tool::MagicWand, "Tolerance"), (Tool::Gradient, "Opacity")] {
        let mut h = app(tool);
        type_into(&mut h, label, "12");
        press(&mut h, Key::Enter);
        assert!(shows(&h, label, 12.0), "{tool:?}: Enter enters the value of {label}");
        assert!(!h.ctx.text_edit_focused(), "{tool:?}: and {label} gives the keyboard up");
        press(&mut h, Key::ArrowDown);
        assert!(shows(&h, label, 12.0), "{tool:?}: an arrow leaves {label} alone");
        tap(&mut h, Key::V, Modifiers::NONE);
        assert_eq!(h.state().ui.tool, Tool::Move, "{tool:?}: V picks the Move tool after Enter in {label}");
    }
}

#[test]
fn enter_in_the_layers_opacity_leaves_the_arrows_to_the_picture() {
    let mut h = app(Tool::Move);
    type_into(&mut h, "Opacity", "30");
    press(&mut h, Key::Enter);
    let opacity = |h: &H| active_layer(h).and_then(|id| h.state().session.active()?.doc.layer(id).map(|layer| layer.opacity));
    assert!((opacity(&h).expect("a layer") - 0.3).abs() < 1e-3, "Enter enters the opacity");
    let (x, y) = corner(&h);
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::ArrowRight);
    assert_eq!(corner(&h), (x + 1, y + 1), "the arrows move the layer");
    assert!((opacity(&h).expect("a layer") - 0.3).abs() < 1e-3, "and not the number");
}

/// Shift+Enter enters the value and stays in the field.
#[test]
fn shift_enter_keeps_the_keyboard_in_the_field() {
    let mut h = app(Tool::RectMarquee);
    type_into(&mut h, "Feather", "12");
    h.key_press_modifiers(Modifiers::SHIFT, Key::Enter);
    h.run_steps(4);
    assert!(shows(&h, "Feather", 12.0));
    assert!(h.ctx.text_edit_focused(), "Shift+Enter stays in the field");
}

/// A typed number applies as it is typed: Escape kept it, and kept the keyboard in the field.
#[test]
fn escape_in_a_bar_field_puts_the_old_value_back_and_the_next_letter_picks_a_tool() {
    let fields = [
        (Tool::RectMarquee, "Feather"),
        (Tool::RectMarquee, "Width"),
        (Tool::MagicWand, "Tolerance"),
        (Tool::Gradient, "Opacity"),
        (Tool::FreeformPen, "Curve Fit"),
    ];
    for (tool, label) in fields {
        let mut h = app(tool);
        h.state_mut().ui.tool_options.set_marquee_style("fixedSize");
        h.state_mut().run("select.all", json!({})).expect("a selection");
        h.run_steps(4);
        let before = value(&h, label);
        type_into(&mut h, label, "9");
        assert!(shows(&h, label, 9.0), "{label} applies as it is typed");
        press(&mut h, Key::Escape);
        assert!(shows(&h, label, before), "Escape puts the old {label} back: {before}, not {}", value(&h, label));
        assert!(!h.ctx.text_edit_focused(), "and {label} gives the keyboard up");
        assert!(h.state().session.active().expect("a document").doc.selection.is_some(), "{label}: the selection stays");
        tap(&mut h, Key::H, Modifiers::NONE);
        assert_eq!(h.state().ui.tool, Tool::Hand, "{tool:?}: H picks the Hand after Escape in {label}");
    }
}

/// Feather steps with the arrows as it does with typing: Escape goes back to the value the field was clicked with.
#[test]
fn escape_in_feather_takes_back_its_arrow_steps() {
    let mut h = app(Tool::RectMarquee);
    h.state_mut().ui.tool_options.feather = 5.0;
    h.run_steps(2);
    let at = field(&h, "Feather").rect().center();
    click(&mut h, at, Modifiers::NONE);
    press(&mut h, Key::ArrowUp);
    press(&mut h, Key::ArrowUp);
    assert!(value(&h, "Feather") > 5.0, "the arrows step the field");
    press(&mut h, Key::Escape);
    assert!(shows(&h, "Feather", 5.0), "Escape takes the steps back: {}", value(&h, "Feather"));
}

/// With nothing typed the Escape went on to the app, which dropped the selection.
#[test]
fn escape_in_an_untouched_field_only_leaves_the_field() {
    let mut h = app(Tool::RectMarquee);
    h.state_mut().run("select.all", json!({})).expect("a selection");
    h.run_steps(4);
    let at = field(&h, "Feather").rect().center();
    click(&mut h, at, Modifiers::NONE);
    press(&mut h, Key::Escape);
    let selected = |h: &H| h.state().session.active().expect("a document").doc.selection.is_some();
    assert!(!h.ctx.text_edit_focused() && selected(&h), "the first Escape leaves the field");
    press(&mut h, Key::Escape);
    assert!(!selected(&h), "the next is the picture's");
}

/// In a dialog the keys are the dialog's: Escape cancels it, with one press, whatever was typed.
#[test]
fn escape_in_a_dialogs_field_still_cancels_the_dialog() {
    let mut h = app(Tool::Move);
    let steps = |h: &H| h.state().session.active().expect("a document").history.past_len();
    let before = steps(&h);
    crate::dialogs::open_command_dialog(h.state_mut(), "filter.blur.gaussianBlur", "Gaussian Blur").expect("the dialog opens");
    h.run_steps(6);
    type_into(&mut h, "Radius", "9");
    press(&mut h, Key::Escape);
    h.run_steps(6);
    assert!(!h.state().dialog_open(), "one Escape closes the dialog");
    assert_eq!(steps(&h), before, "and changes nothing");
}

/// Tab onto a dialog's check box, then Enter: it switched the box, and the dialog stayed open. Space switches it.
#[test]
fn enter_on_a_dialogs_check_box_presses_ok() {
    let mut h = app(Tool::Move);
    let steps = |h: &H| h.state().session.active().expect("a document").history.past_len();
    let before = steps(&h);
    crate::dialogs::open_command_dialog(h.state_mut(), "filter.blur.gaussianBlur", "Gaussian Blur").expect("the dialog opens");
    h.run_steps(6);
    let on = |h: &H| h.get_by_role_and_label(Role::CheckBox, "Preview").accesskit_node().toggled();
    let first = on(&h);
    h.get_by_role_and_label(Role::CheckBox, "Preview").focus();
    h.run_steps(3);
    press(&mut h, Key::Space);
    assert_ne!(on(&h), first, "Space switches the box");
    press(&mut h, Key::Enter);
    h.run_steps(30);
    assert!(!h.state().dialog_open(), "Enter presses OK");
    assert_eq!(steps(&h), before + 1, "and the filter is applied");
}

fn box_top(h: &H) -> f64 {
    h.state().ui.transform.as_ref().expect("Free Transform is open").session.quad()[0].y
}

/// The report: after a click on a layer row and Free Transform, an arrow picked another layer and ended the transform.
#[test]
fn free_transform_opened_after_a_click_on_a_layer_row_takes_the_arrows() {
    let mut h = app(Tool::Move);
    let (layer, corner_before) = (active_layer(&h), corner(&h));
    let at = row(&h, "Red").center();
    click(&mut h, at, Modifiers::NONE);
    let ctx = h.ctx.clone();
    crate::menus::invoke(h.state_mut(), &ctx, "edit.freeTransform", json!({})).expect("Free Transform opens");
    h.run_steps(8);
    let top = box_top(&h);
    press(&mut h, Key::ArrowDown);
    assert_eq!(active_layer(&h), layer, "the arrow picks no other layer");
    assert!(box_top(&h) > top, "it moves the box");

    // A click on the transformed layer's own row leaves the box open, and the arrows its.
    click(&mut h, at, Modifiers::NONE);
    let top = box_top(&h);
    press(&mut h, Key::ArrowDown);
    assert_eq!(active_layer(&h), layer);
    assert!(box_top(&h) > top, "an arrow after a click on the row moves the box too");
    press(&mut h, Key::Escape);
    assert!(h.state().ui.transform.is_none(), "Escape cancels the transform");
    assert_eq!(corner(&h), corner_before);
}

/// A number typed in Opacity and not entered, then Ctrl+T: the keyboard stayed in the field, so the arrows changed the
/// opacity of the layer under the box.
#[test]
fn free_transform_opened_from_a_field_takes_the_arrows() {
    let mut h = app(Tool::Move);
    type_into(&mut h, "Opacity", "30");
    tap(&mut h, Key::T, Modifiers::COMMAND);
    h.run_steps(8);
    assert!(!h.ctx.text_edit_focused(), "the field gives the keyboard up");
    let top = box_top(&h);
    press(&mut h, Key::ArrowDown);
    assert!(box_top(&h) > top, "the arrow moves the box");
    assert!(shows(&h, "Opacity", 30.0), "and the opacity stays as it was typed");
}

/// Enter in the brush picker of the options bar closes it, also while the flyout of an icon panel stays open, and the
/// keys after it are the picture's.
#[test]
fn enter_in_the_bars_brush_picker_closes_it_and_the_keys_are_the_pictures() {
    for flyout in [false, true] {
        let mut h = app(Tool::Brush);
        if flyout {
            let icon = "navigator".to_owned();
            crate::panel_docking::apply(h.state_mut(), vec![craft::behavior::dock::Action::set_iconic(icon, true)]).expect("an icon");
            crate::panel_docking::show_panel(h.state_mut(), "navigator", Some(true)).expect("its flyout");
            h.run_steps(6);
            assert!(h.state().ui.flyout.is_some(), "the flyout is open");
        }
        let picker = h.query_all_by_role(Role::ComboBox).find(|node| node.rect().center().y < 80.0 && node.rect().center().x < 300.0);
        let at = picker.expect("the bar's brush picker").rect().center();
        click(&mut h, at, Modifiers::NONE);
        h.run_steps(6);
        type_into(&mut h, "Size", "40");
        press(&mut h, Key::Enter);
        h.run_steps(6);
        let shown = |h: &H| h.query_all_by_role(Role::SpinButton).any(|node| node.accesskit_node().label().is_some_and(|name| name == "Size"));
        assert_eq!(h.state().session.tools.brush.size, 40.0, "flyout {flyout}: Enter enters the size");
        assert!(!shown(&h), "flyout {flyout}: and closes the picker");
        assert_eq!(h.state().ui.flyout.is_some(), flyout, "the flyout stays as it was");
        press(&mut h, Key::ArrowDown);
        assert!(!shown(&h), "flyout {flyout}: an arrow does not open it again");
        tap(&mut h, Key::V, Modifiers::NONE);
        assert_eq!(h.state().ui.tool, Tool::Move, "flyout {flyout}: V picks the Move tool");
        let (x, y) = corner(&h);
        press(&mut h, Key::ArrowDown);
        assert_eq!(corner(&h), (x, y + 1), "flyout {flyout}: and the arrow moves the layer");
    }
}

/// Every number field in the options bar of the tools takes a typed number back on Escape, and gives the keyboard up.
#[test]
fn escape_puts_the_old_value_back_in_every_number_field_of_the_bars() {
    let (mut tried, mut wrong) = (0, Vec::new());
    for tool in [
        Tool::Move,
        Tool::EllipseMarquee,
        Tool::Lasso,
        Tool::MagneticLasso,
        Tool::MagicWand,
        Tool::Crop,
        Tool::Brush,
        Tool::Pencil,
        Tool::ColorReplacement,
        Tool::CloneStamp,
        Tool::Eraser,
        Tool::BackgroundEraser,
        Tool::MagicEraser,
        Tool::Gradient,
        Tool::PaintBucket,
        Tool::Smudge,
        Tool::Dodge,
        Tool::Sponge,
        Tool::Type,
        Tool::Rectangle,
        Tool::Line,
        Tool::Pen,
    ] {
        let mut h = app(tool);
        let in_bar = |h: &H| -> Vec<String> {
            let fields = h.query_all_by_role(Role::SpinButton).filter(|node| node.rect().center().y < 80.0 && !node.accesskit_node().is_disabled());
            fields.filter_map(|node| node.accesskit_node().label()).map(|name| name.trim_end_matches(':').to_owned()).collect()
        };
        for label in in_bar(&h) {
            let before = field(&h, &label).accesskit_node().numeric_value();
            let at = field(&h, &label).rect().center();
            click(&mut h, at, Modifiers::NONE);
            if !h.ctx.text_edit_focused() {
                continue; // Scrolled out of the bar.
            }
            tried += 1;
            h.key_press_modifiers(Modifiers::COMMAND, Key::A);
            h.run_steps(2);
            h.event(Event::Text("7".into()));
            h.run_steps(3);
            press(&mut h, Key::Escape);
            let after = field(&h, &label).accesskit_node().numeric_value();
            let same = match (before, after) {
                (Some(before), Some(after)) => (before - after).abs() < 1e-3,
                (before, after) => before == after,
            };
            if !same || h.ctx.text_edit_focused() || h.state().dialog_open() {
                wrong.push(format!("{tool:?} {label}: {before:?} -> {after:?}, focused {}, dialog {}", h.ctx.text_edit_focused(), h.state().dialog_open()));
            }
        }
    }
    assert!(tried >= 15, "only {tried} fields took the keyboard");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
