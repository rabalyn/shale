use super::{display_page, display_page_with, Options};
use crate::error::Error;
use crate::limits::Limits;
use crate::model::Diagram;
use crate::scene::shapes;
use crate::testkit::{diagram, edge, item, model, mxfile, png_base64, render, shape, shape_in, small, FLOWCHART};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{Color, ItemKind, Paint, PictureMedia};

const CLASSES: &str = include_str!("../../tests/fixtures/uml-class.drawio");
const SEQUENCE: &str = include_str!("../../tests/fixtures/uml-sequence.drawio");
const ER: &str = include_str!("../../tests/fixtures/er.drawio");
const LANES: &str = include_str!("../../tests/fixtures/swimlanes.drawio");
const TWO_PAGES: &str = crate::testkit::TWO_PAGES;

fn commands(r: &crate::scene::Rendered) -> usize {
    r.page.items.iter().flat_map(|i| i.paths.iter()).map(|p| p.cmds.len()).sum()
}

// spec: DIO-086, DIO-074
#[test]
fn dio_086_every_page_of_every_fixture_passes_validate() {
    for (name, text) in [("flowchart", FLOWCHART), ("classes", CLASSES), ("sequence", SEQUENCE), ("er", ER), ("lanes", LANES), ("two pages", TWO_PAGES)] {
        let d = Diagram::read(text.as_bytes(), &Limits::STANDARD).unwrap_or_else(|e| panic!("{name}: {e}"));
        for index in 0..d.pages.len() {
            let r = display_page(&d, index, &Limits::STANDARD).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(r.page.validate().is_ok(), "{name}");
            assert_eq!(r.page.id, d.pages[index].item_id);
            assert!(!r.page.layers.is_empty(), "{name}");
            assert_eq!(r, display_page(&d, index, &Limits::STANDARD).unwrap(), "{name}: the same input gives the same output");
        }
    }
}

// spec: DIO-060
#[test]
fn dio_060_the_flowchart_has_shapes_edges_a_swimlane_with_children_and_a_wrapper_with_a_link() {
    let d = Diagram::read(FLOWCHART.as_bytes(), &Limits::STANDARD).unwrap();
    let r = display_page(&d, 0, &Limits::STANDARD).unwrap();
    let start = item(&r, "start");
    assert_eq!(start.parent.as_deref(), Some("lane"));
    assert_eq!(start.bounds, [60.0, 90.0, 80.0, 50.0], "from the top left of the swimlane");
    assert_eq!(item(&r, "lane").kind, ItemKind::Container);
    assert_eq!(item(&r, "e1").kind, ItemKind::Edge);
    assert!(item(&r, "check").texts[0].runs.iter().any(|run| run.bold));
    let wait = item(&r, "wait");
    assert_eq!(wait.link.as_deref(), Some("https://example.org/acme"));
    assert_eq!(wait.tooltip.as_deref(), Some("Supplier lead time"));
    assert_eq!(wait.texts[0].runs[0].text, "Wait for ACME");
    assert_eq!(r.page.size, [850.0, 1100.0]);
    assert_eq!(r.page.background, Some(Paint::Solid(Color::rgb(255, 255, 255))));
}

// spec: DIO-062
#[test]
fn dio_062_a_hidden_layer_stays_a_layer_and_a_collapsed_container_hides_its_children() {
    let d = Diagram::read(LANES.as_bytes(), &Limits::STANDARD).unwrap();
    let r = display_page(&d, 0, &Limits::STANDARD).unwrap();
    assert_eq!(r.page.layers.len(), 2);
    assert_eq!((r.page.layers[0].name.as_str(), r.page.layers[0].visible, r.page.layers[0].locked), ("Main", true, false));
    assert_eq!((r.page.layers[1].name.as_str(), r.page.layers[1].visible, r.page.layers[1].locked), ("Notes", false, true));
    assert_eq!(item(&r, "hidden-note").layer, "2");
    assert!(r.page.items.iter().all(|i| i.id != "inside"));
    assert_eq!(item(&r, "collapsed").bounds, [600.0, 160.0, 120.0, 23.0]);
    // a vertical title on the left, turned
    assert_eq!(item(&r, "lane-a").texts[0].rotation, -90.0);
    assert_eq!(item(&r, "ok").bounds, [40.0 + 30.0 + 290.0, 40.0 + 0.0 + 40.0, 70.0, 60.0]);
}

