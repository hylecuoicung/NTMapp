# Printing

File › Print renders the flattened document onto one PDF page (paper size and orientation,
position and scale, crop and registration marks, labels, colour handling) and hands that page
to a printer. The rendering is `print_cmds.rs` in `photocraft-engine`, shared by the dialog, the
batch commands and automation (`file.print`, `file.printOneCopy`); this page is about the hand-off.

Print and Print One Copy from the menu or the keyboard apply an open Free Transform first, as Save and
Export do, so the paper shows what the canvas does. A script is told to commit or cancel it (NTMapp;
upstream prints the picture from before the box).

The label and the description are 8 pt text in the PDF's own Helvetica when its encoding (WinAnsi)
has every letter. Otherwise, for Vietnamese or a text of several lines, the text engine draws the whole
text as outlines with the app's fonts, at most 4000 characters of it (NTMapp; upstream prints `?` for
each letter WinAnsi lacks).

## Paper sizes

The Print dialog's named Paper entries and `file.print`'s named `paper` values use the paper table
in `print_cmds.rs` (portrait sizes in points). `file.print` also accepts a custom `[width, height]`
in points. Both produce a portrait PDF page:

| Name | Size |
|---|---|
| `letter`, `legal`, `tabloid` | 8.5 × 11, 8.5 × 14, 11 × 17 in |
| `a3`, `a4`, `a5`, `a6` | ISO A3/A4/A5/A6 |
| `4x6`, `5x7` | 4 × 6, 5 × 7 in |
| `postcard`, `double-postcard` | Japanese postcard はがき 100 × 148 mm (283.46 × 419.53 pt), 往復はがき 148 × 200 mm |
| `b5`, `b4` | JIS B5 182 × 257 mm (515.91 × 728.50 pt), JIS B4 257 × 364 mm (728.50 × 1031.81 pt) |
| `l`, `2l`, `kg` | L判 89 × 127 mm (252.28 × 360.00 pt), 2L判 127 × 178 mm, KG判 102 × 152 mm |
| `6cut`, `4cut` | 六切 203 × 254 mm (575.43 × 720.00 pt), 四切 254 × 305 mm (720.00 × 864.57 pt) |

Names are matched case-, space- and punctuation-insensitively, and the customary Japanese names
are aliases: `はがき`/`ハガキ`/`葉書`/`ポストカード`, `往復はがき`, `JIS B5`/`B5 (JIS)`, `JIS B4`/`B4 (JIS)`,
`L判`/`Lサイズ`/`L-size`, `2L判`, `KG判`, `六切`/`6切`, `四切`/`4切`. A size not in the table can be
given as points (`[width, height]`), which is what the dialog's Custom row does.

## Positioning the preview

Drag the visible image on the paper to change Top and Left. Starting a drag switches Center
off using the currently resolved layout, including Scale to Fit Media, so the image stays at
the grab point. Top/Left stay visible but disabled while Center is on, keeping the dialog and
paper stationary when a drag enables them. Position fields accept negative values in inches, centimetres or millimetres;
the stored command parameters are inches from the sheet's top-left. Manual positions are
bounded to ±10000 inches. Height, width and paper dimensions retain their positive fields.

The preview converts egui point displacement to PDF points using its paper display scale.
No extra Retina pixel factor is needed: painting and pointer input both use egui points.
Emulsion Down reverses the horizontal position change to match the mirrored output. The image
is clipped to the paper; any visible portion remains a drag target. A completely off-page image
can be recovered with Top/Left or Center. These controls affect print parameters only, and
the preview and generated PDF continue to share `print_cmds::layout`.

## Routes to the printer

| Route | When | What the user sees |
|---|---|---|
| **`craft-print`** (`lp` on CUPS, the Windows spooler) | `lp` is on the path (macOS, Linux, the Flatpak, which bundles it) and CUPS lists a printer, or on Windows | `Sent to the printer (request id is Office-42)` |
| **CUPS over IPP** (`photocraft-ipp`) | No `lp` on the path and a print server answers: `CUPS_SERVER`, then `/run/cups/cups.sock`, `/var/run/cups/cups.sock`, `/private/var/run/cupsd`, then `localhost:631`; always for a `printServer` named in the request | `Sent to the printer (job 42 on Office)` |
| **Print portal** (`org.freedesktop.portal.Print`, desktop app on Linux) | Linux only (the Flatpak included): no print server reachable or no printer set up (including when `lp` is there but CUPS lists no printer and none was named), or always with `PHOTOCRAFT_PRINT_PORTAL=1`. Elsewhere a missing route is an error | The system print dialog, seeded with the copies and paper; the outcome goes to the log |
| **Print to PDF** | `output` given (the Output field of the dialog) | The file; nothing is spooled unless `send` is true |

