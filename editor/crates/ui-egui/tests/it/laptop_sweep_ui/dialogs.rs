//! Every dialog at every laptop size: it lies in the window, its answers can be clicked, and the rest of it shows or comes
//! into view with the wheel.

use egui::{Pos2, Rect, pos2};

use super::cases::{Case, default_button, way_out};
use super::look::{Scope, crossed_texts, is_control, is_row, is_text, look_through, place, written};
use super::pictures::{folder, note};
use super::{EXTREME, Laptop, SIZES, Size, guarded};

/// The faults of all `cases`. What only shows at the extreme size goes to a note beside the pictures.
pub fn sweep(cases: &[Case]) -> Vec<String> {
    cases.iter().flat_map(|case| guarded(case.name, || at_every_size(case))).collect()
}

fn at_every_size(case: &Case) -> Vec<String> {
    let mut d = case.launch(SIZES[0], false);
    let mut faults = Vec::new();
    for size in SIZES.into_iter().chain(folder().is_some().then_some(EXTREME)) {
        let found: Vec<String> = at(&mut d, case, size).into_iter().map(|fault| format!("{} at {size}: {fault}", case.name)).collect();
        if size == EXTREME {
            note("dialogs-at-911x460.txt", &found);
        } else {
            faults.extend(found);
        }
    }
    faults
}

/// The faults of `case` at one size; `d` is left without its dialog.
fn at(d: &mut Laptop, case: &Case, size: Size) -> Vec<String> {
    if let Err(why) = case.open(d, size) {
        *d = case.launch(size, false);
        return vec![why];
    }
    let mut faults = answers(d, case);
    let scope =
        Scope { root: &|look| case.find(look), wanted: &|look, node| look.kind(node).is_some_and(|kind| is_control(kind) || is_row(kind) || is_text(kind)) };
    faults.extend(look_through(d, &scope).map_or_else(|why| vec![why], |reach| reach.faults));
    if !case.leave(d) {
        faults.push("a click on its Cancel or Close leaves it open".to_owned());
        *d = case.launch(size, false);
    }
    faults
}

/// Whether the dialog and its answers lie in the window with nothing over them, and no text over another.
fn answers(d: &mut Laptop, case: &Case) -> Vec<String> {
    let look = d.look();
    let Some(dialog) = case.find(&look) else { return vec!["it closed by itself".to_owned()] };
    let frame = look.full(dialog);
    let mut faults = Vec::new();
    if !look.window.expand(1.0).contains_rect(frame) {
        faults.push(format!("it lies outside the window, at {}", place(frame)));
    }
    let on_top = |at: Pos2| d.harness.ctx.layer_id_at(at);
    // the layer most of the dialog lies on is its own; a message over a corner of it is on another
    let points: Vec<_> = spread(frame).into_iter().filter_map(on_top).collect();
    let layer = points.iter().max_by_key(|layer| points.iter().filter(|other| other == layer).count()).copied();
    let mut answers: Vec<_> = [default_button(&look, dialog), way_out(&look, dialog)].into_iter().flatten().collect();
    answers.dedup();
    for button in answers {
        if !look.whole(button, frame) {
            faults.push(format!("{} is cut: only {} shows", look.describe(button), place(look.part(button, frame))));
        } else if on_top(look.full(button).center()) != layer {
            faults.push(format!("something lies over {}", look.describe(button)));
        }
    }
    faults.extend(crossed_texts(&written(&d.harness, frame)));
    faults
}

/// Points all over `rect`.
fn spread(rect: Rect) -> Vec<Pos2> {
    let part = |n: u8| (f32::from(n) + 0.5) / 7.0;
    (0..7).flat_map(|row| (0..7).map(move |column| pos2(rect.min.x + rect.width() * part(column), rect.min.y + rect.height() * part(row)))).collect()
}
