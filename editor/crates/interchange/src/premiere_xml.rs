//! NTMapp: the FCP7 XML this fork writes for Premiere Pro, with clips of two sides as channel pairs.
//!
//! `craft-timeline` writes a clip that plays both channels of a stereo file as ONE audio clip item
//! with `sourcetrack/trackindex` 1. Premiere Pro reads that as the left channel alone
//! (storytold/filmcraft#6730, open). An audio clip item of this format is one source channel; a
//! stereo clip is two of them, linked, on two tracks that Premiere Pro marks as the halves of one
//! stereo track:
//!
//! ```text
//! <track currentExplodedTrackIndex="0" totalExplodedTrackCount="2" premiereTrackType="Stereo">
//!   <clipitem id="clipitem-2" premiereChannelType="stereo"> … <trackindex>1</trackindex> … </clipitem>
//!   <outputchannelindex>1</outputchannelindex>
//! </track>
//! <track currentExplodedTrackIndex="1" totalExplodedTrackCount="2" premiereTrackType="Stereo">
//!   <clipitem id="clipitem-3" premiereChannelType="stereo"> … <trackindex>2</trackindex> … </clipitem>
//!   <outputchannelindex>2</outputchannelindex>
//! </track>
//! ```
//!
//! A clip that plays two channels of a file with more of them is a pair of those two. So is the
//! sound of a nested sequence, of which neither half names a channel: Premiere Pro's own files have
//! it like that (the layout is in `tests/it/premiere_exchange.rs`).
//!
//! Both directions are passes over the document's text: [`export`] writes the pairs into what the
//! shared writer wrote (every byte it does not have to change stays the writer's), and
//! [`merge_stereo_pairs`] takes them out again before the shared reader sees the document, so a pair
//! comes back as the one clip it was. Where the channels of a pair are not simply those of a stereo
//! file, that one clip item has both `<sourcetrack>`s, which our copy of the reader takes as left and
//! right (`vendor/craft-timeline/README.md`). The plain Final Cut Pro XML export has no pairs.
//!
//! The track attributes, `premiereChannelType` and the two `trackindex` values are the ones the
//! issue reports Premiere Pro 25.6 showing stereo with; `outputchannelindex` (the format's own
//! element for the output a track plays on) is in the layout the issue points to, the reader's
//! fixture in craft-libs; the `<link>` entries between the halves have the form the writer already
//! uses for a clip's picture and sound. The format's reference also has a `groupindex` that the
//! links of a stereo pair share: the writer writes none, the issue names none, and none is added.
//! A mono clip on a stereo track stays one clip item, on the first half, as in Premiere Pro's own
//! files. Nothing here was checked in Premiere Pro itself.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use filmcraft_project::{AudioChannels, ItemId, MediaRef, Project, Track, TrackItem, TrackKind, Transition};
use roxmltree::Node;

use crate::{Error, ExportOptions, Report, Result};

/// The attributes of the two `<track>`s one stereo track is written as: its first half, its second.
const TRACK_HALF: [&str; 2] = [
    r#" currentExplodedTrackIndex="0" totalExplodedTrackCount="2" premiereTrackType="Stereo""#,
    r#" currentExplodedTrackIndex="1" totalExplodedTrackCount="2" premiereTrackType="Stereo""#,
];
/// On each clip item of a pair.
const STEREO_CLIP: &str = r#" premiereChannelType="stereo""#;

/// Write `sequence` as the FCP7 XML Premiere Pro imports: the document [`crate::export`] writes
/// for [`crate::Format::Fcp7Xml`], with each clip that plays two channels of a file, or a nested
/// sequence, as a pair of linked clip items, one per channel, on a pair of tracks.
pub fn export(project: &Project, sequence: ItemId, opts: &ExportOptions) -> Result<(Vec<u8>, Report)> {
    if project.sequence(sequence).is_none() {
        return Err(Error::NoSequence(sequence));
    }
    let mut report = Report::default();
    crate::warn_captions_left_out(project, sequence, &mut report);
    let project = &crate::fcp7_sound::prepare(project, sequence, &mut report);
    let text = crate::timeline_model::export_fcp7(project, sequence, opts, &mut report)?;
    let text = write_stereo_pairs(project, sequence, text, &mut report);
    Ok((text.into_bytes(), report))
}

