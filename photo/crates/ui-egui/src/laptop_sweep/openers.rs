//! What opens the dialogs: every command of the menus, and for the dialogs no menu names, what a button, a panel's menu
//! or a click on the canvas runs.

use craft::behavior::kurbo::Point;
use craft::draw::ui::crop::CropRatio;
use craft::draw::ui::shape_drag::ShapeKind;
use photocraft_doc::LayerContent;
use photocraft_raw::testgen::{DngSpec, mosaic, scene};
use serde_json::{Value, json};

use crate::dialogs::local_adjust;
use crate::state::Tool;
use crate::update_install::dialog::{InstallDialog, View};
use crate::{PhotocraftApp, menus};

/// What a button that opened nothing answers.
const NOTHING: &str = "nothing opened";

type Run = fn(&mut PhotocraftApp, &egui::Context) -> Result<(), String>;

/// Something a person does that may open a dialog.
#[derive(Clone)]
pub(super) struct Opener {
    /// The command's id, or what is opened where no command does it.
    pub(super) id: String,
    /// The menu path and label.
    pub(super) label: String,
    run: Option<Run>,
}

impl Opener {
    /// A menu command greys where it cannot run.
    pub(super) fn enabled(&self, app: &PhotocraftApp) -> bool {
        self.run.is_some() || (menus::is_live(&self.id) && menus::is_enabled(app, &self.id))
    }

    pub(super) fn run(&self, app: &mut PhotocraftApp, ctx: &egui::Context) -> Result<(), String> {
        match self.run {
            Some(run) => run(app, ctx),
            None => menus::invoke(app, ctx, &self.id, json!({})).map(drop),
        }
    }
}

/// Commands that are not run, and why.
const NOT_RUN: &[(&str, &str)] = &[
    ("file.exit", "it ends the program"),
    ("file.export.shareJpg", "on Windows it opens the system's own window, which nobody would close"),
    ("help.checkForUpdates", "it asks the update server; a test has no updater, and the command says so"),
];

/// Whether Enter may be pressed in what `id` opens: not where it would change more than the test's own documents.
pub(super) fn takes_enter(id: &str) -> bool {
    match id {
        // It would write to the settings of the AI apps installed for the person running the test.
        "help.connectAiApps" => false,
        // It would print on that person's printer, unless the switch the checks run with is on.
        "file.print" | "file.printOneCopy" => std::env::var_os("PHOTOCRAFT_NO_PRINT").is_some(),
        _ => true,
    }
}

/// The menus' commands, each once, that `wanted` says yes to by their label. A row without a menu is there for its key
/// and for the list of shortcuts.
fn commands(app: &PhotocraftApp, wanted: impl Fn(&str) -> bool) -> Vec<Opener> {
    let mut found: Vec<Opener> = Vec::new();
    for row in menus::base_rows(app).into_iter().filter(|row| !row.path.is_empty()) {
        let id = row.command.id;
        if !id.is_empty() && wanted(&row.label) && !NOT_RUN.iter().any(|(not, _)| *not == id) && !found.iter().any(|opener| opener.id == id) {
            let label = format!("{} ▸ {}", row.path.join(" ▸ "), row.label);
            found.push(Opener { id, label, run: None });
        }
    }
    found
}

/// The commands that say they ask something, by the "…" of their names, and the dialogs no command opens.
pub(super) fn asking(app: &PhotocraftApp) -> Vec<Opener> {
    let direct = DIRECT.iter().map(|&(name, run)| Opener { id: name.to_owned(), label: "no menu".to_owned(), run: Some(run) });
    commands(app, |label| label.ends_with('…')).into_iter().chain(direct).collect()
}

/// The commands that do not say so. Some ask first all the same.
pub(super) fn running(app: &PhotocraftApp) -> Vec<Opener> {
    commands(app, |label| !label.ends_with('…'))
}

