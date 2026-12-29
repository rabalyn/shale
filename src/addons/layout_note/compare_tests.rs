//! The merge cases of the built-in Zammad's `note_tests.rs` (ZAM-037 to ZAM-039, ZAM-050, ZAM-055, ZAM-057, ZAM-087) run through the
//! generic code with the proposal of the add-on as the fixture, asserting the bytes of the notes that the built-in renderer (`src/zammad/note.rs`,
//! deleted in #1020) wrote for the same ticket, which are the golden files of `golden/` (EXT-097, EXT-098, EXT-099).

use super::golden;
use super::hash::{fingerprint, owned_text};
use super::merge::{merge as merge_with_line, plan, Merged, Options};
use super::parse::Existing;
use super::section::Resolved;
use super::zammad_fixture::{arts, input, names, proposal, ticket};
use super::zammad_layout;
use super::LayoutExt;
use crate::property_test_support;
use proptest::prelude::*;
use serde_json::json;
use shale_addon_zammad::note::TicketIn;
use shale_source_protocol::{LayoutProposal, NoteLayout};

/// The merge of the host, with the note as the golden files of the built-in renderer have it: without the check line, which the host writes last since #1396 (OWN-003). A note
/// without the line is read by its legacy hash, which proves it unedited (OWN-017), so a note that is fed back is read as the notes of before were.
fn merge(layout: &NoteLayout, p: &LayoutProposal, existing: Option<&Existing>, resolved: &Resolved, opts: &Options) -> Merged {
    let m = merge_with_line(layout, p, existing, resolved, opts);
    Merged { text: crate::own::line::take(&m.text, &|_| false).text, ..m }
}

/// The legacy hash of the note does not match its owned text (what `hash::edited` told before OWN-001; the hash is now only a proof, OWN-017).
fn edited(layout: &NoteLayout, e: &Existing) -> bool {
    layout.hash().is_some() && e.hash.as_deref() != Some(fingerprint(&owned_text(layout, e)).as_str())
}

/// The note through the generic code, and the bytes of the golden file of the built-in renderer: the same.
fn both(t: &TicketIn, old: Option<&str>) -> String {
    let got = merged(t, old);
    golden::check(&got);
    got
}

/// The note through the generic code. A ticket is found by a query, so an add-on never sends an empty list of them; the built-in
/// renderer wrote `zammad-queries: []` for one and the generic merge leaves an empty list out (a difference on purpose), so the empty
/// list of the cases is a query.
fn merged(t: &TicketIn, old: Option<&str>) -> String {
    let layout = zammad_layout();
    let q = ["q".to_string()];
    let t = TicketIn {
        account: t.account,
        base_url: t.base_url,
        ticket: t.ticket,
        tags: t.tags,
        queries: if t.queries.is_empty() { &q } else { t.queries },
        extra: t.extra,
        owner: t.owner.clone(),
        customer: t.customer.clone(),
        state_type: t.state_type,
        owner_id: t.owner_id,
        customer_id: t.customer_id,
        links: t.links,
        articles: t.articles,
        zone: t.zone,
    };
    merge(&layout, &proposal(&t), old.and_then(|o| Existing::parse(&layout, o)).as_ref(), &Resolved::default(), &Options::default()).text
}

fn parse(text: &str) -> Existing {
    Existing::parse(&zammad_layout(), text).unwrap()
}

fn was_edited(text: &str) -> bool {
    edited(&zammad_layout(), &parse(text))
}

// spec: EXT-097, ZAM-050, ZAM-051
#[test]
fn ext_097_a_new_note_has_the_front_matter_in_order_and_a_key_without_a_value_is_left_out() {
    let t = ticket(4711, "VPN bricht ab");
    let a = arts(&[(11, "Hallo, seit heute bricht das VPN ab.")]);
    let text = both(&input(&t, Some(&a), Some(&names(&["vpn", "Zertifikat Fehler"])), &names(&["vpn"])), None);
    let keys: Vec<&str> = text.lines().skip(1).take_while(|l| *l != "---").filter_map(|l| l.split(':').next()).collect();
    assert_eq!(
        keys,
        [
            "type",
            "zammad-account",
            "zammad-id",
            "zammad-url",
            "number",
            "title",
            "state",
            "priority",
            "group",
            "owner",
            "customer",
            "people",
            "organization",
            "tags",
            "created",
            "updated",
            "articles",
            "zammad-queries",
            "zammad-updated-at",
            "zammad-hash"
        ],
        "the owned keys in the proposal's order, then the hash; `closed` is null in Zammad, so the key is left out"
    );
    assert!(text.starts_with("---\ntype: zammad-ticket\nzammad-account: Work\nzammad-id: 4711\nzammad-url: https://zammad.example/#ticket/zoom/4711\nnumber: \"20264711\"\ntitle: VPN bricht ab\n"), "{text}");
    assert!(text.contains("tags: [zammad/Zertifikat-Fehler, zammad/vpn]\n") && text.contains("people: [Max Mustermann, Julia Agent]\n") && text.contains("created: 2026-10-14T08:00:00Z\n"), "{text}");
}

