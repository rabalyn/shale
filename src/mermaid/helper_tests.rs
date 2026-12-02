use super::*;
use crate::mermaid::paint::Item;

fn req(text: &str) -> Request {
    Request { text: text.to_string(), colors: Colors::light() }
}

fn failed(text: &str) -> String {
    match layout(&req(text)) {
        Response::Failed(why) => why,
        Response::Drawn(_) => panic!("drawn: {text}"),
    }
}

// spec: MERM-019, MERM-005
#[test]
fn merm_019_a_flowchart_is_laid_out_into_a_paint_list_with_its_labels() {
    let Response::Drawn(list) = layout(&req("flowchart LR\n  A[Start] -->|go| B{Choice}\n  B --> C(End)\n")) else { panic!("drawn") };
    let texts = list.texts();
    for label in ["Start", "go", "Choice", "End"] {
        assert!(texts.contains(&label), "{label} in {texts:?}");
    }
    assert!(list.width > 50.0 && list.height > 20.0);
    assert!(list.items.iter().any(|i| matches!(i, Item::Polygon { points, .. } if points.len() == 4)), "the diamond of the decision");
}

// spec: MERM-019
#[test]
fn merm_019_a_syntax_error_and_an_empty_diagram_are_failures_with_a_line() {
    assert!(failed("flowchart TD\n  A --> \n  [[[").contains("syntax error") || failed("flowchart TD\n  A --> \n  [[[").contains("empty"));
    let why = failed("");
    assert!(why.contains("syntax error") || why.contains("empty"), "{why}");
    assert!(failed("flowchart TD\n").contains("empty") || failed("flowchart TD\n").contains("syntax"), "{}", failed("flowchart TD\n"));
}

// spec: MERM-019
#[test]
fn merm_019_an_unknown_kind_of_diagram_is_a_failure_not_a_guess() {
    let why = failed("notADiagram\n  A --> B\n");
    assert!(why.contains("syntax error") || why.contains("does not draw"), "{why}");
}

// spec: MERM-018
#[test]
fn merm_018_a_diagram_over_a_limit_is_refused_before_the_layout() {
    let mut text = String::from("flowchart TD\n");
    for n in 0..=limits::MAX_GRAPH_NODES {
        text.push_str(&format!("N{n}\n"));
    }
    let why = failed(&text);
    assert!(why.contains("nodes") && why.contains("up to"), "{why}");
}

// spec: MERM-020
#[test]
fn merm_020_a_gap_of_the_crate_is_refused_with_its_line() {
    assert!(failed("sequenceDiagram\nA-xB: lost\n").contains("-x"));
    assert!(failed("flowchart TD\nA --> B\nB ~~~ C\n").contains("~~~"));
    assert!(failed("classDiagram\nclass A {\n<<interface>>\n}\n").contains("<<"));
}

// spec: MERM-019
#[test]
fn merm_019_the_mode_reads_a_request_and_writes_a_response_and_an_unreadable_request_is_an_answer_too() {
    let request = serde_json::to_vec(&req("flowchart TD\n  A --> B\n")).unwrap();
    let mut out = Vec::new();
    assert_eq!(run_with(&request[..], &mut out), 0);
    assert!(matches!(serde_json::from_slice::<Response>(&out), Ok(Response::Drawn(_))));
    let mut out = Vec::new();
    assert_eq!(run_with(&b"not json"[..], &mut out), 0);
    let Ok(Response::Failed(why)) = serde_json::from_slice::<Response>(&out) else { panic!("failed answer") };
    assert!(why.contains("not readable"), "{why}");
}

// spec: MERM-019
#[test]
fn merm_019_the_mode_is_asked_for_by_exactly_one_argument() {
    assert!(requested(&["--mermaid-layout".to_string()]));
    assert!(!requested(&[]));
    assert!(!requested(&["--mermaid-layout".to_string(), "x".to_string()]));
    assert!(!requested(&["--vault".to_string()]));
}

// spec: MERM-004
#[test]
fn merm_004_a_link_or_a_click_of_a_diagram_is_text_and_never_a_paint_item() {
    let Response::Drawn(list) = layout(&req("flowchart TD\n  A[Go] --> B\n  click A href \"https://example.invalid/x\"\n  click B call alert()\n")) else { panic!("drawn") };
    let json = serde_json::to_string(&list).unwrap();
    assert!(!json.contains("example.invalid") && !json.contains("alert"), "no link, no script reaches the list");
}
