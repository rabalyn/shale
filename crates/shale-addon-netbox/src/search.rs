//! `link/search` (NBX-004 to NBX-006, NBX-008): one `GET /api/<app>/<type>/?q=…` for each chosen type, at most four at once; the rows
//! of all of them, those whose name begins with the text first. A type that fails does not hide the others; a refused token ends all
//! (when every type answers 403, `status/` says whether it is the token).

use crate::account::AccountConfig;
use crate::clean;
use crate::kinds::Kind;
use crate::net::{at_once, get, token_refused, Failure, Net};
use serde_json::Value;
use shale_source_protocol::{LinkHit, LinkSearchAnswer, MAX_LINK_LINE};

/// The most rows asked of one type.
const PER_TYPE: usize = 5;

/// A text as a value of a query.
fn encoded(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// One object of a list, when it has a number. Its page is `display_url` when that is on the account's server, else made (NBX-006).
fn hit(account: &AccountConfig, kind: &Kind, object: &Value) -> Option<LinkHit> {
    let id = object["id"].as_u64().filter(|id| *id > 0)?;
    let said = object["display_url"].as_str().filter(|u| clean::is_address(u) && account.base.below(u).is_some());
    let url = said.map_or_else(|| account.base.page(kind, id), str::to_string);
    Some(LinkHit { title: kind.title(object, id), detail: kind.detail(object), kind: clean::line(kind.label, MAX_LINK_LINE), url, file: false, picture: false })
}

fn of_type(net: &dyn Net, account: &AccountConfig, kind: &Kind, query: &str) -> Result<Vec<LinkHit>, Failure> {
    let url = account.base.api(&format!("{}/?q={}&limit={PER_TYPE}&fields={}", kind.path, encoded(query), kind.search_fields));
    let answer = get(net, &account.id, url)?;
    let rows = answer["results"].as_array().ok_or(Failure::NotNetbox)?;
    Ok(rows.iter().take(PER_TYPE).filter_map(|row| hit(account, kind, row)).collect())
}

/// Why nothing at all was found, when every type failed: the first failure that is no missing permission, else all the types.
fn all_failed(kinds: &[&Kind], failures: &[Failure]) -> String {
    match failures.iter().zip(kinds).find(|(f, _)| **f != Failure::Forbidden) {
        Some((failure, kind)) => failure.words(kind.plural),
        None => Failure::Forbidden.words(&kinds.iter().map(|k| k.plural).collect::<Vec<_>>().join(", ")),
    }
}

/// 0 for a name that begins with the text, 1 for one that holds it, 2 for the rest (a serial number, a description).
fn rank(title: &str, query: &str) -> u8 {
    let title = title.to_lowercase();
    if title.starts_with(query) {
        0
    } else if title.contains(query) {
        1
    } else {
        2
    }
}

pub fn run(net: &dyn Net, account: &AccountConfig, query: &str, limit: usize) -> Result<LinkSearchAnswer, String> {
    let query = query.trim();
    // (NetBox answers an empty `q` with everything, so none is ever sent)
    if query.is_empty() || account.kinds.is_empty() {
        return Ok(LinkSearchAnswer::default());
    }
    let answers = at_once(&account.kinds, |kind| of_type(net, account, kind, query));
    let mut hits = Vec::new();
    let mut failures = Vec::new();
    for answer in answers {
        match answer {
            Ok(found) => hits.extend(found),
            Err(Failure::Refused) => return Err(Failure::Refused.words("")),
            Err(failure) => failures.push(failure),
        }
    }
    if failures.len() == account.kinds.len() {
        // every type forbidden may as well be the token: one request tells
        let forbidden = failures.iter().all(|f| *f == Failure::Forbidden);
        if forbidden && token_refused(net, &account.id, account.base.api("status/")) {
            return Err(Failure::Refused.words(""));
        }
        return Err(all_failed(&account.kinds, &failures));
    }
    let lower = query.to_lowercase();
    // (stable: within one rank the order of the types and of NetBox stays)
    hits.sort_by_key(|h| rank(&h.title, &lower));
    hits.truncate(limit);
    Ok(LinkSearchAnswer { hits })
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
