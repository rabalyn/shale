//! The search of a graph view (LINK-077 to LINK-084, NAV-082, #1343): the term and its place in the look, only the hits as nodes, the walk from the hits, the order in
//! `shape`, the ring, the lines of a hit, the debounce and the worker, and the kinds. The build is tested on its own with a match set; the rest with a view in a window.

use super::*;
use crate::graph::build::{Hits, SearchFacts};
use crate::graph::search::{heading_of, judge, offered, Refused, Term};
use crate::search_all::query::Checked;
use crate::search_all::worker::Conns;
use crate::search_all::{Found, Request, DEBOUNCE};
use crate::search_sources::{self, AddonSearch, Gate, Kind, SearchSource, Searches};
use crate::vault_state::TagScope;
use shale_source_protocol::NoteTypeDecl;
use std::collections::HashSet;
use std::sync::atomic::AtomicBool;

// ---------------------------------------------------------------- the build, with a match set

fn node(name: &str, ty: &str, day: i64) -> GraphNode {
    let key = format!("{name}.md");
    GraphNode { label: name.to_string(), rel: Some(PathBuf::from(&key)), key, kind: FileKind::Note, day: Some(day), modified_day: None, ty: ty.to_string() }
}

/// `N0` to `N{n-1}`, each linked to the next.
fn line(n: usize) -> (Vec<GraphNode>, Vec<(usize, usize)>) {
    ((0..n).map(|i| node(&format!("N{i}"), "note", 20_000 - i as i64)).collect(), (1..n).map(|i| (i - 1, i)).collect())
}

fn keys(names: &[&str]) -> HashSet<String> {
    names.iter().map(|n| format!("{n}.md")).collect()
}

fn want<'a>(registry: &'a Registry, filter: &'a GraphFilter, search: Option<Hits<'a>>) -> build::Wanted<'a> {
    build::Wanted { show_missing: true, show_orphans: true, focus: None, limit: Some(500), left_out: &[], filter, newest: false, registry, by: DateBy::Created, tags: None, search }
}

fn hits(set: &HashSet<String>, depth: usize) -> Option<Hits<'_>> {
    Some(Hits { keys: set, addon: None, depth })
}

fn labels(b: &build::Built) -> Vec<String> {
    let mut v: Vec<String> = b.nodes[..b.notes].iter().map(|n| n.label.clone()).collect();
    v.sort();
    v
}

// spec: LINK-078
#[test]
fn link_078_only_the_hits_are_nodes_with_the_links_between_them() {
    let (registry, filter) = (Registry::new(&[]), GraphFilter::default());
    let found = keys(&["N1", "N2", "N4"]);
    let (nodes, edges) = line(6);
    let built = build::build_nodes(nodes.clone(), edges.clone(), &want(&registry, &filter, hits(&found, 0)));
    assert_eq!(labels(&built), ["N1", "N2", "N4"], "the hits, and no other note");
    assert_eq!(built.edges.len(), 1, "the link between two hits; the others lead to notes that are not shown");
    assert_eq!(built.facts.search, Some(SearchFacts { hits: 3, shown: 3, hidden_by_filters: 0 }));
    let whole = build::build_nodes(nodes, edges, &want(&registry, &filter, None));
    assert_eq!((whole.notes, whole.facts.search), (6, None), "no term: the whole graph");
}

// spec: LINK-079
#[test]
fn link_079_depth_zero_is_only_the_hits_and_each_depth_adds_the_notes_one_link_further_from_any_hit() {
    let (registry, filter) = (Registry::new(&[]), GraphFilter::default());
    let found = keys(&["N1", "N5"]);
    let (nodes, edges) = line(8);
    let shown = |depth: usize| labels(&build::build_nodes(nodes.clone(), edges.clone(), &want(&registry, &filter, hits(&found, depth))));
    assert_eq!(shown(0), ["N1", "N5"]);
    assert_eq!(shown(1), ["N0", "N1", "N2", "N4", "N5", "N6"], "one link from either hit");
    assert_eq!(shown(2), ["N0", "N1", "N2", "N3", "N4", "N5", "N6", "N7"], "N3 is two links from both, N7 two from N5");
    let built = build::build_nodes(nodes, edges, &want(&registry, &filter, hits(&found, 1)));
    assert_eq!(built.facts.search, Some(SearchFacts { hits: 2, shown: 2, hidden_by_filters: 0 }), "the notes the depth brought are no hits");
}

// spec: LINK-079
#[test]
fn link_079_distances_from_many_roots_are_the_least_of_the_roots() {
    let (_, edges) = line(7);
    assert_eq!(build::distances(7, &edges, &[0]), [0, 1, 2, 3, 4, 5, 6], "one root: the walk of the local graph");
    assert_eq!(build::distances(7, &edges, &[0, 6]), [0, 1, 2, 3, 2, 1, 0], "two roots: the nearer one counts");
    assert_eq!(build::distances(4, &[(0, 1)], &[0, 3]), [0, 1, usize::MAX, 0], "a note that no root reaches is far away");
}

