//! NTMapp: the numeric keypad's Enter commits a type edit, as in the reference application, while the main Enter
//! starts a new line (upstream photocraft#15084, open).
//!
//! The framework's text editor commits on ⌘/Ctrl+Enter and breaks the line on any other Enter. The toolkit names the
//! keypad's key in the event's physical key, so a keypad Enter pressed without ⌘/Ctrl while the keyboard is in the
//! type editor is given the commit chord before the frame's input is read (`PhotocraftApp::raw_input_hook`). Anywhere
//! else the key stays the Enter it was: a field's own Enter, a dialog's default button, a transform's commit.
//!
//! eframe calls that hook for the main window only. The keys of a document floated in a window of its own are that
//! window's input, which a plugin of the context reads ([`before_runtime`]).

/// Where the type editor leaves its id for the input hook, which runs outside the editor's pass.
const EDITOR: &str = "photocraft.type-editor-id";

/// Notes the type editor's id and window, in the pass that showed it.
pub(super) fn note_editor(ctx: &egui::Context, id: egui::Id) {
    let window = ctx.viewport_id();
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(EDITOR), (id, window)));
}

/// The type editor last shown, and its window.
fn editor(ctx: &egui::Context) -> Option<(egui::Id, egui::ViewportId)> {
    ctx.data(|d| d.get_temp(egui::Id::unique(EDITOR)))
}

/// The type editor, when the main window shows it.
pub(super) fn editor_in_main_window(ctx: &egui::Context) -> Option<egui::Id> {
    editor(ctx).filter(|(_, window)| *window == egui::ViewportId::ROOT).map(|(id, _)| id)
}

/// Whether the keyboard is in the type editor now. It is asked when the key arrives, not noted by the editor: the
/// framework shows an unchanged editor again without running it, so what the editor noted in its own pass is old by
/// the time a key comes, and a key after a quiet moment would start a new line.
pub(crate) fn editor_has_keys(ctx: &egui::Context) -> bool {
    // Read before asking for the focus: the context is locked inside `data`, and asking it anything there never returns.
    editor(ctx).is_some_and(|(id, _)| craft::ui::runtime::focus::has(ctx, id))
}

/// Gives every keypad Enter in `events` that has no ⌘/Ctrl the editor's commit chord, the press and its release
/// alike. The main Enter, and a keypad Enter already pressed with ⌘/Ctrl, are left as they are.
pub(crate) fn commit_chord(events: &mut [egui::Event]) {
    for event in events {
        if let egui::Event::Key { key: egui::Key::Enter, physical_key: Some(egui::Key::NumpadEnter), modifiers, .. } = event
            && !modifiers.command
        {
            // As the platform reports the chord: ⌘ on a Mac, Ctrl elsewhere.
            modifiers.command = true;
            if cfg!(target_os = "macos") {
                modifiers.mac_cmd = true;
            } else {
                modifiers.ctrl = true;
            }
        }
    }
}

/// Where [`ChordInWindows`] notes whether the type editor has the keyboard of `window`.
fn window_keys(window: egui::ViewportId) -> egui::Id {
    egui::Id::unique(("photocraft.type-editor-has-keys", window))
}

/// Gives the keypad's Enter the commit chord in the input of a window beside the main one.
struct ChordInWindows;

impl egui::Plugin for ChordInWindows {
    fn debug_name(&self) -> &'static str {
        "photocraft.keypad-enter"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let window = input.viewport_id;
        if window != egui::ViewportId::ROOT && ctx.data(|d| d.get_temp::<bool>(window_keys(window))).unwrap_or_default() {
            commit_chord(&mut input.events);
        }
    }

    /// Notes whether the type editor has the keyboard of the window whose pass ends. It can be asked for in the
    /// window's own pass only, which is over for the framework once its end hook has run.
    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        let window = ctx.viewport_id();
        if window != egui::ViewportId::ROOT {
            let has_keys = editor_has_keys(ctx);
            ctx.data_mut(|d| d.insert_temp(window_keys(window), has_keys));
        }
    }
}

/// Before the framework's runtime is installed on `ctx`: its input hook must read the chord, not the bare Enter, and its
/// end hook ends the pass the keyboard is asked for in.
pub(crate) fn before_runtime(ctx: &egui::Context) {
    ctx.add_plugin(ChordInWindows);
}