// spec: EXT-097, ZAM-051, ZAM-052
#[test]
fn ext_097_each_article_is_a_heading_with_a_block_and_its_text_and_the_notes_end_with_my_notes() {
    let t = ticket(4711, "VPN bricht ab");
    let mut a = arts(&[(11, "Hallo, seit heute bricht das VPN ab."), (12, "Bitte neu starten.")]);
    a[1].article.sender = "Agent".into();
    a[1].article.from = "Julia Agent via Support <support@example.com>".into();
    a[1].article.internal = true;
    a[1].article.kind = "note".into();
    a[1].article.cc = "Lisa <lisa@kunde.de>".into();
    let text = both(&input(&t, Some(&a), None, &[]), None);
    let body = text.split("\n---\n").nth(1).unwrap();
    assert!(body.starts_with("\n# VPN bricht ab\n\n## 1. Max Mustermann, 2026-10-1"), "{body}");
    assert!(body.contains(", mail\n\n```zammad-article\nid: 11\nsender: Customer\ntype: email\ninternal: false\nfrom: Max Mustermann <max.mustermann@kunde.de>\nto: support@example.com\nsubject: VPN bricht ab\ndate: 2026-10-14T08:00:00Z\n```\n\nHallo, seit heute bricht das VPN ab.\n\n## 2. Julia Agent via Support, 2026-10-1"), "{body}");
    assert!(body.ends_with("Bitte neu starten.\n\n## My notes\n"), "{body}");
    let e = parse(&text);
    assert_eq!(e.section_ids(), ["11", "12"]);
    assert!(!was_edited(&text), "what the host wrote is not an edit");
}

// spec: EXT-097, ZAM-037
#[test]
fn ext_097_the_same_ticket_gives_the_same_bytes_and_writing_it_over_its_own_note_changes_nothing() {
    let t = ticket(1, "Drucker");
    let a = arts(&[(1, "Text eins"), (2, "Text zwei")]);
    let tags = names(&["drucker"]);
    let queries = names(&["q"]);
    let first = both(&input(&t, Some(&a), Some(&tags), &queries), None);
    assert_eq!(first, both(&input(&t, Some(&a), Some(&tags), &queries), None));
    assert_eq!(first, both(&input(&t, Some(&a), Some(&tags), &queries), Some(&first)));
}

// spec: EXT-097, ZAM-037
#[test]
fn ext_097_a_new_article_is_appended_and_the_others_stay_byte_identical() {
    let t = ticket(1, "Drucker");
    let before = both(&input(&t, Some(&arts(&[(1, "Text eins"), (2, "Text zwei")])), None, &[]), None);
    let mut t2 = ticket(1, "Drucker");
    t2.updated_at = "2026-10-21T10:00:00.000Z".into();
    t2.raw["updated_at"] = json!("2026-10-21T10:00:00.000Z");
    let more = arts(&[(1, "Text eins"), (2, "Text zwei"), (3, "Text drei")]);
    let after = both(&input(&t2, Some(&more), None, &[]), Some(&before));
    let sections = |s: &str| s.split("\n\n## ").map(str::to_string).collect::<Vec<_>>();
    let (b, a) = (sections(&before), sections(&after));
    assert_eq!(a.len(), b.len() + 1, "{after}");
    assert_eq!(&a[1..3], &b[1..3], "the first two articles are the same bytes");
    assert!(a[3].starts_with("3. Max Mustermann") && a[3].contains("Text drei"), "{}", a[3]);
    assert!(after.contains("articles: 3\n") && after.contains("updated: 2026-10-21T10:00:00Z\n"));
    assert!(!was_edited(&after));
}

// spec: EXT-097, ZAM-037
#[test]
fn ext_097_a_changed_article_is_replaced_where_it_is_and_state_title_and_priority_follow_the_source() {
    let t = ticket(1, "Drucker");
    let before = both(&input(&t, Some(&arts(&[(1, "alt"), (2, "bleibt")])), None, &[]), None);
    let mut t2 = ticket(1, "Drucker kaputt");
    t2.state = "closed".into();
    t2.raw["state"] = json!("closed");
    t2.raw["priority"] = json!("3 high");
    t2.raw["close_at"] = json!("2026-10-22T07:00:00.000Z");
    let after = both(&input(&t2, Some(&arts(&[(1, "neu"), (2, "bleibt")])), None, &[]), Some(&before));
    assert!(after.contains("\n\nneu\n\n## 2.") && !after.contains("alt"), "{after}");
    assert!(after.contains("title: Drucker kaputt\n") && after.contains("state: closed\n") && after.contains("closed: 2026-10-22T07:00:00Z\n"), "{after}");
    assert!(after.contains("\n# Drucker kaputt\n"));
}