// spec: LINK-079, LINK-080
#[test]
fn link_079_the_walk_does_not_go_through_a_note_the_filters_drop() {
    let registry = Registry::new(&[]);
    let (mut nodes, edges) = line(4);
    nodes[1].ty = "person".into();
    let found = keys(&["N0"]);
    let plain = GraphFilter::default();
    assert_eq!(labels(&build::build_nodes(nodes.clone(), edges.clone(), &want(&registry, &plain, hits(&found, 3)))), ["N0", "N1", "N2", "N3"], "with every type on, the walk goes the whole line");
    let no_persons = GraphFilter { types_off: vec!["person".into()], ..Default::default() };
    assert_eq!(labels(&build::build_nodes(nodes, edges, &want(&registry, &no_persons, hits(&found, 3)))), ["N0"], "N1 is off: nothing is reached through it");
}

// spec: LINK-079, LINK-058
#[test]
fn link_079_the_walk_goes_through_a_tag_with_all_tags_on() {
    let registry = Registry::new(&[]);
    let nodes = vec![node("A", "note", 3), node("B", "note", 2), node("D", "note", 1)];
    let edges = vec![(0, 1)];
    let of: tags::TagsOf = [("A.md".to_string(), vec!["red".to_string()]), ("D.md".to_string(), vec!["red".to_string()])].into_iter().collect();
    let found = keys(&["A"]);
    let on = GraphFilter { tags: true, tag_scope: TagScope::All, ..Default::default() };
    let off = GraphFilter::default();
    let shown = |filter: &GraphFilter, depth: usize| {
        let mut w = want(&registry, filter, hits(&found, depth));
        w.tags = Some(&of);
        labels(&build::build_nodes(nodes.clone(), edges.clone(), &w))
    };
    assert_eq!(shown(&on, 1), ["A", "B"], "the tag is one link, D two");
    assert_eq!(shown(&on, 2), ["A", "B", "D"], "A to the tag red to D");
    assert_eq!(shown(&off, 2), ["A", "B"], "no tag nodes, no walk through tags");
}

// spec: LINK-079, LINK-017
#[test]
fn link_079_in_the_local_graph_the_roots_are_the_hits_in_its_reach() {
    let (registry, filter) = (Registry::new(&[]), GraphFilter::default());
    let (nodes, edges) = line(5);
    let found = keys(&["N2", "N4"]);
    let focus = PathBuf::from("N1.md");
    let mut w = want(&registry, &filter, hits(&found, 0));
    w.focus = Some((focus.as_path(), 1));
    let built = build::build_nodes(nodes.clone(), edges.clone(), &w);
    assert_eq!(labels(&built), ["N1", "N2"], "N4 is outside the reach of N1; the open note stays as the anchor");
    assert_eq!(built.facts.search, Some(SearchFacts { hits: 2, shown: 1, hidden_by_filters: 0 }), "N2 is the hit that is shown");
    let mut deeper = want(&registry, &filter, hits(&found, 2));
    deeper.focus = Some((focus.as_path(), 1));
    assert_eq!(labels(&build::build_nodes(nodes, edges, &deeper)), ["N0", "N1", "N2"], "the depth of the term walks from N2 without leaving the reach: N3 is out");
}

// spec: LINK-080
#[test]
fn link_080_the_filters_come_before_the_term_and_count_the_hits_they_hide() {
    let registry = Registry::new(&[]);
    let (mut nodes, edges) = line(4);
    nodes[0].ty = "person".into();
    nodes[1].ty = "person".into();
    let found = keys(&["N0", "N1", "N2"]);
    let filter = GraphFilter { types_off: vec!["person".into()], ..Default::default() };
    let built = build::build_nodes(nodes.clone(), edges.clone(), &want(&registry, &filter, hits(&found, 0)));
    assert_eq!(labels(&built), ["N2"]);
    assert_eq!(built.facts.search, Some(SearchFacts { hits: 1, shown: 1, hidden_by_filters: 2 }), "two hits are of a type that is off");
    let all_off = GraphFilter { types_off: vec!["person".into(), "note".into()], ..Default::default() };
    let none = build::build_nodes(nodes, edges, &want(&registry, &all_off, hits(&found, 0)));
    assert_eq!((none.notes, none.facts.search), (0, Some(SearchFacts { hits: 0, shown: 0, hidden_by_filters: 3 })));
}

// spec: LINK-080
#[test]
fn link_080_an_unlinked_hit_stays_while_unlinked_notes_are_off() {
    let registry = Registry::new(&[]);
    let filter = GraphFilter::default();
    let nodes = vec![node("Lone", "note", 3), node("A", "note", 2), node("B", "note", 1)];
    let edges = vec![(1, 2)];
    let mut off = want(&registry, &filter, None);
    off.show_orphans = false;
    assert_eq!(labels(&build::build_nodes(nodes.clone(), edges.clone(), &off)), ["A", "B"], "without a term the unlinked note is left out");
    let found = keys(&["Lone"]);
    let mut term = want(&registry, &filter, hits(&found, 0));
    term.show_orphans = false;
    assert_eq!(labels(&build::build_nodes(nodes.clone(), edges.clone(), &term)), ["Lone"], "a hit with no link is still a hit");
    let found = keys(&["A"]);
    let mut near = want(&registry, &filter, hits(&found, 1));
    near.show_orphans = false;
    assert_eq!(labels(&build::build_nodes(nodes, edges, &near)), ["A", "B"]);
}

