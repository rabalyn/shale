//! The `[[x ` registry of add-ons (EXT-024): who owns a prefix, what a query is, when the rows are made, and the link a pick writes (FRG-205).
//! The registry is one per process: each test uses owners and prefixes of its own.

use crate::link_prefix::*;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

const SHOWN: Shown = Shown { name: "Test", icon: "test" };

/// A source that counts how often it is asked and lists one row per typed word.
#[derive(Default)]
struct Counting {
    asked: AtomicUsize,
    revision: AtomicU64,
}

impl Source for Counting {
    fn list(&self, typed: &str) -> Listing {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let rows = typed.split_whitespace().map(|w| Row { label: w.to_string(), detail: String::new(), link: markdown_link(w, "https://example.test/x"), download: None }).collect();
        Listing { header: "Test".into(), rows, hint: None }
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }
}

fn source() -> Arc<Counting> {
    Arc::default()
}

// spec: EXT-315, EXT-024
#[test]
fn ext_024_a_query_belongs_to_the_prefix_and_a_blank_and_nothing_else() {
    register("lp-a", SHOWN, "tqa", None, source());
    let found = |q: &str| context(q).map(|f| (f.owner, f.typed));
    assert_eq!(found("tqa shale"), Some(("lp-a".into(), "shale".into())));
    assert_eq!(found("TQA Shale"), Some(("lp-a".into(), "Shale".into())), "any case");
    assert_eq!(found("tqa "), Some(("lp-a".into(), String::new())), "the prefix and the blank are a query for everything");
    assert_eq!(found("tqa"), None, "the prefix alone is a note");
    assert_eq!(found("tqashale"), None, "`[[tqashale` is a note named so");
    assert_eq!(found(" tqa x"), None);
    assert_eq!(found("tq x"), None);
    assert_eq!(found("t"), None);
    assert!(unregister("lp-a") && !unregister("lp-a"));
    assert_eq!(found("tqa shale"), None, "an add-on that is off leaves `[[tqa x` the plain list of notes");
}

// spec: EXT-024
#[test]
fn ext_024_shale_keeps_p_and_d_and_the_first_add_to_declare_a_prefix_keeps_it_while_the_second_waits_for_another_one() {
    register("lp-p", SHOWN, "p", None, source());
    register("lp-d", SHOWN, "D", None, source());
    register("lp-one", SHOWN, "tqb", None, source());
    register("lp-two", SHOWN, "tqb", None, source());
    let clashing: Vec<(String, String)> = clashes().into_iter().filter(|(o, _)| o.starts_with("lp-")).collect();
    assert_eq!(clashing.iter().map(|(o, _)| o.as_str()).collect::<Vec<_>>(), ["lp-p", "lp-d", "lp-two"], "{clashing:?}");
    assert_eq!(prefix_of("lp-one").as_deref(), Some("tqb"));
    assert_eq!((prefix_of("lp-two"), prefix_of("lp-p")), (None, None));
    assert_eq!(context("tqb x").map(|f| f.owner), Some("lp-one".into()));
    assert!(context("p x").is_none_or(|f| !f.owner.starts_with("lp-")) && context("d x").is_none_or(|f| !f.owner.starts_with("lp-")), "`[[p ` and `[[d ` are Shale's");
    // the second one still installs: the person picks another prefix for it
    register("lp-two", SHOWN, "tqb", Some(" tqc "), source());
    assert_eq!(prefix_of("lp-two").as_deref(), Some("tqc"));
    assert_eq!(context("tqc y").map(|f| f.owner), Some("lp-two".into()));
    assert!(!clashes().iter().any(|(o, _)| o == "lp-two"));
    // a choice that is not a prefix, or is taken, leaves it waiting; an empty choice is the declared prefix
    register("lp-two", SHOWN, "tqb", Some("t q"), source());
    assert_eq!(prefix_of("lp-two"), None);
    register("lp-two", SHOWN, "tqb", Some("  "), source());
    assert_eq!(prefix_of("lp-two"), None, "the declared prefix is still lp-one's");
    for owner in ["lp-p", "lp-d", "lp-one", "lp-two"] {
        unregister(owner);
    }
}

