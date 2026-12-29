//! What the window knows of CI, and when it asks again (FRG-230, FRG-232, FRG-235, FRG-236, #1337). Pure logic, no drawing and no clock of its own: the callers pass the time
//! (`crate::scheduler::now`, which a test moves), so everything here is tested by counting what is asked.
//!
//! - [`CiBook`]: what is known per commit of a repository of an account (its state, its checks), the states the newest page of runs gives by sha, what is on its way and what
//!   failed, and the rules that keep the number of requests small: the rows of a list that are drawn and have no state are asked **one at a time**, at most
//!   [`ASK_CAP`] for each list and refresh, and a repository that answers [`EMPTY_LIMIT`] times in a row with no check (and has no run) is not asked for the rest of that list.
//! - [`Polls`]: the 10 s clock of a running thing: the same request again [`POLL_EVERY`] after its last answer, one in flight, never after [`MAX_FAILS`] failures in a row.

use super::{Check, Ci, ForgeCommand, ForgeRef, Item, ItemKind};
use crate::link_pages::Rest;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long after its last answer a running state is asked for again.
pub const POLL_EVERY: Duration = Duration::from_secs(10);
/// How many failures in a row stop the polling of a request (the person's Try again starts it again).
pub const MAX_FAILS: u32 = 3;
/// The most rows of one list that are asked for their checks after the list arrived or was refreshed.
pub const ASK_CAP: usize = 30;
/// How many answers in a row without any check, in a repository that has no run either, stop the asking for the rest of the list.
pub const EMPTY_LIMIT: u32 = 3;
/// The most commits whose checks the window keeps.
const MAX_KNOWN: usize = 2000;
/// The most checks it keeps for one commit.
pub const MAX_CHECKS: usize = 256;

/// The most jobs or checks shown of one run or commit over all its pages: what is held stays bounded.
pub const MAX_ALL_CHECKS: usize = 2000;

/// The jobs of a run or the checks of a commit as they came, one page at a time (FRG-237). A page asked again replaces itself only, so that the rows of the
/// other pages stay where they are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paged {
    pages: Vec<Vec<Check>>,
    next: Option<u32>,
    asked: Option<u32>,
    failed: bool,
}

impl Paged {
    /// Page `page` (from 1) came. A page that was here already is replaced, and then the one after it that was here is to be asked again (the number is
    /// returned): what the person has scrolled to stays up to date, and nothing further is fetched.
    pub fn set(&mut self, page: u32, checks: Vec<Check>, next: Option<u32>) -> Option<u32> {
        let at = (page.max(1) - 1) as usize;
        if at > self.pages.len() {
            return None;
        }
        if self.asked == Some(page) {
            self.asked = None;
        }
        self.failed = false;
        let next = next.filter(|n| *n > page);
        if at == self.pages.len() {
            // a page with nothing new ends the list: asking on would bring the same
            let seen = self.rows(false);
            let new = checks.iter().any(|c| !seen.iter().any(|s| s.name == c.name && s.url == c.url));
            self.next = next.filter(|_| new || at == 0);
            self.pages.push(checks);
            return None;
        }
        self.pages[at] = checks;
        if next.is_none() || at + 1 == self.pages.len() {
            self.pages.truncate(at + 1);
            self.next = next;
            return None;
        }
        Some(page + 1)
    }

    /// All rows, in the order of the pages. A row that two pages hold (the forge moved its list) is shown once, at its first place, as the later page says
    /// it: by name for the jobs of a run (a later attempt), by name and address for checks.
    pub fn rows(&self, by_name: bool) -> Vec<Check> {
        let mut out: Vec<Check> = Vec::new();
        for c in self.pages.iter().flatten() {
            match out.iter().position(|o| o.name == c.name && (by_name || o.url == c.url)) {
                Some(at) => out[at] = c.clone(),
                None if out.len() < MAX_ALL_CHECKS => out.push(c.clone()),
                None => break,
            }
        }
        out
    }

    /// The page to ask for now that the person reached the end; none while one is on its way, or when there is none.
    pub fn ask(&mut self) -> Option<u32> {
        if self.asked.is_some() || !self.rest().can_ask() {
            return None;
        }
        self.failed = false;
        self.asked = self.next;
        self.asked
    }

