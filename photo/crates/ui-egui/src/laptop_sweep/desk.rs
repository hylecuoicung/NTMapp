//! The app on a laptop: a maximized main window of one [`Screen`]'s size, the windows of their own some dialogs open
//! (with the title bar and borders Windows puts around them), and a person's mouse and keyboard, frame by frame.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use craft::host::ScriptedFiles;
use craft::print::Printer;
use craft::ui::dialog::DialogId;
use craft::ui::runtime::overlay;
use craft::ui::runtime::windows::WindowHost;
use craft::window::system::FakeSystem;
use eframe::egui_wgpu::RenderState;
use egui::accesskit::{Action, ActionRequest, NodeId, TreeId, TreeUpdate};
use egui::emath::TSTransform;
use egui::epaint::ClippedShape;
use egui::{Color32, Event, Id, Key, Modifiers, Order, PointerButton, Pos2, Rect, Shape, TexturesDelta, Vec2, vec2};
use egui::{ViewportCommand, ViewportId, ViewportIdMap, ViewportInfo};
use egui_kittest::{Harness, HarnessBuilder};
use photocraft_doc::{Document, LayerId};
use photocraft_engine::Session;
use photocraft_engine::print_cmds::{PrintExt as _, Spooler};

use super::Screen;
use super::look::{Look, Text, rect, texts};
use super::names::{self, Originals};
use super::report::Report;
use super::scenes::{Copies, Scene};
use crate::PhotocraftApp;

pub(super) type App = Harness<'static, Box<PhotocraftApp>>;

/// Frames a change of the interface may take to come to rest before it is looked at as it is.
const REST: usize = 9;

/// The borders and the title bar Windows draws around a window's content, in points.
const BORDER: f32 = 8.0;
const TITLE_BAR: f32 = 31.0;

/// A window a dialog opened for itself.
struct Framed {
    /// Larger than that of every window opened before it.
    number: usize,
    corner: Pos2,
    inner: Vec2,
    least: Vec2,
    decorated: bool,
    /// Physical pixels per point.
    scale: f32,
    /// What it gets as input in its next pass.
    events: Vec<Event>,
    /// Where the platform was told its nodes are, clips applied.
    shown: HashMap<NodeId, Rect>,
    /// What it painted.
    painted: Vec<ClippedShape>,
    /// The menus, lists and boxes that are open over it.
    popups: Vec<(Id, Rect)>,
    /// The running frame showed it.
    alive: bool,
}

impl Framed {
    fn frame(&self) -> (Vec2, Vec2) {
        if self.decorated { (vec2(BORDER, TITLE_BAR), vec2(BORDER, BORDER)) } else { (Vec2::ZERO, Vec2::ZERO) }
    }

    fn outer(&self) -> Rect {
        let (before, after) = self.frame();
        Rect::from_min_size(self.corner, before + self.inner + after)
    }

    /// What the system tells of the window; `focused` when it has the keyboard.
    fn info(&self, focused: bool) -> ViewportInfo {
        ViewportInfo {
            inner_rect: Some(Rect::from_min_size(self.corner + self.frame().0, self.inner)),
            outer_rect: Some(self.outer()),
            focused: Some(focused),
            native_pixels_per_point: Some(self.scale),
            minimized: Some(false),
            maximized: Some(false),
            fullscreen: Some(false),
            ..Default::default()
        }
    }

    fn obey(&mut self, commands: &[ViewportCommand]) {
        for command in commands {
            match command {
                ViewportCommand::InnerSize(size) => self.inner = size.max(self.least),
                ViewportCommand::MinInnerSize(size) => {
                    self.least = *size;
                    self.inner = self.inner.max(*size);
                }
                ViewportCommand::OuterPosition(at) => self.corner = *at,
                ViewportCommand::Decorations(on) => self.decorated = *on,
                _ => {}
            }
        }
    }
}

type Windows = Rc<RefCell<ViewportIdMap<Framed>>>;

