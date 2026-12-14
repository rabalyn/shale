//! The reads of the protocol as one value (FRG-100): what the engine caches, fetches, refreshes and prefetches is a [`Req`]. Each knows its own cache key, the key the host
//! knows it by (EXT-304, for `forge/changed` and `forge/view`) and how long its answer stays fresh (FRG-101).

use shale_source_protocol::{forge_key, ForgeCommentsParams, ForgeItemKind, ForgeItemParams, ForgeListParams, ForgeReposParams, ForgeRunsParams, ForgeSearchParams, ForgeStatusesParams};

/// How long a list, a run list, a status or a search stays fresh (FRG-101).
pub const LIST_TTL_MS: u64 = 60_000;
/// How long a detail, the comments and the repositories stay fresh (FRG-101).
pub const DETAIL_TTL_MS: u64 = 300_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Req {
    Repos(ForgeReposParams),
    List(ForgeListParams),
    /// The item itself (its body, labels, reactions), without its comments.
    Detail(ForgeItemParams),
    Comments(ForgeCommentsParams),
    Runs(ForgeRunsParams),
    Statuses(ForgeStatusesParams),
    Search(ForgeSearchParams),
}

impl Req {
    pub fn account(&self) -> &str {
        match self {
            Req::Repos(p) => &p.account,
            Req::List(p) => &p.account,
            Req::Detail(p) => &p.account,
            Req::Comments(p) => &p.account,
            Req::Runs(p) => &p.account,
            Req::Statuses(p) => &p.account,
            Req::Search(p) => &p.account,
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
            Req::Statuses(p) => format!("{}/statuses", forge_key(&p.account, &p.repo, ForgeItemKind::Commit, &p.sha)),
            Req::Search(p) => format!("{}//search?q={}&k={:?}&p={}", p.account, crate::client::encode(&p.query), p.kind, p.page),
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
            Req::Statuses(p) => forge_key(&p.account, &p.repo, ForgeItemKind::Commit, &p.sha),
            Req::Search(p) => format!("{}//search", p.account),
        }
    }

    pub fn ttl_ms(&self) -> u64 {
        match self {
            Req::Repos(_) | Req::Detail(_) | Req::Comments(_) => DETAIL_TTL_MS,
            Req::List(_) | Req::Runs(_) | Req::Statuses(_) | Req::Search(_) => LIST_TTL_MS,
        }
    }
}

#[cfg(test)]
#[path = "req_tests.rs"]
mod tests;