/// Every `parts`th of `openers`, beginning with number `part`: what one of several tests takes.
pub(super) fn share(openers: Vec<Opener>, part: usize, parts: usize) -> Vec<Opener> {
    openers.into_iter().skip(part).step_by(parts).collect()
}

/// Opens the control channel's dialog `kind`, as the button that shows it does.
fn kind(app: &mut PhotocraftApp, ctx: &egui::Context, kind: &str, params: &Value) -> Result<(), String> {
    let (_, open) = crate::control::dialogs::KINDS.iter().find(|(name, _)| *name == kind).ok_or("no such dialog")?;
    open(app, ctx, params).map(drop)
}

fn format_options(app: &mut PhotocraftApp, ctx: &egui::Context, format: &str) -> Result<(), String> {
    kind(app, ctx, "formatOptions", &json!({"format": format, "path": format!("/photo.{format}")}))
}

/// Runs a command that needs parameters.
fn command(app: &mut PhotocraftApp, ctx: &egui::Context, id: &str, params: Value) -> Result<(), String> {
    menus::invoke(app, ctx, id, params).map(drop)
}

/// The question a click with a painting tool asks on a type layer, which has no pixels of its own.
fn rasterize_type(app: &mut PhotocraftApp) -> Result<(), String> {
    let layer = app.session.active().and_then(|st| st.doc.layer(st.active_layer?)).ok_or("no layer is active")?;
    if !matches!(layer.content, LayerContent::Text(_)) {
        return Err("the active layer has no type".into());
    }
    let layer = layer.id;
    crate::rasterize_prompt::open(app, crate::rasterize_prompt::Kind::Type, layer, Tool::Brush, [20.0, 20.0, 1.0]);
    Ok(())
}

/// The window of an update of the app.
fn update(app: &mut PhotocraftApp, view: View) {
    app.framework.dialogs.open(InstallDialog::new(view));
}

/// The dialog a click with a shape tool opens.
fn shape(app: &mut PhotocraftApp, kind: ShapeKind) -> Result<(), String> {
    crate::shape_dialog::open(app, kind, Point::new(30.0, 30.0)).map(drop).ok_or_else(|| NOTHING.into())
}

/// Selects the first slice, as a click with the Slice Select tool does.
fn slice(app: &mut PhotocraftApp) {
    app.ui.slices.selected = Some(1);
}

/// Opens two raw photos, as the person who picks them in File ▸ Open does.
pub(super) fn raw_photos(app: &mut PhotocraftApp) -> Result<(), String> {
    let (width, height) = (96, 64);
    let photo = DngSpec::cfa(width, height, mosaic(&scene(width, height), width, [0, 1, 1, 2], 0, 30000)).build();
    for name in ["One.dng", "Two.dng"] {
        app.open_bytes(name, &photo)?;
    }
    Ok(())
}

