//! Zammad's layout as the fixture of the generic code's tests (#1020): what the add-on `zammad` sends for a ticket (the proposal of
//! `crates/shale-addon-zammad`), so the same ticket can go through the host's merge and the bytes be compared with the golden files of
//! the notes of the built-in Zammad (`compare_tests`), and small proposals for the tests of the services. Test code only.

use serde_json::json;
use shale_addon_zammad::client::{Article, Ticket};
use shale_addon_zammad::clock::Zone;
use shale_addon_zammad::note::{ArticleFiles, ArticleIn, TicketIn};
use shale_source_protocol::{BodyKind, KeyValue, LayoutKey, LayoutProposal, LayoutSection, NoteLink, SectionBody};
use std::sync::OnceLock;

pub fn ticket(id: u64, title: &str) -> Ticket {
    let raw = json!({"id": id, "number": format!("2026{id:04}"), "title": title, "state": "open", "priority": "2 normal", "group": "2nd Level",
        "organization": "Kunde GmbH", "created_at": "2026-10-14T08:00:00.000Z", "updated_at": "2026-10-20T09:30:00.000Z", "close_at": null, "article_count": 1, "vip_level": "gold"});
    Ticket { id, number: format!("2026{id:04}"), title: title.into(), state: "open".into(), updated_at: "2026-10-20T09:30:00.000Z".into(), raw }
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
    list.iter().map(|(id, body)| ArticleIn { article: article(*id, body), files: ArticleFiles::default() }).collect()
}

pub fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn utc() -> &'static Zone {
    static UTC: OnceLock<Zone> = OnceLock::new();
    UTC.get_or_init(Zone::utc)
}

pub fn input<'a>(t: &'a Ticket, articles: Option<&'a [ArticleIn]>, tags: Option<&'a [String]>, queries: &'a [String]) -> TicketIn<'a> {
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

fn text(v: &str) -> KeyValue {
    KeyValue::Text(v.to_string())
}

fn key(k: &str, value: KeyValue) -> LayoutKey {
    LayoutKey { key: k.into(), value }
}

/// What the add-on sends for the ticket of `t`: the owned parts of its note and the sections of its articles, without the callouts of the articles
/// (ZAM-134; `callout_tests`): the golden files of the built-in Zammad have none.
pub fn proposal(t: &TicketIn) -> LayoutProposal {
    let mut p = shale_addon_zammad::note::proposal(t);
    p.sections.iter_mut().for_each(|s| s.callout = None);
    p
}

/// A section with a plain id and body, for the small tests.
pub fn section(id: &str, body: &str) -> LayoutSection {
    LayoutSection { id: id.into(), heading: "Ann, 2026-11-02 10:00, mail".into(), block: vec![format!("id: {id}"), "from: Ann".into()], body: SectionBody { kind: BodyKind::Text, text: body.into() }, callout: None }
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
        update_only: false,
    }
}
