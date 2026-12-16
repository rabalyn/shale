//! `g:` in the search over everything (FRG-202, #1336): the entries of the snapshot ([`super::index`]) found offline with Shale's own matcher, and the state machine of
//! the server search that fills in below them.
//!
//! * [`local`] scores what is typed against the title, the labels, the author and the name of the repository of every entry with [`crate::name_match::Needle`],
//!   which normalises the typed text once and the names never (they were normalised when the snapshot was built). A number typed exactly (`1062`, `#1062`,
//!   `shale#1062`, `shale!7`) comes first. It runs when the text changes, on the worker of the search, never in a frame of the window.
//! * [`Remote`] is the server search, asked only for what the person has stopped typing: the clock is given by the caller, at most one request is in flight, an answer
//!   to older text is dropped and the answer is kept for the exact text only. It does nothing by itself: the caller (the glue in `extension::forge_index`) asks it
//!   when a frame has time, sends the request and hands the answer back.

use super::index::{Entry, Snapshot, Thing};
use super::{Item, ItemKind};
use crate::name_match::Needle;
use std::time::{Duration, Instant};

/// What a number typed exactly scores: above every score of the matcher.
const EXACT: i32 = 10_000;
/// What a match on the labels, the author or the repository loses against the same match on the title.
const LABELS_COST: i32 = 200;
const REPO_COST: i32 = 300;
const AUTHOR_COST: i32 = 400;

/// The wait after the last key before the server is asked (FRG-202).
pub const PAUSE: Duration = Duration::from_millis(700);
/// The fewest characters that are asked of the server.
pub const MIN_CHARS: usize = 3;
/// The most rows of the server that are kept.
pub const MAX_REMOTE: usize = 30;

/// One entry of the snapshot that the text finds: its place in [`Snapshot::entries`] and how well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub at: usize,
    pub score: i32,
}

/// A number typed as `1062`, `#1062`, `shale#1062` or `shale!7`: the repository part (in the form of the names, maybe empty) and the number.
fn number_form(text: &str) -> Option<(String, u64)> {
    let (repo, num) = match text.rfind(['#', '!']) {
        Some(i) => (&text[..i], &text[i + 1..]),
        None => ("", text),
    };
    let n = (!num.is_empty() && num.len() <= 18 && num.bytes().all(|b| b.is_ascii_digit())).then(|| num.parse::<u64>().ok()).flatten().filter(|n| *n > 0)?;
    Some((crate::vault::name_key(repo.trim()), n))
}

/// Whether the repository part typed names the repository of `e`: empty, the whole name or its last part.
fn repo_fits(e: &Entry, typed: &str) -> bool {
    typed.is_empty() || e.repo_key == typed || e.repo_key.rsplit('/').next() == Some(typed)
}

fn score_of(e: &Entry, exact: Option<&(String, u64)>, needle: &Needle) -> Option<i32> {
    if let Some((repo, n)) = exact {
        if e.number() == Some(*n) && repo_fits(e, repo) {
            return Some(EXACT);
        }
    }
    [needle.score(&e.title_key), needle.score(&e.labels_key).map(|s| s - LABELS_COST), needle.score(&e.repo_key).map(|s| s - REPO_COST), needle.score(&e.author_key).map(|s| s - AUTHOR_COST)].into_iter().flatten().max()
}

/// The entries `text` finds, best first, at most `limit`: a number typed exactly first, then by the score of the matcher; the same score: the repositories the person
/// follows, the open ones, the newest (FRG-202).
pub fn local(snap: &Snapshot, text: &str, limit: usize) -> Vec<Found> {
    let text = text.trim();
    if text.is_empty() || limit == 0 {
        return Vec::new();
    }
    let exact = number_form(text);
    let needle = Needle::new(text);
    let mut found: Vec<Found> = snap.entries().iter().enumerate().filter_map(|(at, e)| score_of(e, exact.as_ref(), &needle).map(|score| Found { at, score })).collect();
    let rank = |f: &Found| {
        let e = &snap.entries()[f.at];
        (std::cmp::Reverse(f.score), std::cmp::Reverse(e.own), std::cmp::Reverse(e.is_open()), std::cmp::Reverse(e.updated), f.at)
    };
    found.sort_by_key(rank);
    found.truncate(limit);
    found
}

/// A row of the server's answer, cleaned like an entry of the snapshot: what `g:` lists under its own heading.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteRow {
    pub account: String,
    pub repo: String,
    pub thing: Thing,
    pub item: Item,
}

