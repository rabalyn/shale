//! A search of several words (IMM-014, IMM-015). Immich looks for one piece inside one field, so no single request finds `meadow
//! lantern` where one word is in the file name and the other in the description. So up to three words are asked, each by file name
//! and by description, and a picture of these searches is shown only when every word is matched: by the answer of Immich to a
//! request for that word, or by a text that Shale reads of the picture. The smart search, when on, is asked once with the whole
//! text and is not compared, because it searches by meaning; its hits stand last.
//!
//! A page asks every search that is not finished, so at most 7 requests. The cursor holds numbers only and keeps nothing here.

use super::{answer, asked, number, paged_at, By, Position, BAD_CURSOR};
use crate::account::AccountConfig;
use crate::asset::Asset;
use crate::net::Net;
use shale_source_protocol::words::{holds_all, longest, matches};
use shale_source_protocol::LinkSearchAnswer;
use std::collections::HashMap;

/// The most words that are asked; all words are compared.
const MAX_ASKED: usize = 3;
/// Whether the hits of the smart search have to hold every word too.
const COMPARE_SMART: bool = false;
/// The number of the smart search in a cursor; a search of a word is `2 * word`, one more for the description.
const SMART: usize = 2 * MAX_ASKED;

fn number_of(at: &Position) -> usize {
    match at.by {
        By::Name => 2 * at.word,
        By::Description => 2 * at.word + 1,
        By::Content => SMART,
    }
}

/// The search of a number, for `asked` asked words.
fn search_of(number: usize, asked: usize) -> Option<(By, usize)> {
    match number {
        SMART => Some((By::Content, 0)),
        n if n / 2 < asked => Some((if n % 2 == 0 { By::Name } else { By::Description }, n / 2)),
        _ => None,
    }
}

/// `words;number:page.skip;…`: how many words were typed and the searches that are not finished; none when all are.
fn written(words: usize, positions: &[Position]) -> Option<String> {
    let entries: String = positions.iter().map(|p| format!(";{}:{}.{}", number_of(p), p.page, p.skip)).collect();
    (!positions.is_empty()).then(|| format!("{words}{entries}"))
}

/// The positions of `cursor` (empty: every search from its start), read strictly: for this number of words, of which `asked` are
/// asked, each search at most once and in the order of the numbers.
fn positions(cursor: &str, words: usize, asked: usize) -> Result<Vec<Position>, String> {
    let start = |number| search_of(number, asked).map(|(by, word)| Position { by, word, page: 1, skip: 0 });
    if cursor.is_empty() {
        return Ok((0..=SMART).filter_map(start).collect());
    }
    let mut parts = cursor.split(';');
    let said = parts.next().and_then(number).filter(|n| *n as usize == words);
    let mut all: Vec<Position> = Vec::new();
    for part in parts {
        let read = part.split_once(':').and_then(|(n, place)| {
            let n = number(n)? as usize;
            let (page, skip) = paged_at(place)?;
            Some(Position { page, skip, ..start(n)? })
        });
        let position = read.filter(|p| all.last().is_none_or(|last| number_of(last) < number_of(p)));
        all.push(position.ok_or(BAD_CURSOR)?);
    }
    match said {
        Some(_) if !all.is_empty() => Ok(all),
        _ => Err(BAD_CURSOR.into()),
    }
}

/// 0 for a name that begins with a word, 1 for one that holds all words, 2 for the rest.
fn rank(name: &str, words: &[String]) -> u8 {
    let lower = name.to_lowercase();
    if words.iter().any(|w| lower.starts_with(&w.to_lowercase())) {
        0
    } else if words.iter().all(|w| matches(w, name)) {
        1
    } else {
        2
    }
}

/// Whether every word is matched: one that Immich answered this picture to (`said`), and every other by a text of the picture.
fn holds(asset: &Asset, words: &[String], said: &[usize]) -> bool {
    let others: Vec<&String> = words.iter().enumerate().filter(|(i, _)| !said.contains(i)).map(|(_, w)| w).collect();
    others.is_empty() || holds_all(&others, &asset.searched())
}

/// One page for `words` (two or more) of the typed `text`: see [`super::run`].
pub(super) fn run(net: &dyn Net, account: &AccountConfig, text: &str, words: &[String], limit: usize, paged: Option<&str>) -> Result<LinkSearchAnswer, String> {
    let chosen = longest(words, MAX_ASKED);
    let jobs = positions(paged.unwrap_or_default(), words.len(), chosen.len())?;
    let answers = asked(net, account, jobs, |at| if at.by == By::Content { text } else { &words[chosen[at.word]] })?;
    // the words that Immich itself answered each picture to
    let mut said: HashMap<String, Vec<usize>> = HashMap::new();
    for (at, page) in answers.0.iter().filter(|(at, _)| at.by != By::Content) {
        for asset in page.items.iter().flatten() {
            said.entry(asset.id.clone()).or_default().push(chosen[at.word]);
        }
    }
    let (hits, mut go_on, capped) = answer(account, limit, paged.is_some(), answers, |at, asset| {
        let smart = at.by == By::Content;
        let shown = smart && !COMPARE_SMART || holds(asset, words, said.get(&asset.id).map(Vec::as_slice).unwrap_or_default());
        shown.then(|| if smart { 3 } else { rank(&asset.name, words) })
    });
    go_on.sort_by_key(number_of);
    Ok(match paged {
        Some(_) => LinkSearchAnswer { hits, next: written(words.len(), &go_on), capped },
        None => LinkSearchAnswer { hits, ..Default::default() },
    })
}

#[cfg(test)]
#[path = "search_words_tests.rs"]
mod tests;
