//! NTMapp: `transcript.trimTakes`, the rough-cut step that removes the director's calls.
//!
//! A take as it was shot reads "ready … action! <the performance> cut! ok, again". The command
//! keeps the performance: per clip, what lies between a start call and the end call after it.
//!
//! The words come from the transcript, but its word times are estimates: the faint end of a call
//! lies outside its word, and a syllable can be given to the word next to it, so a cut placed on
//! the word times leaves part of a call audible. The cut is therefore placed in the clip's
//! sound ([`quiet_cut`]): in the silence next to the first (or last) word that is kept, and
//! everything from there to the clip's edge goes, not only the call's own word. When the actor
//! starts on the call and there is no silence, it is placed in the dip between the two words
//! that is nearest to where the transcript puts their boundary, and the take is reported (and
//! marked, with `marker`) for a person to check: no cut separates two voices that overlap.
//! Without usable audio it falls back to the word times.
//!
//! Which words are calls is the caller's to refine (`start`, `ready`, `end`): an agent reads the
//! transcript first and knows how the recogniser spelled them. `keep` skips the detection and
//! keeps exactly the given word ranges, for the cases only a reader can judge (an actor's "ok").

use std::collections::BTreeMap;

use serde_json::{Value, json};

use filmcraft_edit::transcript::{self as tx, SeqWord};
use filmcraft_project::{ClipId, Label, Marker, MarkerId, MarkerKind, TrackItem};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, Tick, TimeRange};

use crate::commands::{bad, bool_p, f64_p};
use crate::{Result, Session};

/// Calls that start the performance. Nothing before the last one of a take is kept.
pub const START_CALLS: &[&str] = &["action", "ác sần", "ắc sần", "ách sần", "ạc sần"];
/// Calls that only prepare the take. They count when a clip has no start call: at its head.
pub const READY_CALLS: &[&str] =
    &["ready", "rolling", "camera", "speed", "sẵn sàng", "chuẩn bị", "máy chạy", "bắt đầu", "diễn", "ba hai một", "một hai ba", "3 2 1", "1 2 3"];
/// Calls that end the performance.
pub const END_CALLS: &[&str] = &["cut", "cắt", "cát", "kát", "stop", "dừng"];

/// A ready call counts at the head of a clip only: within its first words.
const HEAD_WORDS: usize = 8;
/// An end call ends the take when no more words than this follow it in the clip (the talk after a
/// take), or when another take starts later. Followed by more, it may be a line ("dừng lại!").
const TAIL_WORDS: usize = 12;
/// Longest marker name `marker` takes, in characters.
const MAX_MARKER_NAME: usize = 200;
/// The sound is measured in frames this long.
const FRAME_SECONDS: f64 = 0.01;
/// The handle kept before the first and after the last kept word, when the quiet stretch allows.
const DEFAULT_PAD_SECONDS: f64 = 0.2;
/// A quiet stretch at least this long is a gap between words; a shorter one can be the closure
/// of a consonant inside a word.
const MIN_GAP_SECONDS: f64 = 0.15;
/// The quiet left on the side of the word that goes, so that the tail of its sound is not kept.
const GUARD_SECONDS: f64 = 0.1;
/// Farthest a cut is looked for beyond the centres of the two words it separates.
const MAX_SEARCH_SECONDS: f64 = 3.0;
/// Without any dip in the sound, the cut stays this near to the transcript's word boundary.
const NEAR_SECONDS: f64 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Start,
    Ready,
    End,
}

/// The word lists a run uses.
#[derive(Clone, Debug)]
pub struct Calls {
    pub start: Vec<String>,
    pub ready: Vec<String>,
    pub end: Vec<String>,
}

impl Default for Calls {
    fn default() -> Self {
        let own = |list: &[&str]| list.iter().map(|w| (*w).to_string()).collect();
        Self { start: own(START_CALLS), ready: own(READY_CALLS), end: own(END_CALLS) }
    }
}

/// What to keep of one clip: word ranges (inclusive indexes into the clip's words), and the end
/// calls that were left alone because they may be lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipPlan {
    pub takes: Vec<(usize, usize)>,
    pub unsure: Vec<usize>,
    /// Whether any call was recognised in the clip.
    pub found: bool,
}

/// Mark every word that belongs to a call phrase; longer phrases win, start before end before ready.
fn mark_calls(norm: &[String], calls: &Calls) -> Vec<Option<Call>> {
    let split = |list: &[String], kind: Call| -> Vec<(Vec<String>, Call)> {
        list.iter()
            .map(|p| p.split_whitespace().map(filmcraft_project::transcript::normalize_word).filter(|w| !w.is_empty()).collect::<Vec<_>>())
            .filter(|p| !p.is_empty())
            .map(|p| (p, kind))
            .collect()
    };
    let mut phrases = split(&calls.start, Call::Start);
    phrases.extend(split(&calls.end, Call::End));
    phrases.extend(split(&calls.ready, Call::Ready));
    // stable: for the same length the order above decides
    phrases.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
    let mut out = vec![None; norm.len()];
    let mut i = 0;
    while i < norm.len() {
        let hit = phrases.iter().find(|(p, _)| norm.get(i..i + p.len()).is_some_and(|w| w.iter().zip(p).all(|(a, b)| a == b)));
        match hit {
            Some((p, kind)) => {
                for slot in out.iter_mut().skip(i).take(p.len()) {
                    *slot = Some(*kind);
                }
                i += p.len();
            }
            None => i += 1,
        }
    }
    out
}

