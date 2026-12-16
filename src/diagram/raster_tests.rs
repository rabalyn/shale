//! The picture of a page's SVG (EXT-393): the same text gives the same pixels, the size is bounded, and a text that is no safe SVG is refused.

use super::raster::{png, render, render_layers};
use super::test_pages::{filled_rect, page, rgb};
use super::{page_layers, Look, PageIndex, SvgOptions};
use eframe::egui::{Color32, ColorImage};
use shale_source_protocol as proto;
use std::sync::Arc;

const SQUARE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"10\" viewBox=\"0 0 20 10\"><rect width=\"20\" height=\"10\" fill=\"#ff0000\"/></svg>";

// spec: EXT-393
#[test]
fn ext_393_a_picture_is_drawn_at_the_scale_and_the_same_text_gives_the_same_pixels() {
    let a = render(SQUARE, 2.0).unwrap();
    assert_eq!((a.width(), a.height()), (40, 20));
    assert_eq!(a.get_pixel(5, 5).0, [255, 0, 0, 255]);
    assert_eq!(render(SQUARE, 2.0).unwrap().as_raw(), a.as_raw());
    assert_eq!(png(&a).unwrap(), png(&a).unwrap());
    assert_eq!(&png(&a).unwrap()[..4], b"\x89PNG");
}

// spec: EXT-393
#[test]
fn ext_393_a_huge_picture_is_drawn_smaller_and_an_unsafe_or_empty_one_is_refused() {
    let huge = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100000\" height=\"100000\" viewBox=\"0 0 1 1\"/>";
    let drawn = render(huge, 4.0).unwrap();
    assert!(u64::from(drawn.width()) * u64::from(drawn.height()) <= 16 * 1024 * 1024 && drawn.width() <= 8192 && drawn.height() <= 8192);
    assert!(render("<!DOCTYPE svg [<!ENTITY a \"b\">]><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\"/>", 1.0).is_err(), "a DTD");
    assert!(render("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"0\" height=\"0\"/>", 1.0).is_err(), "no size");
    assert!(render("not an svg", 1.0).is_err());
    assert_eq!(render(SQUARE, f32::NAN).unwrap().width(), 20, "a scale that is no number is 1");
}

fn red_png() -> Vec<u8> {
    crate::media::png_bytes(&ColorImage::new([4, 4], vec![Color32::RED; 16])).unwrap()
}

/// The page drawn at one pixel for each unit; the frame starts at -8, so the point (x, y) of the page is the pixel (x + 8, y + 8).
fn drawn(page: &proto::DisplayPage) -> image::RgbaImage {
    let index = PageIndex::new(page);
    let png = Arc::new(red_png());
    let pictures = move |_: &proto::Picture| Some(Arc::clone(&png));
    let layers = page_layers(page, &index, &SvgOptions { look: Look::paper(), pictures: &pictures, links: false, max_bytes: super::DEFAULT_MAX_BYTES }).unwrap();
    render_layers(&layers, 1.0, &|| false).unwrap()
}

fn picture_item(bounds: [f64; 4]) -> proto::DisplayItem {
    let mut item = proto::DisplayItem::new("pic", "l1", proto::ItemKind::Picture, bounds);
    item.picture = Some(proto::Picture { file: "pic.png".into(), bytes: 1, media: proto::PictureMedia::Png, rect: None });
    item
}

fn at(img: &image::RgbaImage, x: u32, y: u32) -> [u8; 4] {
    img.get_pixel(x + 8, y + 8).0
}

// spec: EXT-393
#[test]
fn ext_393_a_picture_of_pixels_is_drawn_between_the_items_around_it_and_an_item_above_it_covers_it() {
    let items = vec![filled_rect("below", [0.0, 0.0, 100.0, 100.0], rgb(0, 255, 0)), picture_item([10.0, 10.0, 40.0, 40.0]), filled_rect("above", [10.0, 10.0, 20.0, 20.0], rgb(0, 0, 255))];
    let img = drawn(&page(items));
    assert_eq!(at(&img, 60, 60), [0, 255, 0, 255], "the item below shows where the picture is not");
    assert_eq!(at(&img, 40, 40), [255, 0, 0, 255], "the picture is red where nothing covers it");
    assert_eq!(at(&img, 20, 20), [0, 0, 255, 255], "the item above covers it");
}

// spec: EXT-393
#[test]
fn ext_393_a_picture_of_pixels_keeps_the_opacity_the_rotation_and_the_stretch_of_its_item() {
    let mut half = picture_item([10.0, 10.0, 40.0, 40.0]);
    half.opacity = 0.5;
    let img = drawn(&page(vec![half]));
    let [r, g, b, a] = at(&img, 30, 30);
    assert!(r == 255 && (120..=135).contains(&g) && (120..=135).contains(&b) && a == 255, "half red over white: {r} {g} {b} {a}");
    let mut turned = picture_item([10.0, 10.0, 40.0, 20.0]);
    turned.rotation = 90.0;
    let img = drawn(&page(vec![turned]));
    assert_eq!(at(&img, 30, 5), [255, 0, 0, 255], "the rotated picture stands over x 20 to 40 and y 0 to 40, stretched to the rectangle");
    assert_eq!(at(&img, 12, 12), [255, 255, 255, 255], "where the picture was before it was turned there is nothing");
}

// spec: EXT-393
#[test]
fn ext_393_a_picture_that_many_items_name_is_decoded_once_and_a_cancel_between_the_parts_ends_the_drawing() {
    let items: Vec<proto::DisplayItem> = (0..50).map(|i| picture_item([f64::from(i), 0.0, 10.0, 10.0])).collect();
    let page = page(
        items
            .into_iter()
            .enumerate()
            .map(|(i, mut item)| {
                item.id = format!("p{i}");
                item
            })
            .collect(),
    );
    let index = PageIndex::new(&page);
    let png = Arc::new(red_png());
    let pictures = move |_: &proto::Picture| Some(Arc::clone(&png));
    let layers = page_layers(&page, &index, &SvgOptions { look: Look::paper(), pictures: &pictures, links: false, max_bytes: super::DEFAULT_MAX_BYTES }).unwrap();
    let before = super::raster::decodes();
    render_layers(&layers, 1.0, &|| false).unwrap();
    assert_eq!(super::raster::decodes() - before, 1, "fifty parts, one decode");
    let looks = std::cell::Cell::new(0);
    let before = super::raster::decodes();
    let stopped = render_layers(&layers, 1.0, &|| {
        looks.set(looks.get() + 1);
        looks.get() > 1
    });
    assert!(stopped.is_err(), "the export was stopped between two parts");
    assert_eq!(super::raster::decodes() - before, 0, "before the first picture");
}
