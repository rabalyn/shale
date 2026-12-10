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

// spec: MERM-025
#[test]
fn merm_025_the_picture_on_white_has_no_transparent_pixel_and_the_same_text_gives_the_same_bytes() {
    let _in_process = InProcess::on();
    let list = draw(FLOW).unwrap();
    let bytes = png_on_white(&list).unwrap();
    let image = decoded(&bytes);
    assert!(image.pixels().all(|p| p.0[3] == 255), "every pixel is opaque");
    assert_eq!(image.get_pixel(0, 0).0, [255, 255, 255, 255], "the ground is white");
    let fill = crate::mermaid::theme::Colors::light().node_fill.0;
    assert!(image.pixels().any(|p| p.0[..3] == fill[..3]), "the node fill {fill:?}");
    // drawn twice on this computer: the same bytes (on another one the fonts may differ, which is why the XWiki hash is of the source)
    assert_eq!(bytes, png_on_white(&draw(FLOW).unwrap()).unwrap());
}

// spec: MERM-025
#[test]
fn merm_025_the_hash_of_a_picture_is_of_the_renderer_version_and_the_source_not_of_the_bytes() {
    let h = source_hash(FLOW);
    assert_eq!(h, source_hash(FLOW));
    assert_eq!(h, crate::digest::sha256_hex(format!("mermaid-png v{RENDERER_VERSION}\n{FLOW}").as_bytes()));
    assert_ne!(h, source_hash(&FLOW.replace("Done", "Finished")), "another source");
    // a bumped version is another hash
    assert_ne!(h, crate::digest::sha256_hex(format!("mermaid-png v{}\n{FLOW}", RENDERER_VERSION + 1).as_bytes()));
}

// spec: MERM-013
#[test]
fn merm_013_a_picture_of_a_side_over_the_limit_is_refused_with_the_numbers() {
    let list = PaintList { width: 5000.0, height: 100.0, items: vec![] };
    let why = png(&list).unwrap_err();
    assert!(why.contains("10000") && why.contains("8192"), "{why}");
}

// spec: SEC-059
#[test]
fn sec_059_a_picture_reference_in_the_svg_reads_no_file() {
    let dir = test_dir::TestDir::new("mermaid-href");
    let file = dir.join("p.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255])).save_with_format(&file, image::ImageFormat::Png).unwrap();
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><image href=\"{}\" width=\"10\" height=\"10\"/></svg>", file.display());
    // the default options read the file, so the test sees the difference
    let read = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
    assert!(!read.root().children().is_empty(), "the default resolver reads a local file");
    let refused = usvg::Tree::from_str(&svg, &options()).unwrap();
    assert!(refused.root().children().is_empty(), "no file is read for a diagram");
}
