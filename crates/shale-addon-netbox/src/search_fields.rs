//! The streams of custom fields (NBX-019): for an asked word, a type and a field of the account. What a page needs to know first
//! (NBX-020) is learned in rounds, then each stream that knows how is asked; all of it counts towards the page's requests.

use super::cursor::{Cursor, Stream};
use super::{encoded, from, listed, Asked, Listed, ROWS};
use crate::clean;
use crate::custom;
use crate::facts::{fetch, Form, Known, Learned, Want};
use crate::net::{at_once, Failure};
use serde_json::Value;
use shale_source_protocol::words::matches;
use shale_source_protocol::{LinkHit, MAX_LINK_LINE};
use std::collections::{HashMap, HashSet};

/// The ids of one request and of one look-up.
const IDS: usize = 20;

/// The objects a word finds in a list: the list, the asked word and the page of them.
type Look = (&'static str, usize, u64);

/// What a look-up found.
struct Found {
    ids: Vec<u64>,
    /// NetBox has more after them.
    more: bool,
}

/// A request before the searches.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    Fact(Want),
    Look(Look),
}

/// What one page learned and may not learn twice.
#[derive(Default)]
struct Turn {
    failed: Vec<Ask>,
    found: HashMap<Look, Found>,
}

/// A stream that knows its filter.
struct Ready {
    stream: Stream,
    filter: String,
    /// More ids follow those of `filter`.
    more_ids: bool,
}

/// What a stream needs next.
enum Next {
    Ask(Ask),
    Search(String, bool),
    /// Nothing of this field for this word.
    Done,
}

/// The answers of the field streams of a page, and those of them after whose rows more ids follow.
#[derive(Default)]
pub struct Answered {
    pub answers: Vec<(Stream, Listed)>,
    pub more_ids: HashSet<Stream>,
}

/// The name of the custom field a stream asks.
fn name<'a>(search: &Asked<'a>, stream: Stream) -> &'a str {
    stream.field().and_then(|f| search.account.custom.names.get(f)).map_or("", String::as_str)
}

/// Whether the object holds the word in the field of the stream.
pub fn holds(search: &Asked, stream: Stream, object: &Value) -> bool {
    let word = search.word(stream);
    custom::texts(&object["custom_fields"][name(search, stream)]).iter().any(|text| matches(word, text))
}

/// `cf_<name>=<value>` for the page `page` of `values`, and whether more follow.
fn among(name: &str, values: &[String], page: u64) -> Next {
    let from = usize::try_from(page).unwrap_or(usize::MAX).saturating_mul(IDS);
    let chunk: Vec<String> = values.iter().skip(from).take(IDS).map(|v| format!("cf_{name}={}", encoded(v))).collect();
    if chunk.is_empty() {
        return Next::Done;
    }
    Next::Search(chunk.join("&"), values.len() > from.saturating_add(IDS))
}

/// The filter of the field for a word, or what has to be asked before it is known.
fn next(search: &Asked, cursor: &mut Cursor, turn: &Turn, stream: Stream) -> Next {
    let (name, word) = (name(search, stream), search.word(stream));
    let known = search.account.facts().known(stream.place(), name);
    match known {
        Known::Never(_) => Next::Done,
        Known::Ask(want) => Next::Ask(Ask::Fact(want)),
        Known::Is(Form::Contains) => Next::Search(format!("cf_{name}__ic={}", encoded(word)), false),
        Known::Is(Form::Plain) => Next::Search(format!("cf_{name}={}", encoded(word)), false),
        // (only as NetBox writes it: a row with 7 does not hold `007`, which would look like a filter that NetBox ignores)
        Known::Is(Form::Number) => match word.parse::<i64>() {
            Ok(n) if n.to_string() == word => Next::Search(format!("cf_{name}={n}"), false),
            _ => Next::Done,
        },
        Known::Is(Form::Choices(set)) => {
            let values = search.account.facts().values_holding(set, word);
            among(name, &values, cursor.at(stream).page)
        }
        Known::Is(Form::Related(list)) => loop {
            let look = (list, stream.word(), cursor.at(stream).page);
            let Some(found) = turn.found.get(&look) else { return Next::Ask(Ask::Look(look)) };
            if !found.ids.is_empty() {
                let filter: Vec<String> = found.ids.iter().map(|id| format!("cf_{name}={id}")).collect();
                return Next::Search(filter.join("&"), found.more);
            }
            if !found.more {
                return Next::Done;
            }
            // none of this page of the look-up has the word in its name: on with the next
            cursor.turn(stream);
            if !cursor.streams().any(|s| s == stream) {
                return Next::Done;
            }
        },
    }
}

