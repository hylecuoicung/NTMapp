# Camera Raw Local Adjustments (Linear and Radial Gradient masks)

Camera Raw's **Local Adjustments** confine a set of develop sliders to part of the picture. They
are this fork's own work: the behaviour follows Adobe's public description of the Masking panel,
and the maths is plain geometry plus the develop pipeline this editor already has. It does not
claim numerical identity with Adobe's develop pipeline.

## Where they are edited

Since PhotoCraft 0.24 the RAW Develop dialog, its settings type and the develop itself come from
craft-libs (`craft::imaging::ui::raw_develop::RawDevelopWorkspace`, `RawDevelopSettings`,
`craft_develop`). They know no masks and offer no place to add a panel, so the masks are edited in
a window of their own, **Filter › Local Adjustments…**, outside that dialog:

* They are kept as a list of their own beside the settings, under `masks` in `filter.cameraRaw`'s
  parameters, and developed after the settings (`crates/algo/src/camera_raw/masks.rs`,
  `crates/engine-core/src/cmd/lens_cmds/raw_masks.rs`). This is the form 0.23.x stored, so a
  document saved by 0.23.x with a Smart Filter that has masks opens, renders as before, and edits
  in the new window.
* RAW Develop leaves them alone: opening such a Smart Filter there says in the status line how
  many local adjustments it has and points to Filter › Local Adjustments…; its preview is without
  them, and OK writes its settings into the filter and keeps the masks.
* Scripts and agents make and change them with `filter.cameraRaw` and
  `layer.smartFilter.setParams` (see Automation).

## What a mask is

A mask has a **shape**, an **Amount**, an **Invert** switch and its own **sliders**: Exposure,
Contrast, Highlights, Shadows, Whites, Blacks, Temperature, Tint, Vibrance, Saturation, Texture,
Clarity and Dehaze, in the units of the global panels of the same names.

| Shape | Where it applies |
|---|---|
| Linear Gradient | Full effect at the **start** point, none at the **end** point, a straight ramp between them along the line joining them. Beyond the start it is full, beyond the end it is none. |
| Radial Gradient | Inside an ellipse at the **center** with a half-width and a half-height (as fractions of the picture's width and height), turned by **Angle** degrees clockwise. The effect is full inside and fades to none at the edge over the outer **Feather** percent of the radius. Feather 0 is a hard edge about a pixel wide. |

Invert swaps covered and uncovered. Positions are stored as fractions of the picture (0 at the
left or top, 1 at the right or bottom), so a mask keeps its place on the reduced preview and on the
full image, and may sit up to one picture's width outside it.

## How it develops

The picture is developed with the global sliders first. Then each active mask, in list order,
develops a copy of that result with the mask's sliders alone (the same stages, with the document's
encoding and the preview's pixel scale carried over), and the copy is mixed over the picture by
the mask's coverage times its Amount. So:

* masks stack, and a later mask sees the earlier ones' result;
* every slider means what it means in the global panels;
* alpha is never touched;
* a mask that is switched off, has Amount 0 or all sliders at 0 changes nothing, and a filter
  with only such masks is an identity.

Each active mask costs one more develop pass, so at most **16** masks are kept. The develop with
masks runs on the CPU.

## Using it

Choose **Filter › Local Adjustments…**. The window works on:

* the **Camera Raw Smart Filter** of the active Smart Object: the filter row picked in the Layers
  panel, else the top Camera Raw filter. A Camera Raw filter row's right-click menu also has
  **Local Adjustments…**. OK replaces that filter's masks in one step (Edit › Undo takes it back)
  and leaves its other settings as they are;
* any other layer Camera Raw can change: OK applies the masks once, as `filter.cameraRaw` with
  only the masks. On a pixel layer that changes its pixels; on a Smart Object without a Camera Raw
  filter it adds one, which the window edits from then on.

The item is greyed when there is no such layer. In the window:

* **Add Linear Gradient** and **Add Radial Gradient** add a mask and pick it; **Mask** picks
  another; **Delete Mask** removes the picked one. At most 16.
* **On** switches the picked mask off without losing it; **Amount** and **Invert** as described
  above; the place and size rows (in percent of the picture) and **Angle** and **Feather** for a
  radial one; then the mask's own **Adjustments**.
* The picked mask is drawn over the canvas. **Linear:** a filled handle at the start and an open
  one at the end; the two lines across the picture mark full effect and no effect. **Radial:** the
  centre handle moves the ellipse, the open handles on its axes set the width and the height, and
  a second outline shows where the feather begins. Drag a handle with the pointer. From the
  keyboard, use the rows: every value a handle sets has its own row in the window, which Tab
  reaches and the arrow keys step. The window is modal, so the keyboard stays in it.
* With **Preview** on, the canvas shows the picture developed through the masks. The window's own
  Cmd+Z steps back through its edits; Cancel changes nothing.

The open-time dialog for a raw file has no masks: the `.xmp` sidecar it writes has no place for
them. Open the raw, apply Filter › RAW Develop Filter… (as a Smart Filter to keep editing it), then
use Filter › Local Adjustments….

## Automation

`filter.cameraRaw` takes `masks`: an array of objects with `shape` (`"linear"` or `"radial"`),
`enabled`, `amount` (0–100), `invert`, `start` and `end` (linear), `center`, `radius`, `angle` and
`feather` (radial), and the slider names above. Everything is optional; a mask with only a shape
is a default mask without effect. A new setting must be valid: at most 16 masks, finite numbers,
`exposure` in −5…5, the other sliders and `feather` and `amount` in their ranges, `radius` from
0.001 to 2. A smart filter's stored settings are read leniently (the list is cut at 16 and every
number is bounded) so they still render; the Local Adjustments window opens such a list bounded
the same way, and refuses at OK a list it cannot store. `layer.smartFilter.setParams` with
`{"params": {"masks": [...]}}` replaces a Camera Raw Smart Filter's masks and keeps its settings.
The window itself is the desktop app's (`filter.localAdjustments`, a shell command); a headless
session has the two commands above.

## PSD

Masks have no verified Camera Raw Filter mapping. A PSD, PSB or layered TIFF has the filter with its
other settings where Photoshop reads it, and the whole filter, masks included, in a layer block of
this app (`ntSF`, `photocraft_io::own_filters`). Opened here again, the filter has its masks. The
layer's stored pixels show them too, so another program shows them until it renders the filter anew;
the save says which filters only this app can edit. A layer that another program or an older version
of this app has changed since then opens with the filters that program left, and a notice says so.
Masks also survive `.pcraft`, undo, and an edit of the filter in the dialog.

## Not yet

Masks inside the RAW Develop dialog itself (see the first section); Brush, Color Range, Luminance
Range, Depth Range, Select Subject, Select Sky and Select Background masks; mask subtraction and
intersection; a mask's own noise, sharpening, curve and color grading; and a GPU path for masks.
