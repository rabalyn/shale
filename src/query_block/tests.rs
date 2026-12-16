//! The lines of a block, the entries it lists and what the exports write (QUERY-032…QUERY-037).

use super::entries::arrange;
use super::{find, Source, Spec, DEFAULT_COLUMNS, DEFAULT_LIMIT};
use crate::vault::Vault;
use std::path::{Path, PathBuf};

fn vault(tag: &str, notes: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("qblock-{tag}"));
    for (n, t) in notes {
        crate::fsutil::write_atomic(&d.join(n), t.as_bytes()).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

// spec: QUERY-032
#[test]
fn query_032_a_body_with_no_key_is_one_plain_query() {
    let spec = Spec::parse("status:done\ndue:>-30d\n").unwrap();
    assert_eq!(spec.source, Source::Query("status:done due:>-30d".into()));
    assert_eq!((spec.table, spec.limit, spec.sort), (false, DEFAULT_LIMIT, None));
    assert_eq!(spec.columns, DEFAULT_COLUMNS);
    assert!(Spec::parse("  \n\n").unwrap_err().contains("no query"));
}

// spec: QUERY-032
#[test]
fn query_032_the_lines_set_the_query_the_sort_the_form_the_columns_and_the_limit() {
    let spec = Spec::parse("query: status:done #todo\nsort: modified desc\nshow: Table\ncolumns: due, tags , owner\nlimit: 7\n").unwrap();
    assert_eq!(spec.source, Source::Query("status:done #todo".into()));
    assert_eq!(spec.sort.as_deref(), Some("modified desc"));
    assert!(spec.table);
    assert_eq!(spec.columns, ["due", "tags", "owner"]);
    assert_eq!(spec.limit, 7);
    // a blank line between them is nothing, and the keys are not case sensitive
    assert!(Spec::parse("Query: a\n\nLimit: 200\n").is_ok());
}

// spec: QUERY-032
#[test]
fn query_032_a_line_that_is_not_read_or_a_value_out_of_range_says_what_is_wrong() {
    assert!(Spec::parse("query: a\nwhat is this\n").unwrap_err().contains("Unknown line “what is this”"));
    assert!(Spec::parse("query: a\nshow: grid\n").unwrap_err().contains("not list or table"));
    for bad in ["0", "201", "many", "-1"] {
        assert!(Spec::parse(&format!("query: a\nlimit: {bad}")).unwrap_err().contains("1 to 200"), "{bad}");
    }
    assert!(Spec::parse("query: a\ncolumns: ,\n").unwrap_err().contains("names no property"));
    assert!(Spec::parse("query:\n").unwrap_err().contains("empty"));
    assert!(Spec::parse("sort: due\n").unwrap_err().contains("no query"));
}

// spec: QUERY-032, QUERY-050
#[test]
fn query_032_a_block_can_name_the_lane_of_a_board_and_not_both_that_and_a_query() {
    let spec = Spec::parse("board: [[Sprint]]\nlane: Doing\nshow: table\n").unwrap();
    assert_eq!(spec.source, Source::Lane { board: "Sprint".into(), lane: "Doing".into() });
    assert!(Spec::parse("board: Sprint\n").unwrap_err().contains("needs a board: and a lane:"));
    assert!(Spec::parse("lane: Doing\n").unwrap_err().contains("needs a board: and a lane:"));
    assert!(Spec::parse("board: S\nlane: D\nquery: a\n").unwrap_err().contains("not both"));
}

// spec: QUERY-032, QUERY-033
#[test]
fn query_033_the_blocks_of_a_note_are_found_by_their_fences_and_nothing_else_is() {
    let text = "intro\n\n```shale-query\nstatus:done\n```\n\n```rust\nfn x() {}\n```\n\n~~~ shale-query\nquery: a\nlimit: 3\n~~~\n\n```shale-query\nnever closed\n";
    let blocks = find(text);
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    assert_eq!(blocks[0].lines, 2..5);
    assert_eq!(blocks[0].spec.as_ref().unwrap().source, Source::Query("status:done".into()));
    assert_eq!(blocks[1].lines, 10..14);
    assert_eq!(blocks[1].spec.as_ref().unwrap().limit, 3);
    assert!(find("no block here\n").is_empty());
}

// spec: EDIT-189
#[test]
fn edit_189_a_query_or_base_fence_closes_at_a_fence_as_long_as_its_own() {
    let text = "````shale-query\nstatus:done\n```\nlimit: 3\n````\n\n~~~base\nviews:\n  - type: table\n~~~~\n![[Tasks.base]]\n";
    let blocks = find(text);
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    assert_eq!(blocks[0].lines, 0..5, "the short fence is a line of the query");
    assert_eq!(blocks[1].lines, 6..10, "a base fence closes at a longer fence of its own character");
    assert!(matches!(&blocks[1].spec.as_ref().unwrap().source, Source::BaseText { yaml, .. } if yaml.contains("type: table")));
    assert_eq!(blocks[2].lines, 10..11, "outside any fence the embed is a block again");
    assert!(find("````shale-query\nstatus:done\n```\n").is_empty(), "a long fence that is closed by a short one is not closed");
    assert!(find("````md\n```base\nviews: []\n```\n````\n").is_empty(), "a base written as an example in a long fence is code");
}

// spec: QUERY-049
#[test]
fn query_049_a_query_fence_is_an_obsidian_search_over_the_lines_of_its_body() {
    let blocks = find("```query\ntag:#a\nfile:b\n```\n\n```shale-query\nstatus:done\n```\n\n```query\n```\n");
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    assert_eq!(blocks[0].spec.as_ref().unwrap().source, Source::Obsidian("tag:#a file:b".into()), "the lines are one search");
    assert_eq!(blocks[1].spec.as_ref().unwrap().source, Source::Query("status:done".into()));
    assert!(blocks[2].spec.as_ref().unwrap_err().contains("no search"));
    assert!(find("a query in a sentence\n").is_empty());
}

fn deck() -> (Vault, test_dir::TestDir) {
    vault(
        "deck",
        &[
            ("Alpha.md", "---\nstatus: doing\npriority: high\ndue: 2026-12-03\nowner: Ann\n---\nbody\n"),
            ("Beta.md", "---\nstatus: doing\npriority: low\ndue: 2026-12-01\n---\nbody\n"),
            ("Gamma.md", "---\nstatus: done\n---\nbody\n"),
            ("Host.md", "---\nstatus: doing\n---\nhost\n"),
        ],
    )
}

// spec: QUERY-032, QUERY-034
#[test]
fn query_034_the_entries_are_ordered_by_the_sort_cut_at_the_limit_and_leave_out_the_note_itself() {
    let (v, _d) = deck();
    let spec = Spec::parse("query: x\nlimit: 2\ncolumns: due, status, priority, owner, missing\n").unwrap();
    let all = paths(&["Alpha.md", "Beta.md", "Gamma.md", "Host.md"]);
    let by_due = arrange(&v, Path::new("Host.md"), &all, &Default::default(), "due asc", &spec, false).unwrap();
    let titles: Vec<&str> = by_due.entries.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles, ["Beta", "Alpha"], "by due, the note itself is none of them, a note with no due comes last");
    assert_eq!(by_due.more, 1, "Gamma was cut");
    assert_eq!(by_due.entries[0].cells, ["2026-12-01", "doing", "low", "", ""]);
    assert_eq!(by_due.entries[1].cells, ["2026-12-03", "doing", "high", "Ann", ""]);
    // no sort: by title; a sort that is not read is an error
    let by_title = arrange(&v, Path::new("Host.md"), &all, &Default::default(), "", &spec, true).unwrap();
    assert_eq!(by_title.entries.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["Alpha", "Beta"]);
    assert!(by_title.partial);
    assert!(arrange(&v, Path::new("Host.md"), &all, &Default::default(), "colour asc", &spec, false).is_err());
}

