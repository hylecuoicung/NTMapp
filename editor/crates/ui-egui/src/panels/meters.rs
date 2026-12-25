//! Audio Meters: the Mix's channel levels and loudness.

use craft::audio::ui::meter::{ChannelLevel, LoudnessReadout, MeterBridge, MeterScale, ScaleSide};
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _};
use craft::ui::sections::Panel;

use crate::FilmcraftApp;
use crate::dock::{LayoutExt as _, PanelKind};

/// Meter key of the recording input.
pub(crate) const INPUT_METER: u64 = u64::MAX - 1;

/// NTMapp: how far back playing can begin and still go on with the loudness reading. The mix is
/// measured before it is heard (0.2 s and the output's own buffer), so after a pause its last part
/// comes again.
const RESUME_S: f64 = 0.5;

/// Updates meter sources and ballistics once per frame.
pub(crate) fn step(app: &mut FilmcraftApp, ctx: &egui::Context, dt: f32) {
    feed_loudness(app);
    let mut fresh: Vec<_> = app.session.previews.live.take_meters().into_iter().map(|(k, v)| (k.0, v)).collect();
    filmcraft_engine::voiceover::post_input_meter(&mut app.session);
    let input = app.session.previews.live.take_input_meter();
    if !input.is_empty() {
        fresh.push((INPUT_METER, input));
    }
    let live = app.playback.playing || app.session.voiceover.recording() || app.scrub.is_open();
    let (level_fall, peak_fall) = if live { (20.0, 6.0) } else { (360.0, 360.0) };
    let dt = dt.clamp(0.0, 0.1);
    for meter in app.meters.values_mut().flatten() {
        meter.level = (meter.level - level_fall * dt).max(-90.0);
        meter.peak = (meter.peak - peak_fall * dt).max(-90.0);
    }
    if live {
        for (strip, samples) in fresh {
            let meters = app.meters.entry(strip).or_default();
            if meters.len() != samples.len() {
                *meters = vec![ChannelLevel { level: -90.0, peak: -90.0 }; samples.len()];
            }
            for (meter, sample) in meters.iter_mut().zip(samples) {
                let db = 20.0 * sample.max(1e-6).log10();
                meter.level = meter.level.max(db);
                meter.peak = meter.peak.max(db);
            }
        }
    }
    if let Some(hold) = &app.holds.meters {
        for (strip, channels) in &hold.levels {
            app.meters.insert(*strip, channels.iter().map(|l| ChannelLevel { level: l[0], peak: l[1] }).collect());
        }
    }
    // repaint while the meters still move: live, or a strip the hold does not pin is above the floor (#1062)
    let moving = |m: &ChannelLevel| (m.level.is_finite() && m.level > -90.0) || (m.peak.is_finite() && m.peak > -90.0);
    let held = app.holds.meters.as_ref();
    if live || app.meters.iter().any(|(strip, channels)| !held.is_some_and(|h| h.levels.contains_key(strip)) && channels.iter().any(moving)) {
        ctx.request_repaint();
    }
}

/// Levels of a strip, including the voice-over input at [`INPUT_METER`].
pub(crate) fn levels(app: &FilmcraftApp, strip: u64) -> &[ChannelLevel] {
    app.meters.get(&strip).map_or(&[], Vec::as_slice)
}

/// NTMapp: whether sample `at` of a stream at `rate` goes on where the meter has got to: a pause
/// lies between the two at most, and no seek.
fn goes_on((meter, next): &(filmcraft_audio_dsp::LoudnessMeter, i64), at: i64, rate: i64) -> bool {
    let ahead = at as f64 / rate as f64 - *next as f64 / meter.sample_rate();
    (-RESUME_S..=1.0).contains(&ahead)
}