    /// The page asked for did not come.
    pub fn fail(&mut self) {
        (self.asked, self.failed) = (None, true);
    }

    /// Whether more than the first page is here.
    pub fn several(&self) -> bool {
        self.pages.len() > 1
    }

    /// What the line after the rows says: nothing for a list that was one page.
    pub fn rest(&self) -> Rest {
        if self.failed {
            Rest::Failed
        } else if self.asked.is_some() {
            Rest::Loading
        } else if self.next.is_some() && self.pages.iter().map(Vec::len).sum::<usize>() >= MAX_ALL_CHECKS {
            Rest::Full
        } else if self.next.is_some() {
            Rest::More
        } else {
            Rest::Unknown
        }
    }
}

/// A commit of a repository of an account: what CI is asked for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShaKey {
    pub account: String,
    pub repo: String,
    pub sha: String,
}

impl ShaKey {
    pub fn new(account: &str, repo: &str, sha: &str) -> ShaKey {
        ShaKey { account: account.into(), repo: repo.into(), sha: sha.into() }
    }

    /// The request that asks for the checks of this commit.
    pub fn command(&self) -> ForgeCommand {
        ForgeCommand::Checks { account: self.account.clone(), repo: self.repo.clone(), sha: self.sha.clone() }
    }

    /// The key the source knows the commit by (EXT-304).
    pub fn item_key(&self) -> String {
        ForgeRef::new(&self.account, &self.repo, ItemKind::Commit).item_key(&self.sha)
    }
}

/// Whether a state is still going on: pending or running.
pub fn is_live(ci: Ci) -> bool {
    matches!(ci, Ci::Pending | Ci::Running)
}

/// How strong a state is when several are put together: failed beats running beats pending beats passed (the rule of the helper's `combined`, FRG-230).
fn rank(ci: Ci) -> u8 {
    match ci {
        Ci::Failed => 7,
        Ci::Running => 6,
        Ci::Pending => 5,
        Ci::Unknown => 4,
        Ci::Cancelled => 3,
        Ci::Passed => 2,
        Ci::Skipped => 1,
        Ci::None => 0,
    }
}

/// The state of several runs or checks of one commit: the strongest of them; all skipped, or none, is no result.
pub fn combine(states: impl IntoIterator<Item = Ci>) -> Ci {
    let strongest = states.into_iter().max_by_key(|s| rank(*s)).unwrap_or(Ci::None);
    if strongest == Ci::Skipped {
        Ci::None
    } else {
        strongest
    }
}

/// The commit whose CI says how a row of a list is doing: a pull request's head, a commit's own id; none for the rest (and for a pull request the forge gave no head for).
pub fn row_sha(kind: ItemKind, item: &Item) -> Option<&str> {
    match kind {
        ItemKind::Pull => Some(item.sha.as_str()).filter(|s| !s.is_empty()),
        ItemKind::Commit => Some(item.id.as_str()).filter(|s| !s.is_empty()),
        ItemKind::Issue | ItemKind::Run => None,
    }
}

/// How long a run took, in a few characters that need no translation: `45s`, `1m 35s`, `2h 05m`.
pub fn duration_words(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m {:02}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, secs % 3600 / 60),
    }
}

/// What is known of the checks of one commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub state: Ci,
    pub checks: Vec<Check>,
    pub paged: Paged,
    /// The state as the first page says it; with more pages the state is that and theirs.
    first: Ci,
    /// The answer is of the last time the list was refreshed or the source said nothing changed; false: it is shown but asked for again.
    pub fresh: bool,
    /// The source said it holds a newer answer: asking for it costs the forge no request, so it is not counted against [`ASK_CAP`].
    pub told: bool,
}

/// One drawn row of a list of pull requests or commits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: ShaKey,
    pub kind: ItemKind,
    /// The list's own answer already says its state (a forge that gives it with the row).
    pub listed: bool,
}

/// Which list a request was made for: the repository and the kind.
pub type ListId = (String, String, ItemKind);

/// What the checks area of a detail shows (FRG-236).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetailRow {
    /// The checks are on their way.
    Loading,
    /// The request failed: the state is not known (and never "passed").
    NotKnown,
    Checks {
        state: Ci,
        checks: Vec<Check>,
    },
}

