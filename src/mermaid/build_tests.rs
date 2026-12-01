use crate::mermaid::helper::{layout, Request, Response};
use crate::mermaid::paint::{Item, PaintList, Rgba};
use crate::mermaid::theme::Colors;

fn draw(text: &str) -> PaintList {
    match layout(&Request { text: text.to_string(), colors: Colors::light() }) {
        Response::Drawn(list) => list,
        Response::Failed(why) => panic!("not drawn ({why}): {text}"),
    }
}

fn count(list: &PaintList, f: impl Fn(&Item) -> bool) -> usize {
    list.items.iter().filter(|i| f(i)).count()
}

fn has_text(list: &PaintList, text: &str) -> bool {
    list.texts().contains(&text)
}

// spec: MERM-024
#[test]
fn merm_024_a_flowchart_has_a_box_for_each_node_an_arrow_for_each_edge_and_its_labels() {
    let list = draw("flowchart TD\n  A[Start] --> B(Round)\n  B --> C([Pill])\n  C -->|yes| D((Dot))\n");
    assert_eq!(count(&list, |i| matches!(i, Item::Rect { .. })), 3 + 1, "three boxes and the label's background");
    assert_eq!(count(&list, |i| matches!(i, Item::Ellipse { .. })), 1, "the circle");
    assert_eq!(count(&list, |i| matches!(i, Item::Line { .. })), 3, "one line for each edge");
    assert_eq!(count(&list, |i| matches!(i, Item::Polygon { points, .. } if points.len() == 3)), 3, "one arrowhead for each edge");
    for t in ["Start", "Round", "Pill", "yes", "Dot"] {
        assert!(has_text(&list, t), "{t}");
    }
    // every label is clipped to its box
    assert!(list.items.iter().all(|i| !matches!(i, Item::Text { clip: None, .. })));
}

// spec: MERM-024
#[test]
fn merm_024_the_node_shapes_of_a_flowchart_are_drawn_as_themselves() {
    let list = draw("flowchart LR\n  A{Dec} --> B[(Db)]\n  B --> C{{Hex}}\n  C --> D[/Para/]\n  D --> E[[Sub]]\n  E --> F>Flag]\n");
    let polygons: Vec<usize> = list.items.iter().filter_map(|i| if let Item::Polygon { points, .. } = i { Some(points.len()) } else { None }).collect();
    assert!(polygons.contains(&4), "diamond and parallelogram: {polygons:?}");
    assert!(polygons.contains(&6), "hexagon: {polygons:?}");
    assert!(polygons.contains(&5), "the flag: {polygons:?}");
    assert!(count(&list, |i| matches!(i, Item::Ellipse { .. })) >= 2, "the two ends of the cylinder");
}

// spec: MERM-024
#[test]
fn merm_024_a_subgraph_is_a_frame_with_its_title_around_its_nodes() {
    let list = draw("flowchart TD\n  subgraph Group[Backend]\n    A --> B\n  end\n  B --> C\n");
    assert!(has_text(&list, "Backend"));
    let frames: Vec<(f32, f32)> = list.items.iter().filter_map(|i| if let Item::Rect { w, h, radius, .. } = i { (*radius == 4.0).then_some((*w, *h)) } else { None }).collect();
    assert_eq!(frames.len(), 1, "{frames:?}");
}

// spec: MERM-006
#[test]
fn merm_006_classdef_style_and_linkstyle_colour_the_nodes_and_the_edge() {
    let list = draw("flowchart TD\n  A --> B\n  B --> C\n  classDef hot fill:#ff0000,stroke:#00ff00,color:#0000ff\n  class A hot\n  style B fill:#123456\n  linkStyle 0 stroke:#abcdef,stroke-width:4px\n");
    let fills: Vec<Option<Rgba>> = list.items.iter().filter_map(|i| if let Item::Rect { fill, radius, .. } = i { (*radius == 3.0).then_some(*fill) } else { None }).collect();
    assert!(fills.contains(&Some(Rgba::opaque(255, 0, 0))), "classDef: {fills:?}");
    assert!(fills.contains(&Some(Rgba::opaque(0x12, 0x34, 0x56))), "style: {fills:?}");
    assert!(list.items.iter().any(|i| matches!(i, Item::Line { stroke, .. } if stroke.color == Rgba::opaque(0xab, 0xcd, 0xef) && stroke.width == 4.0)), "linkStyle");
    assert!(list.items.iter().any(|i| matches!(i, Item::Text { color, text, .. } if text == "A" && *color == Rgba::opaque(0, 0, 255))), "the text colour of the class");
}

// spec: MERM-006
#[test]
fn merm_006_the_light_and_the_dark_theme_give_different_colours() {
    let text = "flowchart TD\n  A --> B\n";
    let light = draw(text);
    let Response::Drawn(dark) = layout(&Request { text: text.to_string(), colors: Colors::dark() }) else { panic!("drawn") };
    let fill = |l: &PaintList| l.items.iter().find_map(|i| if let Item::Rect { fill, .. } = i { *fill } else { None });
    assert_eq!(fill(&light), Some(Colors::light().node_fill));
    assert_eq!(fill(&dark), Some(Colors::dark().node_fill));
}

// spec: MERM-024
#[test]
fn merm_024_a_dotted_and_a_thick_edge_differ_from_a_solid_one() {
    let list = draw("flowchart LR\n  A --> B\n  B -.-> C\n  C ==> D\n");
    let lines: Vec<_> = list.items.iter().filter_map(|i| if let Item::Line { stroke, .. } = i { Some(*stroke) } else { None }).collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines.iter().filter(|s| s.dash.is_some()).count(), 1, "one dotted");
    assert!(lines.iter().any(|s| s.width > 2.5), "one thick");
}

