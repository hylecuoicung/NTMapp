# Local copy of winit

NTMapp: this is [storytold/winit](https://github.com/storytold/winit) (Apache-2.0, `LICENSE` here),
the fork of [rust-windowing/winit](https://github.com/rust-windowing/winit) both apps are built with,
at revision `3fd7ae64762f82a73b78bd24f453f82c4291067d`, the one egui-winit at the apps' egui revision
needs, with the patch below. It is here so that a single fix of the library reaches the apps without
moving the revision they pin. `README.upstream.md` is the library's own readme.

The `[patch.crates-io]` entry in `editor/Cargo.toml` and in `photo/Cargo.toml` puts this copy in place
of the pinned crate for the app and for every library that uses winit.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out. The development
  dependencies, the examples and `tests/` are left out, and so are `docs/`, `dpi/` (which comes from
  crates.io, as before) and the repository's own files.
- `src/`: only the patch. Each patched place says `NTMapp:`; every other file is as it is at the
  pinned revision.

## Patches

None yet: the fix follows in its own commit.

## When the folder can go

When the winit revision both apps pin has the patch above: point `winit` in the `[patch.crates-io]` of
`editor/Cargo.toml` and `photo/Cargo.toml` at that revision again, let Cargo update both `Cargo.lock`
files, and remove this folder. When the revision moves earlier than that, copy `src/`, `build.rs` and
`Cargo.toml` from the new revision, put the patch back in, and name the new revision above:
`cargo xtask egui-fork` in `photo/` reads it from this file.
