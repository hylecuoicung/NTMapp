//! NTMapp: the smart filters a PSD has no form for (Smooth Skin, the masks of Local Adjustments, most adjustments, some
//! blend modes), kept in a layer block of our own beside the placed-layer record. So is a Camera Raw filter with a
//! transfer curve: it develops with that curve, and the record can't say which.
//!
//! The record's `filterFX` holds what Photoshop knows: the filters PSD has a form for, a Camera Raw filter without its
//! masks. When that is not the whole stack, `ntSF` holds the stack as JSON, in order: a filter of the record's own list
//! by its place there, any other one written out. Other programs skip the block.
//!
//! The block names the record it was written beside (its BLAKE3). A program that doesn't know the block, or a version
//! of this app from before it, may keep it and still change the layer. The layer then has another record, and only that
//! one counts: it goes with the pixels that program drew.

use craft_psd::{PsdFile, TaggedBlock};
use photocraft_doc::SmartFilter;
use serde_json::{Value, json};

use crate::smart_map::{Placed, has_transfer_curve, item_for_filter, unsaid};

pub(crate) const PSD_KEY: [u8; 4] = *b"ntSF";
const VERSION: u32 = 1;
const MAX_BYTES: usize = 16 << 20;

/// The whole smart filter stack of a layer whose placed record can't hold it.
#[derive(Clone, Debug)]
pub struct OwnFilters {
    /// For each filter its place in the record's own list, or the filter itself.
    stack: Vec<Value>,
    /// What only this app reads, by name. Empty for a stack that came from a file, and for one whose filters other
    /// programs can edit as well.
    named: Vec<String>,
}

impl OwnFilters {
    /// What `filters` need beside the list [`crate::smart_map::filter_fx`] writes of them; `None` when that says it all.
    pub(crate) fn of(filters: &[SmartFilter]) -> Option<Self> {
        let (mut stack, mut named) = (Vec::new(), Vec::new());
        let mut place = 0usize;
        for f in filters {
            let item = item_for_filter(f).is_ok().then_some(place);
            place = place.saturating_add(usize::from(item.is_some()));
            match (item, unsaid(f)) {
                (Some(item), None) if !has_transfer_curve(f) => {
                    stack.push(json!(item));
                    continue;
                }
                (Some(_), None) => {}
                (Some(_), Some(part)) => named.push(format!("{part} of {}", f.command)),
                (None, _) => named.push(f.command.clone()),
            }
            stack.push(serde_json::to_value(f).unwrap_or_default());
        }
        stack.iter().any(|f| !f.is_number()).then_some(Self { stack, named })
    }

    /// The block's data beside the placed record `record`; `None` when it is more than a reader takes.
    pub(crate) fn data(&self, record: &[u8]) -> Option<Vec<u8>> {
        let data = serde_json::to_vec(&json!({"version": VERSION, "record": digest(record), "filters": self.stack})).ok()?;
        (data.len() <= MAX_BYTES).then_some(data)
    }

    /// What a save says about the filters only this app reads; `None` when there are none it could name.
    pub(crate) fn note(&self) -> Option<String> {
        (!self.named.is_empty()).then(|| format!("{} can only be edited in this app; other apps show the result", self.named.join(", ")))
    }

    /// Reads a block written beside `record`.
    fn read(data: &[u8], record: &[u8]) -> Option<Self> {
        let data = unpadded(data);
        if data.len() > MAX_BYTES {
            return None;
        }
        let mut block: Value = serde_json::from_slice(data).ok()?;
        if block.get("version") != Some(&json!(VERSION)) || block.get("record") != Some(&json!(digest(record))) {
            return None;
        }
        match block.get_mut("filters")?.take() {
            Value::Array(stack) => Some(Self { stack, named: Vec::new() }),
            _ => None,
        }
    }

    /// The filters themselves, `items` being the record's own list. Each item is taken once at most, in order, as
    /// [`Self::of`] writes them, so a block can't multiply what the record holds.
    fn filters(&self, items: &[SmartFilter]) -> Option<Vec<SmartFilter>> {
        let mut items = items.iter().enumerate();
        let filter = |f: &Value| match f.as_u64() {
            Some(place) => items.find(|(i, _)| *i as u64 == place).map(|(_, item)| item.clone()),
            None => serde_json::from_value(f.clone()).ok(),
        };
        self.stack.iter().map(filter).collect()
    }
}

/// Gives `placed`, read from `record`, the whole stack that our block `data` holds. A block that was written beside
/// another record changes nothing.
pub(crate) fn restore(placed: &mut Placed, data: &[u8], record: &[u8]) {
    if let Some(own) = OwnFilters::read(data, record)
        && let Some(stack) = &mut placed.stack
        && let Some(filters) = own.filters(&stack.filters)
    {
        stack.filters = filters;
        placed.own = Some(own);
    }
}

/// Takes our block out of a layer's preserved blocks.
pub(crate) fn take(blocks: &mut Vec<([u8; 4], Vec<u8>)>) -> Option<Vec<u8>> {
    let at = blocks.iter().position(|(key, _)| key == &PSD_KEY)?;
    let (_, data) = blocks.remove(at);
    blocks.retain(|(key, _)| key != &PSD_KEY);
    Some(data)
}

/// Puts `own` beside the placed record among a layer's `blocks`. `false` when it doesn't fit in a file.
pub(crate) fn put(blocks: &mut Vec<([u8; 4], Vec<u8>)>, own: &OwnFilters) -> bool {
    let Some(data) = record(blocks).and_then(|record| own.data(record)) else { return false };
    blocks.push((PSD_KEY, data));
    true
}

/// The placed record among a layer's blocks.
pub(crate) fn record(blocks: &[([u8; 4], Vec<u8>)]) -> Option<&[u8]> {
    [b"SoLd", b"SoLE"].into_iter().find_map(|key| blocks.iter().find(|(k, _)| k == key)).map(|(_, data)| data.as_slice())
}

/// Marks our blocks as written for a little-endian TIFF. Its writer drops a block whose layout it doesn't know, and
/// ours is text, the same in either byte order.
pub(crate) fn mark_little_endian(file: &mut PsdFile) {
    let layers = file.layer_info.iter_mut().flat_map(|info| &mut info.layers);
    let ours = |block: &&mut TaggedBlock| block.key == PSD_KEY;
    layers.flat_map(|layer| &mut layer.blocks).filter(ours).for_each(|block| block.signature = *b"MIB8");
}

fn digest(record: &[u8]) -> String {
    blake3::hash(unpadded(record)).to_hex().to_string()
}

/// `data` without the zeros a writer pads a block with.
fn unpadded(data: &[u8]) -> &[u8] {
    data.iter().rposition(|b| *b != 0).and_then(|last| data.get(..=last)).unwrap_or_default()
}
