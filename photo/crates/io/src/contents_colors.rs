//! NTMapp: the colours a smart object's contents are rendered in, shared by the canvas (engine) and
//! the PSD writer, so that a file holds what the canvas shows. Moved here from the engine's
//! `color_cmds` and `smart_cmds`.

use std::sync::{Arc, Mutex, Weak};

use craft_cms::{Builtin, CmsError, ColorSpace, Intent, Profile, SampleKind, Transform};
use photocraft_color::{ColorMode, PixelFormat, SampleType};
use photocraft_doc::Document;
use photocraft_geom::{Rect, TILE_SIZE};
use photocraft_raster::Surface;

/// ICC colour space of a document mode.
pub fn mode_space(mode: ColorMode) -> ColorSpace {
    match mode {
        ColorMode::Grayscale | ColorMode::Bitmap | ColorMode::Duotone => ColorSpace::Gray,
        ColorMode::Cmyk => ColorSpace::Cmyk,
        ColorMode::Lab => ColorSpace::Lab,
        _ => ColorSpace::Rgb,
    }
}

/// Working (default) profile of a mode.
pub fn working_profile(mode: ColorMode) -> Arc<Profile> {
    Arc::new(craft_cms::builtin::default_for(mode_space(mode)).unwrap_or(Builtin::Srgb.profile()).clone())
}

/// Parses ICC bytes, caching by allocation so repeated lookups for the same document are free.
pub fn profile_from_bytes(bytes: &Arc<Vec<u8>>) -> Result<Arc<Profile>, CmsError> {
    type Cache = Mutex<Vec<(Weak<Vec<u8>>, Arc<Profile>)>>;
    static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    {
        let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
        c.retain(|(w, _)| w.strong_count() > 0);
        if let Some((_, p)) = c.iter().find(|(w, _)| w.as_ptr() == Arc::as_ptr(bytes)) {
            return Ok(p.clone());
        }
    }
    let p = Arc::new(Profile::parse(bytes)?);
    cache.lock().unwrap_or_else(|e| e.into_inner()).push((Arc::downgrade(bytes), p.clone()));
    Ok(p)
}

/// The document's embedded profile, when it parses and fits its mode.
pub fn embedded_profile(doc: &Document) -> Option<Arc<Profile>> {
    doc.icc_profile.as_ref().and_then(|b| profile_from_bytes(b).ok()).filter(|p| p.color_space == mode_space(doc.mode))
}

/// Converts one surface's colour channels with `t` into `to` (alpha copied). Surfaces whose
/// model is not `from` fall back to the generic per-pixel conversion.
pub fn convert_surface(s: &Surface, from: ColorMode, to: PixelFormat, t: &Transform) -> Surface {
    let sf = s.format();
    if sf.mode != from || t.inputs() != sf.mode.color_channels() || t.outputs() != to.mode.color_channels() || sf.alpha != to.alpha {
        return s.convert(to);
    }
    let (ss, ds) = (sf.channels(), to.channels());
    let to = PixelFormat { sample: sf.sample, ..to };
    // Default (untouched) pixel.
    let dp = s.default_pixel();
    let mut dpo = vec![0.0f32; ds];
    // The channel counts were matched to the transform above, so neither conversion below is refused.
    let _ = t.convert_f32(&dp, ss, &mut dpo, ds, true);
    let mut out = Surface::with_default(to, &dpo);
    // Convert every distinct tile once, in one parallel pass into a staging buffer, then store
    // them. Coordinates that share a tile (a filled background) share the converted one (#4531).
    let mut distinct: Vec<std::sync::Arc<photocraft_raster::Tile>> = Vec::new();
    let mut slot: std::collections::HashMap<*const photocraft_raster::Tile, usize> = std::collections::HashMap::new();
    let tiles: Vec<(photocraft_geom::TileCoord, usize)> = s
        .tiles()
        .map(|(c, tile)| {
            let i = *slot.entry(std::sync::Arc::as_ptr(tile)).or_insert_with(|| {
                distinct.push(tile.clone());
                distinct.len() - 1
            });
            (*c, i)
        })
        .collect();
    let tile_px = (photocraft_geom::TILE_SIZE * photocraft_geom::TILE_SIZE) as usize;
    let dst_len = tile_px * to.bytes_per_pixel();
    let kind = match sf.sample {
        SampleType::U8 => SampleKind::U8,
        SampleType::U16 => SampleKind::U16,
        SampleType::F32 => SampleKind::F32,
    };
    let mut converted = Vec::with_capacity(distinct.len());
    for batch in distinct.chunks(32) {
        let mut staging = vec![0u8; dst_len * batch.len()];
        {
            let sources: Vec<_> = batch.iter().map(|tile| tile.bytes()).collect();
            let jobs: Vec<(&[u8], &mut [u8])> = sources.iter().map(|bytes| &**bytes).zip(staging.chunks_mut(dst_len.max(1))).collect();
            let _ = t.convert_bytes_many(kind, jobs, ss, ds, true);
        }
        for bytes in staging.chunks(dst_len.max(1)) {
            let coord = photocraft_geom::TileCoord::new(0, 0);
            let mut surface = Surface::new(to);
            surface.tile_mut(coord).bytes_mut().copy_from_slice(bytes);
            converted.push(surface.tile(coord).cloned());
        }
    }
    for (coord, index) in tiles {
        if let Some(Some(tile)) = converted.get(index) {
            out.put_tiles([(coord, tile.clone())]);
        }
    }
    out
}