/// Which window has the keyboard, as on a desktop: the one that opened or was clicked last, or that the app asked to have
/// in front. When it closes, the window that had the keyboard before it has it again.
#[derive(Clone, Default)]
struct Keyboard {
    /// The windows that had it, the one that has it last.
    had: Rc<RefCell<Vec<ViewportId>>>,
    /// The windows it was taken from that were not told yet.
    left: Rc<RefCell<Vec<ViewportId>>>,
}

impl Keyboard {
    /// The window that has it.
    fn window(&self) -> ViewportId {
        self.had.borrow().last().copied().unwrap_or(ViewportId::ROOT)
    }

    fn is_on(&self, window: ViewportId) -> bool {
        self.window() == window
    }

    fn give(&self, to: ViewportId) {
        let from = self.window();
        let (mut had, mut left) = (self.had.borrow_mut(), self.left.borrow_mut());
        if from != to {
            left.push(from);
        }
        left.retain(|&window| window != to);
        had.retain(|&window| window != to);
        had.push(to);
    }

    /// Of the windows dialogs opened, only `open` are left.
    fn keep(&self, open: &ViewportIdMap<Framed>) {
        for windows in [&self.had, &self.left] {
            windows.borrow_mut().retain(|window| *window == ViewportId::ROOT || open.contains_key(window));
        }
    }

    /// What the system tells `window` once when the keyboard was taken from it: a key it saw go down comes up elsewhere.
    fn taken(&self, window: ViewportId) -> Option<Event> {
        let mut left = self.left.borrow_mut();
        let told = left.contains(&window);
        left.retain(|&other| other != window);
        told.then_some(Event::WindowFocused(false))
    }
}

/// The device the pictures are drawn with, once the app has one.
type Device = Rc<RefCell<Option<RenderState>>>;

/// Where [`Desk::frame`] notes which window the running frame gives its input.
fn given_input() -> Id {
    Id::unique("laptop sweep: the window with the input")
}

/// The menus, lists and boxes that are open over the window `ctx` runs a pass of, or over the main window between passes.
fn popups(ctx: &egui::Context) -> Vec<(Id, Rect)> {
    overlay::open_popups(ctx).into_iter().map(|(id, _, own)| (id, own)).collect()
}

/// The bounds `update` tells the platform, by node.
fn told(update: &TreeUpdate) -> HashMap<NodeId, Rect> {
    update.nodes.iter().filter_map(|(id, node)| Some((*id, rect(node.bounds()?)))).collect()
}

/// Takes over the textures a child window's pass made: the harness sees only the main window's.
fn hand_over(device: &RenderState, textures: &mut TexturesDelta) {
    let mut renderer = device.renderer.write();
    for (id, images) in textures.set.drain() {
        for image in images {
            renderer.update_texture(&device.device, &device.queue, id, &image);
        }
    }
    for id in textures.free.drain() {
        renderer.free_texture(&id);
    }
}

/// Paints `window` into the main window's picture, where it stands on the screen; `origin` is the corner of the main
/// window's content.
fn paint_over(ctx: &egui::Context, origin: Pos2, window: &Framed) {
    let mut shapes = window.painted.clone();
    for shape in &mut shapes {
        shape.transform(TSTransform::from_translation(window.corner + window.frame().0 - origin));
    }
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Debug, Id::unique("laptop sweep: a window of its own")));
    painter.rect_filled(window.outer().translate(-origin.to_vec2()), 0.0, Color32::from_gray(90));
    painter.add(Shape::PaintChunk(shapes.into()));
}