/// The takes of one clip, from its normalised words.
pub fn plan_clip(norm: &[String], calls: &Calls) -> ClipPlan {
    let kind = mark_calls(norm, calls);
    let n = norm.len();
    let has_start = kind.contains(&Some(Call::Start));
    let mut plan = ClipPlan { found: kind.iter().any(Option::is_some), ..ClipPlan::default() };
    // Where the take in progress begins. Without a start call the clip's own beginning is one,
    // after the ready calls among its first words.
    let mut from = if has_start {
        None
    } else {
        let head = kind.iter().take(HEAD_WORDS).rposition(|k| *k == Some(Call::Ready)).map_or(0, |i| i + 1);
        Some(head)
    };
    for i in 0..n {
        match kind.get(i).copied().flatten() {
            // a later start call before any end call is a false start: the take begins again
            Some(Call::Start) => from = Some(i + 1),
            Some(Call::End) => {
                let Some(first) = from else { continue };
                let after = kind.iter().skip(i + 1);
                let ends_take = after.clone().filter(|k| k.is_none()).count() <= TAIL_WORDS || after.clone().any(|k| *k == Some(Call::Start));
                if !ends_take {
                    plan.unsure.push(i);
                    continue;
                }
                if first < i {
                    plan.takes.push((first, i - 1));
                }
                from = None;
            }
            _ => {}
        }
    }
    if let Some(first) = from
        && first < n
    {
        plan.takes.push((first, n - 1));
    }
    plan
}

/// A cut placed in the sound, and the quiet stretch it lies in (sample indexes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quiet {
    pub cut: usize,
    pub from: usize,
    pub to: usize,
    /// Whether the stretch is a silence between the words, not only a dip in continuous sound.
    pub gap: bool,
}

/// Where to cut `samples`, the sound from the middle of a word that goes to the middle of a word
/// that stays (`keep_later` says which is which); `near` is where the transcript puts the
/// boundary between them. With a silence between the words: in the one next to the kept word,
/// leaving up to `pad` samples of it on that word's side. Without: in the dip nearest to `near`.
/// `None` when there is nothing to measure.
pub fn quiet_cut(samples: &[f32], rate: u32, keep_later: bool, pad: usize, near: usize) -> Option<Quiet> {
    let frame = ((f64::from(rate) * FRAME_SECONDS) as usize).max(1);
    if samples.len() < frame * 2 {
        return None;
    }
    let energy: Vec<f32> = samples.chunks(frame).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let mut sorted = energy.clone();
    sorted.sort_by(f32::total_cmp);
    let n = sorted.len();
    // the room: the quietest tenth. The voice: the fifth loudest frame, so a click is not one.
    let floor = sorted.get(n / 10).copied().unwrap_or(0.0).max(1e-6);
    let top = sorted.get(n.saturating_sub(1 + (n / 20).min(4))).copied().unwrap_or(0.0);
    let at = |frame_index: usize| (frame_index * frame).min(samples.len());
    let near = (near / frame).min(n - 1);
    if top >= floor * 2.0 {
        // quiet = nearer the room than the voice, on a logarithmic scale
        let threshold = floor * (top / floor).powf(0.35);
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut open: Option<usize> = None;
        for (i, e) in energy.iter().copied().chain(std::iter::once(f32::MAX)).enumerate() {
            match (e < threshold, open) {
                (true, None) => open = Some(i),
                (false, Some(start)) => {
                    runs.push((start, i));
                    open = None;
                }
                _ => {}
            }
        }
        // A silence. The one next to the kept word, not a longer one farther off: the room
        // before "action" or after "cut" when a word time is off, or the far side of a noise.
        let min_gap = (MIN_GAP_SECONDS / FRAME_SECONDS) as usize;
        let is_gap = |r: &&(usize, usize)| r.1 - r.0 >= min_gap;
        if let Some((a, b)) = if keep_later { runs.iter().rfind(is_gap) } else { runs.iter().find(is_gap) } {
            let (from, to) = (at(*a), at(*b));
            // the handle on the kept word's side; the other side keeps a guard
            let guard = ((to - from) / 2).min((f64::from(rate) * GUARD_SECONDS) as usize);
            let cut = if keep_later { to.saturating_sub(pad).max(from + guard) } else { from.saturating_add(pad).min(to - guard) };
            return Some(Quiet { cut, from, to, gap: true });
        }
        // No silence: the actor starts on the call. The dip nearest to where the transcript puts
        // the boundary is the place where one word ends and the other begins; cut in its middle.
        let away = |r: &&(usize, usize)| if near < r.0 { r.0 - near } else { (near + 1).saturating_sub(r.1) };
        if let Some((a, b)) = runs.iter().min_by_key(away) {
            let (from, to) = (at(*a), at(*b));
            return Some(Quiet { cut: from + (to - from) / 2, from, to, gap: false });
        }
    }
    // No dip either (the voices overlap, or the room is as loud as they are): the quietest
    // moment near the transcript's boundary.
    let reach = (NEAR_SECONDS / FRAME_SECONDS) as usize;
    let lo = near.saturating_sub(reach);
    let quietest = lo + energy.get(lo..(near + reach + 1).min(n))?.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i)?;
    let (from, to) = (at(quietest), at(quietest + 1));
    Some(Quiet { cut: from + (to - from) / 2, from, to, gap: false })
}

