//! NTMapp: `transcript.trimTakes`, the rough-cut step that removes the director's calls.
//!
//! A take as it was shot reads "ready … action! <the performance> cut! ok, again". The command
//! keeps the performance: per clip, what lies between a start call and the end call after it.
//!
//! The calls are words of a line as well ("cắt bánh", "dừng lại đi", "một bộ phim action"), so
//! what stands around one decides ([`plan_clip`]): a call is set apart from the line, by a
//! silence or a finished sentence, and only the crew's talk goes with it. A word that is not
//! certain to be a call stays in the timeline and is listed in `unsure`: a call left in is heard
//! and cut by hand, a lost line may never be missed.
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

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ops::Range;

use serde_json::{Value, json};

use filmcraft_edit::grid;
use filmcraft_edit::transcript::{self as tx, SeqWord};
use filmcraft_project::{ClipId, Label, Marker, MarkerId, MarkerKind, TrackItem};
use filmcraft_time::{FrameRate, TICKS_PER_SECOND, Tick, TimeRange};

use crate::commands::{bad, bool_p, f64_p};
use crate::sequence_tools::{after_removal, move_markers};
use crate::{Result, Session};

/// Calls that start the performance. Nothing before the last one of a take is kept.
pub const START_CALLS: &[&str] = &["action", "ác sần", "ắc sần", "ách sần", "ạc sần"];
/// Calls that only prepare the take. They count when a clip has no start call: at its head.
pub const READY_CALLS: &[&str] =
    &["ready", "rolling", "camera", "speed", "sẵn sàng", "chuẩn bị", "máy chạy", "bắt đầu", "diễn", "ba hai một", "một hai ba", "3 2 1", "1 2 3"];
/// Calls that end the performance.
pub const END_CALLS: &[&str] = &["cut", "cắt", "cát", "kát", "stop", "dừng"];

/// The calls that are everyday words too: one of them is a call only where it is set apart from
/// the words around it. The others ("cut", a spelling the recogniser made up or the caller gave)
/// are calls unless a line runs on after them.
const EVERYDAY: &[&str] = &["action", "cắt", "cát", "dừng", "stop"];
/// Of these, the ones an actor shouts on their own too ("Dừng! Anh đi đâu đấy?").
const SHOUTED: &[&str] = &["dừng", "stop"];
/// Said in one breath with an end call ("ok cắt!"), these go with it.
const OKAY: &[&str] = &["ok", "okay", "oke", "okê"];
/// What the crew says next to its calls. Alone it is no line; within a line it is part of it.
const CREW_TALK: &[&str] = &[
    "ok", "okay", "oke", "okê", "ô", "kê", "good", "great", "nice", "perfect", "again", "được", "rồi", "tốt", "đẹp", "hay", "qua", "chuẩn", "xong", "hết",
    "lại", "làm", "một", "lần", "nữa", "thêm", "nhé", "nha", "nhá", "nào", "đi", "vâng", "dạ", "ạ", "ừ", "ờ", "à",
];
/// Whom a call is given to: "cut em nhé". After a call that stands apart they are no line either.
const CALLED: &[&str] = &["em", "anh", "chị", "con", "bạn", "ơi"];
/// All that is said between two start calls when the first was a false start.
const FALSE_START: &[&str] = &["no", "sorry", "again", "lại"];

/// A ready call counts at the head of a clip only: within its first words.
const HEAD_WORDS: usize = 8;
/// The most words of the crew's talk after an end call or before a start call. More of them may
/// be a scene whose own calls were not heard.
const TAIL_WORDS: usize = 12;
/// A silence at least this long sets a word apart; inside a sentence they are shorter.
const APART_SECONDS: f64 = 0.3;
/// A silence at least this long does so where the transcript has no punctuation to agree with it.
const LONG_SECONDS: f64 = 0.5;
/// The words listed on each side of an unsure one, to judge it by.
const CONTEXT_WORDS: usize = 4;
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

/// What to keep of one clip: word ranges (inclusive indexes into the clip's words), and the words
/// that were kept although they may be the crew's: a call that may be a line, or the first word
/// of a stretch that lies between no two calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipPlan {
    pub takes: Vec<(usize, usize)>,
    pub unsure: Vec<usize>,
    /// Whether any call was recognised in the clip.
    pub found: bool,
}

/// What separates a word from the one before it.
#[derive(Clone, Copy, Debug)]
struct Gap {
    /// Seconds of silence between the two.
    silence: f64,
    /// The word before ends a sentence. "…" does not: it is written for a speaker who hesitates.
    sentence: bool,
    /// The word before carries a punctuation mark.
    mark: bool,
}

