//! The keys with which a contact note says which own contact it is (ADR-0054 §6, ZAM-063 to ZAM-065), what the person decides
//! about a possible match (ZAM-064) and how a link is written and read. The matching itself is `engine.rs`.
//!
//! The result of a matching is written on the **source's** contact note (the Zammad contact), as `own-contact` (a link,
//! `"[[<path>|<name>]]"`), `own-contact-match` (`id`, `email`, `name`, `manual`) and, for a possible match,
//! `own-contact-possible` (a list of links); `own-contact: none` is a rejected match. A note the person decided on (`manual`,
//! `none`) is never changed by a run (ZAM-065). **No run writes into an own note** (ZAM-067): the links that the views show on
//! them (`contact_view.rs`, ZAM-066) are computed from the source's notes.

use crate::properties::{self, Value};

/// The link to the own contact, on a contact note of a source (a Zammad contact).
pub(crate) const OWN_CONTACT: &str = "own-contact";
/// How the link was made: `id`, `email`, `name` or `manual`.
pub(crate) const OWN_MATCH: &str = "own-contact-match";
/// The own notes a possible match names (ZAM-064).
pub(crate) const OWN_POSSIBLE: &str = "own-contact-possible";
/// The value of `own-contact` for a match the person rejected.
pub(crate) const NONE: &str = "none";
/// The value of `own-contact-match` for a link the person made.
pub(crate) const MANUAL: &str = "manual";

/// What the person decides about a Zammad contact (ZAM-064).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// the own note with this path is the person: the link becomes `manual`
    Confirm(String),
    /// none of the possible matches (or the match made) is: `own-contact: none`
    Reject,
}

/// `[[<path>|<name>]]` for the own note at `path`; the name is the file's, without what a link cannot hold.
pub(crate) fn link_to(path: &str) -> String {
    let stem = path.rsplit('/').next().unwrap_or(path);
    let name: String = stem.chars().map(|c| if matches!(c, '[' | ']' | '|') || c.is_control() { ' ' } else { c }).collect();
    format!("[[{path}|{}]]", name.trim())
}

/// The path and the name of a link `[[path|name]]` or `[[path]]`; None for a text that is no link.
pub(crate) fn parse_link(v: &str) -> Option<(String, String)> {
    let inner = v.trim().strip_prefix("[[")?.strip_suffix("]]")?;
    let (target, name) = crate::markdown::wiki_split(inner);
    let name = name.unwrap_or("");
    let target = target.split('#').next().unwrap_or("").trim().trim_end_matches(".md");
    if target.is_empty() {
        return None;
    }
    let name = if name.trim().is_empty() { target.rsplit('/').next().unwrap_or(target) } else { name.trim() };
    Some((target.to_string(), name.to_string()))
}

/// `text` after the person's decision (ZAM-064): a confirmed link is `manual`, a rejected match is `own-contact: none`;
/// the possible matches are gone either way.
pub(crate) fn decide(text: &str, d: &Decision) -> String {
    let t = crate::note_props::remove_property(text, OWN_POSSIBLE);
    match d {
        Decision::Confirm(path) => {
            let t = properties::write(&t, OWN_CONTACT, &Value::Text(link_to(path)));
            properties::write(&t, OWN_MATCH, &Value::Text(MANUAL.to_string()))
        }
        Decision::Reject => {
            let t = crate::note_props::remove_property(&t, OWN_MATCH);
            properties::write(&t, OWN_CONTACT, &Value::Text(NONE.to_string()))
        }
    }
}