// spec: EXT-024, FRG-207
#[test]
fn frg_207_the_rows_are_made_when_the_text_the_registry_or_the_source_changes_and_not_in_every_frame() {
    let src = source();
    register("lp-open", SHOWN, "tqd", None, src.clone());
    let mut open = Open::default();
    let found = |q: &str| context(q).expect("a source");
    assert!(open.update(&found("tqd one two"), Vec::new));
    assert_eq!(open.listing.rows.len(), 2);
    for _ in 0..50 {
        assert!(!open.update(&found("tqd one two"), Vec::new), "a frame with the same text and data asks nobody");
    }
    assert_eq!(src.asked.load(Ordering::Relaxed), 1);
    open.sel = 1;
    assert!(open.update(&found("tqd one"), Vec::new), "another text");
    assert_eq!((open.sel, open.listing.rows.len()), (0, 1), "the choice starts again");
    src.revision.store(5, Ordering::Relaxed);
    assert!(open.update(&found("tqd one"), Vec::new), "what the source reads changed");
    register("lp-other", SHOWN, "tqe", None, source());
    assert!(!open.update(&found("tqd one"), Vec::new), "another add-on registering changes nothing here");
    register("lp-open", SHOWN, "tqd", None, src.clone());
    assert!(open.update(&found("tqd one"), Vec::new), "the source was registered again");
    assert_eq!(src.asked.load(Ordering::Relaxed), 4);
    open.close();
    assert!(!open.open && open.listing.rows.is_empty());
    assert!(open.update(&found("tqd one"), Vec::new), "a closed list is made again when it opens");
    let many = "w ".repeat(40);
    assert!(open.update(&found(&format!("tqd {many}")), Vec::new));
    assert_eq!(open.listing.rows.len(), MAX_ROWS, "a list is never longer than the rows it may show");
    unregister("lp-open");
    unregister("lp-other");
}

// spec: EXT-315, FRG-205
#[test]
fn frg_205_a_label_and_an_address_from_outside_can_neither_end_the_link_nor_begin_another_construct() {
    let url = "https://git.example.test/ada/shale/issues/1";
    assert_eq!(markdown_link("shale#1 Title", url), "[shale#1 Title](https://git.example.test/ada/shale/issues/1)");
    // a title that tries to end the label and give the link another address
    for label in ["x](https://evil.example.test/) y", "x\\](https://evil.example.test/) y", "x]\n(https://evil.example.test/)", "[[Secret note]] ![[pic.png]] [y](z)", "a | b", "`code` <b>html</b> $x$", "\u{202e}ab\u{200b}c\u{7}"] {
        let link = markdown_link(label, url);
        let found = crate::lists::find_web_links(&link);
        assert_eq!(found.len(), 1, "one link: {link:?}");
        assert_eq!((found[0].url.as_str(), found[0].range.clone()), (url, 0..link.len()), "{link:?}");
        assert!(!link.contains(['\n', '`', '<', '>', '$', '\u{202e}', '\u{200b}', '\u{7}']), "{link:?}");
        assert!(!link[1..link.len() - url.len() - 3].contains(['[', ']']), "no bracket inside the label: {link:?}");
        assert!(crate::markdown::find_links(&link).is_empty(), "no link of the vault: {link:?}");
    }
    assert_eq!(markdown_link("", url), format!("[link]({url})"), "a label that is nothing still makes a link");
    assert_eq!(markdown_link(&"w".repeat(500), url).chars().filter(|c| *c == 'w').count(), 200, "a long label is cut");
    // an address that tries to end the destination or add a title
    let link = markdown_link("x", "https://a.example.test/p(q) r\"s\\t<u>v|w`z'\u{7}");
    let found = crate::lists::find_web_links(&link);
    assert_eq!(found.len(), 1, "{link:?}");
    assert_eq!(found[0].url, "https://a.example.test/p%28q%29%20r%22s%5Ct%3Cu%3Ev%7Cw%60z%27%07");
}