/// What the streams ask next within `left` requests: in the order of the streams, one request for a fact, two for a look-up and
/// the search after it, one for a search. `new` streams have begun on this page already.
fn plan(search: &Asked, cursor: &mut Cursor, turn: &Turn, mut left: usize, mut new: usize) -> (Vec<Ask>, Vec<Ready>) {
    let (mut asks, mut ready) = (Vec::new(), Vec::new());
    let streams: Vec<Stream> = cursor.streams().filter(|s| s.field().is_some()).collect();
    for stream in streams {
        if left == 0 || !cursor.may_begin(stream, new) || !cursor.streams().any(|s| s == stream) {
            continue;
        }
        new += usize::from(!cursor.has_begun(stream));
        match next(search, cursor, turn, stream) {
            Next::Done => cursor.close(stream),
            Next::Ask(ask) if turn.failed.contains(&ask) => {}
            Next::Ask(ask @ Ask::Fact(_)) => {
                if !asks.contains(&ask) {
                    asks.push(ask);
                    left -= 1;
                }
            }
            Next::Ask(ask @ Ask::Look(_)) => {
                let cost = if asks.contains(&ask) { 1 } else { 2 };
                if left >= cost {
                    if cost == 2 {
                        asks.push(ask);
                    }
                    left -= cost;
                }
            }
            Next::Search(filter, more_ids) => {
                ready.push(Ready { stream, filter, more_ids });
                left -= 1;
            }
        }
    }
    (asks, ready)
}

/// The objects of `list` whose name holds the word, one page of them.
fn look_up(search: &Asked, (list, word, page): Look) -> Result<Found, Failure> {
    let word = &search.words[search.at[word]];
    let offset = page * IDS as u64;
    let path = format!("{list}/?q={}&limit={IDS}{}&fields=id,display,name", encoded(word), from(offset));
    let found = listed(search.net, search.account, &path, (offset, IDS))?;
    // (NetBox may find the word in another text of the object; the rows say only its name, which has to hold it)
    let named = |o: &&Value| matches(word, &crate::kinds::named(o));
    let ids = found.objects.iter().filter(named).filter_map(|o| o["id"].as_u64().filter(|id| *id > 0)).collect();
    Ok(Found { ids, more: found.more })
}

enum Got {
    Fact(Learned),
    Look(Found),
}

/// Drops every field stream of a type.
fn close_type(cursor: &mut Cursor, place: usize) {
    let gone: Vec<Stream> = cursor.streams().filter(|s| s.field().is_some() && s.place() == place).collect();
    gone.into_iter().for_each(|s| cursor.close(s));
}

/// Takes what one request before the searches brought. A refused token ends the search; a type that may not be viewed, or has no
/// object, is finished; any other failure leaves its streams for the next page.
fn take(search: &Asked, cursor: &mut Cursor, turn: &mut Turn, ask: Ask, got: Result<Got, Failure>) -> Result<(), String> {
    match (got, ask) {
        (Err(Failure::Refused), _) => return Err(Failure::Refused.words("")),
        (Ok(Got::Look(found)), Ask::Look(look)) => drop(turn.found.insert(look, found)),
        (Ok(Got::Fact(Learned::Keys(None))), Ask::Fact(Want::Keys(place))) => close_type(cursor, place),
        (Ok(Got::Fact(learned)), Ask::Fact(want)) => search.account.facts().learn(&want, learned),
        (Err(Failure::Forbidden), Ask::Look((list, ..))) => search.account.facts().close_list(list),
        (Err(Failure::Forbidden), Ask::Fact(Want::Keys(place) | Want::Probe { place, .. })) => close_type(cursor, place),
        (_, ask) => turn.failed.push(ask),
    }
    Ok(())
}

