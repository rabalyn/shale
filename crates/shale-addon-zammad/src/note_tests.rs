// spec: EXT-109
//! The tests of the owned parts of a ticket note (ZAM-050 to ZAM-052, ZAM-055, ZAM-057, ZAM-058, ZAM-087, EXT-095, EXT-096): the
//! half of today's `note_tests.rs` that is the add-on's. The proposal carries the same bytes as today's owned parts: the keys, in the
//! order and with the values that the front matter had, rendered here with the host's scalar rule; the headings, the blocks and
//! the bodies of the sections. The merge (ZAM-037 to ZAM-039) is the host's and has its tests there.

use super::*;
use crate::client::Attachment;
use crate::{attachments, client};
use serde_json::json;
use shale_source_protocol::validate::Validate;

pub(crate) fn ticket(id: u64, title: &str) -> Ticket {
    let raw = json!({"id": id, "number": format!("2026{id:04}"), "title": title, "state": "open", "priority": "2 normal", "group": "2nd Level",
        "organization": "Kunde GmbH", "created_at": "2026-10-14T08:00:00.000Z", "updated_at": "2026-10-20T09:30:00.000Z", "close_at": null, "article_count": 1, "vip_level": "gold"});
    Ticket { id, number: format!("2026{id:04}"), title: title.into(), state: "open".into(), updated_at: "2026-10-20T09:30:00.000Z".into(), raw }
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

fn arts(list: &[(u64, &str)]) -> Vec<ArticleIn> {
    list.iter().map(|(id, body)| ArticleIn { article: article(*id, body), files: ArticleFiles::default() }).collect()
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

static UTC: std::sync::OnceLock<Zone> = std::sync::OnceLock::new();

fn utc() -> &'static Zone {
    UTC.get_or_init(Zone::utc)
}

fn input<'a>(t: &'a Ticket, articles: Option<&'a [ArticleIn]>, tags: Option<&'a [String]>, queries: &'a [String]) -> TicketIn<'a> {
    TicketIn {
        account: "Work",
        base_url: "https://zammad.example/",
        ticket: t,
        tags,
        queries,
        extra: &[],
        owner: Some(Some("Julia Agent".into())),
        customer: Some(Some("Max Mustermann".into())),
        state_type: None,
        owner_id: None,
        customer_id: None,
        links: None,
        articles,
        zone: utc(),
    }
}

/// The keys as the host writes them into the front matter, one line each, a key without a value left out (ZAM-050): the scalar rule of
/// today's `note::scalar` and `flow_list`.
fn front(keys: &[LayoutKey]) -> Vec<String> {
    keys.iter()
        .filter(|k| !k.value.is_empty())
        .map(|k| {
            let v = match &k.value {
                KeyValue::Text(s) => scalar(s),
                KeyValue::Quoted(s) => format!("\"{s}\""),
                KeyValue::Number(n) => n.to_string(),
                KeyValue::Bool(b) => b.to_string(),
                KeyValue::List(l) => flow_list(l),
                KeyValue::Link(_) | KeyValue::Links(_) | KeyValue::Unknown => String::new(),
            };
            format!("{}: {v}", k.key)
        })
        .collect()
}

fn key_names(keys: &[LayoutKey]) -> Vec<&str> {
    keys.iter().map(|k| k.key.as_str()).collect()
}

// spec: ZAM-050, EXT-096
#[test]
fn zam_050_the_keys_are_in_the_order_of_the_adr_with_the_values_the_front_matter_had_and_a_key_without_a_value_is_empty() {
    let t = ticket(4711, "VPN bricht ab");
    let a = arts(&[(11, "Hallo, seit heute bricht das VPN ab.")]);
    let p = proposal(&input(&t, Some(&a), Some(&names(&["vpn", "Zertifikat Fehler"])), &names(&["vpn"])));
    assert_eq!(
        key_names(&p.keys),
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
            "closed",
            "articles",
            "zammad-queries",
            "zammad-updated-at"
        ],
        "the order of ADR-0054 §4.2; the number of `articles` and the hash are the host's"
    );
    let lines = front(&p.keys);
    assert_eq!(
        lines[..6],
        ["type: zammad-ticket", "zammad-account: Work", "zammad-id: 4711", "zammad-url: https://zammad.example/#ticket/zoom/4711", "number: \"20264711\"", "title: VPN bricht ab"],
        "the same bytes as the front matter of today's note"
    );
    assert!(lines.contains(&"tags: [zammad/Zertifikat-Fehler, zammad/vpn]".to_string()), "sorted by their bytes, link-safe: {lines:?}");
    assert!(lines.contains(&"people: [Max Mustermann, Julia Agent]".to_string()) && lines.contains(&"owner: Julia Agent".to_string()) && lines.contains(&"created: 2026-10-14T08:00:00Z".to_string()), "{lines:?}");
    assert!(lines.contains(&"zammad-updated-at: 2026-10-20T09:30:00.000Z".to_string()) && lines.contains(&"zammad-queries: [vpn]".to_string()), "{lines:?}");
    assert!(!lines.iter().any(|l| l.starts_with("closed:")), "`closed` is null in Zammad, so the key is empty and the host leaves it out");
    assert_eq!(p.keys.iter().find(|k| k.key == "articles").unwrap().value, KeyValue::Number(0.into()), "only the place of the count: the host writes the number");
    assert_eq!(p.keys.iter().find(|k| k.key == "closed").unwrap().value, KeyValue::Text(String::new()));
    assert_eq!(p.title, "VPN bricht ab");
    p.validate().unwrap();
}

