//! NTMapp: `filter.smoothSkin` as a command.

use photocraft_geom::Rect;
use serde_json::json;

use crate::Session;

const AREA: Rect = Rect { x0: 0, y0: 0, x1: 96, y1: 64 };

/// A layer whose left half is blotchy skin and whose right half is blotchy blue.
fn session() -> Session {
    let mut s = crate::session();
    s.execute("file.new", json!({"width": 96, "height": 64})).unwrap();
    s.execute("layer.new.layer", json!({})).unwrap();
    s.edit("blotches", |doc, active| {
        let surf = doc.layer_mut(active.unwrap()).unwrap().surface_mut().unwrap();
        for y in 0..64 {
            for x in 0..96 {
                // One value per 4 × 4 block.
                let blotch = ((x / 4 * 7 + y / 4 * 13) % 11) as f32 / 10.0 * 0.06 - 0.03;
                let base = if x < 48 { [0.82, 0.60, 0.50] } else { [0.20, 0.35, 0.75] };
                surf.write_pixel(x, y, &[base[0] + blotch, base[1] + blotch, base[2] + blotch, 1.0]);
            }
        }
        Ok(())
    })
    .unwrap();
    s
}

fn pixels(s: &Session) -> Vec<f32> {
    let d = s.active().unwrap();
    d.doc.layer(d.active_layer.unwrap()).unwrap().surface().unwrap().read_region(AREA)
}

/// How much the red channel changed over the columns `x0..x1`, away from the border between the halves.
fn change(before: &[f32], after: &[f32], x0: usize, x1: usize) -> f32 {
    let mut sum = 0.0;
    for y in 0..64 {
        for x in x0..x1 {
            let i = (y * 96 + x) * 4;
            sum += (after[i] - before[i]).abs();
        }
    }
    sum
}

#[test]
fn the_defaults_even_out_skin_in_one_undoable_step_and_leave_other_colours() {
    let mut s = session();
    let before = pixels(&s);
    let depth = s.active().unwrap().history.past_len();
    s.execute("filter.smoothSkin", json!({})).unwrap();
    let after = pixels(&s);
    assert!(change(&before, &after, 8, 32) > 0.0, "the skin half changed");
    assert_eq!(change(&before, &after, 72, 96), 0.0, "the blue half did not");
    assert_eq!(s.active().unwrap().history.past_len(), depth + 1);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(pixels(&s), before);
}

#[test]
fn skin_only_off_reaches_the_other_colours_and_a_value_out_of_range_is_refused() {
    let mut s = session();
    let before = pixels(&s);
    s.execute("filter.smoothSkin", json!({"skinOnly": false})).unwrap();
    assert!(change(&before, &pixels(&s), 72, 96) > 0.0, "the blue half changed");
    let depth = s.active().unwrap().history.past_len();
    assert!(s.execute("filter.smoothSkin", json!({"amount": 150})).is_err());
    assert_eq!(s.active().unwrap().history.past_len(), depth, "a refused call is no history step");
}
