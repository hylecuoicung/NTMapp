# Local copy of craft-ui-widgets

NTMapp: this is `crates/ui-widgets` of [storytold/craft-libs](https://github.com/storytold/craft-libs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here) at revision
`96d844229469f2d40ee567162f3179991e3bcd5c`, the one the editor's `Cargo.toml` pins, with the patch
below. It holds the components of the craft UI library: buttons, fields, lists, menus, tabs. It is here so
that one rule of the tabs can be the editor's own without moving all of craft-libs or keeping a fork of it.

The `[patch]` entry in `editor/Cargo.toml` puts this copy in place of the pinned crate for every
craft-libs crate that uses it. The folder is excluded from the workspace. The image editor keeps the
library's crate: its tabs have another look.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out, and the craft-libs
  crates it uses are git dependencies at the pinned revision.
- `rustfmt.toml` is craft-libs' own, so that the sources keep its line width.
- `tests/`, `docs/`, `examples/` and the crate's development dependencies are left out.
- `src/`: only the patch. The patched place says `NTMapp:`; every other file is as it is at the pinned
  revision.

## Patch

- `src/tabs/rules.rs`, our own: the tabs of a panel group that is too narrow for them keep their whole
  names, and the ones that do not fit go to the menu behind the group's More button, as in Premiere.
  The library shrinks every tab, the shown one too, down to two letters: on a laptop the Project
  group read "Pr… Me… Lib…". Only panel tabs in the underlined look (`PanelTabLook::Underline`, the
  editor's) are concerned. The editor's test is `panel_tabs_keep_their_whole_names_on_a_laptop` in
  `crates/ui-egui/tests/it/shared_docking_ui.rs`.

## When the folder can go

When craft-libs can show underlined panel tabs with whole names: set that in `editor/crates/ui-egui/src/dock_ui.rs`,
remove the `[patch]` entry from `editor/Cargo.toml`, remove this folder, and let Cargo update `Cargo.lock`. When the
revision moves earlier than that, copy `src/` from the new revision, put the patch back in, and move the revision in
`Cargo.toml` here with it: two revisions of craft-libs in one build do not fit together.