type RepoId = (String, String);

/// What the window knows of CI by commit.
#[derive(Debug, Default)]
pub struct CiBook {
    known: HashMap<ShaKey, Known>,
    /// The states the newest page of runs of a repository gives, by sha.
    runs: HashMap<RepoId, HashMap<String, Ci>>,
    /// The repositories whose page of runs arrived or failed.
    runs_settled: HashSet<RepoId>,
    in_flight: HashMap<ShaKey, Option<ListId>>,
    failed: HashMap<ShaKey, u32>,
    budget: HashMap<ListId, usize>,
    empty: HashMap<ListId, u32>,
    gave_up: HashSet<ListId>,
}

impl CiBook {
    /// The newest page of runs of a repository arrived: the state of each commit it names, with several runs of one commit put together.
    pub fn set_runs(&mut self, account: &str, repo: &str, items: &[Item]) {
        let mut by_sha: HashMap<String, Vec<Ci>> = HashMap::new();
        for i in items.iter().filter(|i| !i.sha.is_empty()) {
            by_sha.entry(i.sha.clone()).or_default().push(i.ci);
        }
        let states = by_sha.into_iter().map(|(sha, v)| (sha, combine(v))).collect();
        let id = (account.to_string(), repo.to_string());
        self.runs.insert(id.clone(), states);
        self.runs_settled.insert(id);
    }

    /// The runs of a repository could not be read: the rows are asked for their checks all the same.
    pub fn runs_failed(&mut self, account: &str, repo: &str) {
        self.runs_settled.insert((account.to_string(), repo.to_string()));
    }

    pub fn runs_settled(&self, account: &str, repo: &str) -> bool {
        self.runs_settled.contains(&(account.to_string(), repo.to_string()))
    }

    fn repo_has_no_run(&self, account: &str, repo: &str) -> bool {
        self.runs.get(&(account.to_string(), repo.to_string())).is_some_and(HashMap::is_empty)
    }

    fn run_state(&self, k: &ShaKey) -> Option<Ci> {
        self.runs.get(&(k.account.clone(), k.repo.clone())).and_then(|m| m.get(&k.sha)).copied()
    }

    /// The state known for a commit: its checks' (the more exact), else the runs'. None: not known.
    pub fn state(&self, k: &ShaKey) -> Option<Ci> {
        self.known.get(k).map(|k| k.state).or_else(|| self.run_state(k))
    }

    /// Whether the state of a commit comes from the page of runs (so the page is what asks again for it) and not from its own checks.
    pub fn is_from_runs(&self, k: &ShaKey) -> bool {
        !self.known.contains_key(k) && self.run_state(k).is_some()
    }

    pub fn known(&self, k: &ShaKey) -> Option<&Known> {
        self.known.get(k)
    }

    pub fn in_flight(&self, k: &ShaKey) -> bool {
        self.in_flight.contains_key(k)
    }

    pub fn failures(&self, k: &ShaKey) -> u32 {
        self.failed.get(k).copied().unwrap_or(0)
    }

    /// Whether the detail of a commit should ask for its checks now: it has none (or they are old), nothing is on its way and the last try did not fail.
    pub fn wants(&self, k: &ShaKey) -> bool {
        !self.known.get(k).is_some_and(|k| k.fresh) && !self.in_flight(k) && self.failures(k) == 0
    }

    /// A request for the checks of `k` leaves (the detail's, or a poll's); `list` is the list it is made for.
    pub fn started(&mut self, k: ShaKey, list: Option<ListId>) {
        self.in_flight.insert(k, list);
    }

    /// The checks arrived.
    #[cfg(test)]
    pub fn arrived(&mut self, k: &ShaKey, state: Ci, checks: Vec<Check>) {
        let _ = self.arrived_paged(k, state, checks, None);
    }