// ---------------------------------------------------------------------------------------------
// The document
// ---------------------------------------------------------------------------------------------

/// The most nodes a document that is read may have to be searched for pairs: twice the shared
/// reader's own ceiling, as a document of pairs is up to twice the one the reader then gets.
const MAX_NODES: u32 = 4_000_000;

fn parse(text: &str, nodes_limit: u32) -> Option<roxmltree::Document<'_>> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit, ..Default::default() };
    roxmltree::Document::parse_with_options(text, opts).ok()
}

fn elements<'a, 'i>(n: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    n.children().filter(Node::is_element)
}

fn children<'a, 'i>(n: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    elements(n).filter(move |c| c.tag_name().name() == name)
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    elements(n).find(|c| c.tag_name().name() == name)
}

/// The trimmed text of an element without element children.
fn text_of<'a>(n: Node<'a, '_>) -> &'a str {
    n.text().map(str::trim).unwrap_or("")
}

fn child_text<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(n, name).map(text_of)
}

fn is_clip(n: &Node) -> bool {
    matches!(n.tag_name().name(), "clipitem" | "generatoritem")
}

/// The ids a clip item's `<link>` entries name.
fn link_refs<'a, 'i>(clip: Node<'a, 'i>) -> impl Iterator<Item = &'a str> {
    children(clip, "link").filter_map(|l| child_text(l, "linkclipref"))
}

/// The id of the `<file>` a clip item plays.
fn file_id<'a>(clip: Node<'a, '_>) -> Option<&'a str> {
    child(clip, "file")?.attribute("id")
}

/// The id of the nested `<sequence>` a clip item plays.
fn sequence_id<'a>(clip: Node<'a, '_>) -> Option<&'a str> {
    child(clip, "sequence")?.attribute("id")
}

/// The source channel (1-based) an audio clip item plays: its `sourcetrack/trackindex`.
fn channel<'a>(clip: Node<'a, '_>) -> Option<&'a str> {
    let source = child(clip, "sourcetrack")?;
    child_text(source, "mediatype").is_none_or(|m| m == "audio").then(|| child_text(source, "trackindex")).flatten()
}

/// A replacement of `at` in the document by `with`; an insertion when `at` is empty.
#[derive(Clone)]
struct Edit {
    at: Range<usize>,
    with: String,
}

fn insert(at: usize, with: impl Into<String>) -> Edit {
    Edit { at: at..at, with: with.into() }
}

fn replace(at: Range<usize>, with: impl Into<String>) -> Edit {
    Edit { at, with: with.into() }
}

/// `text[span]` with `edits` made. An edit inside a larger one goes with what that one replaces.
/// `None` when an edit does not lie on the text, which leaves the document as it was.
fn apply(text: &str, span: Range<usize>, mut edits: Vec<Edit>) -> Option<String> {
    // insertions at a point before a replacement that starts there, in the order they were made
    edits.sort_by_key(|e| (e.at.start, !e.at.is_empty(), std::cmp::Reverse(e.at.end)));
    let mut out = String::with_capacity(span.len() + edits.iter().map(|e| e.with.len()).sum::<usize>());
    let mut at = span.start;
    for e in &edits {
        if e.at.start < at || e.at.end > span.end {
            continue;
        }
        out.push_str(text.get(at..e.at.start)?);
        out.push_str(&e.with);
        at = e.at.end;
    }
    out.push_str(text.get(at..span.end)?);
    Some(out)
}

/// Where the spaces and tabs that lead up to `at` begin, when nothing else is on the line before it.
fn line_start(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut start = at.min(bytes.len());
    while start > 0 && matches!(bytes.get(start - 1), Some(b' ' | b'\t')) {
        start -= 1;
    }
    (start == 0 || bytes.get(start - 1) == Some(&b'\n')).then_some(start)
}

