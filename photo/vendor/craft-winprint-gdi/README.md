# Local copy of craft-winprint-gdi

NTMapp: this is `crates/gdi` of [storytold/winprint.rs](https://github.com/storytold/winprint.rs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here), the Windows calls that print a picture
through a printer's own driver, at revision `64e7afd4d1483512385012c340ecaaaf0f3beb7f`, the one the
pinned craft-libs takes. It is here so that single fixes of the library reach the app without moving
the library. `README.upstream.md` is the crate's own readme.

The `[patch]` entry in `photo/Cargo.toml` puts this copy in place of the pinned crate. The folder is
excluded from the workspace.

## What differs from the pinned revision

- `rustfmt.toml` only says that the crate keeps rustfmt's own line width.
- `src/`: only the patches. Each patched place says `NTMapp:`; everything else is as it is at the
  pinned revision. `Cargo.lock` is left out.

## Patches

All three were open pull requests of winprint.rs when they were taken.

- winprint.rs #10 (photocraft #13449): a driver that reports collation for a job of one copy no
  longer makes the print fail. One that keeps its own number of copies is named with that number.
- winprint.rs #14: a driver may write more settings than it asked room for. They overwrote the
  app's memory; now there is room for them.
- winprint.rs #27 (photocraft #15260): Printer Manages Colors leaves Windows' colour matching on when
  the driver's settings ask for it. Ours also prints as before when Windows refuses to turn it on.

Run its tests with `cargo test --manifest-path photo/vendor/craft-winprint-gdi/Cargo.toml` on Windows
(on other systems only those of `src/lib.rs` are built).

## When the folder can go

When the craft-libs revision of `photo/Cargo.toml` takes a winprint.rs with every patch above: remove
the `[patch]` entry from `photo/Cargo.toml`, remove this folder, and let Cargo update `Cargo.lock`.
