//! NTMapp: the numeric keypad's Enter commits a type edit, as in the reference application, while the main Enter
//! starts a new line (upstream photocraft#15084, open).
//!
//! The framework's text editor commits on ⌘/Ctrl+Enter and breaks the line on any other Enter. The toolkit names the
//! keypad's key in the event's physical key, so a keypad Enter pressed without ⌘/Ctrl while the keyboard is in the
//! type editor is given the commit chord before the frame's input is read (`PhotocraftApp::raw_input_hook`). Anywhere
//! else the key stays the Enter it was: a field's own Enter, a dialog's default button, a transform's commit.

/// Where the type editor leaves its id for the input hook, which runs outside the editor's pass.
const EDITOR: &str = "photocraft.type-editor-id";

/// Notes the type editor's id, in the pass that showed it.
pub(super) fn note_editor(ctx: &egui::Context, id: egui::Id) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(EDITOR), id));
}

/// Whether the keyboard is in the type editor now. It is asked when the key arrives, not noted by the editor: the
/// framework shows an unchanged editor again without running it, so what the editor noted in its own pass is old by
/// the time a key comes, and a key after a quiet moment would start a new line.
pub(crate) fn editor_has_keys(ctx: &egui::Context) -> bool {
    // Read before asking for the focus: the context is locked inside `data`, and asking it anything there never returns.
    let editor: Option<egui::Id> = ctx.data(|d| d.get_temp(egui::Id::unique(EDITOR)));
    editor.is_some_and(|id| craft::ui::runtime::focus::has(ctx, id))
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