// spec: ZAM-050, ZAM-008
#[test]
fn zam_050_a_person_the_token_could_not_read_is_no_key_and_one_that_is_not_there_is_an_empty_key() {
    let t = ticket(1, "x");
    let mut i = input(&t, None, None, &[]);
    i.owner = None;
    i.customer = Some(None);
    let p = proposal(&i);
    assert!(!key_names(&p.keys).contains(&"owner"), "unreadable: the note keeps the name it has");
    assert_eq!(p.keys.iter().find(|k| k.key == "customer").unwrap().value, KeyValue::Text(String::new()), "no customer: the key is left out");
    assert!(!key_names(&p.keys).contains(&"people") && !key_names(&p.keys).contains(&"tags"), "without articles and tags the note keeps its own");
    assert!(p.sections.is_empty() && p.files.is_empty());
}

// spec: ZAM-051, ZAM-052, EXT-096
#[test]
fn zam_051_each_article_is_a_section_with_a_heading_a_block_and_its_unconverted_body() {
    let t = ticket(4711, "VPN bricht ab");
    let mut a = arts(&[(11, "Hallo, seit heute bricht das VPN ab."), (12, "Bitte neu starten.")]);
    a[1].article.sender = "Agent".into();
    a[1].article.from = "Julia Agent via Support <support@example.com>".into();
    a[1].article.internal = true;
    a[1].article.kind = "note".into();
    a[1].article.cc = "Lisa <lisa@kunde.de>".into();
    a[1].article.content_type = "text/html; charset=utf-8".into();
    a[1].article.body = "<p>Bitte <b>neu</b> starten.</p>".into();
    let p = proposal(&input(&t, Some(&a), None, &[]));
    assert_eq!(p.sections.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["11", "12"]);
    assert_eq!(p.sections[0].heading, "Max Mustermann, 2026-10-14 08:00, mail", "without the number: the host numbers the sections");
    assert_eq!(
        p.sections[0].block,
        ["id: 11", "sender: Customer", "type: email", "internal: false", "from: Max Mustermann <max.mustermann@kunde.de>", "to: support@example.com", "subject: VPN bricht ab", "date: 2026-10-14T08:00:00Z"],
        "the lines between the fences of today's block"
    );
    assert_eq!(p.sections[0].body, SectionBody { kind: BodyKind::Text, text: "Hallo, seit heute bricht das VPN ab.".into() });
    assert_eq!(p.sections[1].heading, "Julia Agent via Support, 2026-10-14 08:00, internal note");
    assert_eq!(p.sections[1].block[..5], ["id: 12", "sender: Agent", "type: note", "internal: true", "from: Julia Agent via Support <support@example.com>"]);
    assert!(p.sections[1].block.contains(&"cc: Lisa <lisa@kunde.de>".to_string()), "a colon-free value with a bracket stays plain");
    assert_eq!(p.sections[1].body, SectionBody { kind: BodyKind::Html, text: "<p>Bitte <b>neu</b> starten.</p>".into() }, "an HTML body goes out as it is: the host converts it (EXT-100)");
    p.validate().unwrap();
}

