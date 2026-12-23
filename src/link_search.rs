//! A link source that asks a server while the person types (#1584, EXT-431, EXT-435, ADR-0085): when a search leaves and for which account, which answers
//! count, what is kept in memory and which rows are listed ([`Search`], with the caller's clock), and the source that the registry of [`crate::link_prefix`]
//! lists for it ([`Server`]). Nothing here asks anyone: the caller takes what is due ([`Search::due`]) and hands the answers back ([`Search::answered`]).
//! No text of a search is logged or written to disk. Every text of an answer is cleaned, and the link of a row is made here, never taken from the add-on.

use crate::i18n::{tr, tr_args};
use crate::link_card::Key;
use crate::link_file::Download;
use crate::link_pages::{Feed, Rest};
use crate::link_picture::{At, Pictures, Shown};
use crate::link_prefix::{self, Listing, Row, MAX_ROWS};
use crate::media::remake::Choice;
use crate::remote_text::plain_name;
use eframe::egui;
use shale_source_protocol::{AccountRecord, LinkHit, LinkSearchAnswer, MAX_LINK_HITS};
use std::collections::{HashSet, VecDeque};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long no key is pressed before a search leaves (EXT-435).
pub const PAUSE: Duration = Duration::from_millis(300);
/// How long neither the text nor the rows changed before the small pictures of the rows are asked for (EXT-458).
pub const REST: Duration = Duration::from_millis(300);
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
    /// Of the rows with a small picture: the link and the address to ask it for.
    pictured: Vec<(String, String)>,
    /// The rows of the further pages, each with the number of its arrival over all accounts.
    more: Vec<(u64, Row)>,
    /// The addresses listed, so that none comes twice.
    urls: HashSet<String>,
    /// Of those, the ones of the further pages.
    more_urls: Vec<String>,
    /// Where the search goes on; none for an add-on that gives one page.
    feed: Option<Feed>,
    /// Where it went on after the first page, and how many of `pictured` are of that page: what is left when the list goes (EXT-462).
    first: (Option<Feed>, usize),
}

impl Kept {
    /// Drops the further pages; whether there were any.
    fn first_page_only(&mut self) -> bool {
        if self.feed == self.first.0 && self.more.is_empty() {
            return false;
        }
        self.more = Vec::new();
        for url in self.more_urls.drain(..) {
            self.urls.remove(&url);
        }
        self.pictured.truncate(self.first.1);
        self.feed = self.first.0.clone();
        true
    }
}

/// The searches of one source: of one add-on, over its accounts. A change of the accounts makes a new one, which drops what was kept.
pub struct Search {
    accounts: Vec<Account>,
    /// What the open list was last asked for, cleaned.
    text: String,
    since: Option<Instant>,
    /// When the text or the rows last changed.
    changed: Option<Instant>,
    /// A list shows this source: nothing is asked for while none does.
    open: bool,
    kept: VecDeque<Kept>,
    /// The requests that are out, as (account, text): at most one per account.
    out: Vec<(String, String)>,
    /// The accounts whose search for `text` failed.
    failed: Vec<String>,
    revision: u64,
    /// The person moved near the end and the next pages are not sent yet.
    wished: bool,
    /// Counts the rows of further pages.
    arrived: u64,
}