/// The indentation of the line `at` starts, empty when `at` is not the first thing on its line.
fn indent(text: &str, at: usize) -> &str {
    line_start(text, at).and_then(|start| text.get(start..at)).unwrap_or("")
}

/// `at` with the rest of its lines, when it has them to itself: taking it out leaves no blank line.
fn whole_lines(text: &str, at: Range<usize>) -> Range<usize> {
    match line_start(text, at.start) {
        Some(start) if text.as_bytes().get(at.end) == Some(&b'\n') => start..at.end + 1,
        _ => at,
    }
}

/// Where a new attribute goes in an element's start tag: after its last one, or after its name.
fn attributes_end(text: &str, n: Node) -> usize {
    let name_end = || {
        let from = n.range().start + 1;
        text.as_bytes().get(from..).and_then(|b| b.iter().position(|c| c.is_ascii_whitespace() || matches!(c, b'>' | b'/'))).map_or(from, |len| from + len)
    };
    n.attributes().map(|a| a.range().end).max().unwrap_or_else(name_end)
}

/// Where an element's end tag starts.
fn end_tag(text: &str, n: Node) -> Option<usize> {
    let range = n.range();
    text.get(range.clone())?.rfind("</").map(|at| range.start + at)
}

// ---------------------------------------------------------------------------------------------
// Export: one clip item of two sides becomes a pair
// ---------------------------------------------------------------------------------------------

/// The left and the right of an audio clip that Premiere Pro needs as a pair.
#[derive(Clone, Copy)]
enum Sides {
    /// These channels of its file, counted from 0.
    Channels(u16, u16),
    /// Those of a nested sequence's mix, which have no numbers.
    Nest,
}

/// What an audio clip plays on the left and on the right, as the mixer takes it, when the two are
/// not the same. A clip of one channel, of a mono file or of a generator is written as the shared
/// writer writes it.
fn sides(project: &Project, clip: &TrackItem) -> Option<Sides> {
    let picked = &clip.source_channels[..];
    if project.sequence(crate::common::base_item(project, clip.item)).is_some() {
        return matches!(picked, [] | [0, 1]).then_some(Sides::Nest);
    }
    let (_, m, _) = project.resolve_media(clip.item).filter(|(_, m, _)| matches!(m.media, MediaRef::File { .. }))?;
    let channels = m.info.audio()?.channels;
    // the mixer plays the first for one that the file does not have
    let own = |channel: u16| if u32::from(channel) < channels { channel } else { 0 };
    let (left, right) = match picked {
        [] if channels > 1 => (0, 1),
        [left, right, ..] => (own(*left), own(*right)),
        _ => return None,
    };
    (left != right).then_some(Sides::Channels(left, right))
}

/// Whether the mixer folds six channels of a clip into its two sides (5.1), of which a pair has the
/// first two.
fn is_surround(project: &Project, clip: &TrackItem) -> bool {
    match clip.source_channels.len() {
        0 => project.resolve_media(clip.item).and_then(|(_, m, _)| m.info.audio()).is_some_and(|a| a.channels == 6),
        picked => picked >= 6,
    }
}

/// Whether the shared writer's clip item for a clip can be the first half of its pair: one of a file,
/// on the left channel, or one of a nested sequence.
fn pairable(n: Node, sides: Sides) -> bool {
    n.has_tag_name("clipitem")
        && match sides {
            Sides::Channels(left, _) => file_id(n).is_some() && channel(n).and_then(|c| c.parse().ok()) == Some(u32::from(left) + 1),
            Sides::Nest => sequence_id(n).is_some(),
        }
}