    /// The first page of the checks arrived. Returns the number of the page to ask again, when more pages were here (FRG-237).
    pub fn arrived_paged(&mut self, k: &ShaKey, state: Ci, mut checks: Vec<Check>, next: Option<u32>) -> Option<u32> {
        let list = self.in_flight.remove(k).flatten();
        self.failed.remove(k);
        checks.truncate(MAX_CHECKS);
        let nothing = checks.is_empty() && state == Ci::None;
        if self.known.len() >= MAX_KNOWN && !self.known.contains_key(k) {
            self.known.clear();
        }
        let mut paged = self.known.remove(k).map(|k| k.paged).unwrap_or_default();
        let again = paged.set(1, checks, next);
        let known = Known { state, checks: Vec::new(), paged, first: state, fresh: true, told: false };
        self.known.insert(k.clone(), known);
        self.rebuild(k);
        if let Some(list) = list {
            if nothing && self.repo_has_no_run(&k.account, &k.repo) {
                let n = self.empty.entry(list.clone()).or_default();
                *n += 1;
                if *n >= EMPTY_LIMIT {
                    self.gave_up.insert(list);
                }
            } else {
                self.empty.remove(&list);
            }
        }
        again
    }

    /// Rows and state of a commit from its pages.
    fn rebuild(&mut self, k: &ShaKey) {
        if let Some(known) = self.known.get_mut(k) {
            known.checks = known.paged.rows(false);
            if known.paged.several() {
                known.state = combine(std::iter::once(known.first).chain(known.checks.iter().map(|c| c.ci)));
            }
        }
    }

    /// A further page of the checks arrived; returns the one to ask again after it.
    pub fn page_arrived(&mut self, k: &ShaKey, page: u32, mut checks: Vec<Check>, next: Option<u32>) -> Option<u32> {
        checks.truncate(MAX_CHECKS);
        let again = self.known.get_mut(k).and_then(|known| known.paged.set(page, checks, next));
        self.rebuild(k);
        again
    }

    /// The next page of the checks of a commit to ask for, if there is one and none is on its way.
    pub fn ask_page(&mut self, k: &ShaKey) -> Option<u32> {
        self.known.get_mut(k)?.paged.ask()
    }

    pub fn page_failed(&mut self, k: &ShaKey) {
        if let Some(known) = self.known.get_mut(k) {
            known.paged.fail();
        }
    }

    /// The request failed: the commit is "not known" until the person tries again.
    pub fn failed(&mut self, k: &ShaKey) {
        self.in_flight.remove(k);
        *self.failed.entry(k.clone()).or_default() += 1;
    }

    /// Try again: the failure is forgotten.
    pub fn retry(&mut self, k: &ShaKey) {
        self.failed.remove(k);
    }

    /// Whether any request for checks is on its way: the rows are asked for one at a time.
    pub fn busy(&self) -> bool {
        !self.in_flight.is_empty()
    }

    /// The row to ask for now, out of the rows drawn (in the order they are drawn): none while a request is on its way, and none for a row whose state is known (the list's own,
    /// the page of runs, or its checks), whose request failed, whose list was given up, whose repository's runs have not arrived yet (they may say it), or whose list has
    /// used its [`ASK_CAP`]. A commit whose own checks were read once is asked for them again when they are old, also when the page of runs names it: the checks are what is
    /// shown, so the page alone would leave an old state on the row.
    pub fn pick(&mut self, rows: &[Row]) -> Option<ShaKey> {
        if self.busy() {
            return None;
        }
        for row in rows {
            let list: ListId = (row.key.account.clone(), row.key.repo.clone(), row.kind);
            let (known, told) = match self.known.get(&row.key) {
                Some(k) => (k.fresh, k.told),
                None => (self.run_state(&row.key).is_some(), false),
            };
            let skip = row.listed || known || self.failures(&row.key) > 0 || self.gave_up.contains(&list) || !self.runs_settled(&row.key.account, &row.key.repo);
            if skip || (!told && self.budget.get(&list).copied().unwrap_or(0) >= ASK_CAP) {
                continue;
            }
            if !told {
                *self.budget.entry(list.clone()).or_default() += 1;
            }
            self.in_flight.insert(row.key.clone(), Some(list));
            return Some(row.key.clone());
        }
        None
    }

    /// The person refreshed a list: what it asked for is counted again, what was given up is tried again, what failed is asked for again, and what is known is asked for
    /// again (it stays on screen until the answer comes).
    pub fn refresh(&mut self, account: &str, repo: &str, kind: ItemKind) {
        let list: ListId = (account.to_string(), repo.to_string(), kind);
        self.budget.remove(&list);
        self.empty.remove(&list);
        self.gave_up.remove(&list);
        self.failed.retain(|k, _| !(k.account == account && k.repo == repo));
        for (k, v) in self.known.iter_mut() {
            if k.account == account && k.repo == repo {
                v.fresh = false;
                v.told = false;
            }
        }
    }

