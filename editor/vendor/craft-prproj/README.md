# Local copy of craft-prproj

NTMapp: this is `crates/prproj` of [storytold/craft-libs](https://github.com/storytold/craft-libs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here) at revision
`96d844229469f2d40ee567162f3179991e3bcd5c`, the one the editor's `Cargo.toml` pins, with the patches
below. `README.upstream.md` is the crate's own readme.

The `[patch]` entry in `editor/Cargo.toml` puts this copy in place of the pinned crate. The folder is
excluded from the workspace.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out, and craft-timeline is
  a git dependency at the pinned revision.
- The crate's tests are left out. The editor's own tests (`crates/engine/src/prproj_import_tests.rs`)
  cover the patches.
- `src/`: only the patches. Each patched place says `NTMapp:`.

## Patches

- `src/read.rs`, `src/import.rs`, ours: the editor reads the effects of a clip itself
  (`crates/engine/src/prproj_effects.rs`), with the mapping it has for effect presets. For that a
  clip's `ext` names its object in the document, and `expand` gives the XML. This crate no longer
  reads Motion (`src/read/motion.rs` is gone; it refused the whole project for one value out of its
  bounds), and leaves it to the editor to say which effects have no counterpart.
- `src/import/transition.rs`, `src/read.rs`, from craft-libs #11047 (not merged there on 2026-12-30): a
  transition whose shown name is in another language is found by its match name.

When the editor moves to a craft-libs revision that reads effects itself (#7271, #9676, #9677 and
#12548 are open there), compare the two and drop this copy if nothing of it is missing.
