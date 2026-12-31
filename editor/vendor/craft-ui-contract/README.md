# Local copy of craft-ui-contract

NTMapp: this is `crates/ui-contract` of [storytold/craft-libs](https://github.com/storytold/craft-libs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here) at revision
`96d844229469f2d40ee567162f3179991e3bcd5c`, the one the editor's `Cargo.toml` pins, with the patches
below. It is the part of the craft UI library that runs the windows, the keyboard and the pointer and
lays out every component. It is here so that single fixes of the library reach the editor without moving all
of craft-libs to a newer revision.

The `[patch]` entry in `editor/Cargo.toml` puts this copy in place of the pinned crate for every
craft-libs crate that uses it. The folder is excluded from the workspace. `photo/vendor/craft-ui-contract`
is a copy of another revision of the same crate, with other patches: the two apps pin different
revisions of craft-libs.

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out, and the craft-libs
  crates it uses are git dependencies at the pinned revision.
- `rustfmt.toml` is craft-libs' own, so that the sources keep its line width.
- `tests/`, `docs/` and the crate's development dependencies are left out.
- `src/`: only the patches. Each patched place says `NTMapp:`; every other file is as it is at the
  pinned revision, and so are `build.rs`, `icons/` and `fonts/`, which bring their own notices
  (`icons/ATTRIBUTION.md`, the `LICENSE` of each icon set, `fonts/inter/OFL.txt`).

## Patches

- `src/layout/body.rs`, from craft-libs #8567: a dialog's last button no longer disappears at some
  scalings.
- `src/contract/lazy.rs`, `src/runtime/lazy.rs` and `src/runtime/layout_memory.rs`, from craft-libs
  #10019: a program that reads the screen through Windows accessibility no longer closes the app
  when a panel changes.
- `src/contract/mount.rs` and `src/contract/overlay/host.rs`, our own: Esc counts in a dialog with a window
  of its own, and in a menu opened from a panel that floats in one, also in a frame that window draws
  twice. The second pass, which has no input, wiped the Esc of the first. `photo/vendor/craft-ui-contract`
  has the same patch, and Photo's tests cover it.
- `frame.rs`, `windows.rs`, `focus.rs`, `focus/press.rs`, `pointer.rs`, `overlay.rs` and `ime.rs` in `src/runtime`, our
  own: a click that leaves a field with a number or text not entered yet waits one frame, in which the field enters
  it. That goes for both buttons and for a click in any window of the app. A field enters its text only when it is
  drawn, which can be after the panel that was clicked, or in another window. What was typed for one clip went to the
  clip that was clicked or was lost, and after a click on a time ruler it went to the new time. A part of a panel that
  is shown again without a run (`MemoView`) also keeps the note that its field holds text, which it lost: a closing
  window asks for it too. A click that leaves the renaming of an item for another item of the same list does not wait
  (`hooks.rs`, `press.rs` and `drag.rs` in `src/contract/items`): the list takes the item that was seen there, also for
  the drag or the menu that begins with it, and one sorted by name stands otherwise once the name is entered. The second
  click of a double click goes on with that item, at the point of it the first one was on. It does nothing where that
  was a part of the item, and nothing to the item that stands there now. A list that knows its rows by their place only,
  the one of Edit Workspaces, still takes the item that stands there then. A click on a control that leaves the
  keyboard with the field, such as the tab of a panel, enters the text too, where craft-libs leaves it as typed
  (`changing_a_number_fields_edit_target_keeps_typing_live_with_an_unrelated_press` in its own tests): the tab can hide
  the field. `native_windows_ui.rs` and `effect_rows_ui.rs` of the editor's interface tests cover it,
  `project_panel_ui.rs` the renaming, and `photo/vendor/craft-ui-contract` has the same patch.
- `src/runtime/keys/intents.rs`, our own: Enter and Esc of a window with a dialog in it no longer go to a frame or a
  tool on the canvas behind it, which is drawn first and took them whenever nothing in the dialog was in focus.
  `photo/vendor/craft-ui-contract` has the same patch, and Photo's tests cover it.
- `src/runtime/keys/input.rs`, from craft-libs `main`: a key whose press opened or closed a dialog in another window is
  no longer taken for one that is still held in the window it was pressed in, which ignored its next press.
  `photo/vendor/craft-ui-contract` has the same patch, and Photo's tests cover it.
- `src/runtime/wheel.rs` and `src/contract/steps/sense.rs`, our own, for `pointer_scoped_field_wheel`, which the
  editor sets: the field with the keyboard takes no wheel while it holds a typed number that is not entered, or while a
  turn of the wheel that began over something else goes on, and only where it shows. A list that scrolled the
  field under the pointer went on into it: the number changed, the typed one was gone, and the edit was never closed,
  so that an Esc much later took back all that was done since. craft-libs `main` has its own rule for fields that do not
  show since a later revision. `effect_rows_ui.rs` of the editor's interface tests covers it.
- `src/runtime/windows/viewport.rs` (and its name in `src/runtime/windows.rs`), our own: what showing each window
  of a mount took (its pass, its painting and the wait for its frame) is noted, with whether the app's state hides
  the window, for the app to take (`take_window_times`). The editor writes it into its record of slow frames
  (`crates/ui-egui/src/slow_frames.rs`); nothing else reads it, and no more than 64 are kept.

## When the folder can go

When the editor's craft-libs revision has every patch above: remove the `[patch]` entry from
`editor/Cargo.toml`, remove this folder, and let Cargo update `Cargo.lock`. When the revision moves
earlier than that, copy `src/`, `build.rs`, `icons/` and `fonts/` from the new revision, put the patches
that are still missing back in, and move the revision in `Cargo.toml` here with it: two revisions of
craft-libs in one build do not fit together.
