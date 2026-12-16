//! The picture of a page's SVG (EXT-393): the same text gives the same pixels, the size is bounded, and a text that is no safe SVG is refused.

use super::raster::{png, render};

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