// spec: LINK-080
#[test]
fn link_080_the_limit_keeps_the_hits_first_then_the_nearest_then_the_most_linked() {
    let (registry, filter) = (Registry::new(&[]), GraphFilter::default());
    let (nodes, mut edges) = line(10);
    // a hub that is far from the hit and has the most links
    edges.extend([(0, 2), (0, 3), (0, 4), (0, 5)]);
    let found = keys(&["N9", "N8"]);
    let mut w = want(&registry, &filter, hits(&found, 9));
    w.limit = Some(5);
    let built = build::build_nodes(nodes.clone(), edges.clone(), &w);
    assert_eq!(built.total, 10, "everything the walk reached");
    assert_eq!(labels(&built), ["N5", "N6", "N7", "N8", "N9"], "the two hits, then by distance: N7, N6, N5; the hub N0 is far");
    assert_eq!(built.facts.search, Some(SearchFacts { hits: 2, shown: 2, hidden_by_filters: 0 }));
    // more hits than the limit: the most linked of them
    let many = keys(&["N0", "N1", "N2", "N3", "N4", "N5"]);
    let mut over = want(&registry, &filter, hits(&many, 0));
    over.limit = Some(3);
    let built = build::build_nodes(nodes, edges, &over);
    assert_eq!(built.notes, 3);
    assert_eq!(built.facts.search, Some(SearchFacts { hits: 6, shown: 3, hidden_by_filters: 0 }));
    assert_eq!(labels(&built), ["N0", "N2", "N3"], "the hub, then the most linked by key");
}

// spec: LINK-080
#[test]
fn link_080_the_limit_keeps_the_newest_hits_in_the_year_rings() {
    let (registry, filter) = (Registry::new(&[]), GraphFilter::default());
    let nodes = vec![node("H0", "note", 100), node("H1", "note", 90), node("H2", "note", 80), node("H3", "note", 70), node("Z", "note", 1000)];
    let edges = vec![(3, 4)];
    let found = keys(&["H0", "H1", "H2", "H3"]);
    let mut w = want(&registry, &filter, hits(&found, 1));
    w.limit = Some(3);
    w.newest = true;
    let built = build::build_nodes(nodes, edges, &w);
    assert_eq!(labels(&built), ["H0", "H1", "H2"], "the newest hits, though the neighbour Z is the newest note of all");
}

// ---------------------------------------------------------------- the term in the look

// spec: LINK-077
#[test]
fn link_077_the_term_is_part_of_the_look_and_survives_a_round_trip() {
    let term = Term { text: "plan #x".into(), kind: "zammad".into(), depth: 2 };
    let look = views::Look::new(Layout::Force, GraphFilter::default(), false).with_search(term.clone());
    let json = serde_json::to_string(&look).unwrap();
    let back: views::Look = serde_json::from_str(&json).unwrap();
    assert_eq!(back, look);
    assert_eq!(back.search, term);
    let plain = serde_json::to_string(&views::Look::new(Layout::Force, GraphFilter::default(), false)).unwrap();
    assert!(!plain.contains("search"), "a view with no search writes nothing for it: {plain}");
    // the view gives its term to the look, and takes it from one
    let mut g = GraphView::new(false);
    assert!(g.set_look(&look) && g.term() == &term, "a version or a file brings the term back");
    assert_eq!(g.look().search, term);
    assert_eq!(g.search.edit, "plan #x", "and the field shows it");
}