// spec: EXT-100
#[test]
fn ext_100_the_kind_of_a_body_is_html_for_text_html_in_any_spelling_and_text_for_everything_else() {
    for html in ["text/html", "TEXT/HTML; charset=utf-8", "  text/html"] {
        assert_eq!(body_kind(html), BodyKind::Html, "{html}");
    }
    for text in ["text/plain", "", "application/json", "html"] {
        assert_eq!(body_kind(text), BodyKind::Text, "{text}");
    }
}

// spec: ZAM-037
#[test]
fn zam_037_the_same_ticket_gives_the_same_proposal() {
    let t = ticket(1, "Drucker");
    let a = arts(&[(1, "Text eins"), (2, "Text zwei")]);
    let tags = names(&["drucker"]);
    let first = proposal(&input(&t, Some(&a), Some(&tags), &names(&["q"])));
    assert_eq!(first, proposal(&input(&t, Some(&a), Some(&tags), &names(&["q"]))), "no time of the run is in it");
    let again = serde_json::to_string(&first).unwrap();
    assert_eq!(again, serde_json::to_string(&proposal(&input(&t, Some(&a), Some(&tags), &names(&["q"])))).unwrap(), "the same bytes on the wire");
}

// spec: ZAM-055
#[test]
fn zam_055_zammad_tags_are_prefixed_link_safe_sorted_and_without_a_repeat_and_unread_tags_are_no_key() {
    assert_eq!(tag_entry("vpn").as_deref(), Some("zammad/vpn"));
    assert_eq!(tag_entry(" Second Level / #1 ").as_deref(), Some("zammad/Second-Level-1"));
    assert_eq!(tag_entry("###"), None);
    let t = ticket(1, "x");
    let p = proposal(&input(&t, Some(&arts(&[(1, "a")])), Some(&names(&["zz", "aa", "aa", "###"])), &[]));
    assert_eq!(p.keys.iter().find(|k| k.key == "tags").unwrap().value, KeyValue::List(names(&["zammad/aa", "zammad/zz"])));
    // a run that could not read the tags says nothing of them, so the note keeps the ones it has
    assert!(!key_names(&proposal(&input(&t, None, None, &[])).keys).contains(&"tags"));
    // a ticket without tags: an empty list, which the host leaves out and which removes the Zammad tags that are gone
    let none = proposal(&input(&t, None, Some(&[]), &[]));
    assert_eq!(none.keys.iter().find(|k| k.key == "tags").unwrap().value, KeyValue::List(vec![]));
}