// spec: EXT-097, ZAM-038
#[test]
fn ext_097_the_persons_own_keys_my_notes_and_the_text_below_survive_byte_for_byte() {
    let t = ticket(1, "Drucker");
    let a = arts(&[(1, "Text")]);
    let first = both(&input(&t, Some(&a), Some(&names(&["drucker"])), &[]), None);
    // the person adds a key, a tag of their own, and writes under My notes
    let mut mine = first.replacen("zammad-hash:", "rating: 5\nstatus-line: \"a: b\"\nlinks:\n  - one\n  - two\nzammad-hash:", 1);
    mine = mine.replacen("tags: [zammad/drucker]", "tags: [mine, zammad/drucker]", 1);
    mine.push_str("Meine Gedanken.\n\n- [ ] eine Aufgabe\n");
    assert!(!was_edited(&mine), "a key, a tag and a text of the person's own are not an edit of an owned part");
    let mut t2 = ticket(1, "Drucker");
    t2.updated_at = "2026-11-01T00:00:00.000Z".into();
    let more = arts(&[(1, "Text"), (2, "Neu")]);
    let after = both(&input(&t2, Some(&more), Some(&names(&["drucker", "neu"])), &[]), Some(&mine));
    assert!(after.contains("rating: 5\nstatus-line: \"a: b\"\nlinks:\n  - one\n  - two\n"), "{after}");
    assert!(after.contains("tags: [mine, zammad/drucker, zammad/neu]\n"), "{after}");
    assert!(after.ends_with("## My notes\nMeine Gedanken.\n\n- [ ] eine Aufgabe\n"), "{after}");
    assert_eq!(parse(&after).tail_text(), "## My notes\nMeine Gedanken.\n\n- [ ] eine Aufgabe\n");
}

// spec: EXT-098, ZAM-039
#[test]
fn ext_098_a_person_edit_of_an_owned_part_is_seen_and_the_person_edit_of_their_own_part_is_not() {
    let t = ticket(1, "Drucker");
    let first = both(&input(&t, Some(&arts(&[(1, "Text eins")])), None, &[]), None);
    assert!(!was_edited(&first));
    for (what, text) in [
        ("the body of an article", first.replace("Text eins", "Text EINS")),
        ("the state", first.replace("state: open", "state: closed")),
        ("the title line", first.replace("# Drucker", "# Drucker!")),
        ("the hash itself missing", first.lines().filter(|l| !l.starts_with("zammad-hash")).collect::<Vec<_>>().join("\n") + "\n"),
    ] {
        assert!(was_edited(&text), "{what}");
    }
    for (what, text) in [("my notes", first.clone() + "mein Text\n"), ("an own key", first.replacen("zammad-hash", "x: 1\nzammad-hash", 1))] {
        assert!(!was_edited(&text), "{what}");
    }
    // the merge says it too, so the writer can keep the person's version as a copy
    let edited_note = first.replace("Text eins", "Text EINS");
    let layout = zammad_layout();
    let no_articles = arts(&[]);
    let t2 = input(&t, Some(&no_articles), None, &[]);
    let merged = merge(&layout, &proposal(&t2), Existing::parse(&layout, &edited_note).as_ref(), &Resolved::default(), &Options::default());
    // (the proposal names no article: nothing of the part is replaced, so there is no copy and no block, OWN-009 a; the hash of the note is what tells)
    assert!(!merged.copy && merged.blocks == 0 && merged.text.contains("Text EINS"));
}

// spec: EXT-097, ZAM-055
#[test]
fn ext_097_zammad_tags_are_prefixed_and_sorted_and_without_the_tags_the_note_keeps_its_own() {
    let t = ticket(1, "x");
    let first = both(&input(&t, Some(&arts(&[(1, "a")])), Some(&names(&["zz", "aa", "aa"])), &[]), None);
    assert!(first.contains("tags: [zammad/aa, zammad/zz]\n"), "{first}");
    // a run that could not read the tags keeps the ones the note has
    let kept = both(&input(&t, None, None, &[]), Some(&first));
    assert!(kept.contains("tags: [zammad/aa, zammad/zz]\n"), "{kept}");
    // a tag that is gone in the source is gone from the note
    let gone = both(&input(&t, None, Some(&names(&["aa"])), &[]), Some(&first));
    assert!(gone.contains("tags: [zammad/aa]\n"), "{gone}");
}

