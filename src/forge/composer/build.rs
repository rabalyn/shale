//! What a box holds and the write it makes: the typed [`Fields`], the write built from them ([`act_of`]) and the fields a saved write gives back ([`fields_of`]), the
//! labels typed as a list, the words of why a box cannot be previewed, and the texts of a write (for the warning about secrets and the preview).

use super::{Act, Form};
use crate::i18n::tr;

/// The longest body of a write, in bytes (the protocol's limit).
pub const MAX_BODY: usize = 256 * 1024;
/// The longest title, in characters.
pub const MAX_TITLE: usize = 512;
/// The longest branch name, in characters.
pub const MAX_LINE: usize = 256;
/// The most labels one write names (the protocol's limit: a write that names more is refused there, so it is never cut here).
pub const MAX_LABELS: usize = 100;
/// The longest label name, in characters.
pub const MAX_LABEL_NAME: usize = 64;

/// What the person typed in a box. Kept as typed; the write is built from it ([`act_of`]) when the preview opens.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Fields {
    pub title: String,
    pub body: String,
    /// The labels as typed: names between commas or on lines.
    pub labels: String,
    pub head: String,
    pub base: String,
    pub draft: bool,
}

/// The fields a write gives back (a draft that was saved, a write that was not answered).
pub fn fields_of(act: &Act) -> Fields {
    match act {
        Act::Comment { body, .. } => Fields { body: body.clone(), ..Fields::default() },
        Act::CreateIssue { title, body, labels, .. } => Fields { title: title.clone(), body: body.clone(), labels: labels.join(", "), ..Fields::default() },
        Act::CreatePull { head, base, title, body, draft, .. } => Fields { title: title.clone(), body: body.clone(), head: head.clone(), base: base.clone(), draft: *draft, ..Fields::default() },
        Act::React { .. } | Act::SetState { .. } | Act::SetLabels { .. } => Fields::default(),
    }
}

/// The write the fields make, for the target of `template` (the repository, the kind and the number come from it). A title and the names are trimmed; the body is as typed.
pub fn act_of(template: &Act, f: &Fields) -> Act {
    match template {
        Act::Comment { repo, kind, number, .. } => Act::Comment { repo: repo.clone(), kind: *kind, number: *number, body: f.body.clone() },
        Act::CreateIssue { repo, .. } => Act::CreateIssue { repo: repo.clone(), title: f.title.trim().to_string(), body: f.body.clone(), labels: parse_labels(&f.labels) },
        Act::CreatePull { repo, .. } => Act::CreatePull { repo: repo.clone(), head: f.head.trim().to_string(), base: f.base.trim().to_string(), title: f.title.trim().to_string(), body: f.body.clone(), draft: f.draft },
        other => other.clone(),
    }
}

/// The names of a list of labels typed between commas or on lines: trimmed, no empty one, none twice. Never cut: too many is a problem of the write ([`problem`]).
pub fn parse_labels(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in text.split([',', '\n']).map(str::trim).filter(|n| !n.is_empty()) {
        if !out.iter().any(|o| o == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// The labels an item has after a change: the newest ones the window holds, without the removed, with the added (none twice, in that order).
pub fn merged(newest: &[String], added: &[String], removed: &[String]) -> Vec<String> {
    let mut out: Vec<String> = newest.iter().filter(|n| !removed.contains(n)).cloned().collect();
    for a in added {
        if !out.contains(a) {
            out.push(a.clone());
        }
    }
    out
}

/// Whether a list of names fits one write (FRG-182): not more than the protocol carries and none too long. A list that does not is never cut.
pub fn fits(labels: &[String]) -> bool {
    labels.len() <= MAX_LABELS && labels.iter().all(|l| l.chars().count() <= MAX_LABEL_NAME)
}

/// Whether nothing was typed that a draft should keep (the base branch and the draft switch alone are not a text).
pub fn blank(form: Form, f: &Fields) -> bool {
    let labels = form == Form::NewIssue && !f.labels.trim().is_empty();
    f.title.trim().is_empty() && f.body.trim().is_empty() && f.head.trim().is_empty() && !labels
}

/// What was typed as a text of its own, with the target named on top, and the name of its file: for the recovery folder, when the draft cannot be kept (FRG-187).
pub fn rescued(template: &Act, f: &Fields) -> (&'static str, String) {
    let repo = template.repo();
    let (name, mut head) = match template {
        Act::CreateIssue { .. } => ("forge-issue.txt", format!("New issue in {repo}")),
        Act::CreatePull { .. } => ("forge-pull-request.txt", format!("New pull request in {repo}")),
        _ => ("forge-comment.txt", template.item().map_or_else(|| format!("Comment in {repo}"), |(kind, number)| format!("Comment on {} {number} of {repo}", kind.key_word()))),
    };
    for (label, value) in [("Title", &f.title), ("Labels", &f.labels), ("From", &f.head), ("Into", &f.base)] {
        if !value.trim().is_empty() {
            head.push_str(&format!("\n{label}: {value}"));
        }
    }
    (name, format!("{head}\n\n{}\n", f.body))
}

/// Where a text goes, for a list: `ada/shale #7`, or the repository alone for something new.
pub fn target(template: &Act) -> String {
    match template.item() {
        Some((_, number)) => format!("{} #{number}", template.repo()),
        None => template.repo().to_string(),
    }
}

/// The words that say why the write cannot be previewed yet; none when it can.
pub fn problem(act: &Act) -> Option<String> {
    let chars = |s: &str| s.chars().count();
    match act {
        Act::Comment { body, .. } if body.trim().is_empty() => Some(tr("forge-compose-empty")),
        Act::Comment { body, .. } if body.len() > MAX_BODY => Some(tr("forge-compose-too-long")),
        Act::CreateIssue { title, .. } if title.is_empty() => Some(tr("forge-compose-need-title")),
        Act::CreateIssue { labels, .. } if !fits(labels) => Some(tr("forge-compose-too-many-labels")),
        Act::CreateIssue { title, body, .. } if chars(title) > MAX_TITLE || body.len() > MAX_BODY => Some(tr("forge-compose-too-long")),
        Act::CreatePull { title, head, base, .. } if title.is_empty() || head.is_empty() || base.is_empty() => Some(tr("forge-compose-need-pull")),
        Act::CreatePull { title, head, base, body, .. } if chars(title) > MAX_TITLE || chars(head) > MAX_LINE || chars(base) > MAX_LINE || body.len() > MAX_BODY => Some(tr("forge-compose-too-long")),
        _ => None,
    }
}

/// Every text the write carries, for the check of FRG-016.
pub fn texts(act: &Act) -> Vec<&str> {
    match act {
        Act::Comment { body, .. } => vec![body.as_str()],
        Act::CreateIssue { title, body, labels, .. } => std::iter::once(title.as_str()).chain(std::iter::once(body.as_str())).chain(labels.iter().map(String::as_str)).collect(),
        Act::CreatePull { head, base, title, body, .. } => vec![title.as_str(), body.as_str(), head.as_str(), base.as_str()],
        Act::SetLabels { labels, .. } => labels.iter().map(String::as_str).collect(),
        Act::React { .. } | Act::SetState { .. } => Vec::new(),
    }
}

/// The body of a write that has one (what the preview draws as Markdown).
pub fn body_of(act: &Act) -> &str {
    match act {
        Act::Comment { body, .. } | Act::CreateIssue { body, .. } | Act::CreatePull { body, .. } => body,
        _ => "",
    }
}
