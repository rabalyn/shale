use super::pictures::{decode_picture, external_reference};
use super::test_pages::{page, points, screen, shapes_with, view1};
use super::{Look, PictureState};
use eframe::egui::{Pos2, Shape, TextureId};
use shale_source_protocol as proto;
use std::collections::HashSet;

fn picture_item(rotation: f64, rect: Option<[f64; 4]>) -> proto::DisplayItem {
    let mut it = proto::DisplayItem::new("pic", "l1", proto::ItemKind::Picture, [100.0, 100.0, 100.0, 20.0]);
    it.picture = Some(proto::Picture { file: "a.png".into(), bytes: 10, media: proto::PictureMedia::Png, rect });
    it.rotation = rotation;
    it
}

fn with_state(it: proto::DisplayItem, state: PictureState) -> Vec<Shape> {
    shapes_with(&page(vec![it]), &Look::dark(), &HashSet::new(), view1(), screen(), &move |_| state)
}

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"10\"><rect width=\"20\" height=\"10\" fill=\"red\"/></svg>";

fn png_bytes() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png).expect("a PNG");
    out.into_inner()
}

// spec: EXT-374
#[test]
fn ext_374_a_ready_picture_is_a_textured_quad_in_its_rect_and_turns_with_the_item() {
    let tex = TextureId::Managed(7);
    let shapes = with_state(picture_item(0.0, None), PictureState::Ready(tex));
    let Some(Shape::Mesh(m)) = shapes.last() else { panic!("a mesh last in {shapes:?}") };
    assert_eq!(m.texture_id, tex);
    assert_eq!(m.triangles().count(), 2);
    let pts: Vec<Pos2> = m.vertices.iter().map(|v| v.pos).collect();
    assert_eq!(pts, vec![Pos2::new(100.0, 100.0), Pos2::new(200.0, 100.0), Pos2::new(200.0, 120.0), Pos2::new(100.0, 120.0)]);
    let uvs: Vec<Pos2> = m.vertices.iter().map(|v| v.uv).collect();
    assert_eq!(uvs, vec![Pos2::new(0.0, 0.0), Pos2::new(1.0, 0.0), Pos2::new(1.0, 1.0), Pos2::new(0.0, 1.0)]);
    // a rect of its own, smaller than the bounds
    let small = with_state(picture_item(0.0, Some([110.0, 105.0, 10.0, 10.0])), PictureState::Ready(tex));
    assert_eq!(points(&small[small.len() - 1..])[0], Pos2::new(110.0, 105.0));
    // turned a quarter about the middle of the bounds (150, 110): the top left corner goes to the top right
    let turned = with_state(picture_item(90.0, None), PictureState::Ready(tex));
    let first = points(&turned[turned.len() - 1..])[0];
    assert!((first.x - 160.0).abs() < 0.01 && (first.y - 60.0).abs() < 0.01, "{first:?}");
}

// spec: EXT-374
#[test]
fn ext_374_the_opacity_of_the_item_tints_the_picture() {
    let mut it = picture_item(0.0, None);
    it.opacity = 0.5;
    let shapes = with_state(it, PictureState::Ready(TextureId::Managed(1)));
    let Some(Shape::Mesh(m)) = shapes.last() else { panic!("a mesh") };
    assert!(m.vertices.iter().all(|v| v.color == eframe::egui::Color32::WHITE.gamma_multiply(0.5)));
}

// spec: EXT-374
#[test]
fn ext_374_a_picture_that_is_not_ready_is_a_dashed_box_and_a_failed_one_has_a_cross() {
    let loading = with_state(picture_item(0.0, None), PictureState::Loading);
    let failed = with_state(picture_item(0.0, None), PictureState::Failed);
    assert!(!loading.iter().any(|s| matches!(s, Shape::Mesh(_))) && !failed.iter().any(|s| matches!(s, Shape::Mesh(_))));
    assert!(loading.len() > 2, "the dashes of the box: {}", loading.len());
    assert!(failed.len() > loading.len(), "and the two diagonals: {} against {}", failed.len(), loading.len());
}

