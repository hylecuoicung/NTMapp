//! NTMapp: Save for Web on a small laptop (craft-libs #7978, in `vendor/craft-ui-patterns`). The zoom field says the scale
//! the fitted pictures have, so that + and − go on from there; and the line with the file's size is in view without
//! scrolling.

use craft::ui::dialog::StackDialog as _;
use craft::ui::patterns::form_dialogs::HostedSaveForWeb;
use craft::ui::runtime::windows::WindowHost;
use egui::ViewportId;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use super::*;

type App = Harness<'static, Box<PhotocraftApp>>;

const TITLE: &str = "Save for Web (Legacy)";

/// The content of the app's maximized window on a 1366 × 768 laptop, in points, at 100 % and at 125 %.
const SCREENS: [([f32; 2], f32); 2] = [([1366.0, 700.0], 1.0), ([1093.0, 560.0], 1.25)];

/// The app with Save for Web open over a picture of 2400 × 1600 pixels, once the file's size is known.
fn opened((points, scale): ([f32; 2], f32)) -> App {
    let mut app = PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
    app.run("file.new", json!({"width": 2400, "height": 1600, "background": "white"})).unwrap();
    let ctx = app.ctx().clone();
    let mut h = Harness::builder()
        .with_context(ctx.clone())
        .with_size(egui::Vec2::from(points))
        .with_pixels_per_point(scale)
        .with_max_steps(64)
        .build_eframe(move |_cc| app);
    h.run_steps(4);
    crate::menus::invoke(h.state_mut(), &ctx, "file.export.saveForWebLegacy", json!({})).unwrap();
    let started = std::time::Instant::now();
    while size_line_in_view(&h).is_none() {
        assert!(started.elapsed().as_secs() < 60, "{points:?}: the line with the file's size is not shown");
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.run_steps(1);
    }
    h.run_steps(10);
    h
}

/// Whether all of the line under the encoded picture, "3 sec @ 56.6 Kbps", is in view; `None` before it is there.
fn size_line_in_view(h: &App) -> Option<bool> {
    let dialog = h.query_by_role_and_label(Role::Dialog, TITLE)?;
    let line = dialog.query_all_by_label_contains("sec @ ").find(|node| node.accesskit_node().role() == Role::Label)?;
    // The system gets each part cut to what is in view of it; the library keeps where the parts are laid out.
    let (id, shown) = (line.accesskit_node().locate().0, line.accesskit_node().raw_bounds()?);
    let tree = WindowHost::of(&h.ctx).access_tree(ViewportId::ROOT)?;
    let laid = tree.update().nodes.iter().find(|(node, _)| *node == id)?.1.bounds()?;
    Some(laid.height() > 1.0 && shown.height() > laid.height() - 1.0 && shown.width() > laid.width() - 1.0)
}

/// The per cent in the dialog's own zoom field; the document window under it has one too.
fn zoom_field(h: &App) -> f32 {
    let dialog = h.get_by_role_and_label(Role::Dialog, TITLE);
    let text = dialog.get_by_role_and_label(Role::SpinButton, "Zoom").accesskit_node().value().expect("the field has a number");
    text.trim_end_matches(['%', ' ']).parse().unwrap_or_else(|_| panic!("{text:?} is not a number"))
}

/// The scale the pictures are shown at once it is not the fitted one, in per cent.
fn chosen_zoom(h: &App) -> Option<f64> {
    let dialog = h.state().framework.dialogs.get::<HostedSaveForWeb>().expect("the dialog is open");
    dialog.json_fields().expect("its fields")["zoom"].as_f64().map(|scale| scale * 100.0)
}

fn button_is_on(h: &App, name: &str) -> bool {
    !h.get_by_role_and_label(Role::Dialog, TITLE).get_by_role_and_label(Role::Button, name).accesskit_node().is_disabled()
}

#[test]
fn the_zoom_field_says_the_scale_of_the_fitted_pictures() {
    for screen in SCREENS {
        let mut h = opened(screen);
        let fitted = zoom_field(&h);
        // 2400 pixels across a pane that is 200 to 600 pixels wide.
        assert!((8.0..=25.0).contains(&fitted), "{screen:?}: the field says {fitted} %");
        for _ in 0..6 {
            h.run_steps(1);
            assert_eq!(zoom_field(&h), fitted, "{screen:?}: the number changes though nothing was done");
        }
        assert_eq!(chosen_zoom(&h), None, "{screen:?}: the pictures are fitted");
        assert!(button_is_on(&h, "Zoom out") && button_is_on(&h, "Zoom in"), "{screen:?}: both directions are possible");
    }
}

#[test]
fn plus_and_minus_go_on_from_the_fitted_scale() {
    for screen in SCREENS {
        for (name, least, most) in [("Zoom in", 1.0, 2.5), ("Zoom out", 0.4, 1.0)] {
            let mut h = opened(screen);
            let fitted = zoom_field(&h);
            h.get_by_role_and_label(Role::Dialog, TITLE).get_by_role_and_label(Role::Button, name).click();
            h.run_steps(4);
            let now = zoom_field(&h);
            assert!(now != fitted && (least..=most).contains(&(now / fitted)), "{screen:?}: {name} went from {fitted} % to {now} %");
            let shown = chosen_zoom(&h).expect("the pictures have a scale of their own now");
            assert!((shown - f64::from(now)).abs() < 0.01, "{screen:?}: the field says {now} %, the pictures are at {shown} %");
        }
    }
}

#[test]
fn the_size_of_the_file_is_in_view_on_a_small_screen() {
    for screen in SCREENS {
        let h = opened(screen);
        assert_eq!(size_line_in_view(&h), Some(true), "{screen:?}: the line with the file's size has to be scrolled to");
    }
}