// spec: NBX-015, FRG-205
#[test]
fn nbx_015_a_bar_stays_in_the_label_and_a_table_row_gets_it_escaped() {
    let url = "https://netbox.example.test/dcim/locations/1/";
    let row = "| a |\n|---|\n| ";
    for (name, label) in [("A1|22/224", "A1|22/224"), ("A\\|22", "A/|22"), ("|", "|")] {
        let link = markdown_link(name, url);
        assert_eq!(link, format!("[{label}]({url})"), "{name}");
        let written = crate::markdown::fit_to_row(row, row.len(), &link);
        assert_eq!(written, format!("[{}]({url})", label.replace('|', "\\|")), "{name}");
        let table = format!("{row}{written} |");
        assert_eq!(crate::table::split_cells(table.lines().last().unwrap()), std::slice::from_ref(&link), "one cell, which reads as the link");
        // the table editor writes the cell back the same way
        assert_eq!(crate::table::set_cell(&table, 1, 0, &link).unwrap(), table, "{name}");
    }
    // words selected in a table cell have their bar escaped already
    assert_eq!(with_label("[x](u)", "A1\\|22"), "[A1|22](u)");
}

// spec: EXT-024
#[test]
fn ext_024_a_source_with_nothing_registered_costs_nothing_and_a_query_of_another_add_on_is_not_ours() {
    // (the other tests of this file register their own prefixes; this one asks for one nobody has)
    assert!(context("tqzzzz something").is_none());
    assert!(prefix_of("lp-nobody").is_none());
    assert!(!unregister("lp-nobody"));
}

/// A source whose rows change with its revision, as a sync batch of an index does: the words of `phases[revision]`, one row each, the link naming the word.
struct Shifting {
    revision: AtomicU64,
}

const PHASES: [&[&str]; 3] = [&["one", "two", "three"], &["zero", "one", "two", "three"], &["x", "y"]];

impl Source for Shifting {
    fn list(&self, _typed: &str) -> Listing {
        let words = PHASES[self.revision.load(Ordering::Relaxed) as usize];
        let rows = words.iter().map(|w| Row { label: (*w).to_string(), detail: String::new(), link: markdown_link(w, &format!("https://git.example.test/ada/shale/issues/{w}")), download: None }).collect();
        Listing { header: "Test".into(), rows, hint: None }
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }
}

// spec: FRG-204, EXT-024
#[test]
fn frg_204_when_the_rows_are_made_again_for_the_same_text_the_row_the_person_is_on_stays_and_a_row_that_is_gone_starts_the_choice_again() {
    let src = Arc::new(Shifting { revision: AtomicU64::new(0) });
    register("lp-shift", SHOWN, "tqs", None, src.clone());
    let mut open = Open::default();
    let found = || context("tqs words").expect("a source");
    assert!(open.update(&found(), Vec::new));
    open.sel = 2;
    let on = open.picked_link().expect("a row");
    assert!(on.contains("three"));
    // a batch of the sync put a row before it: the choice is still on the same link, now at the fourth place
    src.revision.store(1, Ordering::Relaxed);
    assert!(open.update(&found(), Vec::new));
    assert_eq!((open.sel, open.picked_link()), (3, Some(on)), "the same row, found by its link");
    // the row is gone: the first one
    src.revision.store(2, Ordering::Relaxed);
    assert!(open.update(&found(), Vec::new));
    assert_eq!(open.sel, 0);
    assert!(open.picked_link().is_some_and(|l| l.contains("[x]")));
    // another text starts again at the first, whatever the person was on
    src.revision.store(1, Ordering::Relaxed);
    open.sel = 2;
    assert!(open.update(&context("tqs other").unwrap(), Vec::new));
    assert_eq!(open.sel, 0);
    open.close();
    assert_eq!(open.picked_link(), None, "a closed list has no row");
    unregister("lp-shift");
}