// spec: MERM-024
#[test]
fn merm_024_a_state_diagram_has_its_start_and_end_marks_and_its_transition_labels() {
    let list = draw("stateDiagram-v2\n  [*] --> Idle\n  Idle --> Busy: go\n  Busy --> [*]\n");
    for t in ["Idle", "Busy", "go"] {
        assert!(has_text(&list, t), "{t}");
    }
    assert!(count(&list, |i| matches!(i, Item::Ellipse { fill: Some(_), .. })) >= 3, "the start dot and the end mark");
    assert!(count(&list, |i| matches!(i, Item::Line { .. })) >= 3);
}

// spec: MERM-024
#[test]
fn merm_024_a_pie_chart_has_a_sector_for_each_slice_its_percentages_and_a_legend() {
    let list = draw("pie title Pets\n  \"Dogs\" : 386\n  \"Cats\" : 85\n  \"Rats\" : 15\n");
    assert_eq!(count(&list, |i| matches!(i, Item::Sector { .. })), 3);
    for t in ["Pets", "Dogs", "Cats", "Rats", "79%"] {
        assert!(has_text(&list, t), "{t} in {:?}", list.texts());
    }
    // the slices have the Shale palette's colours, not the near white of the crate
    let fills: Vec<Option<Rgba>> = list.items.iter().filter_map(|i| if let Item::Sector { fill, .. } = i { Some(*fill) } else { None }).collect();
    assert_eq!(fills[0], crate::mermaid::theme::css_color(crate::mermaid::theme::PIE_LIGHT[0]));
    assert!(fills.iter().all(|f| f.is_some_and(|c| c.luma() < 0.9)));
    assert_ne!(fills[0], fills[1]);
}

// spec: MERM-024
#[test]
fn merm_024_a_sequence_diagram_has_lifelines_boxes_messages_and_arrowheads() {
    let list = draw("sequenceDiagram\n  participant A as Alice\n  participant B as Bob\n  A->>B: Hello\n  B-->>A: Hi\n  Note over A,B: a note\n");
    for t in ["Alice", "Bob", "Hello", "Hi", "a note"] {
        assert!(has_text(&list, t), "{t} in {:?}", list.texts());
    }
    let vertical = count(&list, |i| matches!(i, Item::Line { points, .. } if points.len() == 2 && (points[0][0] - points[1][0]).abs() < 0.01 && (points[0][1] - points[1][1]).abs() > 20.0));
    assert!(vertical >= 2, "a lifeline for each participant: {vertical}");
    assert_eq!(count(&list, |i| matches!(i, Item::Polygon { points, .. } if points.len() == 3)), 2, "an arrowhead for each message");
    assert_eq!(count(&list, |i| matches!(i, Item::Polygon { points, .. } if points.len() == 5)), 1, "the note with its folded corner");
    assert!(count(&list, |i| matches!(i, Item::Rect { radius, .. } if *radius == 3.0)) >= 4, "the boxes of the participants at the top and at the bottom");
}

// spec: MERM-024
#[test]
fn merm_024_a_sequence_frame_has_its_label_and_a_dashed_divider() {
    let list = draw("sequenceDiagram\n  A->>B: one\n  alt ok\n    B->>A: yes\n  else bad\n    B->>A: no\n  end\n");
    assert!(has_text(&list, "alt") || list.texts().iter().any(|t| t.contains("alt")), "{:?}", list.texts());
    assert!(list.items.iter().any(|i| matches!(i, Item::Line { stroke, .. } if stroke.dash == Some([3.0, 3.0]))), "the divider between the sections");
}

// spec: MERM-024
#[test]
fn merm_024_a_class_box_has_its_name_over_its_members_with_a_divider_between() {
    let list = draw("classDiagram\n  class Animal {\n    +String name\n    +eat() void\n  }\n  Animal <|-- Dog\n  Dog : +bark()\n");
    for t in ["Animal", "+String name", "+eat() void", "Dog", "+bark()"] {
        assert!(has_text(&list, t), "{t} in {:?}", list.texts());
    }
    let bold_header = list.items.iter().any(|i| matches!(i, Item::Text { text, bold: true, .. } if text == "Animal"));
    assert!(bold_header, "the name of the class is the header");
    assert!(count(&list, |i| matches!(i, Item::Line { points, .. } if points.len() == 2 && (points[0][1] - points[1][1]).abs() < 0.01 && points[1][0] - points[0][0] > 20.0)) >= 2, "a divider inside a class box");
    assert!(list.items.iter().any(|i| matches!(i, Item::Polygon { points, .. } if points.len() == 3)), "the hollow triangle of the inheritance");
}

// spec: MERM-024
#[test]
fn merm_024_an_er_entity_has_its_attributes_and_the_relation_its_crows_foot_and_label() {
    let list = draw("erDiagram\n  CUSTOMER ||--o{ ORDER : places\n  CUSTOMER {\n    string name PK\n    int age\n  }\n");
    for t in ["CUSTOMER", "ORDER", "places"] {
        assert!(has_text(&list, t), "{t} in {:?}", list.texts());
    }
    assert!(list.texts().iter().any(|t| t.contains("name")), "{:?}", list.texts());
    assert!(count(&list, |i| matches!(i, Item::Ellipse { .. })) >= 1, "the circle of `zero or many`");
    assert!(count(&list, |i| matches!(i, Item::Line { .. })) >= 4, "the relation and its marks");
}
