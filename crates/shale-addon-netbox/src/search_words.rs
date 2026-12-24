//! A search of several words (NBX-017, NBX-018). NetBox's `q` is one piece inside one field, so no single request finds `A1 224`
//! where `A1` is the site and `224` the room. So up to three words are asked, each with its own requests ("streams"), and a row is
//! shown only when every word is matched: by the answer of NetBox to a request for that word, or by a text that Shale reads of the
//! object. A word that names sites also asks the other words inside those sites (`site_id`), for the types that know that filter.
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
use std::collections::{BTreeMap, HashMap};

/// The most requests of one page, the look-ups of sites included. (When every one of them is forbidden, the `status/` of
/// NBX-008 comes on top.)
const MAX_REQUESTS: usize = 24;
/// The most words that are asked; all words are compared.
const MAX_ASKED: usize = 3;
/// The rows of one request.
const ROWS: usize = 25;
/// The most sites that one word names.
const MAX_SITES: usize = 20;

/// The streams of one sort: one for each asked word and type.
const PER_SORT: usize = MAX_ASKED * KINDS.len();
/// Every stream has a number, and the numbers are the order they are asked in: first the streams inside a site (word by word, type
/// by type), then those by name. A further sort of request (custom fields, #1629) is a further block of numbers.
const STREAMS: usize = 2 * PER_SORT;
const _: () = assert!(STREAMS <= 128, "the cursor's mask is a u128");

fn number_of(in_site: bool, word: usize, place: usize) -> usize {
    usize::from(!in_site) * PER_SORT + word * KINDS.len() + place
}

/// One stream: the asked word it asks, its type, and whether inside the sites that other words name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stream {
    number: usize,
}

impl Stream {
    fn in_site(self) -> bool {
        self.number < PER_SORT
    }

    fn word(self) -> usize {
        self.number / KINDS.len() % MAX_ASKED
    }

    fn place(self) -> usize {
        self.number % KINDS.len()
    }

    fn kind(self) -> &'static Kind {
        &KINDS[self.place()]
    }
}

/// The streams that are not finished (a bit for each number) and how many rows are used of those that have begun.
#[derive(Debug, Default, PartialEq, Eq)]
struct Cursor {
    open: u128,
    offsets: BTreeMap<usize, u64>,
}

impl Cursor {
    fn streams(&self) -> impl Iterator<Item = Stream> + '_ {
        (0..STREAMS).filter(|n| self.open >> n & 1 == 1).map(|number| Stream { number })
    }

    fn close(&mut self, stream: Stream) {
        self.open &= !(1 << stream.number);
        self.offsets.remove(&stream.number);
    }

    fn offset(&self, stream: Stream) -> u64 {
        self.offsets.get(&stream.number).copied().unwrap_or(0)
    }

    /// `words;open;number:offset;…`: how many words were typed, the bits of the streams that are not finished, and the offsets of
    /// those that have begun. None when all are finished. A stream begins only when it was asked, so there are at most
    /// [`MAX_REQUESTS`] offsets and the text stays far below the 512 bytes of a cursor.
    fn written(&self, words: usize) -> Option<String> {
        let offsets: String = self.offsets.iter().map(|(number, offset)| format!(";{number}:{offset}")).collect();
        (self.open != 0).then(|| format!("{words};{}{offsets}", self.open))
    }

    /// The cursor of `text`, read strictly: for this number of words, of which `asked` are asked.
    fn read(text: &str, words: usize, asked: usize) -> Result<Cursor, String> {
        let digits = |text: &str| Some(text).filter(|t| !t.is_empty() && t.len() <= 20 && t.bytes().all(|b| b.is_ascii_digit())).and_then(|t| t.parse::<u128>().ok());
        let mut parts = text.split(';');
        let said = parts.next().and_then(digits).filter(|n| *n == words as u128);
        let open = parts.next().and_then(digits).filter(|open| *open != 0 && open >> STREAMS == 0);
        let (Some(_), Some(open)) = (said, open) else { return Err(BAD_CURSOR.into()) };
        let mut cursor = Cursor { open, offsets: BTreeMap::new() };
        if cursor.streams().any(|s| s.word() >= asked || s.in_site() && !(asked > 1 && s.kind().in_site)) {
            return Err(BAD_CURSOR.into());
        }
        for part in parts {
            let read = part.split_once(':').and_then(|(n, o)| Some((usize::try_from(digits(n)?).ok()?, u64::try_from(digits(o)?).ok()?)));
            let fits = |&(n, o): &(usize, u64)| n < STREAMS && open >> n & 1 == 1 && (1..=MAX_OFFSET).contains(&o) && cursor.offsets.keys().all(|&last| last < n);
            let (number, offset) = read.filter(fits).ok_or(BAD_CURSOR)?;
            cursor.offsets.insert(number, offset);
            if cursor.offsets.len() > MAX_REQUESTS {
                return Err(BAD_CURSOR.into());
            }
        }
        Ok(cursor)
    }
}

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
            cursor.open |= 1 << number_of(false, word, place);
            if kind.in_site && asked > 1 {
                cursor.open |= 1 << number_of(true, word, place);
            }
        }
    }
    cursor
}

