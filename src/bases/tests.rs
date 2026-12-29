#![cfg(test)]

use super::read::{read, MAX_BYTES, MAX_DEPTH, MAX_FILTER_DEPTH, MAX_NODES, MAX_VIEWS};
use super::*;

/// A base as the syntax page of Obsidian's help shows one.
const SAMPLE: &str = r#"
filters:
  and:
    - file.hasTag("project")
    - 'status != "done"'
formulas:
  total: price * quantity
properties:
  status:
    displayName: State
  formula.total:
    displayName: Total
summaries:
  Cheap: values.filter(value < 5).length
views:
  - type: table
    name: Open projects
    limit: 10
    groupBy:
      property: status
      direction: DESC
    filters:
      or:
        - file.inFolder("Work")
        - file.hasTag("home")
    order:
      - file.name
      - status
      - formula.total
    sort:
      - property: file.mtime
        direction: DESC
      - property: status
    summaries:
      formula.total: Sum
  - type: cards
    image: note.cover
    cardSize: 240
  - type: map
"#;

// spec: QUERY-044
#[test]
fn query_044_a_base_is_read_into_filters_formulas_properties_and_views() {
    let base = read(SAMPLE).expect("a base");
    assert_eq!(base.filters, Some(Filter::And(vec![Filter::Expr("file.hasTag(\"project\")".into()), Filter::Expr("status != \"done\"".into())])));
    assert_eq!(base.formulas, vec![("total".to_string(), "price * quantity".to_string())]);
    assert_eq!(base.properties.get("status").map(String::as_str), Some("State"));
    assert_eq!(base.header("status"), "State");
    assert_eq!(base.header("note.status"), "State");
    assert_eq!(base.header("formula.total"), "Total");
    assert_eq!(base.header("file.mtime"), "mtime");
    assert_eq!(base.header("due"), "due");
    assert_eq!(base.summaries.len(), 1);
    assert_eq!(base.views.len(), 3);
    let v = &base.views[0];
    assert_eq!((v.kind.as_str(), v.name.as_str(), v.limit), ("table", "Open projects", Some(10)));
    assert_eq!(v.order, vec!["file.name", "status", "formula.total"]);
    assert_eq!(v.sort, vec![Sort { property: "file.mtime".into(), descending: true }, Sort { property: "status".into(), descending: false }]);
    assert_eq!(v.group_by, Some(GroupBy { property: "status".into(), descending: true, order: None }));
    assert_eq!(v.summaries, vec![("formula.total".to_string(), "Sum".to_string())]);
    assert!(matches!(v.filters, Some(Filter::Or(_))));
    let cards = &base.views[1];
    assert_eq!((cards.kind.as_str(), cards.image.as_deref(), cards.card_size), ("cards", Some("note.cover"), Some(240.0)));
    assert_eq!(base.views[1].title(1), "Cards 2", "a view without a name is called by its type");
    assert_eq!(base.find_view(None), Some(0));
    assert_eq!(base.find_view(Some("open PROJECTS")), Some(0));
    assert_eq!(base.find_view(Some("Cards 2")), Some(1));
    assert_eq!(base.find_view(Some("nope")), None);
}

// spec: QUERY-044
#[test]
fn query_044_an_empty_base_has_no_views_and_a_bad_one_says_why() {
    assert_eq!(read("").expect("empty"), Base::default());
    assert_eq!(read("views:\n").expect("no views").views.len(), 0);
    assert!(read("- a\n- b").unwrap_err().contains("map"));
    assert!(read("views: 3").unwrap_err().contains("list of views"));
    assert!(read("views:\n  - 3").unwrap_err().contains("View 1"));
    assert!(read("filters:\n  maybe:\n    - a").unwrap_err().contains("maybe"));
    assert!(read("filters:\n  and: x").unwrap_err().contains("list of filters"));
    assert!(read("filters:\n  and: []\n  or: []").unwrap_err().contains("one of"));
    assert!(read("a: [").unwrap_err().contains("YAML"));
    assert!(read("formulas: 3").unwrap_err().contains("formulas"));
}

// spec: QUERY-044
#[test]
fn query_044_a_file_over_the_size_limit_is_refused() {
    let big = format!("# {}\n", "x".repeat(MAX_BYTES));
    assert!(read(&big).unwrap_err().contains("larger"));
    assert!(read(&big[..MAX_BYTES]).is_ok());
}

// spec: QUERY-044
#[test]
fn query_044_a_file_over_the_depth_limit_is_refused() {
    let deep = format!("{}1{}", "[".repeat(MAX_DEPTH + 2), "]".repeat(MAX_DEPTH + 2));
    assert!(read(&format!("views: {deep}")).unwrap_err().contains("deeper"));
    let flow = |n: usize| format!("filters: {}\"x\"{}", "{and: [".repeat(n), "]}".repeat(n));
    assert!(read(&flow(5)).is_ok());
    assert!(read(&flow(MAX_FILTER_DEPTH + 1)).is_err());
}

