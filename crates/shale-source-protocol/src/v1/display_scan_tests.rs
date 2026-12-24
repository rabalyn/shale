//! The count of a display list before serde builds it (EXT-348, EXT-360, #1438). Every test counts elements; none looks at a clock.

use super::*;
use crate::v1::{DisplayItem, DisplayPage, ItemKind};

fn small() -> DisplayLimits {
    DisplayLimits { items: 3, commands: 4, text_chars: 10, ..DisplayLimits::STANDARD }
}

fn refused(text: &str, limits: &DisplayLimits) -> ValidationError {
    scan(text.as_bytes(), limits).expect_err("the list is refused")
}

/// `n` copies of `one`, as the elements of a JSON array.
fn repeat(one: &str, n: usize) -> String {
    vec![one; n].join(",")
}

// spec: EXT-376, EXT-348, EXT-360
#[test]
fn ext_376_a_valid_page_passes_the_count_and_reads_back_the_same() {
    let mut page = DisplayPage { version: 1, id: "p".into(), name: "P".into(), size: [10.0, 10.0], background: None, layers: vec![crate::v1::DisplayLayer::new("l", "L")], items: Vec::new() };
    page.items.push(DisplayItem::new("a", "l", ItemKind::Shape, [0.0, 0.0, 1.0, 1.0]));
    let text = serde_json::to_string(&page).unwrap();
    scan(text.as_bytes(), &DisplayLimits::STANDARD).unwrap();
    assert_eq!(DisplayPage::parse(text.as_bytes()).unwrap(), page);
}