/// Opens child windows where and as large as they are asked to be, framed, and keeps what each shows: what Windows does.
/// With a `device` they are painted into the main window's picture.
fn framed_windows(device: Device, keyboard: Keyboard) -> Windows {
    let windows: Windows = Rc::default();
    let shared = Rc::clone(&windows);
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
        let id = viewport.ids.this;
        let mut root = ctx.input(|input| input.viewport().clone());
        let origin = root.inner_rect.map_or(Pos2::ZERO, |inner| inner.min);
        let (size, viewports, events) = {
            let mut all = shared.borrow_mut();
            let number = all.values().map(|window| window.number + 1).max().unwrap_or(0);
            let window = all.entry(id).or_insert_with(|| {
                if viewport.builder.active != Some(false) {
                    keyboard.give(id);
                }
                Framed {
                    number,
                    corner: viewport.builder.position.unwrap_or(Pos2::ZERO),
                    inner: viewport.builder.inner_size.unwrap_or(vec2(500.0, 400.0)),
                    least: viewport.builder.min_inner_size.unwrap_or(Vec2::ZERO),
                    decorated: viewport.builder.decorations.unwrap_or(true),
                    scale: root.native_pixels_per_point.unwrap_or(1.0),
                    events: Vec::new(),
                    shown: HashMap::new(),
                    painted: Vec::new(),
                    popups: Vec::new(),
                    alive: true,
                }
            });
            window.alive = true;
            let given = std::mem::take(&mut window.events);
            let (size, events) = (window.inner, keyboard.taken(id).into_iter().chain(given).collect());
            let mut viewports: ViewportIdMap<ViewportInfo> = all.iter().map(|(&window, framed)| (window, framed.info(keyboard.is_on(window)))).collect();
            root.focused = Some(keyboard.is_on(ViewportId::ROOT));
            viewports.insert(ViewportId::ROOT, root);
            (size, viewports, events)
        };
        let input = egui::RawInput {
            viewport_id: id,
            viewports,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            focused: keyboard.is_on(id),
            ..Default::default()
        };
        let mut open = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            (viewport.viewport_ui_cb)(ui);
            open = popups(ui.ctx());
        });
        let mut all = shared.borrow_mut();
        if let Some(window) = all.get_mut(&id) {
            window.painted = std::mem::take(&mut output.shapes);
            window.popups = open;
            if let Some(update) = &output.platform_output.accesskit_update {
                window.shown = told(update);
            }
            if let Some(device) = device.borrow().as_ref() {
                hand_over(device, &mut output.textures_delta);
                paint_over(ctx, origin, window);
            }
        }
        output.textures_delta.clear();
        obey(&mut all, &keyboard, &output);
    });
    windows
}

/// Does what `output` asks of the windows.
fn obey(windows: &mut ViewportIdMap<Framed>, keyboard: &Keyboard, output: &egui::FullOutput) {
    for (id, out) in &output.viewport_output {
        match windows.get_mut(id) {
            Some(window) => window.obey(&out.commands),
            None if *id == ViewportId::ROOT => {}
            None => continue,
        }
        if out.commands.contains(&ViewportCommand::Focus) {
            keyboard.give(*id);
        }
    }
}

/// The dialog in front.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Front {
    /// One of the dialog host's.
    Hosted(DialogId),
    /// Edit ▸ Find and Replace Text.
    FindReplace,
    /// Edit ▸ Keyboard Shortcuts and Edit ▸ Menus.
    Shortcuts,
    /// The command search.
    Palette,
}

/// What a cancelled dialog must leave as it was.
#[derive(Clone, PartialEq)]
pub(super) struct Kept {
    documents: usize,
    active: Option<usize>,
    document: Option<Arc<Document>>,
    /// Steps Undo has, and entries the History panel lists.
    steps: (usize, usize),
    layer: Option<LayerId>,
    /// A crop, a transform or the like is open over the canvas. No [`difference`](Self::difference): the note some
    /// commands show over the box they open is answered without closing the box.
    pending: bool,
}

impl Kept {
    /// What of `self` is different in `now`, in words.
    pub(super) fn difference(&self, now: &Kept) -> Option<&'static str> {
        if self.documents != now.documents || self.active != now.active {
            Some("another document is open or in front")
        } else if self.steps != now.steps {
            Some("the history has other steps")
        } else if self.document != now.document {
            Some("the document changed")
        } else if self.layer != now.layer {
            Some("another layer is active")
        } else {
            None
        }
    }
}

