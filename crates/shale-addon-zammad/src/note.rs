//! The owned parts of a ticket note (ADR-0054 §4, ZAM-050 to ZAM-052, ZAM-055, ZAM-057, EXT-095, EXT-096): what the add-on
//! proposes to the host as a **layout proposal**: the keys it owns with typed values, the `# ` title, the article sections
//! (id, heading, block lines, the **unconverted body** with its kind), the files as lazy requests, the name hint and the
//! month of creation in the computer's zone. Pure data in, data out: the same ticket gives the same proposal (no time of
//! the sync in it). The merge with the person's note, the fingerprint, the conflict copy, the conversion of the body and
//! the writing of the files are the host's (EXT-097, EXT-098, EXT-100, EXT-101); this module never sees a note.

use crate::client::{Article, Ticket};
use crate::clock::{iso_seconds, Zone};
use crate::people::ContactLinks;
use serde_json::Value;
use shale_source_protocol::{BodyKind, FileRequest, KeyValue, LayoutKey, LayoutProposal, LayoutSection, SectionBody, SectionCallout, TooBigFile, MAX_BLOCK_LINES, MAX_FILES, MAX_SECTION_TEXT};
use std::collections::BTreeSet;

/// The prefix of a Zammad tag in `tags` (ZAM-055).
pub const TAG_PREFIX: &str = "zammad/";
/// The largest a message may be (one line of at most 1 MiB, EXT-003): a note whose proposal would be bigger is sent in parts.
const PART_LIMIT: usize = 900 * 1024;
/// The longest a value of a block line is cut to, in bytes: a line of a proposal is at most 4 KiB, and quoting at most doubles a value.
const LINE_BYTES: usize = 1800;
/// The longest the part of a heading that names the author is cut to, in bytes.
const WHO_BYTES: usize = 3000;
/// The most bytes the `attachments:` line of a block holds: the names are for the reader, so a ticket with very many files lists the first.
const ATTACHMENTS_BYTES: usize = 3000;

/// What the files of one article came to as the proposal lists them (EXT-101).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArticleFiles {
    /// the files the host fetches when the section is new or changed
    pub files: Vec<FileRequest>,
    /// the files over the cap, with the address to open them
    pub too_big: Vec<TooBigFile>,
}

/// An article and its files.
#[derive(Clone, Debug)]
pub struct ArticleIn {
    pub article: Article,
    pub files: ArticleFiles,
}

/// A person of the ticket as far as the token could read it: `None` was not asked for or could not be read (the note keeps
/// what it has), `Some(None)` is no person (the system user, an id that is not set), `Some(Some(name))` is named.
pub type PersonName = Option<Option<String>>;

/// Everything the proposal needs of a ticket.
pub struct TicketIn<'a> {
    pub account: &'a str,
    pub base_url: &'a str,
    pub ticket: &'a Ticket,
    /// the tags; None: the token may not read tags, or they were not asked for (the note keeps its Zammad tags)
    pub tags: Option<&'a [String]>,
    /// the names of the queries that found the ticket now; the host keeps the note's earlier ones too
    pub queries: &'a [String],
    /// the custom ticket attributes to write (ZAM-057)
    pub extra: &'a [String],
    pub owner: PersonName,
    pub customer: PersonName,
    /// the type of the ticket's state, `open`, `pending` or `closed` (ZAM-059); None: the states could not be read or the type is not
    /// known, and the note keeps what it has
    pub state_type: Option<&'a str>,
    /// the Zammad users of the owner and of the customer
    pub owner_id: Option<u64>,
    pub customer_id: Option<u64>,
    /// the people that have a contact note: with it the people of the ticket are references to the notes of the family `contact`
    /// (ZAM-056, EXT-113); None: the contacts are not written, and the people are text
    pub links: Option<&'a ContactLinks>,
    /// the articles; None: only the keys change, the sections of the note stay as they are
    pub articles: Option<&'a [ArticleIn]>,
    pub zone: &'a Zone,
}

