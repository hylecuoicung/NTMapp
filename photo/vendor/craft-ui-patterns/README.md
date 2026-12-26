# Local copy of craft-ui-patterns

NTMapp: this is `crates/ui-patterns` of [storytold/craft-libs](https://github.com/storytold/craft-libs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here), the ready-made dialogs and docks of the
craft UI library, at revision `5645472602bd6021c93542c3706c83d58ee1795d`, the one photo's `Cargo.toml`
pins, with the patch below. It is here so that a single fix of the library reaches the app without moving
all of craft-libs to a newer revision.

The `[patch]` entry in `photo/Cargo.toml` puts this copy in place of the pinned crate. The folder is
excluded from the workspace.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out, and the craft-libs
  crates it uses are git dependencies at the pinned revision.
- `rustfmt.toml` is craft-libs' own, so that the sources keep its line width.
- `tests/` and the crate's development dependencies are left out. The app's own tests cover the patch
  (`crates/ui-egui/src/dialogs/file_ui/web_zoom_tests.rs`).
- `src/`: only the patch. Each patched place says `NTMapp:`; every other file is as it is at the
  pinned revision.

## Patches

- `src/patterns/form_dialogs/save_for_web.rs` and `save_for_web/panes.rs`, from craft-libs #7978: Save
  for Web's zoom field shows the scale of the fitted picture. It said 0.01 %, so that − was grey and +
  made the picture a dot. On a small screen the previews and the line with the file's size stay in view
  while the settings scroll.
- `src/patterns/presets/picker.rs`, our own: Enter after a pick from a field with presets (the gradients
  of Gradient Map) confirms the dialog. It opened the presets again; Space and Alt+Down still do.

## When the folder can go

When photo's craft-libs revision has the patches above: remove the `[patch]` entry from
`photo/Cargo.toml`, remove this folder, and let Cargo update `Cargo.lock`. When the revision moves
earlier than that, copy `src/` from the new revision, put the patches back in, and move the revision in
`Cargo.toml` here with it: two revisions of craft-libs in one build do not fit together.