// spec: QUERY-037
#[test]
fn query_037_an_export_writes_the_notes_as_a_list_or_a_table_and_an_error_as_one_line() {
    let (v, _d) = deck();
    let text = "before\n\n```shale-query\nstatus:doing\nsort: due asc\n```\n\n```shale-query\nquery: status:doing\nshow: table\ncolumns: due, status\nsort: title desc\n```\n\n```shale-query\nquery: status:(\n```\n\n```shale-query\nboard: Nowhere\nlane: X\n```\n\nafter\n";
    let out = super::export::expand(&v, Path::new("Host.md"), text, crate::markdown::export_scope::Scope::All);
    assert!(out.contains("\n- Beta\n- Alpha\n"), "{out}");
    assert!(out.contains("| Note | due | status |\n|---|---|---|\n| Beta | 2026-12-01 | doing |\n| Alpha | 2026-12-03 | doing |\n"), "{out}");
    assert!(out.contains("*No board “Nowhere”*"), "{out}");
    assert!(!out.contains("shale-query") && out.starts_with("before\n") && out.ends_with("after\n"), "{out}");
    assert!(!out.contains("Host"), "the note is none of its entries: {out}");
    // a text with no block is the same text, and not copied
    assert!(matches!(super::export::expand(&v, Path::new("Host.md"), "plain\n", crate::markdown::export_scope::Scope::All), std::borrow::Cow::Borrowed(_)));
}

