//! The tests of the note writer (ZAM-037 to ZAM-039, ZAM-050 to ZAM-052, ZAM-055, ZAM-057, ZAM-087; the same cases run through the generic code of the host as the comparison of EXT-097).

use super::*;
use crate::property_test_support;
use proptest::prelude::*;
use serde_json::json;

pub(crate) fn ticket(id: u64, title: &str) -> Ticket {
    let raw = json!({"id": id, "number": format!("2026{id:04}"), "title": title, "state": "open", "priority": "2 normal", "group": "2nd Level",
        "organization": "Kunde GmbH", "created_at": "2026-10-14T08:00:00.000Z", "updated_at": "2026-10-20T09:30:00.000Z", "close_at": null, "article_count": 1, "vip_level": "gold"});
    Ticket { id, number: format!("2026{id:04}"), title: title.into(), state: "open".into(), updated_at: "2026-10-20T09:30:00.000Z".into(), tags: vec![], raw }
}

pub(crate) fn article(id: u64, body: &str) -> Article {
    Article {
        id,
        sender: "Customer".into(),
        kind: "email".into(),
        from: "Max Mustermann <max.mustermann@kunde.de>".into(),
        to: "support@example.com".into(),
        cc: String::new(),
        subject: "VPN bricht ab".into(),
        created_by: "max".into(),
        created_by_id: None,
        internal: false,
        content_type: "text/plain".into(),
        body: body.into(),
        created_at: "2026-10-14T08:00:00.000Z".into(),
        attachments: vec![],
    }
}

fn input<'a>(t: &'a Ticket, articles: Option<&'a [ArticleIn]>, tags: Option<&'a [String]>, queries: &'a [String]) -> TicketIn<'a> {
    TicketIn { account: "Work", base_url: "https://zammad.example/", ticket: t, tags, queries, extra: &[], owner: Some("Julia Agent".into()), customer: Some("Max Mustermann".into()), links: None, articles }
}

fn arts(list: &[(u64, &str)]) -> Vec<ArticleIn> {
    list.iter().map(|(id, body)| ArticleIn { article: article(*id, body), atts: vec![] }).collect()
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

// spec: ZAM-050, ZAM-051
#[test]
fn zam_050_a_new_note_has_the_front_matter_in_order_and_a_key_without_a_value_is_left_out() {
    let t = ticket(4711, "VPN bricht ab");
    let a = arts(&[(11, "Hallo, seit heute bricht das VPN ab.")]);
    let text = render(&input(&t, Some(&a), Some(&names(&["vpn", "Zertifikat Fehler"])), &names(&["vpn"])), None);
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
        "the order of ADR-0054 §4.2; `closed` is null in Zammad, so the key is left out"
    );
    assert!(text.starts_with("---\ntype: zammad-ticket\nzammad-account: Work\nzammad-id: 4711\nzammad-url: https://zammad.example/#ticket/zoom/4711\nnumber: \"20264711\"\ntitle: VPN bricht ab\n"), "{text}");
    assert!(text.contains("tags: [zammad/Zertifikat-Fehler, zammad/vpn]\n"), "sorted by their bytes, link-safe: {text}");
    assert!(text.contains("people: [Max Mustermann, Julia Agent]\n") && text.contains("owner: Julia Agent\n") && text.contains("created: 2026-10-14T08:00:00Z\n"), "{text}");
    assert!(text.contains("zammad-updated-at: 2026-10-20T09:30:00.000Z\n") && text.contains("zammad-queries: [vpn]\n"), "{text}");
}

