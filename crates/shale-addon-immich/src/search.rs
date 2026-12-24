//! `link/search` (IMM-003, IMM-004): Immich's search by file name and by description, and its smart search when the account has it on,
//! at most eight hits each, all at once; the names that begin with the text first, then those that hold it, the description hits and
//! the content hits, no picture twice. One search that fails does not hide the others; a refused key ends all. Further pages (`link-more`, IMM-013) take each
//! search's `page` on from a cursor that holds only numbers. A text of several words is searched word by word ([`several`], IMM-014).

use crate::account::AccountConfig;
use crate::asset::{Asset, Media};
use crate::clean;
use crate::net::{at_once, search, Failure, Net};
use serde_json::{json, Value};
use shale_source_protocol::{merge_fronts, words::words, LinkHit, LinkSearchAnswer, MAX_LINK_HITS, MAX_LINK_LINE};
use std::collections::HashSet;
use std::sync::atomic::Ordering;

#[path = "search_words.rs"]
mod several;

/// The most hits asked of one search.
const PER_SEARCH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    Name,
    Description,
    Content,
}

impl By {
    fn path(self) -> &'static str {
        match self {
            By::Name | By::Description => "search/metadata",
            By::Content => "search/smart",
        }
    }

    fn question(self, query: &str) -> Value {
        match self {
            By::Name => json!({"originalFileName": query, "size": PER_SEARCH, "withExif": true, "order": "desc"}),
            By::Description => json!({"description": query, "size": PER_SEARCH, "withExif": true, "order": "desc"}),
            By::Content => json!({"query": query, "size": PER_SEARCH, "withExif": true}),
        }
    }
}

/// The highest page a cursor may name.
const MAX_PAGE: u32 = 1_000_000;

/// Where one search goes on: the page of Immich and how many of its items are used up.
#[derive(Debug, Clone, Copy)]
struct Position {
    by: By,
    /// Which of the asked words it asks (0 for one word, and for the content search, which gets the whole text).
    word: usize,
    page: u32,
    skip: usize,
}

/// The searches in the order of a cursor, with their letter in it.
const SEARCHES: [(By, &str); 3] = [(By::Name, "n"), (By::Description, "d"), (By::Content, "c")];

const BAD_CURSOR: &str = "the cursor is not one of this add-on";

/// A number of a cursor.
fn number(text: &str) -> Option<u32> {
    Some(text).filter(|t| !t.is_empty() && t.len() <= 7 && t.bytes().all(|b| b.is_ascii_digit())).and_then(|t| t.parse().ok())
}

/// `page.skip` of a cursor.
fn paged_at(text: &str) -> Option<(u32, usize)> {
    let (page, skip) = text.split_once('.')?;
    let page = number(page).filter(|p| (1..=MAX_PAGE).contains(p))?;
    let skip = number(skip).map(|s| s as usize).filter(|s| *s < PER_SEARCH)?;
    Some((page, skip))
}

/// The positions of a cursor: empty for the start of every search, else `letter:page.skip` of the searches that are not finished, in the order of [`SEARCHES`].
fn positions(cursor: &str) -> Result<Vec<Position>, String> {
    if cursor.is_empty() {
        return Ok(SEARCHES.iter().map(|&(by, _)| Position { by, word: 0, page: 1, skip: 0 }).collect());
    }
    let mut left = SEARCHES.iter();
    let read = |entry: &str, left: &mut std::slice::Iter<(By, &str)>| {
        let (letter, place) = entry.split_once(':')?;
        let &(by, _) = left.find(|(_, l)| *l == letter)?;
        let (page, skip) = paged_at(place)?;
        Some(Position { by, word: 0, page, skip })
    };
    cursor.split(';').map(|entry| read(entry, &mut left).ok_or_else(|| BAD_CURSOR.to_string())).collect()
}