A route that exists but fails (an unknown printer, a job the queue refuses) is an error; only a
missing route (no `lp`, no print server, no printer) moves on to the next one. With no printer
named and no default, the only printer takes the job on the `lp` and IPP routes; Windows needs
a named or default printer.

The IPP client is in-process, pure Rust (RFC 8010/8011: `CUPS-Get-Printers`, `CUPS-Get-Classes`,
`CUPS-Get-Default`, `Print-Job` with the PDF as the document), so no `lp` binary is needed. It
only sees queues the server has, not driverless network printers, which is why the Flatpak
bundles `lp`/`lpstat` (the manifest's `cups-client` module) and grants `--socket=cups` (the
host's CUPS socket) and `org.freedesktop.Avahi` (`lpstat -e` finds driverless printers). On a
system without CUPS, or in a sandbox without the socket, the app falls back to the print portal,
whose dialog runs outside the sandbox.

## Which printer

The dialog's Printer field, or `"printer"` in the command, names a queue (case-insensitively; a
CUPS class counts, as with `lp -d`).
Left empty, the server's default printer is used; without a default, the only printer; with
several and no default, the error names them. With no printer at all, the portal takes over when
it is available, otherwise the error says to add one in the system settings or print to PDF.

`file.printers` lists what the print server knows: `{"printServer": "host[:port]|socket"}`
is optional and defaults to the system's CUPS; the result is
`{server, default, printers: [{name, info, state, acceptingJobs, default, class}]}`, or an empty list
with a `note` when no server answers. `"printServer"` on `file.print` sends one job to a named
server; `"dryRun": true` renders the page and reports the equivalent `lp` command without
spooling.

## Settings chosen in Properties… (Windows, NTMapp)

A page of only RGB or gray pixels and crop marks is drawn on the printer directly. A picture with an
embedded colour profile the printer is to manage, a CMYK page, a label or a description goes to the
printer as a PDF. Both use what was chosen in the driver's own window (Properties…: tray, paper type,
quality and the rest), with the dialog's Grayscale and Two-sided:

- The PDF's job carries the settings (`craft_print::Job::driver_settings`) and `craft-print` merges them:
  the job decides the copies, the paper, its orientation, and Grayscale and Two-sided when they are
  chosen in Print; the driver keeps the rest. Settings on a form of the driver's own that is the page's
  size, such as a borderless A4 it lists next to the plain one, print on that form. When the driver
  can't read the settings, or replaces the paper type, resolution or quality in them for this page, the
  page prints without them and the status line says so. Upstream refuses every such page once settings
  are chosen.
- A direct print writes Grayscale and Two-sided into the driver's settings (`dmColor`, `dmDuplex`), and
  with Grayscale its pixels are gray already, for a driver that has no use for the setting. Left open in
  Print, what was chosen in Properties… stays. Upstream drops both choices.
- The copies of a direct print are pages of one document, so with Two-sided the second copy is on the
  back of the first. As a PDF every copy starts a sheet of its own.

## Orientation (Windows)

On Windows the paper and its orientation are chosen in the Print dialog, and the printer's driver is
given them with the print (NTMapp; upstream stops when the driver is set to another paper). A paper
chosen in the driver's own window (Properties…) becomes the dialog's.
`file.print.page {"orientation": "portrait|landscape"}` does the same for scripts: it returns the
turned settings as `printerSettings`, with the page they give. A print sent to a Windows printer
whose layout is the driver's paper the other way round (a landscape layout, portrait settings)
turns the settings to the layout before printing; one on another paper puts them on the layout's
paper. The print stops only when the driver then still gives another page (it has no such paper):
more than half an inch off in all, so a print without borders, whose page is some millimetres larger
than the paper, goes through and lies centred on it.

Before the first print the dialog starts on A4 (`START_PAPER`; upstream on US Letter).