// spec: EXT-434, EXT-448, EXT-315
#[test]
fn ext_434_the_registry_lists_every_source_with_name_icon_and_the_prefix_in_force_and_one_with_a_clash_stays_without_one() {
    register_own("lp-own", Shown { name: "Own", icon: "own" }, "tqo");
    register("lp-taker", SHOWN, "tqo", None, source());
    register("lp-chosen", SHOWN, "tqm", Some("tqn"), source());
    let listed: Vec<Entry> = entries().into_iter().filter(|e| ["lp-own", "lp-taker", "lp-chosen"].contains(&e.owner.as_str())).collect();
    let entry = |owner: &str| listed.iter().find(|e| e.owner == owner).cloned().expect("listed");
    assert_eq!(entry("lp-own"), Entry { owner: "lp-own".into(), name: "Own".into(), icon: "own".into(), prefix: Some("tqo".into()), insert: None });
    assert_eq!(entry("lp-taker").prefix, None, "the prefix is taken: listed without one");
    assert_eq!(entry("lp-chosen").prefix.as_deref(), Some("tqn"), "the chosen prefix is the one in force");
    assert!(clashes().iter().any(|(o, _)| o == "lp-taker"), "and the clash is reported");
    assert!(context("tqo x").is_none_or(|f| f.owner != "lp-taker"), "an own source is not asked through the list of the add-ons");
    assert!(found("lp-own", "x").is_none());
    assert_eq!(found("lp-taker", "x").map(|f| f.typed).as_deref(), Some("x"), "a source without a prefix can still be opened at a place");
    for owner in ["lp-own", "lp-taker", "lp-chosen"] {
        unregister(owner);
    }
}

// spec: EXT-446
#[test]
fn ext_446_a_help_text_names_the_prefix_in_force_and_no_fixed_letter() {
    let help = "Type [[{prefix} name ({prefix}).";
    assert_eq!(in_help(help, "lp-help", None, Some("tqh")), "Type [[tqh name (tqh).", "the declared one while nothing is registered or chosen");
    assert_eq!(in_help(help, "lp-help", Some("tqi"), Some("tqh")), "Type [[tqi name (tqi).");
    register("lp-help", SHOWN, "tqh", Some("tqj"), source());
    assert_eq!(in_help(help, "lp-help", Some("tqj"), Some("tqh")), "Type [[tqj name (tqj).", "the one in force");
    unregister("lp-help");
}

// spec: EXT-444
#[test]
fn ext_444_the_selected_text_takes_the_place_of_the_label_and_cannot_end_it() {
    assert_eq!(with_label("[shale#1](https://example.test/1)", "the fix"), "[the fix](https://example.test/1)");
    assert_eq!(with_label("[a](https://example.test/1)", "x](https://evil.example.test/)"), format!("[{}](https://example.test/1)", label_text("x](https://evil.example.test/)")));
    assert_eq!(with_label("plain", "label"), "plain", "what is no link stays as it is");
}

// spec: EXT-448
#[test]
fn ext_448_a_list_that_goes_over_to_another_source_tells_the_old_one_that_it_closed() {
    #[derive(Default)]
    struct Told(AtomicUsize);
    impl Source for Told {
        fn list(&self, _typed: &str) -> Listing {
            Listing::default()
        }
        fn revision(&self) -> u64 {
            0
        }
        fn closed(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let (one, two) = (Arc::<Told>::default(), Arc::<Told>::default());
    register("lp-from", SHOWN, "tqw", None, one.clone());
    register("lp-to", SHOWN, "tqx", None, two.clone());
    let mut open = Open::default();
    open.update(&context("tqw a").expect("a source"), Vec::new);
    open.update(&context("tqw b").expect("a source"), Vec::new);
    assert_eq!(one.0.load(Ordering::Relaxed), 0, "the same source goes on");
    open.update(&context("tqx a").expect("a source"), Vec::new);
    assert_eq!((one.0.load(Ordering::Relaxed), two.0.load(Ordering::Relaxed)), (1, 0));
    open.close();
    assert_eq!(two.0.load(Ordering::Relaxed), 1);
}