/// A composited buffer as a surface in `fmt`.
pub fn buffer_to_surface(buf: &photocraft_compose::Buffer, fmt: PixelFormat) -> Surface {
    let n = fmt.channels();
    let mut data = vec![0.0f32; buf.px.len() * n];
    for (p, out) in buf.px.iter().zip(data.chunks_exact_mut(n)) {
        photocraft_raster::from_rgba_into(&fmt, *p, out);
    }
    let mut s = Surface::new(fmt);
    if !buf.rect.is_empty() {
        s.write_region(buf.rect, &data);
    }
    s.prune();
    s
}

// NTMapp: from upstream #23746.
/// Untagged float RGB and gray sources, like documents widened by Image › Mode, hold linear light.
pub fn raster_profile(doc: &Document) -> Arc<Profile> {
    embedded_profile(doc).unwrap_or_else(|| match (doc.pixel_format().mode, doc.depth) {
        (ColorMode::Rgb, SampleType::F32) => Arc::new(Builtin::LinearSrgb.profile().clone()),
        (ColorMode::Grayscale, SampleType::F32) => Arc::new(craft_cms::builtin::linear_gray().clone()),
        _ => working_profile(doc.mode),
    })
}

/// Convert the composite before resampling, using the same transform for every band of a
/// File › Place job and every block of a later refresh. Matching profiles need no round trip.
pub struct RasterConversion {
    input: PixelFormat,
    output: PixelFormat,
    transform: Transform,
}

impl RasterConversion {
    /// From `src`'s own colours ([`raster_profile`]); `None` when they are `destination`'s already.
    pub fn new(src: &Document, output: PixelFormat, destination: &Profile) -> Result<Option<Self>, String> {
        Self::from_profile(src.pixel_format(), &raster_profile(src), output, destination)
    }

    /// [`Self::new`] from pixels in `input` and `source`'s colours.
    pub fn from_profile(mut input: PixelFormat, source: &Profile, output: PixelFormat, destination: &Profile) -> Result<Option<Self>, String> {
        // NTMapp: by colours, not bytes. Photoshop writes a profile in other bytes than ours, and the
        // round trip that made changes inks (black alone stops being black alone).
        if source.same_colors(destination) {
            return Ok(None);
        }
        let transform =
            Transform::new(source, destination, Intent::RelativeColorimetric, true).map_err(|e| format!("can't convert the smart object's colours: {e}"))?;
        // convert_surface keeps its input precision. Widen first, but narrow only after the transform.
        if output.sample.bits() > input.sample.bits() {
            input.sample = output.sample;
        }
        Ok(Some(Self { input, output, transform }))
    }