/// A `<track>` of the document with the model's track it was written from.
struct TrackNodes<'p, 'a, 'i> {
    node: Node<'a, 'i>,
    track: &'p Track,
    /// Its clip and generator items, with the model's clips and their places on the track.
    clips: Vec<(Node<'a, 'i>, &'p TrackItem, usize)>,
    transitions: Vec<(Node<'a, 'i>, &'p Transition)>,
}

/// The `<track>`s of `media/<tag>` against the model's. The writer writes every track, and on it
/// every clip and transition in time order; `None` when the document does not have exactly those.
fn match_tracks<'p, 'a, 'i>(media: Node<'a, 'i>, tag: &str, tracks: &'p [Track]) -> Option<Vec<TrackNodes<'p, 'a, 'i>>> {
    let nodes: Vec<_> = child(media, tag).map(|m| children(m, "track").collect()).unwrap_or_default();
    if nodes.len() != tracks.len() {
        return None;
    }
    let pair = |node: Node<'a, 'i>, track: &'p Track| {
        let mut items: Vec<(usize, &TrackItem)> = track.items.iter().enumerate().collect();
        items.sort_by_key(|(i, c)| (c.start, *i));
        let clip_nodes: Vec<_> = elements(node).filter(is_clip).collect();
        let mut transitions: Vec<(usize, &Transition)> = track.transitions.iter().enumerate().collect();
        transitions.sort_by_key(|(i, t)| (t.start, *i));
        let transition_nodes: Vec<_> = children(node, "transitionitem").collect();
        if clip_nodes.len() != items.len() || transition_nodes.len() != transitions.len() || clip_nodes.iter().any(|n| n.attribute("id").is_none()) {
            return None;
        }
        Some(TrackNodes {
            node,
            track,
            clips: clip_nodes.into_iter().zip(items).map(|(n, (i, c))| (n, c, i)).collect(),
            transitions: transition_nodes.into_iter().zip(transitions).map(|(n, (_, t))| (n, t)).collect(),
        })
    };
    nodes.into_iter().zip(tracks).map(|(node, track)| pair(node, track)).collect()
}

/// The second half of a pair: where its `<link>` entries point.
struct Twin {
    id: String,
    track: usize,
    clip: usize,
}

/// A `<link>` entry to an audio clip item, laid out as the writer lays its own out.
fn link_xml(indent: &str, id: &str, track: usize, clip: usize) -> String {
    format!(
        "<link>\n{indent}  <linkclipref>{id}</linkclipref>\n{indent}  <mediatype>audio</mediatype>\n{indent}  <trackindex>{track}</trackindex>\n{indent}  <clipindex>{clip}</clipindex>\n{indent}</link>"
    )
}

struct Pairs<'p, 't> {
    project: &'p Project,
    text: &'t str,
    edits: Vec<Edit>,
    /// The number of the next new clip item id.
    next_clip: u64,
    /// A sequence of the document did not have the model's tracks and clips: it is left as written.
    unmatched: bool,
    /// Transitions between a clip that is a pair and one that is not, written on the first half only.
    one_sided: u32,
    /// Clips of six channels, of which the pair has two.
    surround: u32,
}

