# Local copy of craft-timeline

NTMapp: this is `crates/timeline` of [storytold/craft-libs](https://github.com/storytold/craft-libs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here) at revision
`96d844229469f2d40ee567162f3179991e3bcd5c`, the one the editor's `Cargo.toml` pins, with the patches
below. It is here so that single fixes of the library reach the editor without moving all of
craft-libs to a newer revision. `README.upstream.md` is the crate's own readme.

The `[patch]` entry in `editor/Cargo.toml` puts this copy in place of the pinned crate for the editor
and for every craft-libs crate that uses it. The folder is excluded from the workspace.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out, and the craft-libs
  crates it uses are git dependencies at the pinned revision.
- `rustfmt.toml` is craft-libs' own, so that the sources keep its line width.
- `tests/` and the crate's development dependencies are left out. The editor's own tests cover the
  patches.
- `src/`: only the patches. Each patched place says `NTMapp:`; every other file is as it is at the
  pinned revision.

## Patches

- `src/ui/stack.rs`, from craft-libs #8300 (merged as `06a049c47a`): on a track header with two lines
  the eye, sync lock, Mute and Solo buttons take their clicks. The area for the header's double click
  covered them.
- `src/fcp7.rs`, as it is at craft-libs `a754ce614e` (`786d17c3f2`, `3c15993495`, `f3c1c68e94`,
  `f9fa1467f3` and `6fd80b8926`): a clip edge that the XML leaves to a transition (`-1`) comes from
  that transition. Clips between two transitions were skipped, and a clip after one got a wrong
  in-point or speed. Changes to `src/fcpxml.rs` up to that commit are not here.
- `src/ui/timecode.rs` and `src/ui/markers/dialog.rs`, ours (craft-libs has nothing like it yet):
  Enter in a time field of a dialog takes the typed time and presses the dialog's default button.
  Set Transition Duration and Marker Properties needed two of them, as the first one only left the
  field.
- `src/ui/clips.rs`, ours: the host's content can end a clip's name early (`ClipFace::name_end`), so
  that the editor's "fx" at the end of the name's line and a long name don't lie over each other.

## When the folder can go

When the editor's craft-libs revision has every patch above: remove the `[patch]` entry and the
`exclude` line from `editor/Cargo.toml`, remove this folder, and let Cargo update `Cargo.lock`. When
the revision moves earlier than that, copy `src/` from the new revision, put the patches that are
still missing back in, and move the revision in `Cargo.toml` here with it: two revisions of
craft-libs in one build do not fit together.