// spec: EXT-376, EXT-348, EXT-360
#[test]
fn ext_376_more_items_than_the_limit_are_refused_before_a_value_is_made() {
    // (the elements are not items: serde would refuse them with another message, so it is the count that spoke)
    let at = format!(r#"{{"items":[{}]}}"#, repeat("1", 3));
    scan(at.as_bytes(), &small()).unwrap();
    let over = format!(r#"{{"items":[{}]}}"#, repeat("1", 4));
    let why = refused(&over, &small());
    assert_eq!((why.field.as_str(), why.reason.as_str()), ("display.items", "has more than 3 entries"));
    // the same words as the check of the page, which says it for the same count
    assert_eq!(why, crate::validate::check_len("display.items", 4, 3).unwrap_err());
    // the key may be written with an escape
    let escaped = format!(r#"{{"items":[{}]}}"#, repeat("{}", 4));
    assert_eq!(refused(&escaped, &small()).field, "display.items");
    // an array that has this name somewhere else is not the items of the page
    let elsewhere = format!(r#"{{"unknown":{{"items":[{}]}}}}"#, repeat("1", 50));
    scan(elsewhere.as_bytes(), &small()).unwrap();
}

// spec: EXT-376, EXT-348, EXT-360
#[test]
fn ext_376_the_path_commands_of_all_paths_and_items_together_are_counted() {
    let path = |n: usize| format!(r#"{{"cmds":[{}]}}"#, repeat(r#""Z""#, n));
    let one_item = |paths: &[String]| format!(r#"{{"items":[{{"paths":[{}]}}]}}"#, paths.join(","));
    scan(one_item(&[path(4)]).as_bytes(), &small()).unwrap();
    assert_eq!(refused(&one_item(&[path(5)]), &small()).reason, "takes the page over 4 path commands");
    // many small paths count as well as one big one
    assert_eq!(refused(&one_item(&[path(2), path(2), path(1)]), &small()).field, "display_list");
    // and the count is the page's, over two items
    let two_items = format!(r#"{{"items":[{{"paths":[{}]}},{{"paths":[{}]}}]}}"#, path(3), path(2));
    assert_eq!(refused(&two_items, &small()).reason, "takes the page over 4 path commands");
    // a command may be an object with numbers: it is one command
    let objects = format!(r#"{{"items":[{{"paths":[{{"cmds":[{}]}}]}}]}}"#, repeat(r#"{"C":[1,2,3,4,5,6]}"#, 4));
    scan(objects.as_bytes(), &small()).unwrap();
}

// spec: EXT-376, EXT-348, EXT-360
#[test]
fn ext_376_an_item_has_at_most_a_thousand_of_each_part_and_a_stroke_at_most_sixteen_dashes() {
    let items = |key: &str, one: &str, n: usize| format!(r#"{{"items":[{{"{key}":[{}]}}]}}"#, repeat(one, n));
    let all = DisplayLimits::STANDARD;
    for (key, one) in [("paths", "{}"), ("texts", "{}"), ("ports", "{}")] {
        scan(items(key, one, 1000).as_bytes(), &all).unwrap();
        assert!(refused(&items(key, one, 1001), &all).reason.contains("more than 1000"), "{key}");
    }
    let runs = |n: usize| format!(r#"{{"items":[{{"texts":[{{"runs":[{}]}}]}}]}}"#, repeat("{}", n));
    scan(runs(1000).as_bytes(), &all).unwrap();
    assert!(refused(&runs(1001), &all).reason.contains("more than 1000"));
    let waypoints = |n: usize| format!(r#"{{"items":[{{"edge":{{"waypoints":[{}]}}}}]}}"#, repeat("[1,2]", n));
    scan(waypoints(1000).as_bytes(), &all).unwrap();
    assert!(refused(&waypoints(1001), &all).reason.contains("more than 1000"));
    // (the numbers of one waypoint are not parts)
    let dash = |n: usize| format!(r#"{{"items":[{{"paths":[{{"stroke":{{"dash":[{}]}}}}]}}]}}"#, repeat("1", n));
    scan(dash(16).as_bytes(), &all).unwrap();
    assert!(refused(&dash(17), &all).reason.contains("dash of more than 16"));
    let layers = |n: usize| format!(r#"{{"layers":[{}]}}"#, repeat("{}", n));
    scan(layers(256).as_bytes(), &all).unwrap();
    assert_eq!(refused(&layers(257), &all).field, "display.layers");
}

// spec: EXT-376, EXT-348, EXT-360
#[test]
fn ext_376_the_parts_of_all_items_together_are_limited_to_a_million() {
    // 1,000 items with 1,000 texts each are a million parts; one more is too many, though no item has more than a thousand
    let item = format!(r#"{{"texts":[{}]}}"#, repeat("{}", 1000));
    let page = |n: usize| format!(r#"{{"items":[{}]}}"#, repeat(&item, n));
    scan(page(1000).as_bytes(), &DisplayLimits::STANDARD).unwrap();
    let over = format!(r#"{{"items":[{},{{"ports":[{{}}]}}]}}"#, repeat(&item, 1000));
    let why = refused(&over, &DisplayLimits::STANDARD);
    assert!(why.reason.contains("1000000"), "{why}");
    assert_eq!(MAX_DISPLAY_PARTS, 1_000_000);
}

// spec: EXT-376, EXT-348
#[test]
fn ext_376_a_paint_is_a_colour_or_an_object_of_strings_and_never_a_buffer_of_anything() {
    let all = DisplayLimits::STANDARD;
    let paths = |fill: &str| format!(r#"{{"items":[{{"paths":[{{"cmds":[],"fill":{fill}}}]}}]}}"#);
    for ok in [r##""#ffffff""##, r#""surface""#, "null", r##"{"color":"#000","to":"#fff","direction":"vertical"}"##] {
        scan(paths(ok).as_bytes(), &all).unwrap();
    }
    for bad in [format!("[{}]", repeat("[1]", 50)), r##"{"color":["#000"]}"##.to_string(), r#"{"color":{"a":1}}"#.to_string()] {
        assert!(refused(&paths(&bad), &all).reason.contains("not a colour or a gradient"), "{bad}");
    }
    let many_keys = format!("{{{}}}", (0..40).map(|i| format!(r#""k{i}":"x""#)).collect::<Vec<_>>().join(","));
    assert!(refused(&paths(&many_keys), &all).reason.contains("more keys"));
    // every place of a paint: the page, a stroke, a text's ground and a run
    for text in [r#"{"background":[1]}"#, r#"{"items":[{"paths":[{"stroke":{"paint":[1]}}]}]}"#, r#"{"items":[{"texts":[{"background":[1]}]}]}"#, r#"{"items":[{"texts":[{"runs":[{"paint":[1]}]}]}]}"#] {
        assert!(refused(text, &all).reason.contains("not a colour"), "{text}");
    }
    // an unknown field may hold anything: serde skips it without a value
    scan(format!(r#"{{"x":[{}],"items":[]}}"#, repeat("[[1]]", 5000)).as_bytes(), &small()).unwrap();
}

// spec: EXT-376, EXT-348
#[test]
fn ext_376_brackets_nested_too_deep_are_refused_and_bytes_that_are_no_list_do_not_panic() {
    let deep = format!(r#"{{"x":{}"#, "[".repeat(10_000));
    assert!(refused(&deep, &DisplayLimits::STANDARD).reason.contains("nested too deep"));
    for odd in ["", "}{][\"", "{\"items\":[", "\"\\", "{\"a\":\"b\\\"c\",\"items\":[1,2]}", "[,,,]", "{:}"] {
        let _ = scan(odd.as_bytes(), &small());
    }
    // an escaped quote does not end a string, so a bracket inside one is no bracket
    scan(br#"{"name":"a\"[[[[[[ ]]]","items":[1]}"#, &small()).unwrap();
}

// spec: EXT-376, EXT-348, EXT-360
#[test]
fn ext_376_parse_refuses_a_list_over_a_limit_with_the_count_and_a_list_at_the_limit_is_read() {
    let limits = DisplayLimits { items: 2, ..DisplayLimits::STANDARD };
    let item = |id: &str| serde_json::to_string(&DisplayItem::new(id, "l", ItemKind::Shape, [0.0, 0.0, 1.0, 1.0])).unwrap();
    let page = |items: &[String]| format!(r#"{{"version":1,"id":"p","name":"P","size":[10,10],"layers":[{{"id":"l","name":"L"}}],"items":[{}]}}"#, items.join(","));
    let two = page(&[item("a"), item("b")]);
    assert_eq!(DisplayPage::parse_with(two.as_bytes(), &limits).unwrap().items.len(), 2);
    let three = page(&[item("a"), item("b"), item("c")]);
    assert_eq!(DisplayPage::parse_with(three.as_bytes(), &limits).unwrap_err().field, "display.items");
    // the standard limits are the ones of EXT-360
    assert_eq!(DisplayPage::parse(three.as_bytes()).unwrap().items.len(), 3);
}

// spec: EXT-376, EXT-348
#[test]
fn ext_376_a_struct_written_as_an_array_is_refused_wherever_an_object_is_expected() {
    let all = DisplayLimits::STANDARD;
    // serde reads a struct from an array of its fields too, and the fields hold the vectors that are counted: none of these may get past the scan
    for text in [
        r#"["x"]"#,
        r#"{"items":[["x"]]}"#,
        r#"{"items":[{"paths":[["x"]]}]}"#,
        r#"{"items":[{"texts":[["x"]]}]}"#,
        r#"{"items":[{"texts":[{"runs":[["x"]]}]}]}"#,
        r#"{"items":[{"edge":["x"]}]}"#,
        r#"{"items":[{"paths":[{"stroke":["x"]}]}]}"#,
        r#"{"layers":[["l","L"]]}"#,
        r#"{"items":[{"ports":[["p"]]}]}"#,
        r#"{"items":[{"picture":["f"]}]}"#,
        r#"{"items":[{"edge":{"from":["a"]}}]}"#,
        r#"{"items":[{"edge":{"to":["a"]}}]}"#,
    ] {
        assert!(refused(text, &all).reason.contains("written as an array"), "{text}");
    }
    // the same parts as objects, and a field that is an array by its type, are fine
    scan(br#"{"layers":[{"id":"l"}],"items":[{"ports":[{"id":"p","pos":[0,0]}],"picture":{"file":"f"},"edge":{"from":{"item":"a"},"waypoints":[[1,2]]},"bounds":[0,0,1,1]}]}"#, &all).unwrap();
    // a hostile page of arrays of tiny commands is refused at its first bracket and not counted in memory
    let hostile = format!(r#"[[],[],[[{}]]]"#, repeat(r#""Z""#, 1000));
    assert!(refused(&hostile, &all).reason.contains("written as an array"));
}