// spec: QUERY-044
#[test]
fn query_044_a_file_over_the_entry_and_view_limits_is_refused() {
    let many = format!("views: [{}]", vec!["1"; MAX_NODES + 1].join(","));
    assert!(read(&many).unwrap_err().contains("entries"));
    let views = |n: usize| format!("views:\n{}", "  - type: table\n".repeat(n));
    assert_eq!(read(&views(MAX_VIEWS)).expect("at the limit").views.len(), MAX_VIEWS);
    assert!(read(&views(MAX_VIEWS + 1)).unwrap_err().contains("more than"));
}

// spec: QUERY-044
#[test]
fn query_044_aliases_that_multiply_are_refused_and_end() {
    // a "billion laughs" file: every level holds the one before ten times
    let mut text = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
    for i in 1..12 {
        text.push_str(&format!("a{i}: &a{i} [{}]\n", vec![format!("*a{}", i - 1); 10].join(", ")));
    }
    assert!(read(&text).unwrap_err().contains("alias"), "an alias is refused before the text is parsed");
}

// spec: QUERY-044, SEC-059
#[test]
fn sec_059_an_alias_is_refused_wherever_it_starts_a_node_and_a_star_in_a_text_is_not_one() {
    for alias in
        ["a: &x 1\nb: *x\n", "a: &x 1\nb: [*x]\n", "a: &x 1\nb: {k: *x}\n", "a: &x 1\nb:\n  - *x\n", "a: &x 1\nb:\n  *x\n", "a: &x [1]\nb: [1, *x]\n", "a: &x {k: 1}\n<<: *x\n", "a: &x 1\r\nb: *x\r\n", "x: |\n  \"text\ny: &a 1\nz: *a\n"]
    {
        assert!(read(alias).unwrap_err().contains("alias"), "{alias:?}");
    }
    // a star in a text: a formula, a quoted text, a comment, a word with a star in it
    let texts = "formulas:\n  total: price * quantity\n  glued: a*b\n  double: \"a *b\"\n  single: 'it''s *x'\n  note: text # *comment\nproperties: {}\nextra: [\"*x\", '*y']\n# *comment\n";
    assert!(read(texts).is_ok(), "{:?}", read(texts).err());
}

// spec: QUERY-044, BUILD-066
#[test]
fn query_044_the_base_of_the_user_guide_is_read() {
    let guide = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs").join("userguide").join("Bases.md")).unwrap();
    let start = guide.find("```base\n").expect("the example of the guide") + "```base\n".len();
    let end = start + guide[start..].find("\n```").expect("the end of the example");
    let base = read(&guide[start..end]).unwrap();
    assert!(base.filters.is_some());
    assert_eq!(base.views.len(), 1);
    assert_eq!((base.views[0].kind.as_str(), base.views[0].name.as_str()), ("table", "Projects"));
    assert_eq!(base.views[0].order, ["file.name", "status"]);
}

// spec: QUERY-044, BUILD-066
#[test]
fn query_044_a_nul_byte_and_a_second_document_are_not_a_base() {
    assert!(read("views:\n  - type: table\0\n").unwrap_err().contains("not valid YAML"));
    assert!(read("views: []\n---\nviews: []\n").unwrap_err().contains("more than one document"));
}

mod property {
    use super::*;
    use crate::property_test_support;
    use proptest::prelude::*;

    /// Pieces of a base in any order, and anything else.
    fn base_text() -> impl Strategy<Value = String> {
        let piece = prop_oneof![
            3 => Just("filters:\n".to_string()),
            3 => Just("views:\n".to_string()),
            3 => Just("  - type: table\n".to_string()),
            2 => Just("    name: x\n".to_string()),
            2 => Just("    order:\n      - file.name\n".to_string()),
            2 => Just("    sort:\n      - property: a\n        direction: DESC\n".to_string()),
            2 => Just("  and:\n    - 'a == 1'\n".to_string()),
            1 => Just("  or: [\n".to_string()),
            1 => Just("&a ".to_string()),
            1 => Just("*a".to_string()),
            1 => Just("{{{[[[".to_string()),
            1 => Just("\t".to_string()),
            2 => "[a-z:\\- ]{0,12}\n",
            1 => "\\PC{0,20}",
        ];
        prop::collection::vec(piece, 0..24).prop_map(|p| p.concat())
    }

    proptest! {
        #![proptest_config(property_test_support::config())]
        // spec: QUERY-011, QUERY-044
        #[test]
        fn query_011_any_text_is_refused_or_read_within_the_limits_and_nothing_panics(text in base_text()) {
            if let Ok(base) = read(&text) {
                prop_assert!(base.views.len() <= MAX_VIEWS);
                for i in 0..base.views.len() {
                    // the plan of every view is made, whatever its filters say
                    let plan = plan::plan(&base, i).expect("a plan");
                    prop_assert!(!plan.query.is_empty());
                }
            }
        }
    }
}
