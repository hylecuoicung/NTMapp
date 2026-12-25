//! NTMapp: what a PSD can't keep of a document, so that File › Save doesn't take it for the
//! document's own file (upstream #22567). Upstream's #25019, still open, would also refuse every
//! Color Lookup layer made here and every type layer in a shape.

use photocraft_doc::{Adjustment, Document, Layer, LayerContent, SmartObject, SmartSource};

use super::{Ex, effect_blends, filter_stack, preserved_blocks};

/// What a PSD or PSB of `doc` would leave out or change, by the writer's own checks: blend modes
/// PSD has no form for, adjustments the writer can't write, smart filters too large for a file, and
/// type it can only write as pixels. Empty when the file holds the document, so that saving to it saves the
/// document. `filter_name` gives what the app calls a filter's command. Nothing is rendered and no
/// linked file is read.
///
/// The writer also warns about things that stay in the file, editable and with the same look: how a
/// Color Lookup interpolates (every layer made here is tetrahedral, which PSD can't say), a Channel
/// Mixer rewritten for the document's mode, and type in a shape (a click in one with the Type tool)
/// written as type in the shape's box. Those are no reason to turn a save away.
pub fn losses(doc: &Document, filter_name: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut lost = Vec::new();
    for (_, _, l) in doc.walk() {
        if !l.blend.has_psd_equivalent() {
            lost.push(format!("layer \"{}\": the {} blend mode", l.name, l.blend.label()));
        }
        for effect in &l.effects.items {
            for mode in effect_blends(effect).into_iter().flatten().filter(|m| !m.has_psd_equivalent()) {
                lost.push(format!("layer \"{}\": the {} blend mode of its {}", l.name, mode.label(), effect.label()));
            }
        }
        match &l.content {
            LayerContent::Adjustment(a) if dropped(doc, l, a) => lost.push(format!("layer \"{}\": the {} adjustment", l.name, a.label())),
            LayerContent::Text(t) if t.psd_raw.is_none() && photocraft_text::psd::build_tysh(t, doc.resolution_dpi, None).is_none() => {
                lost.push(format!("layer \"{}\": its type as editable text", l.name));
            }
            LayerContent::Smart(sm) => changed_filters(l, sm, filter_name, &mut lost),
            _ => {}
        }
    }
    lost
}

/// Whether the writer leaves adjustment `a` of `l` out: a monochrome Channel Mixer in a CMYK
/// document, unless its imported block still says it, or a kind PSD has no key for.
fn dropped(doc: &Document, l: &Layer, a: &Adjustment) -> bool {
    // Every other kind is always written, and a Color Lookup would encode its whole table here.
    if !matches!(a, Adjustment::ChannelMixer { .. } | Adjustment::Unsupported { .. }) {
        return false;
    }
    let (mut kept, mut made, mut said) = (preserved_blocks(l), Vec::new(), Vec::new());
    Ex::adjustment_blocks(doc.pixel_format().mode, l, a, &mut kept, &mut made, &mut said);
    made.is_empty() && !said.is_empty()
}

/// The smart filters of `sm` the writer leaves out or blends another way. An imported stack nobody
/// edited is written from the file's own record, whatever is in it. A filter PSD has no form for is
/// kept in our own block, so it is lost only when the stack is too large for one.
fn changed_filters(l: &Layer, sm: &SmartObject, filter_name: &dyn Fn(&str) -> String, lost: &mut Vec<String>) {
    if sm.smart_filters.is_empty() {
        return;
    }
    let stack = filter_stack(sm);
    let record = sm.psd_raw.as_deref().and_then(|d| crate::smart_map::parse_sold(d));
    let as_read = |t: crate::smart_map::Placed| t.stack.as_ref() == Some(&stack) && sm.source == (SmartSource::Linked { path: t.idnt });
    let kept = || crate::own_filters::OwnFilters::of(&stack.filters).is_none_or(|own| own.data(&[]).is_some());
    if record.is_some_and(as_read) || kept() {
        return;
    }
    for f in &stack.filters {
        if let Err(why) = crate::smart_map::item_for_filter(f) {
            lost.push(format!("layer \"{}\": the smart filter {} ({why})", l.name, filter_name(&f.command)));
        } else if let Some(part) = crate::smart_map::unsaid(f) {
            lost.push(format!("layer \"{}\": {part} of its smart filter {}", l.name, filter_name(&f.command)));
        }
    }
}

#[cfg(test)]
mod tests;
