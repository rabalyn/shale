//! Follow (FRG-203): the note of one issue or pull request, made only after a click. The host asks the helper (`invoke`, the action `follow`), the helper reads the item
//! from the forge and proposes it with `vault/propose` and a `layout` (EXT-095 to EXT-101): **the host's layout merge writes, the helper writes no note any other way** and
//! never reads the person's text. The note holds the owned keys `forge-account`, `forge-id`, `forge-url`, `forge-state`, `forge-labels`, `forge-author`, `forge-updated` and
//! `forge-title`, one owned section (the description, at most 64 KiB, then a line with the link) and the person's `## My notes`; its identity is `forge-account` and `forge-id`.
//! No comment is written, and nothing is written to the forge.
//!
//! An **update** is the same proposal with `update_only` (EXT-312): the host makes no note for it, so a note the person deleted stays deleted; one that the person edited in an
//! owned part keeps the edit as the host's own rules say (EXT-098). Two computers with the same vault make the same bytes: the note holds no time of the run and no time zone.
//!
//! **The description is hostile text that goes into a vault** (FRG-013, SEC-041). [`inert`] makes it harmless before the host's own `remote_text::neutralise` runs over it:
//! no heading (the person's part could be moved), no tag, no task, no `[[link]]` or `![[embed]]`, no picture of an address (Shale could fetch it), no formula, no hidden `%%`
//! comment, no `{{template}}` or `{{file:}}` placeholder, no block id, no citation or reference, no code block that names a kind Shale draws or runs (`mermaid`, `math`,
//! `query`, `lua`, ...; a fence that is open at the end is closed, so the description cannot swallow the link or the person's part), no horizontal rule or setext underline (a line `---` could be read as front matter), and no link to anything but `http`, `https` or `mailto`.

use crate::account::AccountConfig;
use crate::backend::{backend_for, Cx, Fetch};
use crate::clock::{parse_rfc3339, rfc3339};
use crate::engine::Engine;
use crate::error::ForgeError;
use crate::net::Net;
use crate::sanitize::{is_hidden, line};
use serde::Deserialize;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{BodyKind, ForgeItemDetail, ForgeItemKind, ForgeItemParams, ForgeItemState, ForgeKind, KeyValue, LayoutKey, LayoutProposal, LayoutSection, ProposeStatus, SectionBody, VaultPropose};

/// The most bytes of the description in a note.
pub const MAX_DESCRIPTION: usize = 64 * 1024;
/// The id of the one owned section.
pub const SECTION_ID: &str = "description";

/// The params of the `invoke` action `follow`: the item, and whether this is an update of a note that is there (never makes one).
#[derive(Debug, Clone, Deserialize)]
pub struct FollowRequest {
    pub repo: String,
    pub kind: ForgeItemKind,
    /// The number of the issue or pull request.
    pub id: String,
    #[serde(default)]
    pub update: bool,
}

/// What a proposal of a note came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    /// The name the note carries in `forge-id`: `owner/name#1062`.
    pub forge_id: String,
    /// The host took the proposal and holds it for the person's yes to write into the folder (`waiting`), or queued it.
    pub status: ProposeStatus,
}

/// `owner/name#1062`, `owner/name!7` for a GitLab merge request: what the note calls the item and what it is found by.
pub fn forge_id(kind: ForgeKind, item_kind: ForgeItemKind, repo: &str, id: &str) -> String {
    let sign = if kind == ForgeKind::Gitlab && item_kind == ForgeItemKind::Pull { '!' } else { '#' };
    format!("{repo}{sign}{id}")
}

/// A line that is a thematic break or a setext underline: only one of `-`, `=`, `_`, `*` and blanks.
fn is_rule(s: &str) -> bool {
    let marks: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(first) = marks.first().copied() else { return false };
    marks.iter().all(|c| *c == first)
        && match first {
            '=' => true,
            '-' | '_' | '*' => marks.len() >= 2,
            _ => false,
        }
}

