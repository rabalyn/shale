//! A link source that asks a server while the person types (#1584, EXT-431, EXT-435, ADR-0085): when a search leaves and for which account, which answers
//! count, what is kept in memory and which rows are listed ([`Search`], with the caller's clock), and the source that the registry of [`crate::link_prefix`]
//! lists for it ([`Server`]). Nothing here asks anyone: the caller takes what is due ([`Search::due`]) and hands the answers back ([`Search::answered`]).
//! No text of a search is logged or written to disk. Every text of an answer is cleaned, and the link of a row is made here, never taken from the add-on.

use crate::i18n::{tr, tr_args};
use crate::link_file::Download;
use crate::link_prefix::{self, Listing, Row, MAX_ROWS};
use crate::media::remake::Choice;
use crate::remote_text::plain_name;
use shale_source_protocol::{AccountRecord, LinkHit};
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long no key is pressed before a search leaves (EXT-435).
pub const PAUSE: Duration = Duration::from_millis(300);
/// The fewest characters that are searched for.
pub const MIN_CHARS: usize = 2;
/// The answers of this many texts are kept, per account.
pub const KEPT_TEXTS: usize = 32;
/// How long an answer is kept.
pub const KEPT_FOR: Duration = Duration::from_secs(60);
/// The longest text that is sent: the limit of the protocol for one line.
const MAX_QUERY: usize = 200;

/// One account that is searched.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    /// The account's settings, never a secret; only hits below its `url` are listed.
    pub record: AccountRecord,
}

/// What the line of the list says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Too short to be searched for.
    Short,
    Searching,
    /// Every account answered and there is no hit.
    Nothing,
    /// An account did not answer, or its answer was refused.
    Failed,
    /// There is nothing to say.
    Found,
}

/// The rows of one account for one text.
struct Kept {
    account: String,
    text: String,
    at: Instant,
    rows: Vec<Row>,
}

/// The searches of one source: of one add-on, over its accounts. A change of the accounts makes a new one, which drops what was kept.
pub struct Search {
    accounts: Vec<Account>,
    /// What the open list was last asked for, cleaned.
    text: String,
    since: Option<Instant>,
    /// A list shows this source: nothing is asked for while none does.
    open: bool,
    kept: VecDeque<Kept>,
    /// The requests that are out, as (account, text): at most one per account.
    out: Vec<(String, String)>,
    /// The accounts whose search for `text` failed.
    failed: Vec<String>,
    revision: u64,
}

impl Search {
    pub fn new(accounts: Vec<Account>) -> Search {
        Search { accounts, text: String::new(), since: None, open: false, kept: VecDeque::new(), out: Vec::new(), failed: Vec::new(), revision: 0 }
    }

    pub fn accounts(&self) -> &[Account] {
        &self.accounts
    }

    /// The list is open for `typed` at `now`; true when that is news (another text, or a list that was closed).
    pub fn typed(&mut self, typed: &str, now: Instant) -> bool {
        let text: String = plain_name(typed).chars().take(MAX_QUERY).collect();
        let same = self.text == text;
        if same && self.open {
            return false;
        }
        // (only here: rows that are on screen do not vanish because time passed)
        self.kept.retain(|k| now.saturating_duration_since(k.at) < KEPT_FOR);
        if !same {
            self.text = text;
            self.since = Some(now);
            self.failed.clear();
        }
        self.open = true;
        true
    }

    /// The list is gone.
    pub fn closed(&mut self) {
        self.open = false;
    }

    fn long_enough(&self) -> bool {
        self.text.chars().count() >= MIN_CHARS
    }

    fn kept_for(&self, account: &str) -> Option<&Kept> {
        self.kept.iter().find(|k| k.account == account && k.text == self.text)
    }

    /// Whether `account` has neither an answer nor a failure for the text.
    fn unanswered(&self, account: &str) -> bool {
        self.kept_for(account).is_none() && !self.failed.iter().any(|f| f == account)
    }

    /// The accounts that a search has to be sent for, the pause aside.
    fn wanted(&self) -> impl Iterator<Item = &Account> {
        let wanted = self.open && self.long_enough();
        self.accounts.iter().filter(move |a| wanted && self.unanswered(&a.id) && !self.out.iter().any(|(id, _)| *id == a.id))
    }

    /// The searches to send now, as (account, text); each counts as out from here on.
    pub fn due(&mut self, now: Instant) -> Vec<(Account, String)> {
        if self.since.is_none_or(|since| now.saturating_duration_since(since) < PAUSE) {
            return Vec::new();
        }
        let due: Vec<(Account, String)> = self.wanted().map(|a| (a.clone(), self.text.clone())).collect();
        self.out.extend(due.iter().map(|(a, text)| (a.id.clone(), text.clone())));
        due
    }

    /// How long until [`Search::due`] has something; none while nothing waits for the pause.
    pub fn wake_in(&self, now: Instant) -> Option<Duration> {
        self.wanted().next()?;
        Some(PAUSE.saturating_sub(now.saturating_duration_since(self.since?)))
    }