// spec: DIO-063, DIO-073
#[test]
fn dio_063_what_cannot_be_drawn_is_a_placeholder_with_its_label_and_a_note() {
    let d = Diagram::read(LANES.as_bytes(), &Limits::STANDARD).unwrap();
    let r = display_page(&d, 0, &Limits::STANDARD).unwrap();
    let bpmn = item(&r, "bpmn");
    assert_eq!(bpmn.kind, ItemKind::Placeholder);
    assert!(bpmn.paths.is_empty() && bpmn.picture.is_none());
    assert_eq!(bpmn.texts[0].runs[0].text, "Customs");
    assert_eq!(item(&r, "logo").kind, ItemKind::Placeholder, "a picture at a web address is never loaded");
    assert!(r.pictures.is_empty());
    assert_eq!(r.notes[0], "2 shapes of 2 kinds are shown as boxes: image, mxgraph.bpmn.task.");
    assert!(r.notes[1].starts_with("1 picture at a web address or file is not loaded"), "{:?}", r.notes);
}

// spec: DIO-063, DIO-073
#[test]
fn dio_063_the_note_counts_shapes_and_kinds_and_is_bounded() {
    let mut cells = String::new();
    for (name, count) in [("a", 5), ("b", 4), ("c", 3)] {
        for n in 0..count {
            cells.push_str(&shape(&format!("{name}{n}"), &format!("shape=mxgraph.x.{name};"), 0.0, 0.0, 10.0, 10.0));
        }
    }
    assert_eq!(render(&cells).notes, ["12 shapes of 3 kinds are shown as boxes: mxgraph.x.a, mxgraph.x.b, mxgraph.x.c."]);
    assert_eq!(render(&shape("one", "shape=stencil(AAAA);", 0.0, 0.0, 10.0, 10.0)).notes, ["1 shape of 1 kind is shown as a box: stencil."]);
    let many: String = (0..30).map(|n| shape(&format!("s{n}"), &format!("shape=mxgraph.k{n:02};"), 0.0, 0.0, 10.0, 10.0)).collect();
    let note = &render(&many).notes[0];
    assert!(note.starts_with("30 shapes of 30 kinds are shown as boxes: mxgraph.k00, ") && note.ends_with(", and 22 more."), "{note}");
}

fn image_cell(id: &str, style: &str) -> String {
    shape(id, style, 10.0, 10.0, 40.0, 40.0)
}

// spec: DIO-078, DIO-063
#[test]
fn dio_078_a_remote_picture_is_never_a_picture() {
    for address in ["http://example.org/a.png", "https://example.org/a.png", "file:///etc/passwd", "img/a.png", "//host/a.png", "javascript:alert(1)", "ftp://x/y"] {
        let r = render(&image_cell("p", &format!("shape=image;image={address};")));
        let p = item(&r, "p");
        assert_eq!(p.kind, ItemKind::Placeholder, "{address}");
        assert!(p.picture.is_none() && r.pictures.is_empty(), "{address}");
        assert_eq!(r.notes.len(), 2, "{:?}", r.notes);
    }
    let label = render(&image_cell("l", "shape=label;image=https://example.org/a.png;"));
    assert_eq!(item(&label, "l").kind, ItemKind::Shape);
    assert!(item(&label, "l").picture.is_none() && label.pictures.is_empty());
}

// spec: DIO-078, DIO-063
#[test]
fn dio_078_a_data_picture_becomes_a_blob_with_a_safe_name_and_equal_pictures_share_it() {
    let png = png_base64(100, 50);
    let cells = format!(
        "{}{}{}",
        image_cell("a", &format!("shape=image;image=data:image/png,{png};")),
        image_cell("b", &format!("shape=image;image=data:image/png,{png};")),
        image_cell("c", &format!("shape=image;image=data:image/png,{};", png_base64(8, 8)))
    );
    let r = render(&cells);
    assert_eq!(r.pictures.len(), 2);
    assert_eq!(r.pictures[0].name, "picture-1.png");
    assert_eq!(r.pictures[1].name, "picture-2.png");
    assert_eq!(r.pictures[0].media, PictureMedia::Png);
    let (a, b, c) = (item(&r, "a"), item(&r, "b"), item(&r, "c"));
    assert_eq!(a.kind, ItemKind::Picture);
    assert_eq!(a.picture.as_ref().unwrap().file, b.picture.as_ref().unwrap().file);
    assert_ne!(a.picture.as_ref().unwrap().file, c.picture.as_ref().unwrap().file);
    assert_eq!(a.picture.as_ref().unwrap().bytes, r.pictures[0].bytes.len() as u64);
    // 100 by 50 pixels in 40 by 40: the aspect is kept and the picture sits in the middle
    assert_eq!(a.picture.as_ref().unwrap().rect, Some([10.0, 20.0, 40.0, 20.0]));
    let stretched = render(&image_cell("s", &format!("shape=image;imageAspect=0;image=data:image/png,{png};")));
    assert_eq!(item(&stretched, "s").picture.as_ref().unwrap().rect, Some([10.0, 10.0, 40.0, 40.0]));
    assert!(r.notes.is_empty());
}

