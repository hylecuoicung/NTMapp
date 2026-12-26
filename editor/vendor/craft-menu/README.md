# Local copy of craft-menu

NTMapp: this is `crates/menu` of [storytold/craft-libs](https://github.com/storytold/craft-libs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here), the menus and the Keyboard Shortcuts
dialog, at revision `96d844229469f2d40ee567162f3179991e3bcd5c`, the one editor's `Cargo.toml` pins, with
the patch below. It is here so that a single fix of the library reaches the app without moving all of
craft-libs to a newer revision. `README.upstream.md` is the crate's own readme.

The `[patch]` entry in `editor/Cargo.toml` puts this copy in place of the pinned crate. The folder is
excluded from the workspace.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out, and the craft-libs
  crates it uses are git dependencies at the pinned revision.
- `rustfmt.toml` is craft-libs' own, so that the sources keep its line width.
- `tests/` and the crate's development dependencies are left out. The app's own tests cover the patch.
- `src/`: only the patch, in the files listed under Patches, where each new function and field says
  `NTMapp:`; every other file is as it is at the pinned revision.

## Patches

- `src/shortcuts/state.rs`, `recorder.rs`, `review.rs`, `view/header.rs`, `view/detail.rs` and
  `view/table.rs`, our own: a field of Keyboard Shortcuts that waits for a key (Search by key, a
  shortcut's cell, the New Shortcut field, a key of an import) takes the keyboard once, not in every
  pass. While one waited, a list closed again as it opened, nothing could be typed in another field,
  and pressing elsewhere did not end the wait.

## When the folder can go

When editor's craft-libs revision has the patch above: remove the `[patch]` entry from
`editor/Cargo.toml`, remove this folder, and let Cargo update `Cargo.lock`. When the revision moves
earlier than that, copy `src/` from the new revision, put the patch back in, and move the revision in
`Cargo.toml` here with it: two revisions of craft-libs in one build do not fit together.
