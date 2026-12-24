use super::*;
use serde_json::json;

fn run(text: &str) -> Run {
    Run { text: text.to_string(), bold: false, italic: false, underline: false, strike: false, size: 12.0, paint: None, mono: false }
}

fn text_box(s: &str) -> TextBox {
    TextBox { rect: [0.0, 0.0, 10.0, 10.0], rotation: 0.0, align: TextAlign::Center, valign: VerticalAlign::Middle, wrap: true, background: None, runs: vec![run(s)] }
}

fn rect_path() -> PathShape {
    PathShape {
        cmds: vec![PathCmd::Move(0.0, 0.0), PathCmd::Line(10.0, 0.0), PathCmd::Line(10.0, 10.0), PathCmd::Line(0.0, 10.0), PathCmd::Close],
        fill: Some(Paint::Solid(Color::rgb(255, 255, 255))),
        stroke: Some(Stroke { paint: Paint::Solid(Color::Role(ThemeRole::Line)), width: 1.0, dash: vec![] }),
    }
}

/// A page that is valid and has every kind of part: a container, a shape in it with a path, a text and a port, a second shape and an edge between them.
fn valid() -> DisplayPage {
    let g = DisplayItem::new("g", "l1", ItemKind::Container, [0.0, 0.0, 300.0, 200.0]);
    let mut a = DisplayItem::new("a", "l1", ItemKind::Shape, [10.0, 10.0, 100.0, 50.0]);
    a.parent = Some("g".into());
    a.paths = vec![rect_path()];
    a.texts = vec![text_box("Hello")];
    a.ports = vec![Port { id: "out".into(), pos: [1.0, 0.5], kind: Some("ethernet".into()) }];
    let b = DisplayItem::new("b", "l1", ItemKind::Shape, [200.0, 10.0, 100.0, 50.0]);
    let mut e = DisplayItem::new("e", "l1", ItemKind::Edge, [110.0, 35.0, 90.0, 0.0]);
    e.edge = Some(EdgeEnds { from: Some(EdgeEnd { item: "a".into(), port: Some("out".into()) }), to: Some(EdgeEnd { item: "b".into(), port: None }), waypoints: vec![[150.0, 35.0]], start_head: None, end_head: Some(Head::Triangle) });
    DisplayPage { version: 1, id: "p1".into(), name: "Page-1".into(), size: [800.0, 600.0], background: Some(Paint::Solid(Color::Role(ThemeRole::Surface))), layers: vec![DisplayLayer::new("l1", "Layer 1")], items: vec![g, a, b, e] }
}

fn item<'a>(p: &'a mut DisplayPage, id: &str) -> &'a mut DisplayItem {
    p.items.iter_mut().find(|i| i.id == id).unwrap()
}

/// The error of the valid page after `f` made it say something else.
fn refused(f: impl Fn(&mut DisplayPage)) -> ValidationError {
    let mut p = valid();
    f(&mut p);
    p.validate().expect_err("the list is refused")
}

fn plain(n: usize) -> DisplayItem {
    DisplayItem::new(&format!("i{n}"), "l1", ItemKind::Shape, [0.0, 0.0, 1.0, 1.0])
}

/// The valid page with only the items `f(0)` to `f(n - 1)`.
fn many(n: usize, f: impl Fn(usize) -> DisplayItem) -> DisplayPage {
    let mut p = valid();
    p.items = (0..n).map(f).collect();
    p
}

/// `n` items in a line, item k inside item k - 1 (item 0 is on the page), listed with the deepest first so that a parent comes after its child.
fn chain(n: usize) -> DisplayPage {
    many(n, |i| {
        let k = n - 1 - i;
        let mut it = plain(k);
        it.parent = (k > 0).then(|| format!("i{}", k - 1));
        it
    })
}