impl Search {
    pub fn new(accounts: Vec<Account>) -> Search {
        Search { accounts, text: String::new(), since: None, changed: None, open: false, kept: VecDeque::new(), out: Vec::new(), failed: Vec::new(), revision: 0, wished: false, arrived: 0 }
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
            self.changed = Some(now);
            self.failed.clear();
            self.wished = false;
            self.first_pages_only(|kept, text| kept != text);
        }
        self.open = true;
        true
    }

    /// The list is gone.
    pub fn closed(&mut self) {
        (self.open, self.wished) = (false, false);
        self.first_pages_only(|_, _| true);
    }

    /// The paging of the texts that `leaving` names stops: what is kept of them is their first page.
    fn first_pages_only(&mut self, leaving: impl Fn(&str, &str) -> bool) {
        let mut dropped = false;
        for kept in self.kept.iter_mut().filter(|k| leaving(&k.text, &self.text)) {
            dropped |= kept.first_page_only();
        }
        self.revision += u64::from(dropped);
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

    /// The person moved near the end of the list: the next pages are to be sent, those that failed again. Nothing while a first page is not here.
    pub fn wish_more(&mut self) {
        if !self.open || !self.long_enough() || self.accounts.iter().any(|a| self.unanswered(&a.id)) {
            return;
        }
        for kept in self.kept.iter_mut().filter(|k| k.text == self.text) {
            let Some(feed) = kept.feed.as_mut().filter(|f| f.next().is_some()) else { continue };
            feed.retry();
            if !self.wished {
                (self.wished, self.revision) = (true, self.revision + 1);
            }
        }
    }

    /// The further pages to send now, as (account, text, cursor): only after [`Search::wish_more`], and one request out per account. Each counts as out from
    /// here on.
    pub fn due_more(&mut self) -> Vec<(Account, String, String)> {
        if !std::mem::take(&mut self.wished) {
            return Vec::new();
        }
        let mut due = Vec::new();
        for account in &self.accounts {
            let kept = self.kept_for(&account.id).and_then(|k| k.feed.as_ref());
            let Some(next) = kept.and_then(Feed::next) else { continue };
            // (a request for an earlier text is still out: the wish stays)
            match self.out.iter().find(|(id, _)| *id == account.id) {
                Some((_, text)) => self.wished |= *text != self.text,
                None => due.push((account.clone(), self.text.clone(), next.to_string())),
            }
        }
        self.out.extend(due.iter().map(|(a, text, _)| (a.id.clone(), text.clone())));
        due
    }

    /// Whether the list is paged, and what there is after its rows (EXT-461).
    pub fn rest(&self) -> Rest {
        let kept: Vec<(&Account, &Feed)> = self.accounts.iter().filter_map(|a| Some((a, self.kept_for(&a.id)?.feed.as_ref()?))).collect();
        if kept.is_empty() {
            return Rest::Unknown;
        }
        if self.accounts.iter().any(|a| self.unanswered(&a.id)) {
            return Rest::Waiting;
        }
        if self.wished || kept.iter().any(|(a, _)| self.out.iter().any(|(id, text)| *id == a.id && *text == self.text)) {
            return Rest::Loading;
        }
        match Feed::rest(kept.iter().map(|(_, f)| *f)) {
            // (that these are all can't be said when an account did not answer, and need not be said of nothing)
            Rest::All if !self.failed.is_empty() || !self.has_rows() => Rest::Waiting,
            rest => rest,
        }
    }

    /// How long until [`Search::due`] has something; none while nothing waits for the pause.
    pub fn wake_in(&self, now: Instant) -> Option<Duration> {
        self.wanted().next()?;
        Some(PAUSE.saturating_sub(now.saturating_duration_since(self.since?)))
    }

    /// Whether a search of this source is out.
    pub fn busy(&self) -> bool {
        !self.out.is_empty()
    }

    /// How long until the open list came to rest, so that its small pictures may be asked for; none while it rests, or while nothing will
    /// make it rest (it is closed, or a search is out).
    pub fn rest_in(&self, now: Instant) -> Option<Duration> {
        if !self.open || self.busy() {
            return None;
        }
        let left = REST.saturating_sub(now.saturating_duration_since(self.changed?));
        (!left.is_zero()).then_some(left)
    }

    /// Whether the list is open, no search is out and neither the text nor the rows changed for [`REST`].
    pub fn rested(&self, now: Instant) -> bool {
        self.open && !self.busy() && self.changed.is_some() && self.rest_in(now).is_none()
    }

    /// Whether a listed row has a small picture.
    pub fn has_pictures(&self) -> bool {
        self.accounts.iter().filter_map(|a| self.kept_for(&a.id)).any(|kept| !kept.pictured.is_empty())
    }

    /// The account and the address of the small picture of the row with `link`, for the text.
    pub fn picture_of(&self, link: &str) -> Option<(String, String)> {
        let lists = self.accounts.iter().filter_map(|a| self.kept_for(&a.id));
        lists.flat_map(|kept| kept.pictured.iter().map(move |p| (kept.account.clone(), p))).find(|(_, p)| p.0 == link).map(|(account, p)| (account, p.1.clone()))
    }

    /// The answer of `account` for `text` from an add-on that gives one page: its hits, or none for a failure. An answer for another text than the one that is
    /// listed is dropped.
    pub fn answered(&mut self, account: &str, text: &str, hits: Option<&[LinkHit]>, now: Instant) {
        if self.was_out(account, text) {
            self.first_page(account, text, hits.map(|hits| (hits, None)), now);
        }
    }

    /// The answer to a request of a paged add-on, sent with the cursor `sent` (empty: the first page).
    pub fn page_answered(&mut self, account: &str, text: &str, sent: &str, answer: Option<&LinkSearchAnswer>, now: Instant) {
        if !self.was_out(account, text) {
            return;
        }
        if sent.is_empty() {
            let page = answer.map(|a| (a.hits.as_slice(), Some(Feed::first(a.next.clone(), a.capped))));
            self.first_page(account, text, page, now);
        } else {
            self.further_page(account, sent, answer, now);
        }
    }

    /// Takes the request out of those that are out; false when it was none of them or is for another text than the listed one.
    fn was_out(&mut self, account: &str, text: &str) -> bool {
        let before = self.out.len();
        self.out.retain(|(id, asked)| id != account || asked != text);
        before != self.out.len() && text == self.text
    }

    fn url_of(&self, account: &str) -> Option<String> {
        self.accounts.iter().find(|a| a.id == account).map(|a| a.record.url.clone())
    }

    fn first_page(&mut self, account: &str, text: &str, page: Option<(&[LinkHit], Option<Feed>)>, now: Instant) {
        let Some(url) = self.url_of(account) else { return };
        match page {
            Some((hits, feed)) => {
                self.kept.retain(|k| k.account != account || k.text != text);
                let most = if feed.is_some() { MAX_LINK_HITS } else { MAX_ROWS };
                let mut urls = HashSet::new();
                let (rows, pictured) = rows_of(hits, account, &url, (most, &mut urls, &mut Vec::new()));
                self.changed = Some(now);
                let first = (feed.clone(), pictured.len());
                self.kept.push_back(Kept { account: account.to_string(), text: text.to_string(), at: now, rows, pictured, more: Vec::new(), urls, more_urls: Vec::new(), feed, first });
                while self.kept.len() > KEPT_TEXTS * self.accounts.len() {
                    self.kept.pop_front();
                }
            }
            None => self.failed.push(account.to_string()),
        }
        self.revision += 1;
    }

    /// A further page goes below what is listed; one for a cursor that is not the next any more, or for a list that is gone, is dropped.
    fn further_page(&mut self, account: &str, sent: &str, answer: Option<&LinkSearchAnswer>, now: Instant) {
        let Some(url) = self.url_of(account).filter(|_| self.open) else { return };
        let text = self.text.clone();
        let Some(kept) = self.kept.iter_mut().find(|k| k.account == account && k.text == text) else { return };
        let Some(feed) = kept.feed.as_mut().filter(|f| f.next() == Some(sent)) else { return };
        match answer {
            Some(answer) => {
                let (rows, pictured) = rows_of(&answer.hits, account, &url, (MAX_LINK_HITS, &mut kept.urls, &mut kept.more_urls));
                feed.answered(sent, answer.next.clone(), answer.capped, rows.len());
                if !rows.is_empty() {
                    self.changed = Some(now);
                }
                for row in rows {
                    self.arrived += 1;
                    kept.more.push((self.arrived, row));
                }
                kept.pictured.extend(pictured);
            }
            None => feed.fail(),
        }
        self.revision += 1;
    }

    /// The rows for the text: first the first pages, the best of every account in turn, then the further pages as they came. A list of one-page add-ons is cut
    /// at [`MAX_ROWS`]; a paged one is not. With more than one account each row says which.
    pub fn rows(&self) -> Vec<Row> {
        let lists: Vec<(&Account, &Kept)> = self.accounts.iter().filter_map(|a| Some((a, self.kept_for(&a.id)?))).collect();
        let shown = |account: &Account, row: &Row| {
            let mut row = row.clone();
            if self.accounts.len() > 1 {
                row.detail = joined(&row.detail, &plain_name(&account.name));
            }
            row
        };
        let mut out = Vec::new();
        for turn in 0..MAX_LINK_HITS {
            out.extend(lists.iter().filter_map(|(a, kept)| Some(shown(a, kept.rows.get(turn)?))));
        }
        if lists.iter().all(|(_, kept)| kept.feed.is_none()) {
            out.truncate(MAX_ROWS);
            return out;
        }
        let mut more: Vec<(u64, &Account, &Row)> = lists.iter().flat_map(|(a, kept)| kept.more.iter().map(move |(n, row)| (*n, *a, row))).collect();
        more.sort_unstable_by_key(|(n, ..)| *n);
        out.extend(more.into_iter().map(|(_, a, row)| shown(a, row)));
        out
    }

    fn has_rows(&self) -> bool {
        self.accounts.iter().filter_map(|a| self.kept_for(&a.id)).any(|k| !k.rows.is_empty() || !k.more.is_empty())
    }

    /// Whether an account of the text has a further page.
    fn goes_on(&self) -> bool {
        self.accounts.iter().filter_map(|a| self.kept_for(&a.id)).any(|k| k.feed.as_ref().is_some_and(|f| f.next().is_some()))
    }

    pub fn state(&self) -> State {
        if !self.long_enough() {
            State::Short
        } else if !self.failed.is_empty() {
            State::Failed
        } else if self.accounts.iter().any(|a| self.unanswered(&a.id)) {
            State::Searching
        } else if !self.has_rows() && !self.goes_on() {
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
/// downloaded (EXT-447). The second list names, of those with a small picture, the link of the row and the address to ask for it. At most `most` hits are
/// taken, and none whose address is in `seen`, which the taken ones go into.
fn rows_of(hits: &[LinkHit], account: &str, url: &str, (most, seen, added): (usize, &mut HashSet<String>, &mut Vec<String>)) -> (Vec<Row>, Vec<(String, String)>) {
    let own = hits.iter().filter(|h| crate::link_card::on_server(&h.url, url));
    let mut pictured = Vec::new();
    let rows = own
        .take(most)
        .filter(|h| {
            seen.insert(h.url.clone()) && {
                added.push(h.url.clone());
                true
            }
        })
        .map(|h| {
            let title = plain_name(&h.title);
            let link = link_prefix::markdown_link(&link_prefix::inert_words(&title), &h.url);
            if h.picture {
                pictured.push((link.clone(), h.url.clone()));
            }
            let download = h.file.then(|| Download { account: account.to_string(), url: h.url.clone(), title: title.clone() });
            Row { label: title, detail: joined(&plain_name(&h.kind), &plain_name(&h.detail)), link, download }
        })
        .collect();
    (rows, pictured)
}

/// The source of an add-on in the registry: what the open list is asked for goes into its [`Search`], and `wake` asks for a frame so that the caller
/// looks at what is due.
pub struct Server {
    name: String,
    search: Mutex<Search>,
    /// what a download starts with (the add-on's settings, EXT-449)
    start: Mutex<Choice>,
    wake: Box<dyn Fn() + Send + Sync>,
    /// The add-on's id and the store of the small pictures of its rows.
    pictures: Option<(String, Pictures)>,
}

impl Server {
    pub fn new(name: &str, accounts: Vec<Account>, wake: Box<dyn Fn() + Send + Sync>) -> Server {
        Server { name: plain_name(name), search: Mutex::new(Search::new(accounts)), start: Mutex::default(), wake, pictures: None }
    }

    /// The rows of this source of the add-on `addon` have small pictures out of `pictures`.
    pub fn with_pictures(mut self, addon: &str, pictures: Pictures) -> Server {
        self.pictures = Some((addon.to_string(), pictures));
        self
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

    fn rest(&self) -> Rest {
        self.search().rest()
    }

    fn more(&self) {
        self.search().wish_more();
        (self.wake)();
    }

    fn asks_server(&self) -> bool {
        true
    }

    fn pictured(&self) -> bool {
        self.pictures.is_some() && self.search().has_pictures()
    }

    fn closed(&self) {
        self.search().closed();
    }

    fn picture(&self, ctx: &egui::Context, row: &Row) -> Shown {
        let Some((addon, pictures)) = &self.pictures else { return Shown::Nothing };
        let found = self.search().picture_of(&row.link);
        let Some((account, url)) = found else { return Shown::Nothing };
        pictures.want(ctx, &Key { addon: addon.clone(), account, url }, At::Row, crate::time::now())
    }
}

#[cfg(test)]
#[path = "link_search_tests.rs"]
mod tests;