/// The cursor of the searches that are not finished; none when all are.
fn cursor(positions: &[Position]) -> Option<String> {
    let entry = |p: &Position| SEARCHES.iter().find(|(by, _)| *by == p.by).map(|(_, l)| format!("{l}:{}.{}", p.page, p.skip));
    let all: Vec<String> = positions.iter().filter_map(entry).collect();
    (!all.is_empty()).then(|| all.join(";"))
}

/// What follows a page of one search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Page(u32),
    End,
    /// Immich names a next page that can't be asked for.
    Capped,
}

/// One page of one search: its items, those that are no row left empty.
struct Page {
    items: Vec<Option<Asset>>,
    next: Next,
}

fn found(net: &dyn Net, account: &AccountConfig, at: Position, query: &str) -> Result<Page, Failure> {
    let url = account.base.api(at.by.path());
    let mut question = at.by.question(query);
    if at.page > 1 {
        question["page"] = json!(at.page);
    }
    let answer = search(net, &account.id, url, &question).map_err(Failure::off_asset)?;
    let items = answer["assets"]["items"].as_array().ok_or(Failure::NotImmich)?;
    let shown = |a: &Value| Asset::from_value(a).filter(|a| a.media != Media::Other && !a.trashed);
    let next = &answer["assets"]["nextPage"];
    let number = next.as_u64().or_else(|| next.as_str().and_then(|n| n.parse().ok()));
    let next = match number.and_then(|n| u32::try_from(n).ok()) {
        _ if next.is_null() => Next::End,
        Some(n) if n > at.page && n <= MAX_PAGE => Next::Page(n),
        _ => Next::Capped,
    };
    Ok(Page { items: items.iter().take(PER_SEARCH).map(shown).collect(), next })
}

/// A row: the title is the label of the link; the file name is in the detail when the label is the description (IMM-004).
fn hit(account: &AccountConfig, asset: &Asset) -> LinkHit {
    let (title, described) = asset.label();
    let name = if described { asset.name.clone() } else { String::new() };
    let parts: Vec<String> = [name, asset.day(), asset.city()].into_iter().filter(|p| !p.is_empty()).collect();
    LinkHit { title, detail: clean::line(&parts.join(" · "), MAX_LINK_LINE), kind: asset.media.word().into(), url: account.base.page(&asset.id), file: asset.media == Media::Picture, picture: asset.media != Media::Other }
}

/// 0 for a name that begins with the text, 1 for another name hit, 2 for a description hit, 3 for a content hit.
fn rank(by: By, asset: &Asset, query: &str) -> u8 {
    match by {
        By::Name if asset.name.to_lowercase().starts_with(query) => 0,
        By::Name => 1,
        By::Description => 2,
        By::Content => 3,
    }
}

/// The pages that came, and the searches that stay where they are.
type Answers = (Vec<(Position, Page)>, Vec<Position>);

/// Asks every search of `jobs` for its text. A content search that the account has not, or the server not, is left out. One that
/// fails stays where it is and is asked again with the next page; a refused key ends all, and so does a page without any answer.
fn asked<'a>(net: &dyn Net, account: &AccountConfig, mut jobs: Vec<Position>, text: impl Fn(&Position) -> &'a str + Sync) -> Result<Answers, String> {
    jobs.retain(|p| p.by != By::Content || account.search_content && !account.smart_off.load(Ordering::Relaxed));
    let answers = at_once(&jobs, |at| found(net, account, *at, text(at)));
    let (mut pages, mut failures, mut kept, mut answered) = (Vec::new(), Vec::new(), Vec::new(), false);
    for (at, answer) in jobs.iter().zip(answers) {
        match answer {
            Ok(page) => {
                answered = true;
                pages.push((*at, page));
            }
            Err(Failure::Refused) => return Err(Failure::Refused.words()),
            Err(Failure::SmartOff) => account.smart_off.store(true, Ordering::Relaxed),
            Err(failure) => {
                failures.push(failure);
                kept.push(*at);
            }
        }
    }
    match failures.first().filter(|_| !answered) {
        Some(failure) => Err(failure.words()),
        None => Ok((pages, kept)),
    }
}