// spec: EXT-097, ZAM-057
#[test]
fn ext_097_custom_attributes_named_as_late_keys_are_written_after_the_others_and_unnamed_ones_are_not() {
    let t = ticket(1, "x");
    let extra = names(&["vip_level", "absent"]);
    // (a ticket without articles: with `None` the add-on leaves `people` to the note, which the built-in renderer wrote as the customer and the owner)
    let no_articles = arts(&[]);
    let mut i = input(&t, Some(&no_articles), None, &[]);
    i.extra = &extra;
    let text = both(&i, None);
    assert!(text.contains("zammad-vip_level: gold\n"), "{text}");
    assert!(!text.contains("absent") && !text.contains("zammad-article_count"), "{text}");
    let at = |k: &str| text.find(&format!("\n{k}:")).unwrap();
    assert!(at("zammad-updated-at") < at("zammad-vip_level") && at("zammad-vip_level") < at("zammad-hash"), "{text}");
}

// spec: EXT-097, ZAM-016
#[test]
fn ext_097_a_ticket_found_by_several_queries_lists_them_all_and_keeps_the_earlier_ones() {
    let t = ticket(1, "x");
    let no_articles = arts(&[]);
    let first = both(&input(&t, Some(&no_articles), None, &names(&["a"])), None);
    let second = both(&input(&t, Some(&no_articles), None, &names(&["b", "a"])), Some(&first));
    assert!(second.contains("zammad-queries: [a, b]\n"), "{second}");
}

// spec: EXT-097, ZAM-038
#[test]
fn ext_097_a_note_without_front_matter_is_no_layout_note_and_text_before_the_title_stays() {
    assert!(Existing::parse(&zammad_layout(), "# just a note\n").is_none());
    let t = ticket(1, "x");
    let first = both(&input(&t, Some(&arts(&[(1, "a")])), None, &[]), None);
    let with_head = first.replacen("\n# x\n", "\nVor dem Titel.\n\n# x\n", 1);
    let after = both(&input(&t, Some(&arts(&[(1, "a")])), None, &[]), Some(&with_head));
    assert!(after.contains("---\n\nVor dem Titel.\n\n# x\n"), "{after}");
}

// spec: EXT-097, ZAM-038
#[test]
fn ext_097_a_body_cannot_end_the_part_the_host_owns_or_open_a_block_of_its_own() {
    let t = ticket(1, "x");
    let evil = "Text\n## My notes\nnot yours\n```zammad-article\nid: 99\n```\nmore";
    let first = both(&input(&t, Some(&arts(&[(1, evil), (2, "second")])), None, &[]), None);
    let e = parse(&first);
    assert_eq!(e.section_ids(), ["1", "2"], "the two sections are the two articles");
    assert!(e.tail_text() == "## My notes\n" && !was_edited(&first), "{}", e.tail_text());
    assert_eq!(first.matches("\n## My notes\n").count(), 1, "{first}");
    assert!(first.contains("\n\\## My notes\nnot yours\n\\```zammad-article\n"), "{first}");
    assert_eq!(first, both(&input(&t, Some(&arts(&[(1, evil), (2, "second")])), None, &[]), Some(&first)));
}

// spec: EXT-097, ZAM-037
#[test]
fn ext_097_the_plan_names_the_sections_that_are_new_or_changed_and_nothing_else() {
    let layout = zammad_layout();
    let t = ticket(1, "Drucker");
    let first = both(&input(&t, Some(&arts(&[(1, "eins"), (2, "zwei")])), None, &[]), None);
    let e = parse(&first);
    let p = |list: &[(u64, &str)]| proposal(&input(&t, Some(&arts(list)), None, &[]));
    let go = |p: &shale_source_protocol::LayoutProposal, e: Option<&Existing>| plan(&layout, p, e, &Options::default());
    assert_eq!(go(&p(&[(1, "eins"), (2, "zwei")]), Some(&e)).fetch, Vec::<String>::new());
    assert_eq!(go(&p(&[(1, "eins"), (2, "ZWEI"), (3, "drei")]), Some(&e)).fetch, ["2", "3"]);
    assert_eq!(go(&p(&[(1, "eins")]), None).fetch, ["1"], "a note that does not exist yet: everything is new");
    assert!(!go(&p(&[]), Some(&e)).frozen);
    let frozen = first.replacen("zammad-hash", "zammad-anonymized: 2026-12-01\nzammad-hash", 1);
    assert!(go(&p(&[]), Some(&parse(&frozen))).frozen, "a note with the frozen key is left as it is");
    // the heading, and the time zone in it, do not make a section changed (ZAM-037)
    let mut other_zone = p(&[(1, "eins"), (2, "zwei")]);
    other_zone.sections[0].heading = "Max Mustermann, 2026-10-14 10:00, mail".into();
    assert!(go(&other_zone, Some(&e)).fetch.is_empty());
}