// spec: ZAM-051, ZAM-052
#[test]
fn zam_051_each_article_is_a_heading_with_a_block_and_its_text_and_the_notes_end_with_my_notes() {
    let t = ticket(4711, "VPN bricht ab");
    let mut a = arts(&[(11, "Hallo, seit heute bricht das VPN ab."), (12, "Bitte neu starten.")]);
    a[1].article.sender = "Agent".into();
    a[1].article.from = "Julia Agent via Support <support@example.com>".into();
    a[1].article.internal = true;
    a[1].article.kind = "note".into();
    a[1].article.cc = "Lisa <lisa@kunde.de>".into();
    let text = render(&input(&t, Some(&a), None, &[]), None);
    let body = text.split("\n---\n").nth(1).unwrap();
    assert!(body.starts_with("\n# VPN bricht ab\n\n## 1. Max Mustermann, 2026-10-1"), "{body}");
    assert!(body.contains(", mail\n\n```zammad-article\nid: 11\nsender: Customer\ntype: email\ninternal: false\nfrom: Max Mustermann <max.mustermann@kunde.de>\nto: support@example.com\nsubject: VPN bricht ab\ndate: 2026-10-14T08:00:00Z\n```\n\nHallo, seit heute bricht das VPN ab.\n\n## 2. Julia Agent via Support, 2026-10-1"), "{body}");
    assert!(body.contains(", internal note\n\n```zammad-article\nid: 12\nsender: Agent\ntype: note\ninternal: true\nfrom: Julia Agent via Support <support@example.com>\n"), "{body}");
    assert!(body.contains("cc: Lisa <lisa@kunde.de>\n"), "a colon-free value with a bracket stays plain: {body}");
    assert!(body.ends_with("Bitte neu starten.\n\n## My notes\n"), "{body}");
    let e = Existing::parse(&text).unwrap();
    assert_eq!(e.article_ids(), [11, 12]);
    assert!(!e.edited(), "what the sync wrote is not an edit");
}

// spec: ZAM-037
#[test]
fn zam_037_the_same_ticket_gives_the_same_bytes_and_writing_it_over_its_own_note_changes_nothing() {
    let t = ticket(1, "Drucker");
    let a = arts(&[(1, "Text eins"), (2, "Text zwei")]);
    let tags = names(&["drucker"]);
    let first = render(&input(&t, Some(&a), Some(&tags), &names(&["q"])), None);
    assert_eq!(first, render(&input(&t, Some(&a), Some(&tags), &names(&["q"])), None));
    let again = render(&input(&t, Some(&a), Some(&tags), &names(&["q"])), Existing::parse(&first).as_ref());
    assert_eq!(first, again);
}

// spec: ZAM-037
#[test]
fn zam_037_a_new_article_is_appended_and_the_others_stay_byte_identical() {
    let t = ticket(1, "Drucker");
    let one = arts(&[(1, "Text eins"), (2, "Text zwei")]);
    let before = render(&input(&t, Some(&one), None, &[]), None);
    let mut t2 = ticket(1, "Drucker");
    t2.updated_at = "2026-10-21T10:00:00.000Z".into();
    t2.raw["updated_at"] = json!("2026-10-21T10:00:00.000Z");
    let more = arts(&[(1, "Text eins"), (2, "Text zwei"), (3, "Text drei")]);
    let after = render(&input(&t2, Some(&more), None, &[]), Existing::parse(&before).as_ref());
    let sections = |s: &str| s.split("\n\n## ").map(str::to_string).collect::<Vec<_>>();
    let (b, a) = (sections(&before), sections(&after));
    assert_eq!(a.len(), b.len() + 1, "{after}");
    assert_eq!(&a[1..3], &b[1..3], "the first two articles are the same bytes");
    assert!(a[3].starts_with("3. Max Mustermann") && a[3].contains("Text drei"), "{}", a[3]);
    assert!(after.contains("articles: 3\n") && after.contains("updated: 2026-10-21T10:00:00Z\n") && after.contains("zammad-updated-at: 2026-10-21T10:00:00.000Z\n"));
    assert!(!Existing::parse(&after).unwrap().edited());
}