/// The address of a ticket in Zammad's web interface.
pub fn ticket_url(base: &str, id: u64) -> String {
    format!("{}/#ticket/zoom/{id}", base.trim_end_matches('/'))
}

// ---------------------------------------------------------------- values

/// Whether a value can be written as a plain YAML scalar.
fn plain_ok(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    if s.is_empty() || s != s.trim() || s.contains(['\n', '\r', '\t']) || s.contains(": ") || s.contains(" #") || s.ends_with(':') || s.contains(['[', ']', '{', '}', ',', '`', '"']) {
        return false;
    }
    if s.starts_with(['-', '?', ':', '#', '&', '*', '!', '|', '>', '\'', '%', '@', '`', '<']) {
        return false;
    }
    if matches!(low.as_str(), "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "y" | "n" | "~") {
        return false;
    }
    // a number is a number, not text (a ticket number is quoted by its caller)
    low.parse::<f64>().is_err()
}

/// A value of a block line: plain when it can be, else in double quotes on one line. (The host writes the values of the
/// keys with the same rule, EXT-096; the lines of a section's block are the add-on's own.)
pub fn scalar(s: &str) -> String {
    let one: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string();
    if plain_ok(&one) {
        one
    } else {
        format!("\"{}\"", one.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// A list value of a block line.
pub fn flow_list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|i| scalar(i)).collect::<Vec<_>>().join(", "))
}

/// A Zammad tag as an entry of `tags` (ZAM-055): link-safe, prefixed.
pub fn tag_entry(tag: &str) -> Option<String> {
    let mut out = String::new();
    for c in tag.trim().chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    // (a tag is a short word; a longer one is cut so that the entry stays what a value of the proposal may hold)
    let out = cut(out.trim_matches('-'), 200).trim_end_matches('-');
    (!out.is_empty()).then(|| format!("{TAG_PREFIX}{out}"))
}

