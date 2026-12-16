//! What a view of a base lists: filters run per note, formulas, groups, summaries and covers
//! (QUERY-044, QUERY-047, QUERY-048). The cells of a view as the entries make them, without a window.

use super::plan::plan;
use super::read::read;
use crate::query_block::entries::{arrange_base, Cover, Listed};
use crate::vault::Vault;
use std::path::{Path, PathBuf};

const NOTES: [(&str, &str); 5] = [
    ("Host.md", "# Host\n"),
    ("Apple.md", "---\nkind: fruit\nprice: 3\nqty: 2\ndue: 2026-12-05\ncover: pic.png\n---\n"),
    ("Banana.md", "---\nkind: fruit\nprice: 5\nqty: 4\ncover: \"[[pic.png]]\"\n---\n"),
    ("Carrot.md", "---\nkind: veg\nprice: 1\nqty: 10\ncover: https://example.com/c.png\n---\n"),
    ("Dill.md", "---\nprice: 2\n---\n"),
];

fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("bases-view-{tag}"));
    for (n, t) in NOTES {
        crate::fsutil::write_atomic(&d.join(n), t.as_bytes()).unwrap();
    }
    crate::fsutil::write_atomic(&d.join("pic.png"), b"not really a png").unwrap();
    (Vault::open(&d).unwrap(), d)
}

fn all() -> Vec<PathBuf> {
    ["Apple.md", "Banana.md", "Carrot.md", "Dill.md"].iter().map(PathBuf::from).collect()
}

fn list(v: &Vault, yaml: &str) -> Listed {
    let base = read(yaml).expect("a base");
    let plan = plan(&base, 0).expect("a plan");
    arrange_base(v, Path::new("Host.md"), &all(), &plan, false, crate::markdown::export_scope::Scope::All)
}

fn titles(l: &Listed) -> Vec<&str> {
    l.entries.iter().map(|e| e.title.as_str()).collect()
}

// spec: QUERY-044, QUERY-048
#[test]
fn query_048_a_filter_the_query_cannot_say_is_run_on_each_note() {
    let (v, _d) = vault("residual");
    let l = list(&v, "filters: 'price * qty > 8'\nviews:\n  - type: table\n    order: [file.name, price]\n");
    assert_eq!(titles(&l), ["Banana", "Carrot"], "price * qty: 6, 20, 10 (Dill has no qty: null)");
    // an error in a note is no match, not a failure of the table
    let l = list(&v, "filters: 'kind.upper() == \"FRUIT\"'\nviews:\n  - type: table\n");
    assert_eq!(titles(&l), ["Apple", "Banana"]);
    let l = list(&v, "filters:\n  or:\n    - 'price * 1 > 4'\n    - 'kind.upper() == \"VEG\" && qty > 5'\nviews:\n  - type: table\n");
    assert_eq!(titles(&l), ["Banana", "Carrot"]);
}

// spec: QUERY-048
#[test]
fn query_048_a_formula_is_a_column_and_a_failing_one_is_an_error_cell() {
    let (v, _d) = vault("formula");
    let l = list(
        &v,
        "formulas:\n  total: price * qty\n  bad: nope(price)\n  late: due < today()\nviews:\n  - type: table\n    order: [file.name, formula.total, formula.bad]\n    sort:\n      - property: formula.total\n        direction: DESC\n",
    );
    assert_eq!(titles(&l), ["Banana", "Carrot", "Apple", "Dill"], "sorted by the formula's value, the empty last");
    assert_eq!(l.entries[0].cells, ["20", ""]);
    assert_eq!(l.entries[2].cells[0], "6");
    assert!(l.entries[0].cell_errors[1].as_ref().is_some_and(|e| e.contains("nope")), "{:?}", l.entries[0].cell_errors);
    assert_eq!(l.entries[0].cell_errors[0], None, "the other cells of the row are drawn");
}

// spec: QUERY-047
#[test]
fn query_047_groups_are_in_the_direction_of_the_view_and_in_the_order_the_file_names() {
    let (v, _d) = vault("groups");
    let by = |extra: &str| list(&v, &format!("views:\n  - type: table\n    order: [file.name]\n    groupBy:\n      property: kind\n      direction: {extra}\n"));
    let l = by("ASC");
    assert_eq!(titles(&l), ["Apple", "Banana", "Carrot", "Dill"]);
    assert_eq!(l.entries.iter().map(|e| e.group.clone().unwrap()).collect::<Vec<_>>(), ["fruit", "fruit", "veg", ""], "the notes with no value come last");
    let l = by("DESC");
    assert_eq!(titles(&l), ["Carrot", "Apple", "Banana", "Dill"]);
    // groupOrder: only the groups listed are shown, null stands for no value
    let l = list(&v, "views:\n  - type: table\n    groupBy:\n      property: kind\n      direction: ASC\n    groupOrder:\n      - veg\n      - null\n");
    assert_eq!(titles(&l), ["Carrot", "Dill"]);
}

// spec: QUERY-047
#[test]
fn query_047_summaries_are_over_every_note_the_filters_leave_and_the_limit_cuts_only_the_rows() {
    let (v, _d) = vault("sums");
    let l = list(&v, "summaries:\n  mean2: 'values.mean().round(2)'\nviews:\n  - type: table\n    limit: 2\n    order: [file.name, price, qty, kind]\n    summaries:\n      price: Sum\n      note.qty: mean2\n      kind: Filled\n");
    assert_eq!(l.entries.len(), 2);
    assert_eq!(l.more, 2);
    assert_eq!(l.summaries, ["11", "5.33", "3"]);
    let l = list(&v, "views:\n  - type: table\n    order: [file.name, price]\n");
    assert!(l.summaries.is_empty());
}

// spec: QUERY-047
#[test]
fn query_047_a_cards_view_has_covers_from_the_vault_and_from_the_web() {
    let (v, d) = vault("cards");
    let l = list(&v, "views:\n  - type: cards\n    image: cover\n    order: [file.name, price]\n");
    assert!(l.cards);
    let cover = |name: &str| l.entries.iter().find(|e| e.title == name).and_then(|e| e.cover.clone());
    assert_eq!(cover("Apple"), Some(Cover::Local(v.abs(Path::new("pic.png")))));
    assert_eq!(cover("Banana"), Some(Cover::Local(v.abs(Path::new("pic.png")))), "an embed-style link names the picture too");
    assert_eq!(cover("Carrot"), Some(Cover::Web("https://example.com/c.png".into())));
    assert_eq!(cover("Dill"), None);
    drop(d);
    // a table has no covers
    let (v, _d) = vault("cards-table");
    let l = list(&v, "views:\n  - type: table\n    image: cover\n");
    assert!(l.entries.iter().all(|e| e.cover.is_none()) && !l.cards);
}
