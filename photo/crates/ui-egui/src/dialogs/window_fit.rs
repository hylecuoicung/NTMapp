//! Keeps a workspace's own window inside its screen: RAW Develop's and Vanishing Point's.
//!
//! The framework opens such a window with the main window's content size as its inner size and, on a later open, fits
//! the saved inner size to the screen's work area. Neither counts the system's title bar and borders the window has
//! (`WindowChrome::Native`), so beside a maximized main window the window is taller and wider than the work area. On
//! Windows nothing pulls it back: the footer (OK, Open, Done, Cancel) lies under the taskbar and the settings' scroll
//! bar past the right edge, with no way to scroll to either.
//!
//! The workspace's source notes the window that shows it ([`seen`], from the workspace's own pass); its result pump
//! ([`run`], once a frame) moves a window that sticks out of its screen's work area into it. A window is placed when it
//! opens and left alone from then on: where it goes afterwards is the user's choice.

use craft::behavior::Monitor;
use craft::host::target::WindowState;
use craft::ui::runtime::windows::WindowHost;
use egui::{Context, Id, Rect, ViewportId, pos2};

/// Points a side may hang over the work area and still count as inside: a window Windows snapped to an edge overhangs
/// by its unseen resize borders, and that place is the user's.
const SLACK: f32 = 10.0;

/// Times a window is sent into its screen before its place is left as it is: the first reports after a move can
/// still be of the old place.
const TRIES: u8 = 3;

/// The window showing the workspace, and how far its placing has got.
#[derive(Clone, Copy, Default, PartialEq)]
struct Fit {
    viewport: Option<ViewportId>,
    /// The window lay inside its screen, or was sent there [`TRIES`] times.
    settled: bool,
    moves: u8,
}

/// Where the note of `workspace` (its dialog key) is kept.
fn slot(workspace: &str) -> Id {
    Id::unique(("photocraft.ownWindowFit", workspace))
}

/// Notes the window of the running pass as the one that shows `workspace`. Its source calls it from the calls the
/// workspace makes while it draws.
pub(crate) fn seen(ctx: &Context, workspace: &str) {
    // Read before the data lock: both lock the context.
    let viewport = ctx.viewport_id();
    // In the main window (no OS windows, or a full-screen main window) the workspace fills it: nothing to place. The
    // app's own reads of the source run there too, and must not take the window's place in the note.
    if viewport == ViewportId::ROOT {
        return;
    }
    ctx.data_mut(|data| {
        let fit = data.get_temp_mut_or_default::<Fit>(slot(workspace));
        if fit.viewport != Some(viewport) {
            *fit = Fit { viewport: Some(viewport), ..Fit::default() };
        }
    });
}

/// Once a frame: while `workspace` is `open` in a window of its own, that window is moved into its screen's work area
/// if it sticks out of it. A closed workspace forgets the window, so the next open is placed again.
pub(crate) fn run(ctx: &Context, workspace: &str, open: bool) {
    let slot = slot(workspace);
    let Some(mut fit) = ctx.data(|data| data.get_temp::<Fit>(slot)) else { return };
    if !open {
        ctx.data_mut(|data| data.remove_temp::<Fit>(slot));
        return;
    }
    let Some(viewport) = fit.viewport.filter(|_| !fit.settled) else { return };
    let host = WindowHost::of(ctx);
    let Some(facts) = host.facts(viewport) else { return };
    let before = fit;
    if facts.state == WindowState::Normal {
        let monitors = host.monitors();
        let (Some(outer), Some(scale)) = (facts.outer, facts.scale.or_else(|| host.monitor_of(viewport).map(|monitor| monitor.scale))) else { return };
        // The window's rects are in its points at the interface zoom.
        let scale = scale * ctx.zoom_factor();
        let Some(work) = work_area(&monitors, outer, scale) else { return };
        match fitted(outer, work) {
            Some(place) if fit.moves < TRIES => {
                host.set_outer(viewport, place);
                fit.moves += 1;
                ctx.request_repaint();
            }
            _ => fit.settled = true,
        }
    } else if facts.state != WindowState::Minimized {
        // Maximized or full screen: the system fits it.
        fit.settled = true;
    }
    if fit != before {
        ctx.data_mut(|data| data.insert_temp(slot, fit));
    }
}

/// The work area of the monitor showing most of the window at `outer`, in the window's points (`scale` physical
/// pixels each). `None` where the platform lists no monitor.
fn work_area(monitors: &[Monitor], outer: Rect, scale: f32) -> Option<Rect> {
    let outer_px = Rect::from_min_max((outer.min.to_vec2() * scale).to_pos2(), (outer.max.to_vec2() * scale).to_pos2());
    craft::behavior::placement::monitor_of(monitors, outer_px).map(|monitor| monitor.work_points_at(scale))
}

