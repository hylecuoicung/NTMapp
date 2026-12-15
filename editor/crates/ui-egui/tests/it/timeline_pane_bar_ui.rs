//! The track panes' scroll bars (the bar at the end of the video and audio panes, left of the meters) take a drag of
//! their thumb: the middle scrolls the pane's tracks up and down, as the mouse wheel does, and an end zooms them.

use crate::support::{Drive, builder, demo_session, driver, launch, painted_rects, pointer_drag_by, start};
use serde_json::json;

driver!(Driver);

impl Driver {
    /// The demo in a `size` window, with `extra` more video and audio tracks.
    fn tracks(size: egui::Vec2, extra: u32) -> Self {
        let (harness, tx) = launch(demo_session(), builder().with_size(size));
        let mut d = start(Driver { harness, tx });
        d.exec("sequence.addTracks", json!({"video": extra, "audio": extra}));
        d.frames(4);
        d
    }

    /// The usual window with 12 more tracks of each kind: both panes run past their height.
    fn tall() -> Self {
        Self::tracks(egui::vec2(1600.0, 980.0), 12)
    }

    /// (video pane, audio pane) scroll.
    fn scrolls(&mut self) -> (f32, f32) {
        let t = &self.app().ui.timeline;
        (t.v_scroll, t.a_scroll)
    }

    /// The panes' bars from the top, each as (track, thumb): a bar's track is a rect painted at the right end of the
    /// lanes with its thumb painted inside it, as wide as it and no longer.
    fn bars(&mut self) -> Vec<(egui::Rect, egui::Rect)> {
        let lanes = crate::support::egui_rect(crate::support::rect_of(&self.element("timeline.tracks")));
        let rects: Vec<egui::Rect> = painted_rects(&self.harness)
            .into_iter()
            .map(|(shape, _)| shape.rect)
            .filter(|r| r.width() > 4.0 && r.width() < 24.0 && (r.max.x - lanes.max.x).abs() < 1.0 && lanes.contains_rect(*r))
            .collect();
        // A thumb as long as its bar is painted over the same rect.
        let mut bars: Vec<_> = rects
            .iter()
            .enumerate()
            .filter_map(|(i, track)| {
                let (_, thumb) = rects.iter().enumerate().find(|(j, t)| *j != i && track.contains_rect(**t) && t.width() == track.width())?;
                Some((*track, *thumb))
            })
            .filter(|(track, thumb)| thumb.height() <= track.height())
            .collect();
        // Keep the longest rect of each bar as its track.
        bars.sort_by(|a, b| a.0.min.y.total_cmp(&b.0.min.y).then(b.0.height().total_cmp(&a.0.height())));
        bars.dedup_by(|a, b| a.0.min.y == b.0.min.y || b.0.contains_rect(a.0));
        bars
    }

    fn element(&mut self, id: &str) -> serde_json::Value {
        self.elements(id).into_iter().find(|e| e["id"] == id).unwrap_or_else(|| panic!("no element {id}"))
    }

    /// The row height of track `name` (`"A1"`).
    fn row_height(&mut self, name: &str) -> f32 {
        crate::support::rect_of(&self.element(&format!("timeline.track.{name}")))[3] as f32
    }

    fn audio_bar(&mut self) -> (egui::Rect, egui::Rect) {
        let bars = self.bars();
        assert_eq!(bars.len(), 2, "a bar beside each pane: {bars:?}");
        bars[1]
    }

    fn video_bar(&mut self) -> (egui::Rect, egui::Rect) {
        let bars = self.bars();
        assert_eq!(bars.len(), 2, "a bar beside each pane: {bars:?}");
        bars[0]
    }
}

#[test]
fn a_drag_on_the_middle_of_the_audio_panes_thumb_scrolls_its_tracks() {
    let mut d = Driver::tall();
    let (_, thumb) = d.audio_bar();
    assert_eq!(d.scrolls(), (0.0, 0.0));
    pointer_drag_by(&mut d, thumb.center(), 0.0, 20.0, 20, 3);
    let (video, audio) = d.scrolls();
    assert!(audio > 0.0, "the audio pane scrolled down: {audio}");
    assert_eq!(video, 0.0, "the video pane stays");
    let (_, moved) = d.audio_bar();
    assert!(moved.min.y > thumb.min.y, "the thumb followed the pointer: {thumb:?} -> {moved:?}");
    // Back up again.
    pointer_drag_by(&mut d, moved.center(), 0.0, -40.0, 20, 3);
    assert_eq!(d.scrolls().1, 0.0, "the audio pane is back at its top");
}

#[test]
fn a_drag_on_the_middle_of_the_video_panes_thumb_scrolls_its_tracks() {
    let mut d = Driver::tall();
    // The video pane stands on its divider: at rest it shows V1 and the thumb sits at the bar's bottom.
    let (track, thumb) = d.video_bar();
    assert!((thumb.max.y - track.max.y).abs() < 0.5, "{track:?} {thumb:?}");
    pointer_drag_by(&mut d, thumb.center(), 0.0, -20.0, 20, 3);
    let (video, audio) = d.scrolls();
    assert!(video > 0.0, "the video pane scrolled up to the higher tracks: {video}");
    assert_eq!(audio, 0.0, "the audio pane stays");
    let (_, moved) = d.video_bar();
    pointer_drag_by(&mut d, moved.center(), 0.0, 40.0, 20, 3);
    assert_eq!(d.scrolls().0, 0.0, "the video pane is back on V1");
}

#[test]
fn a_drag_on_an_end_of_a_panes_thumb_zooms_its_tracks() {
    let mut d = Driver::tall();
    let before = (d.row_height("A1"), d.row_height("V1"));
    let (_, thumb) = d.audio_bar();
    // The thumb's bottom end: dragging it down shows more of the pane, so its tracks get lower.
    pointer_drag_by(&mut d, egui::pos2(thumb.center().x, thumb.max.y - 2.0), 0.0, 20.0, 20, 3);
    let after = (d.row_height("A1"), d.row_height("V1"));
    assert!(after.0 < before.0, "the audio tracks got lower: {before:?} -> {after:?}");
    assert_eq!(after.1, before.1, "the video tracks keep their height");
    assert_eq!(d.scrolls(), (0.0, 0.0), "an end zooms, it does not scroll");
}

#[test]
fn with_many_tracks_the_thumbs_middle_still_scrolls() {
    let mut d = Driver::tracks(egui::vec2(1600.0, 980.0), 40);
    let (_, thumb) = d.audio_bar();
    pointer_drag_by(&mut d, thumb.center(), 0.0, 20.0, 20, 3);
    assert!(d.scrolls().1 > 0.0, "the audio pane scrolled: {:?}", d.scrolls());
}

#[test]
fn a_short_panes_thumb_still_scrolls_its_tracks() {
    // A low window leaves the audio pane's bar shorter than the thumb's least length under the zoom grips.
    let mut d = Driver::tracks(egui::vec2(1280.0, 600.0), 3);
    let (track, thumb) = d.audio_bar();
    pointer_drag_by(&mut d, thumb.center(), 0.0, 12.0, 12, 3);
    assert!(d.scrolls().1 > 0.0, "the audio pane scrolled: bar {track:?}, thumb {thumb:?}, scrolls {:?}", d.scrolls());
}