// spec: DIO-078, DIO-063
#[test]
fn dio_078_a_percent_encoded_svg_and_the_other_kinds_are_read_and_a_wrong_kind_is_refused() {
    let svg = "%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%3E%3C%2Fsvg%3E";
    let r = render(&image_cell("v", &format!("shape=image;image=data:image/svg+xml,{svg};")));
    assert_eq!(item(&r, "v").kind, ItemKind::Picture);
    assert_eq!(r.pictures[0].media, PictureMedia::Svg);
    assert!(r.pictures[0].bytes.starts_with(b"<svg"));
    assert_eq!(r.pictures[0].name, "picture-1.svg");
    let b64 = |bytes: &[u8]| STANDARD.encode(bytes);
    for (mime, bytes, media, name) in [
        ("image/jpeg", vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F'], PictureMedia::Jpeg, "picture-1.jpg"),
        ("image/gif", b"GIF89a\x04\x00\x03\x00".to_vec(), PictureMedia::Gif, "picture-1.gif"),
        ("image/webp", b"RIFF\x00\x00\x00\x00WEBPVP8 ".to_vec(), PictureMedia::Webp, "picture-1.webp"),
    ] {
        let r = render(&image_cell("p", &format!("shape=image;image=data:{mime},{};", b64(&bytes))));
        assert_eq!((r.pictures[0].media.clone(), r.pictures[0].name.as_str()), (media, name));
    }
    for bad in [format!("data:image/png,{}", b64(b"not a png at all")), format!("data:text/html,{}", b64(b"<html>")), "data:image/png,!!!notbase64!!!".to_string(), "data:image/png,".to_string()] {
        let r = render(&image_cell("x", &format!("shape=image;image={bad};")));
        assert_eq!(item(&r, "x").kind, ItemKind::Placeholder, "{bad}");
        assert!(r.pictures.is_empty());
        assert!(r.notes.iter().any(|n| n.contains("could not be read")), "{:?}", r.notes);
    }
}

// spec: DIO-078, DIO-063
#[test]
fn dio_078_the_pictures_of_a_page_have_a_budget_and_a_payload_over_it_is_not_decoded() {
    let png = png_base64(10, 10);
    let two = format!("{}{}", image_cell("a", &format!("shape=image;image=data:image/png,{png};")), image_cell("b", &format!("shape=image;image=data:image/png,{};", png_base64(11, 11))));
    let d = diagram(&two);
    let r = display_page_with(&d, 0, &small(), &Options { picture_budget: 40, ..Options::default() }).unwrap();
    assert_eq!(r.pictures.len(), 1, "the second picture would take the page over its budget");
    assert_eq!(item(&r, "a").kind, ItemKind::Picture);
    assert_eq!(item(&r, "b").kind, ItemKind::Placeholder);
    let big = "A".repeat(4000);
    let huge = diagram(&image_cell("h", &format!("shape=image;image=data:image/png,{big};")));
    let r = display_page_with(&huge, 0, &small(), &Options { picture_budget: 100, ..Options::default() }).unwrap();
    assert!(r.pictures.is_empty());
    let percent = diagram(&image_cell("h", &format!("shape=image;image=data:image/svg+xml,%3Csvg{};", "%41".repeat(500))));
    assert!(display_page_with(&percent, 0, &small(), &Options { picture_budget: 100, ..Options::default() }).unwrap().pictures.is_empty());
}

// spec: DIO-078, DIO-063
#[test]
fn dio_078_a_label_shape_can_hold_a_small_picture() {
    let png = png_base64(20, 20);
    let r = render(&shape("l", &format!("shape=label;image=data:image/png,{png};imageWidth=20;imageHeight=20;"), 0.0, 0.0, 100.0, 40.0));
    let l = item(&r, "l");
    assert_eq!(l.kind, ItemKind::Shape);
    assert_eq!(l.picture.as_ref().unwrap().rect, Some([2.0, 10.0, 20.0, 20.0]));
    assert_eq!(l.paths.len(), 1);
    // the text gives up the width of the icon: 2 spacing + 24 for the icon and its gap
    assert_eq!(l.texts[0].rect[0], 2.0 + 24.0);
    let right = render(&shape("r", &format!("shape=label;imageAlign=right;image=data:image/png,{png};imageWidth=20;imageHeight=20;"), 0.0, 0.0, 100.0, 40.0));
    assert_eq!(item(&right, "r").picture.as_ref().unwrap().rect, Some([78.0, 10.0, 20.0, 20.0]));
}

fn wrapped(id: &str, parent: &str, label: &str, extra: &str, geometry: &str) -> String {
    format!("<object label=\"{label}\" placeholders=\"1\" {extra} id=\"{id}\"><mxCell style=\"\" vertex=\"1\" parent=\"{parent}\"><mxGeometry {geometry} as=\"geometry\"/></mxCell></object>")
}

// spec: DIO-077
#[test]
fn dio_077_placeholders_are_looked_up_on_the_cell_then_its_parents_then_the_page() {
    let cells = format!(
        "{}{}{}",
        wrapped("grand", "1", "G", "supplier=\"ACME\" plant=\"north\"", "x=\"0\" y=\"0\" width=\"200\" height=\"200\""),
        wrapped("mid", "grand", "M", "plant=\"south\"", "x=\"0\" y=\"0\" width=\"100\" height=\"100\""),
        wrapped("leaf", "mid", "%supplier%|%plant%|%page%|%pagenumber%|%pagecount%|%date%|%nosuch%|%id%|%own%", "own=\"mine\"", "x=\"0\" y=\"0\" width=\"50\" height=\"50\""),
    );
    let text = &render(&cells).page.items.iter().find(|i| i.id == "leaf").unwrap().texts[0].runs[0].text.clone();
    assert_eq!(text, "ACME|south|P|1|1|%date%|%nosuch%|leaf|mine");
    let two = Diagram::read(
        mxfile(&[("First", model(&wrapped("c", "1", "%page% %pagenumber%/%pagecount%", "", "width=\"9\" height=\"9\""))), ("Second", model(&wrapped("c", "1", "%page% %pagenumber%/%pagecount%", "", "width=\"9\" height=\"9\"")))]).as_bytes(),
        &small(),
    )
    .unwrap();
    assert_eq!(display_page(&two, 1, &small()).unwrap().page.items[0].texts[0].runs[0].text, "Second 2/2");
}

// spec: DIO-077
#[test]
fn dio_077_the_text_box_is_the_bounds_less_the_spacing_and_follows_the_alignment() {
    let r = render(&shape("a", "whiteSpace=wrap;html=1;align=left;verticalAlign=top;spacingLeft=5;spacingTop=3;labelBackgroundColor=#ffffff;fontSize=14;fontColor=#ff0000;", 0.0, 0.0, 100.0, 40.0));
    let t = &item(&r, "a").texts[0];
    assert_eq!(t.rect, [7.0, 5.0, 91.0, 33.0]);
    assert_eq!(t.align, shale_source_protocol::TextAlign::Start);
    assert_eq!(t.valign, shale_source_protocol::VerticalAlign::Top);
    assert!(t.wrap);
    assert_eq!(t.background, Some(Paint::Solid(Color::rgb(255, 255, 255))));
    assert_eq!(t.runs[0].size, 14.0);
    assert_eq!(t.runs[0].paint, Some(Paint::Solid(Color::rgb(255, 0, 0))));
    let plain = render(&shape("p", "", 0.0, 0.0, 100.0, 40.0));
    let t = &item(&plain, "p").texts[0];
    assert_eq!((t.rect, t.rotation, t.wrap, t.background.is_none()), ([2.0, 2.0, 96.0, 36.0], 0.0, false, true));
    assert_eq!((t.runs[0].size, t.runs[0].paint.clone()), (12.0, None), "12, and the colour of the theme");
}

// spec: DIO-077
#[test]
fn dio_077_a_label_can_sit_outside_of_the_shape_and_be_turned() {
    let below = render(&shape("b", "verticalLabelPosition=bottom;verticalAlign=top;", 10.0, 10.0, 40.0, 40.0));
    assert_eq!(item(&below, "b").texts[0].rect, [12.0, 52.0, 36.0, 36.0]);
    let above = render(&shape("t", "verticalLabelPosition=top;verticalAlign=bottom;", 10.0, 100.0, 40.0, 40.0));
    assert_eq!(item(&above, "t").texts[0].rect, [12.0, 62.0, 36.0, 36.0]);
    let right = render(&shape("r", "labelPosition=right;align=left;", 10.0, 10.0, 40.0, 40.0));
    assert_eq!(item(&right, "r").texts[0].rect, [52.0, 12.0, 36.0, 36.0]);
    let left = render(&shape("l", "labelPosition=left;align=right;", 100.0, 10.0, 40.0, 40.0));
    assert_eq!(item(&left, "l").texts[0].rect, [62.0, 12.0, 36.0, 36.0]);
    let turned = render(&shape("v", "horizontal=0;", 10.0, 10.0, 40.0, 100.0));
    let t = &item(&turned, "v").texts[0];
    assert_eq!((t.rotation, t.rect), (-90.0, [-18.0, 42.0, 96.0, 36.0]));
    let none = render(&shape_in("e", "1", "", 0.0, 0.0, 9.0, 9.0).replace("value=\"e\"", "value=\"\""));
    assert!(item(&none, "e").texts.is_empty());
    let point = render(&shape("z", "", 5.0, 5.0, 0.0, 0.0));
    assert_eq!(item(&point, "z").texts[0].rect, [5.0, 5.0, 0.0, 0.0], "a shape with no size has its text at its point");
}

// spec: DIO-088
#[test]
fn dio_088_link_and_tooltip_go_on_the_item_as_text_within_the_limits() {
    let long = "x".repeat(3000);
    let cells = wrapped("a", "1", "A", "link=\"note:Plan\" tooltip=\"Line one&#xa;Line two\"", "width=\"9\" height=\"9\"") + &wrapped("b", "1", "B", &format!("link=\"{long}\" tooltip=\"{long}\""), "width=\"9\" height=\"9\"");
    let r = render(&cells);
    assert_eq!(item(&r, "a").link.as_deref(), Some("note:Plan"));
    assert_eq!(item(&r, "a").tooltip.as_deref(), Some("Line one\nLine two"));
    assert_eq!(item(&r, "b").link.as_ref().unwrap().chars().count(), 2048);
    assert_eq!(item(&r, "b").tooltip.as_ref().unwrap().chars().count(), 1000);
}

// spec: DIO-089
#[test]
fn dio_089_the_index_gives_the_texts_and_links_of_each_page() {
    let d = Diagram::read(FLOWCHART.as_bytes(), &Limits::STANDARD).unwrap();
    let pages = crate::index(&d, &Limits::STANDARD);
    assert_eq!(pages.len(), 1);
    assert_eq!((pages[0].id.as_str(), pages[0].name.as_str()), ("page-flow", "Order flow"));
    for wanted in ["Shop", "Start", "Stock available?", "Wait for ACME"] {
        assert!(pages[0].texts.iter().any(|t| t == wanted), "{wanted}: {:?}", pages[0].texts);
    }
    assert_eq!(pages[0].links, ["https://example.org/acme"]);
    let many: String = (0..30).map(|n| shape(&format!("s{n}"), "", 0.0, 0.0, 1.0, 1.0)).collect();
    let d = diagram(&many);
    assert_eq!(crate::index(&d, &small())[0].texts.len(), 30);
}

// spec: DIO-087
#[test]
fn dio_087_a_page_over_a_limit_is_an_error_with_a_plain_sentence_and_nothing_of_the_file() {
    let five: String = (0..5).map(|n| shape(&format!("secret{n}"), "shape=cylinder;", 0.0, 0.0, 10.0, 10.0)).collect();
    let d = diagram(&five);
    let items = display_page_with(&d, 0, &small(), &Options { max_items: 3, ..Options::default() });
    assert_eq!(items, Err(Error::Display("This page is too large to show: it has more than 3 shapes and connectors.".to_string())));
    let commands = display_page_with(&d, 0, &small(), &Options { max_commands: 20, ..Options::default() }).unwrap_err().to_string();
    assert_eq!(commands, "This page is too large to show: it has more than 20 drawing commands.");
    let far = display_page(&diagram(&shape("far", "", 2.0e7, 0.0, 10.0, 10.0)), 0, &small()).unwrap_err().to_string();
    assert!(far.contains("farther than 10,000,000 units") && !far.contains("far\""), "{far}");
    let layers: String = (0..300).map(|n| format!("<mxCell id=\"L{n}\" parent=\"0\"/>")).collect();
    let too_many = display_page(&diagram(&layers), 0, &small()).unwrap_err().to_string();
    assert!(too_many.contains("more than 256 layers"), "{too_many}");
    assert!(display_page(&d, 7, &small()).is_err());
    assert!(!commands.contains("secret"));
}

// spec: DIO-093, DIO-087
#[test]
fn dio_093_the_texts_and_the_size_of_a_page_are_counted_while_it_is_built() {
    let five: String = (0..5).map(|n| shape(&format!("abcd{n}"), "", 0.0, 0.0, 10.0, 10.0)).collect();
    let d = diagram(&five);
    let cut = display_page_with(&d, 0, &small(), &Options { max_text_chars: 12, ..Options::default() }).unwrap();
    let texts: Vec<String> = cut.page.items.iter().flat_map(|i| i.texts.iter()).flat_map(|t| t.runs.iter()).map(|r| r.text.clone()).collect();
    assert_eq!(texts, ["abcd0", "abcd1", "ab", "", ""]);
    // a shape whose text was cut cannot have its text changed: saving would keep the cut one
    assert_eq!(cut.page.items.iter().map(|i| i.fixed.text).collect::<Vec<_>>(), [false, false, true, true, true]);
    assert!(cut.notes.iter().any(|n| n.starts_with("3 texts are cut or left out")), "{:?}", cut.notes);
    let big = display_page_with(&d, 0, &small(), &Options { max_bytes: 700, ..Options::default() }).unwrap_err().to_string();
    assert_eq!(big, "This page is too large to show: it has more drawing than can be sent.");
}

// spec: DIO-092, DIO-093
#[test]
fn dio_093_the_index_stops_collecting_when_no_answer_could_hold_more_and_when_it_is_cancelled() {
    let many: String = (0..30).map(|n| shape(&format!("s{n:02}"), "", 0.0, 0.0, 1.0, 1.0)).collect();
    let d = diagram(&many);
    let asked = std::cell::Cell::new(0);
    let never = || false;
    assert_eq!(crate::links::index_within(&d, &small(), 20, &never)[0].texts, ["s00", "s01", "s02", "s03", "s04"]);
    let third = || {
        asked.set(asked.get() + 1);
        asked.get() > 3
    };
    assert_eq!(crate::links::index_within(&d, &small(), 1 << 20, &third)[0].texts.len(), 2);
}

// spec: DIO-077, DIO-055
#[test]
fn dio_077_the_lookups_of_a_page_are_counted_for_the_cells_own_attributes_as_well() {
    let label = "%id%".repeat(20_000);
    let cells: String = (0..6).map(|n| format!("<object id=\"c{n}\" placeholders=\"1\" label=\"{label}\"><mxCell vertex=\"1\" parent=\"1\"><mxGeometry width=\"10\" height=\"10\" as=\"geometry\"/></mxCell></object>")).collect();
    let d = diagram(&cells);
    let page = &d.pages[0];
    let names = crate::scene::text::Names::new(page, 1, 1);
    let limits = crate::limits::Limits::STANDARD;
    let texts: Vec<String> = page.cells.iter().enumerate().filter(|(_, c)| c.wrapper.is_some()).map(|(i, c)| names.label(i, &crate::style::Style::parse(&c.style), &limits).text()).collect();
    assert!(texts[0].starts_with("c0c0"), "{}", &texts[0][..8]);
    assert!(texts[5].starts_with("%id%"), "the page has had its share of lookups: {}", &texts[5][..8]);
}

fn total(r: &crate::scene::Rendered) -> (usize, usize, usize) {
    (r.page.items.len(), commands(r), r.page.items.iter().map(|i| i.texts.len()).sum())
}

// spec: DIO-085
#[test]
fn dio_085_the_work_grows_in_step_with_the_cells_counted_from_n_to_2n() {
    let make = |n: usize| -> String {
        let mut cells = String::new();
        for k in 0..n {
            cells.push_str(&shape(&format!("v{k}"), if k % 3 == 0 { "shape=cylinder;" } else { "rounded=1;" }, (k * 5) as f64, 0.0, 40.0, 30.0));
            cells.push_str(&edge(&format!("e{k}"), "edgeStyle=orthogonalEdgeStyle;", &format!("v{k}"), &format!("v{}", (k + 1) % n), "", ""));
        }
        cells
    };
    let (small_n, big_n) = (render(&make(60)), render(&make(120)));
    let (a, b) = (total(&small_n), total(&big_n));
    assert_eq!(b.0, 2 * a.0, "items");
    assert!(b.1 >= 2 * a.1 - 40 && b.1 <= 2 * a.1 + 40, "path commands {} and {}", a.1, b.1);
    assert_eq!(b.2, 2 * a.2, "texts");
}

/// A generator of numbers that is the same on every run.
struct Rng(u64);

impl Rng {
    fn step(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.step() % n as u64) as usize
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

const NUMBERS: &[&str] = &["0", "1", "-1", "10", "100", "-100", "1000", "0.5", "1e-9", "40", "7", "30", "60", "120", "-30", "250"];
const EXTREMES: &[&str] = &["1e9", "-1e9", "NaN", "inf", "1e6"];
const STYLE_TOKENS: &[&str] = &[
    "rounded=1",
    "direction=north",
    "direction=south",
    "direction=west",
    "flipH=1",
    "flipV=1",
    "rotation=45",
    "rotation=NaN",
    "rotation=1e308",
    "strokeWidth=-5",
    "strokeWidth=1e12",
    "dashed=1",
    "dashPattern=1e308 0",
    "dashPattern=a b",
    "fontSize=0",
    "fontSize=1e9",
    "opacity=500",
    "opacity=-5",
    "fillColor=#zzz",
    "fillColor=#abc",
    "gradientColor=#fff",
    "gradientDirection=radial",
    "startSize=-10",
    "startSize=1e9",
    "size=NaN",
    "size=1e9",
    "size=-4",
    "arcSize=-3",
    "arcSize=1e9",
    "edgeStyle=orthogonalEdgeStyle",
    "edgeStyle=elbowEdgeStyle",
    "elbow=vertical",
    "edgeStyle=entityRelationEdgeStyle",
    "segment=1e9",
    "edgeStyle=segmentEdgeStyle",
    "curved=1",
    "endArrow=none",
    "startArrow=ERmany",
    "endArrow=ERzeroToMany",
    "endArrow=diamondThin",
    "endArrow=circlePlus",
    "endArrow=async",
    "endArrow=bogus",
    "endFill=0",
    "startFill=0",
    "endSize=1e9",
    "startSize=0",
    "exitX=NaN",
    "exitX=5",
    "entryY=-3",
    "exitDx=1e9",
    "perimeterSpacing=1e9",
    "sourcePerimeterSpacing=-1e9",
    "horizontal=0",
    "labelPosition=left",
    "verticalLabelPosition=top",
    "spacing=1e9",
    "spacingTop=-1e9",
    "image=http://x",
    "image=data:image/png,AAAA",
    "html=1",
    "whiteSpace=wrap",
    "swimlaneLine=0",
    "tabWidth=1e9",
    "jettyWidth=1e9",
    "dx=-5",
    "dy=1e9",
    "labelBackgroundColor=default",
    "textOpacity=5",
    "fillOpacity=NaN",
    "container=1",
    "perimeter=ellipsePerimeter",
    "perimeter=hexagonPerimeter2",
    "top=0",
    "left=0",
];

fn random_style(rng: &mut Rng, names: &[&str]) -> String {
    let mut style = String::new();
    if rng.below(3) != 0 {
        style.push_str(&format!("shape={};", rng.pick(names)));
    }
    for _ in 0..rng.below(7) {
        style.push_str(rng.pick(STYLE_TOKENS));
        style.push(';');
    }
    style
}

fn random_page(rng: &mut Rng, names: &[&str]) -> String {
    let count = 3 + rng.below(12);
    let mut cells = String::new();
    let mut vertices: Vec<String> = Vec::new();
    for n in 0..count {
        let id = format!("c{n}");
        let style = random_style(rng, names);
        if rng.below(3) == 0 && !vertices.is_empty() {
            let (s, t) = (rng.pick_string(&vertices), rng.pick_string(&vertices));
            let ends = match rng.below(4) {
                0 => String::new(),
                1 => format!(" source=\"{s}\""),
                2 => format!(" target=\"{t}\""),
                _ => format!(" source=\"{s}\" target=\"{t}\""),
            };
            let points: String = (0..rng.below(4)).map(|_| format!("<mxPoint x=\"{}\" y=\"{}\"/>", rng.number(), rng.number())).collect();
            let free = format!("<mxPoint x=\"{}\" y=\"{}\" as=\"sourcePoint\"/><mxPoint x=\"{}\" y=\"{}\" as=\"targetPoint\"/>", rng.number(), rng.number(), rng.number(), rng.number());
            cells.push_str(&format!(
                "<mxCell id=\"{id}\" value=\"label {n}\" style=\"{style}\" edge=\"1\" parent=\"1\"{ends}><mxGeometry relative=\"1\" x=\"{}\" y=\"{}\" as=\"geometry\">{free}<Array as=\"points\">{points}</Array></mxGeometry></mxCell>",
                rng.number(),
                rng.number()
            ));
        } else {
            let parent = if !vertices.is_empty() && rng.below(3) == 0 { rng.pick_string(&vertices) } else { "1".to_string() };
            let relative = if rng.below(5) == 0 { " relative=\"1\"" } else { "" };
            cells.push_str(&format!(
                "<mxCell id=\"{id}\" value=\"text {n}\" style=\"{style}\" vertex=\"1\" parent=\"{parent}\"{}><mxGeometry x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{relative} as=\"geometry\"/></mxCell>",
                if rng.below(9) == 0 { " collapsed=\"1\"" } else { "" },
                rng.number(),
                rng.number(),
                rng.number(),
                rng.number()
            ));
            vertices.push(id);
        }
    }
    cells
}

impl Rng {
    /// A number for a geometry: mostly an ordinary one, now and then a hostile one.
    fn number(&mut self) -> &'static str {
        if self.below(30) == 0 {
            self.pick(EXTREMES)
        } else {
            self.pick(NUMBERS)
        }
    }

    fn pick_string(&mut self, items: &[String]) -> String {
        items[self.below(items.len())].clone()
    }
}

// spec: DIO-085
#[test]
fn dio_085_a_fixed_seed_of_random_styles_and_geometry_never_panics_and_always_validates() {
    let mut names: Vec<&str> = shapes::names();
    names.extend(["mxgraph.x.y", "stencil(abc)", "ellipse", "unknown shape"]);
    let mut rng = Rng(0x5eed);
    let (mut shown, mut refused) = (0, 0);
    for round in 0..400 {
        let cells = random_page(&mut rng, &names);
        let Ok(d) = Diagram::read(mxfile(&[("P", model(&cells))]).as_bytes(), &small()) else { continue };
        match display_page(&d, 0, &small()) {
            Ok(r) => {
                shown += 1;
                assert!(r.page.validate().is_ok(), "round {round}");
            }
            Err(Error::Display(_)) => refused += 1,
            Err(other) => panic!("round {round}: {other}"),
        }
    }
    assert!(shown > 100, "most random pages are shown: {shown} shown, {refused} refused");
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_a_message_between_lifelines_ends_on_their_centre_lines_at_the_height_of_its_waypoint() {
    let d = Diagram::read(SEQUENCE.as_bytes(), &Limits::STANDARD).unwrap();
    let r = display_page(&d, 0, &Limits::STANDARD).unwrap();
    let cmds = &item(&r, "msg").paths[0].cmds;
    let first = cmds.first().unwrap();
    assert_eq!(*first, shale_source_protocol::PathCmd::Move(110.0, 150.0), "the centre line of the shopper at the height of the waypoint");
    assert_eq!(cmds[1], shale_source_protocol::PathCmd::Line(200.0, 150.0));
    let shale_source_protocol::PathCmd::Line(x, y) = cmds[2] else { panic!("a line") };
    assert!(x > 280.0 && x < 290.0 && y == 150.0, "on the centre line of the shop (x 290), pulled back by the head: {x}");
}

// spec: DIO-085
#[test]
fn dio_085_only_a_short_colour_is_inherited_so_a_big_style_is_not_copied_to_every_child() {
    let junk = "x".repeat(5000);
    let mut cells = shape("p", &format!("fillColor={junk};strokeColor=#ff0000;"), 0.0, 0.0, 100.0, 100.0);
    for n in 0..20 {
        cells.push_str(&shape_in(&format!("c{n}"), "p", "fillColor=inherit;strokeColor=inherit;", 0.0, 0.0, 5.0, 5.0));
    }
    let d = diagram(&cells);
    let mut styles: Vec<crate::style::Style> = d.pages[0].cells.iter().map(|c| crate::style::Style::parse(&c.style).with_defaults(c.kind)).collect();
    super::resolve_inherit(&d.pages[0], &mut styles);
    let kept: usize = styles.iter().skip(2).map(|s| s.get("fillColor").map_or(0, str::len)).sum();
    assert_eq!(kept, 20 * "default".len(), "the junk colour is not copied: the default stands");
    assert!(styles.iter().skip(2).all(|s| s.get("strokeColor") == Some("#ff0000")), "a real colour is");
}
