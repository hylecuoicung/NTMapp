//! NTMapp: smart filters PSD has no form for stay live in a saved PSD.

use super::*;

/// Skin smoothed over a selection, then a develop with a local adjustment: a reopened PSD shows and has them as the
/// saved document does, and renders the next edit of either as that does.
#[test]
fn smooth_skin_and_local_adjustments_stay_live_in_a_psd() {
    let mut s = session(8);
    paint(&mut s);
    convert(&mut s);
    s.execute("select.rect", json!({"x": 0, "y": 0, "width": 30, "height": 30})).unwrap();
    s.execute("filter.smoothSkin", json!({"amount": 90, "skinOnly": false})).unwrap();
    s.execute("select.deselect", json!({})).unwrap();
    let mask = json!({"shape": "linear", "start": [0.5, 0.1], "end": [0.5, 0.6], "exposure": -1.0});
    s.execute("filter.cameraRaw", json!({"exposure": 0.4, "masks": [mask]})).unwrap();

    let saved = photocraft_io::export(&s.active().unwrap().doc, "psd", &Default::default()).unwrap();
    let mut reopened = crate::session();
    reopened.add_document(photocraft_io::import("x.psd", &saved.bytes).unwrap().document, None);
    let smart_layer = |(_, _, l): (_, _, &Layer)| matches!(l.content, LayerContent::Smart(_)).then_some(l.id);
    let id = reopened.active().unwrap().doc.walk().into_iter().find_map(smart_layer).unwrap();
    reopened.select_layer(id).unwrap();
    assert_eq!(active_smart(&reopened).smart_filters, active_smart(&s).smart_filters);
    let tolerance = 2.0 / 255.0 + 1e-6;
    assert!(max_diff(&flat(&reopened), &flat(&s)) <= tolerance);

    for index in [1, 0] {
        let before = flat(&s);
        for s in [&mut s, &mut reopened] {
            s.execute("layer.smartFilter.setVisible", json!({"index": index, "visible": false})).unwrap();
        }
        assert!(max_diff(&flat(&s), &before) > tolerance, "filter {index} changes the picture");
        assert!(max_diff(&flat(&reopened), &flat(&s)) <= tolerance, "without filter {index}");
    }
}