/// A text of at most `n` bytes, cut at a character.
pub(crate) fn cut(s: &str, n: usize) -> &str {
    let mut end = s.len().min(n);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// A text with its control characters made spaces and the outer spaces dropped: one line.
pub(crate) fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

/// The name of an address header: `Max <max@x.de>` gives `Max`, a bare address stays.
pub fn name_of(header: &str) -> String {
    let h = header.trim();
    let name = match h.find('<') {
        Some(i) if i > 0 => h[..i].trim().trim_matches('"').trim(),
        _ => h,
    };
    one_line(name)
}

fn kind_word(a: &Article) -> String {
    if a.internal {
        return "internal note".into();
    }
    match a.kind.as_str() {
        "email" => "mail".into(),
        "" => "note".into(),
        other => other.to_string(),
    }
}

/// The heading of one article without its number, which is the host's: `Max Mustermann, 2026-10-14 08:00, mail` (ZAM-051).
pub fn heading(a: &Article, zone: &Zone) -> String {
    let who = [name_of(&a.from), a.created_by.trim().to_string(), a.sender.trim().to_string()].into_iter().find(|w| !w.is_empty()).unwrap_or_default();
    one_line(&format!("{}, {}, {}", cut(&who, WHO_BYTES), zone.heading_time(&a.created_at), cut(&kind_word(a), 200)))
}

/// The name of a file as the note shows it: as Zammad has it, or `file-<id>`.
pub fn file_name_of(a: &crate::client::Attachment) -> String {
    if a.filename.trim().is_empty() {
        format!("file-{}", a.id)
    } else {
        a.filename.trim().to_string()
    }
}

/// The lines of the metadata block of an article, the `id:` line first (ZAM-051).
pub fn block_lines(a: &Article) -> Vec<String> {
    let mut out = vec![format!("id: {}", a.id)];
    let mut line = |k: &str, v: &str| {
        if !v.trim().is_empty() {
            out.push(format!("{k}: {}", scalar(cut(v, LINE_BYTES))));
        }
    };
    line("sender", &a.sender);
    line("type", &a.kind);
    out.push(format!("internal: {}", a.internal));
    let mut line = |k: &str, v: &str| {
        if !v.trim().is_empty() {
            out.push(format!("{k}: {}", scalar(cut(v, LINE_BYTES))));
        }
    };
    line("from", &a.from);
    line("to", &a.to);
    line("cc", &a.cc);
    line("subject", &a.subject);
    let date = iso_seconds(&a.created_at);
    if !date.is_empty() {
        out.push(format!("date: {}", scalar(&date)));
    }
    let mut names: Vec<String> = Vec::new();
    let mut used = 0;
    for f in &a.attachments {
        let name = cut(&file_name_of(f), 200).to_string();
        used += name.len() * 2 + 4;
        if used > ATTACHMENTS_BYTES {
            break;
        }
        names.push(name);
    }
    if !names.is_empty() {
        out.push(format!("attachments: {}", flow_list(&names)));
    }
    out.truncate(MAX_BLOCK_LINES);
    out
}

/// How the host converts the body (EXT-100): the article's HTML, or a plain-text body.
pub fn body_kind(content_type: &str) -> BodyKind {
    if content_type.trim().to_ascii_lowercase().starts_with("text/html") {
        BodyKind::Html
    } else {
        BodyKind::Text
    }
}

/// A body as the proposal carries it: unconverted, at most what a section may hold, and a literal `{{file:` of the author
/// made harmless with a zero-width space, so that it is not taken for the placeholder of a file (EXT-096).
fn body_text(body: &str) -> String {
    let body = body.replace("{{file:", "{{\u{200b}file:");
    let mut end = body.len().min(MAX_SECTION_TEXT);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    body[..end].to_string()
}

/// The callout of an article's kind (ZAM-134): internal first, then the sender.
pub fn callout_of(a: &Article) -> SectionCallout {
    let (word, title) = match a.sender.trim() {
        _ if a.internal => ("zammad-internal", "Internal"),
        "Customer" => ("zammad-in", "From the customer"),
        "Agent" => ("zammad-out", "To the customer"),
        _ => ("zammad-system", "System"),
    };
    SectionCallout { word: word.into(), title: title.into() }
}

fn section(a: &ArticleIn, zone: &Zone) -> LayoutSection {
    LayoutSection {
        callout: Some(callout_of(&a.article)),
        id: a.article.id.to_string(),
        heading: heading(&a.article, zone),
        block: block_lines(&a.article),
        body: SectionBody { kind: body_kind(&a.article.content_type), text: body_text(&a.article.body) },
    }
}

// ---------------------------------------------------------------- the keys

fn text_of(v: &Value, key: &str) -> String {
    match &v[key] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// The name of a person for `people`: an agent's reply says "Julia Agent via Support"; a bare address or a login is not a name worth a
/// property.
fn person_label(p: &str) -> Option<String> {
    let p = cut(p.split(" via ").next().unwrap_or("").trim(), 200);
    (!p.is_empty() && !p.contains('@')).then(|| p.to_string())
}

/// The people the note names: the customer, the owner and the authors of the articles (by name).
pub(crate) fn people_of(customer: Option<&str>, owner: Option<&str>, authors: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in [customer, owner].into_iter().flatten().map(str::to_string).chain(authors.iter().cloned()) {
        if let Some(p) = person_label(&p).filter(|p| !out.iter().any(|o| o.eq_ignore_ascii_case(p))) {
            out.push(p);
        }
    }
    out
}

/// A person of `people`: the name, and the user when the person has a contact note.
struct Entry {
    label: String,
    user: Option<u64>,
}

/// The people of a ticket as the proposal sends them (ZAM-056): the customer, the owner and the authors of the articles, each with the user
/// that has a contact note. The customer and the owner are known by their ids. An author is found by the article's `created_by_id`; only
/// when Zammad gives none, by the name in the header when one contact has it. The system user, a robot, an address and a user the token
/// may not read have no contact and stay text. Two entries are one when they are the same user, or the same name for people with no
/// contact.
fn people_entries(t: &TicketIn, authors: &[(String, Option<u64>)]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let named = [(t.customer.clone().flatten(), t.customer_id), (t.owner.clone().flatten(), t.owner_id)];
    let named = named.into_iter().filter_map(|(p, id)| p.map(|p| (p, id, false)));
    for (p, id, by_name) in named.chain(authors.iter().map(|(p, id)| (p.clone(), *id, true))) {
        let Some(label) = person_label(&p) else { continue };
        let user = t.links.and_then(|l| match id {
            Some(id) => l.has(id).then_some(id),
            None => by_name.then(|| l.named(&label)).flatten(),
        });
        let label = match (t.links, user) {
            (Some(l), Some(_)) => l.link(t.account, user, &label).label,
            _ => label,
        };
        let same = |o: &Entry| if user.is_some() || o.user.is_some() { o.user == user } else { o.label.eq_ignore_ascii_case(&label) };
        if !out.iter().any(same) {
            out.push(Entry { label, user });
        }
    }
    out
}

/// The users of the contacts a ticket links to, in the order of their ids: the owner, the customer and the people (ZAM-048: the
/// retention knows which contacts a ticket from the horizon on keeps without reading a note).
pub fn users_named(t: &TicketIn) -> Vec<u64> {
    let authors: Vec<(String, Option<u64>)> = t.articles.unwrap_or(&[]).iter().map(|a| (name_of(&a.article.from), a.article.created_by_id)).collect();
    let mut users: Vec<u64> = people_entries(t, &authors).into_iter().filter_map(|e| e.user).collect();
    users.extend([t.owner_id, t.customer_id].into_iter().flatten().filter(|id| t.links.is_some_and(|l| l.has(*id))));
    users.sort_unstable();
    users.dedup();
    users
}

/// The key of a custom ticket attribute in the note (ZAM-057); None for a name that cannot be a key.
fn extra_key(name: &str) -> Option<String> {
    let key = format!("zammad-{}", name.trim().to_ascii_lowercase().replace(' ', "-"));
    (key.len() <= 64 && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))).then_some(key)
}

