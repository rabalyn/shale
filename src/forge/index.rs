//! The typed, immutable snapshot of what the forge index holds (FRG-212, #1336): the items, pull requests, commits and repositories of the followed
//! repositories as plain [`Entry`]s, found by the matcher of `g:` and `[[g ` (a list) and by the address a note holds (a map).
//!
//! The index of the add-on is a file on disk and its items come from a forge: nothing in it is trusted. [`Snapshot::build`] runs on a worker once per changed
//! index (the glue in `extension::forge_index` decodes the protocol's items into [`Raw`] and the window's accounts say which servers are the person's own), and the
//! UI thread only ever clones the [`Arc`] of [`current`]: it never decodes, never locks for longer than that clone and never walks all entries in a frame
//! (FRG-212). What a snapshot does with each item:
//!
//! * the one-line fields lose control and direction-changing characters ([`text::line`]);
//! * an item whose address is not `http(s)` on the origin of its account's own address, or that names another repository or number than the item itself, is kept
//!   for the search and has **no address**: no completion writes it into a note and no chip is made of it (a forge could otherwise make Shale write links to
//!   somewhere else, FRG-205);
//! * what belongs to an account that is not among the accounts of the window is not in the snapshot (an account that is removed takes its items with it).
//!
//! Addresses are compared normalised (FRG-206): the host in lower case, the default port off, no `?` and `#` part, no trailing `/`, the `/-/issues/` of GitLab
//! as `/issues/`, and an address of an issue that is a pull request (`/issues/7` on GitHub, Gitea and Forgejo, which share the number) finds the pull request.

use super::text;
use super::{AccountEntry, Ci, Item, ItemKind, ItemState, Kind};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The server an account's address names: whether it is `https`, and the host ([`origin_of`]).
type Origin = (bool, String);

/// The most entries a snapshot holds, whatever the index file says.
pub const MAX_ENTRIES: usize = 100_000;
/// The longest address that is taken, in bytes (as the one of `source_link::address`).
pub const MAX_ADDRESS: usize = 2000;
/// The most items the window remembers as recently viewed.
const MAX_VIEWED: usize = 64;

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Thing {
    Issue,
    Pull,
    Commit,
    Repo,
}

impl Thing {
    /// The thing of a kind of list; none for a CI run (the index holds none).
    pub fn of_kind(kind: ItemKind) -> Option<Thing> {
        match kind {
            ItemKind::Issue => Some(Thing::Issue),
            ItemKind::Pull => Some(Thing::Pull),
            ItemKind::Commit => Some(Thing::Commit),
            ItemKind::Run => None,
        }
    }

    /// The kind of list that shows it (a repository opens the issues).
    pub fn kind(self) -> ItemKind {
        match self {
            Thing::Issue | Thing::Repo => ItemKind::Issue,
            Thing::Pull => ItemKind::Pull,
            Thing::Commit => ItemKind::Commit,
        }
    }
}

/// One item of the index as the glue decoded it, before it is checked: the repository it is in and the window's own type of it. For a repository the title is
/// its full name, the id is empty and the address is its page.
#[derive(Clone, Debug, PartialEq)]
pub struct Raw {
    pub account: String,
    pub repo: String,
    pub thing: Thing,
    pub item: Item,
}

/// One checked item of the snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub account: String,
    /// `owner/name`
    pub repo: String,
    pub thing: Thing,
    /// the number, the full sha, or empty for a repository
    pub id: String,
    pub title: String,
    pub state: ItemState,
    pub labels: Vec<String>,
    pub author: String,
    /// seconds since 1970; 0: not known
    pub updated: i64,
    pub ci: Ci,
    /// the address of the item on its forge: `http(s)` on the origin of the account, naming this item; none otherwise (FRG-212)
    pub address: Option<String>,
    /// the account is a GitLab: a pull request is `!7` and has a number space of its own
    pub gitlab: bool,
    /// the repository is one of the account's followed ones
    pub own: bool,
    pub(crate) title_key: String,
    pub(crate) labels_key: String,
    pub(crate) author_key: String,
    pub(crate) repo_key: String,
}

impl Entry {
    /// The number of an issue or a pull request.
    pub fn number(&self) -> Option<u64> {
        matches!(self.thing, Thing::Issue | Thing::Pull).then(|| self.id.parse().ok()).flatten()
    }

    /// The name of the repository without its owner.
    pub fn short_repo(&self) -> &str {
        self.repo.rsplit('/').next().unwrap_or(&self.repo)
    }

