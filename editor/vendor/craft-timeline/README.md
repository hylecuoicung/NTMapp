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
- `src/ui/view.rs`, from craft-libs #9440 (not merged there): the time strip under a monitor fits the
  whole width it has. It left out the room of a scroll bar it does not have, corrected its view in
  every pass, and the app never came to rest (storytold/filmcraft#6552). `idle_ui.rs` of the editor's
  interface tests covers it.
- `src/fcp7.rs`, as it is at craft-libs `a754ce614e` (`786d17c3f2`, `3c15993495`, `f3c1c68e94`,
  `f9fa1467f3` and `6fd80b8926`): a clip edge that the XML leaves to a transition (`-1`) comes from
  that transition. Clips between two transitions were skipped, and a clip after one got a wrong
  in-point or speed. Changes to `src/fcpxml.rs` up to that commit are not here.
- `src/ui/timecode.rs` and `src/ui/markers/dialog.rs`, ours (craft-libs has nothing like it yet):
  Enter in a time field of a dialog takes the typed time and presses the dialog's default button.
  Set Transition Duration and Marker Properties needed two of them, as the first one only left the
  field.
- `src/ui/property_rows.rs`, ours: a control of a row in Effect Controls goes by its row, and the row that
  has the keyboard stays, drawn past the edge, when the list scrolls it out of view. The controls of all
  rows had ids counted by their place among the rows in view, so a scroll gave the field with the
  keyboard to the row that came to stand in its place, and the number typed in it was lost. It shows
  since the wheel turns what the pointer is over (`pointer_scoped_field_wheel`, set in the editor's
  `appearance.rs`). craft-libs `main` counted them so on 26 December 2026. The row on whose lane a
  selection rectangle was begun stays in the same way until the button is up. `effect_rows_ui.rs` of the
  editor's interface tests covers it.
- `src/ui/view.rs`, ours: a time view scrolls to a playhead that jumped out of it only in the pass after
  one that brings a press. A click on the ruler that ended the typing of a timecode came to the view that
  had just scrolled to the typed time, and set the playhead near that time in place of the one clicked.
  `timecode_ui.rs` of the editor's interface tests covers it.
- `src/ui/clips.rs`, ours: the host's content can end a clip's name early (`ClipFace::name_end`), so
  that the editor's "fx" at the end of the name's line and a long name don't lie over each other.
- `src/fcp7.rs`, ours, for the exchange with Premiere Pro (`tests/it/premiere_exchange.rs` of the
  editor's interchange crate covers them):
  - a retimed clip's `in`, `out` and keyframes count the frames of the clip as it plays, those of a clip
    played backwards from the end of its media; the reader tells such documents from those of earlier
    versions of this writer, which have source frames (storytold/filmcraft#2429, #6729);
  - the sound of a retimed clip has a Time Remap filter too, so that its speed and direction stay;
  - `center` counts in the size of the source, for a nested sequence from its corner, where the parameter
    says `authoringApp="PremierePro"`, which this writer now says (storytold/filmcraft#1562, #5501);
  - Scale to Frame Size is written as the scale it comes to;
  - two `<sourcetrack>`s in one clip item are its left and right channel, and a clip item with
    `premiereChannelType="mono"` is one channel in the middle;
  - a file's duration counts frames of the rate written beside it.

- `src/xml.rs`, ours: a number that is none (`NaN`, `inf`) is left out. A project with one could be
  saved and not opened again.

## When the folder can go

When the editor's craft-libs revision has every patch above: remove the `[patch]` entry and the
`exclude` line from `editor/Cargo.toml`, remove this folder, and let Cargo update `Cargo.lock`. When
the revision moves earlier than that, copy `src/` from the new revision, put the patches that are
still missing back in, and move the revision in `Cargo.toml` here with it: two revisions of
craft-libs in one build do not fit together.