pub(super) struct Desk {
    pub(super) app: App,
    windows: Windows,
    keyboard: Keyboard,
    device: Device,
    system: Arc<FakeSystem>,
    /// The system's own file windows: asked for, never shown, always cancelled.
    pub(super) files: Arc<ScriptedFiles>,
    /// Links handed to the browser.
    links: Rc<Cell<usize>>,
    pub(super) screen: Screen,
    /// Frames run so far.
    pub(super) frames: usize,
    /// The documents of the scenes staged so far.
    copies: HashMap<&'static str, Copies>,
    /// The texts looked at so far that do not give the product's name.
    originals: RefCell<Originals>,
    /// The first part that went on moving when a window was to come to rest.
    restless: RefCell<Option<String>>,
}

fn services(files: &Arc<ScriptedFiles>, links: &Rc<Cell<usize>>) -> crate::Services {
    let opened = Rc::clone(links);
    crate::Services {
        files: Some(files.clone()),
        import: Some(Box::new(|name, bytes, options| {
            photocraft_io::import_with_options(name, bytes, options).map(|read| (read.document, read.warnings)).map_err(|error| error.to_string())
        })),
        export: Some(Box::new(|_, _, _| Ok((b"file".to_vec(), Vec::new())))),
        open_url: Some(Box::new(move |_| {
            opened.set(opened.get() + 1);
            Ok(())
        })),
        ..Default::default()
    }
}

/// The app over `session` on `ctx`, running its background work in the frame that asks for it, and drawing the canvas
/// with `device` where there is one. It has one printer, which takes every job and prints nothing.
fn app(ctx: &egui::Context, mut session: Session, services: crate::Services, device: &Device) -> Box<PhotocraftApp> {
    let printer = || Printer { name: "Studio".into(), default: true, two_sided: None, description: String::new() };
    *session.printer_source_mut() = Some(Arc::new(move || vec![printer()]));
    *session.print_spooler_mut() = Some(Spooler { name: "laptop sweep", preferred: true, run: Arc::new(|_| Ok("Studio".into())) });
    let mut app = PhotocraftApp::with_context(ctx.clone(), session, services);
    app.background_jobs = false;
    if let Some(device) = device.borrow().as_ref() {
        app.set_wgpu(device.clone());
    }
    app
}

impl Desk {
    /// The app with no document in a main window of `screen`'s size; dialogs open their own windows as on Windows.
    pub(super) fn new(screen: Screen) -> Self {
        Self::build(screen, |builder| builder)
    }

    /// [`new`](Self::new) with the harness `with` completes.
    pub(super) fn build(screen: Screen, with: impl FnOnce(HarnessBuilder<Box<PhotocraftApp>>) -> HarnessBuilder<Box<PhotocraftApp>>) -> Self {
        names::show();
        let device = Device::default();
        let drawn_with = device.clone();
        let keyboard = Keyboard::default();
        let windows = framed_windows(device.clone(), keyboard.clone());
        let system = Arc::new(FakeSystem::new());
        system.set_monitors(vec![screen.monitor()]);
        let files = Arc::new(ScriptedFiles::new());
        let links = Rc::new(Cell::new(0));
        let hooks = services(&files, &links);
        let shell = system.clone();
        let builder = Harness::builder()
            .with_size(screen.size())
            .with_pixels_per_point(screen.scale)
            .with_os(egui::os::OperatingSystem::Windows)
            .with_max_steps(4)
            .with_accessibility_check(false)
            .allow_missing_glyphs();
        let app = with(builder).build_eframe(move |cc| {
            let ctx = &cc.egui_ctx;
            // As the app's own setup does it: what reads the keys before the framework comes first.
            crate::type_tool::keypad_enter::before_runtime(ctx);
            crate::dialogs::list_keys::before_runtime(ctx);
            let spec = craft::ui::runtime::InstallSpec::new(craft::host::target::ShellInfo::default(), shell).open_links(|_| Ok(()));
            craft::ui::runtime::install(ctx, spec).expect("a fresh context takes the runtime");
            crate::testing::announce_modifiers(ctx);
            PhotocraftApp::setup_context(ctx, Default::default());
            craft::ui::testing::windows::set_os(ctx, craft::host::target::Os::Windows);
            *drawn_with.borrow_mut() = cc.wgpu_render_state.clone();
            app(ctx, Session::new(), hooks, &drawn_with)
        });
        app.ctx.set_embed_viewports(false);
        let mut desk = Self {
            app,
            windows,
            keyboard,
            device,
            system,
            files,
            links,
            screen,
            frames: 0,
            copies: HashMap::new(),
            originals: RefCell::default(),
            restless: RefCell::default(),
        };
        desk.frames(2);
        desk
    }

