//! Zammad's layout as the fixture of the generic code's tests (#1020): what the add-on `zammad` sends for a ticket, built
//! from today's `zammad::note` types, so the same ticket can go through both renderers and the bytes be compared while
//! both exist. Test code only; it goes with `src/zammad/` when the app switches to the add-on.

use crate::zammad::client::{Article, Ticket};
use crate::zammad::note::{self, ArticleIn, TicketIn};
use serde_json::json;
use shale_source_protocol::{BodyKind, KeyValue, LayoutKey, LayoutProposal, LayoutSection, NoteLink, SectionBody};
use std::collections::BTreeSet;

pub fn ticket(id: u64, title: &str) -> Ticket {
    let raw = json!({"id": id, "number": format!("2026{id:04}"), "title": title, "state": "open", "priority": "2 normal", "group": "2nd Level",
        "organization": "Kunde GmbH", "created_at": "2026-10-14T08:00:00.000Z", "updated_at": "2026-10-20T09:30:00.000Z", "close_at": null, "article_count": 1, "vip_level": "gold"});
    Ticket { id, number: format!("2026{id:04}"), title: title.into(), state: "open".into(), updated_at: "2026-10-20T09:30:00.000Z".into(), tags: vec![], raw }
}

pub fn article(id: u64, body: &str) -> Article {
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

pub fn arts(list: &[(u64, &str)]) -> Vec<ArticleIn> {
    list.iter().map(|(id, body)| ArticleIn { article: article(*id, body), atts: vec![] }).collect()
}

pub fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

pub fn input<'a>(t: &'a Ticket, articles: Option<&'a [ArticleIn]>, tags: Option<&'a [String]>, queries: &'a [String]) -> TicketIn<'a> {
    TicketIn { account: "Work", base_url: "https://zammad.example/", ticket: t, tags, queries, extra: &[], owner: Some("Julia Agent".into()), customer: Some("Max Mustermann".into()), articles, links: None }
}

fn text(v: &str) -> KeyValue {
    KeyValue::Text(v.to_string())
}

fn key(k: &str, value: KeyValue) -> LayoutKey {
    LayoutKey { key: k.into(), value }
}

/// What the add-on sends for the ticket of `t`: the owned parts of its note, no files. A part the run does not have (the
/// tags, the articles, a name) is absent, which keeps the note's value.
pub fn proposal(t: &TicketIn) -> LayoutProposal {
    let tk = t.ticket;
    let url = note::ticket_url(t.base_url, tk.id);
    let time = |k: &str| {
        let v = note::text_of(&tk.raw, k);
        if v.is_empty() {
            v
        } else {
            note::iso_seconds(&v)
        }
    };
    let authors: Vec<String> = t.articles.map(|a| a.iter().map(|x| note::name_of(&x.article.from)).collect()).unwrap_or_default();
    let mut keys = vec![
        key("type", text("zammad-ticket")),
        key("zammad-account", text(t.account)),
        key("zammad-id", KeyValue::Number(tk.id.into())),
        key("zammad-url", text(&url)),
        key("number", KeyValue::Quoted(tk.number.clone())),
        key("title", text(&tk.title)),
        key("state", text(&tk.state)),
        key("priority", text(&note::text_of(&tk.raw, "priority"))),
        key("group", text(&note::text_of(&tk.raw, "group"))),
    ];
    keys.extend(t.owner.as_deref().map(|o| key("owner", text(o))));
    keys.extend(t.customer.as_deref().map(|c| key("customer", text(c))));
    // (the people of a ticket are its customer, its owner and the authors it has; an empty list is left out by the merge)
    keys.push(key("people", KeyValue::List(note::people(t, &authors))));
    keys.push(key("organization", text(&note::text_of(&tk.raw, "organization"))));
    if let Some(tags) = t.tags {
        let set: BTreeSet<String> = tags.iter().filter_map(|x| note::tag_entry(x)).collect();
        keys.push(key("tags", KeyValue::List(set.into_iter().collect())));
    }
    keys.push(key("created", text(&time("created_at"))));
    keys.push(key("updated", text(&time("updated_at"))));
    keys.push(key("closed", text(&time("close_at"))));
    keys.push(key("articles", KeyValue::Number(0.into())));
    keys.push(key("zammad-queries", KeyValue::List(t.queries.to_vec())));
    keys.push(key("zammad-updated-at", text(&tk.updated_at)));
    let late_keys = t
        .extra
        .iter()
        .filter_map(|name| match &tk.raw[name.as_str()] {
            serde_json::Value::String(s) if !s.is_empty() => Some(key(&note::extra_key(name), text(s))),
            serde_json::Value::Number(n) => Some(key(&note::extra_key(name), KeyValue::Number(n.clone()))),
            serde_json::Value::Array(a) if !a.is_empty() => Some(key(&note::extra_key(name), KeyValue::List(a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()))),
            _ => None,
        })
        .collect();
    let sections = t.articles.map(|list| list.iter().map(|a| section_of(&a.article)).collect()).unwrap_or_default();
    LayoutProposal { keys, late_keys, title: tk.title.clone(), sections, files: vec![], too_big: vec![], name: format!("{} {}", tk.number, tk.title), month: "2026-10".into() }
}

/// The section of an article as the add-on sends it.
pub fn section_of(a: &Article) -> LayoutSection {
    // (as the add-on sends it: the author as Zammad says it on one line, which the host makes inert, EXT-116)
    let heading = format!("{}{}", crate::remote_text::plain_name(&note::author(a)), note::heading_tail(a));
    let block = note::block(a, &[]);
    let lines: Vec<String> = block.lines().skip(1).take_while(|l| *l != "```").map(str::to_string).collect();
    let kind = if a.content_type.trim().to_ascii_lowercase().starts_with("text/html") { BodyKind::Html } else { BodyKind::Text };
    LayoutSection { id: a.id.to_string(), heading, block: lines, body: SectionBody { kind, text: a.body.clone() } }
}

/// A section with a plain id and body, for the small tests.
pub fn section(id: &str, body: &str) -> LayoutSection {
    LayoutSection { id: id.into(), heading: "Ann, 2026-11-02 10:00, mail".into(), block: vec![format!("id: {id}"), "from: Ann".into()], body: SectionBody { kind: BodyKind::Text, text: body.into() } }
}

/// What the add-on sends for the contact (a Zammad user) `id` of the account `Work`, a note of the family `contact` (EXT-111).
pub fn contact_item(id: u64, name: &str, emails: &[&str]) -> LayoutProposal {
    LayoutProposal {
        keys: vec![
            key("type", text("zammad-contact")),
            key("zammad-account", text("Work")),
            key("zammad-user-id", KeyValue::Number(id.into())),
            key("name", text(name)),
            key("emails", KeyValue::List(emails.iter().map(|e| e.to_string()).collect())),
            key("zammad-updated-at", text("2026-12-01T00:00:00Z")),
        ],
        title: name.into(),
        name: name.into(),
        month: "2026-12".into(),
        ..LayoutProposal::default()
    }
}

/// A reference to the contact `id` of the account `Work` (EXT-113).
pub fn contact_link(id: u64, name: &str) -> NoteLink {
    NoteLink { label: name.into(), family: Some("contact".into()), keys: vec![key("zammad-account", text("Work")), key("zammad-user-id", KeyValue::Number(id.into()))] }
}

/// The proposal of an item of the account `Work` with this id and title, with the list keys of the layout filled.
pub fn item(id: u64, title: &str) -> LayoutProposal {
    let mut p = sample();
    for (k, value) in [("zammad-id", KeyValue::Number(id.into())), ("number", KeyValue::Quoted(format!("2026{id:04}"))), ("title", text(title))] {
        p.keys.iter_mut().find(|x| x.key == k).expect("a key of the sample").value = value;
    }
    p.keys.push(key("zammad-queries", KeyValue::List(vec!["a".into(), "b".into()])));
    p.keys.push(key("zammad-updated-at", text("2026-10-20T09:30:00.000Z")));
    p.title = title.to_string();
    p.name = format!("2026{id:04} {title}");
    p
}

/// A small proposal that passes the layout check.
pub fn sample() -> LayoutProposal {
    LayoutProposal {
        keys: vec![
            key("type", text("zammad-ticket")),
            key("zammad-account", text("Work")),
            key("zammad-id", KeyValue::Number(4711.into())),
            key("number", KeyValue::Quoted("20264711".into())),
            key("title", text("Printer")),
            key("tags", KeyValue::List(vec!["zammad/hw".into()])),
            key("articles", KeyValue::Number(0.into())),
        ],
        late_keys: vec![],
        title: "Printer".into(),
        sections: vec![section("1", "The printer is broken.")],
        files: vec![],
        too_big: vec![],
        name: "20264711 Printer".into(),
        month: "2026-10".into(),
    }
}