    /// The source said these commits changed (`forge/changed`): `covered` tells which keys of it that is. What is known stays on screen and is asked for again by the view that
    /// draws it, also a state that ended (a run can be started again); the source answers from what it holds, so it costs no request of the forge (FRG-235).
    pub fn changed(&mut self, account: &str, covered: impl Fn(&str) -> bool) {
        for (k, v) in self.known.iter_mut() {
            if k.account == account && covered(&k.item_key()) {
                v.fresh = false;
                v.told = true;
            }
        }
    }

    /// An account was removed: nothing of it is kept.
    pub fn forget_account(&mut self, account: &str) {
        self.known.retain(|k, _| k.account != account);
        self.runs.retain(|k, _| k.0 != account);
        self.runs_settled.retain(|k| k.0 != account);
        self.in_flight.retain(|k, _| k.account != account);
        self.failed.retain(|k, _| k.account != account);
        self.budget.retain(|k, _| k.0 != account);
        self.empty.retain(|k, _| k.0 != account);
        self.gave_up.retain(|k| k.0 != account);
    }

    /// What the checks area of the detail of `k` shows: the checks (also old ones while new ones are asked for), else "loading" while a request is on its way or about to be
    /// made, else "not known" when it failed. Never "passed" for a state that is not known, and never "running" once the polling of it was given up ([`MAX_FAILS`]): then it is
    /// "not known" with Try again (FRG-232).
    pub fn detail_row(&self, k: &ShaKey) -> DetailRow {
        if let Some(known) = self.known.get(k) {
            if is_live(known.state) && self.failures(k) >= MAX_FAILS {
                return DetailRow::NotKnown;
            }
            return DetailRow::Checks { state: known.state, checks: known.checks.clone() };
        }
        if self.in_flight(k) || self.failures(k) == 0 {
            return DetailRow::Loading;
        }
        DetailRow::NotKnown
    }
}

/// When a request that is polled is sent again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// Now.
    Now,
    /// After this long.
    In(Duration),
    /// Not (it has not been answered, one is on its way, or it failed [`MAX_FAILS`] times in a row).
    Never,
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    answered: Instant,
    fails: u32,
    in_flight: bool,
}

/// The clocks of the requests that are polled, by the text of the request.
#[derive(Debug, Default)]
pub struct Polls {
    slots: HashMap<String, Slot>,
}

/// The most clocks kept.
const MAX_SLOTS: usize = 500;

impl Polls {
    /// The request was answered at `now`.
    pub fn answered(&mut self, id: &str, now: Instant) {
        if self.slots.len() >= MAX_SLOTS && !self.slots.contains_key(id) {
            self.slots.clear();
        }
        self.slots.insert(id.to_string(), Slot { answered: now, fails: 0, in_flight: false });
    }

    /// The request failed at `now`.
    pub fn failed(&mut self, id: &str, now: Instant) {
        if self.slots.len() >= MAX_SLOTS && !self.slots.contains_key(id) {
            self.slots.clear();
        }
        let fails = self.slots.get(id).map_or(0, |s| s.fails);
        self.slots.insert(id.to_string(), Slot { answered: now, fails: fails + 1, in_flight: false });
    }

    /// The request leaves again.
    pub fn sent(&mut self, id: &str) {
        if let Some(s) = self.slots.get_mut(id) {
            s.in_flight = true;
        }
    }

    /// Try again: the failures are forgotten.
    pub fn retry(&mut self, id: &str) {
        if let Some(s) = self.slots.get_mut(id) {
            s.fails = 0;
        }
    }

    /// When the request is due again.
    pub fn due(&self, id: &str, now: Instant) -> Due {
        let Some(s) = self.slots.get(id) else { return Due::Never };
        if s.fails >= MAX_FAILS || s.in_flight {
            return Due::Never;
        }
        let waited = now.saturating_duration_since(s.answered);
        if waited >= POLL_EVERY {
            Due::Now
        } else {
            Due::In(POLL_EVERY - waited)
        }
    }
}
