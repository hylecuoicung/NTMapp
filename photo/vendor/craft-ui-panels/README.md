# Local copy of craft-ui-panels

NTMapp: this is `crates/ui-panels` of [storytold/craft-libs](https://github.com/storytold/craft-libs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here), the sections, dialogs, docking and rails of
the craft UI library, at revision `5645472602bd6021c93542c3706c83d58ee1795d`, the one photo's
`Cargo.toml` pins, with the patches below. It is here so that a single fix of the library reaches the app
without moving all of craft-libs to a newer revision.

The `[patch]` entry in `photo/Cargo.toml` puts this copy in place of the pinned crate for every
craft-libs crate that uses it. The folder is excluded from the workspace.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out, and the craft-libs
  crates it uses are git dependencies at the pinned revision.
- `rustfmt.toml` is craft-libs' own, so that the sources keep its line width.
- `tests/` and the crate's development dependencies are left out. The app's own tests cover the first
  patch (`crates/ui-egui/src/laptop_sweep`: the ones named `…_in_a_frame_drawn_twice`).
- `src/`: only the patches. Each patched place says `NTMapp:`; every other file is as it is at the
  pinned revision.

## Patches

- `src/dialog/frame.rs` and `src/dialog/modal.rs`, our own: a button of a dialog in a window of its own
  that keeps the dialog open (RAW Develop's Open and Done, which wait for the app, and its Save Settings
  and Load Settings) counts in a frame the window draws twice, whether it was clicked or Enter was
  pressed. The second pass, which has no input, wiped the press of the first, so Enter had to be pressed
  again when a photo's preview came in the same frame. craft-libs `main` still did so on 25 December
  2026. Esc is the same fix in `../craft-ui-contract`.
- `src/docking/floating.rs`, our own: the same for the double arrow of a panel that floats in a window of
  its own.

## When the folder can go

When photo's craft-libs revision has both patches: remove the `[patch]` entry from
`photo/Cargo.toml`, remove this folder, and let Cargo update `Cargo.lock`. When the revision moves
earlier than that, copy `src/` from the new revision, put the patches back in, and move the revision in
`Cargo.toml` here with it: two revisions of craft-libs in one build do not fit together.