/// Whether `rest` (the text after `](`) starts the address of a link that is allowed: `http`, `https` or `mailto`.
fn link_allowed(rest: &str) -> bool {
    let lower: String = rest.chars().take(8).collect::<String>().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

fn is_word_start(prev: Option<char>) -> bool {
    prev.is_none_or(|p| p.is_whitespace() || matches!(p, '>' | '(' | '[' | '{' | '-' | '*' | '+' | '"' | '\''))
}

/// One line, outside any block of its own, with every construct of Shale made text.
fn inert_chars(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 8);
    for (i, c) in chars.iter().copied().enumerate() {
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        match c {
            '#' if is_word_start(prev) => out.push_str("\\#"),
            '$' => out.push_str("\\$"),
            '%' if next == Some('%') => out.push_str("%\\"),
            '[' if matches!(next, Some('[' | '@')) => out.push_str("\\["),
            '!' if next == Some('[') => out.push_str("\\!"),
            '{' if next == Some('{') => out.push_str("{\\"),
            '@' if next.is_some_and(char::is_alphanumeric) && prev.is_none_or(|p| p.is_whitespace() || matches!(p, '[' | '(')) => out.push_str("\\@"),
            '^' if prev.is_none_or(char::is_whitespace) && i + 1 < chars.len() && chars[i + 1..].iter().all(|x| x.is_alphanumeric() || matches!(x, '-' | '_')) => out.push_str("\\^"),
            '(' if prev == Some(']') && !link_allowed(&chars[i + 1..].iter().take(8).collect::<String>()) => out.push_str("\\("),
            _ => out.push(c),
        }
    }
    out
}

/// The byte index of the `[` of a task item (`- [ ]`, `1. [x]`, also inside a quote), else none.
fn task_bracket(s: &str) -> Option<usize> {
    let start = s.len() - s.trim_start_matches(['>', ' ']).len();
    let rest = &s[start..];
    let marker = if rest.starts_with(['-', '*', '+']) {
        1
    } else {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        (digits > 0 && rest[digits..].starts_with(['.', ')'])).then_some(digits + 1)?
    };
    let after = &rest[marker..];
    let gap = after.len() - after.trim_start_matches(' ').len();
    let bracket = &after[gap..];
    let b = bracket.as_bytes();
    (gap > 0 && b.len() >= 3 && b[0] == b'[' && b[2] == b']').then_some(start + marker + gap)
}

/// The longest fence the note carries: an opening or closing fence of any length in the description is written this long, so the closing line that is added at the end is
/// short whatever the description opened.
const MAX_FENCE: usize = 16;

/// A code fence that is open: its character and the length of the run that opened it (the closing fence of the forge's text is at least as long).
type Open = Option<(char, usize)>;

/// The character and the length of the run of `` ` `` or `~` a line starts with (three or more), and what follows the run.
fn fence_run(s: &str) -> Option<(char, usize, &str)> {
    let c = s.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = s.chars().take_while(|x| *x == c).count();
    (n >= 3).then(|| (c, n, &s[n..]))
}

/// Whether a run of three or more fence characters stands after nothing but the markers of a quote or a list (`> `, `- `, `1. `): such a fence lives in a container, ends
/// with it in CommonMark and not in every reader, so it is made text.
fn container_fence_at(s: &str) -> Option<usize> {
    let at = s.find(|c: char| !(c == ' ' || matches!(c, '>' | '-' | '*' | '+' | '.' | ')') || c.is_ascii_digit()))?;
    (at > 0 && fence_run(&s[at..]).is_some()).then_some(at)
}

/// One line of the description made inert (see the top of this file), and the fence that is open after it. A fence is kept only at the left edge (at most three blanks): one
/// that opens gets no info string (it could name a kind Shale draws or runs) and is [`MAX_FENCE`] long at most; inside a fence a line that is no closing fence but looks like a
/// fence is made text, so it cannot close the block for a reader that knows fences better or worse than this function; a fence in a quote, in a list or indented four blanks or
/// more is made text.
fn inert_line(raw: &str, open: Open) -> (String, Open) {
    let cleaned: String = raw.chars().filter(|c| !is_hidden(*c) && (!c.is_control() || *c == '\t')).map(|c| if c == '\t' { ' ' } else { c }).collect();
    let text = cleaned.trim_end();
    let body = text.trim_start();
    let indent = &text[..text.len() - body.len()];
    let edge = indent.len() <= 3;
    if let Some((c, n, rest)) = fence_run(body) {
        let fence = c.to_string().repeat(n.min(MAX_FENCE));
        match open {
            Some((oc, on)) if edge && c == oc && n >= on && rest.trim().is_empty() => return (fence, None),
            None if edge => return (fence, Some((c, n))),
            // inside a fence, or too far right to be one: text
            _ => return (format!("{indent}\\{}", inert_chars(body)), open),
        }
    }
    if let Some(at) = container_fence_at(text) {
        return (format!("{}\\{}", &text[..at], inert_chars(&text[at..])), open);
    }
    if is_rule(body) {
        return (format!("{indent}\\{body}"), open);
    }
    let mut out = format!("{indent}{}", inert_chars(body));
    if let Some(at) = task_bracket(&out) {
        out.insert(at, '\\');
    }
    (out, open)
}