Scale to Fit Media fills the printable area the driver reports for that page (`printable` in
`file.print.page`), so borderless paper prints edge to edge (#7782). The area turns with the
paper, and a print sent to a Windows printer reads it from the driver itself. Without a driver
page (CUPS, IPP, a PDF or a preview) it fits the paper less an 18 pt margin, as before.

## A printer that does not answer (NTMapp)

Listing the printers and opening a printer's own settings call into the system's spooler and the
printer's driver. For a printer shared from another computer those calls go over the network and
can stay out for minutes, or for good when that computer is off or unreachable. Made on the thread
that draws the window they stopped it, and it could not be closed (upstream #18223, open). In this
fork, with the Print dialog open, nothing that talks to the spooler or a driver runs on the
window's thread:

- The Print dialog (craft-libs' `HostedPrint` since PhotoCraft 0.24) calls no printer itself: it
  files requests, and `crates/ui-egui/src/dialogs/file_ui/print.rs` answers them. Upstream answers
  them on the window's thread; here they go to a thread of their own, the asking thread
  (`print_cmds::dialog_lists` and `print_cmds::dialog_settings`, in
  `crates/engine-core/src/cmd/print_cmds/asking.rs`), and each answer is taken on a later frame.
  One question is out at a time; they all hold the spooler lock anyway.
- While the list is out the dialog shows the printers of the last listing in this process (none
  before the first one) and asks again by itself about every 40 ms, without input. A kept list
  that does not have the chosen printer is not shown, so the chosen printer and its driver
  settings stay until a fresh list arrives.
- The system's printers are listed with `craft_print::printer_queues()`: the queues' names and
  the default one, without asking each printer what it can do. Asking each one made the listing
  take as long as the slowest printer.
- Properties… (the button the dialog has on Windows) asks for the driver's own window on the
  asking thread, where it opens as a window of its own. While it is out the line under the preview
  says so and where to look (behind the app's window, on the taskbar), and Print is unavailable:
  the print would go out with the settings being replaced there. The settings chosen come back
  when it closes, with the paper they print on, asked on the same thread; chosen for a printer the
  dialog has left since, they are dropped. The window has
  no owner on purpose: an owner on another thread ties the two threads' input together, and a
  driver that stalls would then stop the app's input again.
- A wait is said under the preview: "Waiting for the printer…" after 0.4 s, and after 8 s for how
  long, with what usually holds a printer that long. `photocraft.log` says when the driver was
  asked and when its window closed, with the time between; a listing that took 500 ms or more is
  logged with its time. No printer's name goes to the log.
- The new dialog has no driver page and no Orientation buttons, so the fork's earlier
  `print_cmds::dialog_page` question is gone with them. `file.print.page` is still a command for
  scripts.
- Printing itself runs as a background job, as upstream's does. Print One Copy checks the
  remembered printer against the last listing in this process and asks the spooler nothing on the
  window's thread.
- A print that is still out holds the window's close back once, saying so in the status bar. A
  second close goes through: a print to a printer that does not answer never finishes and cannot
  be cancelled once sent.

What stays: a driver that never comes back holds the spooler lock, so nothing prints to any
printer until the app is started again; Save as PDF still works. None of this was tried on
Windows by us: the fork is built on GitHub and tested by its users.

## Results

`file.print` returns `sent`, `backend` (`lp`, `windows`, `ipp`, `portal`), `spooler` (where the
job went) and `pdf` (the page's path, only when `output` named one).

## Environment

| Variable | Effect |
|---|---|
| `CUPS_SERVER` | The print server, as CUPS itself reads it: `host[:port]` or a socket path |
| `PHOTOCRAFT_PRINT_PORTAL=1` | Always use the system print dialog (the portal) instead of `lp` or CUPS directly |
| `PHOTOCRAFT_PRINT_PORTAL=0` | Never use the portal; a missing print server is then an error |

## Verification

- `crates/ipp/src/tests.rs`: the client against a fake CUPS over TCP and a Unix socket:
  printer listing with state and default, the default printer and its absence, `Print-Job`
  with the document and the job id, chunked and content-length replies, HTTP and IPP error
  statuses, broken replies.
- `crates/engine/src/print_cmds/tests.rs`: the paper sizes and their alternative names (the Japanese
  ones included) and the PDF pages they produce; printer resolution (requested, default, only one,
  several without a default, unknown, none); a complete `file.print` against a fake CUPS
  (printer URI, copies, job name, document format, the PDF itself) and `file.printers`;
  `lp` taking the job when it is on the path; the IPP route when it is not (a child process
  with an empty path); the app's spooler when preferred, as the fallback without a printer, and
  skipped when a server is named; print to PDF untouched.
- `apps/photocraft/src/print_portal.rs`: the request path rule and the paper/copies seeding of
  the dialog (PWG names for the standard papers, millimetres for custom sizes).
