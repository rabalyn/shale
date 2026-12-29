//! The fault of #1763, on a file made by hand after the rules of Excalidraw 0.18.1's source for an elbow arrow (not written by
//! Excalidraw): `elbowed`, `fixedSegments` with the index of the piece's last point, and bindings with a `fixedPoint`.

use super::*;

// spec: DRAW-053
#[test]
fn draw_053_an_elbow_arrow_keeps_its_right_angles_when_its_shapes_are_moved() {
    let mut d = DrawingDoc::new(PathBuf::from("elbow.excalidraw"), include_str!("../testdata/shapes/elbow-handmade.excalidraw"));
    assert!(!d.update_bindings(), "looking moves nothing");
    for e in &mut d.scene.elements {
        match e.id.as_str() {
            "boxA" => (e.x, e.y) = (e.x - 20.0, e.y + 40.0),
            "boxB" => (e.x, e.y) = (e.x + 30.0, e.y + 100.0),
            // a little up, beside the box that the straight arrow comes from
            "boxD" => e.y -= 20.0,
            _ => {}
        }
    }
    assert!(d.update_bindings());
    for id in ["placed", "corner", "single"] {
        let e = d.scene.elements.iter().find(|e| e.id == id).unwrap();
        assert!(e.points.windows(2).all(|w| w[0][0] == w[1][0] || w[0][1] == w[1][1]), "{id} runs across and down: {:?}", e.points);
    }
    let e = d.scene.elements.iter().find(|e| e.id == "placed").unwrap();
    assert_eq!((e.x, e.y), (86.0, 70.0), "the start followed");
    let piece = &e.extra["fixedSegments"][0];
    assert_eq!([&piece["start"], &piece["end"]], [&json!(e.points[1]), &json!(e.points[2])], "the placed piece is where the arrow has it");
    assert_eq!(piece["later"], json!([1]));
}
