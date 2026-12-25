# Local copy of craft-ui-panels

NTMapp: this is `crates/ui-panels` of [storytold/craft-libs](https://github.com/storytold/craft-libs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here), the sections, dialogs, docking and rails of
the craft UI library, at revision `5645472602bd6021c93542c3706c83d58ee1795d`, the one photo's
`Cargo.toml` pins. It is here so that a single fix of the library reaches the app without moving all of
craft-libs to a newer revision.

The `[patch]` entry in `photo/Cargo.toml` puts this copy in place of the pinned crate for every
craft-libs crate that uses it. The folder is excluded from the workspace.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out, and the craft-libs
  crates it uses are git dependencies at the pinned revision.
- `rustfmt.toml` is craft-libs' own, so that the sources keep its line width.
- `tests/` and the crate's development dependencies are left out.
- `src/` is as it is at the pinned revision.

## When the folder can go

When nothing is patched here any more: remove the `[patch]` entry from `photo/Cargo.toml`, remove this
folder, and let Cargo update `Cargo.lock`.