impl RemoteRow {
    /// A row of an answer for `account`; none for a run (the search lists none) or a row that names no repository.
    pub fn of(account: &str, repo: &str, kind: ItemKind, mut item: Item) -> Option<RemoteRow> {
        let thing = Thing::of_kind(kind)?;
        if repo.is_empty() {
            return None;
        }
        item.title = super::text::line(&item.title);
        item.author = super::text::line(&item.author);
        Some(RemoteRow { account: account.to_string(), repo: repo.to_string(), thing, item })
    }
}

/// The server search of one text at a time.
#[derive(Debug, Default)]
pub struct Remote {
    /// the text typed last (trimmed)
    typed: String,
    changed: Option<Instant>,
    generation: u64,
    /// the request in flight: its generation
    flying: Option<u64>,
    /// the answer, and the text it is for
    answer: Option<(String, Vec<RemoteRow>)>,
    /// the text the last request was made for, so that the same text is not asked twice
    asked: Option<String>,
}

impl Remote {
    /// The person typed `text`: a new text starts the wait again and makes the old answer and the request in flight stale.
    pub fn typed(&mut self, text: &str, now: Instant) {
        let text = text.trim();
        if text == self.typed {
            return;
        }
        self.typed = text.to_string();
        self.changed = Some(now);
        self.generation += 1;
    }

    /// Whether the request of `generation` is still for the text that is typed (its answer would be kept).
    pub fn is_current(&self, generation: u64) -> bool {
        generation == self.generation
    }

    /// The text that is typed now (trimmed): what the request of the current generation asks for.
    pub fn current_text(&self) -> String {
        self.typed.clone()
    }

    /// Whether a request is in flight (at most one is). Built for tests only: [`Remote::due`] knows.
    #[cfg(test)]
    pub fn in_flight(&self) -> bool {
        self.flying.is_some()
    }

    /// Whether the typed text waits to be asked: it is long enough and no number, nothing is in flight and this very text was not asked yet. [`Remote::due`] and
    /// [`Remote::wake_in`] both decide by it, so a text that is never asked never wakes the window.
    fn waits(&self) -> bool {
        self.changed.is_some() && self.flying.is_none() && self.typed.chars().count() >= MIN_CHARS && number_form(&self.typed).is_none() && self.asked.as_deref() != Some(self.typed.as_str())
    }

    /// When the request for the typed text is due: the wait is over and the text [waits](Remote::waits). Gives its generation and the text, and counts the request as
    /// in flight.
    pub fn due(&mut self, now: Instant) -> Option<(u64, String)> {
        let waited = now.saturating_duration_since(self.changed?);
        if !self.waits() || waited < PAUSE {
            return None;
        }
        self.flying = Some(self.generation);
        self.asked = Some(self.typed.clone());
        Some((self.generation, self.typed.clone()))
    }

    /// When the next request could be due, for a repaint: none when nothing waits for the pause. Never zero for a text that [`Remote::due`] would not give.
    pub fn wake_in(&self, now: Instant) -> Option<Duration> {
        let changed = self.changed?;
        self.waits().then(|| PAUSE.saturating_sub(now.saturating_duration_since(changed)))
    }

    /// The person is not asking the server any more (a plain search, or the search was closed): what waits is dropped, an answer that is still to come is stale, and
    /// no row is shown. A request in flight stays counted until its answer comes, so at most one is ever out.
    pub fn cancel(&mut self) {
        if self.changed.is_none() && self.answer.is_none() && self.typed.is_empty() && self.asked.is_none() {
            return;
        }
        self.typed.clear();
        self.changed = None;
        self.answer = None;
        self.asked = None;
        self.generation += 1;
    }

    /// The answer of the request of `generation` (rows capped at [`MAX_REMOTE`]): kept when it is for the text that is typed now, dropped when the person typed on.
    /// Whether it was kept.
    pub fn answered(&mut self, generation: u64, rows: Vec<RemoteRow>) -> bool {
        if self.flying == Some(generation) {
            self.flying = None;
        }
        if generation != self.generation {
            return false;
        }
        let mut rows = rows;
        rows.truncate(MAX_REMOTE);
        self.answer = Some((self.typed.clone(), rows));
        true
    }

    /// The request of `generation` failed or was lost: it is no longer in flight. The same text is not asked again (a failing server is not asked in every
    /// frame); another text is.
    pub fn failed(&mut self, generation: u64) {
        if self.flying == Some(generation) {
            self.flying = None;
        }
    }

    /// The rows of the server for exactly `text` (none for another text: an answer for older text is never shown).
    pub fn rows_for(&self, text: &str) -> &[RemoteRow] {
        match &self.answer {
            Some((t, rows)) if t == text.trim() => rows,
            _ => &[],
        }
    }

    /// Forgets everything: the add-on is off or has no account.
    pub fn clear(&mut self) {
        *self = Remote::default();
    }
}