    /// `shale#1062`, `shale!7` (a pull request of a GitLab), `shale@abc1234` (a commit) or `shale` (a repository), with the repository as `repo` says.
    fn tag_of(&self, repo: &str) -> String {
        match self.thing {
            Thing::Issue => format!("{repo}#{}", self.id),
            Thing::Pull if self.gitlab => format!("{repo}!{}", self.id),
            Thing::Pull => format!("{repo}#{}", self.id),
            Thing::Commit => format!("{repo}@{}", self.id.chars().take(7).collect::<String>()),
            Thing::Repo => repo.to_string(),
        }
    }

    /// The short name of the entry, `shale#1062`: what a link's label starts with.
    pub fn tag(&self) -> String {
        self.tag_of(self.short_repo())
    }

    /// The full name of the entry, `owner/shale#1062`: what the list shows.
    pub fn long_tag(&self) -> String {
        self.tag_of(&self.repo)
    }

    /// Whether an issue or a pull request is open (a draft counts); what ranks before the closed ones.
    pub fn is_open(&self) -> bool {
        matches!(self.state, ItemState::Open | ItemState::Draft)
    }
}

/// The server an account's address names: whether it is `https`, and the host in lower case with the default port left off.
fn origin_of(url: &str) -> Option<Origin> {
    let (https, rest) = split_scheme(url.trim())?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    host_of(https, &rest[..end]).map(|h| (https, h))
}

/// After the scheme of an `http` or `https` address (any case): whether it is `https`, and the rest.
fn split_scheme(url: &str) -> Option<(bool, &str)> {
    for (scheme, https) in [("https://", true), ("http://", false)] {
        if url.len() >= scheme.len() && url.is_char_boundary(scheme.len()) && url[..scheme.len()].eq_ignore_ascii_case(scheme) {
            return Some((https, &url[scheme.len()..]));
        }
    }
    None
}

/// The host of an authority: lower case, no default port, none when it holds a user name, a blank or nothing.
fn host_of(https: bool, authority: &str) -> Option<String> {
    if authority.is_empty() || authority.contains('@') || authority.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let host = authority.to_lowercase();
    let default = if https { ":443" } else { ":80" };
    Some(host.strip_suffix(default).map(str::to_string).unwrap_or(host))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Issue,
    Pull,
    Commit,
    Repo,
}

impl What {
    fn word(self) -> &'static str {
        match self {
            What::Issue => "issue",
            What::Pull => "pull",
            What::Commit => "commit",
            What::Repo => "repo",
        }
    }

    /// The other of an issue and a pull request: where an address of one may name the other.
    fn other(self) -> Option<What> {
        match self {
            What::Issue => Some(What::Pull),
            What::Pull => Some(What::Issue),
            What::Commit | What::Repo => None,
        }
    }
}

/// What an address names.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Addr {
    https: bool,
    host: String,
    /// lower case, `owner/name`
    repo: String,
    what: What,
    /// the number without leading zeros, the sha in lower case, or empty
    id: String,
}

impl Addr {
    fn key_for(&self, what: What) -> String {
        format!("{}/{}/{}/{}", self.host, self.repo, what.word(), self.id)
    }
}

/// What the address `url` names, normalised (FRG-206); none for anything that is not an `http(s)` address of an issue, a pull request, a commit or a repository.
fn parse_address(url: &str) -> Option<Addr> {
    let url = url.trim();
    if url.is_empty() || url.len() > MAX_ADDRESS {
        return None;
    }
    let (https, rest) = split_scheme(url)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = host_of(https, &rest[..end])?;
    let path = rest[end..].split(['?', '#']).next().unwrap_or("");
    let segs: Vec<String> = path.split('/').filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
    let anchor = segs.iter().enumerate().position(|(i, s)| i >= 2 && i + 1 < segs.len() && matches!(s.as_str(), "issues" | "issue" | "pull" | "pulls" | "merge_requests" | "commit" | "commits"));
    let Some(i) = anchor else {
        return (segs.len() >= 2).then(|| Addr { https, host, repo: segs.join("/"), what: What::Repo, id: String::new() });
    };
    // an address of the item itself, nothing after its number or sha (`/pull/7/files` is another page)
    if segs.len() != i + 2 {
        return None;
    }
    let mut repo: Vec<&str> = segs[..i].iter().map(String::as_str).collect();
    // (the `/-/` of GitLab's addresses)
    if repo.last() == Some(&"-") {
        repo.pop();
    }
    if repo.len() < 2 {
        return None;
    }
    let id = &segs[i + 1];
    let (what, id) = match segs[i].as_str() {
        "issues" | "issue" => (What::Issue, number_of(id)?),
        "pull" | "pulls" | "merge_requests" => (What::Pull, number_of(id)?),
        _ => (What::Commit, sha_of(id)?),
    };
    Some(Addr { https, host, repo: repo.join("/"), what, id })
}