impl Gap {
    /// What lies before a clip's first word and after its last.
    const EDGE: Gap = Gap { silence: f64::INFINITY, sentence: true, mark: true };

    /// The gap after the word `text`, as the transcript writes it.
    fn after(text: &str, silence: f64) -> Self {
        let text = text.trim_end_matches(['"', '\'', '”', '’', '»', ')']);
        let sentence = text.ends_with(['.', '!', '?']) && !text.ends_with("..");
        Self { silence, sentence, mark: text.ends_with(['.', '!', '?', '…', ',', ';', ':', '-', '–', '—']) }
    }

    fn apart(self) -> bool {
        self.sentence || self.silence >= APART_SECONDS
    }

    /// The transcript and the sound agree that something ended here.
    fn closed(self) -> bool {
        self.sentence && self.silence >= APART_SECONDS
    }

    fn long(self) -> bool {
        self.silence >= LONG_SECONDS
    }
}

/// A call phrase in a clip's words: `from..=to`.
#[derive(Clone, Copy, Debug)]
struct Hit {
    kind: Call,
    from: usize,
    to: usize,
    everyday: bool,
}

/// The call phrases in a clip's words, in order; longer phrases win, start before end before ready.
fn find_calls(norm: &[String], calls: &Calls) -> Vec<Hit> {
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
    let mut out = Vec::new();
    let mut i = 0;
    while i < norm.len() {
        let hit = phrases.iter().find(|(p, _)| norm.get(i..i + p.len()).is_some_and(|w| w.iter().zip(p).all(|(a, b)| a == b)));
        match hit {
            Some((p, kind)) => {
                let everyday = matches!(p.as_slice(), [w] if EVERYDAY.contains(&w.as_str()));
                out.push(Hit { kind: *kind, from: i, to: i + p.len() - 1, everyday });
                i += p.len();
            }
            None => i += 1,
        }
    }
    out
}

/// The words between two start calls, or between one and the clip's edge.
struct Stretch {
    words: Range<usize>,
    /// It follows a start call: a take begins with it.
    begun: bool,
    /// A start call follows it: whatever began has ended by then.
    followed: bool,
}

/// A clip's words as the planner reads them.
struct Reading<'a> {
    norm: &'a [String],
    hits: Vec<Hit>,
    /// Per word: the crew's talk or a ready call, which is no line where it stands alone.
    crew: Vec<bool>,
    /// What lies before each word, found out when a decision hangs on it.
    gaps: Vec<OnceCell<Gap>>,
    gap_before: &'a dyn Fn(usize) -> Gap,
}

impl<'a> Reading<'a> {
    fn new(norm: &'a [String], gap_before: &'a dyn Fn(usize) -> Gap, calls: &Calls) -> Self {
        let hits = find_calls(norm, calls);
        let ready = |i: usize| hits.iter().any(|h| h.kind == Call::Ready && (h.from..=h.to).contains(&i));
        let crew = norm.iter().enumerate().map(|(i, w)| CREW_TALK.contains(&w.as_str()) || ready(i)).collect();
        Self { norm, hits, crew, gaps: vec![OnceCell::new(); norm.len()], gap_before }
    }

    fn word_is(&self, i: usize, list: &[&str]) -> bool {
        self.norm.get(i).is_some_and(|w| list.contains(&w.as_str()))
    }

    /// What lies before word `i`; before the first and after the last word, the clip's edge.
    fn gap(&self, i: usize) -> Gap {
        self.gaps.get(i).filter(|_| i > 0).map_or(Gap::EDGE, |g| *g.get_or_init(|| (self.gap_before)(i)))
    }

    /// How many of these words are more than the crew's talk.
    fn said(&self, words: Range<usize>) -> usize {
        words.filter(|i| !self.crew.get(*i).copied().unwrap_or(true)).count()
    }

    /// The start calls. An everyday one follows the last call (or the clip's edge) with nothing
    /// but the crew's talk between, or stands on its own: "action" in a line does neither.
    fn starts(&self) -> Vec<Hit> {
        let on_its_own = |h: &Hit| {
            let before = self.gap(h.from);
            let led = before.apart() || before.mark || self.hits.iter().any(|r| r.kind == Call::Ready && r.to + 1 == h.from);
            led && self.gap(h.to + 1).apart()
        };
        let mut since = 0;
        let mut out = Vec::new();
        for h in &self.hits {
            match h.kind {
                Call::Start if !h.everyday || self.said(since..h.from) == 0 || on_its_own(h) => out.push(*h),
                Call::End if !h.everyday || self.gap(h.from).apart() => {}
                _ => continue,
            }
            since = h.to + 1;
        }
        out
    }

