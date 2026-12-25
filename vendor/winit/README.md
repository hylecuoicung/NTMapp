# Local copy of winit

NTMapp: this is [storytold/winit](https://github.com/storytold/winit) (Apache-2.0, `LICENSE` here),
the fork of [rust-windowing/winit](https://github.com/rust-windowing/winit) both apps are built with,
at revision `3fd7ae64762f82a73b78bd24f453f82c4291067d`, the one egui-winit at the apps' egui revision
needs, with the patches below. It is here so that a single fix of the library reaches the apps without
moving the revision they pin. `README.upstream.md` is the library's own readme.

The `[patch.crates-io]` entry in `editor/Cargo.toml` and in `photo/Cargo.toml` puts this copy in place
of the pinned crate for the app and for every library that uses winit.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out. The development
  dependencies, the examples and `tests/` are left out, and so are `docs/`, `dpi/` (which comes from
  crates.io, as before) and the repository's own files.
- `src/`: only the patches. Each patched place says `NTMapp:`; every other file is as it is at the
  pinned revision.

## Patches

- `src/platform_impl/windows/drop_handler.rs` (with `Win32_System_Memory` among the features of
  `windows-sys` in `Cargo.toml`), ours, after the `StgMedium` of rust-windowing/winit #4571: dropping
  files from a browser, a chat program, Bridge or an archive program no longer closes the app
  (storytold/photocraft #23691). The memory a drag lends goes back with `ReleaseStgMedium`, after each
  look at it; `DragFinish` freed it under the program it belongs to, and a look at the start of a drag
  never gave it back. The answer to a drop is "copied", so that the program keeps its files. A list that
  is empty or damaged is no files, and `QueryInterface` answers instead of panicking. The tests are at
  the end of the file and run on Windows: `cargo test --locked -p winit --lib drop_handler` in `editor/`
  or `photo/`.
- `src/platform_impl/windows/window.rs` and `icon.rs`, ours: the window class has the program's own icon.
  The Windows 11 taskbar asks a new window for its icon and, when the program is too busy with its first
  frames to answer, takes the one of the window class. winit gives the class none, and the button stayed
  a blank page until the window was closed. A small test program that sleeps 1.5 seconds after its first
  `ShowWindow` shows it every time; setting the window's icons before that call does not help, nor does
  setting the same icons again later. Seen on Windows Server 2025 with both apps, after an update and with
  the portable copies.

## When the folder can go

When the winit revision both apps pin has the patches above: point `winit` in the `[patch.crates-io]` of
`editor/Cargo.toml` and `photo/Cargo.toml` at that revision again, let Cargo update both `Cargo.lock`
files, and remove this folder. When the revision moves earlier than that, copy `src/`, `build.rs` and
`Cargo.toml` from the new revision, put the patches back in, and name the new revision above:
`cargo xtask egui-fork` in `photo/` reads it from this file.