// spec: ZAM-037
#[test]
fn zam_037_a_changed_article_is_replaced_where_it_is_and_state_title_and_priority_follow_zammad() {
    let t = ticket(1, "Drucker");
    let before = render(&input(&t, Some(&arts(&[(1, "alt"), (2, "bleibt")])), None, &[]), None);
    let mut t2 = ticket(1, "Drucker kaputt");
    t2.state = "closed".into();
    t2.raw["state"] = json!("closed");
    t2.raw["priority"] = json!("3 high");
    t2.raw["close_at"] = json!("2026-10-22T07:00:00.000Z");
    let after = render(&input(&t2, Some(&arts(&[(1, "neu"), (2, "bleibt")])), None, &[]), Existing::parse(&before).as_ref());
    assert!(after.contains("\n\nneu\n\n## 2.") && !after.contains("alt"), "{after}");
    assert!(after.contains("title: Drucker kaputt\n") && after.contains("state: closed\n") && after.contains("priority: 3 high\n") && after.contains("closed: 2026-10-22T07:00:00Z\n"), "{after}");
    assert!(after.contains("\n# Drucker kaputt\n"), "the title heading follows, the file name is not this note writer's business");
}

// spec: ZAM-038
#[test]
fn zam_038_the_persons_own_keys_my_notes_and_the_text_below_survive_byte_for_byte() {
    let t = ticket(1, "Drucker");
    let a = arts(&[(1, "Text")]);
    let first = render(&input(&t, Some(&a), Some(&names(&["drucker"])), &[]), None);
    // the person adds a key, a tag of their own, and writes under My notes
    let mut mine = first.replacen("zammad-hash:", "rating: 5\nstatus-line: \"a: b\"\nlinks:\n  - one\n  - two\nzammad-hash:", 1);
    mine = mine.replacen("tags: [zammad/drucker]", "tags: [mine, zammad/drucker]", 1);
    mine.push_str("Meine Gedanken.\n\n- [ ] eine Aufgabe\n");
    let e = Existing::parse(&mine).unwrap();
    assert!(!e.edited(), "a key, a tag and a text of the person's own are not an edit of an owned part");
    let mut t2 = ticket(1, "Drucker");
    t2.updated_at = "2026-11-01T00:00:00.000Z".into();
    let more = arts(&[(1, "Text"), (2, "Neu")]);
    let after = render(&input(&t2, Some(&more), Some(&names(&["drucker", "neu"])), &[]), Some(&e));
    assert!(after.contains("rating: 5\nstatus-line: \"a: b\"\nlinks:\n  - one\n  - two\n"), "{after}");
    assert!(after.contains("tags: [mine, zammad/drucker, zammad/neu]\n"), "{after}");
    assert!(after.ends_with("## My notes\nMeine Gedanken.\n\n- [ ] eine Aufgabe\n"), "{after}");
    assert_eq!(Existing::parse(&after).unwrap().tail_text(), "## My notes\nMeine Gedanken.\n\n- [ ] eine Aufgabe\n");
}

// spec: ZAM-039
#[test]
fn zam_039_a_person_edit_of_an_owned_part_is_seen_and_the_person_edit_of_their_own_part_is_not() {
    let t = ticket(1, "Drucker");
    let first = render(&input(&t, Some(&arts(&[(1, "Text eins")])), None, &[]), None);
    assert!(!Existing::parse(&first).unwrap().edited());
    for (what, text) in [
        ("the body of an article", first.replace("Text eins", "Text EINS")),
        ("the state", first.replace("state: open", "state: closed")),
        ("the title line", first.replace("# Drucker", "# Drucker!")),
        ("the hash itself missing", first.lines().filter(|l| !l.starts_with("zammad-hash")).collect::<Vec<_>>().join("\n") + "\n"),
    ] {
        assert!(Existing::parse(&text).unwrap().edited(), "{what}");
    }
    for (what, text) in [("my notes", first.clone() + "mein Text\n"), ("an own key", first.replacen("zammad-hash", "x: 1\nzammad-hash", 1))] {
        assert!(!Existing::parse(&text).unwrap().edited(), "{what}");
    }
}