impl<'p> Pairs<'p, '_> {
    fn sequence(&mut self, node: Node, id: ItemId) {
        let (project, text) = (self.project, self.text);
        let (Some(seq), Some(media)) = (project.sequence(id), child(node, "media")) else { return };
        let matched = (match_tracks(media, "video", seq.tracks(TrackKind::Video)), match_tracks(media, "audio", seq.tracks(TrackKind::Audio)));
        let (Some(video), Some(audio)) = matched else {
            self.unmatched = true;
            return;
        };
        // sequences nested in this one are written where a clip first uses them
        for (n, clip, _) in video.iter().chain(&audio).flat_map(|t| &t.clips) {
            if let Some(nested) = child(*n, "sequence").filter(|s| child(*s, "media").is_some()) {
                self.sequence(nested, crate::common::base_item(project, clip.item));
            }
        }

        // Where every audio clip item is once the tracks with pairs are two, and the second halves.
        let mut moved: HashMap<&str, usize> = HashMap::new();
        let mut twins: HashMap<&str, Twin> = HashMap::new();
        let mut stereo_tracks: Vec<(&TrackNodes, Vec<Option<Sides>>)> = Vec::new();
        let mut number = 0;
        for t in &audio {
            number += 1;
            // a mono track plays a clip's two sides as one
            let two_sided = t.track.channels != AudioChannels::Mono;
            let stereo: Vec<Option<Sides>> =
                t.clips.iter().map(|(n, clip, _)| sides(project, clip).filter(|sides| two_sided && pairable(*n, *sides))).collect();
            let surround = t.clips.iter().filter(|(_, clip, _)| is_surround(project, clip)).count();
            self.surround = self.surround.saturating_add(u32::try_from(surround).unwrap_or(u32::MAX));
            for (n, ..) in &t.clips {
                moved.extend(n.attribute("id").map(|id| (id, number)));
            }
            if stereo.iter().all(Option::is_none) || end_tag(text, t.node).is_none() {
                continue;
            }
            number += 1;
            for ((n, _, place), _) in t.clips.iter().zip(&stereo).filter(|(_, s)| s.is_some()) {
                // the second half's place on its track, among the second halves
                let before = t.clips.iter().zip(&stereo).filter(|((_, _, other), s)| s.is_some() && other < place).count();
                let twin = Twin { id: format!("clipitem-{}", self.next_clip), track: number, clip: before + 1 };
                self.next_clip = self.next_clip.saturating_add(1);
                twins.extend(n.attribute("id").map(|id| (id, twin)));
            }
            stereo_tracks.push((t, stereo));
        }
        if twins.is_empty() {
            return;
        }

        // Every clip item that is linked to a pair is linked to both halves, and a link to a clip
        // item on a later audio track names that track's new number.
        let mut local = Vec::new();
        for (n, _, place) in video.iter().chain(&audio).flat_map(|t| &t.clips) {
            let own = n.attribute("id").unwrap_or_default();
            for link in children(*n, "link") {
                let Some(to) = child_text(link, "linkclipref") else { continue };
                if let (Some(track), Some(index)) = (moved.get(to), child(link, "trackindex"))
                    && child_text(link, "mediatype") == Some("audio")
                    && text_of(index).parse() != Ok(*track)
                {
                    local.push(replace(index.range(), format!("<trackindex>{track}</trackindex>")));
                }
                if let Some(twin) = twins.get(to) {
                    let pad = indent(text, link.range().start);
                    local.push(insert(link.range().end, format!("\n{pad}{}", link_xml(pad, &twin.id, twin.track, twin.clip))));
                }
            }
            // a pair that is linked to nothing: its halves are linked to each other
            if let (Some(twin), Some(track)) = (twins.get(own), moved.get(own))
                && !link_refs(*n).any(|to| to == own)
                && let Some(at) = child(*n, "labels").map(|l| l.range().start).or_else(|| end_tag(text, *n))
            {
                let pad = indent(text, at);
                let links = [link_xml(pad, own, *track, place + 1), link_xml(pad, &twin.id, twin.track, twin.clip)];
                local.push(insert(at, links.map(|l| format!("{l}\n{pad}")).concat()));
            }
            if twins.contains_key(own) {
                local.push(insert(attributes_end(text, *n), STEREO_CLIP));
                if sequence_id(*n).is_some() {
                    local.extend(child(*n, "sourcetrack").map(|s| replace(whole_lines(text, s.range()), "")));
                }
            }
        }

        // Without its second half no clip item may name one: a track that cannot be written as two
        // (it never is not) leaves the whole sequence as the writer wrote it.
        let mut halves = Vec::new();
        for (t, stereo) in stereo_tracks {
            let (range, pad) = (t.node.range(), indent(text, t.node.range().start));
            let Some(end) = end_tag(text, t.node) else {
                self.unmatched = true;
                return;
            };
            let output = |half: usize| insert(end, format!("  <outputchannelindex>{}</outputchannelindex>\n{pad}", half + 1));
            // The second half of the track: the right side of its pairs, under new ids.
            let mut second: Vec<Edit> = local.iter().filter(|e| range.start < e.at.start && e.at.end < range.end).cloned().collect();
            second.extend([insert(attributes_end(text, t.node), TRACK_HALF[1]), output(1)]);
            for ((n, ..), sides) in t.clips.iter().zip(&stereo) {
                let Some((twin, sides)) = n.attribute("id").and_then(|id| twins.get(id)).zip(*sides) else {
                    second.push(replace(whole_lines(text, n.range()), ""));
                    continue;
                };
                second.extend(n.attribute_node("id").map(|id| replace(id.range_value(), twin.id.as_str())));
                if let Sides::Channels(_, right) = sides {
                    let index = child(*n, "sourcetrack").and_then(|s| child(s, "trackindex"));
                    second.extend(index.map(|i| replace(i.range(), format!("<trackindex>{}</trackindex>", u32::from(right) + 1))));
                }
                // the file or the sequence is described where it is first used: here it is only named
                for source in ["file", "sequence"].into_iter().filter_map(|tag| child(*n, tag)).filter(|s| elements(*s).next().is_some()) {
                    if let Some(id) = source.attribute_node("id").and_then(|id| text.get(id.range_value())) {
                        second.push(replace(source.range(), format!("<{} id=\"{id}\"/>", source.tag_name().name())));
                    }
                }
            }
            for (n, transition) in &t.transitions {
                // a transition stays with the clips it joins: both are on the second half, or it is not
                let on_second = |clip| t.clips.iter().zip(&stereo).any(|((_, c, _), s)| s.is_some() && c.id == clip);
                let sides = [transition.from, transition.to];
                if sides.iter().flatten().count() == 0 || !sides.into_iter().flatten().all(on_second) {
                    second.push(replace(whole_lines(text, n.range()), ""));
                    self.one_sided = self.one_sided.saturating_add(1);
                }
            }
            let Some(second) = apply(text, range.clone(), second) else {
                self.unmatched = true;
                return;
            };
            halves.extend([insert(attributes_end(text, t.node), TRACK_HALF[0]), output(0), insert(range.end, format!("\n{pad}{second}"))]);
        }
        self.edits.extend(halves.into_iter().chain(local));
    }
}