fn key(name: &str, value: KeyValue) -> LayoutKey {
    LayoutKey { key: name.into(), value }
}

fn text(name: &str, value: &str) -> LayoutKey {
    key(name, KeyValue::Text(cut(&one_line(value), 4000).to_string()))
}

/// The key of the owner or the customer: a reference to the person's contact note when there are contacts (a person with none is a
/// reference that names no family, which stays text), else the name as text.
fn person(name: &str, who: &PersonName, user: Option<u64>, t: &TicketIn) -> Option<LayoutKey> {
    let who = who.as_ref()?;
    let label = who.as_deref().map(|w| cut(&one_line(w), 4000).to_string()).filter(|w| !w.is_empty());
    Some(match (t.links, label) {
        (Some(l), Some(label)) => key(name, KeyValue::Link(l.link(t.account, user, &label))),
        (_, label) => text(name, &label.unwrap_or_default()),
    })
}

/// The owned keys of the ticket, in the order of ADR-0054 §4.2 (ZAM-050). A key without a value is left out by the host
/// (an empty text); a key that is not here keeps the note's value.
fn keys(t: &TicketIn, authors: Option<&[(String, Option<u64>)]>) -> Vec<LayoutKey> {
    let tk = t.ticket;
    let url = ticket_url(t.base_url, tk.id);
    let time = |k: &str| {
        let v = text_of(&tk.raw, k);
        if v.is_empty() {
            v
        } else {
            iso_seconds(&v)
        }
    };
    let mut out = vec![
        text("type", "zammad-ticket"),
        text("zammad-account", t.account),
        key("zammad-id", KeyValue::Number(tk.id.into())),
        text("zammad-url", &url),
        key("number", KeyValue::Quoted(tk.number.replace('"', ""))),
        text("title", &tk.title),
        text("state", &tk.state),
    ];
    out.extend(t.state_type.map(|s| text("zammad-state-type", s)));
    out.extend([text("priority", &text_of(&tk.raw, "priority")), text("group", &text_of(&tk.raw, "group"))]);
    out.extend(person("owner", &t.owner, t.owner_id, t));
    out.extend(person("customer", &t.customer, t.customer_id, t));
    if let Some(authors) = authors {
        let entries = people_entries(t, authors);
        if !entries.is_empty() {
            let value = match t.links {
                Some(l) => KeyValue::Links(entries.iter().map(|e| l.link(t.account, e.user, &e.label)).collect()),
                None => KeyValue::List(entries.into_iter().map(|e| e.label).collect()),
            };
            out.push(key("people", value));
        }
    }
    out.push(text("organization", &text_of(&tk.raw, "organization")));
    if let Some(list) = t.tags {
        // the Zammad tags, sorted by their bytes and without a repeat; the person's own tags are the host's to keep
        let owned: BTreeSet<String> = list.iter().filter_map(|x| tag_entry(x)).collect();
        out.push(key("tags", KeyValue::List(owned.into_iter().collect())));
    }
    out.push(text("created", &time("created_at")));
    out.push(text("updated", &time("updated_at")));
    out.push(text("closed", &time("close_at")));
    // the count of the sections is the host's (EXT-097 d): the key only says where it stands, as it always stood, between the
    // dates and the queries; the number here is replaced by the host's count of the owned sections
    out.push(key("articles", KeyValue::Number(0.into())));
    out.push(key("zammad-queries", KeyValue::List(t.queries.to_vec())));
    out.push(text("zammad-updated-at", &tk.updated_at));
    out
}