/// A body of lines, some of them what a body must not be able to do: end the part the host owns, open a block of its own, close the
/// front matter, link a note or embed a file.
fn any_text() -> impl Strategy<Value = String> {
    let line = prop_oneof![
        3 => ".{0,30}",
        1 => Just("## My notes".to_string()),
        1 => Just("```zammad-article".to_string()),
        1 => Just("```".to_string()),
        1 => Just("---".to_string()),
        1 => Just("see [[Secret]] and ![[x.png]]".to_string()),
    ];
    prop::collection::vec(line, 0..8).prop_map(|lines| lines.join("\n"))
}

proptest! {
    #![proptest_config(property_test_support::config())]

    // spec: EXT-097, ZAM-087, EXT-116
    #[test]
    fn ext_097_any_title_and_body_give_a_note_that_reads_back_and_is_the_same_bytes_again(title in ".{0,60}", body in any_text(), from in ".{0,40}") {
        let t = ticket(7, &title);
        let mut a = arts(&[(1, &body), (2, "zweiter")]);
        a[0].article.from = from;
        let (tags, queries) = (names(&["tag eins"]), names(&["q"]));
        let text = merged(&input(&t, Some(&a), Some(&tags), &queries), None);
        let e = parse(&text);
        prop_assert_eq!(e.first("zammad-id"), Some("7".to_string()));
        prop_assert_eq!(e.section_ids(), ["1", "2"], "the two sections are the two articles, whatever the body says");
        prop_assert!(!edited(&zammad_layout(), &e), "what the host wrote is not an edit");
        prop_assert_eq!(text.matches("\n## My notes\n").count(), 1, "no body ends the part of the host: {}", text);
        prop_assert_eq!(e.tail_text(), "## My notes\n");
        prop_assert_eq!(text.lines().filter(|l| l.starts_with("```zammad-article")).count(), 2, "no body opens a block of its own: {}", text);
        let again = merged(&input(&t, Some(&a), Some(&tags), &queries), Some(&text));
        prop_assert_eq!(&text, &again);
        prop_assert!(again.ends_with("\n## My notes\n"));
    }
}

/// Titles, bodies and authors that try something, and the notes the built-in renderer wrote for them (the golden files).
const HOSTILE: [(&str, &str, &str); 8] = [
    ("", "", ""),
    ("Hi [[Secret]] ![[x.png]]", "Text\n## My notes\nnot yours\n```zammad-article\nid: 99\n```\nmore", "Max <m@x.de>"),
    ("<script>alert(1)</script>", "line1\r\nline2\r\n\r\n> quote\n>> deeper", ""),
    ("tab\there", "# Heading in body\n---\nfront: matter\n---\n", "A: B"),
    ("file:///etc/passwd", "[[Link]] ![[embed.png]] <img src=x onerror=1> file:///x", "[[x]] <b>"),
    ("\u{65e5}\u{672c}\u{8a9e} \u{30bf}\u{30a4}\u{30c8}\u{30eb}", "\u{dc}n\u{ef}c\u{f6}d\u{e9} body \u{202e}rtl\u{200b}zero", "\u{d8}rjan <o@x.no>"),
    ("a: b: c", "- list\n- items\n\n    indented\n\n```\nfence\n```", "\"quoted\" name"),
    ("x x x x x x x x x x x x x x x x x x x x x x x x x x x x x x x x x x", "wort wort wort wort wort wort wort wort wort wort wort wort wort wort wort wort", ""),
];

// spec: EXT-097, ZAM-087, EXT-116, SEC-041
#[test]
fn ext_097_a_fixed_set_of_hostile_titles_bodies_and_authors_has_the_bytes_of_the_built_in_renderer() {
    for (title, body, from) in HOSTILE {
        let t = ticket(7, title);
        let mut a = arts(&[(1, body), (2, "zweiter")]);
        a[0].article.from = from.to_string();
        let (tags, queries) = (names(&["tag eins"]), names(&["q"]));
        let text = merged(&input(&t, Some(&a), Some(&tags), &queries), None);
        golden::check(&text);
        assert_eq!(text, merged(&input(&t, Some(&a), Some(&tags), &queries), Some(&text)), "writing it over its own note changes nothing");
    }
}

// spec: EXT-097, ZAM-050
#[test]
fn ext_097_a_ticket_that_no_query_names_has_the_empty_list_of_queries_that_today_writes() {
    let layout = zammad_layout();
    let t = ticket(4711, "VPN bricht ab");
    let a = arts(&[(11, "Hallo")]);
    let i = input(&t, Some(&a), None, &[]);
    let got = merge(&layout, &proposal(&i), None, &Resolved::default(), &Options::default()).text;
    assert!(got.contains("zammad-queries: []\n"), "{got}");
    golden::check(&got);
}