/// Write the stereo clips of `text`, the shared writer's document for `sequence`, as pairs.
fn write_stereo_pairs(project: &Project, sequence: ItemId, text: String, report: &mut Report) -> String {
    const UNPAIRED: &str = "the stereo clips of a sequence were not written as channel pairs; Premiere Pro may import only their left channel";
    let paired = {
        // the writer's own document, whatever its size
        let Some(doc) = parse(&text, u32::MAX) else {
            report.warn(UNPAIRED);
            return text;
        };
        let Some(top) = child(doc.root_element(), "sequence") else { return text };
        let clip_number = |n: Node| n.attribute("id")?.strip_prefix("clipitem-")?.parse::<u64>().ok();
        let next_clip = doc.descendants().filter_map(clip_number).max().map_or(1, |n| n.saturating_add(1));
        let mut pairs = Pairs { project, text: &text, edits: Vec::new(), next_clip, unmatched: false, one_sided: 0, surround: 0 };
        pairs.sequence(top, sequence);
        if pairs.unmatched {
            report.warn(UNPAIRED);
        }
        if pairs.one_sided > 0 {
            report.push_n(
                crate::Level::Warning,
                "an audio transition between a stereo clip and a clip that is not stereo is on the first channel of the stereo clip only",
                pairs.one_sided,
            );
        }
        report.push_n(
            crate::Level::Warning,
            "a clip that plays six channels (5.1) has only the first two in the XML, left and right; check its other channels",
            pairs.surround,
        );
        if pairs.edits.is_empty() { None } else { apply(&text, 0..text.len(), pairs.edits) }
    };
    paired.unwrap_or(text)
}

// ---------------------------------------------------------------------------------------------
// Import: a pair becomes one clip item again
// ---------------------------------------------------------------------------------------------

/// Which half of a stereo track a `<track>` is (0 or 1), for the two tracks one is written as.
fn half<'a>(track: Node<'a, '_>) -> Option<&'a str> {
    (track.has_tag_name("track") && track.attribute("premiereTrackType") == Some("Stereo") && track.attribute("totalExplodedTrackCount") == Some("2"))
        .then(|| track.attribute("currentExplodedTrackIndex"))
        .flatten()
}