    /// The whole of `src`, converted.
    pub fn flatten(&self, src: &Document) -> Surface {
        composite_in_blocks(src, self.output, Some(self))
    }

    /// `src` in `rect`, converted.
    pub fn composite(&self, src: &Document, rect: Rect) -> Surface {
        self.convert(&photocraft_compose::composite_to_surface(src, rect, self.input, None))
    }

    fn convert(&self, surface: &Surface) -> Surface {
        let converted = convert_surface(surface, self.input.mode, self.output, &self.transform);
        if converted.format() == self.output { converted } else { converted.convert(self.output) }
    }

    /// A stack mode's combined pixels, converted.
    pub fn stack(&self, buf: &photocraft_compose::Buffer) -> Surface {
        self.convert(&buffer_to_surface(buf, self.input))
    }
}

/// Pixels per block of [`composite_in_blocks`]: the compositor's own bands are 8 Mpx, which for
/// most sources is the whole image again (a band and its f32 conversion are 32 bytes a pixel).
const BLOCK_PIXELS: u64 = 1 << 20;

/// [`photocraft_compose::flatten_to_surface`] of `src`, composited a block at a time so the float
/// composite and its conversion never cover more than [`BLOCK_PIXELS`]. Blocks are whole tiles,
/// so each block's tiles move into the result as they are: nothing is allocated outside the
/// block, and nothing is copied.
pub fn composite_in_blocks(src: &Document, fmt: PixelFormat, conversion: Option<&RasterConversion>) -> Surface {
    let b = src.bounds();
    let (bw, bh) = block_size(b.width());
    let mut out = Surface::new(fmt);
    // On the tile grid even if the bounds aren't, so no tile is shared by two blocks.
    let mut y = b.y0 - b.y0.rem_euclid(TILE_SIZE);
    while y < b.y1 {
        let y1 = y.saturating_add(bh);
        let mut x = b.x0 - b.x0.rem_euclid(TILE_SIZE);
        while x < b.x1 {
            let x1 = x.saturating_add(bw);
            let block = Rect::new(x, y, x1, y1).intersect(&b);
            if !block.is_empty() {
                let mut part = match conversion {
                    Some(c) => c.composite(src, block),
                    None => photocraft_compose::composite_to_surface(src, block, fmt, None),
                };
                out.put_tiles(part.take_tiles(block));
            }
            x = x1;
        }
        y = y1;
    }
    out.prune();
    out
}

/// Width and height of a block of [`composite_in_blocks`] for a `width`-pixel source: whole tiles,
/// the full width (up to [`BLOCK_PIXELS`] over one row of tiles) and as many rows of tiles as fit.
fn block_size(width: u32) -> (i32, i32) {
    let tile = TILE_SIZE.unsigned_abs() as u64;
    let across = u64::from(width.max(1)).div_ceil(tile) * tile;
    let bw = across.min((BLOCK_PIXELS / tile / tile).max(1) * tile);
    let bh = (BLOCK_PIXELS / bw / tile).max(1) * tile;
    (i32::try_from(bw).unwrap_or(TILE_SIZE), i32::try_from(bh).unwrap_or(TILE_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_whole_tiles_within_their_pixel_budget_however_wide_the_source() {
        for width in [1u32, 255, 4096, 5000, 300_000, u32::MAX] {
            let (bw, bh) = block_size(width);
            assert!(bw > 0 && bh > 0 && bw % TILE_SIZE == 0 && bh % TILE_SIZE == 0, "{width}: {bw}×{bh}");
            assert!(u64::from(bw.unsigned_abs()) * u64::from(bh.unsigned_abs()) <= BLOCK_PIXELS, "{width}: {bw}×{bh}");
        }
        assert_eq!(block_size(4096), (4096, 256));
        assert_eq!(block_size(1000), (1024, 1024));
        assert_eq!(block_size(300_000), (4096, 256));
    }
}