/// The custom ticket attributes the account names, as the late keys (ZAM-057): only those that the ticket has with a value.
fn late_keys(t: &TicketIn, taken: &[LayoutKey]) -> Vec<LayoutKey> {
    let mut out: Vec<LayoutKey> = Vec::new();
    for name in t.extra {
        let Some(k) = extra_key(name) else { continue };
        if taken.iter().chain(&out).any(|o| o.key == k) {
            continue;
        }
        let value = match &t.ticket.raw[name.as_str()] {
            Value::String(s) if !s.is_empty() => KeyValue::Text(cut(&one_line(s), 4000).to_string()),
            Value::Number(n) => KeyValue::Number(n.clone()),
            Value::Bool(b) => KeyValue::Bool(*b),
            Value::Array(a) if !a.is_empty() => KeyValue::List(a.iter().filter_map(|x| x.as_str().map(|s| cut(&one_line(s), 4000).to_string())).collect()),
            _ => continue,
        };
        out.push(LayoutKey { key: k, value });
    }
    out
}

/// The name hint of a new note: `<number> <title>`, frozen at creation (EXT-099); a ticket without a number says `ticket <id>`.
fn name_hint(tk: &Ticket) -> String {
    let number = crate::names::portable_name(&tk.number, 40);
    let prefix = if number.trim().is_empty() { format!("ticket {} ", tk.id) } else { format!("{number} ") };
    let title = crate::names::portable_name(one_line(&tk.title).as_str(), 127usize.saturating_sub(3 + prefix.len()));
    if title.trim().is_empty() {
        prefix.trim_end().to_string()
    } else {
        format!("{prefix}{title}")
    }
}