    /// The first word of the end call `h` when it is set apart from the line before it: its own,
    /// or the "ok" said in one breath with it. `start`: the first word after the start call.
    fn set_apart(&self, h: &Hit, start: usize) -> Option<usize> {
        let with_ok = h.from > start && !self.gap(h.from).apart() && self.word_is(h.from - 1, OKAY);
        let from = if with_ok { h.from - 1 } else { h.from };
        (from == start || self.gap(from).apart()).then_some(from)
    }

    /// The end call of a stretch, as a range of words: the last one that is certain.
    fn end(&self, s: &Stretch) -> Option<Range<usize>> {
        let ends: Vec<Hit> = self.hits.iter().filter(|h| h.kind == Call::End && s.words.contains(&h.from)).copied().collect();
        let mut rest = ends.as_slice();
        while let Some(last) = rest.last() {
            // calls one right after the other ("cắt, cắt!") are one
            let joined = rest.windows(2).rev().take_while(|w| matches!(w, [a, b] if a.to + 1 == b.from)).count();
            let (earlier, run) = rest.split_at(rest.len() - 1 - joined);
            let begin = run.iter().find_map(|h| self.set_apart(h, s.words.start).or((!h.everyday).then_some(h.from)));
            if let Some(begin) = begin
                && run.iter().any(|h| self.ends_take(h, last.to + 1, s, rest.len() == ends.len()))
            {
                return Some(begin..last.to + 1);
            }
            rest = earlier;
        }
        None
    }

    /// Whether the end call `h` ends the take of the stretch `s`. The run of calls it is part of
    /// ends before the word `after`; `last`: no other end call follows in the stretch.
    fn ends_take(&self, h: &Hit, after: usize, s: &Stretch, last: bool) -> bool {
        let begin = self.set_apart(h, s.words.start);
        let gap = self.gap(after);
        let said = self.said(after..s.words.end);
        let near = s.followed || said <= TAIL_WORDS;
        if !h.everyday {
            // "cut" touches the line when it is called on its last word. Where the talk goes on
            // it has to stand between two breaks, or it is a word of that talk.
            if said == 0 {
                return begin.is_some() || s.begun || s.followed;
            }
            let addressed = (after..s.words.end).all(|i| self.crew.get(i).copied().unwrap_or(true) || self.word_is(i, CALLED));
            return begin.is_some() && (addressed || (gap.apart() && near));
        }
        let Some(begin) = begin else { return false };
        if said == 0 {
            // nothing follows it, or the crew's talk: "Cắt! Được rồi." and not "Cắt được rồi."
            return after >= s.words.end || gap.apart() || gap.mark;
        }
        // More is said: a direction to the actors, or the rest of the scene. The word has to be a
        // sentence of its own between two silences; before another take a long silence will do.
        let alone = |g: Gap| g.closed() || (s.followed && g.long());
        last && near && alone(self.gap(begin)) && alone(gap) && !self.word_is(h.from, SHOUTED)
    }

    /// Where the performance begins when its start call was not heard and it ends at `until`:
    /// after the ready call that nothing but the crew's talk comes before and a long silence
    /// follows. "Chuẩn bị nguyên liệu …" is a line.
    fn after_ready(&self, until: usize) -> usize {
        let head = self.crew.iter().take(until).take_while(|c| **c).count();
        let mut ready = self.hits.iter().rev().filter(|h| h.kind == Call::Ready && h.to < head);
        ready.find_map(|h| (h.to + 1..=head).find(|i| self.gap(*i).long())).unwrap_or(0)
    }
}

/// The takes of one clip, from its normalised words alone: as if each was set apart.
pub fn plan_clip(norm: &[String], calls: &Calls) -> ClipPlan {
    plan(norm, &|_| Gap::EDGE, calls)
}

