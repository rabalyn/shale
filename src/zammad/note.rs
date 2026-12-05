//! The note of a ticket (ADR-0054 §4, ZAM-037 to ZAM-039, ZAM-050 to ZAM-052, ZAM-055, ZAM-057): the
//! text of `Zammad-Tickets/<number> <title>.md` made from a ticket, and the update of a note that
//! exists. Pure text in, text out, no files: the same ticket gives the same bytes (no time of the
//! sync in the note), the person's own text is kept byte for byte, and a note whose owned parts the
//! person changed is told apart by its `zammad-hash`, so the caller can keep the person's version
//! as a conflict copy.
//!
//! A note is: the front matter, the `# title` line, the article sections, `## My notes` and what
//! follows it. The sync owns the `zammad-*` keys, the standard keys of the ticket, the title line
//! and the article sections; everything else is the person's.

use super::body::Inline;
use super::client::{iso_utc, parse_iso_utc, Article, Ticket};
use crate::markdown;
use std::collections::{BTreeSet, HashMap};

/// The heading of the part of the note that the sync never touches (ZAM-038).
pub(crate) const MY_NOTES: &str = "## My notes";
/// The fence of the metadata block of an article (ZAM-051).
const FENCE: &str = "```zammad-article";
/// The prefix of a Zammad tag in `tags` (ZAM-055).
const TAG_PREFIX: &str = "zammad/";

/// The standard keys the sync writes (ADR-0054 §4.2, ZAM-050).
const KEYS: [&str; 18] = ["type", "zammad-account", "zammad-id", "zammad-url", "number", "title", "state", "priority", "group", "owner", "customer", "people", "organization", "tags", "created", "updated", "closed", "articles"];
/// The `zammad-*` keys written after the standard keys.
const KEYS_AFTER: [&str; 2] = ["zammad-queries", "zammad-updated-at"];
const HASH_KEY: &str = "zammad-hash";

/// One file of an article, as the note links it (ZAM-053, ZAM-054).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Att {
    /// saved in the vault: the vault-relative path (with `/`), the name as Zammad has it
    Saved { id: u64, rel: String, name: String, image: bool },
    /// the vault held the same bytes already (ZAM-121): not saved again, the link to the existing file with the
    /// attachment's name as its text (IMP-103), made in the vault's link style
    Shared { id: u64, name: String, link: String },
    /// over the cap: not downloaded, the note links back to the ticket
    TooBig { id: u64, name: String, size: u64 },
}

impl Att {
    fn id(&self) -> u64 {
        match self {
            Att::Saved { id, .. } | Att::Shared { id, .. } | Att::TooBig { id, .. } => *id,
        }
    }

    /// The file as the note shows it: an embed for a picture, a link for another file, the link back
    /// to the ticket for one that was not downloaded.
    fn markdown(&self, ticket_url: &str) -> String {
        match self {
            Att::Saved { rel, image: true, .. } => format!("![[{rel}]]"),
            Att::Saved { rel, .. } => format!("[[{rel}]]"),
            Att::Shared { link, .. } => link.clone(),
            Att::TooBig { name, size, .. } => format!("{NOT_DOWNLOADED}{}, {}, {OPEN_IN_ZAMMAD}({ticket_url})", crate::remote_text::neutralise(&crate::remote_text::plain_name(name)), megabytes(*size)),
        }
    }
}

/// How the link of a file that was not downloaded starts (ZAM-053).
const NOT_DOWNLOADED: &str = "Not downloaded: ";
const OPEN_IN_ZAMMAD: &str = "[open in Zammad]";

/// An article and what became of its files.
#[derive(Clone, Debug)]
pub(crate) struct ArticleIn {
    pub(crate) article: Article,
    /// empty for an article the note holds already (its files are not looked at again)
    pub(crate) atts: Vec<Att>,
}