    /// From now on a window that gets a key or a click draws that frame twice, as it does when what it shows changes its
    /// layout in the same frame: a photo was read, its preview came. Only the first of the two passes sees the input.
    pub(super) fn draw_twice(&self) {
        let again = |ui: &mut egui::Ui| {
            let ctx = ui.ctx();
            // Not by the events a pass has: the framework takes an Escape out of them before the pass.
            let given = ctx.data(|data| data.get_temp::<ViewportId>(given_input()));
            if ctx.current_pass_index() == 0 && given == Some(ctx.viewport_id()) {
                ctx.request_discard("laptop sweep: the window shows something new in the frame of the key");
            }
        };
        self.app.ctx.on_end_pass("laptop sweep: drawn twice", Arc::new(again));
    }

    pub(super) fn ctx(&self) -> egui::Context {
        self.app.ctx.clone()
    }

    pub(super) fn state(&mut self) -> &mut PhotocraftApp {
        self.app.state_mut()
    }

    /// Moves the app to a laptop with another screen.
    pub(super) fn set_screen(&mut self, screen: Screen) {
        self.screen = screen;
        self.system.set_monitors(vec![screen.monitor()]);
        self.app.set_size(screen.size());
        for window in self.windows.borrow_mut().values_mut() {
            window.scale = screen.scale;
        }
    }

    /// Where the windows stand, for the next frame.
    fn infos(&self) -> ViewportIdMap<ViewportInfo> {
        let windows = self.windows.borrow();
        let mut infos: ViewportIdMap<ViewportInfo> = windows.iter().map(|(&id, window)| (id, window.info(self.keyboard.is_on(id)))).collect();
        let work = self.screen.work();
        infos.insert(
            ViewportId::ROOT,
            ViewportInfo {
                inner_rect: Some(Rect::from_min_max(self.origin(), work.max)),
                outer_rect: Some(work),
                focused: Some(self.keyboard.is_on(ViewportId::ROOT)),
                native_pixels_per_point: Some(self.screen.scale),
                minimized: Some(false),
                maximized: Some(true),
                fullscreen: Some(false),
                ..Default::default()
            },
        );
        infos
    }

    /// One frame with `events` as the input of the window `to`.
    pub(super) fn frame(&mut self, to: ViewportId, events: Vec<Event>) {
        self.frames += 1;
        self.app.ctx.data_mut(|data| {
            if events.is_empty() {
                data.remove_temp::<ViewportId>(given_input());
            } else {
                data.insert_temp(given_input(), to);
            }
        });
        // These are a part of the main window and are opened from it, by its menu or its keys.
        if matches!(self.front(), Some(Front::Palette | Front::Shortcuts | Front::FindReplace)) {
            self.keyboard.give(ViewportId::ROOT);
        }
        if events.iter().any(|event| matches!(event, Event::PointerButton { pressed: true, .. })) {
            self.keyboard.give(to);
        }
        let infos = self.infos();
        let (main, taken) = (self.keyboard.is_on(ViewportId::ROOT), self.keyboard.taken(ViewportId::ROOT));
        let input = self.app.input_mut();
        input.viewports = infos;
        input.focused = main;
        input.events.extend(taken);
        if to == ViewportId::ROOT {
            input.events.extend(events);
        } else if let Some(window) = self.windows.borrow_mut().get_mut(&to) {
            window.events.extend(events);
        }
        for window in self.windows.borrow_mut().values_mut() {
            window.alive = false;
        }
        self.app.step();
        let mut windows = self.windows.borrow_mut();
        obey(&mut windows, &self.keyboard, self.app.output());
        windows.retain(|_, window| window.alive);
        self.keyboard.keep(&windows);
    }

