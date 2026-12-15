//! Prefetch (FRG-105, FRG-106): when a list page is served, the helper fetches the next page and the comments of every item on that page that has comments (not only the
//! first 8: the misses of the measured browsing script were exactly those), at most 4 requests in flight. The details of the items come with the list page itself
//! (`github`: the list has the body), so opening an item needs the comments and nothing else. A prefetch is only for what is on screen: the host says it with `forge/view`
//! (the keys now visible), a job of another key is dropped or not started, and nothing is prefetched while the host shows no forge view.

use crate::req::Req;
use shale_source_protocol::{ForgeCommentsParams, ForgeItemKind, ForgeListAnswer, ForgeListParams};

/// What to fetch ahead after `answer`, the page `params` asked for: the next page, and the first page of the comments of every issue on this page that has comments.
/// A list of runs or commits has no comments to prefetch.
pub fn plan(params: &ForgeListParams, answer: &ForgeListAnswer) -> Vec<Req> {
    let mut out = Vec::new();
    if let Some(next) = answer.next_page {
        out.push(Req::List(ForgeListParams { page: next, ..params.clone() }));
    }
    for item in &answer.items {
        if item.comment_count > 0 && matches!(item.kind, ForgeItemKind::Issue | ForgeItemKind::Pull) {
            out.push(Req::Comments(ForgeCommentsParams { account: item.account.clone(), repo: item.repo.clone(), kind: item.kind, id: item.id.clone(), page: 1 }));
        }
    }
    out
}

/// Whether `key` is something on screen: one of the visible keys of the host, a key below it (the pages of a visible list, the comments of a visible item). A list key
/// ends with `/`, so it holds every key that starts with it; an item key holds `…/comments` and `…/statuses`, never another item whose number starts the same.
pub fn visible(visible: &[String], key: &str) -> bool {
    visible.iter().any(|v| key == v || key.strip_prefix(v.as_str()).is_some_and(|rest| v.ends_with('/') || rest.starts_with(['/', '?'])))
}

#[cfg(test)]
#[path = "prefetch_tests.rs"]
mod tests;