fn number_of(id: &str) -> Option<String> {
    (!id.is_empty() && id.len() <= 18 && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.parse::<u64>().ok()).flatten().filter(|n| *n > 0).map(|n| n.to_string())
}

fn sha_of(id: &str) -> Option<String> {
    (id.len() >= 7 && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_lowercase())
}

/// The address `raw` is written under: the forge's own address when it is on the origin of the account and names this very item.
fn address_of(raw: &Raw, origin: &Option<(bool, String)>) -> Option<(String, Addr)> {
    let url = raw.item.url.trim();
    let (https, host) = origin.as_ref()?;
    crate::opener::check_url(url).ok()?;
    let addr = parse_address(url)?;
    if addr.https != *https || addr.host != *host || addr.repo != raw.repo.to_lowercase() {
        return None;
    }
    let fits = match raw.thing {
        Thing::Issue | Thing::Pull => matches!(addr.what, What::Issue | What::Pull) && addr.id == raw.item.id.trim_start_matches('0'),
        Thing::Commit => addr.what == What::Commit && addr.id == raw.item.id.to_lowercase(),
        Thing::Repo => addr.what == What::Repo,
    };
    fits.then(|| (url.to_string(), addr))
}

/// The snapshot of one state of the index.
#[derive(Debug, Default)]
pub struct Snapshot {
    /// the number of this snapshot: it moves with every one that is built (FRG-212)
    pub number: u64,
    entries: Vec<Entry>,
    /// the normalised address of an entry, to its place in `entries`
    keys: BTreeMap<String, usize>,
    /// the hosts that have an address in the snapshot, in lower case: an address of another host is refused before anything else is done
    hosts: Vec<String>,
    /// the time and the CI state of the newest commit of a repository (in lower case), by account: the sidebar looks at it in every frame (FRG-233)
    heads: HashMap<String, HashMap<String, (i64, Ci)>>,
}

impl Snapshot {
    /// The snapshot of `raws` for the accounts of the window: an item of another account is left out, so is everything past [`MAX_ENTRIES`].
    pub fn build(raws: &[Raw], accounts: &[AccountEntry], number: u64) -> Snapshot {
        let by_id: HashMap<&str, (&AccountEntry, Option<Origin>)> = accounts.iter().map(|a| (a.id.as_str(), (a, origin_of(&a.url)))).collect();
        let mut snap = Snapshot { number, ..Snapshot::default() };
        for raw in raws.iter().take(MAX_ENTRIES.saturating_mul(2)) {
            if snap.entries.len() >= MAX_ENTRIES {
                break;
            }
            let Some((account, origin)) = by_id.get(raw.account.as_str()) else { continue };
            let found = address_of(raw, origin);
            let at = snap.entries.len();
            if let Some((_, addr)) = &found {
                snap.keys.entry(addr.key_for(addr.what)).or_insert(at);
                if !snap.hosts.contains(&addr.host) {
                    snap.hosts.push(addr.host.clone());
                }
            }
            if raw.thing == Thing::Commit {
                let (when, ci) = (raw.item.updated, raw.item.ci);
                let kept = snap.heads.entry(raw.account.clone()).or_default().entry(raw.repo.to_ascii_lowercase()).or_insert((when, ci));
                // (of commits of the same second the one with a state is the newest: the sync asks for the state of that one only)
                if (when, ci != Ci::None) > (kept.0, kept.1 != Ci::None) {
                    *kept = (when, ci);
                }
            }
            snap.entries.push(entry_of(raw, account, found.map(|(url, _)| url)));
        }
        snap.hosts.sort();
        snap
    }

    /// Every entry, in the order of the index.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The CI state of the newest commit of a repository of an account (FRG-233): the commit the sync saw last on its default branch. None when the index holds no commit of it
    /// or no state of that commit (the sync could not read it, or there is none): then the sidebar asks the runs.
    pub fn head_ci(&self, account: &str, repo: &str) -> Option<Ci> {
        self.heads.get(account)?.get(&repo.to_ascii_lowercase()).map(|(_, ci)| *ci).filter(|ci| *ci != Ci::None)
    }