/// The page made of the answers: `rank` says where an item of a search stands, none that it is no hit. Gives the rows, where the
/// searches go on, and whether one of them has more than Immich gives.
fn answer(account: &AccountConfig, limit: usize, paged: bool, (mut pages, kept): Answers, rank: impl Fn(&Position, &Asset) -> Option<u8>) -> (Vec<LinkHit>, Vec<Position>, bool) {
    let judged = |at: &Position, a: Option<Asset>| a.and_then(|a| rank(at, &a).map(|r| (r, a)));
    let mut lists: Vec<Vec<Option<(u8, Asset)>>> = pages.iter_mut().map(|(at, page)| std::mem::take(&mut page.items).into_iter().skip(at.skip).map(|a| judged(at, a)).collect()).collect();
    let limit = limit.min(MAX_LINK_HITS);
    let lengths: Vec<usize> = lists.iter().map(Vec::len).collect();
    let (assets, used) = if paged {
        merge_fronts(&mut lists, limit, |a| a.0, |a| a.1.id.clone())
    } else {
        let mut assets: Vec<(u8, Asset)> = lists.into_iter().flatten().flatten().collect();
        // (stable: within one rank Immich's order stays)
        assets.sort_by_key(|(rank, _)| *rank);
        let mut seen = HashSet::new();
        assets.retain(|(_, asset)| seen.insert(asset.id.clone()));
        assets.truncate(limit);
        (assets, Vec::new())
    };
    let (mut go_on, mut capped) = (kept, false);
    for (((at, page), used), len) in pages.iter().zip(used).zip(lengths) {
        if used < len {
            go_on.push(Position { skip: at.skip + used, ..*at });
        } else {
            match page.next {
                Next::Page(page) => go_on.push(Position { page, skip: 0, ..*at }),
                Next::Capped => capped = true,
                Next::End => {}
            }
        }
    }
    let hits = assets.iter().map(|(_, asset)| {
        account.remember(&asset.id, &asset.file_name());
        hit(account, asset)
    });
    (hits.collect(), go_on, capped)
}

/// The rows for `query`: a text of several words is searched word by word, one word (or one quoted piece) as it stands.
pub fn run(net: &dyn Net, account: &AccountConfig, query: &str, limit: usize, paged: Option<&str>) -> Result<LinkSearchAnswer, String> {
    let words = words(query);
    match words.as_slice() {
        [] => one_word(net, account, "", limit, paged),
        [word] => one_word(net, account, word, limit, paged),
        _ => several::run(net, account, query.trim(), &words, limit, paged),
    }
}

/// The rows for one word. Without `paged` (a host without `link-more`): one page of every search, the best `limit` of them. With it (the cursor, empty for the
/// first page): one page of every search that is not finished, taken from the front of each, so that what did not fit stands first in the next page (EXT-460).
fn one_word(net: &dyn Net, account: &AccountConfig, query: &str, limit: usize, paged: Option<&str>) -> Result<LinkSearchAnswer, String> {
    let jobs = positions(paged.unwrap_or_default())?;
    // (an empty text would list the whole library)
    if query.is_empty() {
        return Ok(LinkSearchAnswer::default());
    }
    let answers = asked(net, account, jobs, |_| query)?;
    let lower = query.to_lowercase();
    let (hits, mut go_on, capped) = answer(account, limit, paged.is_some(), answers, |at, asset| Some(rank(at.by, asset, &lower)));
    go_on.sort_by_key(|p| SEARCHES.iter().position(|(by, _)| *by == p.by));
    Ok(match paged {
        Some(_) => LinkSearchAnswer { hits, next: cursor(&go_on), capped },
        None => LinkSearchAnswer { hits, ..Default::default() },
    })
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
