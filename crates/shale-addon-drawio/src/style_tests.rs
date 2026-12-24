use crate::model::CellKind;
use crate::style::{data_uri, parse_colour, Colour, DataUri, FontStyle, Style, EDGE_DEFAULTS, VERTEX_DEFAULTS};
use std::collections::HashSet;

// spec: DIO-040
#[test]
fn dio_040_the_tokens_are_applied_in_order_and_the_later_key_wins() {
    let style = Style::parse("ellipse;whiteSpace=wrap;html=1;fillColor=#dae8fc;fillColor=#fff;");
    assert_eq!(style.names(), ["ellipse"]);
    assert!(style.has_name("ellipse") && !style.has_name("rhombus"));
    assert_eq!((style.get("shape"), style.get("whiteSpace"), style.get("html"), style.get("fillColor")), (Some("ellipse"), Some("wrap"), Some("1"), Some("#fff")));
    assert_eq!(Style::parse("shape=triangle;ellipse").get("shape"), Some("ellipse"), "a name after a key overrides it");
    assert_eq!(Style::parse("ellipse;shape=triangle").get("shape"), Some("triangle"), "a key after a name overrides it");
}

// spec: DIO-040
#[test]
fn dio_040_an_empty_value_is_not_a_missing_key_and_odd_tokens_are_ignored() {
    let style = Style::parse(" a = 1 ;;=x; b ;c=;d");
    assert_eq!((style.get("a"), style.get("c"), style.get("missing"), style.get("")), (Some(" 1 "), Some(""), None, None));
    assert_eq!(style.names(), ["b", "d"]);
    assert_eq!(style.iter().map(|(k, _)| k).collect::<Vec<_>>(), ["a", "c"]);
    assert_eq!(Style::parse("").iter().count(), 0);
    assert_eq!(Style::parse(";;;").names().len(), 0);
}

// spec: DIO-040
#[test]
fn dio_040_values_are_kept_as_written_and_the_named_styles_set_their_keys() {
    assert_eq!(Style::parse("x=a%3Bb%3D;y=1").get("x"), Some("a%3Bb%3D"));
    assert_eq!(Style::parse("group").get("pointerEvents"), Some("0"));
    assert_eq!(Style::parse("text").get("strokeColor"), Some("none"));
    let unknown = Style::parse("somethingElse;html=1");
    assert_eq!(unknown.names(), ["somethingElse"]);
    assert_eq!(unknown.iter().count(), 1);
}

// spec: DIO-041
#[test]
fn dio_041_a_data_uri_in_image_keeps_its_equals_signs_and_a_base64_marker_is_put_back() {
    let plain = Style::parse("shape=image;image=data:image/png,iVBORw0KGgo=;aspect=fixed");
    assert_eq!(plain.get("image"), Some("data:image/png,iVBORw0KGgo="));
    assert_eq!(plain.get("aspect"), Some("fixed"));
    let marked = Style::parse("image=data:image/png;base64,iVBORw0KGgo=;aspect=fixed");
    assert_eq!(marked.get("image"), Some("data:image/png;base64,iVBORw0KGgo="));
    assert_eq!(marked.get("aspect"), Some("fixed"));
    assert!(marked.names().is_empty());
    // `base64,` after something that is no data URI is a bare name
    assert_eq!(Style::parse("image=a.png;base64,xx").names(), ["base64,xx"]);
}

// spec: DIO-041
#[test]
fn dio_041_a_data_uri_is_read_with_its_type_and_its_encoding() {
    assert_eq!(data_uri("data:image/png,iVBORw0KGgo="), Some(DataUri { mime: "image/png", base64: true, payload: "iVBORw0KGgo=" }));
    assert_eq!(data_uri("data:image/svg+xml;base64,PHN2Zz4="), Some(DataUri { mime: "image/svg+xml", base64: true, payload: "PHN2Zz4=" }));
    assert_eq!(data_uri("data:image/svg+xml,%3Csvg%3E%3C/svg%3E"), Some(DataUri { mime: "image/svg+xml", base64: false, payload: "%3Csvg%3E%3C/svg%3E" }));
    assert_eq!(data_uri("data:image/svg+xml,<svg/>").map(|d| d.base64), Some(false));
    assert_eq!(data_uri("https://example.org/a.png"), None);
    assert_eq!(data_uri("data:image/png"), None);
    assert_eq!(data_uri(&format!("data:{},x", "m".repeat(101))), None);
}

// spec: DIO-042
#[test]
fn dio_042_the_defaults_fill_only_the_keys_a_style_leaves_out() {
    let vertex = Style::parse("rounded=1;fontSize=").with_defaults(CellKind::Vertex);
    assert_eq!((vertex.get("shape"), vertex.get("fillColor"), vertex.get("rounded"), vertex.get("fontSize")), (Some("rectangle"), Some("default"), Some("1"), Some("")));
    let edge = Style::parse("endArrow=none").with_defaults(CellKind::Edge);
    assert_eq!((edge.get("shape"), edge.get("endArrow"), edge.get("startArrow"), edge.get("fontSize")), (Some("connector"), Some("none"), Some("none"), Some("11")));
    assert_eq!(Style::parse("").with_defaults(CellKind::Plain), Style::parse("").with_defaults(CellKind::Vertex));
    assert_eq!(Style::parse("ellipse").with_defaults(CellKind::Vertex).get("shape"), Some("ellipse"), "a named style is not overridden by a default");
}