// spec: LINK-077
#[test]
fn link_077_a_file_without_the_fields_reads_as_no_search_and_a_hand_written_one_is_cleaned() {
    let old: views::Look = serde_json::from_str(r#"{"layout":"force","follow":true}"#).unwrap();
    assert!(old.search.is_default(), "a file of before reads as no search");
    let bad = Term { text: format!("a\u{7}b{}", "x".repeat(900)), kind: "Not An Id!".into(), depth: 99 }.clean();
    assert_eq!((bad.text.chars().count(), bad.text.contains('\u{7}')), (500, false), "cut, and no control characters");
    assert_eq!((bad.kind.as_str(), bad.depth), ("", 10), "a kind that is no add-on id is notes, the depth is at most 10");
    assert_eq!(Term { kind: "zammad".into(), ..Default::default() }.clean().kind, "zammad");
}

// spec: LINK-077, LINK-054
#[test]
fn link_077_a_change_of_the_term_is_a_step_of_the_history() {
    let mut g = GraphView::new(false);
    let term = |text: &str| Term { text: text.into(), ..Default::default() };
    assert!(g.change_term(term("plan")) && !g.change_term(term("plan")), "a change is a step, the same term is none");
    assert!(g.change_term(Term { depth: 2, ..term("plan") }));
    assert!(g.change_term(term("")));
    assert_eq!(g.history.steps(), 3);
    assert_eq!(g.history.back_text(), "Back: Clear the search");
    let mut left_out = vec![];
    assert!(g.walk(true, &mut left_out) && g.term().depth == 2 && g.term().text == "plan", "Back puts the term of before");
    assert_eq!(g.history.back_text(), "Back: Search change", "only the depth changed");
    assert!(g.walk(true, &mut left_out) && g.term().depth == 0 && g.term().text == "plan");
    assert_eq!(g.history.back_text(), "Back: Search “plan”");
    assert!(g.walk(true, &mut left_out) && g.term().is_default(), "back to no search");
    assert!(g.walk(false, &mut left_out) && g.term().text == "plan", "Forward does it again");
    assert_eq!(g.search.edit, "plan", "the field follows");
    assert!(!g.set_term(g.term().clone()), "no change, nothing saved");
}

// ---------------------------------------------------------------- the kinds

/// The term "Show in graph" makes of a text and a soloed tab (NAV-082).
impl Term {
    fn from_search(text: &str, prefixes: crate::search_sources::Prefixes, solo: Option<Kind>) -> Result<Term, Refused> {
        Term::from_checked(&Checked::search(text, prefixes), solo)
    }
}

struct Fake;
impl AddonSearch for Fake {
    fn run(&self, _: &str, _: usize) -> Vec<crate::picker::Hit> {
        vec![]
    }
}
static FAKE: Fake = Fake;

/// A search source of the add-on `addon` with the prefix `letter`, registered for this test: the guard takes it out again. Every test that registers one has an
/// add-on and a letter of its own, as the tests may run as threads of one process.
struct Source(crate::registry::Key, Kind);

impl Source {
    fn new(addon: &str, letter: char) -> Source {
        let key = crate::registry::Key::new(addon, "tickets").unwrap();
        let group: &'static str = Box::leak(format!("Group {addon}").into_boxed_str());
        let word: &'static str = Box::leak(format!("word-{addon}").into_boxed_str());
        let src = SearchSource { key: key.clone(), group, word, prefix: letter, prefix_setting: None, gate: Gate::Always, how: Searches::Addon(&FAKE) };
        Source(key, search_sources::register_live(src).unwrap())
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        search_sources::unregister_live(&self.0);
    }
}

fn tickets_of(addon: &str) -> Registry {
    let decl = NoteTypeDecl { id: "ticket".into(), name: "Tickets".into(), value: format!("{addon}-ticket"), colour: "blue".into() };
    Registry::new(&[(addon, [decl].as_slice())])
}

fn tickets() -> Registry {
    tickets_of("gsearchaddon")
}

// spec: LINK-084
#[test]
fn link_084_the_kinds_offered_are_notes_and_the_add_ons_with_note_types() {
    let source = Source::new("gsearchaddon", 'u');
    let prefixes = crate::search_sources::Prefixes::default();
    assert!(offered(&Registry::new(&[]), prefixes).is_empty(), "no add-on with note types: only notes, which have no button of their own");
    let list = offered(&tickets(), prefixes);
    assert_eq!(list.len(), 1, "one add-on, however many types it declared; Mail, Posts and Chat are never offered");
    assert_eq!((list[0].addon.as_str(), list[0].label.as_str(), list[0].letter), ("gsearchaddon", "Group gsearchaddon", Some('u')), "named as its search source is, with its prefix letter");
    drop(source);
    assert_eq!(offered(&tickets(), crate::search_sources::Prefixes::default())[0].label, "gsearchaddon", "an add-on with no search source has its id as its name");
}

// spec: LINK-084, LINK-077
#[test]
fn link_084_a_prefix_decides_the_kind_and_a_source_without_notes_is_refused_with_its_name() {
    let source = Source::new("gsearchbddon", 'w');
    let p = crate::search_sources::Prefixes::default();
    let kind = |text: &str, solo: Option<Kind>| Term::from_search(text, p, solo).map(|t| t.kind);
    assert_eq!(kind("plan", None), Ok(String::new()));
    assert_eq!(kind("f: plan", None), Ok(String::new()), "f: is notes");
    assert_eq!(kind("w: plan", None), Ok("gsearchbddon".into()), "w: is the notes of the add-on");
    assert_eq!(kind("w: plan", Some(Kind::NOTES)), Ok("gsearchbddon".into()), "the prefix decides, the tab waits");
    assert_eq!(kind("fw: plan", None), Ok(String::new()), "notes and an add-on: notes, whose add-on's are among them");
    assert_eq!(kind("m: plan", None), Err(Refused::Source("Mail")));
    assert_eq!(kind("fm: plan", None), Err(Refused::Source("Mail")), "one of them has no notes");
    assert_eq!(kind("plan", Some(Kind::POSTS)), Err(Refused::Source("Posts")), "a soloed tab of posts");
    assert_eq!(kind("plan", Some(Kind::CHAT)), Err(Refused::Source("Chat")));
    assert_eq!(kind("plan", Some(Kind::NOTES)), Ok(String::new()));
    assert_eq!(kind("plan", Some(source.1)), Ok("gsearchbddon".into()), "the tab of an add-on is that add-on's kind");
    assert_eq!(Refused::Source("Mail").message(), "Mail is not in the graph");
    // the field underlines the prefix with the reason, and an error of the query where it is
    let refused = judge(&Checked::search("m: hello", p), "");
    assert_eq!((refused.span, refused.reason.as_deref(), refused.active), (Some(0..2), Some("Mail is not in the graph"), false));
    let bad = judge(&Checked::search("a AND", p), "");
    assert_eq!((bad.span, bad.active), (Some(2..5), false));
    let good = judge(&Checked::search("w: hello", p), "");
    assert_eq!((good.span, good.kind.as_str(), good.active), (None, "gsearchbddon", true));
    assert!(!judge(&Checked::search("w:", p), "").active, "a prefix and nothing to look for is no term");
    assert_eq!(judge(&Checked::search("hello", p), "gsearchbddon").kind, "gsearchbddon", "without a prefix the kind of the buttons stands");
}

// spec: NAV-082
#[test]
fn nav_082_the_term_of_the_sidebar_takes_its_prefix_and_its_soloed_tab() {
    let source = Source::new("gsearchcddon", 'y');
    let p = crate::search_sources::Prefixes::default();
    let term = Term::from_search("y: printer", p, None).unwrap();
    assert_eq!((term.text.as_str(), term.kind.as_str(), term.depth), ("y: printer", "gsearchcddon", 0), "the text as typed, with its prefix");
    let soloed = Term::from_search("printer", p, Some(source.1)).unwrap();
    assert_eq!((soloed.text.as_str(), soloed.kind.as_str()), ("printer", "gsearchcddon"));
    assert_eq!(Term::from_search("printer", p, Some(Kind::MAIL)).unwrap_err().message(), "Mail is not in the graph", "the reason the button is greyed with");
}

// ---------------------------------------------------------------- a view in a window

/// Frames until the worker has answered the question of the view and the graph is made for it.
fn answered(f: &mut Frames) {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        f.frame(vec![]);
        if !f.g.search.pending() {
            f.frame(vec![]);
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("the worker never answered");
}

fn term(text: &str, depth: usize) -> Term {
    Term { text: text.into(), kind: String::new(), depth }
}

/// A line of the vault: `Plan` links `Other`; `Other` links `Far`.
const NOTES: &[(&str, &str)] = &[("Plan.md", "# Plan\nthe alpha plan\nsee [[Other]]\n\n## Later\nalpha again\nalpha third\nalpha fourth\n"), ("Other.md", "beta [[Far]]"), ("Far.md", "gamma"), ("Alone.md", "alpha alone")];

fn names(f: &Frames) -> Vec<String> {
    let mut v: Vec<String> = f.g.nodes.iter().map(|n| n.label.clone()).collect();
    v.sort();
    v
}

// spec: LINK-078
#[test]
fn link_078_no_hit_is_an_empty_graph_that_says_no_notes_match_or_hidden_by_the_filters() {
    let mut f = Frames::new("none", NOTES);
    f.g.change_term(term("alpha", 0));
    answered(&mut f);
    assert_eq!(names(&f), ["Alone", "Plan"], "the hits, which have lines with alpha");
    assert_eq!(f.g.search_message(), None, "there are nodes");
    f.g.change_term(term("zzzzzz", 0));
    answered(&mut f);
    assert!(f.g.nodes.is_empty());
    assert_eq!(f.g.search_message().as_deref(), Some("No notes match"));
    assert!(f.text.iter().any(|t| t == "No notes match") && !f.text.iter().any(|t| t == "No linked notes yet"), "it says so in the middle: {:?}", f.text);
    // hits that the filters hide
    f.filter = GraphFilter { types_off: vec!["note".into()], ..Default::default() };
    f.g.change_term(term("alpha", 0));
    answered(&mut f);
    assert!(f.g.nodes.is_empty());
    assert_eq!(f.g.search_message().as_deref(), Some("2 hits hidden by the filters"));
}

// spec: LINK-078
#[test]
fn link_078_the_count_says_hits_and_nearby_notes() {
    let mut f = Frames::new("count", NOTES);
    f.g.change_term(term("alpha", 1));
    answered(&mut f);
    assert_eq!(names(&f), ["Alone", "Other", "Plan"], "Other is one link from Plan");
    assert!(f.g.count_text().starts_with("2 hits · 1 nearby · "), "{}", f.g.count_text());
    f.g.change_term(term("alpha", 0));
    answered(&mut f);
    assert!(f.g.count_text().starts_with("2 hits · 0 links"), "{}", f.g.count_text());
    assert!(!f.g.count_text().contains("nearby"));
}

// spec: LINK-080
#[test]
fn link_080_the_bar_says_showing_n_of_m_hits() {
    let files: Vec<(String, String)> = (0..501).map(|i| (format!("H{i:03}.md"), "alpha".to_string())).collect();
    let mut f = Frames::of("limited", files);
    f.g.change_term(term("alpha", 0));
    answered(&mut f);
    assert_eq!((f.g.note_count, f.g.total), (500, 501), "the limit keeps 500 of the 501 hits");
    assert!(f.g.count_text().starts_with("showing 500 of 501 hits"), "{}", f.g.count_text());
    f.g.show_all = true;
    f.g.built = None;
    answered(&mut f);
    assert!(f.g.count_text().starts_with("501 hits"), "{}", f.g.count_text());
}

// spec: LINK-081
#[test]
fn link_081_a_hit_has_a_ring_and_a_note_the_depth_brought_has_none() {
    let mut f = Frames::new("ring", NOTES);
    f.g.change_term(term("alpha", 1));
    answered(&mut f);
    f.g.run = Run::default();
    f.frame(vec![]);
    let flags: Vec<(String, bool)> = f.g.nodes.iter().enumerate().map(|(i, n)| (n.label.clone(), f.g.is_hit(i))).collect();
    assert_eq!(flags.iter().filter(|(_, hit)| *hit).count(), 2);
    assert!(flags.iter().any(|(label, hit)| label == "Other" && !hit), "{flags:?}");
    assert_eq!(f.rings.len(), 2, "one ring for each hit and none for Other: {:?}", f.rings);
    f.g.change_term(term("", 0));
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.rings.is_empty() && f.g.hit_flags.is_empty(), "no term, no ring");
}

// spec: LINK-082
#[test]
fn link_082_hovering_a_hit_lists_its_first_three_lines_with_the_heading_above_each() {
    let mut f = Frames::new("lines", NOTES);
    f.g.change_term(term("alpha", 1));
    answered(&mut f);
    let plan = f.index("Plan");
    let lines = f.g.hit_lines(plan).expect("a hit with lines").to_vec();
    assert_eq!(lines.len(), 3, "the first three of the four lines that match");
    assert_eq!(lines.iter().map(|l| l.heading.as_deref()).collect::<Vec<_>>(), [Some("Plan"), Some("Later"), Some("Later")]);
    assert_eq!(lines[0].line.text, "the alpha plan");
    assert_eq!(&lines[0].line.text[lines[0].line.marks[0].clone()], "alpha", "the found text is marked");
    let other = f.index("Other");
    assert!(f.g.hit_lines(other).is_none(), "a note the depth brought has no lines");
    assert_eq!(f.g.search.asks, 1, "the lines came with the match, nothing was asked for them");
}

// spec: LINK-082
#[test]
fn link_082_the_heading_of_a_line_is_the_nearest_one_above_it() {
    let text = "---\ntitle: x\n---\nintro\n# One\n## Two\nbody\n#hash is no heading\n";
    assert_eq!(heading_of(text, 3), None, "before the first heading");
    assert_eq!(heading_of(text, 4), None, "a heading is not under itself");
    assert_eq!(heading_of(text, 6).as_deref(), Some("Two"));
    assert_eq!(heading_of(text, 7).as_deref(), Some("Two"), "#hash is text");
    assert_eq!(heading_of(text, 1), None, "the front matter has none");
    assert_eq!(heading_of("", 0), None);
}

// spec: LINK-082
#[test]
fn link_082_a_click_on_a_hit_opens_the_note_at_its_first_match_and_a_neighbour_as_before() {
    let mut f = Frames::new("click", NOTES);
    f.g.change_term(term("alpha", 1));
    answered(&mut f);
    for (label, p) in [("Plan", Vec2::new(-80.0, 0.0)), ("Other", Vec2::new(80.0, 0.0)), ("Alone", Vec2::new(0.0, 120.0))] {
        let i = f.index(label);
        f.g.pos[i] = p;
    }
    f.g.run = Run::default();
    f.frame(vec![]);
    let at = f.screen("Plan");
    match f.click_at(at) {
        Some(GraphClick::OpenAt { rel, line, col }) => assert_eq!((rel, line, col), (PathBuf::from("Plan.md"), 1, 4), "the first line that matches, at the found text"),
        other => panic!("a hit opens at its match, not {}", if other.is_some() { "another click" } else { "nothing" }),
    }
    let at = f.screen("Other");
    assert!(matches!(f.click_at(at), Some(GraphClick::Open(rel)) if rel == *"Other.md"), "a note the depth brought opens as always");
}

// spec: LINK-084
#[test]
fn link_084_an_add_on_kind_shows_only_the_notes_of_its_types_and_the_type_filter_is_anded() {
    let files = [("Ticket.md", "---\ntype: gsearchaddon-ticket\n---\nprinter jam"), ("Note.md", "printer manual"), ("Other.md", "nothing")];
    let mut f = Frames::new("kind", &files);
    f.registry = tickets();
    f.frame(vec![]);
    f.g.change_term(Term { text: "printer".into(), kind: "gsearchaddon".into(), depth: 0 });
    answered(&mut f);
    assert_eq!(names(&f), ["Ticket"], "the note that matches is of another type: not of the add-on");
    f.g.change_term(Term { text: "printer".into(), kind: String::new(), depth: 0 });
    answered(&mut f);
    assert_eq!(names(&f), ["Note", "Ticket"], "notes: every note that matches");
    // the type filter of the graph is on top
    f.filter = GraphFilter { types_off: vec!["gsearchaddon/ticket".into()], ..Default::default() };
    f.frame(vec![]);
    f.g.change_term(Term { text: "printer".into(), kind: "gsearchaddon".into(), depth: 0 });
    answered(&mut f);
    assert!(f.g.nodes.is_empty());
    assert_eq!(f.g.search_message().as_deref(), Some("1 hit hidden by the filters"), "a kind whose types are all off");
}

// spec: LINK-084
#[test]
fn link_084_a_kind_whose_add_on_is_off_is_kept_and_says_add_on_off() {
    let mut f = Frames::new("addon-off", &[("Ticket.md", "---\ntype: gsearchaddon-ticket\n---\nprinter jam"), ("Note.md", "printer manual")]);
    f.registry = tickets();
    f.frame(vec![]);
    f.g.change_term(Term { text: "printer".into(), kind: "gsearchaddon".into(), depth: 0 });
    answered(&mut f);
    assert_eq!(names(&f), ["Ticket"]);
    // the add-on is switched off
    f.registry = Registry::new(&[]);
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.term().kind, "gsearchaddon", "the view keeps its kind");
    assert!(f.g.nodes.is_empty(), "and finds nothing");
    assert!(f.text.iter().any(|t| t == "add-on off"), "{:?}", f.text);
    assert_eq!(f.g.search_message().as_deref(), Some("No notes match"));
    // it is on again
    f.registry = tickets();
    answered(&mut f);
    assert_eq!(names(&f), ["Ticket"]);
}

