//! NTMapp: the test of the patch in this copy. The crate's own tests are not here.

use epaint::text::{FontFeatures, VariationCoords};

// From storytold/egui #127.
#[test]
fn a_tag_from_a_font_file_keeps_its_bytes() {
    let coords = VariationCoords::new([(*b" wgh", 400.0), (*b"wdth", 75.0)]);
    assert_eq!(coords.as_ref()[0].0.to_be_bytes(), *b" wgh");
    assert_eq!(coords.as_ref()[1].0.to_be_bytes(), *b"wdth");

    let mut pushed = VariationCoords::default();
    pushed.push(b"\0\0\0\0", 1.0);
    assert_eq!(pushed.as_ref()[0].0.to_be_bytes(), [0; 4]);

    let features = FontFeatures::new([(b" ab ", 1)]);
    assert_eq!(features.as_ref()[0].0.to_be_bytes(), *b" ab ");
}