/// An element's attributes in an order of their own, without its `id` when `but_id`.
fn attributes<'a>(n: Node<'a, '_>, but_id: bool) -> Vec<(&'a str, &'a str)> {
    let mut all: Vec<(&str, &str)> = n.attributes().filter(|a| !(but_id && a.name() == "id")).map(|a| (a.name(), a.value())).collect();
    all.sort_unstable();
    all
}

/// Whether two elements say the same: names, attributes, and text or elements all the way down.
fn same(a: Node, b: Node) -> bool {
    // not a recursion: how deep a document nests is the document's choice
    let mut todo = vec![(a, b)];
    while let Some((a, b)) = todo.pop() {
        if a.tag_name() != b.tag_name() || attributes(a, false) != attributes(b, false) {
            return false;
        }
        let (mut inner_a, mut inner_b) = (elements(a), elements(b));
        let mut leaf = true;
        loop {
            match (inner_a.next(), inner_b.next()) {
                (Some(x), Some(y)) => todo.push((x, y)),
                (None, None) => break,
                _ => return false,
            }
            leaf = false;
        }
        if leaf && text_of(a) != text_of(b) {
            return false;
        }
    }
    true
}

/// Whether `second` is the right side of the clip `first` is the left side of: the same clip of the
/// same file in every way but the channel, or of the same nested sequence, each linked to the other.
fn is_twin(first: Node, second: Node) -> bool {
    let (Some(first_id), Some(second_id)) = (first.attribute("id"), second.attribute("id")) else { return false };
    let channels = (channel(first), channel(second));
    let same_source = if file_id(first).is_some() {
        file_id(first) == file_id(second) && channels.0.is_some() && channels.1.is_some()
    } else {
        sequence_id(first).is_some() && sequence_id(first) == sequence_id(second) && matches!(channels, (None, None) | (Some("1"), Some("2")))
    };
    // what the second half's `<file>` or `<sequence>` holds goes with it: it has to be the name only
    let named_only = ["file", "sequence"].into_iter().filter_map(|tag| child(second, tag)).all(|source| elements(source).next().is_none());
    let rest = |n| elements(n).filter(|c| !matches!(c.tag_name().name(), "file" | "sequence" | "sourcetrack" | "link"));
    same_source
        && named_only
        && first.attribute("premiereChannelType") != Some("mono")
        && link_refs(first).any(|to| to == second_id)
        && link_refs(second).any(|to| to == first_id)
        && attributes(first, true) == attributes(second, true)
        && rest(first).count() == rest(second).count()
        && rest(first).zip(rest(second)).all(|(a, b)| same(a, b))
}

/// The clip items of a stereo track's two halves, pair by pair, and whether every clip of the second
/// half is in one. Clips of the first half alone are mono clips.
///
/// A clip finds its twin by its links. Its place does not tell which one it is: Premiere Pro writes
/// both edges of a clip between two transitions as -1, so several clips of a track have the same.
fn twins<'a, 'i>(first: Node<'a, 'i>, second: Node<'a, 'i>) -> (Vec<(Node<'a, 'i>, Node<'a, 'i>)>, bool) {
    let mut firsts: HashMap<&str, Node> = children(first, "clipitem").filter_map(|n| Some((n.attribute("id")?, n))).collect();
    let (mut pairs, mut whole) = (Vec::new(), true);
    for n in elements(second).filter(is_clip) {
        let twin = link_refs(n).find(|id| n.has_tag_name("clipitem") && firsts.get(id).is_some_and(|first| is_twin(*first, n)));
        match twin.and_then(|id| firsts.remove(id)) {
            Some(first) => pairs.push((first, n)),
            None => whole = false,
        }
    }
    (pairs, whole)
}