// ---------------------------------------------------------------- live: the debounce and the worker

fn typing(tag: &str) -> Frames {
    let mut f = Frames::new(tag, NOTES);
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.frame(vec![]);
    f.g.search.focus = true;
    f.frame(vec![]);
    f.frame(vec![]);
    f
}

// spec: LINK-083, DEV-130
#[test]
fn link_083_typing_asks_the_worker_once_when_it_has_settled_and_the_graph_is_built_once_for_the_answer() {
    let _clock = crate::ui_test_support::HeldClock::new();
    let mut f = typing("typing");
    // The worker publishes the result before requesting a frame. Wait for that request too, so a
    // late notification cannot land in the idle frames. The observer sees it even if the UI has
    // already asked for an immediate repaint.
    let ui_thread = std::thread::current().id();
    let (wake, wakes) = std::sync::mpsc::channel();
    f.ctx.set_repaint_observer(move |info| {
        if info.delay.is_zero() && std::thread::current().id() != ui_thread {
            let _ = wake.send(());
        }
    });
    let answer = |f: &mut Frames| {
        wakes.recv_timeout(test_dir::HANG_GUARD).expect("the search worker wakes the window (hang guard)");
        f.frame(vec![]);
        assert!(!f.g.search.pending(), "the next frame takes the answer");
    };
    let rebuilds = f.g.rebuilds;
    f.frame(vec![egui::Event::Text("alp".into())]);
    f.frame(vec![egui::Event::Text("ha".into())]);
    assert_eq!(f.g.search.edit, "alpha", "the field has the keyboard");
    assert_eq!((f.g.search.asks, f.g.rebuilds, f.g.term().text.as_str()), (0, rebuilds, ""), "a key asks nothing and builds nothing while the typing goes on");
    f.frame(vec![]);
    assert_eq!(f.g.search.asks, 0);
    crate::scheduler::advance(DEBOUNCE + Duration::from_millis(20));
    f.frame(vec![]);
    assert_eq!((f.g.term().text.as_str(), f.g.search.asks), ("alpha", 1), "the typing settled: the text is in the view, asked once");
    answer(&mut f);
    assert_eq!(f.g.rebuilds, rebuilds + 2, "one build for the term, one for its answer");
    assert_eq!(names(&f), ["Alone", "Plan"]);
    // a second term that settles: one question, one build
    f.frame(vec![egui::Event::Text(" plan".into())]);
    crate::scheduler::advance(DEBOUNCE + Duration::from_millis(20));
    f.frame(vec![]);
    answer(&mut f);
    assert_eq!((f.g.search.asks, f.g.rebuilds), (2, rebuilds + 3), "{:?}", f.g.term());
    assert_eq!(names(&f), ["Plan"]);
    // Keep the search field focused and give its caret the resting appearance that the app sets
    // after inactivity (EDIT-041). The headless graph fixture has no window-level cursor timer.
    f.ctx.all_styles_mut(|s| s.visuals.text_cursor.blink = false);
    let (asks, rebuilds) = (f.g.search.asks, f.g.rebuilds);
    // Even when a loaded frame makes only one physics step, the run ends within its remaining
    // steps. Allow egui's extra frame following the last immediate repaint.
    let settle_frames = f.g.run.left + 2;
    for _ in 0..settle_frames {
        f.frame(vec![]);
        if !f.ctx.has_requested_repaint() {
            break;
        }
    }
    assert!(!f.g.moving() && !f.ctx.has_requested_repaint(), "the graph comes to rest within {settle_frames} frames");
    // Cover two cursor blink cycles at the fixture's 50 ms per frame.
    for _ in 0..40 {
        f.frame(vec![]);
        assert_eq!((f.g.search.asks, f.g.rebuilds, f.repaint), (asks, rebuilds, false), "an idle graph asks the worker for nothing and asks for no repaint");
        assert!(!f.ctx.has_requested_repaint(), "an idle graph schedules no delayed repaint");
    }
}