const G: &str = r#"{"id":"g","layer":"l1","kind":"container","bounds":[0.0,0.0,300.0,200.0],"rotation":0.0,"opacity":1.0}"#;
const A: &str = concat!(
    r#"{"id":"a","parent":"g","layer":"l1","kind":"shape","bounds":[10.0,10.0,100.0,50.0],"rotation":0.0,"opacity":1.0,"#,
    r##""paths":[{"cmds":[{"M":[0.0,0.0]},{"L":[10.0,0.0]},{"L":[10.0,10.0]},{"L":[0.0,10.0]},"Z"],"fill":"#ffffff","stroke":{"paint":"line","width":1.0}}],"##,
    r#""texts":[{"rect":[0.0,0.0,10.0,10.0],"align":"center","valign":"middle","wrap":true,"runs":[{"text":"Hello","size":12.0}]}],"#,
    r#""ports":[{"id":"out","pos":[1.0,0.5],"kind":"ethernet"}]}"#
);
const B: &str = r#"{"id":"b","layer":"l1","kind":"shape","bounds":[200.0,10.0,100.0,50.0],"rotation":0.0,"opacity":1.0}"#;
const E: &str =
    concat!(r#"{"id":"e","layer":"l1","kind":"edge","bounds":[110.0,35.0,90.0,0.0],"rotation":0.0,"opacity":1.0,"#, r#""edge":{"from":{"item":"a","port":"out"},"to":{"item":"b"},"waypoints":[[150.0,35.0]],"end_head":"triangle"}}"#);

fn valid_json() -> String {
    format!(r#"{{"version":1,"id":"p1","name":"Page-1","size":[800.0,600.0],"background":"surface","layers":[{{"id":"l1","name":"Layer 1","visible":true,"locked":false}}],"items":[{G},{A},{B},{E}]}}"#)
}

// spec: EXT-345, EXT-346
#[test]
fn ext_345_the_display_list_has_the_json_shape_of_the_spec_and_reads_back_the_same() {
    let text = serde_json::to_string(&valid()).unwrap();
    assert_eq!(text, valid_json());
    assert_eq!(serde_json::from_str::<DisplayPage>(&text).unwrap(), valid());
    DisplayPage::parse(text.as_bytes()).unwrap().validate().unwrap();
    assert_eq!(DISPLAY_VERSION, 1);
}

// spec: EXT-345, EXT-346
#[test]
fn ext_346_an_item_with_only_its_required_fields_has_the_defaults_and_unknown_fields_are_ignored() {
    let min = json!({"id": "a", "layer": "l1", "kind": "shape", "bounds": [0, 0, 10, 10]});
    let it: DisplayItem = serde_json::from_value(min).unwrap();
    assert_eq!((it.rotation, it.opacity), (0.0, 1.0));
    assert!(it.parent.is_none() && it.paths.is_empty() && it.texts.is_empty() && it.picture.is_none() && it.ports.is_empty() && it.link.is_none() && it.tooltip.is_none() && it.edge.is_none());
    assert_eq!(serde_json::to_string(&it).unwrap(), r#"{"id":"a","layer":"l1","kind":"shape","bounds":[0.0,0.0,10.0,10.0],"rotation":0.0,"opacity":1.0}"#);
    // a layer is visible and unlocked unless it says otherwise
    let layer: DisplayLayer = serde_json::from_value(json!({"id": "l", "name": "L"})).unwrap();
    assert!(layer.visible && !layer.locked);
    // fields of a later minor are ignored at every level (EXT-006)
    let mut v: serde_json::Value = serde_json::from_str(&valid_json()).unwrap();
    v["later"] = json!(1);
    v["layers"][0]["later"] = json!(1);
    v["items"][1]["later"] = json!({"x": 1});
    v["items"][1]["paths"][0]["later"] = json!(1);
    v["items"][1]["paths"][0]["stroke"]["later"] = json!(1);
    v["items"][1]["texts"][0]["runs"][0]["later"] = json!(1);
    v["items"][1]["ports"][0]["later"] = json!(1);
    v["items"][3]["edge"]["later"] = json!(1);
    v["items"][3]["edge"]["from"]["later"] = json!(1);
    let read = DisplayPage::parse(v.to_string().as_bytes()).unwrap();
    assert_eq!(read, valid());
}

// spec: EXT-346
#[test]
fn ext_346_a_path_command_is_a_compact_letter_with_its_numbers_and_another_letter_is_refused() {
    let cmds = [PathCmd::Move(1.0, 2.0), PathCmd::Line(3.0, 4.0), PathCmd::Quad(1.0, 2.0, 3.0, 4.0), PathCmd::Cubic(1.0, 2.0, 3.0, 4.0, 5.0, 6.0), PathCmd::Close];
    let text = serde_json::to_string(&cmds).unwrap();
    assert_eq!(text, r#"[{"M":[1.0,2.0]},{"L":[3.0,4.0]},{"Q":[1.0,2.0,3.0,4.0]},{"C":[1.0,2.0,3.0,4.0,5.0,6.0]},"Z"]"#);
    assert_eq!(serde_json::from_str::<[PathCmd; 5]>(&text).unwrap(), cmds);
    assert_eq!(serde_json::from_str::<Vec<PathCmd>>(r#"[{"M":[1,2]},"Z"]"#).unwrap(), [PathCmd::Move(1.0, 2.0), PathCmd::Close]);
    for bad in [r#"{"X":[1,2]}"#, r#"{"M":[1]}"#, r#"{"L":[1,2,3]}"#, r#""M""#, r#"{"Z":[]}"#] {
        assert!(serde_json::from_str::<PathCmd>(bad).is_err(), "{bad}");
    }
}

// spec: EXT-346
#[test]
fn ext_346_a_stroke_a_picture_a_port_and_the_ends_of_an_edge_have_their_json_shape() {
    let stroke = Stroke { paint: Paint::Solid(Color::rgb(0, 0, 0)), width: 2.0, dash: vec![4.0, 2.0] };
    assert_eq!(serde_json::to_string(&stroke).unwrap(), r##"{"paint":"#000000","width":2.0,"dash":[4.0,2.0]}"##);
    let pic = Picture { file: "img1.png".into(), bytes: 120, media: PictureMedia::Png, rect: None };
    assert_eq!(serde_json::to_string(&pic).unwrap(), r#"{"file":"img1.png","bytes":120,"media":"png"}"#);
    for (media, word) in [(PictureMedia::Png, "png"), (PictureMedia::Jpeg, "jpeg"), (PictureMedia::Svg, "svg"), (PictureMedia::Webp, "webp"), (PictureMedia::Gif, "gif")] {
        assert_eq!(serde_json::to_string(&media).unwrap(), format!("\"{word}\""));
    }
    let port = Port { id: "in1".into(), pos: [0.0, 0.5], kind: None };
    assert_eq!(serde_json::to_string(&port).unwrap(), r#"{"id":"in1","pos":[0.0,0.5]}"#);
    let free = EdgeEnds { from: None, to: None, waypoints: vec![], start_head: Some(Head::Bar), end_head: Some(Head::Other("crow_foot".into())) };
    assert_eq!(serde_json::to_string(&free).unwrap(), r#"{"start_head":"bar","end_head":"crow_foot"}"#);
    assert_eq!(serde_json::from_str::<EdgeEnds>(r#"{"end_head":"crow_foot"}"#).unwrap().end_head, Some(Head::Other("crow_foot".into())));
    let kinds = [ItemKind::Shape, ItemKind::Edge, ItemKind::Container, ItemKind::Picture, ItemKind::Placeholder];
    assert_eq!(serde_json::to_string(&kinds).unwrap(), r#"["shape","edge","container","picture","placeholder"]"#);
    // the heads are the names of `paint_head` of src/diagram_canvas/stroke.rs
    let heads = [Head::Arrow, Head::Triangle, Head::TriangleOutline, Head::Bar, Head::Circle, Head::CircleOutline, Head::Diamond, Head::DiamondOutline];
    assert_eq!(heads.iter().map(Head::as_str).collect::<Vec<_>>(), ["arrow", "triangle", "triangle_outline", "bar", "circle", "circle_outline", "diamond", "diamond_outline"]);
}

// spec: EXT-347
#[test]
fn ext_347_a_colour_is_a_hex_value_or_a_theme_role_and_a_paint_may_be_a_gradient() {
    let paint = |p: &Paint| serde_json::to_string(p).unwrap();
    assert_eq!(paint(&Paint::Solid(Color::rgb(255, 0, 0))), r##""#ff0000""##);
    assert_eq!(paint(&Paint::Solid(Color::Rgba(17, 34, 51, 68))), r##""#11223344""##);
    for (role, word) in [(ThemeRole::Text, "text"), (ThemeRole::Line, "line"), (ThemeRole::Surface, "surface")] {
        assert_eq!(paint(&Paint::Solid(Color::Role(role))), format!("\"{word}\""));
    }
    let gradient = Paint::Gradient(GradientPaint { color: Color::rgb(255, 0, 0), to: Color::Role(ThemeRole::Surface), direction: GradientDirection::Down });
    assert_eq!(paint(&gradient), r##"{"color":"#ff0000","to":"surface","direction":"down"}"##);
    assert_eq!(serde_json::from_str::<Paint>(&paint(&gradient)).unwrap(), gradient);
    // the case of the hex digits is not kept, an opaque alpha is not written
    assert_eq!(serde_json::from_str::<Paint>(r##""#AbCdEf""##).unwrap(), Paint::Solid(Color::rgb(0xab, 0xcd, 0xef)));
    assert_eq!(paint(&serde_json::from_str::<Paint>(r##""#AbCdEfFF""##).unwrap()), r##""#abcdef""##);
    for bad in ["#fff", "#12345", "#1234567", "#12345g", "#", "", "Text", "two words", "#é12345"] {
        assert!(Color::parse(bad).is_err(), "{bad:?}");
        assert!(serde_json::from_value::<Color>(json!(bad)).is_err(), "{bad:?}");
    }
    assert!(serde_json::from_value::<Paint>(json!(5)).is_err());
    assert!(serde_json::from_value::<Paint>(json!({"color": "#000000"})).is_err(), "a gradient has two colours and a direction");
}

// spec: EXT-347
#[test]
fn ext_347_text_is_plain_runs_with_a_box_and_a_look() {
    let t = TextBox {
        rect: [1.0, 2.0, 30.0, 40.0],
        rotation: 0.0,
        align: TextAlign::Start,
        valign: VerticalAlign::Bottom,
        wrap: false,
        background: None,
        runs: vec![Run { text: "a".into(), bold: true, italic: true, underline: true, strike: true, size: 9.5, paint: Some(Paint::Solid(Color::Role(ThemeRole::Text))), mono: true }, run("b\nc")],
    };
    let text = serde_json::to_string(&t).unwrap();
    assert_eq!(
        text,
        r#"{"rect":[1.0,2.0,30.0,40.0],"align":"start","valign":"bottom","wrap":false,"runs":[{"text":"a","bold":true,"italic":true,"underline":true,"strike":true,"size":9.5,"paint":"text","mono":true},{"text":"b\nc","size":12.0}]}"#
    );
    assert_eq!(serde_json::from_str::<TextBox>(&text).unwrap(), t);
    // `wrap` may be left out and the open words are kept
    let read: TextBox = serde_json::from_value(json!({"rect": [0, 0, 1, 1], "align": "justify", "valign": "baseline", "runs": []})).unwrap();
    assert_eq!((read.wrap, read.align, read.valign), (false, TextAlign::Other("justify".into()), VerticalAlign::Other("baseline".into())));
}

// spec: EXT-347
#[test]
fn ext_347_what_the_host_does_not_know_stays_open_and_does_not_refuse_the_list() {
    let mut p = valid();
    item(&mut p, "b").kind = ItemKind::Other("future".into());
    item(&mut p, "a").texts[0].align = TextAlign::Other("justify".into());
    item(&mut p, "a").texts[0].valign = VerticalAlign::Other("baseline".into());
    item(&mut p, "a").ports[0].kind = Some("future-kind".into());
    item(&mut p, "e").edge.as_mut().unwrap().start_head = Some(Head::Other("crow_foot".into()));
    item(&mut p, "a").paths[0].fill = Some(Paint::Gradient(GradientPaint { color: Color::rgb(0, 0, 0), to: Color::rgb(255, 255, 255), direction: GradientDirection::Other("diagonal".into()) }));
    p.validate().unwrap();
    // a role, a media type and a version it does not know are closed
    assert!(refused(|p| p.background = Some(Paint::Solid(Color::Role(ThemeRole::Other("accent".into()))))).reason.contains("accent"));
    assert!(refused(|p| item(p, "a").picture = Some(Picture { file: "x.bmp".into(), bytes: 1, media: PictureMedia::Other("bmp".into()), rect: None })).field.contains("picture.media"));
    assert_eq!(refused(|p| p.version = 2).field, "display.version");
    assert_eq!(refused(|p| p.version = 0).field, "display.version");
}

// spec: EXT-348
#[test]
fn ext_348_a_good_list_is_accepted_with_a_page_item_count_at_the_limit() {
    valid().validate().unwrap();
    assert_eq!((MAX_DISPLAY_ITEMS, MAX_DISPLAY_COMMANDS, MAX_TEXT_CHARS), (20_000, 500_000, 10_000), "the limits of EXT-360");
    assert_eq!(DisplayLimits::STANDARD, DisplayLimits { items: 20_000, commands: 500_000, text_chars: 10_000, page_text_chars: 1_000_000 });
    assert_eq!(MAX_DISPLAY_LIST_BYTES, 64 << 20);
    let full = many(MAX_DISPLAY_ITEMS, plain);
    full.validate().unwrap();
    // an empty page is a page
    let mut empty = valid();
    empty.items.clear();
    empty.layers.clear();
    empty.validate().unwrap();
}

// spec: EXT-348, EXT-360
#[test]
fn ext_348_one_item_over_the_limit_is_refused_before_anything_else_is_looked_at() {
    let over = many(MAX_DISPLAY_ITEMS + 1, plain);
    assert_eq!(over.validate().unwrap_err().field, "display.items");
    // the same with a smaller limit given, which needs no big page
    let three = DisplayLimits { items: 3, ..DisplayLimits::STANDARD };
    many(3, plain).validate_with(&three).unwrap();
    assert_eq!(many(4, plain).validate_with(&three).unwrap_err().field, "display.items");
    // even when the items are bad, the count comes first
    let mut bad = many(4, plain);
    bad.items[0].layer = "nope".into();
    assert_eq!(bad.validate_with(&three).unwrap_err().field, "display.items");
}

// spec: EXT-348, EXT-360
#[test]
fn ext_348_the_path_commands_of_all_items_together_are_limited() {
    let with_cmds = |n: usize| {
        let mut p = valid();
        let mut cmds = vec![PathCmd::Close; n];
        cmds[0] = PathCmd::Move(0.0, 0.0);
        item(&mut p, "a").paths = vec![PathShape { cmds, fill: None, stroke: None }];
        p
    };
    let five = DisplayLimits { commands: 5, ..DisplayLimits::STANDARD };
    with_cmds(5).validate_with(&five).unwrap();
    assert_eq!(with_cmds(6).validate_with(&five).unwrap_err().field, "items[a].paths");
    // the count is the page's: a second item with its own few commands takes the page over
    let mut two = with_cmds(5);
    item(&mut two, "b").paths = vec![PathShape { cmds: vec![PathCmd::Move(0.0, 0.0)], fill: None, stroke: None }];
    let why = two.validate_with(&five).unwrap_err();
    assert_eq!(why.field, "items[b].paths", "{why}");
    // many small paths count as well as one big one
    let mut paths = valid();
    item(&mut paths, "a").paths = vec![PathShape { cmds: vec![PathCmd::Move(0.0, 0.0)], fill: None, stroke: None }; 6];
    assert_eq!(paths.validate_with(&five).unwrap_err().field, "items[a].paths");
}

// spec: EXT-360
#[test]
fn ext_360_the_texts_of_a_page_have_together_at_most_the_characters_of_the_limit() {
    let eight = DisplayLimits { page_text_chars: 8, ..DisplayLimits::STANDARD };
    let mut p = valid();
    let text = item(&mut p, "a").texts[0].clone();
    let set = |texts: &[&str]| {
        let mut p = valid();
        p.items.iter_mut().for_each(|i| i.texts.clear());
        item(&mut p, "a").texts = texts.iter().map(|t| TextBox { runs: vec![run(t)], ..text.clone() }).collect();
        p
    };
    set(&["1234", "5678"]).validate_with(&eight).unwrap();
    let why = set(&["1234", "5678", "9"]).validate_with(&eight).unwrap_err();
    assert!(why.reason.contains("page longer than 8"), "{why:?}");
}

// spec: EXT-348, EXT-360
#[test]
fn ext_348_a_text_has_at_most_the_characters_of_the_limit_in_all_its_runs_and_no_control_character() {
    let five = DisplayLimits { text_chars: 5, ..DisplayLimits::STANDARD };
    let set = |runs: &[&str]| {
        let mut p = valid();
        item(&mut p, "a").texts[0].runs = runs.iter().map(|r| run(r)).collect();
        p
    };
    set(&["12345"]).validate_with(&five).unwrap();
    set(&["12", "345"]).validate_with(&five).unwrap();
    assert_eq!(set(&["123456"]).validate_with(&five).unwrap_err().field, "items[a].texts[0]");
    assert!(set(&["123", "456"]).validate_with(&five).unwrap_err().reason.contains("longer than 5"));
    // characters are counted, not bytes
    set(&["\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}"]).validate_with(&five).unwrap();
    set(&["a\nb\tc"]).validate_with(&five).unwrap();
    for bad in ["a\u{0}", "a\u{7}", "a\r", "a\u{1b}[0m", "a\u{85}"] {
        assert!(set(&[bad]).validate().unwrap_err().reason.contains("control"), "{bad:?}");
    }
    let standard = "x".repeat(MAX_TEXT_CHARS);
    set(&[&standard]).validate().unwrap();
    assert_eq!(set(&[&standard, "y"]).validate().unwrap_err().field, "items[a].texts[0]");
    // a text of many bytes is read only as far as the limit
    let huge = "\u{10348}".repeat(MAX_TEXT_CHARS + 1);
    assert!(set(&[&huge]).validate().is_err());
}

// spec: EXT-348
#[test]
fn ext_348_the_page_its_layers_and_its_ids_are_checked() {
    assert_eq!(refused(|p| p.id = String::new()).field, "display.id");
    assert_eq!(refused(|p| p.name = "a\nb".into()).field, "display.name");
    assert_eq!(refused(|p| p.name = "x".repeat(MAX_NAME_CHARS + 1)).field, "display.name");
    for size in [[-1.0, 10.0], [10.0, -0.5], [f64::NAN, 1.0], [1.0, f64::INFINITY], [MAX_DISPLAY_COORD + 1.0, 1.0]] {
        assert_eq!(refused(|p| p.size = size).field, "display.size", "{size:?}");
    }
    let mut zero = valid();
    zero.size = [0.0, 0.0];
    zero.validate().unwrap();
    assert_eq!(refused(|p| p.layers.push(DisplayLayer::new("l1", "again"))).field, "display.layers.id");
    assert_eq!(refused(|p| p.layers[0].name = "a\nb".into()).field, "display.layers.name");
    assert_eq!(refused(|p| p.layers = (0..=MAX_DISPLAY_LAYERS).map(|i| DisplayLayer::new(&format!("l{i}"), "L")).collect()).field, "display.layers");
    assert_eq!(refused(|p| item(p, "a").layer = "gone".into()).field, "items[a].layer");
    assert_eq!(refused(|p| item(p, "b").id = "a".into()).field, "items[2].id");
    assert!(refused(|p| item(p, "b").id = "a".into()).reason.contains("twice"));
    assert_eq!(refused(|p| item(p, "b").id = String::new()).field, "items[2].id");
    assert_eq!(refused(|p| item(p, "b").id = "x\ny".into()).field, "items[2].id");
}

// spec: EXT-348
#[test]
fn ext_348_numbers_are_finite_and_within_ten_million_and_sizes_and_opacity_are_in_range() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, MAX_DISPLAY_COORD + 1.0, -MAX_DISPLAY_COORD - 1.0] {
        assert_eq!(refused(|p| item(p, "a").bounds[0] = bad).field, "items[a].bounds", "{bad}");
        assert_eq!(refused(|p| item(p, "a").bounds[3] = bad).field, "items[a].bounds", "{bad}");
        assert_eq!(refused(|p| item(p, "a").rotation = bad).field, "items[a].rotation", "{bad}");
        assert_eq!(refused(|p| item(p, "a").paths[0].cmds[1] = PathCmd::Line(bad, 0.0)).field, "items[a].paths[0]", "{bad}");
        assert_eq!(refused(|p| item(p, "a").paths[0].cmds[1] = PathCmd::Quad(0.0, 0.0, 0.0, bad)).field, "items[a].paths[0]", "{bad}");
        assert_eq!(refused(|p| item(p, "a").paths[0].cmds[1] = PathCmd::Cubic(0.0, 0.0, 0.0, 0.0, bad, 0.0)).field, "items[a].paths[0]", "{bad}");
        assert_eq!(refused(|p| item(p, "a").texts[0].rect[1] = bad).field, "items[a].texts[0]", "{bad}");
        assert_eq!(refused(|p| item(p, "a").texts[0].runs[0].size = bad).field, "items[a].texts[0]", "{bad}");
        assert_eq!(refused(|p| item(p, "e").edge.as_mut().unwrap().waypoints[0][1] = bad).field, "items[e].edge.waypoints", "{bad}");
    }
    assert_eq!(refused(|p| item(p, "a").bounds[2] = -1.0).field, "items[a].bounds", "a negative width");
    assert_eq!(refused(|p| item(p, "a").bounds[3] = -0.001).field, "items[a].bounds", "a negative height");
    assert_eq!(refused(|p| item(p, "a").texts[0].rect[2] = -1.0).field, "items[a].texts[0]");
    assert_eq!(refused(|p| item(p, "a").texts[0].runs[0].size = 0.0).field, "items[a].texts[0]");
    for bad in [-0.1, 1.5, f64::NAN, f64::INFINITY] {
        assert_eq!(refused(|p| item(p, "a").opacity = bad).field, "items[a].opacity", "{bad}");
    }
    let mut edge = valid();
    for ok in [0.0, 0.5, 1.0] {
        item(&mut edge, "a").opacity = ok;
        edge.validate().unwrap();
    }
    item(&mut edge, "a").bounds = [-MAX_DISPLAY_COORD, MAX_DISPLAY_COORD, 0.0, 0.0];
    edge.validate().unwrap();
}

// spec: EXT-348
#[test]
fn ext_348_paths_fills_and_strokes_are_checked() {
    assert_eq!(refused(|p| item(p, "a").paths[0].cmds[0] = PathCmd::Line(0.0, 0.0)).field, "items[a].paths[0]");
    assert!(refused(|p| item(p, "a").paths[0].cmds[0] = PathCmd::Close).reason.contains("move"));
    let mut empty = valid();
    item(&mut empty, "a").paths[0].cmds.clear();
    empty.validate().unwrap();
    assert_eq!(refused(|p| item(p, "a").paths[0].fill = Some(Paint::Solid(Color::Role(ThemeRole::Other("x".into()))))).field, "items[a].paths[0].fill");
    let stroke = |width: f64, dash: Vec<f64>| move |p: &mut DisplayPage| item(p, "a").paths[0].stroke = Some(Stroke { paint: Paint::Solid(Color::rgb(0, 0, 0)), width, dash: dash.clone() });
    assert_eq!(refused(stroke(-1.0, vec![])).field, "items[a].paths[0].stroke");
    assert_eq!(refused(stroke(f64::NAN, vec![])).field, "items[a].paths[0].stroke");
    assert_eq!(refused(stroke(1.0, vec![-1.0])).field, "items[a].paths[0].stroke");
    assert_eq!(refused(stroke(1.0, vec![f64::INFINITY])).field, "items[a].paths[0].stroke");
    assert_eq!(refused(stroke(1.0, vec![1.0; MAX_DASH + 1])).field, "items[a].paths[0].stroke");
    let mut ok = valid();
    stroke(0.0, vec![1.0; MAX_DASH])(&mut ok);
    ok.validate().unwrap();
    let parts = |p: &mut DisplayPage| item(p, "a").paths = vec![PathShape { cmds: vec![], fill: None, stroke: None }; MAX_ITEM_PARTS + 1];
    assert_eq!(refused(parts).field, "items[a].paths");
}

// spec: EXT-348
#[test]
fn ext_348_texts_pictures_ports_links_and_tooltips_are_checked() {
    assert_eq!(refused(|p| item(p, "a").texts = vec![text_box("x"); MAX_ITEM_PARTS + 1]).field, "items[a].texts");
    assert_eq!(refused(|p| item(p, "a").texts[0].runs = vec![run("x"); MAX_ITEM_PARTS + 1]).field, "items[a].texts[0]");
    assert_eq!(refused(|p| item(p, "a").texts[0].runs[0].paint = Some(Paint::Solid(Color::Role(ThemeRole::Other("x".into()))))).field, "items[a].texts[0]");
    let pic = |file: &str, bytes: u64| {
        let file = file.to_string();
        move |p: &mut DisplayPage| item(p, "a").picture = Some(Picture { file: file.clone(), bytes, media: PictureMedia::Svg, rect: None })
    };
    let mut ok = valid();
    pic("img1.svg", MAX_PICTURE_BYTES)(&mut ok);
    ok.validate().unwrap();
    for file in ["", "../img.png", "a/img.png", "a\\img.png", "C:img.png", "..", "a\nb"] {
        assert_eq!(refused(pic(file, 1)).field, "items[a].picture.file", "{file:?}");
    }
    assert_eq!(refused(pic("img.png", MAX_PICTURE_BYTES + 1)).field, "items[a].picture.bytes");
    let port = |id: &str, pos: [f64; 2], kind: Option<&str>| {
        let (id, kind) = (id.to_string(), kind.map(str::to_string));
        move |p: &mut DisplayPage| item(p, "a").ports.push(Port { id: id.clone(), pos, kind: kind.clone() })
    };
    assert_eq!(refused(port("out", [0.0, 0.0], None)).field, "items[a].ports.id", "a port id twice");
    assert_eq!(refused(port("", [0.0, 0.0], None)).field, "items[a].ports.id");
    for pos in [[1.1, 0.0], [0.0, -0.1], [f64::NAN, 0.0], [0.0, f64::INFINITY]] {
        assert_eq!(refused(port("p2", pos, None)).field, "items[a].ports.pos", "{pos:?}");
    }
    assert_eq!(refused(port("p2", [0.0, 1.0], Some("Bad Kind"))).field, "items[a].ports.kind");
    let mut ports = valid();
    port("p2", [1.0, 1.0], Some("future-kind"))(&mut ports);
    ports.validate().unwrap();
    assert_eq!(refused(|p| item(p, "a").ports = (0..=MAX_ITEM_PARTS).map(|i| Port { id: format!("p{i}"), pos: [0.0, 0.0], kind: None }).collect()).field, "items[a].ports");
    assert_eq!(refused(|p| item(p, "a").link = Some("x".repeat(MAX_LINK_CHARS + 1))).field, "items[a].link");
    assert_eq!(refused(|p| item(p, "a").link = Some("a\nb".into())).field, "items[a].link");
    assert_eq!(refused(|p| item(p, "a").tooltip = Some("x".repeat(MAX_TOOLTIP_CHARS + 1))).field, "items[a].tooltip");
    let mut tip = valid();
    item(&mut tip, "a").tooltip = Some("two\nlines".into());
    item(&mut tip, "a").link = Some("x".repeat(MAX_LINK_CHARS));
    tip.validate().unwrap();
}

// spec: EXT-348
#[test]
fn ext_348_the_ends_of_an_edge_name_items_and_ports_that_exist_and_only_an_edge_has_them() {
    assert_eq!(refused(|p| item(p, "e").edge.as_mut().unwrap().from = Some(EdgeEnd { item: "gone".into(), port: None })).field, "items[e].edge.from");
    assert_eq!(refused(|p| item(p, "e").edge.as_mut().unwrap().to = Some(EdgeEnd { item: "gone".into(), port: None })).field, "items[e].edge.to");
    assert_eq!(refused(|p| item(p, "e").edge.as_mut().unwrap().to = Some(EdgeEnd { item: "b".into(), port: Some("out".into()) })).field, "items[e].edge.to", "b has no port out");
    assert_eq!(refused(|p| item(p, "e").edge.as_mut().unwrap().from = Some(EdgeEnd { item: "a".into(), port: Some("nope".into()) })).field, "items[e].edge.from");
    assert_eq!(refused(|p| item(p, "e").edge.as_mut().unwrap().waypoints = vec![[0.0, 0.0]; MAX_ITEM_PARTS + 1]).field, "items[e].edge.waypoints");
    assert_eq!(refused(|p| item(p, "b").edge = Some(EdgeEnds { from: None, to: None, waypoints: vec![], start_head: None, end_head: None })).field, "items[b].edge");
    // free ends and an edge with no `edge` are fine, and an edge may end at an edge
    let mut free = valid();
    *item(&mut free, "e").edge.as_mut().unwrap() = EdgeEnds { from: None, to: None, waypoints: vec![], start_head: None, end_head: None };
    free.validate().unwrap();
    item(&mut free, "e").edge = None;
    free.validate().unwrap();
    let mut chained = valid();
    let mut e2 = DisplayItem::new("e2", "l1", ItemKind::Edge, [0.0, 0.0, 1.0, 1.0]);
    e2.edge = Some(EdgeEnds { from: Some(EdgeEnd { item: "e".into(), port: None }), to: None, waypoints: vec![], start_head: None, end_head: None });
    chained.items.push(e2);
    chained.validate().unwrap();
}

// spec: EXT-348
#[test]
fn ext_348_a_parent_exists_and_a_chain_of_parents_is_not_a_cycle_and_not_deeper_than_64() {
    let err = refused(|p| item(p, "a").parent = Some("gone".into()));
    assert_eq!((err.field.as_str(), err.reason.contains("not an item")), ("items[a].parent", true));
    assert_eq!(refused(|p| item(p, "a").parent = Some("a".into())).field, "items[a].parent", "an item inside itself");
    let cycle = refused(|p| {
        item(p, "g").parent = Some("a".into());
    });
    assert!(cycle.reason.contains("cycle"), "{cycle}");
    assert!(cycle.field.starts_with("items[") && cycle.field.ends_with("].parent"), "{cycle}");
    // 64 parents above an item are allowed, 65 are not (the chain is listed deepest first)
    chain(MAX_DISPLAY_DEPTH + 1).validate().unwrap();
    let too_deep = chain(MAX_DISPLAY_DEPTH + 2).validate().unwrap_err();
    assert_eq!(too_deep.field, format!("items[i{}].parent", MAX_DISPLAY_DEPTH + 1), "the first item that is too deep names itself");
    // and in the other order
    let mut reversed = chain(MAX_DISPLAY_DEPTH + 2);
    reversed.items.reverse();
    assert_eq!(reversed.validate().unwrap_err().field, too_deep.field);
    // a wide tree is fine
    let star = many(1000, |i| {
        let mut it = plain(i);
        it.parent = (i > 0).then(|| "i0".to_string());
        it
    });
    star.validate().unwrap();
}

// spec: EXT-348, EXT-360
#[test]
fn ext_348_hostile_parents_are_refused_without_recursion_at_the_most_items_a_page_may_have() {
    // a ring and a line of the most items: a recursive check would run out of stack, a check that walks every chain from every item would take n squared
    let n = MAX_DISPLAY_ITEMS;
    let ring = many(n, |i| {
        let mut it = plain(i);
        it.parent = Some(format!("i{}", (i + 1) % n));
        it
    });
    let why = ring.validate().unwrap_err();
    assert_eq!((why.field.as_str(), why.reason.contains("cycle")), ("items[i0].parent", true));
    let line = chain(n).validate().unwrap_err();
    assert_eq!(line.field, format!("items[i{}].parent", MAX_DISPLAY_DEPTH + 1));
    // a tree of fan-out 64 is valid at every count (n, 2n and 4n, with a smaller limit given so that no big page is built)
    for count in [1000usize, 2000, 4000] {
        let limits = DisplayLimits { items: count, ..DisplayLimits::STANDARD };
        let star = many(count, |i| {
            let mut it = plain(i);
            it.parent = (i > 0).then(|| format!("i{}", i / 64));
            it
        });
        // item i is under item i / 64, so the depth stays at 2 or 3
        star.validate_with(&limits).unwrap();
    }
}

// spec: EXT-348
#[test]
fn ext_348_the_first_error_is_returned_and_the_message_names_the_item() {
    let mut p = valid();
    item(&mut p, "a").opacity = 7.0;
    item(&mut p, "b").opacity = 8.0;
    let why = p.validate().unwrap_err();
    assert_eq!(why.field, "items[a].opacity", "the first in the order of the list");
    assert!(why.to_string().starts_with("items[a].opacity: "), "{why}");
}

// spec: EXT-348, EXT-345
#[test]
fn ext_348_a_list_is_read_from_bytes_and_a_bad_one_is_refused_whole() {
    let text = valid_json();
    assert_eq!(DisplayPage::parse(text.as_bytes()).unwrap(), valid());
    let kind_a_number = text.replace(r#""kind":"shape""#, r#""kind":5"#);
    let letter_x = text.replace(r#"{"M":[0.0,0.0]}"#, r#"{"X":[0.0,0.0]}"#);
    for bad in ["", "null", "[]", "{", r#"{"version":1}"#, kind_a_number.as_str(), letter_x.as_str()] {
        assert_eq!(DisplayPage::parse(bad.as_bytes()).unwrap_err().field, "display_list", "{bad:?}");
    }
    // a list that reads but does not check is refused by the check, with the item named
    let invalid = text.replace(r#""opacity":1.0,"paths""#, r#""opacity":3.0,"paths""#);
    assert_eq!(DisplayPage::parse(invalid.as_bytes()).unwrap_err().field, "items[a].opacity");
}

// spec: EXT-348
#[test]
fn ext_348_numbers_that_json_cannot_hold_or_that_are_too_big_never_reach_a_page() {
    let with_size = |size: &str| text_with(&valid_json(), r#""size":[800.0,600.0]"#, &format!(r#""size":{size}"#));
    // not JSON at all: NaN and the infinities
    for bad in ["[NaN,1]", "[Infinity,1]", "[-Infinity,1]", "[1e400,1]", "[-1e400,1]", "[1e999999999,1]"] {
        assert_eq!(DisplayPage::parse(with_size(bad).as_bytes()).unwrap_err().field, "display_list", "{bad}");
    }
    // JSON, but too big for a list
    for bad in ["[10000001,1]", "[1e8,1]", "[99999999999999999999999999,1]", "[1,-1]"] {
        assert_eq!(DisplayPage::parse(with_size(bad).as_bytes()).unwrap_err().field, "display.size", "{bad}");
    }
    let huge_coord = text_with(&valid_json(), r#"{"L":[10.0,0.0]}"#, r#"{"L":[1e400,0.0]}"#);
    assert_eq!(DisplayPage::parse(huge_coord.as_bytes()).unwrap_err().field, "display_list");
    let big_coord = text_with(&valid_json(), r#"{"L":[10.0,0.0]}"#, r#"{"L":[1e12,0.0]}"#);
    assert_eq!(DisplayPage::parse(big_coord.as_bytes()).unwrap_err().field, "items[a].paths[0]");
    assert_eq!(DisplayPage::parse(with_size("[10000000,1]").as_bytes()).unwrap().size, [10_000_000.0, 1.0], "the limit itself is allowed");
}

/// `text` with the one place `from` replaced by `to`.
fn text_with(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from}");
    text.replace(from, to)
}

// spec: EXT-346, EXT-347
#[test]
fn ext_347_a_text_may_be_rotated_and_have_a_background_behind_the_text_only() {
    let mut t = text_box("T");
    assert!(!serde_json::to_string(&t).unwrap().contains("rotation"), "0 is not written");
    assert!(!serde_json::to_string(&t).unwrap().contains("background"));
    t.rotation = 90.0;
    t.background = Some(Paint::Solid(Color::Role(ThemeRole::Surface)));
    let text = serde_json::to_string(&t).unwrap();
    assert_eq!(text, r#"{"rect":[0.0,0.0,10.0,10.0],"rotation":90.0,"align":"center","valign":"middle","wrap":true,"background":"surface","runs":[{"text":"T","size":12.0}]}"#);
    assert_eq!(serde_json::from_str::<TextBox>(&text).unwrap(), t);
    let plain: TextBox = serde_json::from_value(json!({"rect": [0, 0, 1, 1], "align": "start", "valign": "top", "runs": []})).unwrap();
    assert_eq!((plain.rotation, plain.background), (0.0, None));
    let mut ok = valid();
    item(&mut ok, "a").texts[0] = t;
    ok.validate().unwrap();
    for bad in [f64::NAN, f64::INFINITY, MAX_DISPLAY_COORD + 1.0] {
        assert_eq!(refused(|p| item(p, "a").texts[0].rotation = bad).field, "items[a].texts[0]", "{bad}");
    }
    let role = Paint::Solid(Color::Role(ThemeRole::Other("x".into())));
    assert_eq!(refused(|p| item(p, "a").texts[0].background = Some(role.clone())).field, "items[a].texts[0]");
}

// spec: EXT-346
#[test]
fn ext_346_a_picture_may_have_a_rect_smaller_than_the_item_and_it_is_checked_like_a_text_rect() {
    let mut pic = Picture { file: "i.png".into(), bytes: 5, media: PictureMedia::Png, rect: None };
    assert_eq!(serde_json::to_string(&pic).unwrap(), r#"{"file":"i.png","bytes":5,"media":"png"}"#);
    pic.rect = Some([1.0, 2.0, 3.0, 4.0]);
    let text = serde_json::to_string(&pic).unwrap();
    assert_eq!(text, r#"{"file":"i.png","bytes":5,"media":"png","rect":[1.0,2.0,3.0,4.0]}"#);
    assert_eq!(serde_json::from_str::<Picture>(&text).unwrap(), pic);
    let mut ok = valid();
    item(&mut ok, "a").picture = Some(pic);
    ok.validate().unwrap();
    for rect in [[0.0, 0.0, -1.0, 1.0], [0.0, 0.0, 1.0, -1.0], [f64::NAN, 0.0, 1.0, 1.0], [0.0, 0.0, MAX_DISPLAY_COORD + 1.0, 1.0]] {
        let bad = Picture { file: "i.png".into(), bytes: 5, media: PictureMedia::Png, rect: Some(rect) };
        assert_eq!(refused(|p| item(p, "a").picture = Some(bad.clone())).field, "items[a].picture.rect", "{rect:?}");
    }
}

// spec: EXT-348
#[test]
fn ext_348_many_edges_to_one_item_with_many_ports_are_checked_against_a_set_of_ports() {
    let mut p = valid();
    item(&mut p, "b").ports = (0..MAX_ITEM_PARTS).map(|i| Port { id: format!("p{i}"), pos: [0.0, 0.0], kind: None }).collect();
    for n in 0..200 {
        let mut e = DisplayItem::new(&format!("edge{n}"), "l1", ItemKind::Edge, [0.0, 0.0, 1.0, 1.0]);
        let port = format!("p{}", MAX_ITEM_PARTS - 1 - n % MAX_ITEM_PARTS);
        e.edge = Some(EdgeEnds { from: None, to: Some(EdgeEnd { item: "b".into(), port: Some(port) }), waypoints: vec![], start_head: None, end_head: None });
        p.items.push(e);
    }
    p.validate().unwrap();
    item(&mut p, "edge7").edge.as_mut().unwrap().to = Some(EdgeEnd { item: "b".into(), port: Some("p1000".into()) });
    assert_eq!(p.validate().unwrap_err().field, "items[edge7].edge.to");
    // a port of another item is not a port of this one
    item(&mut p, "edge7").edge.as_mut().unwrap().to = Some(EdgeEnd { item: "a".into(), port: Some("p1".into()) });
    assert_eq!(p.validate().unwrap_err().field, "items[edge7].edge.to");
}
