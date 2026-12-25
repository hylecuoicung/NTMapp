//! NTMapp: the FCP7 XML this fork writes for Premiere Pro, with stereo clips as channel pairs.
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
//! The writer is a pinned dependency, so both directions are passes over the document's text:
//! [`export`] writes the pairs into what the shared writer wrote (every byte it does not have to
//! change stays the writer's), and [`merge_stereo_pairs`] takes them out again before the shared
//! reader sees the document, so a pair comes back as the one stereo clip it was. The plain Final
//! Cut Pro XML export is not touched.
//!
//! The track attributes, `premiereChannelType` and the two `trackindex` values are the ones the
//! issue reports Premiere Pro 25.6 showing stereo with; `outputchannelindex` (the format's own
//! element for the output a track plays on) is in the layout the issue points to, the reader's
//! fixture in craft-libs; the `<link>` entries between the halves have the form the writer already
//! uses for a clip's picture and sound. The format's reference also has a `groupindex` that the
//! links of a stereo pair share: the writer writes none, the issue names none, and none is added.
//! A mono clip on a stereo track stays one clip item, on the first half. Nothing here was checked
//! in Premiere Pro itself.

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
/// for [`crate::Format::Fcp7Xml`], with each clip that plays both channels of a stereo file as a
/// pair of linked clip items, one per channel, on a pair of tracks.
pub fn export(project: &Project, sequence: ItemId, opts: &ExportOptions) -> Result<(Vec<u8>, Report)> {
    if project.sequence(sequence).is_none() {
        return Err(Error::NoSequence(sequence));
    }
    let mut report = Report::default();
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
// Export: one stereo clip item becomes a pair
// ---------------------------------------------------------------------------------------------

/// Whether an audio clip plays the two channels of a stereo file, left and right: the clip that
/// Premiere Pro needs as a pair. A clip of one channel, of a mono or a multichannel file, of a
/// generator or of a nested sequence is written as the shared writer writes it.
fn plays_stereo_file(project: &Project, clip: &TrackItem) -> bool {
    (clip.source_channels.is_empty() || clip.source_channels == [0, 1])
        && clip.audio_stream == 0
        && project.resolve_media(clip.item).is_some_and(|(_, m, _)| matches!(m.media, MediaRef::File { .. }) && m.info.audio().is_some_and(|a| a.channels == 2))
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

/// The second half of a stereo clip item: where its `<link>` entries point.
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
    /// Transitions between a stereo clip and one that is not, written on the first half only.
    one_sided: u32,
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

        // Where every audio clip item is once the stereo tracks are pairs, and the second halves.
        let mut moved: HashMap<&str, usize> = HashMap::new();
        let mut twins: HashMap<&str, Twin> = HashMap::new();
        let mut stereo_tracks: Vec<(&TrackNodes, Vec<bool>)> = Vec::new();
        let mut number = 0;
        for t in &audio {
            number += 1;
            // what the pair is made from: a clip item of a file, on source channel 1
            let pairable = |n: Node| n.has_tag_name("clipitem") && channel(n) == Some("1") && file_id(n).is_some();
            let stereo: Vec<bool> =
                t.clips.iter().map(|(n, clip, _)| t.track.channels == AudioChannels::Stereo && plays_stereo_file(project, clip) && pairable(*n)).collect();
            for (n, ..) in &t.clips {
                moved.extend(n.attribute("id").map(|id| (id, number)));
            }
            if !stereo.contains(&true) || end_tag(text, t.node).is_none() {
                continue;
            }
            number += 1;
            for ((n, _, place), _) in t.clips.iter().zip(&stereo).filter(|(_, s)| **s) {
                // the second half's place on its track, among the second halves
                let before = t.clips.iter().zip(&stereo).filter(|((_, _, other), s)| **s && other < place).count();
                let twin = Twin { id: format!("clipitem-{}", self.next_clip), track: number, clip: before + 1 };
                self.next_clip = self.next_clip.saturating_add(1);
                twins.extend(n.attribute("id").map(|id| (id, twin)));
            }
            stereo_tracks.push((t, stereo));
        }
        if twins.is_empty() {
            return;
        }

        // Every clip item that is linked to a stereo clip is linked to both halves, and a link to
        // a clip item on a later audio track names that track's new number.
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
            // a stereo clip that is linked to nothing: its halves are linked to each other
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
            // The second half of the track: its stereo clips on source channel 2, under new ids.
            let mut second: Vec<Edit> = local.iter().filter(|e| range.start < e.at.start && e.at.end < range.end).cloned().collect();
            second.extend([insert(attributes_end(text, t.node), TRACK_HALF[1]), output(1)]);
            for ((n, ..), stereo) in t.clips.iter().zip(&stereo) {
                let Some(twin) = n.attribute("id").and_then(|id| twins.get(id)).filter(|_| *stereo) else {
                    second.push(replace(whole_lines(text, n.range()), ""));
                    continue;
                };
                second.extend(n.attribute_node("id").map(|id| replace(id.range_value(), twin.id.as_str())));
                second.extend(child(*n, "sourcetrack").and_then(|s| child(s, "trackindex")).map(|i| replace(i.range(), "<trackindex>2</trackindex>")));
                // the file is described where it is first used: here it is only named
                if let Some(file) = child(*n, "file").filter(|f| elements(*f).next().is_some())
                    && let Some(id) = file.attribute_node("id").and_then(|id| text.get(id.range_value()))
                {
                    second.push(replace(file.range(), format!("<file id=\"{id}\"/>")));
                }
            }
            for (n, transition) in &t.transitions {
                // a transition stays with the clips it joins: both are on the second half, or it is not
                let on_second = |clip| t.clips.iter().zip(&stereo).any(|((_, c, _), s)| *s && c.id == clip);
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
        let mut pairs = Pairs { project, text: &text, edits: Vec::new(), next_clip, unmatched: false, one_sided: 0 };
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
        if pairs.edits.is_empty() { None } else { apply(&text, 0..text.len(), pairs.edits) }
    };
    paired.unwrap_or(text)
}

// ---------------------------------------------------------------------------------------------
// Import: a pair becomes one stereo clip item again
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

/// Whether `second` is the other channel of the stereo clip `first` is channel 1 of: the same
/// clip of the same file in every way but the channel, each linked to the other.
fn is_twin(first: Node, second: Node) -> bool {
    let (Some(first_id), Some(second_id)) = (first.attribute("id"), second.attribute("id")) else { return false };
    // what the second half's `<file>` holds goes with it: it has to be the file's name only
    let named_only = child(second, "file").is_some_and(|f| elements(f).next().is_none());
    let rest = |n| elements(n).filter(|c| !matches!(c.tag_name().name(), "file" | "sourcetrack" | "link"));
    channel(first) == Some("1")
        && channel(second) == Some("2")
        && file_id(first).is_some()
        && file_id(first) == file_id(second)
        && named_only
        && link_refs(first).any(|to| to == second_id)
        && link_refs(second).any(|to| to == first_id)
        && attributes(first, true) == attributes(second, true)
        && rest(first).count() == rest(second).count()
        && rest(first).zip(rest(second)).all(|(a, b)| same(a, b))
}

/// The clip items of a stereo track's two halves, pair by pair; `None` unless every clip of the
/// second half is the twin of one on the first. Clips of the first half alone are mono clips.
///
/// A clip finds its twin by its links. Its place does not tell which one it is: Premiere Pro writes
/// both edges of a clip between two transitions as -1, so several clips of a track have the same.
fn twins<'a, 'i>(first: Node<'a, 'i>, second: Node<'a, 'i>) -> Option<Vec<(Node<'a, 'i>, Node<'a, 'i>)>> {
    let mut firsts: HashMap<&str, Node> = children(first, "clipitem").filter_map(|n| Some((n.attribute("id")?, n))).collect();
    let mut pairs = Vec::new();
    for n in elements(second).filter(is_clip) {
        let twin = link_refs(n).find(|id| n.has_tag_name("clipitem") && firsts.get(id).is_some_and(|first| is_twin(*first, n)))?;
        pairs.push((firsts.remove(twin)?, n));
    }
    Some(pairs)
}

/// Read a stereo clip that [`export`], or Premiere Pro, wrote as a pair of linked clip items as
/// the one clip it is: the second half of the track goes, with the links to its clip items, and
/// the first half's clip items play their file's channels as a clip does that names none.
///
/// The shared reader makes two one-channel clips of such a pair, on two tracks, panned left and
/// right. That is still what it makes of halves that are not linked to each other or differ in
/// anything but the channel.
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
    // the ids of the clip items taken out, by the `<media>` of their sequence
    let mut gone: HashMap<roxmltree::NodeId, (Node, HashSet<&str>)> = HashMap::new();
    for first in doc.descendants().filter(|n| half(*n) == Some("0")) {
        let Some(second) = first.next_sibling_element().filter(|n| half(*n) == Some("1")) else { continue };
        let Some(media) = first.parent().filter(|p| p.has_tag_name("audio")).and_then(|p| p.parent()) else { continue };
        let Some(pairs) = twins(first, second) else { continue };
        edits.push(replace(whole_lines(text, second.range()), ""));
        let ids = &mut gone.entry(media.id()).or_insert_with(|| (media, HashSet::new())).1;
        for (kept, taken) in pairs {
            ids.extend(taken.attribute("id"));
            // without a channel of its own it plays the file's, whatever else uses that file
            edits.extend(child(kept, "sourcetrack").map(|s| replace(whole_lines(text, s.range()), "")));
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