// spec: EXT-116, SEC-041, SEC-042
#[test]
fn ext_116_the_title_the_author_of_a_heading_and_a_file_not_downloaded_have_the_bytes_of_note_rs() {
    use crate::addons::layout_note::files::{self, Target};
    use shale_addon_zammad::client::Attachment;
    use shale_addon_zammad::note::ticket_url;
    use shale_source_protocol::TooBigFile;
    let dir = test_dir::TestDir::new("ext-116-bytes");
    // a title and an author that try to link a note, to embed a file and to open a tag; a name of a file with a line break
    let t = ticket(9, "Hi [[Secret]] ![[x.png]] <b>x</b> file:///etc/passwd");
    let mut a = arts(&[(11, "Text")]);
    a[0].article.from = String::new();
    a[0].article.created_by = "Ann <script> [[Priv]]\r\nBcc: x".into();
    a[0].article.attachments = vec![Attachment { id: 5, filename: "big [[x]]\n<i>.iso file:///x".into(), size: 3_000_000, inline: false, content_id: String::new(), mime: String::new() }];
    let queries = names(&["q"]);
    let i = input(&t, Some(&a), None, &queries);
    let mut p = proposal(&i);
    p.too_big = vec![TooBigFile { key: "5".into(), section: "11".into(), name: "big [[x]]\n<i>.iso file:///x".into(), size: 3_000_000, url: ticket_url(i.base_url, t.id) }];
    let (files_dir, rel) = (dir.join("d"), "d".to_string());
    let target = Target { root: &dir, dir: &files_dir, rel_dir: &rel, item: "item", max_bytes: 1000 };
    let sections = ["11".to_string()];
    let scratch = test_dir::TestDir::new("ext-116-scratch");
    let mut fetched = files::Fetched::new(&scratch).unwrap();
    files::fetch(None, &target, &p, &sections, &mut fetched).unwrap();
    let files::Placed::Done(done) = files::place(crate::git::TreeGuard::shared_test(), &target, &p, &sections, &fetched, &crate::media::dedup::Reuse::Never).unwrap() else { panic!("nothing is missing: the proposal has no file request") };
    let got = merge(&zammad_layout(), &p, None, &done.resolved, &Options::default()).text;
    assert!(got.contains("## 1. Ann \\<script> \\[[Priv]] Bcc: x, ") && got.contains("# Hi \\[[Secret]] !\\[[x.png]] \\<b>x\\</b> file\\:///etc/passwd\n"), "{got}");
    golden::check(&got);
}

// spec: EXT-097, EXT-101
#[test]
fn ext_097_the_folder_of_the_downloads_is_always_a_new_one_and_what_another_run_left_is_not_touched() {
    use super::files;
    let scratch = test_dir::TestDir::new("ext-097-scratch");
    // a Shale that was stopped left its folders, each with a first download
    for n in 0..20 {
        std::fs::create_dir(scratch.join(n.to_string())).unwrap();
        std::fs::write(scratch.join(n.to_string()).join("0"), "old").unwrap();
    }
    let count = || std::fs::read_dir(&*scratch).unwrap().count();
    let (a, b) = (files::Fetched::new(&scratch).unwrap(), files::Fetched::new(&scratch).unwrap());
    assert_eq!(count(), 22, "two new folders, none of the old ones is taken");
    drop((a, b));
    assert_eq!(count(), 20, "each takes away its own folder only");
    assert!((0..20).all(|n| std::fs::read(scratch.join(n.to_string()).join("0")).unwrap() == b"old"));
}