    /// The answer of `account` for `text`: its hits, or none for a failure. An answer for another text than the one that is listed is dropped.
    pub fn answered(&mut self, account: &str, text: &str, hits: Option<&[LinkHit]>, now: Instant) {
        let before = self.out.len();
        self.out.retain(|(id, asked)| id != account || asked != text);
        if before == self.out.len() || text != self.text {
            return;
        }
        let Some(url) = self.accounts.iter().find(|a| a.id == account).map(|a| a.record.url.clone()) else { return };
        match hits {
            Some(hits) => {
                self.kept.retain(|k| k.account != account || k.text != text);
                self.kept.push_back(Kept { account: account.to_string(), text: text.to_string(), at: now, rows: rows_of(hits, account, &url) });
                while self.kept.len() > KEPT_TEXTS * self.accounts.len() {
                    self.kept.pop_front();
                }
            }
            None => self.failed.push(account.to_string()),
        }
        self.revision += 1;
    }

    /// The rows for the text: the best of every account in turn, at most [`MAX_ROWS`]. With more than one account each row says which.
    pub fn rows(&self) -> Vec<Row> {
        let lists: Vec<(&Account, &[Row])> = self.accounts.iter().filter_map(|a| Some((a, self.kept_for(&a.id)?.rows.as_slice()))).collect();
        let mut out = Vec::new();
        for turn in 0..MAX_ROWS {
            for (account, rows) in &lists {
                let Some(row) = rows.get(turn) else { continue };
                let mut row = row.clone();
                if self.accounts.len() > 1 {
                    row.detail = joined(&row.detail, &plain_name(&account.name));
                }
                out.push(row);
            }
        }
        out.truncate(MAX_ROWS);
        out
    }

    pub fn state(&self) -> State {
        if !self.long_enough() {
            State::Short
        } else if !self.failed.is_empty() {
            State::Failed
        } else if self.accounts.iter().any(|a| self.unanswered(&a.id)) {
            State::Searching
        } else if self.rows().is_empty() {
            State::Nothing
        } else {
            State::Found
        }
    }

    /// Moves when an answer changes what is listed.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

fn joined(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_string(),
        (_, true) => a.to_string(),
        _ => format!("{a} · {b}"),
    }
}

/// The rows of the hits of `account` at `url`: a hit whose address is not on that account's server is dropped (EXT-431). A hit with a file can be
/// downloaded (EXT-447).
fn rows_of(hits: &[LinkHit], account: &str, url: &str) -> Vec<Row> {
    let own = hits.iter().filter(|h| crate::link_card::on_server(&h.url, url));
    own.take(MAX_ROWS)
        .map(|h| {
            let title = plain_name(&h.title);
            let link = link_prefix::markdown_link(&link_prefix::inert_words(&title), &h.url);
            let download = h.file.then(|| Download { account: account.to_string(), url: h.url.clone(), title: title.clone() });
            Row { label: title, detail: joined(&plain_name(&h.kind), &plain_name(&h.detail)), link, download }
        })
        .collect()
}

/// The source of an add-on in the registry: what the open list is asked for goes into its [`Search`], and `wake` asks for a frame so that the caller
/// looks at what is due.
pub struct Server {
    name: String,
    search: Mutex<Search>,
    /// what a download starts with (the add-on's settings, EXT-449)
    start: Mutex<Choice>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Server {
    pub fn new(name: &str, accounts: Vec<Account>, wake: Box<dyn Fn() + Send + Sync>) -> Server {
        Server { name: plain_name(name), search: Mutex::new(Search::new(accounts)), start: Mutex::default(), wake }
    }

    /// The settings' size and location, for the lists that open from now on.
    pub fn set_start_choice(&self, choice: Choice) {
        *self.start.lock().unwrap_or_else(|e| e.into_inner()) = choice;
    }

    pub fn search(&self) -> MutexGuard<'_, Search> {
        self.search.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn line(state: State) -> Option<String> {
    match state {
        State::Short => Some(tr_args("link-search-short", &[("count", &MIN_CHARS.to_string())])),
        State::Searching => Some(tr("link-search-searching")),
        State::Nothing => Some(tr("link-search-none")),
        State::Failed => Some(tr("link-search-failed")),
        State::Found => None,
    }
}

impl link_prefix::Source for Server {
    fn start_choice(&self) -> Choice {
        *self.start.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn list(&self, typed: &str) -> Listing {
        let mut search = self.search();
        if search.typed(typed, Instant::now()) {
            (self.wake)();
        }
        Listing { header: self.name.clone(), rows: search.rows(), hint: line(search.state()) }
    }

    fn revision(&self) -> u64 {
        self.search().revision()
    }

    fn asks_server(&self) -> bool {
        true
    }

    fn closed(&self) {
        self.search().closed();
    }
}

#[cfg(test)]
#[path = "link_search_tests.rs"]
mod tests;