// spec: ZAM-055
#[test]
fn zam_055_zammad_tags_are_prefixed_link_safe_and_sorted_and_without_the_tags_the_note_keeps_its_own() {
    assert_eq!(tag_entry("vpn").as_deref(), Some("zammad/vpn"));
    assert_eq!(tag_entry(" Second Level / #1 ").as_deref(), Some("zammad/Second-Level-1"));
    assert_eq!(tag_entry("###"), None);
    let t = ticket(1, "x");
    let first = render(&input(&t, Some(&arts(&[(1, "a")])), Some(&names(&["zz", "aa", "aa"])), &[]), None);
    assert!(first.contains("tags: [zammad/aa, zammad/zz]\n"), "{first}");
    // a run that could not read the tags keeps the ones the note has
    let kept = render(&input(&t, None, None, &[]), Existing::parse(&first).as_ref());
    assert!(kept.contains("tags: [zammad/aa, zammad/zz]\n"), "{kept}");
    // a tag that is gone in Zammad is gone from the note
    let gone = render(&input(&t, None, Some(&names(&["aa"])), &[]), Existing::parse(&first).as_ref());
    assert!(gone.contains("tags: [zammad/aa]\n"), "{gone}");
}

// spec: ZAM-057
#[test]
fn zam_057_custom_attributes_named_in_the_account_are_written_as_zammad_keys_and_others_are_not() {
    let t = ticket(1, "x");
    let extra = names(&["vip_level", "absent"]);
    let mut i = input(&t, None, None, &[]);
    i.extra = &extra;
    let text = render(&i, None);
    assert!(text.contains("zammad-vip_level: gold\n"), "{text}");
    assert!(!text.contains("absent") && !text.contains("zammad-article_count"), "{text}");
}

// spec: ZAM-016
#[test]
fn zam_016_a_ticket_found_by_several_queries_lists_them_all_and_keeps_the_earlier_ones() {
    let t = ticket(1, "x");
    let first = render(&input(&t, None, None, &names(&["a"])), None);
    let second = render(&input(&t, None, None, &names(&["b", "a"])), Existing::parse(&first).as_ref());
    assert!(second.contains("zammad-queries: [a, b]\n"), "{second}");
}

// spec: ZAM-053
#[test]
fn zam_053_files_are_linked_below_the_article_and_a_file_over_the_cap_links_back_to_zammad() {
    let t = ticket(1, "x");
    let mut a = arts(&[(1, "Text")]);
    a[0].atts = vec![
        Att::Saved { id: 2, rel: "Zammad-Tickets/data/2026/10/20260001 files/1-2-bild.png".into(), name: "bild.png".into(), image: true },
        Att::Saved { id: 3, rel: "Zammad-Tickets/data/2026/10/20260001 files/1-3-log.txt".into(), name: "log.txt".into(), image: false },
        Att::TooBig { id: 4, name: "big: one.csv".into(), size: 31_200_000 },
    ];
    let text = render(&input(&t, Some(&a), None, &[]), None);
    assert!(text.contains("attachments: [bild.png, log.txt, \"big: one.csv\"]\n"), "{text}");
    assert!(
        text.contains("\n\nText\n\n- ![[Zammad-Tickets/data/2026/10/20260001 files/1-2-bild.png]]\n- [[Zammad-Tickets/data/2026/10/20260001 files/1-3-log.txt]]\n- Not downloaded: big: one.csv, 31.2 MB, [open in Zammad](https://zammad.example/#ticket/zoom/1)\n"),
        "{text}"
    );
    // the article is the same as before, whatever its files look like: it is not written again
    let e = Existing::parse(&text).unwrap();
    assert!(e.has_current(&a[0].article));
    let mut changed = a[0].article.clone();
    changed.body = "Anderer Text".into();
    assert!(!e.has_current(&changed) && !e.has_current(&article(99, "x")));
}