/// The clip `id` of the active sequence's audio tracks.
fn audio_clip(s: &Session, id: ClipId) -> Option<&TrackItem> {
    s.active_sequence()?.audio_tracks.iter().flat_map(|t| t.items.iter()).find(|it| it.id == id)
}

/// Sequence time → sample of the clip's media at the speech sample rate, for a clip at normal speed.
fn to_sample(it: &TrackItem, t: Tick) -> Option<usize> {
    if it.reverse || (it.speed - 1.0).abs() > 1e-9 {
        return None;
    }
    usize::try_from((it.source_in + (t - it.start)).to_units_floor(i64::from(craft_asr::transcribe::SAMPLE_RATE))).ok()
}

fn from_sample(it: &TrackItem, sample: usize) -> Tick {
    let media = Tick((sample as i128 * i128::from(TICKS_PER_SECOND) / i128::from(craft_asr::transcribe::SAMPLE_RATE)) as i64);
    it.start + (media - it.source_in)
}

fn centre(w: &SeqWord) -> Tick {
    Tick(w.start.0 + (w.end.0 - w.start.0) / 2)
}

/// How a cut was placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placed {
    /// In a silence between the two words.
    Silence,
    /// In the sound, without a silence between the words: worth a look.
    NoSilence,
    /// On the transcript's word times: the clip's sound could not be measured.
    WordTimes,
}

impl Placed {
    fn name(self) -> &'static str {
        match self {
            Placed::Silence => "silence",
            Placed::NoSilence => "noSilence",
            Placed::WordTimes => "wordTimes",
        }
    }
}

/// A cut between two words, before it is put on a frame.
struct Boundary {
    at: Tick,
    placed: Placed,
    /// The quiet stretch around it, when the sound was measured.
    quiet: Option<(Tick, Tick)>,
    /// The middles of the two words: outside them a word would be cut in half.
    between: (Tick, Tick),
}

impl Boundary {
    /// The frame boundary to cut at: inside the quiet stretch when one of the two next to `at`
    /// is, else between the words, else the nearest.
    fn on_frame(&self, rate: FrameRate) -> Tick {
        let f = rate.frame_at(self.at);
        let (down, up) = (rate.tick_of(f), rate.tick_of(f.saturating_add(1)));
        for (lo, hi) in self.quiet.into_iter().chain([self.between]) {
            let inside = |t: Tick| t >= lo && t <= hi;
            match (inside(down), inside(up)) {
                (true, false) => return down,
                (false, true) => return up,
                (true, true) => break,
                (false, false) => {}
            }
        }
        rate.snap_nearest(self.at)
    }
}

/// Where to cut clip `it` between its words `earlier` and `later`, one of which stays.
fn boundary(s: &Session, it: &TrackItem, earlier: &SeqWord, later: &SeqWord, keep_later: bool, pad: Tick) -> Boundary {
    let rate = craft_asr::transcribe::SAMPLE_RATE;
    let limit = Tick::from_seconds_f64(MAX_SEARCH_SECONDS);
    // from the middle of the word that goes to the middle of the word that stays, bounded
    let (a, b) = (centre(earlier), centre(later));
    let (a, b) = if keep_later { (a.max(b - limit), b) } else { (a, b.min(a + limit)) };
    // where the transcript puts the boundary between the two
    let gap = (earlier.end.min(later.start), later.start.max(earlier.end));
    let near = Tick(gap.0.0 + (gap.1.0 - gap.0.0) / 2).clamp(a, b.max(a));
    let measured = to_sample(it, a).zip(to_sample(it, b)).zip(to_sample(it, near)).and_then(|((from, to), near)| {
        let sound = crate::transcript::item_audio_window(s, it.item, from, to)?;
        let pad = usize::try_from(pad.to_units_floor(i64::from(rate))).unwrap_or(0);
        let q = quiet_cut(&sound, rate, keep_later, pad, near.saturating_sub(from))?;
        Some((from_sample(it, from + q.cut), (from_sample(it, from + q.from), from_sample(it, from + q.to)), q.gap))
    });
    if let Some((at, quiet, silence)) = measured {
        return Boundary { at, placed: if silence { Placed::Silence } else { Placed::NoSilence }, quiet: Some(quiet), between: (a, b) };
    }
    // the word times alone: the handle, but never into the word that goes
    let at = if keep_later { (later.start - pad).max(gap.0) } else { (earlier.end + pad).min(gap.1) };
    Boundary { at, placed: Placed::WordTimes, quiet: None, between: (a, b) }
}

fn list_p(p: &Value, key: &str, default: &[String], cmd: &str) -> Result<Vec<String>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(default.to_vec()),
        Some(Value::Array(a)) => {
            a.iter().map(|v| v.as_str().map(str::to_string).ok_or_else(|| bad(cmd, format!("`{key}` must be a list of words or phrases")))).collect()
        }
        Some(_) => Err(bad(cmd, format!("`{key}` must be a list of words or phrases"))),
    }
}