/// Where a window at `outer` goes to lie inside `work`: no larger than it, and moved the least. `None` when it lies
/// inside already, give or take [`SLACK`].
fn fitted(outer: Rect, work: Rect) -> Option<Rect> {
    let sound = |rect: Rect| rect.is_finite() && rect.width() > 0.0 && rect.height() > 0.0;
    if !sound(outer) || !sound(work) || work.expand(SLACK).contains_rect(outer) {
        return None;
    }
    let size = outer.size().min(work.size());
    // NTMapp: rounding on a scaled screen can leave it a hair before `work.min`, which `clamp` answers with a panic.
    let room = (work.max - size).max(work.min);
    Some(Rect::from_min_size(pos2(outer.min.x.clamp(work.min.x, room.x), outer.min.y.clamp(work.min.y, room.y)), size))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use craft::behavior::MonitorKey;
    use craft::window::system::FakeSystem;
    use egui::{Pos2, Vec2, ViewportCommand, ViewportIdMap, ViewportInfo, vec2};
    use serde_json::json;

    use super::*;
    use crate::PhotocraftApp;

    /// A window with the system's title bar and borders: its outer corner and its inner size.
    #[derive(Clone, Copy)]
    struct Framed {
        corner: Pos2,
        inner: Vec2,
        /// The outer rect it opened at.
        opened: Rect,
    }

    const BORDER: f32 = 8.0;
    const TITLE_BAR: f32 = 31.0;

    impl Framed {
        fn outer(self) -> Rect {
            Rect::from_min_size(self.corner, self.inner + vec2(2.0 * BORDER, TITLE_BAR + BORDER))
        }

        fn info(self) -> ViewportInfo {
            ViewportInfo {
                inner_rect: Some(Rect::from_min_size(self.corner + vec2(BORDER, TITLE_BAR), self.inner)),
                outer_rect: Some(self.outer()),
                focused: Some(true),
                native_pixels_per_point: Some(1.0),
                minimized: Some(false),
                maximized: Some(false),
                fullscreen: Some(false),
                ..Default::default()
            }
        }

        fn obey(&mut self, commands: &[ViewportCommand]) {
            for command in commands {
                match command {
                    ViewportCommand::InnerSize(size) => self.inner = *size,
                    ViewportCommand::OuterPosition(at) => self.corner = *at,
                    _ => {}
                }
            }
        }
    }

    type Windows = Rc<RefCell<ViewportIdMap<Framed>>>;

    /// Child windows that open where and as large as they are asked to, with a frame around that, report where they
    /// stand and obey the size and position commands sent to them: what Windows does.
    fn framed_windows() -> Windows {
        let windows: Windows = Rc::default();
        let shared = Rc::clone(&windows);
        egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
            let id = viewport.ids.this;
            let root = ctx.input(|input| input.viewport().clone());
            let (size, viewports) = {
                let mut all = shared.borrow_mut();
                all.entry(id).or_insert_with(|| {
                    let mut framed = Framed {
                        corner: viewport.builder.position.unwrap_or(Pos2::ZERO),
                        inner: viewport.builder.inner_size.unwrap_or(vec2(500.0, 400.0)),
                        opened: Rect::NOTHING,
                    };
                    framed.opened = framed.outer();
                    framed
                });
                let mut viewports: ViewportIdMap<ViewportInfo> = all.iter().map(|(&window, framed)| (window, framed.info())).collect();
                viewports.insert(ViewportId::ROOT, root);
                (all[&id].inner, viewports)
            };
            let input = egui::RawInput { viewport_id: id, viewports, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
            output.textures_delta.clear();
            for (window, out) in &output.viewport_output {
                if let Some(framed) = shared.borrow_mut().get_mut(window) {
                    framed.obey(&out.commands);
                }
            }
        });
        windows
    }

    /// One frame of the app in a maximized main window that fills `work`.
    fn pass(app: &mut PhotocraftApp, ctx: &Context, windows: &Windows, work: Rect) {
        use eframe::App as _;
        let mut viewports: ViewportIdMap<ViewportInfo> = windows.borrow().iter().map(|(&window, framed)| (window, framed.info())).collect();
        viewports.insert(
            ViewportId::ROOT,
            ViewportInfo {
                inner_rect: Some(work),
                outer_rect: Some(work),
                focused: Some(false),
                native_pixels_per_point: Some(1.0),
                minimized: Some(false),
                maximized: Some(true),
                fullscreen: Some(false),
                ..Default::default()
            },
        );
        let screen = Rect::from_min_size(Pos2::ZERO, work.size());
        let mut input = egui::RawInput { viewport_id: ViewportId::ROOT, screen_rect: Some(screen), viewports, focused: true, ..Default::default() };
        app.raw_input_hook(ctx, &mut input);
        let mut frame = eframe::Frame::_new_kittest();
        let mut output = ctx.run_ui(input, |ui| {
            app.logic(ui.ctx(), &mut frame);
            app.ui(ui, &mut frame);
        });
        output.textures_delta.clear();
        for (window, out) in &output.viewport_output {
            if let Some(framed) = windows.borrow_mut().get_mut(window) {
                framed.obey(&out.commands);
            }
        }
    }

    #[test]
    fn raw_develop_beside_a_maximized_main_window_ends_up_inside_the_work_area() {
        opens_inside_the_work_area("filter.cameraRaw");
    }

    #[test]
    fn vanishing_point_beside_a_maximized_main_window_ends_up_inside_the_work_area() {
        opens_inside_the_work_area("filter.vanishingPoint");
    }

    /// `command` opens its workspace from a maximized main window on a laptop screen with a taskbar.
    fn opens_inside_the_work_area(command: &str) {
        let work = laptop();
        let ctx = Context::default();
        let system = FakeSystem::new();
        system.set_monitors(vec![Monitor::new(MonitorKey::new("laptop", [1366, 768]), [0, 0], [1366, 768], 1.0).with_work_px([0, 0], [1366, 728])]);
        let spec = craft::ui::runtime::InstallSpec::new(craft::host::target::ShellInfo::default(), Arc::new(system));
        craft::ui::runtime::install(&ctx, spec).expect("a fresh context takes the runtime");
        PhotocraftApp::setup_context(&ctx, Default::default());
        ctx.set_embed_viewports(false);
        let mut session = photocraft_engine::Session::new();
        session.execute("file.new", json!({"width": 64, "height": 48})).unwrap();
        let mut app = PhotocraftApp::with_context(ctx.clone(), session, Default::default());
        let windows = framed_windows();
        for _ in 0..3 {
            pass(&mut app, &ctx, &windows, work);
        }
        crate::menus::invoke(&mut app, &ctx, command, json!({})).unwrap();
        for _ in 0..12 {
            pass(&mut app, &ctx, &windows, work);
        }
        let window = *windows.borrow().values().next().unwrap_or_else(|| panic!("{command} opened a window of its own"));
        let (opened, now) = (window.opened, window.outer());
        assert!(work.contains_rect(now), "{command}: the window, footer and scroll bar included, lies on the screen: opened at {opened:?}, now {now:?}");
    }

    /// NTMapp: the report (photocraft#23489): Preferences left on a second screen that is gone since then opened there
    /// again, out of sight, with the main window waiting for it.
    #[test]
    fn preferences_left_on_a_screen_that_is_gone_open_on_the_one_that_is_there() {
        let work = laptop();
        let folder = tempfile::tempdir().expect("a settings folder");
        let mut store = craft::window::restore::Store::at(&folder.path().join(craft::window::restore::FILE_NAME));
        let mut left = craft::behavior::placement::Placement::new([900.0, 600.0], 1.0);
        left.normal.pos = [2400.0, 300.0];
        left.position_px = Some([2400, 300]);
        left.monitor = Some(MonitorKey::new("Second", [1920, 1080]));
        store.set("photocraft.preferences", &left);
        let ctx = Context::default();
        let system = FakeSystem::new();
        system.set_monitors(vec![Monitor::new(MonitorKey::new("laptop", [1366, 768]), [0, 0], [1366, 768], 1.0).with_work_px([0, 0], [1366, 728])]);
        let spec = craft::ui::runtime::InstallSpec::new(craft::host::target::ShellInfo::default(), Arc::new(system));
        craft::ui::runtime::install(&ctx, spec.placement(Arc::new(std::sync::Mutex::new(store)))).expect("a fresh context takes the runtime");
        PhotocraftApp::setup_context(&ctx, Default::default());
        ctx.set_embed_viewports(false);
        let mut app = PhotocraftApp::with_context(ctx.clone(), photocraft_engine::Session::new(), Default::default());
        let windows = framed_windows();
        for _ in 0..3 {
            pass(&mut app, &ctx, &windows, work);
        }
        crate::menus::invoke(&mut app, &ctx, "edit.preferences.general", json!({})).unwrap();
        for _ in 0..6 {
            pass(&mut app, &ctx, &windows, work);
        }
        let window = *windows.borrow().values().next().expect("Preferences opened a window of its own");
        let now = window.outer();
        // The title bar, to drag it by, and OK and Cancel at the right are on the screen.
        assert!(work.contains(now.min + vec2(BORDER, BORDER)) && work.contains(now.right_top() + vec2(-2.0 * BORDER, BORDER)), "{now:?} lies on {work:?}");
        assert!(work.contains(now.center()), "{now:?} lies on {work:?}");
    }

    /// A 1366 × 768 screen whose taskbar takes the bottom 40 pixels.
    fn laptop() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(1366.0, 728.0))
    }

    #[test]
    fn a_window_as_large_as_the_work_area_plus_its_title_bar_is_brought_inside() {
        let work = laptop();
        // The inner size of a maximized main window, with a title bar above and borders around it.
        let outer = Rect::from_min_size(work.min, work.size() + vec2(16.0, 39.0));
        let place = fitted(outer, work).expect("the window sticks out under the taskbar");
        assert!(work.contains_rect(place), "the whole window, footer included, is on the screen: {place:?}");
        assert!(place.height() < outer.height() && place.width() < outer.width(), "it shrank to fit");
    }

    #[test]
    fn a_window_that_fits_but_hangs_off_an_edge_is_moved_not_resized() {
        let work = laptop();
        let outer = Rect::from_min_size(pos2(900.0, 300.0), vec2(800.0, 600.0));
        let place = fitted(outer, work).expect("the window hangs off the right and the bottom");
        assert_eq!(place.size(), outer.size(), "its size is kept");
        assert!(work.contains_rect(place));
    }

    #[test]
    fn a_window_inside_the_work_area_is_left_alone() {
        assert_eq!(fitted(Rect::from_min_size(pos2(100.0, 50.0), vec2(900.0, 600.0)), laptop()), None);
    }

    #[test]
    fn a_snapped_window_keeps_its_place() {
        // Windows snaps a window with its unseen borders outside the work area.
        let work = laptop();
        let snapped = Rect::from_min_max(pos2(-7.0, 0.0), pos2(690.0, work.max.y + 7.0));
        assert_eq!(fitted(snapped, work), None);
    }

    // NTMapp: the app closed when such a window opened on a scaled screen whose work area starts beside a whole point.
    #[test]
    fn a_window_larger_than_a_scaled_screen_beside_the_main_one_is_brought_inside() {
        for scale in [1.25_f32, 1.5, 1.75] {
            // A second screen a little lower or higher than the main one, and a taskbar on its left.
            for (x, y) in [(0, 1), (0, -108), (1, 0), (1920, 1), (-1920, 37), (1367, -211), (62, 0)] {
                let screen = Monitor::new(MonitorKey::new("Second", [1920, 1080]), [x, y], [1920, 1080], scale).with_work_px([x, y], [1920, 1040]);
                let corner = pos2(x as f32 / scale, y as f32 / scale);
                let outer = Rect::from_min_size(corner, vec2(1920.0, 1040.0) / scale + vec2(16.0, 39.0));
                let work = work_area(&[screen], outer, scale).expect("the screen shows the window");
                let place = fitted(outer, work).expect("the window sticks out of the screen");
                assert!(work.expand(0.01).contains_rect(place), "at {scale} from {x}, {y}: {place:?} lies in {work:?}");
            }
        }
    }

    #[test]
    fn the_work_area_is_that_of_the_screen_showing_most_of_the_window() {
        let key = |name: &str, size: [u32; 2]| MonitorKey::new(name, size);
        let left = Monitor::new(key("Left", [1920, 1080]), [0, 0], [1920, 1080], 1.0).with_work_px([0, 0], [1920, 1040]);
        // A 150 % screen to the right, its taskbar 60 pixels high.
        let right = Monitor::new(key("Right", [1920, 1080]), [1920, 0], [1920, 1080], 1.5).with_work_px([1920, 0], [1920, 1020]);
        let monitors = [left, right];
        // Mostly on the right screen, in points of a 150 % window.
        let outer = Rect::from_min_size(pos2(1300.0, 0.0), vec2(1000.0, 720.0));
        let work = work_area(&monitors, outer, 1.5).expect("a monitor shows the window");
        assert_eq!(work, Rect::from_min_size(pos2(1280.0, 0.0), vec2(1280.0, 680.0)));
        assert!(fitted(outer, work).is_some_and(|place| work.contains_rect(place)), "720 points do not fit in 680");
        assert_eq!(work_area(&[], outer, 1.5), None, "no monitors, nothing to fit to");
    }
}
