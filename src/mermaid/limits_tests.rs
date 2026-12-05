use super::*;
use mermaid_rs_renderer::parse_mermaid_strict;

fn graph(text: &str) -> Graph {
    parse_mermaid_strict(text).expect("parses").graph
}

fn chain(nodes: usize) -> String {
    let mut s = String::from("flowchart TD\n");
    for n in 1..nodes {
        s.push_str(&format!("N{n} --> N{}\n", n + 1));
    }
    s
}

// spec: MERM-018
#[test]
fn merm_018_a_flowchart_up_to_the_node_limit_is_drawn_and_one_more_is_refused_with_the_numbers() {
    assert_eq!(check(&graph(&chain(MAX_GRAPH_NODES.min(MAX_GRAPH_EDGES + 1)))), Ok(()));
    let many = graph(&chain(MAX_GRAPH_NODES + 1));
    let why = check(&many).unwrap_err();
    assert!(why.contains(&format!("{} nodes", MAX_GRAPH_NODES + 1)) && why.contains(&format!("up to {MAX_GRAPH_NODES}")), "{why}");
}

// spec: MERM-018
#[test]
fn merm_018_the_edge_limit_stops_a_diagram_with_few_nodes_and_many_links() {
    let mut s = String::from("flowchart TD\n");
    for a in 0..16 {
        for b in 0..16 {
            if a != b {
                s.push_str(&format!("N{a} --> N{b}\n"));
            }
        }
    }
    let g = graph(&s);
    assert!(g.nodes.len() < MAX_GRAPH_NODES);
    let why = check(&g).unwrap_err();
    assert!(why.contains("240 edges") && why.contains(&format!("up to {MAX_GRAPH_EDGES}")), "{why}");
}

// spec: MERM-018
#[test]
fn merm_018_a_sequence_diagram_may_have_more_messages_than_a_flowchart_has_edges() {
    let mut s = String::from("sequenceDiagram\n");
    for n in 0..(MAX_GRAPH_EDGES + 50) {
        s.push_str(&format!("A->>B: m{n}\n"));
    }
    assert_eq!(check(&graph(&s)), Ok(()));
    s.push_str(&"A->>B: more\n".repeat(MAX_MESSAGES));
    assert!(check(&graph(&s)).unwrap_err().contains("messages"));
}

// spec: MERM-018
#[test]
fn merm_018_a_pie_chart_is_limited_by_its_slices() {
    let mut s = String::from("pie\n");
    for n in 0..=MAX_SLICES {
        s.push_str(&format!("\"s{n}\" : 1\n"));
    }
    assert!(check(&graph(&s)).unwrap_err().contains("slices"));
    assert_eq!(check(&graph("pie\n\"a\" : 1\n\"b\" : 2\n")), Ok(()));
}

// spec: MERM-018
#[test]
fn merm_018_a_text_over_the_size_limit_is_refused_before_it_is_parsed() {
    assert_eq!(check_text("flowchart TD\nA-->B"), Ok(()));
    let why = check_text(&"x".repeat(MAX_TEXT_BYTES + 1)).unwrap_err();
    assert!(why.contains("KiB"), "{why}");
}

// spec: MERM-002
#[test]
fn merm_002_a_diagram_type_outside_the_first_scope_is_not_drawn() {
    let why = check(&graph("gantt\n title t\n section a\n t1 :a1, 2024-01-01, 3d\n")).unwrap_err();
    assert!(why.contains("does not draw this kind"), "{why}");
}

// spec: MERM-019
#[test]
fn merm_019_a_diagram_with_nothing_in_it_is_empty() {
    assert!(is_empty(&Graph::new()));
    assert!(!is_empty(&graph("flowchart TD\nA-->B")));
}
