//! Paging (FRG-019): views take 30 items a page, the index 100 (50 on Gitea and Forgejo, their cap). The next page is found from the `Link` header (`rel="next"`), from
//! `x-next-page` or from a short page; a page that brings no new item ends a query. The add-on pages by number (`page=N`) and never follows an address of a `Link`: the
//! next page is `N + 1`, so a hostile `Link` cannot send a request, with the credential, anywhere.

use std::collections::HashSet;

/// The items per page of a view.
pub const VIEW_PAGE: u32 = 30;
/// The items per page of an index run on GitHub and GitLab.
pub const INDEX_PAGE: u32 = 100;
/// The items per page of an index run on Gitea and Forgejo (their cap).
pub const INDEX_PAGE_GITEA: u32 = 50;

/// Whether a `Link` header (RFC 8288) names a next page.
pub fn link_has_next(link: &str) -> bool {
    link.split(',').any(|part| {
        let mut pieces = part.split(';');
        pieces.next();
        pieces.any(|p| {
            let p = p.trim().replace(' ', "");
            p.eq_ignore_ascii_case("rel=\"next\"") || p.eq_ignore_ascii_case("rel=next")
        })
    })
}

/// The page after `page` (counting from 1), or none. `link` and `x_next_page` are the headers of the answer when it had them (`x_next_page` is GitLab's: empty
/// when there is no next page); with neither the rule is the short page: a page of fewer than `per_page` items is the last. `raw` counts the items as the forge sent
/// them, before any were left out (GitHub lists pull requests among its issues).
pub fn next_page(page: u32, per_page: u32, raw: usize, link: Option<&str>, x_next_page: Option<&str>) -> Option<u32> {
    let next = page.checked_add(1)?;
    match (link, x_next_page) {
        (_, Some(x)) => x.trim().parse::<u32>().ok().map(|n| n.max(next)),
        (Some(l), None) => link_has_next(l).then_some(next),
        (None, None) => (raw >= per_page as usize && raw > 0).then_some(next),
    }
}

/// Whether a page brought an item the query has not seen: its ids are noted. A query that gets `false` ends (a server that ignores `page` repeats the first page for ever).
pub fn brings_new(seen: &mut HashSet<String>, ids: impl IntoIterator<Item = String>) -> bool {
    let mut any = false;
    for id in ids {
        any |= seen.insert(id);
    }
    any
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
