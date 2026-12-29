//! A search of several words (NBX-017, NBX-018). NetBox's `q` is one piece inside one field, so no single request finds `A1 224`
//! where `A1` is the site and `224` the room. So up to three words are asked, each with its own requests ("streams"), and a row is
//! shown only when every word is matched: by the answer of NetBox to a request for that word, or by a text that Shale reads of the
//! object. A word that names sites also asks the other words inside those sites (`site_id`), for the types that know that filter.
//!
//! With custom fields set (NBX-019) each asked word is also asked of each field, by [`fields`]; a text of one word comes here too.
//!
//! A page asks at most [`MAX_REQUESTS`] requests: the first streams that are not finished, in the order of their numbers; the
//! others wait in the cursor, which holds numbers only and keeps nothing here.

use super::{all_failed, encoded, from, hit, listed, token_said_no, Listed, BAD_CURSOR, MAX_OFFSET};
use crate::account::AccountConfig;
use crate::kinds::{named, Kind, KINDS};
use crate::net::{at_once, Failure, Net};
use serde_json::Value;
use shale_source_protocol::words::{holds_all, matches};
use shale_source_protocol::{merge_fronts, LinkHit, LinkSearchAnswer};
use std::collections::HashMap;

/// The most requests of one page, the look-ups of sites included. (When every one of them is forbidden, the `status/` of
/// NBX-008 comes on top.)
const MAX_REQUESTS: usize = 24;
/// The most words that are asked; all words are compared.
const MAX_ASKED: usize = 3;
/// The rows of one request.
const ROWS: usize = 25;
/// The most sites that one word names.
const MAX_SITES: usize = 20;

#[path = "search_cursor.rs"]
mod cursor;
#[path = "search_fields.rs"]
mod fields;

use cursor::{field_number, number_of, Cursor, Stream};

/// The places (in `words`) of the words that are asked: those of two characters or more, the longest first, at most
/// [`MAX_ASKED`]; without one, the first word.
fn asked_words(words: &[String]) -> Vec<usize> {
    let length = |i: &usize| words[*i].chars().count();
    let mut long: Vec<usize> = (0..words.len()).filter(|i| length(i) >= 2).collect();
    // (stable: words of one length stay in the order typed)
    long.sort_by_key(|i| std::cmp::Reverse(length(i)));
    long.truncate(MAX_ASKED);
    if long.is_empty() {
        long.push(0);
    }
    long
}

/// Every stream of the chosen types; those inside a site need a second asked word to name the site.
fn all_streams(account: &AccountConfig, asked: usize) -> Cursor {
    let mut cursor = Cursor::default();
    for (place, kind) in KINDS.iter().enumerate().filter(|(_, k)| account.kinds.iter().any(|c| c.path == k.path)) {
        for word in 0..asked {
            cursor.open(number_of(false, word, place));
            if kind.in_site && asked > 1 {
                cursor.open(number_of(true, word, place));
            }
            (0..account.custom.names.len()).for_each(|field| cursor.open(field_number(word, place, field)));
        }
    }
    cursor
}

/// Drops the streams of types that are not chosen any more, and of custom fields that are not set any more.
fn keep_chosen(cursor: &mut Cursor, account: &AccountConfig) {
    let set = |s: &Stream| account.kinds.iter().any(|k| k.path == s.kind().path) && s.field().is_none_or(|f| f < account.custom.names.len());
    let gone: Vec<Stream> = cursor.streams().filter(|s| !set(s)).collect();
    gone.into_iter().for_each(|s| cursor.close(s));
}

/// What one search asks with.
struct Asked<'a> {
    net: &'a dyn Net,
    account: &'a AccountConfig,
    words: &'a [String],
    /// The places of the asked words in `words`.
    at: Vec<usize>,
}

/// The sites that each asked word names; `None` where no look-up was made or it failed.
type Sites = Vec<Option<Vec<u64>>>;