// spec: DIO-042
#[test]
fn dio_042_the_default_tables_name_every_key_once() {
    for table in [VERTEX_DEFAULTS, EDGE_DEFAULTS] {
        let keys: HashSet<&str> = table.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys.len(), table.len());
    }
}

// spec: DIO-043
#[test]
fn dio_043_a_number_is_held_in_its_range_and_a_bad_one_is_none() {
    let style = Style::parse("a=14;b=500;c=-5;d=abc;e=NaN;f=inf;g=;h= 7.5 ;i=1e400");
    let n = |k: &str| style.number(k, 1.0, 100.0);
    assert_eq!((n("a"), n("b"), n("c"), n("h")), (Some(14.0), Some(100.0), Some(1.0), Some(7.5)));
    assert_eq!((n("d"), n("e"), n("f"), n("g"), n("i"), n("missing")), (None, None, None, None, None, None));
    assert_eq!(style.number("a", 5.0, 1.0), Some(1.0), "a wrong range does not panic");
}

// spec: DIO-043
#[test]
fn dio_043_a_flag_is_one_or_zero_and_the_font_style_is_a_bit_mask() {
    let style = Style::parse("a=1;b=0;c=true;d=false;e=2;f=;fontStyle=5");
    assert_eq!((style.boolean("a"), style.boolean("b"), style.boolean("c"), style.boolean("d")), (Some(true), Some(false), Some(true), Some(false)));
    assert_eq!((style.boolean("e"), style.boolean("f"), style.boolean("missing")), (None, None, None));
    assert_eq!(style.font_style(), FontStyle { bold: true, italic: false, underline: true, strike: false });
    assert_eq!(Style::parse("fontStyle=15").font_style(), FontStyle { bold: true, italic: true, underline: true, strike: true });
    assert_eq!(Style::parse("fontStyle=x").font_style(), FontStyle::default());
    assert_eq!(Style::parse("").font_style(), FontStyle::default());
}

// spec: DIO-044
#[test]
fn dio_044_colours_are_hex_keywords_light_dark_and_a_few_names() {
    let rgb = |r, g, b| Some(Colour::Rgb(r, g, b));
    assert_eq!(parse_colour("#fff"), rgb(255, 255, 255));
    assert_eq!(parse_colour("#abc"), rgb(170, 187, 204));
    assert_eq!(parse_colour("#DAE8FC"), rgb(218, 232, 252));
    assert_eq!(parse_colour("none"), Some(Colour::None));
    assert_eq!(parse_colour("NONE"), Some(Colour::None));
    assert_eq!(parse_colour("transparent"), Some(Colour::None));
    assert_eq!(parse_colour("default"), Some(Colour::Default));
    assert_eq!(parse_colour("red"), rgb(255, 0, 0));
    assert_eq!(parse_colour(" Black "), rgb(0, 0, 0));
    assert_eq!(parse_colour("rgb(1, 2, 3)"), rgb(1, 2, 3));
}

// spec: DIO-044
#[test]
fn dio_044_light_dark_takes_the_light_colour_and_what_is_no_colour_is_none() {
    let rgb = |r, g, b| Some(Colour::Rgb(r, g, b));
    assert_eq!(parse_colour("light-dark(#ffffff,#000000)"), rgb(255, 255, 255));
    assert_eq!(parse_colour("light-dark(default, #000)"), Some(Colour::Default));
    assert_eq!(parse_colour("LIGHT-DARK( light-dark(#111,#222) , #333)"), rgb(17, 17, 17));
    assert_eq!(parse_colour("light-dark(rgb(1,2,3),#000)"), rgb(1, 2, 3));
    for bad in ["", "#12", "#ggg", "#12345", "#1234567", "#aabbccdd", "#\u{e9}12", "cornflowerblue", "light-dark(", "light-dark(#fff", "rgb(1,2,300)", "rgb(1,2)", "rgb(1,2,3,4)", "inherit"] {
        assert_eq!(parse_colour(bad), None, "{bad:?}");
    }
}

// spec: DIO-044
#[test]
fn dio_044_the_colour_of_a_key_is_read_from_the_style() {
    let style = Style::parse("fillColor=#dae8fc;strokeColor=none;fontColor=light-dark(#111111,#eeeeee);gradientColor=red;labelBackgroundColor=oops");
    assert_eq!(style.colour("fillColor"), Some(Colour::Rgb(218, 232, 252)));
    assert_eq!(style.colour("strokeColor"), Some(Colour::None));
    assert_eq!(style.colour("fontColor"), Some(Colour::Rgb(17, 17, 17)));
    assert_eq!(style.colour("gradientColor"), Some(Colour::Rgb(255, 0, 0)));
    assert_eq!((style.colour("labelBackgroundColor"), style.colour("missing")), (None, None));
}

// spec: DIO-040
#[test]
fn dio_040_a_style_keeps_a_limited_number_of_bare_names_and_always_the_ones_it_knows() {
    let many: String = (0..1000).map(|n| format!("n{n};n{n};")).collect();
    let style = Style::parse(&format!("{many}ellipse;ellipse;"));
    assert_eq!(style.names().len(), crate::style::MAX_UNKNOWN_NAMES + 1);
    assert!(style.has_name("ellipse") && style.get("shape") == Some("ellipse"));
}
