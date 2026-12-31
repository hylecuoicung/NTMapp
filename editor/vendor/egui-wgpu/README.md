# Local copy of egui-wgpu

NTMapp: this is `crates/egui-wgpu` of [storytold/egui](https://github.com/storytold/egui) (MIT OR
Apache-2.0, `LICENSE-MIT` and `LICENSE-APACHE` here), the fork of
[emilk/egui](https://github.com/emilk/egui) the editor is built with, at revision
`c4550042e06a4bb43b2c453464b21e247e295dff`, the one the editor pins, with the patches below. It is here
so that a single fix of the library reaches the editor without moving all of egui to a newer
revision. `README.upstream.md` is the crate's own readme.

The `[patch]` entries in `editor/Cargo.toml` put this copy in place of the pinned crate: the one for
crates.io for every library that names egui-wgpu, the one for the egui repository for eframe, which
takes egui-wgpu from there. The other egui crates stay at the pinned revision (epaint is the copy in
`vendor/epaint` of the repository).

## What differs from the pinned revision

- `Cargo.toml`: the keys the crate inherits from its workspace are written out. `epaint`, `egui` and
  `winit` are named by version, so that the editor's `[patch.crates-io]` supplies them.
- The changelog and the development dependencies are left out, and the crate's own tests are not
  built. `tests/patches.rs` is ours and covers the patches: `cargo test --locked -p egui-wgpu
  --test patches` in `editor/`.
- `src/`: only the patches. Each patched place says `NTMapp:`; every other file is as it is at the
  pinned revision. `src/frame_slots.rs` and `src/slow_paints.rs` are ours.

## Patches

- `src/frame_slots.rs` and `Painter::paint_and_update_textures` in `src/winit.rs`: a window is not
  asked for a frame in every pass, whatever its state. Asking can wait: wgpu's DX12 backend waits for
  the window's swap chain to take another frame, for a second at most, and then goes on. Every panel
  in a window of its own is asked in every pass of the editor, also while the editor has hidden it
  (under a menu or a dialog, or while the main window is minimized), so each window whose swap chain
  takes no frames adds a second to every pass. The editor answered clicks seconds late on PCs with a
  graphics card while its processor rested (reported for 0.21.14). With the patch

  - a window the system reports as hidden or minimized is not asked, once it has shown its first
    frame;
  - a window that kept a pass waiting for that second is left alone for a while (2 s, then longer
    each time in a row, five minutes at most) and says so in the log. It is asked in every pass all
    the same while the user works in it (it has the focus, or the pointer is over it and moved or
    pressed within the last 3 s), and at once when it moves or changes size, or when another window
    of the app that took no frames takes them again. The user leaving it is no reason to ask. While
    no window of the app has the focus it is left alone for 15 s at most, and the pass that asked it
    wakes the app in time for the next ask: the second costs nobody anything then, and a window
    that comes into sight again shows what the app does now;
  - a pass that leaves a window alone that is seen rests for 10 ms when no frame of any window was
    presented since that window's turn in the pass before, once a pass at most: nothing else paces
    an app that draws without a break then. (A frame of two passes can rest once.)

  What is drawn meanwhile reaches the textures as before, and a screenshot is served as before.

  That a hidden window's swap chain takes no frames on a graphics card is a suspicion: the machines
  the checks run on draw in software, where no window ever waited. The second rule holds whatever the
  reason is, and its log line names the window's state.

  The log names the main window `the main window` and any other one `window` with the four digits
  of its viewport; the app's `slow frame` lines put the same digits beside the panel's name. The
  lines about a window (it took no frame, it takes frames again, its paint was slow) are counted
  for each window and kind: two seconds apart at least, and after 200 of them one a minute at most,
  each saying how many were left out since the last.

- `src/slow_paints.rs` and `Painter::paint_and_update_textures` in `src/winit.rs` (the paint itself
  is `Painter::paint_now` now, unchanged but for the times it notes): a paint that takes 300 ms or
  longer writes a line to the log with the time of each call that can wait for the graphics card or
  the screen (setting the surface up again, the wait for the next frame, handing the drawing over,
  presenting), counted as said above. The app's own
  record of slow frames (`crates/ui-egui/src/slow_frames.rs`) gives the window of a floated panel
  the whole time of its paint without the call, and does not see the paint of the main window,
  which runs after the app's code. It changes nothing a paint does.

## When the folder can go

When the egui revision the editor pins leaves hidden windows alone and does not wait a second for a
window in every pass, and the log line of a slow paint is no longer wanted: point `egui-wgpu` in the `[patch.crates-io]` of `editor/Cargo.toml` at that
revision again, remove it from `[patch."https://github.com/storytold/egui.git"]`, let Cargo update
`editor/Cargo.lock`, and remove this folder; take the lines that test this copy out of
`.github/workflows/checks-app.yml`, and the two sections about it out of
`editor/docs/performance.md`. When the revision moves earlier than that, copy `src/` and the
manifest from the new revision, put the patches back in (every patched place says `NTMapp:`), and
name the new revision above.
