use super::*;
use crate::mermaid::export::{draw, InProcess};

const FLOW: &str = "flowchart LR\n    A[Write] --> B{Link it?}\n    B -->|yes| C[Done]\n";

fn decoded(bytes: &[u8]) -> image::RgbaImage {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png).unwrap().to_rgba8()
}

// spec: MERM-013
#[test]
fn merm_013_the_png_has_two_pixels_for_each_unit_of_the_diagram_and_is_drawn_not_empty() {
    let _in_process = InProcess::on();
    let list = draw(FLOW).unwrap();
    let image = decoded(&png(&list).unwrap());
    assert_eq!((image.width(), image.height()), size(&list));
    assert_eq!(size(&list), ((list.width * 2.0).ceil() as u32, (list.height * 2.0).ceil() as u32));
    assert!(image.pixels().any(|p| p.0[3] > 0), "something is drawn");
    // the light colour of the nodes is in it
    let fill = crate::mermaid::theme::Colors::light().node_fill.0;
    assert!(image.pixels().any(|p| p.0[..3] == fill[..3] && p.0[3] == 255), "the node fill {fill:?}");
}

// spec: MERM-013
#[test]
fn merm_013_a_picture_of_a_side_over_the_limit_is_refused_with_the_numbers() {
    let list = PaintList { width: 5000.0, height: 100.0, items: vec![] };
    let why = png(&list).unwrap_err();
    assert!(why.contains("10000") && why.contains("8192"), "{why}");
}