// spec: EDIT-316
// spec: QUERY-037
#[test]
fn edit_316_a_matching_line_of_a_query_block_never_shows_a_comment_of_its_note() {
    let notes = [("A.md", "needle open\nneedle kept %%needle PRIVATEA%% tail\n<!-- needle PRIVATEB -->\n%%\nneedle PRIVATEC\n%%\n"), ("B.md", "50 %% needle first\n"), ("C.md", "60 %% needle second\n")];
    let (v, _d) = vault("query-comments", &notes);
    let text = "before\n\n```query\nneedle\n```\n\nafter\n";
    crate::markdown::export_prep::begin();
    let out = crate::markdown::export_embeds::expand(&v, Path::new("Host.md"), text, crate::markdown::export_scope::Scope::All);
    assert!(!out.contains("PRIVATE"), "{out}");
    assert!(out.contains("  - needle open\n") && out.contains("  - needle kept  tail\n"), "{out}");
    // two lone marks of two notes meet: what the last step takes out is said, never in silence
    assert!(out.contains("needle first") && out.contains("needle second"), "{out}");
    assert!(crate::markdown::export_prep::take_comment_notices().iter().any(|n| n.contains("two notes met")), "{out}");
}

// spec: QUERY-037
#[test]
fn query_037_the_pdf_of_a_note_has_the_block_written_out_with_the_embeds() {
    let (v, _d) = deck();
    let text = "Intro\n\n```shale-query\nstatus:done\n```\n";
    let out = crate::markdown::export_embeds::expand(&v, Path::new("Host.md"), text, crate::markdown::export_scope::Scope::All);
    assert!(out.contains("- Gamma"), "{out}");
    let bytes = crate::pdf::export::export_note(&v, Path::new("Host.md"), text, &crate::pdf::export::ExportOptions::for_note()).unwrap();
    let all = crate::pdf::export::tests::contents(&bytes);
    let hex = crate::pdf::export::tests::hex;
    assert!(all.contains(&hex("Gamma")) && all.contains(&hex("Intro")), "the note that matches is in the PDF");
    assert!(!all.contains(&hex("shale-query")) && !all.contains(&hex("Alpha")), "not the lines of the block, and not a note that does not match");
}

// spec: QUERY-034
#[test]
fn query_034_too_many_queries_at_once_say_so_and_a_query_nobody_asks_for_gives_its_queue_back() {
    use super::store::{ask, Shown, Store, KEEP_TICKS, MAX_QUERIES};
    let (v, _d) = deck();
    let (ctx, host) = (eframe::egui::Context::default(), Path::new("Host.md"));
    let (mut worker, mut store) = (crate::search_all::SearchWorker::default(), Store::default());
    let spec = |i: usize| Spec::parse(&format!("query: word{i}")).unwrap();
    for i in 0..=MAX_QUERIES {
        ask(&ctx, host, &spec(i));
    }
    store.tick(&ctx, &mut worker, Some(&v));
    let refused = |ctx: &eframe::egui::Context| (0..=MAX_QUERIES).filter(|i| matches!(&*ask(ctx, host, &spec(*i)), Shown::Error(e) if e.contains("Too many"))).collect::<Vec<_>>();
    let none = refused(&ctx);
    assert_eq!(none.len(), 1, "one of them has no queue: {none:?}");
    // only that one is asked for from now on: the others are given up after a while, and it gets a queue
    for _ in 0..=KEEP_TICKS + 1 {
        ask(&ctx, host, &spec(none[0]));
        store.tick(&ctx, &mut worker, Some(&v));
    }
    ask(&ctx, host, &spec(none[0]));
    store.tick(&ctx, &mut worker, Some(&v));
    assert!(!matches!(&*ask(&ctx, host, &spec(none[0])), Shown::Error(_)));
    // no vault: nothing is shown
    store.tick(&ctx, &mut worker, None);
    assert!(matches!(&*ask(&ctx, host, &spec(0)), Shown::Waiting));
}