/// The takes of one clip, from its normalised words and what lies before each of them.
fn plan(norm: &[String], gap_before: &dyn Fn(usize) -> Gap, calls: &Calls) -> ClipPlan {
    let r = Reading::new(norm, gap_before, calls);
    let starts = r.starts();
    let mut takes: Vec<(usize, usize)> = Vec::new();
    let mut unsure: Vec<usize> = Vec::new();
    let mut keep = |words: Range<usize>, certain: bool| {
        if !words.is_empty() {
            unsure.extend((!certain).then_some(words.start));
            takes.push((words.start, words.end - 1));
        }
    };
    let mut from = 0;
    for k in 0..=starts.len() {
        let next = starts.get(k);
        let s = Stretch { words: from..next.map_or(norm.len(), |h| h.from), begun: k > 0, followed: next.is_some() };
        from = next.map_or(norm.len(), |h| h.to + 1);
        if let Some(call) = r.end(&s) {
            // before the first start call there can be a take whose own one was not heard
            let first = if s.begun { s.words.start } else { r.after_ready(call.start) };
            keep(first..call.start, s.begun || r.said(first..call.start) > 0);
            let talk = call.end..s.words.end;
            if r.said(talk.clone()) > TAIL_WORDS {
                keep(talk, false);
            }
        } else if !s.followed {
            keep(s.words, true);
        } else if s.begun {
            // a take whose end call was not heard, or a false start
            if !s.words.clone().all(|i| r.word_is(i, FALSE_START)) {
                keep(s.words, false);
            }
        } else if r.said(s.words.clone()) > TAIL_WORDS {
            keep(s.words, false);
        }
    }
    let head = HEAD_WORDS.min(starts.first().map_or(norm.len(), |h| h.from));
    let kept = |h: &&Hit| (h.kind != Call::Ready || h.from < head) && takes.iter().any(|(a, b)| (*a..=*b).contains(&h.from));
    unsure.extend(r.hits.iter().filter(kept).map(|h| h.from));
    unsure.sort_unstable();
    unsure.dedup();
    ClipPlan { takes, unsure, found: !r.hits.is_empty() }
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

/// What separates word `i` of a clip from the one before it. The word times can hide a silence
/// (the recogniser gives a word the time around it), so the sound between the two is looked at too.
fn gap_before(s: &Session, it: Option<&TrackItem>, own: &[&SeqWord], i: usize) -> Gap {
    let Some((earlier, later)) = i.checked_sub(1).and_then(|k| own.get(k)).zip(own.get(i)) else { return Gap::EDGE };
    let mut silence = (later.start - earlier.end).seconds();
    if silence < LONG_SECONDS
        && let Some(it) = it
        && let Boundary { placed: Placed::Silence, quiet: Some((from, to)), .. } = boundary(s, it, earlier, later, true, Tick::ZERO)
    {
        silence = silence.max((to - from).seconds());
    }
    Gap::after(&earlier.text, silence)
}

/// NTMapp: sound alone may start and end between two frames, and a removed range reaches to the edge
/// of its clip. When pictures are cut or move up with it, it takes the whole frames it touches, or
/// every later picture would lie between frames.
fn on_picture_frames(s: &Session, ranges: Vec<TimeRange>) -> Vec<TimeRange> {
    let Some((q, from)) = s.active_sequence().zip(ranges.first().map(|r| r.start)) else { return ranges };
    if !q.video_tracks.iter().filter(|t| !t.locked).any(|t| t.items.iter().any(|i| i.end() > from)) {
        return ranges;
    }
    tx::merge_ranges(ranges.into_iter().map(|r| grid::frames_over(q.settings.frame_rate, r)).collect())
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
        let it = audio_clip(s, *clip).cloned();
        // takes as positions in `own`
        let (takes, unsure, found): (Vec<(usize, usize)>, Vec<usize>, bool) = match &keep {
            Some(k) => match k.get(clip) {
                Some(given) => (joined(given.iter().filter_map(|(a, b)| idx.binary_search(a).ok().zip(idx.binary_search(b).ok())).collect()), Vec::new(), true),
                None => continue,
            },
            None => {
                let norm: Vec<String> = own.iter().map(|w| w.normalized()).collect();
                let plan = plan(&norm, &|i| gap_before(s, it.as_ref(), &own, i), &calls);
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
        let Some(it) = it else { continue };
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
            "unsure": unsure.iter().map(|k| json!({
                "word": idx.get(*k),
                "text": own.get(*k).map(|w| w.text.as_str()),
                "context": text_of(&own, k.saturating_sub(CONTEXT_WORDS)..k + CONTEXT_WORDS + 1),
            })).collect::<Vec<_>>(),
        }));
    }
    let merged = on_picture_frames(s, tx::merge_ranges(ranges));
    let warnings = match merged.first() {
        Some(first) => crate::transcript::check_locked(s, &words, first.start)?,
        None => Vec::new(),
    };
    let seconds: f64 = merged.iter().map(|r| r.duration.seconds()).sum();
    let placed = |how: Placed| cuts.iter().filter(|c| c.1 == how).count();
    // The cuts worth a look, at their place in the trimmed sequence; two that meet share a marker.
    let mut marks: BTreeMap<Tick, Vec<String>> = BTreeMap::new();
    for (at, how, between) in &cuts {
        if *how != Placed::Silence {
            marks.entry(after_removal(*at, &merged)).or_default().push(between.clone());
        }
    }
    let marked = match (&marker, dry_run || merged.is_empty()) {
        (Some(_), false) => marks.len(),
        _ => 0,
    };
    if !dry_run && !merged.is_empty() {
        s.edit_sequence("Trim Takes", |q, ctx, _| {
            tx::ripple_delete_ranges(q, merged.clone(), ctx);
            // the markers already there, those of an earlier run too, stay on what they mark
            move_markers(&mut q.markers, |t| after_removal(t, &merged));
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
        "warnings": warnings,
        "calls": {"start": calls.start, "ready": calls.ready, "end": calls.end},
        "next": "After a real run the word indexes change: run transcript.inspect again. `unsure` lists words that were left in although they may be the crew's, with the words around them: a call that may be a line, or the first word of a stretch between no two calls. `untouched` lists the clips where no call was recognised. Read these words, then pass `keep` (or your own `start`/`ready`/`end` lists, which replace the ones in `calls`). A take whose `startsIn`/`endsIn` is not `silence` had no silence between the call and the line: the cut is the best place in the sound, and a person should listen to it (`marker` puts a marker there).",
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

    /// What the planner makes of a clip in which `text` is said, with a silence at each `|` and
    /// none between the other words: the takes, and the words it is not sure about.
    fn heard(text: &str) -> (Vec<String>, Vec<String>) {
        let mut said: Vec<(&str, f64)> = Vec::new();
        let mut silence = 0.0;
        for w in text.split_whitespace() {
            if w == "|" {
                silence = 0.8;
            } else {
                said.push((w, silence));
                silence = 0.0;
            }
        }
        let norm: Vec<String> = said.iter().map(|(w, _)| filmcraft_project::transcript::normalize_word(w)).collect();
        let plan = plan(&norm, &|i| Gap::after(said[i - 1].0, said[i].1), &Calls::default());
        let text = |a: usize, b: usize| said[a..=b].iter().map(|(w, _)| *w).collect::<Vec<_>>().join(" ");
        (plan.takes.iter().map(|(a, b)| text(*a, *b)).collect(), plan.unsure.iter().map(|i| text(*i, *i)).collect())
    }

    /// Words that are calls on the set and lines in a scene. A line is never cut: where a word may
    /// be either, it is left in and reported.
    #[test]
    fn a_line_with_a_call_word_in_it_stays_whole() {
        // what is said, the takes, the words to check
        let cases: &[(&str, &[&str], &[&str])] = &[
            // the reports: one line was cut at "cắt" and "dừng", the other lost its beginning
            (
                "action Để chị cắt bánh cho các em nhé rồi mình cùng ăn với nhau và kể chuyện ngày xưa cut ok lại action Xin chào cả nhà cut",
                &["Để chị cắt bánh cho các em nhé rồi mình cùng ăn với nhau và kể chuyện ngày xưa", "Xin chào cả nhà"],
                &["cắt"],
            ),
            ("action em bảo anh dừng lại đi mà cut", &["em bảo anh dừng lại đi mà"], &["dừng"]),
            ("Hôm nay chúng ta bắt đầu làm bánh mì nhé", &["Hôm nay chúng ta bắt đầu làm bánh mì nhé"], &["bắt"]),
            // the director's cut was not recognised: the line's own word is no call for that
            ("action | em bảo anh dừng lại đi mà", &["em bảo anh dừng lại đi mà"], &["dừng"]),
            ("action | Cuối tuần mình đi chơi ở bãi cát", &["Cuối tuần mình đi chơi ở bãi cát"], &["cát"]),
            ("action | con thích | cắt | giấy màu", &["con thích cắt giấy màu"], &["cắt"]),
            ("action | Bánh chín rồi. | Cắt được rồi.", &["Bánh chín rồi. Cắt được rồi."], &["Cắt"]),
            // a "cut" said in one breath with the line before it is no call, whoever is spoken to
            ("action | để anh cut em nhé", &["để anh cut em nhé"], &["cut"]),
            // lines that begin or end like a call, with the call after them
            ("action | để chị cắt | cắt", &["để chị cắt"], &["cắt"]),
            ("action | bánh này cắt được rồi | cut | ok", &["bánh này cắt được rồi"], &["cắt"]),
            ("action | Dừng lại! | Anh đi đâu đấy? | cắt", &["Dừng lại! Anh đi đâu đấy?"], &["Dừng"]),
            ("action | Dừng! | Anh có nghe em nói không? | Cắt!", &["Dừng! Anh có nghe em nói không?"], &["Dừng!"]),
            ("action | Mình rửa rau | rồi cắt | rồi cho vào chảo | cut", &["Mình rửa rau rồi cắt rồi cho vào chảo"], &["cắt"]),
            // an actor who plays a director
            ("action | Cắt! | Làm lại đi! | cut", &["Cắt! Làm lại đi!"], &["Cắt!"]),
            // talking clips without any call
            ("Chuẩn bị nguyên liệu gồm có bột mì trứng và sữa", &["Chuẩn bị nguyên liệu gồm có bột mì trứng và sữa"], &["Chuẩn"]),
            ("Bắt đầu nào! | Con mở sách ra nhé.", &["Bắt đầu nào! Con mở sách ra nhé."], &["Bắt"]),
            ("Các bạn đã sẵn sàng chưa? | Mình đi thôi", &["Các bạn đã sẵn sàng chưa? Mình đi thôi"], &["sẵn"]),
            ("Camera của máy này chụp rất đẹp", &["Camera của máy này chụp rất đẹp"], &["Camera"]),
            ("một hai ba dô", &["một hai ba dô"], &["một"]),
            ("nhớ thêm một cái call to action vào cuối video nhé", &["nhớ thêm một cái call to action vào cuối video nhé"], &["action"]),
            ("Hôm nay mình review một bộ phim action cực hay", &["Hôm nay mình review một bộ phim action cực hay"], &["action"]),
            ("Mình cắt tóc cho em bé. | Cắt ngắn thôi nhé.", &["Mình cắt tóc cho em bé. Cắt ngắn thôi nhé."], &["cắt", "Cắt"]),
        ];
        for (text, takes, unsure) in cases {
            let (kept, doubtful) = heard(text);
            assert_eq!((kept, doubtful), (takes.iter().map(|t| t.to_string()).collect(), unsure.iter().map(|w| w.to_string()).collect()), "{text}");
        }
    }

    /// The calls themselves are still found, however they are given.
    #[test]
    fn a_call_that_is_set_apart_from_the_line_ends_the_take() {
        let cases: &[(&str, &[&str])] = &[
            ("chuẩn bị | action Con cắt tóc ở đâu đấy? | cắt | lại nhé | action Con cắt tóc ở tiệm | cắt", &["Con cắt tóc ở đâu đấy?", "Con cắt tóc ở tiệm"]),
            ("Rồi em đứng vào đây nhé | action | xin chào các bạn | cắt cắt | được rồi", &["xin chào các bạn"]),
            ("ba hai một action | xin chào các bạn | cut em nhé", &["xin chào các bạn"]),
            // the director goes on talking after the call
            ("action | Xin chào các bạn. | Cắt! | Em nói chậm lại một chút nhé", &["Xin chào các bạn."]),
            ("action | xin chào các bạn | ok cắt | đẹp", &["xin chào các bạn"]),
            // no start call was recognised: the ready calls go, and what comes before a call is a take
            ("Máy chạy | diễn | Xin chào cả nhà. | Cắt | tốt", &["Xin chào cả nhà."]),
            ("Xin chào các bạn mình là Lan | cut | ok lại | action Xin chào các bạn | cut", &["Xin chào các bạn mình là Lan", "Xin chào các bạn"]),
        ];
        for (text, takes) in cases {
            let (kept, _) = heard(text);
            assert_eq!(kept, *takes, "{text}");
        }
    }

    /// Where a take lies between no two calls, one of its calls was not heard: it stays, and its
    /// first word is reported.
    #[test]
    fn a_take_whose_call_was_not_heard_is_kept() {
        let (kept, unsure) = heard("action | Xin chào các bạn mình là Lan | action | Xin chào cả nhà | cut");
        assert_eq!(kept, ["Xin chào các bạn mình là Lan", "Xin chào cả nhà"]);
        assert_eq!(unsure, ["Xin"], "the first one");
        let line = "chào ".repeat(TAIL_WORDS + 1);
        for text in [format!("{line}| action | Xin chào | cut"), format!("action | Xin chào | cut | {line}| action | Xin chào | cut")] {
            let (kept, unsure) = heard(&text);
            assert!(kept.contains(&line.trim().to_string()), "{text}: {kept:?}");
            assert_eq!(unsure, ["chào"], "{text}");
        }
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

    /// The demo project with a file at its end in which something is heard at `voiced`, and that
    /// the recogniser wrote down as `said`; the folder of the file.
    fn recorded(name: &str, voiced: &[(f64, f64)], said: &[(&str, f64, f64)]) -> (Session, std::path::PathBuf) {
        let dir = crate::media_test_util::tmp_dir(name);
        let path = dir.join("take.wav");
        let end = said.iter().map(|w| w.2).fold(0.0, f64::max) + 1.0;
        let voiced: Vec<(f64, f64, f64)> = voiced.iter().map(|(a, b)| (*a, *b, 0.5)).collect();
        std::fs::write(&path, crate::voiceover::write_wav_f32(&sound(end, &voiced), RATE)).unwrap();
        let mut s = Session::default();
        s.execute("file.openDemoProject", json!({})).unwrap();
        let r = s.execute("edit.pasteMedia", json!({"paths": [path.to_string_lossy()]})).unwrap();
        let it = audio_clip(&s, ClipId(r["clips"][0].as_u64().unwrap())).unwrap();
        let (item, source_in) = (it.item, it.source_in);
        let mut t = Transcript { language: "vi".into(), ..Default::default() };
        for (text, from, to) in said {
            t.words.push(Word::new(*text, source_in + Tick::from_seconds_f64(*from), source_in + Tick::from_seconds_f64(*to)));
        }
        t.normalize();
        s.transcriber = Some(Arc::new(FixedTranscriber { transcript: crate::transcript::to_asr(t), id: "fixed".into() }));
        s.execute("transcript.generate", json!({"items": [item.0]})).unwrap();
        (s, dir)
    }

    /// The recogniser gave no punctuation and each word the time up to the next one, so only the
    /// sound tells "cắt!" after the line from "để chị cắt".
    #[test]
    fn a_silence_in_the_sound_tells_a_call_from_a_word_of_the_line() {
        let said = [("action", 0.0, 1.0), ("để", 1.0, 1.6), ("chị", 1.6, 2.0), ("cắt", 2.0, 3.0)];
        for (voiced, line, unsure) in [
            (&[(0.3, 0.8), (1.2, 2.0), (2.6, 2.9)][..], &["để", "chị"][..], json!([])),
            (&[(0.3, 0.8), (1.2, 2.9)][..], &["để", "chị", "cắt"][..], json!([{"word": 3, "text": "cắt", "context": "action để chị cắt"}])),
        ] {
            let (mut s, dir) = recorded("trim-takes-silence", voiced, &said);
            let r = s.execute("transcript.trimTakes", json!({})).unwrap();
            assert_eq!(words(&mut s), line, "{r}");
            assert_eq!(r["clips"][0]["unsure"], unsure, "{r}");
            assert_eq!(r["cutsPlacedInSilence"], r["cuts"], "{r}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The reported clips through the command: a transcript without punctuation or pauses, and
    /// sound that never stops, so nothing but the words tells a call from a line.
    #[test]
    fn the_command_keeps_the_reported_lines_and_lists_the_words_to_check() {
        for (text, line, unsure) in [
            (
                "action Để chị cắt bánh cho các em nhé rồi mình cùng ăn với nhau và kể chuyện ngày xưa cut ok lại action Xin chào cả nhà cut",
                "Để chị cắt bánh cho các em nhé rồi mình cùng ăn với nhau và kể chuyện ngày xưa Xin chào cả nhà",
                "cắt",
            ),
            ("action em bảo anh dừng lại đi mà cut", "em bảo anh dừng lại đi mà", "dừng"),
            ("Hôm nay chúng ta bắt đầu làm bánh mì nhé", "Hôm nay chúng ta bắt đầu làm bánh mì nhé", "bắt"),
        ] {
            let said: Vec<(&str, f64, f64)> = text.split_whitespace().enumerate().map(|(i, w)| (w, 0.3 * i as f64, 0.3 * (i + 1) as f64)).collect();
            let (mut s, dir) = recorded("trim-takes-lines", &[(0.0, 0.3 * said.len() as f64)], &said);
            let before = s.active_sequence().unwrap().duration();
            let r = s.execute("transcript.trimTakes", json!({})).unwrap();
            assert_eq!(words(&mut s).join(" "), line, "{r}");
            let listed: Vec<&str> = r["clips"][0]["unsure"].as_array().unwrap().iter().filter_map(|u| u["text"].as_str()).collect();
            assert_eq!(listed, [unsure], "{r}");
            assert_eq!(s.active_sequence().unwrap().duration() < before, text != line, "{r}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A locked track stays when the others are cut and closed up. With the voice or the picture
    /// of the take on it the two would part, so the command says which track it is and does
    /// nothing; any other locked track is named in the result.
    #[test]
    fn a_take_with_a_locked_half_is_refused_and_another_locked_track_is_reported() {
        let mut s = session(TAKE);
        for half in ["A1", "V1"] {
            s.execute("timeline.setTrack", json!({"track": half, "locked": true})).unwrap();
            let before = s.project.to_json();
            for p in [json!({}), json!({"dryRun": true})] {
                let e = s.execute("transcript.trimTakes", p).unwrap_err().to_string();
                assert!(e.contains(half) && e.contains("locked"), "{e}");
            }
            assert_eq!(s.project.to_json(), before, "nothing was cut");
            s.execute("timeline.setTrack", json!({"track": half, "locked": false})).unwrap();
        }
        // the music has nothing to do with the take
        s.execute("timeline.setTrack", json!({"track": "A2", "locked": true})).unwrap();
        let r = s.execute("transcript.trimTakes", json!({})).unwrap();
        assert_eq!(words(&mut s), ["Xin", "chào."]);
        assert!(r["warnings"][0].as_str().is_some_and(|w| w.contains("A2")), "{r}");
        // nothing left to cut: a locked track is no reason to refuse
        s.execute("timeline.setTrack", json!({"track": "A1", "locked": true})).unwrap();
        s.execute("transcript.trimTakes", json!({})).unwrap();
    }

    /// Sound that starts and ends half a frame past a frame, with calls at both ends: the pictures over
    /// it stay on frames, and no crumb of the sound is left. Without pictures the sound keeps its exact
    /// start.
    #[test]
    fn sound_between_frames_does_not_move_the_pictures_off_their_frames() {
        let dir = crate::media_test_util::tmp_dir("trim-takes-frames");
        let path = dir.join("take.wav");
        std::fs::write(&path, crate::voiceover::write_wav_f32(&sound(5.0, &[(0.2, 0.7, 0.5), (1.2, 2.0, 0.5), (3.0, 3.4, 0.5)]), RATE)).unwrap();
        for pictures in [true, false] {
            let mut s = Session::default();
            s.execute("file.newSequence", json!({"name": "Takes", "width": 64, "height": 36, "fps": 25, "video": 1, "audio": 1})).unwrap();
            let rate = s.sequence_rate();
            let f = |n: i64| rate.tick_of(n);
            let half = Tick(f(1).0 / 2);
            if pictures {
                let bars = s.execute("file.newBarsAndTone", json!({"seconds": 10})).unwrap()["item"].clone();
                for (at, len) in [(0, 30), (30, 30), (60, 90)] {
                    s.execute("timeline.place", json!({"item": bars, "frame": at, "sourceIn": 0, "duration": f(len).0, "audio": false})).unwrap();
                }
            }
            let item = s.execute("file.import", json!({"paths": [path.to_string_lossy()]})).unwrap()["items"][0].clone();
            let words: Vec<Value> = [("Action!", 0.2, 0.7), ("Xin", 1.2, 1.6), ("chào.", 1.6, 2.0), ("Cut!", 3.0, 3.4)]
                .iter()
                .map(|(text, from, to)| json!({"text": text, "start": Tick::from_seconds_f64(*from).0, "end": Tick::from_seconds_f64(*to).0}))
                .collect();
            s.execute("transcript.set", json!({"item": item, "transcript": {"language": "vi", "words": words}})).unwrap();
            s.execute("timeline.place", json!({"item": item, "frame": 10, "sourceIn": 0, "duration": f(100).0})).unwrap();
            let seq = s.state.active_sequence.unwrap();
            Arc::make_mut(&mut s.project).sequence_mut(seq).unwrap().audio_tracks[0].items[0].start += half;

            let r = s.execute("transcript.trimTakes", json!({})).unwrap();
            assert_eq!(self::words(&mut s), ["Xin", "chào."], "{r}");
            let q = s.active_sequence().unwrap();
            q.check().unwrap();
            assert_ne!(q.video_tracks[0].items.is_empty(), pictures);
            for i in &q.video_tracks[0].items {
                assert!(grid::on_frame(rate, i.start) && grid::on_frame(rate, i.end()), "{:?}..{:?} between frames: {r}", i.start, i.end());
            }
            assert_eq!(q.audio_tracks[0].items.len(), 1, "{r}");
            let take = &q.audio_tracks[0].items[0];
            assert!(take.duration >= f(1), "{r}");
            assert_eq!(take.start, if pictures { f(10) } else { f(10) + half }, "{r}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Markers stay on what they mark: a later shot's with the shot, and one on a call with the
    /// cut that took the call away. They are the review marks of an earlier run, too.
    #[test]
    fn markers_follow_the_cuts() {
        let mut s = session(TAKE);
        let start = |s: &Session, k: usize| s.active_sequence().unwrap().audio_tracks[0].items[k].start;
        s.execute("markers.clearAll", json!({})).unwrap();
        let (take, next) = (start(&s, 0), start(&s, 1));
        for (name, at) in [("call", take + Tick::from_seconds_f64(0.7)), ("next shot", next)] {
            s.execute("markers.add", json!({"time": at.0, "name": name})).unwrap();
        }
        s.execute("transcript.trimTakes", json!({})).unwrap();
        assert!(start(&s, 1) < next, "the next shot moved up");
        let marks: Vec<(String, Tick)> = s.active_sequence().unwrap().markers.iter().map(|m| (m.name.clone(), m.start)).collect();
        assert_eq!(marks, [("call".to_string(), take), ("next shot".to_string(), start(&s, 1))]);
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(s.active_sequence().unwrap().markers.last().map(|m| m.start), Some(next), "one undo step");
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