impl Asked<'_> {
    fn word(&self, stream: Stream) -> &str {
        &self.words[self.at[stream.word()]]
    }

    /// The numbers of the sites whose name holds the word.
    fn sites_named(&self, word: &str) -> Result<Vec<u64>, Failure> {
        let path = format!("dcim/sites/?q={}&limit={MAX_SITES}&fields=id,name", encoded(word));
        let found = listed(self.net, self.account, &path, (0, MAX_SITES))?;
        Ok(found.objects.iter().filter(|site| matches(word, &named(&site["name"]))).filter_map(|site| site["id"].as_u64().filter(|id| *id > 0)).collect())
    }

    /// Looks up the sites of every word that a stream inside a site needs: one request each.
    fn look_up(&self, cursor: &Cursor) -> (Sites, usize) {
        let needed: Vec<usize> = (0..self.at.len()).filter(|&i| cursor.streams().any(|s| s.in_site() && s.word() != i)).collect();
        let found = at_once(&needed, |&i| self.sites_named(&self.words[self.at[i]]));
        let mut sites: Sites = vec![None; self.at.len()];
        for (&i, answer) in needed.iter().zip(found) {
            sites[i] = answer.ok();
        }
        (sites, needed.len())
    }

    /// The sites a stream asks inside: those of the other words, each once.
    fn inside(&self, stream: Stream, sites: &Sites) -> Vec<u64> {
        let mut all = Vec::new();
        for (_, ids) in sites.iter().enumerate().filter(|(i, _)| *i != stream.word()) {
            for id in ids.iter().flatten() {
                if !all.contains(id) {
                    all.push(*id);
                }
            }
        }
        all
    }

    /// The streams by site and by name of this page: the first of the open ones, as many as the limit leaves, and how many of
    /// them begin. A stream inside a site is finished when a look-up that it needs failed, or when no site is known for it: it is
    /// only a shortcut, the stream by name of its word and type reaches every one of its rows.
    ///
    /// They come before anything about custom fields, so a first page is never worse for having some (NBX-019).
    fn chosen(&self, cursor: &mut Cursor, sites: &Sites, looked: usize) -> (Vec<Stream>, usize) {
        let (mut todo, mut new) = (Vec::new(), 0);
        for stream in cursor.streams().filter(|s| s.field().is_none()).collect::<Vec<_>>() {
            let failed = || sites.iter().enumerate().any(|(i, ids)| i != stream.word() && ids.is_none());
            if stream.in_site() && (failed() || self.inside(stream, sites).is_empty()) {
                cursor.close(stream);
            } else if todo.len() < MAX_REQUESTS - looked && cursor.may_begin(stream, new) {
                new += usize::from(!cursor.has_begun(stream));
                todo.push(stream);
            }
        }
        (todo, new)
    }

    /// The `fields=` of a row: what its card reads, the custom fields when some are set, and its page.
    fn row_fields(&self, kind: &Kind) -> String {
        let custom = if self.account.custom.names.is_empty() { "" } else { ",custom_fields" };
        // (the address of a row is its `display_url` where the account's server says it, NBX-006)
        let url = if kind.card_fields.split(',').any(|f| f == "display_url") { "" } else { ",display_url" };
        format!("{}{custom}{url}", kind.card_fields)
    }

    fn ask(&self, stream: Stream, offset: u64, sites: &Sites) -> Result<Listed, Failure> {
        let kind = stream.kind();
        let inside: String = if stream.in_site() { self.inside(stream, sites).iter().map(|id| format!("&site_id={id}")).collect() } else { String::new() };
        let path = format!("{}/?q={}&limit={ROWS}{}{inside}&fields={}", kind.path, encoded(self.word(stream)), from(offset), self.row_fields(kind));
        listed(self.net, self.account, &path, (offset, ROWS))
    }

    /// The rows of each answer, a row that lacks a word left empty.
    fn rows(&self, answers: &[(Stream, Listed)], sites: &Sites) -> Vec<Vec<Option<LinkHit>>> {
        let hits: Vec<Vec<Option<LinkHit>>> = answers.iter().map(|(s, a)| a.objects.iter().map(|o| hit(self.account, s.kind(), o)).collect()).collect();
        // the words that NetBox itself answered each object to
        let mut said: HashMap<String, Vec<usize>> = HashMap::new();
        for ((stream, answer), rows) in answers.iter().zip(&hits) {
            for (row, object) in rows.iter().zip(&answer.objects) {
                let taken = stream.field().is_none() || fields::holds(self, *stream, object);
                if let Some(row) = row.as_ref().filter(|_| taken) {
                    said.entry(row.url.clone()).or_default().push(self.at[stream.word()]);
                }
            }
        }
        let judged = answers.iter().zip(hits).map(|((stream, answer), rows)| {
            let kept = |(row, object): (Option<LinkHit>, &Value)| row.filter(|row| self.holds(*stream, sites, row, object, &said));
            rows.into_iter().zip(&answer.objects).map(kept).collect()
        });
        judged.collect()
    }

    /// Whether the object of a row matches every word, and for a stream inside a site, whether its own site holds one of the
    /// words that named sites (NetBox ignores a filter that it does not know).
    fn holds(&self, stream: Stream, sites: &Sites, row: &LinkHit, object: &Value, said: &HashMap<String, Vec<usize>>) -> bool {
        let kind = stream.kind();
        if stream.in_site() {
            let site = crate::kinds::site(object);
            let named_by_word = |(i, ids): (usize, &Option<Vec<u64>>)| i != stream.word() && ids.as_ref().is_some_and(|ids| !ids.is_empty()) && matches(&self.words[self.at[i]], &site);
            if !sites.iter().enumerate().any(named_by_word) {
                return false;
            }
        }
        // (a row of a custom field has to hold the word in that field)
        if stream.field().is_some() && !fields::holds(self, stream, object) {
            return false;
        }
        let answered = said.get(&row.url).map(Vec::as_slice).unwrap_or_default();
        let others: Vec<&String> = self.words.iter().enumerate().filter(|(i, _)| !answered.contains(i)).map(|(_, w)| w).collect();
        others.is_empty() || holds_all(&others, &texts(kind, object, &row.title, &self.account.custom.names))
    }
}

