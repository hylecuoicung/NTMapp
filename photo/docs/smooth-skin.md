# Smooth Skin

**Filter › Smooth Skin…** evens out skin in a portrait: blotches, uneven tone and the soft shadows
of wrinkles go, while pores, eyes, lips and hair keep their detail. It is this fork's own filter
(command `filter.smoothSkin`); the app does not load Photoshop plug-ins (see [plugins.md](plugins.md)).

## Using it

Choose **Filter › Smooth Skin…** with a pixel layer active. The dialog previews on the canvas at
full resolution, so what it shows is what OK applies. On a Smart Object the filter is recorded as
a smart filter and can be hidden, edited or removed later. An active selection limits the change.

| Control | Range | Default | What it does |
|---|---|---|---|
| Amount | 0–100 % | 60 | How much of the unevenness is taken out. 0 leaves the picture as it is. |
| Radius | 1–100 px | 12 | The size of the unevenness that is smoothed. Larger for a large face in a large picture. |
| Texture | 0–100 % | 50 | How much fine detail (pores, small hairs) stays. 100 keeps all of it; 0 smooths it as much as the rest. |
| Skin Only | on/off | on | Changes only skin tones, found by colour. Off smooths the whole layer (or the selection). |
| Skin Range | 0–100 % | 40 | How far from typical skin colours a pixel may be and still count as skin. Raise it when skin is left out; lower it when a skin-coloured background is taken in. |

From the command line or an agent:

```sh
photocraft-cli run portrait.jpg --cmd filter.smoothSkin --params '{"amount":70,"radius":20,"texture":60}' --out smooth.jpg
```

## What it does not do

- It does not find faces. Skin Only picks pixels by colour, so wood, sand or a beige wall in skin
  colours is smoothed too: use a selection to keep them out.
- A grayscale document has no colour to find skin by. There Skin Only has no effect and the whole
  layer (or the selection) is smoothed.
- It does not remove a sharp spot (a mole, a pimple with a hard edge): that is an edge, and edges
  are kept. Use the healing tools for those.
- As a smart filter it stays editable in a PSD, but only in this app: Photoshop has no such filter,
  so it shows the smoothed picture and does not list the filter. A layer that another program has
  changed opens here without it, and a notice says so.

## How it works

`photocraft_algo::skin` splits the picture into luma and two chroma planes. An edge-preserving
smoothing of each plane (the guided filter Reduce Noise uses) gives the even skin: it flattens what
varies little inside its window and keeps what varies much. What it took out of the luma is split
by a small Gaussian into coarse unevenness and fine texture: Amount takes the unevenness out,
Texture decides how much of the fine part stays. Skin Only multiplies the change by a feathered
mask of skin tones, the same colour model as Select › Color Range › Skin Tones
(`photocraft_algo::selection::skin_tones`).

The filter reads `2 × radius` pixels plus a few around each tile, and a tile comes out the same
whatever the tiling. Samples that are not numbers and fully transparent pixels are left as they
are.