/// The proposal for the note of a ticket (EXT-096): new, or the update of one that exists: the host decides which, by the
/// identity keys. With `articles` it carries every section and the files of each; without, only the keys and the title.
pub fn proposal(t: &TicketIn) -> LayoutProposal {
    let tk = t.ticket;
    let authors: Option<Vec<(String, Option<u64>)>> = t.articles.map(|arts| arts.iter().map(|a| (name_of(&a.article.from), a.article.created_by_id)).collect());
    let keys = keys(t, authors.as_deref());
    let late_keys = late_keys(t, &keys);
    let mut sections = Vec::new();
    let (mut files, mut too_big) = (Vec::new(), Vec::new());
    for a in t.articles.unwrap_or(&[]) {
        sections.push(section(a, t.zone));
        files.extend(a.files.files.iter().cloned());
        too_big.extend(a.files.too_big.iter().cloned());
    }
    // (a ticket with more files than a proposal may list keeps the first ones; the others are not lost from Zammad)
    files.truncate(MAX_FILES);
    too_big.truncate(MAX_FILES - files.len());
    LayoutProposal { keys, late_keys, title: cut(&one_line(&tk.title), 1000).to_string(), sections, files, too_big, name: name_hint(tk), month: t.zone.month_of_created(tk.raw["created_at"].as_str().unwrap_or("")), update_only: false }
}

/// The size of a value as JSON, in bytes.
fn size<T: serde::Serialize + ?Sized>(v: &T) -> usize {
    serde_json::to_vec(v).map_or(0, |b| b.len())
}

/// The key that `vault/list` shows the sync by (EXT-102): a ticket whose note has the ticket's `updated_at` is as the note has it.
pub const UPDATED_AT: &str = "zammad-updated-at";

/// The proposal as the messages that carry it (EXT-096): one, or, when a note's sections would not fit in one line of the
/// protocol, several in order. **The first part carries the keys, the title and the first sections; a part after the first carries
/// only additional sections with their files**, which the host appends to the note (EXT-097 c: a section the proposal does not name
/// stays, a new one is appended with the next number); its keys and its title are empty, which keep the note's. The last part
/// also carries `zammad-updated-at`, which the first one leaves out, so that a run that stopped between two parts is proposed again
/// by the next run instead of being taken for done.
pub fn parts(p: LayoutProposal) -> Vec<LayoutProposal> {
    if p.sections.is_empty() || size(&p) <= PART_LIMIT {
        return vec![p];
    }
    let stamp: Vec<LayoutKey> = p.keys.iter().filter(|k| k.key == UPDATED_AT).cloned().collect();
    let first = LayoutProposal { keys: p.keys.iter().filter(|k| k.key != UPDATED_AT).cloned().collect(), sections: vec![], files: vec![], too_big: vec![], ..p.clone() };
    let later = LayoutProposal { keys: vec![], late_keys: vec![], title: String::new(), sections: vec![], files: vec![], too_big: vec![], ..p.clone() };
    let mut out: Vec<LayoutProposal> = Vec::new();
    let mut used = size(&first);
    for s in p.sections {
        let files: Vec<FileRequest> = p.files.iter().filter(|f| f.section == s.id).cloned().collect();
        let too_big: Vec<TooBigFile> = p.too_big.iter().filter(|f| f.section == s.id).cloned().collect();
        let weight = size(&s) + size(&files) + size(&too_big);
        if !out.is_empty() && used + weight <= PART_LIMIT {
            let last = out.len() - 1;
            out[last].sections.push(s);
            out[last].files.extend(files);
            out[last].too_big.extend(too_big);
            used += weight;
        } else if out.is_empty() {
            out.push(LayoutProposal { sections: vec![s], files, too_big, ..first.clone() });
            used += weight;
        } else {
            out.push(LayoutProposal { sections: vec![s], files, too_big, ..later.clone() });
            used = size(&later) + weight;
        }
    }
    if let Some(last) = out.last_mut() {
        last.keys.extend(stamp);
    }
    out
}

#[cfg(test)]
#[path = "note_tests.rs"]
mod tests;
