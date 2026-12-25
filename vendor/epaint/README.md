# Local copy of epaint

NTMapp: this is `crates/epaint` of [storytold/egui](https://github.com/storytold/egui) (MIT OR
Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here), the fork of
[emilk/egui](https://github.com/emilk/egui) both apps are built with, at revision
`c4550042e06a4bb43b2c453464b21e247e295dff`, the one both apps pin, with the patch below. It is here so
that a single fix of the library reaches the apps without moving all of egui to a newer revision.
`README.upstream.md` is the crate's own readme.

The `[patch]` entries in `editor/Cargo.toml` and `photo/Cargo.toml` put this copy in place of the
pinned crate: the one for crates.io for every library that names epaint, the one for the egui
repository for the other egui crates, which take epaint from there. The other egui crates stay at the
pinned revision.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out. `emath`, `ecolor` and
  `epaint_default_fonts` are named by version, so that each app's `[patch.crates-io]` supplies them.
- `tests/`, `benches/`, the changelog and the development dependencies are left out.
  `tests/patches.rs` is ours and covers the patch: `cargo test --locked -p epaint --test patches` in
  `editor/` or `photo/`.
- `src/`: only the patch. Each patched place says `NTMapp:`; every other file is as it is at the
  pinned revision.

## Patches

- `src/text/text_layout_types.rs`, from storytold/egui #127 (merged as `58dd45e6ca`): a font with an
  axis or feature name that breaks the OpenType rules no longer closes the app when the font list draws
  its sample (storytold/photocraft #22401 and #24934).

## When the folder can go

When the egui revision both apps pin has the patch above: point `epaint` in the `[patch.crates-io]` of
`editor/Cargo.toml` and `photo/Cargo.toml` at that revision again, remove both
`[patch."https://github.com/storytold/egui.git"]` tables, let Cargo update both `Cargo.lock` files, and
remove this folder. When the revision moves earlier than that, copy `src/` and the manifest from the
new revision, put the patch back in, and name the new revision above: `cargo xtask egui-fork` in
`photo/` reads it from this file.