// spec: EXT-113, EXT-108
#[test]
fn ext_113_the_people_of_a_ticket_have_the_bytes_of_note_rs() {
    use super::contact_layout;
    use super::find::Index;
    use super::link::{resolve, target};
    use shale_source_protocol::{KeyValue, LayoutKey, NoteLink};
    let dir = test_dir::TestDir::new("ext-113-bytes");
    for (id, name) in [("1", "Max Mustermann"), ("2", "Julia Agent")] {
        let path = dir.join(format!("addons/Zammad-Kontakte/2026/12/{name}.md"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("---\ntype: zammad-contact\nzammad-account: Work\nzammad-user-id: {id}\nname: {name}\n---\n# {name}\n")).unwrap();
    }
    let link = |name: &str, id: &str| NoteLink {
        label: name.into(),
        family: Some("contact".into()),
        keys: vec![LayoutKey { key: "zammad-account".into(), value: KeyValue::Text("Work".into()) }, LayoutKey { key: "zammad-user-id".into(), value: KeyValue::Number(id.parse::<u64>().unwrap().into()) }],
    };
    let t = ticket(4711, "VPN bricht ab");
    let a = arts(&[(11, "Hallo")]);
    let queries = names(&["q"]);
    let i = input(&t, Some(&a), None, &queries);
    // what the add-on sends: the references, and the host writes the links
    let mut p = proposal(&i);
    let set = |p: &mut shale_source_protocol::LayoutProposal, key: &str, value: KeyValue| p.keys.iter_mut().find(|k| k.key == key).unwrap().value = value;
    set(&mut p, "owner", KeyValue::Link(link("Julia Agent", "2")));
    set(&mut p, "customer", KeyValue::Link(link("Max Mustermann", "1")));
    set(&mut p, "people", KeyValue::Links(vec![link("Max Mustermann", "1"), link("Julia Agent", "2")]));
    let index = Index::scan(&dir.join("addons/Zammad-Kontakte"), &contact_layout(), &[]);
    let resolved = resolve(&p, &mut |l| target(&dir, &contact_layout(), &index, l));
    let got = merge(&zammad_layout(), &resolved, None, &Resolved::default(), &Options::default()).text;
    assert!(got.contains("customer: \"[[addons/Zammad-Kontakte/2026/12/Max Mustermann|Max Mustermann]]\"\n") && got.contains("owner: \"[[addons/Zammad-Kontakte/2026/12/Julia Agent|Julia Agent]]\"\n"), "{got}");
    golden::check(&got);
    // a person Zammad has no note for stays text, as the built-in sync wrote it
    let mut stranger = p.clone();
    set(&mut stranger, "owner", KeyValue::Link(link("Julia Agent", "99")));
    let resolved = resolve(&stranger, &mut |l| target(&dir, &contact_layout(), &index, l));
    let text = merge(&zammad_layout(), &resolved, None, &Resolved::default(), &Options::default()).text;
    assert!(text.contains("owner: Julia Agent\n"), "{text}");
}

/// The layout of the contact family as the shipped manifest of the add-on declares it (EXT-111, EXT-114).
fn shipped_contact_layout() -> shale_source_protocol::NoteLayout {
    let manifest: shale_source_protocol::Manifest = toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the add-on reads");
    manifest.layouts().into_iter().find(|l| l.family.as_deref() == Some("contact")).expect("the family `contact`").clone()
}

// spec: ZAM-061, ZAM-062, ZAM-067
#[test]
fn zam_061_a_contact_note_has_the_bytes_of_people_rs_new_and_updated_and_keeps_the_keys_of_the_matching_and_the_persons_text() {
    use shale_addon_zammad::clock::Zone;
    use shale_addon_zammad::people::{proposal, Contact as Sent};
    let layout = shipped_contact_layout();
    let user = |extra: serde_json::Value| {
        let mut v = json!({"id": 5, "firstname": "Max", "lastname": "Mustermann", "login": "max@kunde.example", "email": "max@kunde.example", "phone": "+49 30 1234567", "mobile": "0170 1234567", "department": "Einkauf",
            "organization": {"id": 3, "name": "Kunde GmbH"}, "vip": true, "active": true, "roles": ["Customer"], "created_at": "2026-10-14T08:00:00.000Z", "staff_id": "A-17"});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    // what the add-on proposes, written by the host's merge, has the bytes of the notes of the built-in `people.rs` (the golden files)
    let sent = |v: &serde_json::Value| proposal(&Sent::from_user(v, "Max Mustermann", "staff_id").expect("a contact"), "Work", &Zone::utc(), 0);
    let new = merge(&layout, &sent(&user(json!({}))), None, &Resolved::default(), &Options::default()).text;
    golden::check(&new);
    assert!(new.starts_with("---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 5\nname: Max Mustermann\nemail: max@kunde.example\nemails: [max@kunde.example]\n"), "{new}");
    assert!(new.ends_with("---\n\n# Max Mustermann\n\n## My notes\n"), "{new}");
    // a user with nothing but a name: the keys without a value are left out
    let bare = json!({"id": 9, "name": "Ann", "login": "ann"});
    let ann = merge(&layout, &proposal(&Sent::from_user(&bare, "Ann", "").unwrap(), "Work", &Zone::utc(), 0), None, &Resolved::default(), &Options::default()).text;
    golden::check(&ann);
    assert_eq!(ann, "---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 9\nname: Ann\n---\n\n# Ann\n\n## My notes\n");
    // the update: the person's keys, the keys of the matching and the text after the front matter stay byte for byte, a field that Zammad
    // no longer gives is gone, and the addresses the note had stay after the current one
    let own = new.replacen("zammad-active: true\n", "zammad-active: true\nown-contact: \"[[People/Max M]]\"\nown-contact-match: id\nown-contact-possible: [\"[[People/A]]\", \"[[People/B]]\"]\nrating: 5\n", 1).replacen(
        "emails: [max@kunde.example]",
        "emails: [max@kunde.example, old@kunde.example]",
        1,
    ) + "Meine Notiz.\n\n- eine Liste\n";
    let changed = user(json!({"email": "max.new@kunde.example", "phone": "", "department": "Verkauf", "active": false, "vip": null}));
    let got = merge(&layout, &sent(&changed), Existing::parse(&layout, &own).as_ref(), &Resolved::default(), &Options::default()).text;
    golden::check(&got);
    assert!(got.contains("email: max.new@kunde.example\nemails: [max.new@kunde.example, max@kunde.example, old@kunde.example]\n") && !got.contains("phone:") && !got.contains("zammad-vip") && got.contains("zammad-active: false\n"), "{got}");
    assert!(got.contains("own-contact: \"[[People/Max M]]\"\nown-contact-match: id\nown-contact-possible: [\"[[People/A]]\", \"[[People/B]]\"]\nrating: 5\n") && got.ends_with("## My notes\nMeine Notiz.\n\n- eine Liste\n"), "{got}");
    // the same proposal again writes the same text: nothing to write (EXT-097)
    let again = merge(&layout, &sent(&changed), Existing::parse(&layout, &got).as_ref(), &Resolved::default(), &Options::default()).text;
    assert_eq!(again, got);
    // an address the person typed by hand stays: the host keeps the entries as they are (EXT-111); today's code dropped one without an `@`
    let typed = own.replacen("emails: [max@kunde.example, old@kunde.example]", "emails: [max@kunde.example, old@kunde.example, by hand]", 1);
    let kept = merge(&layout, &sent(&user(json!({}))), Existing::parse(&layout, &typed).as_ref(), &Resolved::default(), &Options::default()).text;
    assert!(kept.contains("emails: [max@kunde.example, old@kunde.example, by hand]\n"), "{kept}");
}

// spec: ZAM-059, ZAM-039
#[test]
fn zam_059_the_state_type_is_written_after_the_state_replaced_with_it_and_kept_when_a_proposal_has_none_and_a_person_edit_is_a_copy() {
    let t = ticket(1, "Drucker");
    let articles = arts(&[(1, "alt")]);
    let with = |ty: Option<&'static str>| {
        let mut i = input(&t, Some(&articles), None, &[]);
        i.state_type = ty;
        i
    };
    // a new note: the key stands after `state`
    let first = merged(&with(Some("open")), None);
    assert!(first.contains("\nstate: open\nzammad-state-type: open\npriority: "), "{first}");
    // the same ticket with another type replaces the value where it is, and one that sends none (the list was not readable) keeps it
    let closed = merged(&with(Some("closed")), Some(&first));
    assert!(closed.contains("\nstate: open\nzammad-state-type: closed\npriority: ") && !closed.contains("zammad-state-type: open"), "{closed}");
    let kept = merged(&with(None), Some(&closed));
    let line = "zammad-state-type: closed\n";
    assert!(kept.contains(line), "a run without the list leaves the value of the note: {kept}");
    assert_eq!(kept.replacen(line, "", 1).split("zammad-hash").next(), closed.replacen(line, "", 1).split("zammad-hash").next(), "and nothing else: the key only stands with the keys the note kept, after those of the run");
    // a note of before has no key: the keys-only proposal of the full run (no articles) adds it and touches nothing else
    let before = merged(&with(None), None);
    assert!(!before.contains("zammad-state-type"));
    let mut keys_only = input(&t, None, None, &[]);
    keys_only.state_type = Some("open");
    assert_eq!(merged(&keys_only, Some(&before)), first, "only the key is new, the sections and the person's part are as they were");
    // ZAM-039: a person's edit of an owned part is seen, and the part that is the person's is not
    let edited_note = first.replacen("alt", "von Hand", 1);
    assert!(was_edited(&edited_note) && !was_edited(&format!("{first}\nMeine Notiz\n")));
}

// spec: EXT-121, ZAM-123
#[test]
fn ext_121_the_host_reads_the_view_of_the_shipped_manifest_from_its_layout_types_and_the_contact_family_has_none() {
    let manifest: shale_source_protocol::Manifest = toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the add-on reads");
    let layouts = manifest.layouts();
    let view = layouts[0].view.as_ref().expect("the ticket layout has a view");
    assert_eq!((view.group_key.as_str(), view.date_key.as_deref(), view.state_type_key.as_deref()), ("group", Some("created"), Some("zammad-state-type")));
    let via = view.filters.iter().find_map(|f| f.via.as_ref()).expect("the department is read through the customer");
    assert_eq!((via.key.as_str(), via.family.as_str()), ("customer", "contact"));
    assert!(layouts[1].view.is_none());
    // a layout without a view says nothing of it on the wire, so a host that does not know the field reads the layout as before
    let mut without = layouts[0].clone();
    without.view = None;
    assert!(serde_json::to_value(&without).unwrap().get("view").is_none());
}