/// `keep`: `[{"from": word, "to": word}]`, indexes into the sequence transcript, each in one clip.
fn keep_p(p: &Value, words: &[SeqWord], cmd: &str) -> Result<Option<BTreeMap<ClipId, Vec<(usize, usize)>>>> {
    let Some(v) = p.get("keep").filter(|v| !v.is_null()) else { return Ok(None) };
    let list = v.as_array().ok_or_else(|| bad(cmd, "`keep` must be a list of {from, to} word ranges"))?;
    let mut out: BTreeMap<ClipId, Vec<(usize, usize)>> = BTreeMap::new();
    for r in list {
        let from = r.get("from").and_then(Value::as_u64).ok_or_else(|| bad(cmd, "each `keep` range needs `from` (word index)"))? as usize;
        let to = r.get("to").and_then(Value::as_u64).map_or(from, |n| n as usize);
        let (from, to) = (from.min(to), from.max(to));
        let (Some(a), Some(b)) = (words.get(from), words.get(to)) else {
            return Err(bad(cmd, format!("word index out of range (the transcript has {} words)", words.len())));
        };
        if a.clip != b.clip {
            return Err(bad(cmd, format!("words {from} and {to} are in different clips: give one range per clip")));
        }
        out.entry(a.clip).or_default().push((from, to));
    }
    for ranges in out.values_mut() {
        ranges.sort_unstable();
    }
    Ok(Some(out))
}

/// `marker`: the name of the marker put on each cut that is worth a look (None: no markers).
fn marker_p(p: &Value, cmd: &str) -> Result<Option<String>> {
    match p.get("marker") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(name)) if !name.trim().is_empty() && name.chars().count() <= MAX_MARKER_NAME => Ok(Some(name.clone())),
        Some(_) => Err(bad(cmd, format!("`marker` must be the marker's name, 1 to {MAX_MARKER_NAME} characters"))),
    }
}