    /// The entry an address of a note names (FRG-206): the normalised address is looked up in the map; an address of another host is refused before anything
    /// else is done. A commit may be named by its first seven or more characters when only one commit starts with them.
    pub fn find_address(&self, url: &str) -> Option<&Entry> {
        if self.hosts.is_empty() {
            return None;
        }
        let addr = parse_address(url)?;
        if !self.hosts.contains(&addr.host) {
            return None;
        }
        if let Some(i) = self.keys.get(&addr.key_for(addr.what)) {
            return self.entries.get(*i);
        }
        match addr.what {
            What::Commit => {
                let prefix = addr.key_for(What::Commit);
                let mut found = self.keys.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix));
                match (found.next(), found.next()) {
                    (Some((_, i)), None) => self.entries.get(*i),
                    _ => None,
                }
            }
            // an issue that is a pull request, and the other way round, where the two share their numbers (not on a GitLab)
            What::Issue | What::Pull => addr.what.other().and_then(|o| self.keys.get(&addr.key_for(o))).and_then(|i| self.entries.get(*i)).filter(|e| !e.gitlab),
            What::Repo => None,
        }
    }
}

fn entry_of(raw: &Raw, account: &AccountEntry, address: Option<String>) -> Entry {
    let item = &raw.item;
    let title = if raw.thing == Thing::Repo { text::line(&raw.repo) } else { text::line(&item.title) };
    let labels: Vec<String> = item.labels.iter().map(|l| text::line(&l.name)).filter(|l| !l.is_empty()).collect();
    let author = text::line(&item.author);
    let key = |s: &str| crate::vault::name_key(s);
    let own = account.repos.iter().any(|r| r.eq_ignore_ascii_case(&raw.repo));
    Entry {
        account: raw.account.clone(),
        repo: raw.repo.clone(),
        thing: raw.thing,
        id: item.id.clone(),
        state: item.state,
        updated: item.updated,
        ci: item.ci,
        address,
        gitlab: account.kind == Kind::Gitlab,
        own,
        title_key: key(&title),
        labels_key: key(&labels.join(" ")),
        author_key: key(&author),
        repo_key: key(&raw.repo),
        title,
        labels,
        author,
    }
}

// ---------------------------------------------------------------- what the window holds of it

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn current_cell() -> &'static Mutex<Option<Arc<Snapshot>>> {
    static CURRENT: OnceLock<Mutex<Option<Arc<Snapshot>>>> = OnceLock::new();
    CURRENT.get_or_init(Default::default)
}

/// The snapshot of the window now: a clone of the `Arc`, the one thing the UI thread takes from the lock (FRG-212). None while the add-on is off, has no
/// account or the index is not decoded yet.
pub fn current() -> Option<Arc<Snapshot>> {
    lock(current_cell()).clone()
}

/// Makes `snapshot` the one of the window (none: the add-on is off or has no account).
pub fn install(snapshot: Option<Arc<Snapshot>>) {
    *lock(current_cell()) = snapshot;
    // the chips of the editor's lines are another thing now (FRG-217)
    crate::link_chip::changed();
}

/// The next number for a snapshot: they only go up.
pub fn next_number() -> u64 {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    NUMBER.fetch_add(1, Ordering::Relaxed) + 1
}

/// Which item a window showed: its account, repository, thing and id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Viewed {
    pub account: String,
    pub repo: String,
    pub thing: Thing,
    pub id: String,
}

fn viewed_cell() -> &'static Mutex<VecDeque<Viewed>> {
    static VIEWED: OnceLock<Mutex<VecDeque<Viewed>>> = OnceLock::new();
    VIEWED.get_or_init(Default::default)
}

/// How many times an item was viewed: what the list of `[[g ` is made again for.
static VIEWS: AtomicU64 = AtomicU64::new(0);

/// The number of views so far.
pub fn views() -> u64 {
    VIEWS.load(Ordering::Relaxed)
}

/// The window opened this item (its detail): `[[g ` lists it before the others (FRG-204).
pub fn viewed(r: &super::ForgeRef, id: &str) {
    let Some(thing) = Thing::of_kind(r.kind) else { return };
    let v = Viewed { account: r.account.clone(), repo: r.repo.clone(), thing, id: id.to_string() };
    let mut list = lock(viewed_cell());
    // (the window asks for the detail it shows in every frame: the same item again is no new view)
    if list.front() == Some(&v) {
        return;
    }
    VIEWS.fetch_add(1, Ordering::Relaxed);
    list.retain(|x| *x != v);
    list.push_front(v);
    list.truncate(MAX_VIEWED);
}

/// The items the window opened, the last first.
pub fn recently_viewed() -> Vec<Viewed> {
    lock(viewed_cell()).iter().cloned().collect()
}

impl Entry {
    /// Whether this entry is the viewed one.
    pub fn is_viewed(&self, v: &Viewed) -> bool {
        v.account == self.account && v.repo == self.repo && v.thing == self.thing && v.id == self.id
    }
}

/// The list the window opens for an entry and the id selected in it: what a pick of `g:` and a chip open.
pub fn target_of(e: &Entry) -> (super::ForgeRef, String) {
    (super::ForgeRef::new(&e.account, &e.repo, e.thing.kind()), e.id.clone())
}