// spec: ZAM-057, EXT-096
#[test]
fn zam_057_custom_attributes_named_in_the_account_are_late_keys_and_others_are_not() {
    let t = ticket(1, "x");
    let extra = names(&["vip_level", "absent", "Cost Centre", "bad/name", "queries"]);
    let mut i = input(&t, None, None, &[]);
    i.extra = &extra;
    let p = proposal(&i);
    assert_eq!(p.late_keys, [LayoutKey { key: "zammad-vip_level".into(), value: KeyValue::Text("gold".into()) }], "only what the ticket has, and only a name that can be a key");
    assert!(!key_names(&p.keys).contains(&"zammad-vip_level"));
    p.validate().unwrap();
    // a number, a list and a truth value
    let mut t = ticket(2, "y");
    t.raw["seats"] = json!(12);
    t.raw["areas"] = json!(["a", "b c"]);
    t.raw["urgent"] = json!(true);
    t.raw["empty"] = json!("");
    t.raw["nothing"] = json!(null);
    let extra = names(&["seats", "areas", "urgent", "empty", "nothing"]);
    let mut i = input(&t, None, None, &[]);
    i.extra = &extra;
    let late = proposal(&i).late_keys;
    assert_eq!(front(&late), ["zammad-seats: 12", "zammad-areas: [a, b c]", "zammad-urgent: true"], "a truth value stays the bare `true` as before (ZAM-057)");
    assert_eq!(extra_key("Vip Level").as_deref(), Some("zammad-vip-level"));
    t.raw["urgent"] = json!(false);
    let mut i = input(&t, None, None, &[]);
    i.extra = &extra;
    assert_eq!(proposal(&i).late_keys.iter().find(|k| k.key == "zammad-urgent").unwrap().value, KeyValue::Bool(false), "a false is a value too, not an empty key");
}

// spec: ZAM-016
#[test]
fn zam_016_the_queries_key_names_the_queries_that_found_the_ticket_now_and_the_host_adds_them_to_the_note() {
    let t = ticket(1, "x");
    let p = proposal(&input(&t, None, None, &names(&["b", "a"])));
    assert_eq!(p.keys.iter().find(|k| k.key == "zammad-queries").unwrap().value, KeyValue::List(names(&["b", "a"])));
}

fn file(id: u64, name: &str, size: u64, inline: bool, content_id: &str) -> Attachment {
    Attachment { id, filename: name.into(), size, inline, content_id: content_id.into(), mime: if name.ends_with(".png") { "image/png".into() } else { String::new() } }
}

// spec: ZAM-053, EXT-101
#[test]
fn zam_053_the_files_are_requests_in_the_proposal_and_the_block_lists_their_names_and_a_big_one_links_back() {
    let t = ticket(1, "x");
    let c = client::Client::new("Work", "https://zammad.example").unwrap();
    let mut a = arts(&[(1, "Text")]);
    a[0].article.attachments = vec![file(2, "bild.png", 10, false, ""), file(3, "log.txt", 20, false, ""), file(4, "big: one.csv", 31_200_000, false, "")];
    a[0].files = attachments::files(&c, 1, &a[0].article, 25_000_000, &ticket_url("https://zammad.example", 1));
    let p = proposal(&input(&t, Some(&a), None, &[]));
    assert!(p.sections[0].block.contains(&"attachments: [bild.png, log.txt, \"big: one.csv\"]".to_string()), "{:?}", p.sections[0].block);
    assert_eq!(p.files.iter().map(|f| (f.key.as_str(), f.name.as_str(), f.picture)).collect::<Vec<_>>(), [("1-2", "1-2-bild.png", true), ("1-3", "1-3-log.txt", false)]);
    assert_eq!(p.too_big, [TooBigFile { key: "1-4".into(), section: "1".into(), name: "big: one.csv".into(), size: 31_200_000, url: "https://zammad.example/#ticket/zoom/1".into() }]);
    p.validate().unwrap();
}