/// The text of the line that closes the fence that is open: as long as the line that opened it was written.
fn closing(open: Open) -> Option<String> {
    open.map(|(c, n)| c.to_string().repeat(n.min(MAX_FENCE)))
}

/// The description of an item made inert: the line ends are `\n`, the control, zero-width and bidi characters are gone, and each line is cleaned by [`inert_line`]. A code
/// fence that is open at the end gets its closing line, so the description can never swallow what follows it (the link, the person's part). The result is at most
/// [`MAX_DESCRIPTION`] bytes of the description, plus the closing fence and the line that says it was cut: a cut keeps whole lines (a partial line only when it is the first and
/// does not begin with a fence character), so the fence that is open is known.
pub fn inert(text: &str) -> String {
    let mut open: Open = None;
    let mut lines: Vec<(String, Open)> = Vec::new();
    for raw in text.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let (line, after) = inert_line(raw, open);
        open = after;
        lines.push((line, after));
    }
    let blank = |l: &(String, Open)| l.0.is_empty();
    while lines.last().is_some_and(blank) {
        lines.pop();
    }
    let skip = lines.iter().take_while(|l| blank(l)).count();
    let lines = &lines[skip..];
    let total: usize = lines.iter().map(|l| l.0.len() + 1).sum::<usize>().saturating_sub(1);
    let join = |kept: &[(String, Open)], tail: Open| -> String {
        let mut parts: Vec<&str> = kept.iter().map(|l| l.0.as_str()).collect();
        let close = closing(tail);
        parts.extend(close.as_deref());
        parts.join("\n")
    };
    if total <= MAX_DESCRIPTION {
        return join(lines, lines.last().and_then(|l| l.1));
    }
    let (mut used, mut keep) = (0, 0);
    for l in lines {
        if used + l.0.len() + 1 > MAX_DESCRIPTION {
            break;
        }
        used += l.0.len() + 1;
        keep += 1;
    }
    let kept = &lines[..keep];
    let tail = kept.last().and_then(|l| l.1);
    let mut text = join(kept, tail);
    if keep == 0 {
        // one line that is longer than the cut: its beginning, at a character, unless that could be a fence
        let first = &lines[0].0;
        let mut end = MAX_DESCRIPTION.min(first.len());
        while !first.is_char_boundary(end) {
            end -= 1;
        }
        if !first.trim_start().starts_with(['`', '~']) {
            text = first[..end].to_string();
        }
    }
    format!("{text}\n\n(The description is cut here: it is longer than {} KiB.)", MAX_DESCRIPTION / 1024)
}

/// An address as the target of a Markdown link: everything but the plain characters of an address in `%XX`, so a blank, a bracket or a quote cannot end the link.
fn link_target(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for b in url.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b':' | b'/' | b'?' | b'#' | b'@' | b'&' | b'=' | b'+' | b',' | b';' | b'%' | b'!' | b'*' | b'\'') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn state_word(d: &ForgeItemDetail) -> &'static str {
    match d.item.state {
        ForgeItemState::Open if d.item.draft => "draft",
        ForgeItemState::Open => "open",
        ForgeItemState::Closed => "closed",
        ForgeItemState::Merged => "merged",
        ForgeItemState::Draft => "draft",
        ForgeItemState::Unknown => "unknown",
    }
}