// spec: LINK-083
#[test]
fn link_083_an_answer_with_the_same_hits_builds_nothing_and_the_nodes_that_stay_keep_their_places() {
    let mut f = Frames::new("same", NOTES);
    f.g.change_term(term("alpha", 0));
    answered(&mut f);
    let (rebuilds, asks) = (f.g.rebuilds, f.g.search.asks);
    f.g.change_term(term("alpha ", 0));
    answered(&mut f);
    assert_eq!((f.g.search.asks, f.g.rebuilds), (asks + 1, rebuilds), "the same hits: asked, but built nothing");
    // fewer hits: the notes that stay keep their places, the movement starts again gently (LINK-017)
    f.g.run = Run::default();
    f.g.change_term(term("alpha plan", 0));
    answered(&mut f);
    assert_eq!(names(&f), ["Plan"]);
    assert_eq!(f.g.rebuilds, rebuilds + 1);
    assert_eq!(f.g.run.total, GENTLE_RUN.0, "gently, as for a change of the filter");
}

// spec: LINK-083
#[test]
fn link_083_a_change_of_the_vault_asks_again_after_the_debounce_and_an_idle_graph_asks_for_nothing() {
    let _clock = crate::ui_test_support::HeldClock::new();
    let mut f = Frames::new("vault", NOTES);
    f.g.change_term(term("alpha", 0));
    answered(&mut f);
    assert_eq!(f.g.search.asks, 1);
    std::fs::write(f._dir.join("New.md"), "alpha new").unwrap();
    f.vault.rescan();
    f.frame(vec![]);
    assert_eq!(f.g.search.asks, 1, "not at once: the debounce");
    crate::scheduler::advance(DEBOUNCE + Duration::from_millis(20));
    f.frame(vec![]);
    assert_eq!(f.g.search.asks, 2, "after it");
    answered(&mut f);
    assert_eq!(names(&f), ["Alone", "New", "Plan"]);
}

