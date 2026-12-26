# Local copy of craft-ui-contract

NTMapp: this is `crates/ui-contract` of [storytold/craft-libs](https://github.com/storytold/craft-libs)
(MIT OR Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here) at revision
`5645472602bd6021c93542c3706c83d58ee1795d`, the one photo's `Cargo.toml` pins, with the patches
below. It is the part of the craft UI library that runs the windows, the keyboard and the pointer and
lays out every component. It is here so that single fixes of the library reach the app without moving all
of craft-libs to a newer revision.

The `[patch]` entry in `photo/Cargo.toml` puts this copy in place of the pinned crate for every
craft-libs crate that uses it. The folder is excluded from the workspace. `editor/vendor/craft-ui-contract`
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

- `src/runtime/keys/input.rs`, from craft-libs #7253: the Hand tool no longer stays on after a pan
  with Space.
- `src/runtime/keys.rs`, `src/runtime/keys/input.rs`, `src/runtime/egui/input.rs` and
  `src/runtime/windows.rs`, from craft-libs #7767: Alt pressed during a drag no longer moves the
  keyboard to the menu bar.
- `src/runtime/keys/input.rs`, from craft-libs `main`: a key whose press opened or closed a dialog in another window is
  no longer taken for one that is still held in the window it was pressed in, which ignored its next press: Esc had to
  be pressed twice in a Color Picker opened from Preferences. The app's `laptop_sweep` covers it, and
  `editor/vendor/craft-ui-contract` has the same patch.
- `src/runtime/sampler.rs` and `src/runtime/frame.rs`, from craft-libs #9407: the first click into a
  dialog that just opened over the canvas is no longer ignored.
- `src/layout/body.rs`, from craft-libs #8567: a dialog's last button (Export) no longer disappears
  at some scalings.
- `src/contract/lazy.rs`, `src/runtime/lazy.rs` and `src/runtime/layout_memory.rs`, from craft-libs
  #10019: merging layers while a program reads the screen through Windows accessibility no longer
  closes the app.
- `src/runtime/pen.rs` and `src/runtime/egui/input.rs`, from craft-libs #9497: pen pressure no
  longer goes in steps.
- `src/contract/body/size.rs`, from craft-libs #10034, the part for a size the user gave (the pinned
  revision has no opening size): the app no longer closes when the resized brush picker opens from
  the options bar.
- `src/contract/mod.rs`, in place of craft-libs #10619 (which changes craft-ui-widgets): Enter on a
  check box or a radio button of a dialog presses OK; Space still switches it.
- `src/runtime/focus.rs`, our own (`default_stop_in`): the app can ask which button of a dialog Enter is
  for. RAW Develop's own windows (Save Options, Synchronize and Copy Edit Settings, in craft-imaging)
  are made without `close_on_enter(true)`, so Enter ran RAW Develop's Open behind them. Not needed any
  more once they have it: `Holder::Inner` in the app's `dialogs/list_keys.rs` goes with it.
- `src/contract/mount.rs`, our own: Esc in a dialog with a window of its own (RAW Develop, Vanishing
  Point, Preferences) counts in a frame the window draws twice. The second pass, which has no input, wiped
  the Esc of the first. `../craft-ui-panels` has the same fix for the dialog's buttons and Enter.
- `src/contract/overlay/host.rs`, our own: the same for Esc in a menu opened from a panel that floats in a
  window of its own. A menu taller than the screen draws every frame twice while it scrolls by itself.
- `frame.rs`, `windows.rs`, `focus.rs`, `focus/press.rs`, `pointer.rs`, `overlay.rs` and `ime.rs` in `src/runtime`, our
  own: a click that leaves a field with a number or text not entered yet waits one frame, in which the field enters
  it. That goes for both buttons and for a click in any window of the app. A field enters its text only when it is
  drawn, which can be after the panel that was clicked, or in another window, so what was typed for one layer went to
  the layer that was clicked or was lost. A part of a panel that is shown again without a run (`MemoView`) also keeps
  the note that its field holds text, which it lost: a closing window asks for it too. A click that leaves the renaming
  of an item for another item of the same list does not wait (`hooks.rs`, `press.rs` and `drag.rs` in
  `src/contract/items`): the list takes the item that was seen there, also for the drag or the menu that begins with
  it, and the rows of the Layers panel can stand otherwise once the name is entered: it can show only the layers with a
  certain name. The second click of a double click goes on with that item, at the point of it the first one was on. It
  does nothing where that was a part of the item, such as a thumbnail, and nothing to the item that stands there now. A
  click on a control that leaves the keyboard with the field, such as the tab of a panel, enters the text too, where
  craft-libs leaves it as typed
  (`changing_a_number_fields_edit_target_keeps_typing_live_with_an_unrelated_press` in its own tests): the tab can hide
  the field. The `native_tests.rs` of the app's `panel_docking` and the editor's interface tests cover it,
  `layers_rename_click_tests.rs` of the app the renaming, and `editor/vendor/craft-ui-contract` has the same patch.
- `src/runtime/keys/intents.rs`, our own: Enter and Esc of a window with a dialog in it no longer go to the crop
  frame, the transform box or the tool on the canvas behind it. The canvas is drawn first, so it took them whenever
  nothing in the dialog was in focus: after a click on a tab of Keyboard Shortcuts, Enter cropped the picture behind
  it. `crop_ui/enter/tests.rs` of the app covers it, and `editor/vendor/craft-ui-contract` has the same patch.
- `src/contract/tooltip.rs`, our own: the tip of a drop-down field or of a button with a popover no longer
  comes up over the open list or popover.

## When the folder can go

When photo's craft-libs revision has every patch above: remove the `[patch]` entry from
`photo/Cargo.toml`, remove this folder, and let Cargo update `Cargo.lock`. When the revision moves
earlier than that, copy `src/`, `build.rs`, `icons/` and `fonts/` from the new revision, put the patches
that are still missing back in, and move the revision in `Cargo.toml` here with it: two revisions of
craft-libs in one build do not fit together.