// spec: EXT-374
#[test]
fn ext_374_a_picture_of_a_kind_the_file_is_not_is_refused_and_a_raster_one_reads() {
    let png = png_bytes();
    let img = decode_picture(&png, &proto::PictureMedia::Png).expect("a PNG reads");
    assert_eq!(img.size, [3, 2]);
    assert_eq!(img.pixels[0], eframe::egui::Color32::from_rgb(10, 20, 30));
    assert!(decode_picture(&png, &proto::PictureMedia::Jpeg).is_err(), "a PNG is no JPEG");
    assert!(decode_picture(&png, &proto::PictureMedia::Svg).is_err(), "a PNG is no SVG");
    assert!(decode_picture(SVG.as_bytes(), &proto::PictureMedia::Png).is_err(), "an SVG is no PNG");
    assert!(decode_picture(b"not a picture at all", &proto::PictureMedia::Gif).is_err());
    assert!(decode_picture(&png, &proto::PictureMedia::Other("tiff".into())).is_err());
    assert!(decode_picture(&[], &proto::PictureMedia::Png).is_err());
}

// spec: EXT-374
#[test]
fn ext_374_an_svg_is_drawn_at_a_bounded_size_with_its_ratio() {
    let img = decode_picture(SVG.as_bytes(), &proto::PictureMedia::Svg).expect("an SVG reads");
    assert_eq!(img.size, [1024, 512], "the longest side is 1024 pixels");
    let middle = img.pixels[256 * 1024 + 512];
    assert!(middle.r() > 200 && middle.g() < 50 && middle.a() == 255, "the red rectangle fills it: {middle:?}");
}

// spec: EXT-374, EXT-361
#[test]
fn ext_361_an_svg_that_refers_to_anything_outside_itself_is_refused() {
    let wrap = |inner: &str| format!("<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"10\" height=\"10\">{inner}</svg>");
    for inner in [
        "<image href=\"http://example.com/a.png\" width=\"5\" height=\"5\"/>",
        "<image xlink:href='file:///etc/passwd' width=\"5\" height=\"5\"/>",
        "<image HREF = \"../secret.png\"/>",
        "<rect width=\"5\" height=\"5\" fill=\"url(http://example.com/g.svg#a)\"/>",
        "<style>@import url(\"x.css\");</style>",
        "<style>rect { fill: url( 'other.svg#p' ) }</style>",
    ] {
        let err = decode_picture(wrap(inner).as_bytes(), &proto::PictureMedia::Svg).expect_err(inner);
        assert!(err.contains("refers"), "{inner}: {err}");
    }
    // what stays inside is read
    let inside = wrap("<defs><linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"red\"/><stop offset=\"1\" stop-color=\"blue\"/></linearGradient></defs><rect width=\"10\" height=\"10\" fill=\"url(#g)\"/><use href=\"#g\"/><image href=\"data:image/png;base64,AAAA\" width=\"1\" height=\"1\"/>");
    assert!(decode_picture(inside.as_bytes(), &proto::PictureMedia::Svg).is_ok());
    assert_eq!(external_reference("<a href=\"#x\"/>"), None);
    assert_eq!(external_reference("<a href=\"\"/>"), None);
    assert_eq!(external_reference("<a href=\"https://e.org/x\"/>").as_deref(), Some("https://e.org/x"));
}

// spec: EXT-374
#[test]
fn ext_374_an_svg_with_a_dtd_or_that_is_not_text_is_refused() {
    let dtd = "<?xml version=\"1.0\"?><!DOCTYPE svg [<!ENTITY a \"b\">]><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\"/>";
    assert!(decode_picture(dtd.as_bytes(), &proto::PictureMedia::Svg).is_err());
    assert!(decode_picture(&[0xff, 0xfe, 0x00], &proto::PictureMedia::Svg).is_err());
    assert!(decode_picture(b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"0\" height=\"0\"/>", &proto::PictureMedia::Svg).is_err());
}