// spec: ZAM-058
#[test]
fn zam_058_a_picture_stands_in_the_text_and_the_article_is_still_the_same_one_next_time() {
    use crate::zammad::client::Attachment;
    let t = ticket(1, "x");
    let file = |id: u64, name: &str, content_id: &str| Attachment { id, filename: name.into(), size: 4, inline: true, content_id: content_id.into(), mime: "image/png".into() };
    let mut a = arts(&[(1, "")]);
    a[0].article.content_type = "text/html".into();
    a[0].article.body = r#"<p>Vor</p><img src="cid:a@x"><p>Mitte</p><img src="/api/v1/ticket_attachment/1/1/3?view=inline"><p>Nach</p><img src="cid:big@x">"#.into();
    a[0].article.attachments = vec![file(2, "bild.png", "a@x"), file(3, "plan.png", ""), file(4, "frei.png", "free@x"), file(5, "big.png", "big@x")];
    let dir = "Zammad-Tickets/data/2026/10/20260001 files";
    a[0].atts = vec![
        Att::Saved { id: 2, rel: format!("{dir}/1-2-bild.png"), name: "bild.png".into(), image: true },
        Att::Saved { id: 3, rel: format!("{dir}/1-3-plan.png"), name: "plan.png".into(), image: true },
        Att::Saved { id: 4, rel: format!("{dir}/1-4-frei.png"), name: "frei.png".into(), image: true },
        Att::TooBig { id: 5, name: "big.png".into(), size: 3_000_000 },
    ];
    let text = render(&input(&t, Some(&a), None, &[]), None);
    let expected = format!("Vor\n\n![[{dir}/1-2-bild.png]]\n\nMitte\n\n![[{dir}/1-3-plan.png]]\n\nNach\n\nNot downloaded: big.png, 3.0 MB, [open in Zammad](https://zammad.example/#ticket/zoom/1)\n\n- ![[{dir}/1-4-frei.png]]\n");
    assert!(text.contains(&expected), "{text}");
    assert!(text.contains("attachments: [bild.png, plan.png, frei.png, big.png]\n"), "all the names stay in the block: {text}");
    // a note that holds the article does not look at it again, with the pictures in its text
    let e = Existing::parse(&text).unwrap();
    assert!(e.has_current(&a[0].article));
    // a changed text is not the same article
    let mut changed = a[0].article.clone();
    changed.body = changed.body.replace("Mitte", "Anders");
    assert!(!e.has_current(&changed));
    // and a second render keeps the note byte for byte
    assert_eq!(render(&input(&t, Some(&a), None, &[]), Some(&e)), text);
}

// spec: ZAM-050
#[test]
fn values_are_plain_when_they_can_be_and_quoted_when_they_must_be() {
    assert_eq!(scalar("VPN bricht ab"), "VPN bricht ab");
    assert_eq!(scalar("Festplatte zu 95% voll"), "Festplatte zu 95% voll");
    assert_eq!(scalar("a: b"), "\"a: b\"");
    assert_eq!(scalar("yes"), "\"yes\"");
    assert_eq!(scalar("12345"), "\"12345\"");
    assert_eq!(scalar("[x]"), "\"[x]\"");
    assert_eq!(scalar("say \"hi\"\nnow"), "\"say \\\"hi\\\" now\"");
    assert_eq!(scalar("#tag"), "\"#tag\"");
    assert_eq!(scalar(""), "\"\"");
    assert_eq!(name_of("Max Mustermann <max@x.de>"), "Max Mustermann");
    assert_eq!(name_of("\"Mustermann, Max\" <max@x.de>"), "Mustermann, Max");
    assert_eq!(name_of("max@x.de"), "max@x.de");
    assert_eq!(name_of("<max@x.de>"), "<max@x.de>");
}

// spec: ZAM-038
#[test]
fn a_note_without_front_matter_is_no_ticket_note_and_text_before_the_title_stays() {
    assert!(Existing::parse("# just a note\n").is_none());
    let t = ticket(1, "x");
    let first = render(&input(&t, Some(&arts(&[(1, "a")])), None, &[]), None);
    let with_head = first.replacen("\n# x\n", "\nVor dem Titel.\n\n# x\n", 1);
    let after = render(&input(&t, Some(&arts(&[(1, "a")])), None, &[]), Existing::parse(&with_head).as_ref());
    assert!(after.contains("---\n\nVor dem Titel.\n\n# x\n"), "{after}");
}

// spec: ZAM-038
#[test]
fn a_body_cannot_end_the_part_the_sync_owns_or_open_a_block_of_its_own() {
    let t = ticket(1, "x");
    let evil = "Text\n## My notes\nnot yours\n```zammad-article\nid: 99\n```\nmore";
    let first = render(&input(&t, Some(&arts(&[(1, evil), (2, "second")])), None, &[]), None);
    let e = Existing::parse(&first).unwrap();
    assert_eq!(e.article_ids(), [1, 2], "the two sections are the two articles");
    assert!(e.tail_text() == "## My notes\n" && !e.edited(), "{}", e.tail_text());
    assert_eq!(first.matches("\n## My notes\n").count(), 1, "{first}");
    assert!(first.contains("\n\\## My notes\nnot yours\n\\```zammad-article\n"), "{first}");
    assert_eq!(first, render(&input(&t, Some(&arts(&[(1, evil), (2, "second")])), None, &[]), Some(&e)));
}