/// Drops the streams of types that are not chosen any more.
fn keep_chosen(cursor: &mut Cursor, account: &AccountConfig) {
    let gone: Vec<Stream> = cursor.streams().filter(|s| !account.kinds.iter().any(|k| k.path == s.kind().path)).collect();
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

    /// The streams of this page: the first of the open ones that can be asked, as many as the limit leaves. A stream inside a
    /// site that no site is known for is finished; while a look-up failed, a later page keeps it.
    ///
    /// The streams that have begun stand first in line, and no more than [`MAX_REQUESTS`] ever begin (the cursor's offsets): a
    /// stream that waited for a look-up must not push them out and begin in their place.
    fn chosen(&self, cursor: &mut Cursor, sites: &Sites, first: bool, looked: usize) -> Vec<Stream> {
        let mut askable = Vec::new();
        for stream in cursor.streams().collect::<Vec<_>>() {
            if stream.in_site() {
                let failed = sites.iter().enumerate().any(|(i, ids)| i != stream.word() && ids.is_none());
                if failed && !first {
                    continue;
                }
                if self.inside(stream, sites).is_empty() {
                    cursor.close(stream);
                    continue;
                }
            }
            askable.push(stream);
        }
        let (mut todo, new): (Vec<Stream>, Vec<Stream>) = askable.into_iter().partition(|s| cursor.offset(*s) > 0);
        let room = MAX_REQUESTS - looked;
        todo.truncate(room);
        let beginning = (room - todo.len()).min(MAX_REQUESTS.saturating_sub(cursor.offsets.len()));
        todo.extend(new.into_iter().take(beginning));
        todo.sort_by_key(|s| s.number);
        todo
    }

    fn ask(&self, stream: Stream, offset: u64, sites: &Sites) -> Result<Listed, Failure> {
        let kind = stream.kind();
        let inside: String = if stream.in_site() { self.inside(stream, sites).iter().map(|id| format!("&site_id={id}")).collect() } else { String::new() };
        // (the address of a row is its `display_url` where the account's server says it, NBX-006)
        let url = if kind.card_fields.split(',').any(|f| f == "display_url") { "" } else { ",display_url" };
        let path = format!("{}/?q={}&limit={ROWS}{}{inside}&fields={}{url}", kind.path, encoded(self.word(stream)), from(offset), kind.card_fields);
        listed(self.net, self.account, &path, (offset, ROWS))
    }

    /// The rows of each answer, a row that lacks a word left empty.
    fn rows(&self, answers: &[(Stream, Listed)], sites: &Sites) -> Vec<Vec<Option<LinkHit>>> {
        let hits: Vec<Vec<Option<LinkHit>>> = answers.iter().map(|(s, a)| a.objects.iter().map(|o| hit(self.account, s.kind(), o)).collect()).collect();
        // the words that NetBox itself answered each object to
        let mut said: HashMap<String, Vec<usize>> = HashMap::new();
        for ((stream, _), rows) in answers.iter().zip(&hits) {
            for row in rows.iter().flatten() {
                said.entry(row.url.clone()).or_default().push(self.at[stream.word()]);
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
        let answered = said.get(&row.url).map(Vec::as_slice).unwrap_or_default();
        let others: Vec<&String> = self.words.iter().enumerate().filter(|(i, _)| !answered.contains(i)).map(|(_, w)| w).collect();
        others.is_empty() || holds_all(&others, &texts(kind, object, &row.title))
    }
}

/// What a word is compared with: what the card of the object shows, but for the last change.
fn texts(kind: &Kind, object: &Value, title: &str) -> Vec<String> {
    let mut all = vec![title.to_string(), kind.label.to_string(), named(&object["status"])];
    all.extend(kind.fields.iter().map(|field| (field.read)(object)));
    all.extend(object["tags"].as_array().into_iter().flatten().map(named));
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
    let results = at_once(todo, |&stream| search.ask(stream, cursor.offset(stream), sites));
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
        let waiting = cursor.streams().any(|s| !todo.contains(&s));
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
    let not_viewed = |s: &Stream, cursor: &Cursor| failed.iter().any(|&(f, why)| why == Failure::Forbidden && f.place() == s.place() && cursor.offset(f) == 0);
    let gone: Vec<Stream> = cursor.streams().filter(|s| cursor.offset(*s) == 0 && not_viewed(s, cursor)).collect();
    gone.into_iter().for_each(|s| cursor.close(s));
}

/// One page for `words` (two or more): see [`super::run`].
pub(super) fn run(net: &dyn Net, account: &AccountConfig, words: &[String], limit: usize, paged: Option<&str>) -> Result<LinkSearchAnswer, String> {
    let search = Asked { net, account, words, at: asked_words(words) };
    let first = paged.unwrap_or_default().is_empty();
    let mut cursor = match paged.filter(|c| !c.is_empty()) {
        Some(text) => Cursor::read(text, words.len(), search.at.len())?,
        None => all_streams(account, search.at.len()),
    };
    keep_chosen(&mut cursor, account);
    let (sites, looked) = search.look_up(&cursor);
    let todo = search.chosen(&mut cursor, &sites, first, looked);
    let (answers, failed) = asked(&search, &todo, &cursor, &sites)?;
    let mut lists = search.rows(&answers, &sites);
    let lengths: Vec<usize> = lists.iter().map(Vec::len).collect();
    let (hits, used) = merge_fronts(&mut lists, limit, |h| rank(&h.title, words), |h| h.url.clone());
    if paged.is_none() {
        return Ok(LinkSearchAnswer { hits, ..Default::default() });
    }
    close_forbidden(&mut cursor, &failed);
    let mut capped = false;
    for (((stream, answer), used), length) in answers.iter().zip(used).zip(lengths) {
        capped |= answer.capped;
        if used == length && !answer.more {
            cursor.close(*stream);
        } else if used > 0 {
            *cursor.offsets.entry(stream.number).or_default() += used as u64;
        }
    }
    Ok(LinkSearchAnswer { hits, next: cursor.written(words.len()), capped })
}

#[cfg(test)]
#[path = "search_words_tests.rs"]
mod tests;