/// Feed the loudness meter with exactly the programme audio played since the last frame
/// (consecutive, non-overlapping blocks, so gating and integration are correct). Seeks reset it.
pub(crate) fn feed_loudness(app: &mut FilmcraftApp) {
    if !app.playback.playing {
        app.session.previews.live.set_wants_loudness(false);
        return;
    }
    // Nobody reads the loudness while the Audio Meters panel is not in front: skip the re-mix on the UI
    // thread, and drop the meter so its next reading starts fresh instead of integrating across the gap (#5807).
    if !app.ui.dock.is_visible(PanelKind::AudioMeters) {
        app.session.previews.live.set_wants_loudness(false);
        app.loudness = None;
        return;
    }
    app.session.previews.live.set_wants_loudness(true);
    // NTMapp: another sequence that plays from about the same place is no pause
    if app.loudness_of != app.session.state.active_sequence {
        app.loudness_of = app.session.state.active_sequence;
        app.loudness = None;
    }
    let Some(seq) = app.session.active_sequence() else { return };
    // When desktop playback is driven by the background audio-mix thread, consume the stereo blocks
    // it already mixed instead of decoding and mixing the sequence a second time on the UI thread.
    // The web build mixes in the output callback, which posts no blocks (`audio::playback_mix`): it
    // keeps the re-mix below, or its loudness would never be fed.
    if app.playback.audio_clock && cfg!(not(target_arch = "wasm32")) {
        let blocks = app.session.previews.live.take_loudness_blocks();
        for (block_sr, start, left, right) in blocks {
            let block_sr = i64::from(block_sr.max(1));
            let len = left.len().min(right.len()) as i64;
            if len == 0 {
                continue;
            }
            let same = |l: &(filmcraft_audio_dsp::LoudnessMeter, i64)| l.0.sample_rate() == block_sr as f64 && goes_on(l, start, block_sr);
            if !app.loudness.as_ref().is_some_and(same) {
                app.loudness = Some((filmcraft_audio_dsp::LoudnessMeter::new(block_sr as f64, 2), start));
            }
            if let Some((m, n)) = app.loudness.as_mut() {
                // NTMapp: what was measured before a pause is not measured twice
                let from = (*n - start).clamp(0, len);
                m.process(&[&left[from as usize..len as usize], &right[from as usize..len as usize]]);
                *n = (start + len).max(*n);
            }
        }
        return;
    }
    let sr = seq.settings.sample_rate as i64;
    let now = app.session.playhead().to_units_floor(sr);
    // NTMapp: before the first picture is ready nothing is heard yet, and the meter can be at the
    // output's rate
    let waiting = app.playback.preroll.is_some();
    if !app.loudness.as_ref().is_some_and(|l| goes_on(l, now, sr) && (waiting || l.0.sample_rate() == sr as f64)) {
        app.loudness = Some((filmcraft_audio_dsp::LoudnessMeter::new(sr as f64, 2), now));
        return;
    }
    if waiting {
        return;
    }
    let next = app.loudness.as_ref().map_or(now, |l| l.1);
    if now <= next {
        return;
    }
    let provider = app.session.media.provider(app.session.project.clone(), app.session.services.clone());
    let Some(seq_id) = app.session.state.active_sequence else { return };
    let buf = app.session.previews.mix(&app.session.project, seq_id, next, (now - next) as usize, &provider);
    if let Some((m, n)) = app.loudness.as_mut() {
        let chans: Vec<&[f32]> = buf.channels.iter().take(2).map(Vec::as_slice).collect();
        if chans.len() == 2 {
            m.process(&chans);
        } else if let Some(c) = chans.first() {
            m.process(&[c, c]);
        }
        *n = now;
    }
}