// spec: ZAM-087
proptest! {
    #![proptest_config(property_test_support::config())]
    #[test]
    fn zam_087_any_title_and_body_give_a_note_that_reads_back_and_is_the_same_bytes_again(title in ".{0,60}", body in ".{0,300}", from in ".{0,40}") {
        let t = ticket(7, &title);
        let mut a = arts(&[(1, &body), (2, "zweiter")]);
        a[0].article.from = from;
        let text = render(&input(&t, Some(&a), Some(&names(&["tag eins"])), &names(&["q"])), None);
        let e = Existing::parse(&text).expect("front matter");
        prop_assert_eq!(e.id(), Some(7));
        prop_assert!(!e.edited());
        let again = render(&input(&t, Some(&a), Some(&names(&["tag eins"])), &names(&["q"])), Some(&e));
        prop_assert_eq!(&text, &again);
        prop_assert!(again.ends_with("\n## My notes\n"));
    }
}

// spec: SEC-041
#[test]
fn sec_041_a_title_and_a_sender_name_of_a_ticket_are_inert_in_the_note() {
    let t = ticket(1, "<meta http-equiv=refresh content=0> ![[Private/plan]] file:///etc/passwd");
    let mut a = article(1, "<b>x</b> ![[Private/plan]]");
    a.from = String::new();
    a.created_by = "<img src=x onerror=y> [[Other]]".into();
    let note = render(&input(&t, Some(&[ArticleIn { article: a, atts: vec![] }]), None, &[]), None);
    let title = note.lines().find(|l| l.starts_with("# ")).expect("the title line");
    let heading = note.lines().find(|l| l.starts_with("## 1. ")).expect("the article heading");
    assert_eq!(title, "# \\<meta http-equiv=refresh content=0> !\\[[Private/plan]] file\\:///etc/passwd");
    assert!(heading.starts_with("## 1. \\<img src=x onerror=y> \\[[Other]], "), "{heading}");
    assert!(note.lines().any(|l| l == "\\<b>x\\</b> !\\[[Private/plan]]"), "{note}");
}

// spec: ZAM-056
#[test]
fn zam_056_the_people_of_a_note_are_links_to_their_contact_notes_when_zammad_knows_them_and_text_when_it_does_not() {
    let t = ticket(1, "VPN");
    let list = arts(&[(1, "Hallo")]);
    let mut links = std::collections::HashMap::new();
    links.insert("max mustermann".to_string(), "[[addons/Zammad-Kontakte/2026/10/Max|Max Mustermann]]".to_string());
    let mut with = input(&t, Some(&list), None, &[]);
    with.links = Some(&links);
    let text = render(&with, None);
    assert!(
        text.contains("\nowner: Julia Agent\ncustomer: \"[[addons/Zammad-Kontakte/2026/10/Max|Max Mustermann]]\"\npeople: [\"[[addons/Zammad-Kontakte/2026/10/Max|Max Mustermann]]\", Julia Agent]\n"),
        "the customer and the author of the article are one link, the owner Zammad has no note for stays text:\n{text}"
    );
    // the article's own heading keeps the name as text
    assert!(text.contains("\n## 1. Max Mustermann, "), "{text}");
    // a later pass that does not look at the people again (the names come from the note) keeps the links as they are
    let existing = Existing::parse(&text).unwrap();
    let mut again = input(&t, None, None, &[]);
    again.owner = existing.first("owner");
    again.customer = existing.first("customer");
    assert_eq!(render(&again, Some(&existing)), text);
    // without links the names stay text
    assert!(render(&input(&t, Some(&list), None, &[]), None).contains("\ncustomer: Max Mustermann\npeople: [Max Mustermann, Julia Agent]\n"));
}
