use super::*;

/// A fixed-pitch measure: 6 units per character at size 10.
fn measure(s: &str, size: f32) -> f32 {
    s.chars().count() as f32 * size * 0.6
}

// spec: MERM-010
#[test]
fn merm_010_a_label_that_fits_or_has_no_clip_is_left_alone() {
    assert_eq!(fit_text(measure, "Short", 10.0, Some(100.0)), ("Short".to_string(), 10.0));
    assert_eq!(fit_text(measure, "Whatever length it has", 10.0, None), ("Whatever length it has".to_string(), 10.0));
}

// spec: MERM-010
#[test]
fn merm_010_a_label_a_little_too_wide_is_made_smaller_and_one_far_too_wide_is_cut() {
    // 10 chars at size 10 are 60 wide: a clip of 50 shrinks it to fit
    let (text, size) = fit_text(measure, "0123456789", 10.0, Some(50.0));
    assert_eq!(text, "0123456789");
    assert!((size - 8.333).abs() < 0.01, "{size}");
    // far too wide: down to 60 % of the size and then cut with an ellipsis that fits
    let (text, size) = fit_text(measure, &"x".repeat(100), 10.0, Some(50.0));
    assert!((size - 6.0).abs() < 1e-4, "{size}");
    assert!(text.ends_with('…') && measure(&text, size) <= 50.0, "{text}");
    // a text of 64 KiB is cut at once, not a character at a time
    let (text, _) = fit_text(measure, &"y".repeat(60_000), 10.0, Some(50.0));
    assert!(text.chars().count() < 20, "{text}");
}

// spec: MERM-014
#[test]
fn merm_014_the_file_name_is_stable_and_follows_the_text() {
    let a = file_name("flowchart TD\nA-->B");
    assert_eq!(a, file_name("flowchart TD\nA-->B"), "the same text, the same name");
    assert_ne!(a, file_name("flowchart TD\nA-->C"));
    assert_ne!(a, file_name("%%{init: {\"theme\": \"dark\"}}%%\nflowchart TD\nA-->B"), "the init directive is in the text");
    assert!(a.starts_with("diagram-") && a.ends_with(".svg") && a.len() == "diagram-".len() + 16 + ".svg".len(), "{a}");
    assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.'), "a name every system accepts: {a}");
}

// spec: MERM-010
#[test]
fn merm_010_a_diagram_is_laid_out_in_the_light_colours_and_a_failure_is_its_line() {
    let _in_process = InProcess::on();
    let list = draw("flowchart TD\nA[Start] --> B[End]").expect("drawn");
    assert!(list.texts().contains(&"Start"));
    let fills: Vec<_> = list.items.iter().filter_map(|i| if let crate::mermaid::paint::Item::Rect { fill, .. } = i { *fill } else { None }).collect();
    assert!(fills.contains(&Colors::light().node_fill), "the light colours of the paper: {fills:?}");
    let why = draw("sequenceDiagram\nA-xB: hi").expect_err("a gap of the crate");
    assert!(!why.is_empty());
    assert!(draw("not a diagram at all").is_err());
}
