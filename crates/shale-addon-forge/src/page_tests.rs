// spec: FRG-019
//! The tests of the paging rules (FRG-019).

use super::*;

#[test]
fn frg_019_views_take_30_the_index_100_and_50_on_gitea_and_forgejo() {
    assert_eq!((VIEW_PAGE, INDEX_PAGE, INDEX_PAGE_GITEA), (30, 100, 50));
}

#[test]
fn frg_019_the_next_page_is_found_from_link_x_next_page_or_a_short_page() {
    let next = "<https://api.github.com/x?page=3>; rel=\"next\", <https://api.github.com/x?page=9>; rel=\"last\"";
    let last = "<https://api.github.com/x?page=1>; rel=\"prev\", <https://api.github.com/x?page=1>; rel=\"first\"";
    assert!(link_has_next(next) && !link_has_next(last) && link_has_next("<u>;rel=next") && !link_has_next(""));
    // Link wins over the count: a full page without rel="next" is the last one, a short page with it is not
    assert_eq!(next_page(2, 30, 30, Some(next), None), Some(3));
    assert_eq!(next_page(2, 30, 30, Some(last), None), None);
    assert_eq!(next_page(2, 30, 5, Some(next), None), Some(3));
    // GitLab's header: a number, or empty at the end
    assert_eq!(next_page(1, 30, 30, None, Some("2")), Some(2));
    assert_eq!(next_page(4, 30, 30, None, Some("")), None);
    // neither header: the short page is the last
    assert_eq!(next_page(1, 30, 30, None, None), Some(2));
    assert_eq!(next_page(1, 30, 29, None, None), None);
    assert_eq!(next_page(1, 30, 0, None, None), None, "an empty page is the end");
    // the page number never wraps
    assert_eq!(next_page(u32::MAX, 30, 30, None, None), None);
}

#[test]
fn frg_019_a_page_that_brings_no_new_item_ends_the_query() {
    let mut seen = HashSet::new();
    assert!(brings_new(&mut seen, ["1".to_string(), "2".to_string()]));
    assert!(brings_new(&mut seen, ["2".to_string(), "3".to_string()]), "one new item is enough");
    assert!(!brings_new(&mut seen, ["1".to_string(), "3".to_string()]), "a server that ignores `page` repeats the first");
    assert!(!brings_new(&mut seen, Vec::<String>::new()));
}

// spec: FRG-132
#[test]
fn frg_132_a_count_is_the_last_page_of_a_query_of_one_item_a_page() {
    let many = "<https://api.github.com/repositories/1/pulls?state=open&per_page=1&page=2>; rel=\"next\", <https://api.github.com/repositories/1/pulls?state=open&per_page=1&page=137>; rel=\"last\"";
    assert_eq!(link_last_page(many), Some(137), "`per_page=1` is not the `page` parameter");
    assert_eq!(count_of_one_per_page(Some(many), 1), Some(137));
    // GitLab's header names the first and the last page even when there is one
    let gitlab = "<https://gitlab.example/x?page=1&per_page=1&state=opened>; rel=\"first\", <https://gitlab.example/x?page=1&per_page=1&state=opened>; rel=\"last\"";
    assert_eq!(count_of_one_per_page(Some(gitlab), 1), Some(1));
    // no header: the items of the page itself
    assert_eq!((count_of_one_per_page(None, 0), count_of_one_per_page(None, 1)), (Some(0), Some(1)));
    assert_eq!(count_of_one_per_page(Some(gitlab), 0), Some(0), "an empty first page is 0, whatever the header says");
    // a next page and no last one (GitLab leaves it out of a very long list): not known, never a guess
    let open_ended = "<https://gitlab.example/x?page=2&per_page=1>; rel=\"next\"";
    assert_eq!(count_of_one_per_page(Some(open_ended), 1), None);
    // a header without next and last is the end of a list of one page
    assert_eq!(count_of_one_per_page(Some("<https://gitlab.example/x?page=1>; rel=\"first\""), 1), Some(1));
    // a last page that is no number, or a `last` without a page, is not known either
    assert_eq!(link_last_page("<https://x/y?page=abc>; rel=\"last\""), None);
    assert_eq!(link_last_page("<https://x/y>; rel=\"last\""), None);
    assert_eq!(link_last_page(""), None);
}