/// How many channels the document says each of its files has, by the file's id.
fn channel_counts<'a>(doc: &'a roxmltree::Document<'_>) -> HashMap<&'a str, u32> {
    let mut counts = HashMap::new();
    for file in doc.descendants().filter(|n| n.has_tag_name("file")) {
        let Some((id, media)) = file.attribute("id").zip(child(file, "media")) else { continue };
        let count = children(media, "audio").filter_map(|a| child_text(a, "channelcount")?.parse::<u32>().ok()).reduce(u32::saturating_add);
        if let Some(count) = count {
            counts.entry(id).or_insert(count);
        }
    }
    counts
}

/// Read a clip that [`export`], or Premiere Pro, wrote as a pair of linked clip items as the one clip
/// it is: the second half of the track goes, with the links to its clip items. The first half's clip
/// item then plays both channels of a stereo file, as a clip does that names none, or has both
/// `<sourcetrack>`s when the file has more channels than those.
///
/// The shared reader makes two one-channel clips of such a pair, on two tracks, panned left and
/// right. That is still what it makes of halves that are not linked to each other or differ in
/// anything but the channel, and of every other pair on their track. Only a nested sequence, whose
/// two clip items are not one channel each but both play all of it, never stays there twice.
pub(crate) fn merge_stereo_pairs<'t>(text: &'t str, report: &mut Report) -> Cow<'t, str> {
    // Only a document with such tracks is parsed here, and none that declares entities: the
    // shared reader refuses those, and it is the one to say so.
    if !text.contains("totalExplodedTrackCount") || text.contains("<!ENTITY") {
        return Cow::Borrowed(text);
    }
    let Some(doc) = parse(text, MAX_NODES) else {
        // too large, or not XML: said in case the reader reads it all the same
        report.warn("the document was not searched for stereo clips written as two clip items; each such clip is imported as two one-channel clips");
        return Cow::Borrowed(text);
    };
    let mut edits = Vec::new();
    let counts = std::cell::LazyCell::new(|| channel_counts(&doc));
    // the ids of the clip items taken out, by the `<media>` of their sequence
    let mut gone: HashMap<roxmltree::NodeId, (Node, HashSet<&str>)> = HashMap::new();
    for first in doc.descendants().filter(|n| half(*n) == Some("0")) {
        let Some(second) = first.next_sibling_element().filter(|n| half(*n) == Some("1")) else { continue };
        let Some(media) = first.parent().filter(|p| p.has_tag_name("audio")).and_then(|p| p.parent()) else { continue };
        let (mut pairs, whole) = twins(first, second);
        if whole {
            edits.push(replace(whole_lines(text, second.range()), ""));
        } else {
            pairs.retain(|(kept, _)| sequence_id(*kept).is_some());
            edits.extend(pairs.iter().map(|(_, taken)| replace(whole_lines(text, taken.range()), "")));
        }
        let ids = &mut gone.entry(media.id()).or_insert_with(|| (media, HashSet::new())).1;
        for (kept, taken) in pairs {
            ids.extend(taken.attribute("id"));
            let Some((left, right)) = child(kept, "sourcetrack").zip(child(taken, "sourcetrack")) else { continue };
            let first_two = (channel(kept), channel(taken)) == (Some("1"), Some("2"));
            match file_id(kept).and_then(|id| counts.get(id)) {
                // the reader takes two of them as left and right
                Some(3..) => edits.extend(text.get(right.range()).map(|right| insert(left.range().end, right))),
                Some(2) if !first_two => edits.extend(text.get(right.range()).map(|right| insert(left.range().end, right))),
                // without a channel of its own it plays the file's, whatever else uses that file
                _ => edits.push(replace(whole_lines(text, left.range()), "")),
            }
        }
    }
    if edits.is_empty() {
        return Cow::Borrowed(text);
    }
    for (media, ids) in gone.into_values() {
        let clips = elements(media).flat_map(|kind| children(kind, "track")).flat_map(|track| elements(track).filter(is_clip));
        let links = clips.flat_map(|clip| children(clip, "link")).filter(|l| child_text(*l, "linkclipref").is_some_and(|to| ids.contains(to)));
        edits.extend(links.map(|l| replace(whole_lines(text, l.range()), "")));
    }
    apply(text, 0..text.len(), edits).map_or(Cow::Borrowed(text), Cow::Owned)
}