    pub(super) fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame(ViewportId::ROOT, Vec::new());
        }
    }

    /// Frames until the window `viewport` shows the same twice, and what it shows then.
    pub(super) fn rest(&mut self, viewport: ViewportId) -> Look {
        self.frames(2);
        let mut look = self.look(viewport);
        let mut moved = None;
        for _ in 0..REST {
            self.frames(1);
            let next = self.look(viewport);
            moved = next.moved(&look);
            look = next;
            if moved.is_none() {
                break;
            }
        }
        if let Some(moved) = moved {
            self.restless.borrow_mut().get_or_insert(format!("at {}: {moved}", self.screen.name()));
        }
        look
    }

    /// What did not come to rest since the last call.
    pub(super) fn restless(&self) -> Option<String> {
        self.restless.borrow_mut().take()
    }

    /// Takes the pointer out of the window `viewport`, so that nothing is under it and no tooltip opens.
    pub(super) fn point_away(&mut self, viewport: ViewportId) {
        self.frame(viewport, vec![Event::PointerGone]);
    }

    /// What the window `viewport` shows.
    pub(super) fn look(&self, viewport: ViewportId) -> Look {
        let look = self.look_of(viewport);
        self.originals.borrow_mut().read(look.originals.iter().map(String::as_str));
        look
    }

    fn look_of(&self, viewport: ViewportId) -> Look {
        let Some(tree) = WindowHost::of(&self.app.ctx).access_tree(viewport) else { return Look::empty(Rect::NOTHING) };
        if viewport == ViewportId::ROOT {
            let mut shown = HashMap::new();
            let mut pending = vec![self.app.kittest_state().root()];
            while let Some(node) = pending.pop() {
                if let Some(bounds) = node.raw_bounds() {
                    shown.insert(node.locate().0, rect(bounds));
                }
                pending.extend(node.children());
            }
            return Look::of(tree.update(), &shown, Rect::from_min_size(Pos2::ZERO, self.screen.size()));
        }
        match self.windows.borrow().get(&viewport) {
            Some(window) => Look::of(tree.update(), &window.shown, Rect::from_min_size(Pos2::ZERO, window.inner)),
            None => Look::empty(Rect::NOTHING),
        }
    }

    /// The texts painted on `panel` in the window `viewport`, without the ones something else is painted over.
    pub(super) fn texts(&self, viewport: ViewportId, panel: Rect) -> Vec<Text> {
        let painted = if viewport == ViewportId::ROOT {
            texts(&self.app.output().shapes, panel)
        } else {
            self.windows.borrow().get(&viewport).map(|window| texts(&window.painted, panel)).unwrap_or_default()
        };
        self.originals.borrow_mut().read(painted.iter().map(|text| text.words.as_str()));
        painted
    }

    /// The texts looked at since the last call that give an original project's name in place of the product's.
    pub(super) fn originals(&self) -> Vec<String> {
        self.originals.borrow_mut().take()
    }

    /// The windows that are open, the main window first.
    pub(super) fn viewports(&self) -> Vec<ViewportId> {
        std::iter::once(ViewportId::ROOT).chain(self.windows.borrow().keys().copied()).collect()
    }

    /// The menus, lists and boxes that are open over the window `viewport`, and where they are, the newest last.
    pub(super) fn popups(&self, viewport: ViewportId) -> Vec<(Id, Rect)> {
        if viewport == ViewportId::ROOT {
            return popups(&self.app.ctx);
        }
        self.windows.borrow().get(&viewport).map(|window| window.popups.clone()).unwrap_or_default()
    }

    /// The whole window `viewport`, title bar and borders included; `None` for the main window.
    pub(super) fn outer(&self, viewport: ViewportId) -> Option<Rect> {
        self.windows.borrow().get(&viewport).map(Framed::outer)
    }

    /// The corner of the main window's content on the screen: the window is maximized, and its title bar is above.
    fn origin(&self) -> Pos2 {
        let work = self.screen.work();
        work.max - self.screen.size().min(work.size())
    }

    /// Where the dialog drawn at `panel` of the window `viewport` is in a picture of the main window.
    pub(super) fn pictured(&self, viewport: ViewportId, panel: Rect) -> Rect {
        self.outer(viewport).map_or(panel, |outer| outer.translate(-self.origin().to_vec2()))
    }

    /// The dialog in front.
    pub(super) fn front(&self) -> Option<Front> {
        let app = self.app.state();
        if let Some(id) = app.framework.dialogs.stack().top() {
            return Some(Front::Hosted(id));
        }
        if app.ui.palette.open {
            Some(Front::Palette)
        } else if crate::prefs_ui::shortcuts_open(app) {
            Some(Front::Shortcuts)
        } else {
            crate::dialogs::find_replace_ui::inspect(app).map(|_| Front::FindReplace)
        }
    }

    /// Whether the dialog `front` is still open, in front or not.
    pub(super) fn is_open(&self, front: Front) -> bool {
        let app = self.app.state();
        match front {
            Front::Hosted(id) => app.framework.dialogs.stack().contains(id),
            Front::Palette => app.ui.palette.open,
            Front::Shortcuts => crate::prefs_ui::shortcuts_open(app),
            Front::FindReplace => crate::dialogs::find_replace_ui::inspect(app).is_some(),
        }
    }

    /// The window that shows the dialog `front`: the main window where the dialog is a part of it, else the window opened
    /// last. A workspace's window goes by an id of its own, not by the dialog's.
    pub(super) fn window_of(&self, front: Front) -> ViewportId {
        let Front::Hosted(id) = front else { return ViewportId::ROOT };
        let windows = self.windows.borrow();
        let main = self.look(ViewportId::ROOT);
        if windows.is_empty() || main.find(id.accesskit_id()).is_some() {
            return ViewportId::ROOT;
        }
        let named = WindowHost::of(&self.app.ctx).viewport_of(id).filter(|viewport| windows.contains_key(viewport));
        // The Color Picker and About have no part that goes by the dialog's id.
        if named.is_none() && main.front_window().is_some() {
            return ViewportId::ROOT;
        }
        let newest = windows.iter().max_by_key(|(_, window)| window.number).map(|(&viewport, _)| viewport);
        named.or(newest).unwrap_or(ViewportId::ROOT)
    }

    /// The part of `look` that is the dialog `front`; the whole window where the dialog has no part of its own.
    pub(super) fn part_of(&self, front: Front, look: &Look) -> usize {
        let own = match front {
            Front::Hosted(id) => look.find(id.accesskit_id()),
            Front::FindReplace | Front::Shortcuts | Front::Palette => None,
        };
        own.or_else(|| look.front_window()).unwrap_or(0)
    }

    /// What the status bar says, as a person reads it.
    pub(super) fn says(&self) -> String {
        crate::i18n::named(&self.app.state().ui.status).into_owned()
    }

    /// The number of file windows asked of the system plus the links given to the browser.
    pub(super) fn handed_over(&self) -> usize {
        self.files.requests().len() + self.links.get()
    }

    /// A press of `key` in the window `viewport`, and its release in the window that has the keyboard by then.
    pub(super) fn key(&mut self, viewport: ViewportId, key: Key, modifiers: Modifiers) {
        let event = |pressed| vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }];
        self.frame(viewport, event(true));
        self.frame(self.keyboard.window(), event(false));
    }

    /// The pointer goes to `at` and clicks there.
    pub(super) fn click(&mut self, viewport: ViewportId, at: Pos2) {
        self.drag(viewport, &[at]);
    }

    /// A click with the right button at `at`.
    pub(super) fn right_click(&mut self, viewport: ViewportId, at: Pos2) {
        self.frame(viewport, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(viewport, vec![Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE }]);
        }
    }

    /// Writes `text` in the field that has the keyboard, in place of what stands in it.
    pub(super) fn write(&mut self, viewport: ViewportId, text: &str) {
        self.key(viewport, Key::A, Modifiers::CTRL.plus(Modifiers::COMMAND));
        if text.is_empty() {
            self.key(viewport, Key::Delete, Modifiers::NONE);
        } else {
            self.frame(viewport, vec![Event::Text(text.to_owned())]);
        }
        self.frames(1);
    }

    /// The pointer presses at the first of `points`, visits the others and lets go at the last.
    pub(super) fn drag(&mut self, viewport: ViewportId, points: &[Pos2]) {
        let (Some(&first), Some(&last)) = (points.first(), points.last()) else { return };
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(viewport, vec![Event::PointerMoved(first)]);
        self.frame(viewport, vec![button(first, true)]);
        for &point in &points[1..] {
            self.frame(viewport, vec![Event::PointerMoved(point)]);
        }
        self.frame(viewport, vec![button(last, false)]);
    }

    /// The wheel turns by `delta` points over `at`.
    pub(super) fn wheel(&mut self, viewport: ViewportId, at: Pos2, delta: Vec2) {
        let turn = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: Modifiers::NONE,
        };
        self.frame(viewport, vec![Event::PointerMoved(at)]);
        self.frame(viewport, vec![turn]);
        self.frames(1);
    }

    /// Takes the keyboard away from what has it.
    pub(super) fn leave_field(&mut self) {
        self.ctx().memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        self.frames(1);
    }

    /// Brings `node` into view as the keyboard does: it gets the focus, and the area it stands in scrolls to it.
    pub(super) fn reveal(&mut self, viewport: ViewportId, node: NodeId) {
        for action in [Action::Focus, Action::ScrollIntoView] {
            self.frame(viewport, vec![Event::AccessKitActionRequest(ActionRequest { action, target_tree: TreeId::ROOT, target_node: node, data: None })]);
        }
        self.frames(1);
    }

    /// What a cancelled dialog must leave as it was.
    pub(super) fn kept(&self) -> Kept {
        let session = &self.app.state().session;
        let active = session.active();
        Kept {
            documents: session.documents().len(),
            active: session.active_index(),
            document: active.map(|st| st.doc.clone()),
            steps: active.map_or((0, 0), |st| (st.history.past_len(), st.history.entries().len())),
            layer: active.and_then(|st| st.active_layer),
            pending: super::tools::PENDING.iter().any(|pending| pending.is_open(self.app.state())),
        }
    }

    /// Cancels the dialog `front`.
    pub(super) fn cancel(&mut self, front: Front) {
        let ctx = self.ctx();
        let app = self.app.state_mut();
        match front {
            Front::Hosted(id) => {
                app.framework.dialogs.cancel_by_id(&ctx, id);
            }
            Front::Palette => app.ui.palette.open = false,
            Front::Shortcuts => {
                crate::prefs_ui::shortcuts::cancel(app);
            }
            Front::FindReplace => {
                let _closed = crate::dialogs::find_replace_ui::close(app);
            }
        }
        self.frames(2);
    }

    /// Cancels every dialog that is open.
    pub(super) fn clear(&mut self) {
        for _ in 0..8 {
            let Some(front) = self.front() else { break };
            self.cancel(front);
        }
    }

    /// Closes what is open and starts the app over with `scene`'s documents.
    pub(super) fn stage(&mut self, scene: &Scene, report: &mut Report) {
        self.clear();
        let started = Instant::now();
        let session = match self.copies.get(scene.name) {
            Some(copies) => copies.session(),
            None => {
                let made = scene.session(report);
                // The first start is a copy like the later ones, so that a command is enabled on all of them or on none.
                match Copies::of(scene, &made) {
                    Some(copies) => self.copies.entry(scene.name).or_insert(copies).session(),
                    None => made,
                }
            }
        };
        let hooks = services(&self.files, &self.links);
        *self.app.state_mut() = app(&self.app.ctx, session, hooks, &self.device);
        self.frame(ViewportId::ROOT, vec![Event::PointerGone]);
        self.frames(2);
        report.staged(started.elapsed());
    }
}

/// The device goes before the thread does: the renderer of the child windows, which holds it, lives as long as the thread,
/// and a device that is dropped with the thread's own memory ends the test program.
impl Drop for Desk {
    fn drop(&mut self) {
        self.device.borrow_mut().take();
    }
}