// spec: ZAM-058, EXT-100, EXT-101
#[test]
fn zam_058_the_html_of_a_picture_goes_unconverted_and_its_file_names_the_content_id_and_the_download_path() {
    let t = ticket(1, "x");
    let c = client::Client::new("Work", "https://zammad.example").unwrap();
    let mut a = arts(&[(1, "")]);
    a[0].article.content_type = "text/html".into();
    a[0].article.body = r#"<p>Vor</p><img src="cid:a@x"><p>Mitte</p><img src="/api/v1/ticket_attachment/1/1/3?view=inline">"#.into();
    a[0].article.attachments = vec![file(2, "bild.png", 4, true, "a@x"), file(3, "plan.png", 4, true, "")];
    a[0].files = attachments::files(&c, 1, &a[0].article, 1000, "u");
    let p = proposal(&input(&t, Some(&a), None, &[]));
    assert_eq!(p.sections[0].body.text, a[0].article.body, "the add-on converts nothing: the host puts the pictures at their `<img>`");
    assert_eq!((p.files[0].content_id.as_deref(), p.files[0].url_tail.as_deref()), (Some("a@x"), Some("/ticket_attachment/1/1/2")));
    assert_eq!((p.files[1].content_id.as_deref(), p.files[1].url_tail.as_deref()), (None, Some("/ticket_attachment/1/1/3")));
    assert!(p.files.iter().all(|f| f.skip_repeat_below == Some(10_000)));
    p.validate().unwrap();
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

// spec: ZAM-050, EXT-099
#[test]
fn zam_050_a_new_note_is_named_number_and_title_and_filed_by_the_month_of_the_ticket_s_creation_in_the_computers_zone() {
    let mut t = ticket(4711, "VPN bricht ab");
    let p = proposal(&input(&t, None, None, &[]));
    assert_eq!((p.name.as_str(), p.month.as_str()), ("20264711 VPN bricht ab", "2026-10"));
    // the creation time decides, in the zone the host sent, never the time of the run
    t.raw["created_at"] = json!("2026-10-31T23:30:00.000Z");
    let berlin = Zone::of(Some("CET-1CEST,M3.5.0,M10.5.0/3"));
    let mut i = input(&t, None, None, &[]);
    i.zone = &berlin;
    assert_eq!(proposal(&i).month, "2026-11");
    assert_eq!(proposal(&input(&t, None, None, &[])).month, "2026-10");
    // forbidden characters of a file name are made portable; a ticket without a title keeps its number, one without a number says its id
    let t = ticket(5, "a/b: \"c\"?");
    assert_eq!(proposal(&input(&t, None, None, &[])).name, "20260005 a-b- -c--");
    let t = ticket(6, "   ");
    assert_eq!(proposal(&input(&t, None, None, &[])).name, "20260006");
    let mut t = ticket(7, "Hallo");
    t.number = String::new();
    assert_eq!(proposal(&input(&t, None, None, &[])).name, "ticket 7 Hallo");
}

// spec: ZAM-087, EXT-096
#[test]
fn zam_087_any_title_body_and_header_gives_a_proposal_the_host_accepts_and_the_same_one_again() {
    let awkward = [
        "",
        "   ",
        "a\nb\r\nc",
        "## My notes",
        "```zammad-article\nid: 99\n```",
        "{{file:nope}} and {{file:",
        "ü ß € 🙂 \u{0}\u{7f}",
        "x".repeat(20_000).as_str(),
        "<script>alert(1)</script>",
        "- [ ] > # 1. *_`",
        "\"quoted\" 'single' : colon # hash",
        "yes",
        "12:30",
        "~",
    ]
    .map(String::from);
    for title in &awkward {
        for body in &awkward {
            let t = ticket(7, title);
            let mut a = arts(&[(1, body), (2, "zweiter")]);
            a[0].article.from = title.clone();
            a[0].article.subject = body.clone();
            a[0].article.created_by = body.clone();
            let p = proposal(&input(&t, Some(&a), Some(&names(&["tag eins", title])), &names(&["q"])));
            p.validate().unwrap_or_else(|e| panic!("{e} for {title:?} {body:?}"));
            assert_eq!(p, proposal(&input(&t, Some(&a), Some(&names(&["tag eins", title])), &names(&["q"]))));
            assert!(p.sections.iter().all(|s| !s.block.iter().any(|l| l.contains('\n'))), "a block line is one line");
        }
    }
}

// spec: EXT-096
#[test]
fn ext_096_a_body_that_looks_like_the_placeholder_of_a_file_is_made_harmless_and_a_huge_body_is_cut_at_a_character() {
    let t = ticket(1, "x");
    let a = arts(&[(1, "see {{file:evil}} here")]);
    let p = proposal(&input(&t, Some(&a), None, &[]));
    assert!(shale_source_protocol::file_placeholders(&p.sections[0].body.text).is_empty(), "no placeholder of the author's is taken for a file");
    assert_eq!(p.sections[0].body.text.replace('\u{200b}', ""), "see {{file:evil}} here", "only a zero-width space differs");
    let huge = "ä".repeat(MAX_SECTION_TEXT);
    let p = proposal(&input(&t, Some(&arts(&[(1, &huge)])), None, &[]));
    assert!(p.sections[0].body.text.len() <= MAX_SECTION_TEXT && p.sections[0].body.text.chars().all(|c| c == 'ä'));
    p.validate().unwrap();
}

// spec: EXT-096
#[test]
fn ext_096_a_long_header_or_name_is_cut_to_what_a_line_of_the_proposal_may_hold() {
    let t = ticket(1, &"T".repeat(10_000));
    let mut a = arts(&[(1, "x")]);
    a[0].article.from = format!("{} <a@b.c>", "N".repeat(9000));
    a[0].article.to = "r".repeat(9000);
    a[0].article.attachments = vec![file(1, &"f".repeat(9000), 1, false, "")];
    let p = proposal(&input(&t, Some(&a), None, &[]));
    p.validate().unwrap();
    assert!(p.title.len() <= 1000);
}

// spec: EXT-096, EXT-097
#[test]
fn ext_096_a_note_too_big_for_one_message_is_sent_in_parts_and_a_part_after_the_first_carries_only_additional_sections() {
    let t = ticket(1, "x");
    let c = client::Client::new("Work", "https://zammad.example").unwrap();
    let body = "ä".repeat(400_000);
    let mut a: Vec<ArticleIn> = (1..=5).map(|id| ArticleIn { article: article(id, &body), files: ArticleFiles::default() }).collect();
    a[3].article.attachments = vec![file(9, "a.txt", 1, false, "")];
    a[3].files = attachments::files(&c, 1, &a[3].article, 1000, "u");
    let whole = proposal(&input(&t, Some(&a), Some(&names(&["vpn"])), &names(&["q"])));
    let small = proposal(&input(&t, Some(&arts(&[(1, "x"), (2, "y")])), None, &[]));
    assert_eq!(parts(small.clone()), [small], "a note that fits is one message");
    let sent = parts(whole.clone());
    assert!(sent.len() > 1);
    assert_eq!(sent.iter().flat_map(|p| p.sections.iter().map(|s| s.id.clone())).collect::<Vec<_>>(), ["1", "2", "3", "4", "5"], "every section once, in order");
    for p in &sent {
        p.validate().unwrap();
        assert!(serde_json::to_vec(p).unwrap().len() < shale_source_protocol::framing::MAX_LINE);
        assert!(p.files.iter().all(|f| p.sections.iter().any(|s| s.id == f.section)), "a file goes with its section");
        assert_eq!((&p.name, &p.month), (&whole.name, &whole.month), "the name and the month are checked in every part, the host uses them for a new note only");
    }
    // the first part: the keys (but the sync stamp), the title and sections; a later part: sections and files only, the keys and the title empty
    let stamp = |p: &LayoutProposal| p.keys.iter().any(|k| k.key == UPDATED_AT);
    let first = &sent[0];
    assert_eq!((&first.title, first.keys.len() + 1), (&whole.title, whole.keys.len()));
    assert!(!stamp(first), "a run that stops after the first part is not taken for done");
    for later in &sent[1..sent.len() - 1] {
        assert!(later.keys.is_empty() && later.late_keys.is_empty() && later.title.is_empty());
    }
    let last = sent.last().unwrap();
    assert!(last.late_keys.is_empty() && last.title.is_empty());
    assert_eq!(last.keys.iter().map(|k| k.key.as_str()).collect::<Vec<_>>(), [UPDATED_AT], "the last part carries only the stamp besides its sections");
    assert_eq!(last.keys[0], *whole.keys.iter().find(|k| k.key == UPDATED_AT).unwrap());
    assert_eq!(sent.iter().map(|p| p.files.len()).sum::<usize>(), 1);
}

// spec: ZAM-055
#[test]
fn zam_055_the_tags_of_the_prefix_list_are_sent_sorted_as_the_btreeset_of_the_note_did() {
    let t = ticket(1, "x");
    let p = proposal(&input(&t, None, Some(&names(&["zz", "Beta", "alpha", "Alpha", "beta"])), &[]));
    let KeyValue::List(l) = &p.keys.iter().find(|k| k.key == "tags").unwrap().value else { panic!() };
    assert_eq!(l, &names(&["zammad/Alpha", "zammad/Beta", "zammad/alpha", "zammad/beta", "zammad/zz"]), "by their bytes, once each");
}

// spec: ZAM-056, EXT-113
#[test]
fn zam_056_the_people_of_a_note_are_links_by_user_id_and_a_stranger_a_robot_and_an_unknown_user_are_a_label_only() {
    use crate::people::ContactLinks;
    let mut links = ContactLinks::default();
    for (id, name) in [(5, "Max Mustermann"), (7, "Julia Agent"), (8, "Twin Name"), (9, "Twin Name")] {
        links.add(id, name);
    }
    let link = |id: u64, name: &str| links.link("Work", Some(id), name);
    let label = |name: &str| links.link("Work", None, name);
    let t = ticket(4711, "VPN bricht ab");
    let queries = names(&["q"]);
    let authored = |from: &str, by: Option<u64>| {
        let mut a = arts(&[(11, "Hallo")]);
        a[0].article.from = from.into();
        a[0].article.created_by_id = by;
        a
    };
    let key_of = |p: &LayoutProposal, k: &str| p.keys.iter().find(|x| x.key == k).map(|x| x.value.clone());
    // the owner and the customer are references to their contacts, and so are the authors of the articles: by `created_by_id`, else by the name
    // in the header when one contact has it
    let a = authored("Max Mustermann <max.mustermann@kunde.de>", None);
    let mut i = input(&t, Some(&a), None, &queries);
    (i.owner_id, i.customer_id, i.links) = (Some(7), Some(5), Some(&links));
    let p = proposal(&i);
    assert_eq!(key_of(&p, "owner"), Some(KeyValue::Link(link(7, "Julia Agent"))));
    assert_eq!(key_of(&p, "customer"), Some(KeyValue::Link(link(5, "Max Mustermann"))));
    assert_eq!(key_of(&p, "people"), Some(KeyValue::Links(vec![link(5, "Max Mustermann"), link(7, "Julia Agent")])), "Max is named once: the author is the customer");
    assert_eq!(users_named(&i), [5, 7]);
    p.validate().unwrap();
    // two people with one name each get their own link by user id (the owner's decision); the name alone finds none of them
    let twins = authored("Twin Name <x@kunde.de>", Some(9));
    let mut i = input(&t, Some(&twins), None, &queries);
    (i.owner_id, i.customer_id, i.links) = (Some(8), Some(5), Some(&links));
    i.owner = Some(Some("Twin Name".into()));
    let p = proposal(&i);
    assert_eq!(key_of(&p, "owner"), Some(KeyValue::Link(link(8, "Twin Name"))));
    assert_eq!(key_of(&p, "people"), Some(KeyValue::Links(vec![link(5, "Max Mustermann"), link(8, "Twin Name"), link(9, "Twin Name")])), "two entries with one label, two users");
    let by_name = authored("Twin Name <x@kunde.de>", None);
    let mut i = input(&t, Some(&by_name), None, &queries);
    (i.owner_id, i.customer_id, i.links) = (None, Some(5), Some(&links));
    let p = proposal(&i);
    assert_eq!(key_of(&p, "owner"), Some(KeyValue::Link(label("Julia Agent"))), "an owner with no id is not guessed by name");
    assert_eq!(key_of(&p, "people"), Some(KeyValue::Links(vec![link(5, "Max Mustermann"), label("Julia Agent"), label("Twin Name")])), "a name that two contacts have is text");
    // a stranger, a robot (no contact) and a user the token could not read are text: a reference with no family
    let a = authored("Ann Stranger <ann@example.org>", Some(77));
    let mut i = input(&t, Some(&a), None, &queries);
    (i.owner_id, i.customer_id, i.links) = (Some(77), Some(78), Some(&links));
    i.customer = Some(Some("Robot".into()));
    let p = proposal(&i);
    assert_eq!(key_of(&p, "customer"), Some(KeyValue::Link(label("Robot"))));
    assert_eq!(key_of(&p, "owner"), Some(KeyValue::Link(label("Julia Agent"))), "an id with no contact");
    assert_eq!(key_of(&p, "people"), Some(KeyValue::Links(vec![label("Robot"), label("Julia Agent"), label("Ann Stranger")])));
    assert!(users_named(&i).is_empty());
    // a bare address or a login is no name worth a property, and "via" cuts the agent's reply
    let a = authored("Julia Agent via Support <support@example.com>", None);
    let mut i = input(&t, Some(&a), None, &queries);
    (i.owner_id, i.customer_id, i.links) = (Some(7), None, Some(&links));
    i.customer = Some(Some("max@kunde.example".into()));
    i.owner = Some(None);
    assert_eq!(key_of(&proposal(&i), "people"), Some(KeyValue::Links(vec![link(7, "Julia Agent")])));
    // a person who is no one (the system user) is an empty text, so the key is left out; and no contacts at all is text as before
    let mut i = input(&t, Some(&a), None, &queries);
    i.owner = Some(None);
    assert_eq!(key_of(&proposal(&i), "owner"), Some(KeyValue::Text(String::new())));
    assert_eq!(key_of(&proposal(&i), "people"), Some(KeyValue::List(names(&["Max Mustermann", "Julia Agent"]))));
    // only the keys change when the articles were not read: no `people`, and no user is named
    let mut i = input(&t, None, None, &queries);
    (i.owner_id, i.links) = (Some(7), Some(&links));
    assert!(key_of(&proposal(&i), "people").is_none());
    assert_eq!(users_named(&i), [7]);
}

// spec: ZAM-134
#[test]
fn zam_134_each_article_is_a_callout_of_its_kind() {
    let cases = [
        ("Customer", false, "zammad-in", "From the customer"),
        ("Agent", false, "zammad-out", "To the customer"),
        ("Agent", true, "zammad-internal", "Internal"),
        ("Customer", true, "zammad-internal", "Internal"),
        ("System", true, "zammad-internal", "Internal"),
        ("System", false, "zammad-system", "System"),
        ("", false, "zammad-system", "System"),
    ];
    let t = ticket(4711, "VPN");
    for (sender, internal, word, title) in cases {
        let mut a = arts(&[(11, "text")]);
        a[0].article.sender = sender.into();
        a[0].article.internal = internal;
        let p = proposal(&input(&t, Some(&a), None, &[]));
        assert_eq!(p.sections[0].callout, Some(shale_source_protocol::SectionCallout { word: word.into(), title: title.into() }), "{sender} {internal}");
        p.validate().unwrap();
    }
}