fn text_key(key: &str, value: &str) -> LayoutKey {
    LayoutKey { key: key.to_string(), value: KeyValue::Text(value.to_string()) }
}

/// The month of the item's creation in UTC (`YYYY-MM`): a note that is made lies below it; the time of this computer plays no part (the same bytes on two computers).
fn month_of(d: &ForgeItemDetail, now_ms: u64) -> String {
    let ms = parse_rfc3339(&d.created).or_else(|| parse_rfc3339(&d.item.updated)).unwrap_or(now_ms);
    rfc3339(ms)[..7].to_string()
}

/// The proposal of the note of an item (EXT-096): the owned keys in order, the title, the one section and the hint of the name. `update`: the host makes no note for it.
pub fn layout(config: &AccountConfig, detail: &ForgeItemDetail, update: bool, now_ms: u64) -> LayoutProposal {
    let item = &detail.item;
    let id = forge_id(config.kind, item.kind, &item.repo, &item.id);
    let title = line(&item.title, 400);
    let keys = vec![
        text_key("forge-account", &config.id),
        text_key("forge-id", &id),
        text_key("forge-url", &item.url),
        text_key("forge-state", state_word(detail)),
        LayoutKey { key: "forge-labels".into(), value: KeyValue::List(item.labels.iter().map(|l| l.name.clone()).collect()) },
        text_key("forge-author", item.author.as_ref().map_or("", |u| u.login.as_str())),
        text_key("forge-updated", &item.updated),
        text_key("forge-title", &title),
    ];
    let mut text = inert(&detail.body_markdown);
    if text.is_empty() {
        text = "(This item has no description.)".to_string();
    }
    if !item.url.is_empty() {
        text.push_str(&format!("\n\n[Open on the forge]({})", link_target(&item.url)));
    }
    let short = item.repo.rsplit('/').next().unwrap_or(&item.repo);
    let section = LayoutSection { id: SECTION_ID.into(), heading: "Description".into(), block: vec![format!("id: {SECTION_ID}")], body: SectionBody { kind: BodyKind::Markdown, text } };
    LayoutProposal {
        keys,
        title: format!("{id} {title}").trim().to_string(),
        sections: vec![section],
        name: line(&format!("{short} {} {title}", item.id), 120),
        month: month_of(detail, now_ms),
        update_only: update,
        ..LayoutProposal::default()
    }
}

/// Reads the item and proposes its note: one request to the forge (the item, past the cache) and one `vault/propose`. Every error says what happened.
pub fn run(engine: &Engine, net: &dyn Net, account: &str, request: &FollowRequest) -> Result<Followed, ForgeError> {
    if !matches!(request.kind, ForgeItemKind::Issue | ForgeItemKind::Pull) {
        return Err(ForgeError::Setup("Only an issue or a pull request has a note.".into()));
    }
    let config = engine.account(account)?;
    if !crate::account::repo_name_ok(&request.repo) {
        return Err(ForgeError::Setup("That is no repository name.".into()));
    }
    let backend = backend_for(config.kind)?;
    let cx = Cx { net, client: engine.client(), account: &config };
    let params = ForgeItemParams { account: account.to_string(), repo: request.repo.clone(), kind: request.kind, id: request.id.clone() };
    params.validate().map_err(|e| ForgeError::Setup(e.to_string()))?;
    let detail = match backend.detail(&cx, &params, None)? {
        Fetch::Fresh { value, .. } => value,
        Fetch::NotModified => return Err(ForgeError::Parse("the forge answered 304 to a request without an ETag".into())),
    };
    let note = layout(&config, &detail, request.update, engine.now_ms());
    let id = forge_id(config.kind, detail.item.kind, &detail.item.repo, &detail.item.id);
    let proposal = VaultPropose { account: account.to_string(), id: id.clone(), title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(note), family: None };
    proposal.validate().map_err(|e| ForgeError::Parse(format!("The note does not fit the host's protocol: {e}")))?;
    let proposed = net.propose(&proposal).map_err(|e| ForgeError::Network(format!("The host did not take the note: {}", crate::sanitize::line(&e.message, 300))))?;
    Ok(Followed { forge_id: id, status: proposed.status })
}

#[cfg(test)]
#[path = "follow_tests.rs"]
mod tests;