fn early(_: &mut Conns, _: &Request, _: &AtomicBool) -> Option<Found> {
    Some(Found { lane: vec![PathBuf::from("Plan.md")], stopped_early: true, ..Found::default() })
}

// spec: LINK-083
#[test]
fn link_083_a_search_that_stopped_early_says_partial() {
    let mut f = Frames::new("partial", NOTES);
    f.worker = crate::search_all::SearchWorker::with_runner(early);
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.g.change_term(term("alpha", 0));
    answered(&mut f);
    assert_eq!(names(&f), ["Plan"], "what was found stands");
    assert!(f.g.search.partial);
    assert!(f.text.iter().any(|t| t == "partial"), "{:?}", f.text);
    f.worker = crate::search_all::SearchWorker::default();
    f.g.change_term(term("alpha again", 0));
    answered(&mut f);
    assert!(!f.g.search.partial && !f.text.iter().any(|t| t == "partial"));
}

// spec: LINK-077
#[test]
fn link_077_slash_and_ctrl_f_focus_the_field_and_a_bad_text_is_underlined_and_not_taken() {
    let mut f = Frames::new("keys", NOTES);
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.frame(vec![]);
    let id = egui::Id::unique(("graph-search", f.g.id.as_str()));
    let key = |key: egui::Key, modifiers: egui::Modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    f.move_to(Pos2::new(450.0, 400.0));
    f.frame(vec![key(egui::Key::Slash, egui::Modifiers::NONE)]);
    f.frame(vec![]);
    assert_eq!(f.ctx.memory(|m| m.focused()), Some(id), "/ over the graph gives the field the keyboard");
    f.ctx.memory_mut(|m| m.surrender_focus(id));
    f.frame(vec![]);
    assert_ne!(f.ctx.memory(|m| m.focused()), Some(id));
    f.frame(vec![key(egui::Key::F, egui::Modifiers::COMMAND)]);
    f.frame(vec![]);
    assert_eq!(f.ctx.memory(|m| m.focused()), Some(id), "so does Ctrl+F");
    // a text that fails the check is not taken into the view
    f.frame(vec![egui::Event::Text("a AND".into())]);
    f.g.search.typed_at = Some(crate::scheduler::now().checked_sub(DEBOUNCE * 2).unwrap());
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!((f.g.search.edit.as_str(), f.g.term().is_default()), ("a AND", true), "it stays in the field, underlined, and the view is as it was");
    assert!(f.g.nodes.len() == 4, "the whole graph");
}