/// Word ranges in order, those that overlap or touch made one: between them there is no cut.
fn joined(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in ranges {
        match out.last_mut() {
            Some(last) if a <= last.1.saturating_add(1) => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

fn text_of(words: &[&SeqWord], range: impl Iterator<Item = usize>) -> String {
    range.filter_map(|i| words.get(i)).map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// Where sequence time `t` is once the (merged) `removed` ranges are ripple-deleted.
fn after_removal(t: Tick, removed: &[TimeRange]) -> Tick {
    Tick(t.0 - removed.iter().map(|r| (r.end().min(t) - r.start).0.max(0)).sum::<i64>())
}

pub fn trim_takes(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "transcript.trimTakes";
    let words = crate::transcript::sequence_words(s);
    if words.is_empty() {
        return Err(bad(CMD, "the sequence has no transcript: run `transcript.generate` first"));
    }
    let defaults = Calls::default();
    let calls = Calls {
        start: list_p(p, "start", &defaults.start, CMD)?,
        ready: list_p(p, "ready", &defaults.ready, CMD)?,
        end: list_p(p, "end", &defaults.end, CMD)?,
    };
    let keep = keep_p(p, &words, CMD)?;
    let marker = marker_p(p, CMD)?;
    let pad_seconds = f64_p(p, "padSeconds").unwrap_or(DEFAULT_PAD_SECONDS);
    if !(0.0..=2.0).contains(&pad_seconds) {
        return Err(bad(CMD, "`padSeconds` must be between 0 and 2"));
    }
    let pad = Tick::from_seconds_f64(pad_seconds);
    let dry_run = bool_p(p, "dryRun").unwrap_or(false);
    let rate = s.sequence_rate();

    // the words of each clip, as indexes into the sequence transcript, in time order
    let mut by_clip: BTreeMap<ClipId, Vec<usize>> = BTreeMap::new();
    for (i, w) in words.iter().enumerate() {
        by_clip.entry(w.clip).or_default().push(i);
    }
    let mut ranges: Vec<TimeRange> = Vec::new();
    let (mut clips, mut untouched) = (Vec::new(), Vec::new());
    // every cut: where, how it was placed, and the two words it separates
    let mut cuts: Vec<(Tick, Placed, String)> = Vec::new();
    for (clip, idx) in &by_clip {
        // The clip's own words: a neighbour in the sequence transcript can be another clip's.
        let own: Vec<&SeqWord> = idx.iter().filter_map(|i| words.get(*i)).collect();
        let Some(last) = own.len().checked_sub(1) else { continue };
        // takes as positions in `own`
        let (takes, unsure, found): (Vec<(usize, usize)>, Vec<usize>, bool) = match &keep {
            Some(k) => match k.get(clip) {
                Some(given) => (joined(given.iter().filter_map(|(a, b)| idx.binary_search(a).ok().zip(idx.binary_search(b).ok())).collect()), Vec::new(), true),
                None => continue,
            },
            None => {
                let norm: Vec<String> = own.iter().map(|w| w.normalized()).collect();
                let plan = plan_clip(&norm, &calls);
                (plan.takes, plan.unsure, plan.found)
            }
        };
        if !found || (takes.as_slice() == [(0, last)] && unsure.is_empty()) {
            untouched.push(clip.0);
            continue;
        }
        // Calls with no word between them: a take without dialogue, or an aborted one. Only a
        // viewer can tell, so the clip stays whole.
        if takes.is_empty() {
            clips.push(json!({"clip": clip.0, "kept": [], "removed": [], "unsure": [], "note": "no words between the calls (a take without dialogue, or an aborted one): nothing removed, look at its frames"}));
            continue;
        }
        let Some(it) = audio_clip(s, *clip).cloned() else { continue };
        let mut cut = |earlier: usize, later: usize, keep_later: bool| -> Option<(Tick, Placed)> {
            let (gone, stays) = (own.get(earlier)?, own.get(later)?);
            let b = boundary(s, &it, gone, stays, keep_later, pad);
            let at = b.on_frame(rate).clamp(it.start, it.end());
            cuts.push((at, b.placed, format!("{} | {}", gone.text, stays.text)));
            Some((at, b.placed))
        };
        // what goes: before the first take, between takes, after the last
        let (mut kept, mut removed) = (Vec::new(), Vec::new());
        let (mut gone_from, mut gone_first) = (it.start, 0usize);
        for (a, b) in &takes {
            let mut starts_in = None;
            if *a > gone_first
                && let Some((until, placed)) = cut(*a - 1, *a, true)
                && until > gone_from
            {
                ranges.push(TimeRange::from_bounds(gone_from, until));
                removed.push(text_of(&own, gone_first..*a));
                starts_in = Some(placed.name());
            }
            gone_first = gone_first.max(*b + 1);
            let end = if *b < last { cut(*b, *b + 1, false) } else { None };
            gone_from = end.map_or(it.end(), |(t, _)| t);
            kept.push(json!({
                "from": idx.get(*a),
                "to": idx.get(*b),
                "text": text_of(&own, *a..=*b),
                "startsIn": starts_in,
                "endsIn": end.map(|(_, placed)| placed.name()),
            }));
        }
        if gone_first <= last && it.end() > gone_from {
            ranges.push(TimeRange::from_bounds(gone_from, it.end()));
            removed.push(text_of(&own, gone_first..=last));
        }
        clips.push(json!({
            "clip": clip.0,
            "kept": kept,
            "removed": removed,
            "unsure": unsure.iter().map(|k| json!({"word": idx.get(*k), "text": own.get(*k).map(|w| w.text.as_str())})).collect::<Vec<_>>(),
        }));
    }
    let merged = tx::merge_ranges(ranges.clone());
    let seconds: f64 = merged.iter().map(|r| r.duration.seconds()).sum();
    let placed = |how: Placed| cuts.iter().filter(|c| c.1 == how).count();
    // The cuts worth a look, at their place in the trimmed sequence; two that meet share a marker.
    let mut marks: BTreeMap<Tick, Vec<String>> = BTreeMap::new();
    for (at, how, between) in &cuts {
        if *how != Placed::Silence {
            marks.entry(after_removal(*at, &merged)).or_default().push(between.clone());
        }
    }
    let marked = match (&marker, dry_run || ranges.is_empty()) {
        (Some(_), false) => marks.len(),
        _ => 0,
    };
    if !dry_run && !ranges.is_empty() {
        s.edit_sequence("Trim Takes", |q, ctx, _| {
            tx::ripple_delete_ranges(q, ranges, ctx);
            if let Some(name) = marker {
                for (start, between) in marks {
                    q.markers.push(Marker {
                        url: String::new(),
                        author: String::new(),
                        custom_color: None,
                        id: MarkerId(ctx.alloc()),
                        start,
                        duration: Tick::ZERO,
                        name: name.clone(),
                        comment: between.join("; "),
                        kind: MarkerKind::Comment,
                        color: Label::Yellow,
                    });
                }
                q.markers.sort_by_key(|m| m.start);
            }
            Ok(())
        })?;
    }
    Ok(json!({
        "clips": clips,
        "untouched": untouched,
        "cuts": cuts.len(),
        "cutsPlacedInSilence": placed(Placed::Silence),
        "cutsWithoutSilence": placed(Placed::NoSilence),
        "cutsOnWordTimes": placed(Placed::WordTimes),
        "markers": marked,
        "removedSeconds": seconds,
        "dryRun": dry_run,
        "calls": {"start": calls.start, "ready": calls.ready, "end": calls.end},
        "next": "After a real run the word indexes change: run transcript.inspect again. `unsure` lists end calls that may be lines, and `untouched` the clips where no call was recognised: read their words, then pass `keep` (or your own `start`/`ready`/`end` lists, which replace the ones in `calls`). A take whose `startsIn`/`endsIn` is not `silence` had no silence between the call and the line: the cut is the best place in the sound, and a person should listen to it (`marker` puts a marker there).",
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use craft_asr::transcribe::FixedTranscriber;
    use filmcraft_project::{Transcript, Word};

    fn norm(text: &str) -> Vec<String> {
        text.split_whitespace().map(filmcraft_project::transcript::normalize_word).collect()
    }

    fn takes(text: &str) -> Vec<String> {
        let words = norm(text);
        plan_clip(&words, &Calls::default()).takes.iter().map(|(a, b)| words[*a..=*b].join(" ")).collect()
    }

    #[test]
    fn a_take_is_what_lies_between_the_calls() {
        assert_eq!(takes("ok ready action! hello there cut ok good"), ["hello there"]);
        // a false start begins the take again; a second take in the same clip is kept too
        assert_eq!(takes("action no sorry action hello cut again action hello two cut"), ["hello", "hello two"]);
        // Vietnamese calls, and phrases
        assert_eq!(takes("máy chạy ắc sần xin chào các bạn cắt được rồi"), ["xin chào các bạn"]);
        // no start call: the ready calls at the head go, and the take runs to the end call
        assert_eq!(takes("ready chuẩn bị hello world cut"), ["hello world"]);
        // no call at all: everything stays
        assert_eq!(takes("hello world"), ["hello world"]);
        // nothing performed between the calls
        assert!(takes("action cut").is_empty());
    }

    #[test]
    fn an_end_call_with_a_long_scene_after_it_is_left_for_a_reader() {
        let line = "action dừng lại ngay ".to_string() + &"lời ".repeat(TAIL_WORDS + 1) + "cut";
        let words = norm(&line);
        let plan = plan_clip(&words, &Calls::default());
        assert_eq!(plan.unsure, [1], "the actor's `dừng` is reported, not cut at");
        assert_eq!(plan.takes, [(1, words.len() - 2)], "the take runs to the director's cut");
    }

    const RATE: u32 = craft_asr::transcribe::SAMPLE_RATE;

    fn at(seconds: f64) -> usize {
        (seconds * f64::from(RATE)) as usize
    }

    /// Sound with a tone at the given level in each `(from, to, level)` range of seconds, and a
    /// quiet room elsewhere.
    fn sound(seconds: f64, voiced: &[(f64, f64, f64)]) -> Vec<f32> {
        let rate = f64::from(RATE);
        (0..at(seconds))
            .map(|i| {
                let t = i as f64 / rate;
                let level = voiced.iter().find(|(a, b, _)| t >= *a && t < *b).map_or(0.002, |v| v.2);
                (level * (t * 220.0 * std::f64::consts::TAU).sin()) as f32
            })
            .collect()
    }

    /// `quiet_cut` on the seconds `from..to` of `samples`, with the transcript's boundary at
    /// `near`; the cut and the stretch come back as samples of the whole sound.
    fn cut_in(samples: &[f32], (from, to): (f64, f64), keep_later: bool, near: f64) -> Quiet {
        let q = quiet_cut(&samples[at(from)..at(to)], RATE, keep_later, at(0.12), at(near) - at(from)).unwrap();
        Quiet { cut: at(from) + q.cut, from: at(from) + q.from, to: at(from) + q.to, gap: q.gap }
    }

    #[test]
    fn the_cut_lands_in_the_silence_next_to_the_kept_word_not_on_the_estimated_times() {
        // "action" is heard 1.0–1.6 s and the line from 2.0 s; the transcript's times are off
        let samples = sound(4.0, &[(1.0, 1.6, 0.5), (2.0, 3.0, 0.5)]);
        let q = cut_in(&samples, (1.2, 2.4), true, 1.7);
        assert!(q.gap && q.cut > at(1.6) && q.cut < at(2.0), "inside the silence: {q:?}");
        assert!(at(2.0) - q.cut <= at(0.14), "a short handle before the line: {q:?}");
        // a handle longer than the gap: all of it but a guard next to the call
        let loose = at(1.2) + quiet_cut(&samples[at(1.2)..at(2.4)], RATE, true, at(2.0), at(0.5)).unwrap().cut;
        assert!(loose > at(1.6) && loose < q.cut, "nearer the call, never on it: {loose}");
        // the same gap, keeping the earlier word (the line ends at 1.6 s, "cut" is called at 2.0 s)
        let q = cut_in(&samples, (1.2, 2.4), false, 1.7);
        assert!(q.gap && q.cut > at(1.6) && q.cut < at(2.0) && q.cut - at(1.6) <= at(0.14), "a short handle after the line: {q:?}");
        // The time of "action" is far too early, so the longer silence before it is in reach:
        // the silence next to the line still wins, or the call would stay in the cut.
        let q = cut_in(&samples, (0.1, 2.4), true, 0.9);
        assert!(q.cut > at(1.6) && q.cut < at(2.0), "after the call, not before it: {q:?}");
        // and the same for a "cut" whose time is too late
        let samples = sound(5.0, &[(1.0, 2.0, 0.5), (2.3, 2.8, 0.5)]);
        let q = cut_in(&samples, (1.5, 4.5), false, 3.4);
        assert!(q.cut > at(2.0) && q.cut < at(2.3), "before the call, not after it: {q:?}");
    }

    #[test]
    fn an_actor_who_starts_on_the_call_is_cut_in_the_dip_between_the_two() {
        // "action" 1.0–1.6 s and the line right after it: 50 ms between them is not a silence
        let samples = sound(4.0, &[(1.0, 1.6, 0.5), (1.65, 3.0, 0.5)]);
        let q = cut_in(&samples, (1.3, 2.0), true, 1.6);
        assert!(!q.gap, "reported as a cut without silence: {q:?}");
        assert!(q.cut > at(1.6) && q.cut < at(1.65), "between the call and the line: {q:?}");
        // The call's echo runs into the line: the voice only gets weaker for a moment. Other
        // weak moments, inside the words, are farther from the transcript's boundary.
        let samples =
            sound(4.0, &[(1.0, 1.25, 0.5), (1.25, 1.3, 0.05), (1.3, 1.6, 0.5), (1.6, 1.66, 0.05), (1.66, 2.2, 0.5), (2.2, 2.25, 0.05), (2.25, 3.0, 0.5)]);
        let q = cut_in(&samples, (1.1, 2.6), true, 1.55);
        assert!(!q.gap && q.cut > at(1.6) && q.cut < at(1.66), "the dip at the boundary: {q:?}");
        // no dip at all (the two voices overlap): near the transcript's boundary, never an error
        let samples = sound(4.0, &[(1.0, 3.0, 0.5)]);
        let q = cut_in(&samples, (1.2, 2.4), true, 1.6);
        assert!(!q.gap && q.cut.abs_diff(at(1.6)) <= at(0.16), "{q:?}");
    }

    #[test]
    fn sound_that_cannot_be_measured_is_not_an_error() {
        // digital silence, a few samples, nothing, and a handle and a boundary beyond the sound
        assert!(quiet_cut(&vec![0.0; at(1.0)], RATE, false, at(0.12), at(0.5)).is_some());
        assert_eq!(quiet_cut(&[0.1; 8], RATE, true, 0, 0), None);
        assert_eq!(quiet_cut(&[], RATE, true, 0, 0), None);
        let samples = sound(4.0, &[(1.0, 1.6, 0.5), (2.0, 3.0, 0.5)]);
        for keep_later in [true, false] {
            for near in [0, usize::MAX] {
                // the whole sound, and a part of it whose silence does not start at sample 0
                for part in [&samples[..], &samples[at(1.2)..at(2.4)]] {
                    let q = quiet_cut(part, RATE, keep_later, usize::MAX, near).unwrap();
                    assert!(q.from <= q.cut && q.cut <= q.to && q.to <= part.len(), "{q:?}");
                }
            }
        }
    }

    /// A take as a file: "action" is heard 1.0–1.5 s, the line 1.9–3.0 s, and "cut" is called on
    /// the line's last word, 3.05–3.4 s. The transcript's word times are off, as they are.
    #[test]
    fn a_take_is_cut_by_its_sound_and_the_cut_without_silence_is_marked() {
        let dir = crate::media_test_util::tmp_dir("trim-takes");
        let path = dir.join("take.wav");
        std::fs::write(&path, crate::voiceover::write_wav_f32(&sound(5.0, &[(1.0, 1.5, 0.5), (1.9, 3.0, 0.5), (3.05, 3.4, 0.5)]), RATE)).unwrap();
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let r = s.execute("edit.pasteMedia", json!({"paths": [path.to_string_lossy()]})).unwrap();
        let clip = ClipId(r["clips"][0].as_u64().unwrap());
        let (item, source_in) = {
            let it = audio_clip(&s, clip).unwrap();
            (it.item, it.source_in)
        };
        let mut t = Transcript { language: "vi".into(), ..Default::default() };
        for (text, from, to) in [("Action!", 0.9, 1.7), ("Xin", 1.7, 2.4), ("chào.", 2.4, 3.1), ("Cut!", 3.1, 3.5)] {
            t.words.push(Word::new(text, source_in + Tick::from_seconds_f64(from), source_in + Tick::from_seconds_f64(to)));
        }
        t.normalize();
        s.transcriber = Some(Arc::new(FixedTranscriber { transcript: crate::transcript::to_asr(t), id: "fixed".into() }));
        s.execute("transcript.generate", json!({"items": [item.0]})).unwrap();
        let markers = s.active_sequence().unwrap().markers.len();

        let r = s.execute("transcript.trimTakes", json!({"marker": "Check the cut"})).unwrap();
        let take = &r["clips"][0]["kept"][0];
        assert_eq!((take["text"].as_str(), take["startsIn"].as_str(), take["endsIn"].as_str()), (Some("Xin chào."), Some("silence"), Some("noSilence")), "{r}");
        let q = s.active_sequence().unwrap();
        let it = q.audio_tracks.iter().flat_map(|t| t.items.iter()).find(|it| it.item == item).unwrap();
        // what is left of the file, in seconds of it
        let (from, to) = ((it.source_in - source_in).seconds(), (it.source_in - source_in + it.duration).seconds());
        assert!(from > 1.5 && from < 1.9, "the take starts in the silence after the call, not on its word time: {from}");
        let frame = s.sequence_rate().frame_duration().seconds();
        assert!(to > 3.0 - frame && to < 3.05 + frame, "and ends a frame at most from the dip before `cut`: {to}");
        // the cut that had no silence is marked where it now is: at the end of the take
        let new: Vec<&Marker> = q.markers.iter().filter(|m| m.name == "Check the cut").collect();
        assert_eq!((q.markers.len(), new.len()), (markers + 1, 1), "{r}");
        assert_eq!((new[0].start, new[0].comment.as_str()), (it.end(), "chào. | Cut!"));
        assert_eq!(r["markers"], 1);
        // one undo step takes the cut and the marker back
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(s.active_sequence().unwrap().markers.len(), markers);
        assert_eq!(audio_clip(&s, clip).map(|it| it.source_in), Some(source_in));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The demo project, with a transcriber that hears these words in the first A1 clip's media
    /// (seconds from the clip's first frame).
    fn session(said: &[(&str, f64, f64)]) -> Session {
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let a = &s.active_sequence().unwrap().audio_tracks[0].items[0];
        let (item, source_in) = (a.item, a.source_in);
        let mut t = Transcript { language: "vi".into(), ..Default::default() };
        for (text, from, to) in said {
            t.words.push(Word::new(*text, source_in + Tick::from_seconds_f64(*from), source_in + Tick::from_seconds_f64(*to)));
        }
        t.normalize();
        s.transcriber = Some(Arc::new(FixedTranscriber { transcript: crate::transcript::to_asr(t), id: "fixed".into() }));
        s.execute("transcript.generate", json!({"items": [item.0]})).unwrap();
        s
    }

    fn words(s: &mut Session) -> Vec<String> {
        let r = s.execute("transcript.inspect", json!({})).unwrap();
        r["words"].as_array().unwrap().iter().map(|w| w["text"].as_str().unwrap().to_string()).collect()
    }

    const TAKE: &[(&str, f64, f64)] =
        &[("Ready", 0.2, 0.5), ("action!", 0.6, 0.9), ("Xin", 1.3, 1.6), ("chào.", 1.6, 2.0), ("Cut!", 2.6, 2.9), ("Ok.", 3.2, 3.5)];

    #[test]
    fn trimming_takes_leaves_the_performance_and_is_one_undo_step() {
        let mut s = session(TAKE);
        let before = s.active_sequence().unwrap().duration();

        let plan = s.execute("transcript.trimTakes", json!({"dryRun": true})).unwrap();
        assert_eq!(plan["clips"][0]["kept"][0]["text"], "Xin chào.", "{plan}");
        assert_eq!(plan["clips"][0]["removed"], json!(["Ready action!", "Cut! Ok."]), "{plan}");
        assert_eq!(s.active_sequence().unwrap().duration(), before, "a dry run edits nothing");
        assert_eq!(words(&mut s).len(), TAKE.len());

        let done = s.execute("transcript.trimTakes", json!({})).unwrap();
        assert_eq!(done["clips"], plan["clips"], "the dry run told what the run does");
        assert_eq!(words(&mut s), ["Xin", "chào."]);
        let q = s.active_sequence().unwrap();
        q.check().unwrap();
        assert!(q.duration() < before);
        let rate = s.sequence_rate();
        for it in &q.audio_tracks[0].items {
            assert_eq!((rate.snap(it.start), rate.snap(it.end())), (it.start, it.end()), "cuts are on frames");
        }
        // nothing left to trim: the clip is reported as untouched and no edit is made
        let again = s.execute("transcript.trimTakes", json!({})).unwrap();
        assert_eq!((again["cuts"].as_u64(), again["untouched"].as_array().map(Vec::len)), (Some(0), Some(1)), "{again}");

        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(s.active_sequence().unwrap().duration(), before);
        assert_eq!(words(&mut s).len(), TAKE.len());
    }

    #[test]
    fn the_caller_decides_what_a_call_is() {
        // an actor's line that reads like calls: `keep` overrules the detection
        let mut s = session(TAKE);
        s.execute("transcript.trimTakes", json!({"keep": [{"from": 1, "to": 3}]})).unwrap();
        assert_eq!(words(&mut s), ["action!", "Xin", "chào."]);

        // ranges that overlap or touch are one range: nothing between them is cut
        let mut s = session(TAKE);
        let r = s.execute("transcript.trimTakes", json!({"keep": [{"from": 1, "to": 4}, {"from": 2, "to": 3}, {"from": 5}]})).unwrap();
        assert_eq!(words(&mut s), ["action!", "Xin", "chào.", "Cut!", "Ok."], "{r}");
        assert_eq!(r["clips"][0]["kept"].as_array().map(Vec::len), Some(1), "{r}");

        // a spelling the recogniser made up, and a built-in call switched off
        let mut s = session(&[("Ắc", 0.2, 0.4), ("xừn", 0.4, 0.8), ("Cắt", 1.3, 1.6), ("hành.", 1.6, 2.0), ("Kít!", 2.6, 2.9)]);
        let r = s.execute("transcript.trimTakes", json!({"start": ["ắc xừn"], "end": ["kít"]})).unwrap();
        assert_eq!(words(&mut s), ["Cắt", "hành."], "{r}");
        assert_eq!(r["calls"]["end"], json!(["kít"]));

        // no call in the clip: nothing happens
        let mut s = session(&[("Xin", 0.3, 0.6), ("chào.", 0.6, 1.0)]);
        let r = s.execute("transcript.trimTakes", json!({})).unwrap();
        assert_eq!((r["cuts"].as_u64(), words(&mut s).len()), (Some(0), 2), "{r}");
    }

    #[test]
    fn hostile_parameters_are_refused() {
        let mut s = session(TAKE);
        for p in [
            json!({"keep": [{"from": 99}]}),
            json!({"keep": [{"to": 2}]}),
            json!({"keep": "all"}),
            json!({"start": "action"}),
            json!({"end": [1, 2]}),
            json!({"padSeconds": 9}),
            json!({"padSeconds": -1}),
            json!({"marker": 5}),
            json!({"marker": " "}),
            json!({"marker": "x".repeat(MAX_MARKER_NAME + 1)}),
        ] {
            assert!(s.execute("transcript.trimTakes", p.clone()).is_err(), "{p}");
        }
        assert_eq!(words(&mut s).len(), TAKE.len(), "a refused call edits nothing");
        // an empty list switches a kind of call off instead of failing
        let r = s.execute("transcript.trimTakes", json!({"start": [], "ready": [], "end": [], "dryRun": true})).unwrap();
        assert_eq!(r["untouched"].as_array().map(Vec::len), Some(1), "{r}");
    }
}