fn search_one(search: &Asked, cursor: &Cursor, ready: &Ready) -> Result<Listed, Failure> {
    let kind = ready.stream.kind();
    let offset = cursor.at(ready.stream).rows;
    let path = format!("{}/?{}&limit={ROWS}{}&fields={}", kind.path, ready.filter, from(offset), search.row_fields(kind));
    listed(search.net, search.account, &path, (offset, ROWS))
}

/// Asks the field streams of a page with `left` requests; `new` streams have begun on it already.
pub fn run(search: &Asked, cursor: &mut Cursor, mut left: usize, new: usize) -> Result<Answered, String> {
    let mut turn = Turn::default();
    let ready = loop {
        let (asks, ready) = plan(search, cursor, &turn, left, new);
        if asks.is_empty() {
            break ready;
        }
        left -= asks.len();
        let got = at_once(&asks, |ask| match ask {
            Ask::Fact(want) => fetch(search.net, search.account, want).map(Got::Fact),
            Ask::Look(look) => look_up(search, *look).map(Got::Look),
        });
        for (ask, got) in asks.into_iter().zip(got) {
            take(search, cursor, &mut turn, ask, got)?;
        }
    };
    let results = at_once(&ready, |one| search_one(search, cursor, one));
    let mut all = Answered::default();
    for (one, result) in ready.into_iter().zip(results) {
        let stream = one.stream;
        match result {
            // NetBox gave rows of which none holds the word: it did not take the filter (NBX-020)
            Ok(answer) if !answer.objects.is_empty() && !answer.objects.iter().any(|o| holds(search, stream, o)) => {
                search.account.facts().forget(stream.place(), name(search, stream));
                cursor.close(stream);
            }
            Ok(answer) => {
                if one.more_ids {
                    all.more_ids.insert(stream);
                }
                all.answers.push((stream, answer));
            }
            Err(Failure::Refused) => return Err(Failure::Refused.words("")),
            Err(Failure::Forbidden) => cursor.close(stream),
            Err(Failure::Rejected) => {
                search.account.facts().forget(stream.place(), name(search, stream));
                cursor.close(stream);
            }
            Err(_) => {}
        }
    }
    Ok(all)
}

/// A row found by a custom field, and not by its name, says which: `Wing: north` before the rest of its detail, on every list
/// that holds the row.
pub fn say_which(search: &Asked, answers: &[(Stream, Listed)], lists: &mut [Vec<Option<LinkHit>>]) {
    let mut said: HashMap<String, Vec<String>> = HashMap::new();
    for ((stream, answer), rows) in answers.iter().zip(lists.iter()) {
        if stream.field().is_none() {
            continue;
        }
        let name = name(search, *stream);
        let label = custom::label(name, search.account.facts().label(name));
        for (row, object) in rows.iter().zip(&answer.objects) {
            let Some(row) = row.as_ref().filter(|row| !matches(search.word(*stream), &row.title)) else { continue };
            let note = format!("{label}: {}", custom::shown(&object["custom_fields"][name]));
            let notes = said.entry(row.url.clone()).or_default();
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
    }
    for row in lists.iter_mut().flatten().flatten() {
        let Some(notes) = said.get(&row.url) else { continue };
        let all: Vec<&str> = notes.iter().map(String::as_str).chain([row.detail.as_str()]).filter(|t| !t.is_empty()).collect();
        row.detail = clean::line(&all.join(" · "), MAX_LINK_LINE);
    }
}

#[cfg(test)]
#[path = "search_fields_tests.rs"]
mod tests;
