use super::*;

// spec: MERM-020
#[test]
fn merm_020_each_lost_sequence_message_arrow_is_found() {
    for arrow in ["-x", "--x", "-)", "--)"] {
        let text = format!("sequenceDiagram\n    Alice->>Bob: hello\n    Bob{arrow}Alice: lost\n");
        assert_eq!(find(&text), Some(Gap::SequenceMessage), "{arrow}");
    }
}

// spec: MERM-020
#[test]
fn merm_020_the_ordinary_sequence_arrows_and_their_words_are_not_gaps() {
    let text = "sequenceDiagram\n    participant A as Max-x\n    actor B\n    A->>B: hi\n    A-->>B: back\n    A->B: line\n    A-->B: dotted\n    Note over A,B: use -x and --) in the text\n    alt x\n    B->>A: ok\n    end\n";
    assert_eq!(find(text), None);
    // a hyphen in the message text after the colon is not an arrow
    assert_eq!(find("sequenceDiagram\nA->>B: use A-xB here\n"), None);
}

// spec: MERM-020
#[test]
fn merm_020_an_invisible_link_of_a_flowchart_is_found_but_not_in_a_label_or_a_comment() {
    assert_eq!(find("flowchart TD\n  A --> B\n  B ~~~ C\n"), Some(Gap::InvisibleLink));
    assert_eq!(find("graph LR\nA ~~~ B\n"), Some(Gap::InvisibleLink));
    assert_eq!(find("flowchart TD\n  A[\"a ~~~ b\"] --> B\n"), None);
    assert_eq!(find("flowchart TD\n  %% B ~~~ C\n  A --> B\n"), None);
}

// spec: MERM-020
#[test]
fn merm_020_a_class_annotation_is_found() {
    assert_eq!(find("classDiagram\n  class Shape {\n    <<interface>>\n    +draw()\n  }\n"), Some(Gap::ClassAnnotation));
    assert_eq!(find("classDiagram\n  class Shape\n  <<abstract>> Shape\n"), Some(Gap::ClassAnnotation));
    assert_eq!(find("classDiagram\n  class Shape {\n    +List~int~ items\n  }\n"), None);
}

// spec: MERM-020
#[test]
fn merm_020_front_matter_init_directives_and_other_diagram_types_are_skipped() {
    let text = "---\ntitle: A ~~~ B\n---\n%%{init: {\"theme\": \"dark\"}}%%\nflowchart TD\n A --> B\n";
    assert_eq!(find(text), None);
    assert_eq!(find("%%{init: {\n \"theme\": \"dark\"\n}}%%\nflowchart TD\n A ~~~ B\n"), Some(Gap::InvisibleLink));
    assert_eq!(find("pie\n\"a ~~~ b\" : 1\n"), None);
    assert_eq!(find(""), None);
}

// spec: MERM-020
#[test]
fn merm_020_every_gap_has_a_line_that_names_it() {
    assert!(Gap::SequenceMessage.reason().contains("-x"));
    assert!(Gap::InvisibleLink.reason().contains("~~~"));
    assert!(Gap::ClassAnnotation.reason().contains("<<"));
}