// spec: QUERY-046
#[test]
fn query_046_a_base_embed_on_a_line_of_its_own_and_a_base_fence_are_blocks() {
    let text = "![[Tasks.base]]\n\ntext ![[Inline.base]] in a line\n\n![[Sub/Plan.BASE#Open projects|300]]\n\n```base\nviews:\n  - type: table\n```\n\n```rust\n![[Hidden.base]]\n```\n\n![[picture.png]]\n\n![[.base]]\n";
    let blocks = find(text);
    assert_eq!(blocks.len(), 3, "{blocks:?}");
    assert_eq!(blocks[0].lines, 0..1);
    assert_eq!(blocks[0].spec.as_ref().unwrap().source, Source::Base { target: "Tasks.base".into(), view: None });
    assert_eq!(blocks[1].lines, 4..5);
    assert_eq!(blocks[1].spec.as_ref().unwrap().source, Source::Base { target: "Sub/Plan.BASE".into(), view: Some("Open projects".into()) }, "the size after | is left out");
    assert_eq!(blocks[2].lines, 6..10);
    assert!(matches!(&blocks[2].spec.as_ref().unwrap().source, Source::BaseText { yaml, view: None } if yaml.contains("type: table")));
    assert!(find("```base\n```\n")[0].spec.as_ref().unwrap_err().contains("no base"));
    assert!(find("a base is a word\n").is_empty());
}

// spec: QUERY-047
#[test]
fn query_047_groups_summaries_and_error_cells_are_written_out_in_the_table() {
    let base =
        "formulas:\n  bad: nope(due)\nviews:\n  - type: table\n    name: G\n    order:\n      - file.name\n      - price\n      - formula.bad\n    groupBy:\n      property: kind\n      direction: ASC\n    summaries:\n      price: Sum\n";
    let (v, _d) = vault("base-groups-export", &[("A.md", "---\nkind: x\nprice: 2\n---\n"), ("B.md", "---\nkind: y\nprice: 3\n---\n"), ("G.base", base), ("Host.md", "host\n")]);
    let out = super::export::expand(&v, Path::new("Host.md"), "![[G.base]]\n", crate::markdown::export_scope::Scope::All);
    assert!(out.contains("| Note | Group | price | bad |\n|---|---|---|---|\n| A | x | 2 | error: There is no function “nope” |\n| B | y | 3 | error: There is no function “nope” |\n| *Summary* | | 5 |  |"), "{out}");
}

// spec: QUERY-046
#[test]
fn query_046_a_base_is_written_out_as_a_table() {
    let base = "filters:\n  and:\n    - 'status == \"doing\"'\nproperties:\n  priority:\n    displayName: Urgency\nviews:\n  - type: table\n    name: Open\n    order:\n      - file.name\n      - due\n      - priority\n    sort:\n      - property: due\n        direction: DESC\n";
    let (v, _d) = vault(
        "base-export",
        &[
            ("Alpha.md", "---\nstatus: doing\npriority: high\ndue: 2026-12-03\n---\nbody\n"),
            ("Beta.md", "---\nstatus: doing\npriority: low\ndue: 2026-12-01\n---\nbody\n"),
            ("Gamma.md", "---\nstatus: done\n---\nbody\n"),
            ("Open.base", base),
            ("Host.md", "host\n"),
        ],
    );
    let text = "before\n\n![[Open.base#Open]]\n\n```base\nviews:\n  - type: list\n```\n\n![[Nowhere.base]]\n\nafter\n";
    let out = super::export::expand(&v, Path::new("Host.md"), text, crate::markdown::export_scope::Scope::All);
    assert!(out.contains("| Note | due | Urgency |\n|---|---|---|\n| Alpha | 2026-12-03 | high |\n| Beta | 2026-12-01 | low |\n"), "{out}");
    assert!(!out.contains("| Gamma"), "the filter of the base: {out}");
    assert!(out.contains("*A list view is not supported yet*"), "{out}");
    assert!(out.contains("*No base “Nowhere.base”*"), "{out}");
    assert!(out.starts_with("before\n") && out.ends_with("after\n"), "{out}");
}
