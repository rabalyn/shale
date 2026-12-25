//! `link/search` (NBX-004 to NBX-006, NBX-008): one `GET /api/<app>/<type>/?q=…` for each chosen type, at most four at once; the rows
//! of all of them, those whose name begins with the text first. A type that fails does not hide the others; a refused token ends all
//! (when every type answers 403, `status/` says whether it is the token). Further pages (`link-more`, NBX-011) go on with `offset`, from a cursor that holds
//! only numbers. A text of several words is searched word by word ([`several`], NBX-017), as is one word with custom fields set.

use crate::account::AccountConfig;
use crate::clean;
use crate::kinds::{Kind, KINDS};
use crate::net::{at_once, get, token_refused, Failure, Net};
use serde_json::Value;
use shale_source_protocol::{merge_fronts, words::words, LinkHit, LinkSearchAnswer, MAX_LINK_LINE};

#[path = "search_words.rs"]
mod several;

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

/// The highest offset a cursor may name.
const MAX_OFFSET: u64 = 1_000_000_000;

const BAD_CURSOR: &str = "the cursor is not one of this add-on";

/// The types still to be asked, by their place in [`KINDS`], and the offset each goes on at: empty for the start of every chosen type, else `place:offset` of
/// the types that are not finished, in the order of [`KINDS`].
fn positions(cursor: &str, chosen: &[&'static Kind]) -> Result<Vec<(usize, u64)>, String> {
    let place = |kind: &Kind| KINDS.iter().position(|k| k.path == kind.path);
    if cursor.is_empty() {
        return Ok(chosen.iter().filter_map(|k| Some((place(k)?, 0))).collect());
    }
    let number = |text: &str| Some(text).filter(|t| !t.is_empty() && t.len() <= 10 && t.bytes().all(|b| b.is_ascii_digit())).and_then(|t| t.parse::<u64>().ok());
    let mut all = Vec::new();
    for entry in cursor.split(';') {
        let read = entry.split_once(':').and_then(|(p, o)| Some((usize::try_from(number(p)?).ok()?, number(o)?)));
        let fits = |&(p, o): &(usize, u64)| p < KINDS.len() && o <= MAX_OFFSET && all.last().is_none_or(|&(last, _)| last < p);
        all.push(read.filter(fits).ok_or(BAD_CURSOR)?);
    }
    all.retain(|&(p, _)| chosen.iter().any(|k| place(k) == Some(p)));
    Ok(all)
}

fn cursor(mut positions: Vec<(usize, u64)>) -> Option<String> {
    positions.sort_unstable();
    let all: Vec<String> = positions.iter().map(|(place, offset)| format!("{place}:{offset}")).collect();
    (!all.is_empty()).then(|| all.join(";"))
}

/// One answer of a list: at most the objects asked for, and whether NetBox has more after them.
struct Listed {
    objects: Vec<Value>,
    more: bool,
    /// NetBox says it has more and gives none.
    capped: bool,
}

/// `GET` of a list: `path` is below `/api/`, its query holds `limit` `size` and, after the first page, `offset`.
fn listed(net: &dyn Net, account: &AccountConfig, path: &str, (offset, size): (u64, usize)) -> Result<Listed, Failure> {
    let mut answer = get(net, &account.id, account.base.api(path))?;
    let Value::Array(mut objects) = answer["results"].take() else { return Err(Failure::NotNetbox) };
    // (the address of `next` is never asked for: only whether there is one)
    let more = !answer["next"].is_null() || objects.len() > size;
    objects.truncate(size);
    let capped = objects.is_empty() && (more || answer["count"].as_u64().is_some_and(|count| count > offset));
    Ok(Listed { more: more && !objects.is_empty(), capped, objects })
}

/// The `offset` of a query: none for the first page.
fn from(offset: u64) -> String {
    if offset == 0 {
        String::new()
    } else {
        format!("&offset={offset}")
    }
}

/// One page of one type: its objects, those that are no row left empty.
struct Page {
    rows: Vec<Option<LinkHit>>,
    more: bool,
    capped: bool,
}

fn of_type(net: &dyn Net, account: &AccountConfig, kind: &Kind, query: &str, (offset, size): (u64, usize)) -> Result<Page, Failure> {
    let path = format!("{}/?q={}&limit={size}{}&fields={}", kind.path, encoded(query), from(offset), kind.search_fields);
    let found = listed(net, account, &path, (offset, size))?;
    let rows = found.objects.iter().map(|object| hit(account, kind, object)).collect();
    Ok(Page { rows, more: found.more, capped: found.capped })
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

/// Why the search ends although not every request of it failed for itself: every one of them forbidden may as well be the
/// token, and one request tells.
fn token_said_no(net: &dyn Net, account: &AccountConfig, failures: &[Failure]) -> bool {
    failures.iter().all(|f| *f == Failure::Forbidden) && token_refused(net, &account.id, account.base.api("status/"))
}

/// The rows for `query`: a text of several words, or any with custom fields set, is searched word by word; else one word (or one
/// quoted piece) as it stands.
pub fn run(net: &dyn Net, account: &AccountConfig, query: &str, limit: usize, paged: Option<&str>) -> Result<LinkSearchAnswer, String> {
    let words = words(query);
    match words.as_slice() {
        [] => one_word(net, account, "", limit, paged),
        // (with custom fields set, one word is asked of them too, NBX-019)
        [word] if account.custom.names.is_empty() => one_word(net, account, word, limit, paged),
        _ => several::run(net, account, &words, limit, paged),
    }
}

/// The rows for one word. Without `paged` (a host without `link-more`): five rows of every type, the best `limit` of them. With it (the cursor, empty for the
/// first page): the next rows of every type that is not finished, taken from the front of each, so that what did not fit stands first in the next page
/// (EXT-460).
fn one_word(net: &dyn Net, account: &AccountConfig, query: &str, limit: usize, paged: Option<&str>) -> Result<LinkSearchAnswer, String> {
    let jobs = positions(paged.unwrap_or_default(), &account.kinds)?;
    // (NetBox answers an empty `q` with everything, so none is ever sent)
    if query.is_empty() || jobs.is_empty() {
        return Ok(LinkSearchAnswer::default());
    }
    let size = if paged.is_some() { (limit / jobs.len()).max(PER_TYPE) } else { PER_TYPE };
    let kinds: Vec<&Kind> = jobs.iter().map(|&(place, _)| &KINDS[place]).collect();
    let answers = at_once(&jobs, |&(place, offset)| of_type(net, account, &KINDS[place], query, (offset, size)));
    let (mut pages, mut failed, mut failures) = (Vec::new(), Vec::new(), Vec::new());
    for (&job, answer) in jobs.iter().zip(answers) {
        match answer {
            Ok(page) => pages.push((job, page)),
            Err(Failure::Refused) => return Err(Failure::Refused.words("")),
            Err(failure) => {
                failed.push((job, failure));
                failures.push(failure);
            }
        }
    }
    if failures.len() == jobs.len() {
        if token_said_no(net, account, &failures) {
            return Err(Failure::Refused.words(""));
        }
        return Err(all_failed(&kinds, &failures));
    }
    let lower = query.to_lowercase();
    let mut lists: Vec<Vec<Option<LinkHit>>> = pages.iter_mut().map(|(_, page)| std::mem::take(&mut page.rows)).collect();
    let lengths: Vec<usize> = lists.iter().map(Vec::len).collect();
    let (hits, used) = if paged.is_some() {
        merge_fronts(&mut lists, limit, |h| rank(&h.title, &lower), |h| h.url.clone())
    } else {
        let mut hits: Vec<LinkHit> = lists.into_iter().flatten().flatten().collect();
        // (stable: within one rank the order of the types and of NetBox stays)
        hits.sort_by_key(|h| rank(&h.title, &lower));
        hits.truncate(limit);
        (hits, Vec::new())
    };
    if paged.is_none() {
        return Ok(LinkSearchAnswer { hits, ..Default::default() });
    }
    // (a type that failed stays where it is; one that the token may not view and never listed is finished)
    let mut go_on: Vec<(usize, u64)> = failed.into_iter().filter(|&((_, offset), failure)| failure != Failure::Forbidden || offset > 0).map(|(job, _)| job).collect();
    let mut capped = false;
    for ((((place, offset), page), used), len) in pages.iter().zip(used).zip(lengths) {
        if used < len || page.more {
            go_on.push((*place, offset + used as u64));
        }
        capped |= page.capped;
    }
    Ok(LinkSearchAnswer { hits, next: cursor(go_on), capped })
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
