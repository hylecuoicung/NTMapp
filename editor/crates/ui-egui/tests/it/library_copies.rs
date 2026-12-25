//! NTMapp: the fixes the copy of craft-ui-contract in `editor/vendor/` carries. The copy leaves the crate's own tests
//! out, so what a fix is there for is held here; the one for the title bar is in `titlebar_ui.rs`. The README.md of the
//! copy lists the fixes with the pull request of storytold/craft-libs each comes from.

use std::cell::Cell;
use std::rc::Rc;

use craft::ui::buttons::Button;
use craft::ui::contract::{MemoProps, MemoView, Props as _, Scroll, Show as _, ShowContainer as _};
use craft::ui::layout::RowAlign;
use craft::ui::layout_components::{Row, Stack};
use craft::ui::testing::layout::{allocate, in_region};
use craft::ui::testing::{Fixture, MemoRun, audit_replays, is_measuring, last_pass_memo_runs};
use egui::{Pos2, Rect, Vec2};

/// craft-libs #8567: at 125, 150 or 200 % a dialog's last button could go to a second line that the dialog
/// does not show. Buttons that fit a row placed at its end stay on one line, whatever fractions their widths have.
#[test]
fn buttons_that_fit_a_row_at_its_end_stay_on_one_line() {
    let widths = Rc::new(Cell::new((0.0_f32, 0.0_f32)));
    let seen = Rc::new(Cell::new((Rect::NOTHING, Rect::NOTHING)));
    let (asked, shown) = (Rc::clone(&widths), Rc::clone(&seen));
    let mut fixture = Fixture::new(move |ui| {
        let (first, second) = asked.get();
        Row::new().wrap(true).align(RowAlign::End).fill_width().show(ui, |ui, _| {
            let rects = (allocate(ui, Vec2::new(first, 27.3)), allocate(ui, Vec2::new(second, 27.3)));
            if !is_measuring(ui.ctx()) {
                shown.set(rects);
            }
        });
    });
    let mut wrapped = Vec::new();
    for (first, second) in [(87.8, 98.4), (84.3, 93.1), (91.7, 102.9), (66.6, 133.3)] {
        widths.set((first, second));
        for step in 0..40 {
            let band = 300.0 + step as f32 * 7.3;
            fixture.room(Vec2::new(band, 200.0)).settle();
            let (a, b) = seen.get();
            assert!(a.width() > 0.0 && b.width() > 0.0, "the row shows both in {band}: {a:?}, {b:?}");
            if (a.center().y - b.center().y).abs() > 0.1 {
                wrapped.push(format!("{first} + {second} in {band}: {a:?}, {b:?}"));
            }
        }
    }
    assert!(wrapped.is_empty(), "went on two lines: {wrapped:#?}");
}

#[derive(MemoProps)]
struct Label(&'static str);

fn label(props: &mut Label, ui: &mut egui::Ui) {
    Button::new(props.0).show(ui);
}

/// craft-libs #10019: a program that reads the screen through Windows accessibility could close the app.
/// A kept part of a scrolling panel named a container that no longer shows as its parent; it runs again there now.
#[test]
fn a_kept_part_of_a_panel_names_the_container_it_shows_in() {
    let above = Rc::new(Cell::new(false));
    let shown = Rc::clone(&above);
    let mut fixture = Fixture::new(move |ui| {
        in_region(ui, Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(160.0, 40.0)), |ui| {
            Stack::new().fill().scroll(Scroll::vertical()).id_salt("area").show(ui, |ui, _| {
                if shown.get() {
                    Stack::new().show(ui, |ui, _| allocate(ui, Vec2::new(1.0, 10.0)));
                } else {
                    allocate(ui, Vec2::new(1.0, 10.0));
                }
                Stack::new().show(ui, |ui, _| MemoView::new("part", Label("Zoom"), label).show(ui));
            });
        });
    });
    fixture.room(Vec2::new(400.0, 200.0)).settle();
    // Runs a kept part again wherever it would be replayed, and fails the frame where the two differ.
    audit_replays(fixture.ctx(), true);
    let runs = |fixture: &Fixture| last_pass_memo_runs(fixture.ctx()).into_iter().map(|(_, _, run)| run).collect::<Vec<_>>();
    for on in [true, false] {
        above.set(on);
        fixture.frame(vec![]);
        assert_eq!(runs(&fixture), [MemoRun::Ran], "it runs in its new container");
        fixture.frame(vec![]);
        assert_eq!(runs(&fixture), [MemoRun::Replayed], "and is kept from the next frame on");
    }
}