/// The dialogs no menu command opens.
const DIRECT: &[(&str, Run)] = &[
    ("RAW Develop (two raw photos opened)", |app, _| raw_photos(app)),
    ("Local Adjustments (with a mask)", |app, ctx| {
        let window = local_adjust::open(app, None, None)?;
        local_adjust::footer(app, ctx, window, local_adjust::ADD_LINEAR);
        Ok(())
    }),
    ("Color Picker (toolbar swatch)", |app, ctx| kind(app, ctx, "colorPicker", &json!({"target": "foreground"}))),
    ("New Snapshot (History panel)", |app, ctx| kind(app, ctx, "newSnapshot", &Value::Null)),
    ("New Brush (Brushes panel)", |app, ctx| kind(app, ctx, "newBrushPreset", &Value::Null)),
    ("New Channel (Channels panel)", |app, ctx| kind(app, ctx, "channelOptions", &Value::Null)),
    ("New Spot Channel (Channels panel)", |app, _| crate::channel_options_ui::open_new_spot(app).map(drop).ok_or_else(|| NOTHING.into())),
    ("Merge Channels (Channels panel)", |app, ctx| kind(app, ctx, "mergeChannels", &Value::Null)),
    ("New Crop Preset (Crop bar)", |app, ctx| {
        app.ui.tool_options.crop.ratio = CropRatio::sides(4.0, 5.0);
        kind(app, ctx, "newCropPreset", &Value::Null)
    }),
    ("Delete Crop Preset (Crop bar)", |app, ctx| {
        let crop = json!({"ratio": CropRatio::sides(4.0, 5.0), "size": app.ui.tool_options.crop.size});
        app.run("tool.presets.new", json!({"name": "4 : 5", "tool": crate::crop_presets::TOOL, "options": {"toolOptions": {"crop": crop}}}))?;
        kind(app, ctx, "deleteCropPreset", &Value::Null)
    }),
    ("JPEG Options (Save As)", |app, ctx| format_options(app, ctx, "jpeg")),
    ("TIFF Options (Save As)", |app, ctx| format_options(app, ctx, "tiff")),
    ("Targa Options (Save As)", |app, ctx| format_options(app, ctx, "targa")),
    ("DDS Options (Save As)", |app, ctx| format_options(app, ctx, "dds")),
    ("Raw Options (Open As)", |app, _| {
        crate::dialogs::raw_options_ui::open(app, json!({"path": "/photo.raw"}), "photo.raw", 240 * 160);
        Ok(())
    }),
    ("Layers Panel Options", |app, _| {
        crate::layers_panel_ui::open_options(app);
        Ok(())
    }),
    ("History Options", |app, _| {
        crate::history_options_ui::open(app);
        Ok(())
    }),
    ("New Count Group (Count bar)", |app, _| crate::count_group_name_ui::open_new(app).map(drop).ok_or_else(|| NOTHING.into())),
    ("Slice Options (Slice Select bar)", |app, _| {
        slice(app);
        crate::tools::slice_ui::open_options(app).map(drop)
    }),
    ("Divide Slice (Slice Select bar)", |app, _| {
        slice(app);
        crate::tools::slice_ui::open_divide(app).map(drop)
    }),
    ("Radial Symmetry (Brush bar)", |app, _| {
        let mode = photocraft_paint::symmetry::SymmetryMode::Radial;
        crate::symmetry_ui::open_segments(app, mode).map(drop).ok_or_else(|| NOTHING.into())
    }),
    ("Paragraph Text Size (Alt+click with the Type tool)", |app, _| {
        crate::paragraph_text_size::open(app, [20.0, 20.0], 120.0, 60.0);
        Ok(())
    }),
    ("Create Rectangle (click with the Rectangle tool)", |app, _| shape(app, ShapeKind::Rectangle)),
    ("Create Polygon (click with the Polygon tool)", |app, _| shape(app, ShapeKind::Polygon)),
    ("Rasterize type layer (click with the Brush)", |app, _| rasterize_type(app)),
    ("Files that do not open", |app, _| {
        let long = "Couldn't open Summer holidays 2026, the long version with every photo of the first week.psd: the file ends too early";
        app.show_open_failure_alerts(vec![long.to_owned(); 6]);
        Ok(())
    }),
    ("The update waits for unsaved work", |app, _| {
        update(app, View::SaveFirst);
        Ok(())
    }),
    ("The update failed", |app, _| {
        update(app, View::Failed("The update to 0.99.0 was stopped before it finished, probably by security software on this computer.".into()));
        Ok(())
    }),
    ("Assign Profile with layers", |app, _| {
        crate::dialogs::assign_profile_layers_alert::open(app);
        Ok(())
    }),
    ("Reset All Tools (options bar)", |app, ctx| command(app, ctx, "tool.resetAll", json!({}))),
    ("About, Contributors", |app, ctx| kind(app, ctx, "about", &json!({"tab": "contributors"}))),
    ("About, Models", |app, ctx| kind(app, ctx, "about", &json!({"tab": "models"}))),
];