/// Shows the Mix meters and loudness readout.
pub(crate) fn show(app: &mut FilmcraftApp, ui: &mut egui::Ui) {
    let nch = app.session.active_sequence().map(|q| filmcraft_render::mixer::width_of(q.settings.audio_master)).unwrap_or(2);
    let names: Vec<craft::ui::runtime::env::Label> =
        filmcraft_audio_dsp::channels::Layout::from_channels(nch).names().iter().map(|name| (*name).into()).collect();
    // One bar per channel of the current Mix: levels cached at another width (a stereo pass before a
    // switch to 5.1) are cut or padded with silence.
    let silent = ChannelLevel { level: -90.0, peak: -90.0 };
    let channels: Vec<ChannelLevel> = levels(app, filmcraft_render::mixer::MASTER.0).iter().copied().chain(std::iter::repeat(silent)).take(nch).collect();
    let held = app.holds.meters.as_ref().and_then(|hold| hold.loudness);
    let (momentary, short_term, integrated, true_peak) = held.map_or_else(
        || {
            app.loudness.as_ref().map_or((f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |(l, _)| {
                (l.momentary(), l.short_term(), l.integrated(), l.true_peak_dbtp())
            })
        },
        |l| (l.momentary, l.short_term, l.integrated, l.true_peak),
    );
    let readout = LoudnessReadout { momentary, short_term, integrated, true_peak, true_peak_danger: -1.0 };
    Panel::new("Audio Meters").sizing(craft::ui::contract::Sizing::Fill).show(ui, |ui, _| {
        MeterBridge::new("Audio Meters", &channels)
            .automation_key("audioMeters")
            .names(names.clone())
            .scale(MeterScale { range: -57.0..=0.0, steps: &[3.0, 6.0, 12.0, 24.0], side: ScaleSide::End })
            .readout(readout)
            .sizing(craft::ui::contract::Sizing::Fill)
            .show(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use serde_json::json;

    /// The playing demo project with the Audio Meters shown.
    fn playing() -> Harness<'static, FilmcraftApp> {
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let mut harness = Harness::builder().with_size(egui::vec2(1280.0, 800.0)).with_step_dt(1.0 / 60.0).build_eframe(move |cc| {
            crate::framework::install_headless(&cc.egui_ctx);
            FilmcraftApp::new(session, &cc.egui_ctx)
        });
        harness.step();
        assert!(harness.state().ui.dock.is_visible(PanelKind::AudioMeters), "the default layout shows the meters");
        harness.state_mut().play(1.0);
        harness
    }

    fn frames(harness: &mut Harness<'static, FilmcraftApp>, n: usize) {
        for _ in 0..n {
            harness.step();
        }
    }

    /// The position the loudness meter has been fed up to, if it exists.
    fn fed_to(harness: &Harness<'static, FilmcraftApp>) -> Option<i64> {
        harness.state().loudness.as_ref().map(|l| l.1)
    }

    /// NTMapp: the mix is measured ahead of what is heard, so after a pause its last part comes
    /// again. The reading goes on over the whole programme, each sample once; a seek begins a new one.
    #[test]
    fn a_pause_does_not_begin_the_loudness_reading_again() {
        const RATE: i64 = 44_100; // the output's rate, which is not always the sequence's
        let mut session = filmcraft_engine::Session::default();
        session.execute("file.openDemoProject", json!({})).unwrap();
        let mut app = FilmcraftApp::new(session, &egui::Context::default());
        assert!(app.ui.dock.is_visible(PanelKind::AudioMeters), "the premise: the meters are shown");
        // a loud second, then a quiet programme
        let programme: Vec<f32> = (0..RATE * 4).map(|i| if i < RATE { 0.5 } else { 0.05 } * (i as f32 * 0.1).sin()).collect();
        // play from second `from` to `to`; by then the output's thread has mixed up to `mixed`
        let play = |app: &mut FilmcraftApp, from: f64, mixed: f64| {
            app.session.set_playhead(filmcraft_time::Tick::from_seconds_f64(from));
            app.play(1.0);
            feed_loudness(app);
            app.playback.preroll = None;
            app.playback.audio_clock = true;
            feed_loudness(app);
            let (mut at, end) = ((from * RATE as f64) as usize, (mixed * RATE as f64) as usize);
            while at < end {
                let block = programme[at..(at + 1024).min(end)].to_vec();
                app.session.previews.live.post_loudness_block(RATE as u32, at as i64, block.clone(), block);
                at += 1024;
                feed_loudness(app);
            }
            app.stop();
            feed_loudness(app);
        };
        play(&mut app, 0.0, 2.2); // paused at 2 s
        play(&mut app, 2.0, 4.0);
        let mut whole = filmcraft_audio_dsp::LoudnessMeter::new(RATE as f64, 2);
        whole.process(&[&programme, &programme]);
        let (meter, next) = app.loudness.as_ref().expect("a reading");
        assert_eq!(*next, RATE * 4);
        assert!((meter.integrated() - whole.integrated()).abs() < 1e-6, "{} for a programme of {}", meter.integrated(), whole.integrated());
        assert!((meter.true_peak_dbtp() - whole.true_peak_dbtp()).abs() < 1e-6, "the loud second still counts");

        // playing the quiet part again after a seek reads that part alone
        play(&mut app, 2.0, 3.0);
        let (meter, _) = app.loudness.as_ref().expect("a reading");
        assert!(meter.true_peak_dbtp() < whole.true_peak_dbtp() - 10.0, "{}", meter.true_peak_dbtp());

        // and so does another sequence that plays from where this one was paused
        play(&mut app, 0.0, 2.2);
        app.session.execute("file.newSequence", json!({"name": "Other"})).unwrap();
        app.session.prefs.timeline.return_to_beginning = false; // it is empty: its end is its start
        play(&mut app, 2.0, 3.0);
        let (meter, _) = app.loudness.as_ref().expect("a reading");
        assert!(meter.true_peak_dbtp() < whole.true_peak_dbtp() - 10.0, "{}", meter.true_peak_dbtp());
    }

    /// With the meters closed, playing re-mixes nothing for the loudness readout; opening them feeds it again
    /// from the playhead, with a fresh meter.
    #[test]
    fn closed_meters_are_not_fed_and_start_fresh_when_shown() {
        let mut harness = playing();
        frames(&mut harness, 12);
        let shown = fed_to(&harness).expect("the shown meters are fed while playing");
        assert!(harness.state().playback.playing);

        harness.state_mut().apply_dock(craft::behavior::dock::Action::close(PanelKind::AudioMeters)).unwrap();
        frames(&mut harness, 12);
        assert!(harness.state().playback.playing, "playback goes on");
        assert!(!harness.state().ui.dock.is_visible(PanelKind::AudioMeters));
        assert!(fed_to(&harness).is_none(), "nothing is mixed for a loudness nobody sees");

        harness.state_mut().show_panel(PanelKind::AudioMeters);
        frames(&mut harness, 12);
        let again = fed_to(&harness).expect("the reopened meters are fed again");
        assert!(again > shown, "the new reading follows the playhead: {again} after {shown}");
        let sr = i64::from(harness.state().session.active_sequence().expect("sequence").settings.sample_rate);
        assert!(again <= harness.state().session.playhead().to_units_floor(sr), "no catch-up past the playhead");
    }
}
