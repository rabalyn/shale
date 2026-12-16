//! The reads of the protocol as one value (FRG-100): what the engine caches, fetches, refreshes and prefetches is a [`Req`]. Each knows its own cache key, the key the host
//! knows it by (EXT-304, for `forge/changed` and `forge/view`) and how long its answer stays fresh (FRG-101).

use crate::cache::Payload;
use shale_source_protocol::{forge_key, ForgeCiState, ForgeCommentsParams, ForgeItemKind, ForgeItemParams, ForgeListParams, ForgeReposParams, ForgeRunParams, ForgeRunsParams, ForgeSearchParams, ForgeStatusesParams};

/// How long a list, a run list, a status or a search stays fresh (FRG-101).
pub const LIST_TTL_MS: u64 = 60_000;
/// How long a detail, the comments and the repositories stay fresh (FRG-101).
pub const DETAIL_TTL_MS: u64 = 300_000;
/// How long a run that ended, or a commit whose CI ended, stays fresh (#1337, FRG-232): it cannot change any more.
pub const ENDED_TTL_MS: u64 = 3_600_000;
/// How long a run, a list of runs or the checks of a commit stay fresh while something of it is pending or running (#1337, FRG-232): shorter than the host's poll of 10 s.
pub const LIVE_TTL_MS: u64 = 8_000;

/// The part of every key of a repository's counts: the repository list's key, then this, then the repository (#1417).
const COUNTS_MARK: &str = "//repos/counts/";

/// The open issues and pull requests of one repository (#1417): asked of the forge for a followed repository only, after its list was served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountsParams {
    pub account: String,
    pub repo: String,
}

/// Whether `key` is the cache key of a repository's counts. These jobs are for the sidebar, not for a list on screen, so a `forge/view` does not drop them.
pub fn is_counts_key(key: &str) -> bool {
    key.contains(COUNTS_MARK)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Req {
    Repos(ForgeReposParams),
    List(ForgeListParams),
    /// The item itself (its body, labels, reactions), without its comments.
    Detail(ForgeItemParams),
    Comments(ForgeCommentsParams),
    Runs(ForgeRunsParams),
    /// One run with its jobs (#1337).
    Run(ForgeRunParams),
    Statuses(ForgeStatusesParams),
    Search(ForgeSearchParams),
    Counts(CountsParams),
}

impl Req {
    pub fn account(&self) -> &str {
        match self {
            Req::Repos(p) => &p.account,
            Req::List(p) => &p.account,
            Req::Detail(p) => &p.account,
            Req::Comments(p) => &p.account,
            Req::Runs(p) => &p.account,
            Req::Run(p) => &p.account,
            Req::Statuses(p) => &p.account,
            Req::Search(p) => &p.account,
            Req::Counts(p) => &p.account,
        }
    }

    /// The cache key: the key of the host's world (`account/repo/kind/id`, EXT-304) with what tells the pages and filters apart after it, so that dropping the key
    /// of a list drops every page of it, and the account is always the first part (FRG-111).
    pub fn key(&self) -> String {
        match self {
            Req::Repos(p) => format!("{}//repos?p={}", p.account, p.page),
            Req::List(p) => format!("{}?f={:?}&p={}&n={}", forge_key(&p.account, &p.repo, p.kind, ""), p.filter, p.page, p.per_page),
            Req::Detail(p) => forge_key(&p.account, &p.repo, p.kind, &p.id),
            Req::Comments(p) => format!("{}/comments?p={}", forge_key(&p.account, &p.repo, p.kind, &p.id), p.page),
            Req::Runs(p) => format!("{}?branch={}&p={}", forge_key(&p.account, &p.repo, ForgeItemKind::Run, ""), p.branch.as_deref().unwrap_or(""), p.page),
            Req::Run(p) => format!("{}/jobs", forge_key(&p.account, &p.repo, ForgeItemKind::Run, &p.id)),
            Req::Statuses(p) => format!("{}/statuses", forge_key(&p.account, &p.repo, ForgeItemKind::Commit, &p.sha)),
            Req::Search(p) => format!("{}//search?q={}&k={:?}&p={}", p.account, crate::client::encode(&p.query), p.kind, p.page),
            Req::Counts(p) => format!("{}{COUNTS_MARK}{}", p.account, p.repo),
        }
    }

    /// The key the host knows the entry by: a list is its prefix key, an item and its comments the item's key (EXT-304).
    pub fn public_key(&self) -> String {
        match self {
            Req::Repos(p) => format!("{}//repos", p.account),
            Req::List(p) => forge_key(&p.account, &p.repo, p.kind, ""),
            Req::Detail(p) => forge_key(&p.account, &p.repo, p.kind, &p.id),
            Req::Comments(p) => forge_key(&p.account, &p.repo, p.kind, &p.id),
            Req::Runs(p) => forge_key(&p.account, &p.repo, ForgeItemKind::Run, ""),
            Req::Run(p) => forge_key(&p.account, &p.repo, ForgeItemKind::Run, &p.id),
            Req::Statuses(p) => forge_key(&p.account, &p.repo, ForgeItemKind::Commit, &p.sha),
            Req::Search(p) => format!("{}//search", p.account),
            Req::Counts(p) => format!("{}//repos", p.account),
        }
    }

    pub fn ttl_ms(&self) -> u64 {
        match self {
            Req::Repos(_) | Req::Detail(_) | Req::Comments(_) | Req::Counts(_) => DETAIL_TTL_MS,
            Req::List(_) | Req::Runs(_) | Req::Run(_) | Req::Statuses(_) | Req::Search(_) => LIST_TTL_MS,
        }
    }

    /// How long the answer `payload` stays fresh (#1337, FRG-232): the one place that says it. A run that ended is fresh for an hour, one that is pending or running for 8 s; a list
    /// of runs for 8 s while one of its runs is pending or running; the checks of a commit for an hour once their state ended, for 8 s while it runs, and for 60 s when there are
    /// none. Every other answer has the time of its request ([`Req::ttl_ms`]).
    pub fn ttl_for(&self, payload: &Payload) -> u64 {
        match payload {
            Payload::Run(a) if ended(a.run.status) => ENDED_TTL_MS,
            Payload::Run(a) if live(a.run.status) => LIVE_TTL_MS,
            Payload::Runs(a) if a.runs.iter().any(|r| live(r.status)) => LIVE_TTL_MS,
            Payload::Statuses(a) if ended(a.state) => ENDED_TTL_MS,
            Payload::Statuses(a) if live(a.state) => LIVE_TTL_MS,
            _ => self.ttl_ms(),
        }
    }
}

/// Whether a state is final: nothing about it changes any more.
fn ended(ci: ForgeCiState) -> bool {
    matches!(ci, ForgeCiState::Success | ForgeCiState::Failure | ForgeCiState::Cancelled | ForgeCiState::Skipped)
}

/// Whether a state is moving: pending or running.
fn live(ci: ForgeCiState) -> bool {
    matches!(ci, ForgeCiState::Pending | ForgeCiState::Running)
}

#[cfg(test)]
#[path = "req_tests.rs"]
mod tests;