/// What a word is compared with: what the card of the object shows, but for the last change and the custom fields that are
/// not set.
fn texts(kind: &Kind, object: &Value, title: &str, custom: &[String]) -> Vec<String> {
    let mut all = vec![title.to_string(), kind.label.to_string(), named(&object["status"])];
    all.extend(kind.fields.iter().map(|field| (field.read)(object)));
    all.extend(object["tags"].as_array().into_iter().flatten().map(named));
    all.extend(custom.iter().flat_map(|name| crate::custom::texts(&object["custom_fields"][name])));
    all
}

/// 0 for a name that holds all words, 1 for one that holds some, 2 for the rest.
fn rank(title: &str, words: &[String]) -> u8 {
    if holds_all(words, &[title]) {
        0
    } else if words.iter().any(|w| matches(w, title)) {
        1
    } else {
        2
    }
}

/// The streams whose answer came, with the answer, and those that failed, with why.
type Answers = (Vec<(Stream, Listed)>, Vec<(Stream, Failure)>);

/// Asks the streams of one page. A refused token ends all; when every stream failed, so does the reason, unless all are only
/// forbidden and others wait.
fn asked(search: &Asked, todo: &[Stream], cursor: &Cursor, sites: &Sites) -> Result<Answers, String> {
    let results = at_once(todo, |&stream| search.ask(stream, cursor.at(stream).rows, sites));
    let (mut answers, mut failed) = (Vec::new(), Vec::new());
    for (&stream, result) in todo.iter().zip(results) {
        match result {
            Ok(answer) => answers.push((stream, answer)),
            Err(Failure::Refused) => return Err(Failure::Refused.words("")),
            Err(failure) => failed.push((stream, failure)),
        }
    }
    if !todo.is_empty() && answers.is_empty() {
        let failures: Vec<Failure> = failed.iter().map(|&(_, f)| f).collect();
        if token_said_no(search.net, search.account, &failures) {
            return Err(Failure::Refused.words(""));
        }
        let waiting = cursor.streams().any(|s| s.field().is_none() && !todo.contains(&s));
        if !waiting || failures.iter().any(|f| *f != Failure::Forbidden) {
            // each type once, in the order of the types
            let mut of: Vec<(usize, Failure)> = failed.iter().map(|&(s, f)| (s.place(), f)).collect();
            of.sort_by_key(|&(place, f)| (place, f == Failure::Forbidden));
            of.dedup_by_key(|&mut (place, _)| place);
            let kinds: Vec<&Kind> = of.iter().map(|&(place, _)| &KINDS[place]).collect();
            return Err(all_failed(&kinds, &of.iter().map(|&(_, f)| f).collect::<Vec<_>>()));
        }
    }
    Ok((answers, failed))
}

/// A type that the token may not view and never listed is finished, in every stream that has not begun.
fn close_forbidden(cursor: &mut Cursor, failed: &[(Stream, Failure)]) {
    let not_viewed = |s: &Stream, cursor: &Cursor| failed.iter().any(|&(f, why)| why == Failure::Forbidden && f.place() == s.place() && !cursor.has_begun(f));
    let gone: Vec<Stream> = cursor.streams().filter(|s| !cursor.has_begun(*s) && not_viewed(s, cursor)).collect();
    gone.into_iter().for_each(|s| cursor.close(s));
}

/// One page for `words` (two or more): see [`super::run`].
pub(super) fn run(net: &dyn Net, account: &AccountConfig, words: &[String], limit: usize, paged: Option<&str>) -> Result<LinkSearchAnswer, String> {
    let search = Asked { net, account, words, at: asked_words(words) };
    let mut cursor = match paged.filter(|c| !c.is_empty()) {
        Some(text) => Cursor::read(text, words.len(), search.at.len())?,
        None => all_streams(account, search.at.len()),
    };
    keep_chosen(&mut cursor, account);
    let (sites, looked) = search.look_up(&cursor);
    let (todo, new) = search.chosen(&mut cursor, &sites, looked);
    let (mut answers, failed) = asked(&search, &todo, &cursor, &sites)?;
    close_forbidden(&mut cursor, &failed);
    let left = MAX_REQUESTS - looked - todo.len();
    let custom = fields::run(&search, &mut cursor, left, new)?;
    answers.extend(custom.answers);
    let mut lists = search.rows(&answers, &sites);
    fields::say_which(&search, &answers, &mut lists);
    let lengths: Vec<usize> = lists.iter().map(Vec::len).collect();
    let (hits, used) = merge_fronts(&mut lists, limit, |h| rank(&h.title, words), |h| h.url.clone());
    if paged.is_none() {
        return Ok(LinkSearchAnswer { hits, ..Default::default() });
    }
    let mut capped = false;
    for (((stream, answer), used), length) in answers.iter().zip(used).zip(lengths) {
        capped |= answer.capped;
        if used == length && !answer.more {
            if custom.more_ids.contains(stream) {
                cursor.turn(*stream);
            } else {
                cursor.close(*stream);
            }
        } else {
            cursor.advance(*stream, used as u64);
        }
    }
    Ok(LinkSearchAnswer { hits, next: cursor.written(words.len()), capped })
}

#[cfg(test)]
#[path = "search_words_tests.rs"]
mod tests;