/// Everything the writer needs of a ticket.
pub(crate) struct TicketIn<'a> {
    pub(crate) account: &'a str,
    pub(crate) base_url: &'a str,
    pub(crate) ticket: &'a Ticket,
    /// the tags; None: keep the Zammad tags the note has (the token may not read tags, or they were not asked for)
    pub(crate) tags: Option<&'a [String]>,
    /// the names of the queries that found the ticket now; the note keeps the earlier ones too
    pub(crate) queries: &'a [String],
    /// the custom ticket attributes to write (ZAM-057)
    pub(crate) extra: &'a [String],
    /// the names of the owner and the customer, when they could be read (ZAM-008)
    pub(crate) owner: Option<String>,
    pub(crate) customer: Option<String>,
    /// the people Zammad knows: the lower-case name to the link to their note in the contacts book (ZAM-056); None: the
    /// names stay as they are (the note was not looked at again, or the token may not read users)
    pub(crate) links: Option<&'a HashMap<String, String>>,
    /// the articles; None: keep the sections of the note as they are
    pub(crate) articles: Option<&'a [ArticleIn]>,
}

/// The address of a ticket in Zammad's web interface.
pub(crate) fn ticket_url(base: &str, id: u64) -> String {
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

/// A value of the front matter: plain when it can be, else in double quotes on one line.
pub(crate) fn scalar(s: &str) -> String {
    let one: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string();
    if plain_ok(&one) {
        one
    } else {
        format!("\"{}\"", one.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

pub(crate) fn flow_list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|i| scalar(i)).collect::<Vec<_>>().join(", "))
}

/// A Zammad tag as an entry of `tags` (ZAM-055): link-safe, prefixed.
pub(crate) fn tag_entry(tag: &str) -> Option<String> {
    let mut out = String::new();
    for c in tag.trim().chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-');
    (!out.is_empty()).then(|| format!("{TAG_PREFIX}{out}"))
}

/// `2026-10-14T08:00:00.000Z` as `2026-10-14T08:00:00Z`; a text that is no time stays as it is.
pub(crate) fn iso_seconds(s: &str) -> String {
    parse_iso_utc(s).map_or_else(|| s.trim().to_string(), iso_utc)
}

/// The time in this computer's zone for the heading of an article.
fn local_time(s: &str) -> String {
    let Some(secs) = parse_iso_utc(s) else { return s.trim().to_string() };
    let (days, sod) = crate::time::utc_to_local(secs);
    let (y, m, d) = crate::time::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", sod / 3600, sod % 3600 / 60)
}

/// The month of a ticket's creation in this computer's zone (ZAM-050, ADDON-010): the date levels of its note
/// and of its files folder. `None` when the ticket has no readable creation time. Never the time of the sync.
pub(crate) fn month_of_created(created_at: &str) -> Option<crate::addons::layout::Month> {
    parse_iso_utc(created_at).map(crate::addons::layout::month_of)
}

/// The name of an address header: `Max <max@x.de>` gives `Max`, a bare address stays.
pub(crate) fn name_of(header: &str) -> String {
    let h = header.trim();
    let name = match h.find('<') {
        Some(i) if i > 0 => h[..i].trim().trim_matches('"').trim(),
        _ => h,
    };
    name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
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

/// Who wrote an article, as Zammad says it (not yet made inert).
pub(crate) fn author(a: &Article) -> String {
    [name_of(&a.from), a.created_by.trim().to_string(), a.sender.trim().to_string()].into_iter().find(|w| !w.is_empty()).unwrap_or_default()
}

/// What follows the author in the heading of an article: `, 2026-10-14 08:00, mail`.
pub(crate) fn heading_tail(a: &Article) -> String {
    format!(", {}, {}", local_time(&a.created_at), kind_word(a))
}

/// A heading of one article: `## 1. Max Mustermann, 2026-10-14 08:00, mail` (ZAM-051).
pub(crate) fn heading(n: usize, a: &Article) -> String {
    format!("## {n}. {}{}", crate::remote_text::neutralise(&crate::remote_text::plain_name(&author(a))), heading_tail(a))
}

/// The metadata block of an article (ZAM-051).
pub(crate) fn block(a: &Article, atts: &[Att]) -> String {
    let mut out = format!("{FENCE}\nid: {}\n", a.id);
    let mut line = |k: &str, v: &str| {
        if !v.trim().is_empty() {
            out.push_str(&format!("{k}: {}\n", scalar(v)));
        }
    };
    line("sender", &a.sender);
    line("type", &a.kind);
    out.push_str(&format!("internal: {}\n", a.internal));
    let (from, to, cc, subject) = (a.from.as_str(), a.to.as_str(), a.cc.as_str(), a.subject.as_str());
    let mut line = |k: &str, v: &str| {
        if !v.trim().is_empty() {
            out.push_str(&format!("{k}: {}\n", scalar(v)));
        }
    };
    line("from", from);
    line("to", to);
    line("cc", cc);
    line("subject", subject);
    let date = iso_seconds(&a.created_at);
    if !date.is_empty() {
        out.push_str(&format!("date: {}\n", scalar(&date)));
    }
    let names: Vec<String> = atts
        .iter()
        .map(|x| match x {
            Att::Saved { name, .. } | Att::Shared { name, .. } | Att::TooBig { name, .. } => name.clone(),
        })
        .collect();
    if !names.is_empty() {
        out.push_str(&format!("attachments: {}\n", flow_list(&names)));
    }
    out.push_str("```");
    out
}

fn megabytes(size: u64) -> String {
    format!("{:.1} MB", size as f64 / 1_000_000.0)
}

/// The lines that link the files of an article that are not in its text.
fn att_lines(atts: &[Att], used: &[u64], ticket_url: &str) -> Vec<String> {
    atts.iter().filter(|a| !used.contains(&a.id())).map(|a| format!("- {}", a.markdown(ticket_url))).collect()
}

/// The body of an article with the two lines that would confuse the structure of the note made harmless: a line
/// that is `## My notes` (it would end the sync's part) and one that opens a `zammad-article` block.
fn harmless(body: &str) -> String {
    body.lines().map(|l| if l.trim_end() == MY_NOTES || l.starts_with(FENCE) { format!("\\{l}") } else { l.to_string() }).collect::<Vec<_>>().join("\n")
}

/// One article section: heading, block, body, links to the files.
fn section(n: usize, a: &Article, atts: &[Att], url: &str) -> String {
    let mut out = format!("{}\n\n{}", heading(n, a), block(a, atts));
    // a picture of the text stands where its `<img>` was (ZAM-058); one that was not saved leaves nothing
    let inline: Vec<Inline> = a.attachments.iter().map(|f| Inline { id: f.id, content_id: f.content_id.clone(), md: atts.iter().find(|x| x.id() == f.id).map(|x| x.markdown(url)) }).collect();
    let converted = a.markdown(&inline);
    let body = harmless(&converted.text);
    if !body.trim().is_empty() {
        out.push_str(&format!("\n\n{body}"));
    }
    let lines = att_lines(atts, &converted.used, url);
    if !lines.is_empty() {
        out.push_str(&format!("\n\n{}", lines.join("\n")));
    }
    out
}

// ---------------------------------------------------------------- reading a note

/// One entry of the front matter: its key and its lines as written.
#[derive(Clone, Debug)]
struct Entry {
    key: String,
    lines: Vec<String>,
}

/// One article section of a note.
#[derive(Clone, Debug)]
struct Section {
    id: Option<u64>,
    /// the number in its heading
    n: usize,
    /// heading to last line, without the blank lines after it
    text: String,
}

/// A note as the writer reads it.
#[derive(Clone, Debug)]
pub(crate) struct Existing {
    front: Vec<Entry>,
    /// lines between the front matter and the title (the person's, usually one blank line)
    head: Vec<String>,
    title: String,
    /// lines between the title and the first article (kept as they are)
    intro: Vec<String>,
    sections: Vec<Section>,
    /// `## My notes` and everything after it, or what follows the last article when there is none
    tail: Vec<String>,
    hash: Option<String>,
    values: Vec<(String, Vec<String>)>,
}

fn is_article_heading(lines: &[&str], i: usize) -> Option<usize> {
    let l = lines[i].strip_prefix("## ")?;
    let (num, _) = l.split_once(". ")?;
    let n: usize = num.parse().ok()?;
    let next = lines[i + 1..].iter().find(|l| !l.trim().is_empty())?;
    next.starts_with(FENCE).then_some(n)
}

fn section_id(text: &str) -> Option<u64> {
    let mut lines = text.lines().skip(1).skip_while(|l| !l.starts_with(FENCE));
    lines.next()?;
    lines.take_while(|l| !l.starts_with("```")).find_map(|l| l.strip_prefix("id:").and_then(|v| v.trim().parse().ok()))
}

impl Existing {
    /// Read a note; None when it has no front matter.
    pub(crate) fn parse(text: &str) -> Option<Existing> {
        let n = markdown::front_matter_lines(text);
        if n == 0 {
            return None;
        }
        let all: Vec<&str> = text.split('\n').collect();
        let fm = &all[1..n - 1];
        let mut front: Vec<Entry> = Vec::new();
        for l in fm {
            let top = !l.starts_with([' ', '\t', '-', '#']) && l.contains(':');
            match (top, front.last_mut()) {
                (true, _) => front.push(Entry { key: l.split(':').next().unwrap_or("").trim().to_string(), lines: vec![(*l).to_string()] }),
                (false, Some(e)) => e.lines.push((*l).to_string()),
                (false, None) => {}
            }
        }
        let values = markdown::front_matter_values(text);
        let hash = values.iter().find(|(k, _)| k == HASH_KEY).and_then(|(_, v)| v.first().cloned());
        let body = &all[n.min(all.len())..];
        let (head, title, rest): (Vec<String>, String, &[&str]) = match body.iter().position(|l| l.starts_with("# ")) {
            Some(t) => (body[..t].iter().map(|s| (*s).to_string()).collect(), body[t].to_string(), &body[t + 1..]),
            None => (vec![], String::new(), body),
        };
        // sections: from an article heading to the next one or to `## My notes`
        let first = (0..rest.len()).find(|&i| is_article_heading(rest, i).is_some());
        let my = rest.iter().position(|l| l.trim_end() == MY_NOTES);
        let (intro_end, owned_end) = match (first, my) {
            (Some(f), Some(m)) if m > f => (f, m),
            (Some(f), _) => (f, rest.len()),
            (None, Some(m)) => (m, m),
            (None, None) => (rest.len(), rest.len()),
        };
        let intro: Vec<String> = rest[..intro_end].iter().map(|s| (*s).to_string()).collect();
        let mut sections = Vec::new();
        let mut i = intro_end;
        while i < owned_end {
            let n = is_article_heading(rest, i).unwrap_or(0);
            let mut j = i + 1;
            while j < owned_end && is_article_heading(rest, j).is_none() {
                j += 1;
            }
            let text = rest[i..j].join("\n").trim_end().to_string();
            sections.push(Section { id: section_id(&text), n, text });
            i = j;
        }
        let tail: Vec<String> = rest[owned_end..].iter().map(|s| (*s).to_string()).collect();
        Some(Existing { front, head, title, intro, sections, tail, hash, values })
    }

    /// The values of a key of the front matter.
    fn values(&self, key: &str) -> Vec<String> {
        self.values.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// `zammad-id`.
    #[cfg(test)]
    pub(crate) fn id(&self) -> Option<u64> {
        self.values("zammad-id").first().and_then(|v| v.parse().ok())
    }

    /// `zammad-updated-at`.
    pub(crate) fn updated_at(&self) -> String {
        self.values("zammad-updated-at").first().cloned().unwrap_or_default()
    }

    /// The first value of a key of the front matter.
    pub(crate) fn first(&self, key: &str) -> Option<String> {
        self.values(key).into_iter().next()
    }

    /// `zammad-queries`.
    pub(crate) fn queries(&self) -> Vec<String> {
        self.values("zammad-queries")
    }

    /// The Zammad tags the note has now, as `tags` entries.
    fn zammad_tags(&self) -> Vec<String> {
        self.values("tags").into_iter().filter(|t| t.starts_with(TAG_PREFIX)).collect()
    }

    /// The article ids of the sections, in order.
    #[cfg(test)]
    pub(crate) fn article_ids(&self) -> Vec<u64> {
        self.sections.iter().filter_map(|s| s.id).collect()
    }

    /// What follows `## My notes`, as it is.
    #[cfg(test)]
    pub(crate) fn tail_text(&self) -> String {
        self.tail.join("\n")
    }

    /// The owned parts as one text, for the fingerprint (ZAM-039): the owned entries of the front
    /// matter without the hash itself, the title, the lines under it and the article sections.
    /// `tags` counts with its Zammad entries only.
    fn owned_text(&self) -> String {
        let mut out = String::new();
        for e in &self.front {
            if e.key == HASH_KEY || !is_owned_key(&e.key) {
                continue;
            }
            if e.key == "tags" {
                out.push_str(&format!("tags: {}\n", self.zammad_tags().join(",")));
            } else {
                out.push_str(&e.lines.join("\n"));
                out.push('\n');
            }
        }
        out.push_str(&self.title);
        out.push('\n');
        out.push_str(&self.intro.join("\n"));
        out.push('\n');
        for s in &self.sections {
            out.push_str(&s.text);
            out.push('\n');
        }
        out
    }

    /// The person changed a part the sync owns since it wrote the note (ZAM-039). A note without
    /// its hash cannot be told apart, so it counts as changed.
    pub(crate) fn edited(&self) -> bool {
        self.hash.as_deref() != Some(&fingerprint(&self.owned_text()))
    }

    /// The note holds this article as it is now: the same metadata and the same body (ZAM-037). The
    /// files of an article are not compared: a note that has the article does not look at them again.
    pub(crate) fn has_current(&self, a: &Article) -> bool {
        self.sections.iter().find(|s| s.id == Some(a.id)).is_some_and(|s| core(&s.text) == core(&section(s.n, a, &[], "")))
    }
}

/// A section without its heading, the `attachments:` line of its block and the links to the files
/// that follow the body: what says whether the article is the same.
fn core(section_text: &str) -> String {
    let (mut out, mut in_block) = (Vec::new(), false);
    for (i, l) in section_text.lines().enumerate() {
        if i == 0 {
            continue;
        }
        if l.starts_with(FENCE) {
            in_block = true;
        } else if in_block && l.starts_with("```") {
            in_block = false;
        } else if in_block && l.starts_with("attachments:") {
            continue;
        }
        out.push(l);
    }
    let mut text = out.join("\n");
    // the links follow the body after a blank line, each a bullet that starts with a link or "Not downloaded"
    if let Some(at) = ["\n\n- ![[", "\n\n- [[", "\n\n- Not downloaded: "].iter().filter_map(|m| text.find(m)).min() {
        text.truncate(at);
    }
    without_inline_files(&text)
}

/// A text without the files that stand in it (ZAM-058): the `![[…]]` and `[[…]]` embeds and the
/// "Not downloaded" links, and the blank lines they leave collapsed. The files of a picture are
/// not compared, like the list below the body, so the body that is made without them (see
/// `Existing::has_current`) is the same text.
fn without_inline_files(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = ["![[", NOT_DOWNLOADED].iter().filter_map(|m| rest.find(m)).min() {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = if tail.starts_with("![[") { tail.find("]]").map(|e| e + 2) } else { tail.find(OPEN_IN_ZAMMAD).and_then(|o| tail[o..].find(')').map(|c| o + c + 1)) };
        rest = &tail[end.unwrap_or(tail.len().min(3))..];
        // (the converter puts a space before a picture that follows text, and none at the start of a line)
        if out.is_empty() || out.ends_with(['\n', ' ']) {
            rest = rest.trim_start_matches(' ');
        }
    }
    out.push_str(rest);
    let mut lines: Vec<&str> = Vec::new();
    for l in out.lines().map(str::trim_end) {
        if !(l.is_empty() && lines.last().is_some_and(|p| p.is_empty())) {
            lines.push(l);
        }
    }
    // (a picture at the end of the body leaves blank lines behind)
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn fingerprint(owned: &str) -> String {
    let h = crate::digest::sha256_hex(owned.as_bytes());
    h[..32].to_string()
}

fn is_owned_key(key: &str) -> bool {
    KEYS.contains(&key) || key.starts_with("zammad-")
}

// ---------------------------------------------------------------- writing a note

pub(crate) fn text_of(v: &serde_json::Value, key: &str) -> String {
    match &v[key] {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// A person as the note names them: the `[[link]]` to their note in the contacts book when Zammad knows them
/// (ZAM-056), else the name as it is; a link the note has already stays.
fn linked(t: &TicketIn, name: &str) -> String {
    if name.starts_with("[[") {
        return name.to_string();
    }
    t.links.and_then(|m| m.get(&name.trim().to_lowercase())).cloned().unwrap_or_else(|| name.to_string())
}

/// The people the note names: the customer, the owner and the authors of the articles (by name), each as a link
/// to the contact note when there is one.
pub(crate) fn people(t: &TicketIn, authors: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in [t.customer.clone(), t.owner.clone()].into_iter().flatten().chain(authors.iter().cloned()) {
        // an agent's reply says "Julia Agent via Support"
        let p = if p.starts_with("[[") { p } else { linked(t, p.split(" via ").next().unwrap_or("").trim()) };
        // a bare address or a login is not a name worth a property
        if !p.is_empty() && !p.contains('@') && !out.iter().any(|o| o.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    }
    out
}

/// The key of a custom ticket attribute in the note (ZAM-057).
pub(crate) fn extra_key(name: &str) -> String {
    format!("zammad-{}", name.trim().to_ascii_lowercase().replace(' ', "-"))
}

/// The note of a ticket: new, or the update of one that exists. The person's other keys, `## My
/// notes` and what follows it are carried over byte for byte (ZAM-038).
pub(crate) fn render(t: &TicketIn, existing: Option<&Existing>) -> String {
    let tk = t.ticket;
    let url = ticket_url(t.base_url, tk.id);
    // the sections: the note's own, an article of Zammad that changed replaces its section, a new one is appended
    let mut sections: Vec<String> = existing.map(|e| e.sections.iter().map(|s| s.text.clone()).collect()).unwrap_or_default();
    let mut authors: Vec<String> = Vec::new();
    if let Some(arts) = t.articles {
        for a in arts {
            authors.push(name_of(&a.article.from));
            let at = existing.and_then(|e| e.sections.iter().position(|s| s.id == Some(a.article.id)).map(|i| (i, e)));
            match at {
                Some((_, e)) if e.has_current(&a.article) => {}
                Some((i, e)) => sections[i] = section(e.sections[i].n, &a.article, &a.atts, &url),
                None => {
                    let n = sections.len() + 1;
                    sections.push(section(n, &a.article, &a.atts, &url));
                }
            }
        }
    } else if let Some(e) = existing {
        // the articles are those of the note; their authors are in its `people`
        authors.extend(e.values("people"));
    }

    // tags: the person's own stay, the Zammad ones follow Zammad
    let zammad_tags: BTreeSet<String> = match (t.tags, existing) {
        (Some(list), _) => list.iter().filter_map(|x| tag_entry(x)).collect(),
        (None, Some(e)) => e.zammad_tags().into_iter().collect(),
        (None, None) => BTreeSet::new(),
    };
    let mut tags: Vec<String> = existing.map(|e| e.values("tags").into_iter().filter(|x| !x.starts_with(TAG_PREFIX)).collect()).unwrap_or_default();
    tags.extend(zammad_tags);

    let mut queries: Vec<String> = existing.map(Existing::queries).unwrap_or_default();
    for q in t.queries {
        if !queries.contains(q) {
            queries.push(q.clone());
        }
    }

    let people = people(t, &authors);
    let time = |k: &str| {
        let v = text_of(&tk.raw, k);
        if v.is_empty() {
            v
        } else {
            iso_seconds(&v)
        }
    };
    let mut lines: Vec<(String, String)> = vec![
        ("type".into(), "zammad-ticket".into()),
        ("zammad-account".into(), scalar(t.account)),
        ("zammad-id".into(), tk.id.to_string()),
        ("zammad-url".into(), scalar(&url)),
        ("number".into(), format!("\"{}\"", tk.number.replace('"', ""))),
        ("title".into(), scalar(&tk.title)),
        ("state".into(), scalar(&tk.state)),
        ("priority".into(), scalar(&text_of(&tk.raw, "priority"))),
        ("group".into(), scalar(&text_of(&tk.raw, "group"))),
        ("owner".into(), t.owner.as_deref().map(|o| scalar(&linked(t, o))).unwrap_or_default()),
        ("customer".into(), t.customer.as_deref().map(|c| scalar(&linked(t, c))).unwrap_or_default()),
        ("people".into(), if people.is_empty() { String::new() } else { flow_list(&people) }),
        ("organization".into(), scalar(&text_of(&tk.raw, "organization"))),
        ("tags".into(), if tags.is_empty() { String::new() } else { flow_list(&tags) }),
        ("created".into(), time("created_at")),
        ("updated".into(), time("updated_at")),
        ("closed".into(), time("close_at")),
        ("articles".into(), sections.len().to_string()),
    ];
    // a key without a value is left out (ZAM-050)
    lines.retain(|(_, v)| !v.is_empty() && v != "\"\"");
    lines.push(("zammad-queries".into(), flow_list(&queries)));
    lines.push(("zammad-updated-at".into(), scalar(&tk.updated_at)));
    let extra_keys: Vec<String> = t.extra.iter().map(|x| extra_key(x)).collect();
    // further `zammad-*` keys of the note (the marks of a later phase) stay as they are, after the standard ones
    let kept: Vec<&Entry> = existing
        .map(|e| {
            e.front
                .iter()
                .filter(|en| en.key.starts_with("zammad-") && !KEYS_AFTER.contains(&en.key.as_str()) && en.key != HASH_KEY && !extra_keys.contains(&en.key) && en.key != "zammad-account" && en.key != "zammad-id" && en.key != "zammad-url")
                .collect()
        })
        .unwrap_or_default();
    let mut extra_lines: Vec<(String, String)> = Vec::new();
    for name in t.extra {
        let text = match &tk.raw[name.as_str()] {
            serde_json::Value::String(s) if !s.is_empty() => scalar(s),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            serde_json::Value::Array(a) if !a.is_empty() => flow_list(&a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>()),
            _ => continue,
        };
        extra_lines.push((extra_key(name), text));
    }

    // the front matter, then the person's own keys byte for byte
    let mut front = String::new();
    for (k, v) in &lines {
        front.push_str(&format!("{k}: {v}\n"));
    }
    for en in &kept {
        front.extend(en.lines.iter().map(|l| format!("{l}\n")));
    }
    for (k, v) in &extra_lines {
        front.push_str(&format!("{k}: {v}\n"));
    }
    let persons: String = existing.map(|e| e.front.iter().filter(|en| !is_owned_key(&en.key)).flat_map(|en| en.lines.iter().map(|l| format!("{l}\n"))).collect()).unwrap_or_default();

    // the body: the title, the lines under it, the sections, `## My notes` and the person's text below
    let mut body = String::new();
    match existing {
        Some(e) if !e.head.is_empty() => body.extend(e.head.iter().map(|l| format!("{l}\n"))),
        _ => body.push('\n'),
    }
    body.push_str(&format!("# {}\n", crate::remote_text::neutralise(tk.title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim())));
    match existing.map(|e| e.intro.join("\n")).filter(|i| !i.trim().is_empty()) {
        Some(i) => body.push_str(&format!("{}\n\n", i.trim_end())),
        None => body.push('\n'),
    }
    for s in &sections {
        body.push_str(&format!("{s}\n\n"));
    }
    match existing {
        Some(e) if !e.tail.is_empty() => body.push_str(&e.tail.join("\n")),
        _ => body.push_str(&format!("{MY_NOTES}\n")),
    }

    // the fingerprint of what the sync owns of the finished note
    let draft = format!("---\n{front}{HASH_KEY}: x\n{persons}---\n{body}");
    let hash = Existing::parse(&draft).map(|e| fingerprint(&e.owned_text())).unwrap_or_default();
    format!("---\n{front}{HASH_KEY}: {hash}\n{persons}---\n{body}")
}

#[cfg(test)]
#[path = "note_tests.rs"]
mod tests;
