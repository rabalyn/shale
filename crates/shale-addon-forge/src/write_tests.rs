// spec: FRG-189
//! The tests of what the writes share (FRG-180, FRG-188, FRG-189): the text comparison of a lookup, the time comparison, the checks of what goes into a path, and the loop that
//! follows the pages up to a counted limit.

use super::*;
use serde_json::json;

fn page(items: usize, more: bool, done: bool) -> Result<Page, ForgeError> {
    Ok(Page { items: (0..items).map(|n| json!({"n": n})).collect(), more, done })
}

#[test]
fn frg_189_texts_are_compared_after_line_ends_and_white_space_at_the_ends_of_lines_and_of_the_text() {
    assert!(same_text("a\r\nb", "a\nb"));
    assert!(same_text("a  \nb\t\n\n\n", "a\nb"));
    assert!(same_text("a \r\n\r\nb", "a\n\nb"), "an empty line in the middle stays");
    assert!(same_text("", "  \r\n "));
    assert!(!same_text(" a", "a"), "white space at the start is a difference");
    assert!(!same_text("a\n\nb", "a\nb"));
    assert!(!same_text("a b", "a  b"), "white space inside a line is a difference");
    assert!(!same_text("A", "a"));
    assert_eq!(normalised("x \r\ny\r\n"), "x\ny");
}

#[test]
fn frg_189_a_time_is_not_before_the_lookup_when_it_is_the_same_or_later_or_cannot_be_read() {
    let since = crate::clock::parse_rfc3339("2026-12-16T09:50:00Z").unwrap();
    assert!(not_before("2026-12-16T09:50:00Z", since));
    assert!(not_before("2026-12-16T10:00:00Z", since));
    assert!(not_before("2026-12-16T11:00:00+01:00", since), "the offset counts: this is 10:00 UTC");
    assert!(!not_before("2026-12-16T09:49:59Z", since));
    assert!(!not_before("2026-12-16T10:49:00+01:00", since), "9:49 UTC");
    assert!(not_before("", since) && not_before("yesterday", since), "a time that cannot be read shows the hit to the person instead of hiding it");
}

#[test]
fn frg_180_a_repository_a_number_and_an_id_are_checked_before_they_go_into_a_path() {
    for repo in ["o/n", "group/sub/project", "o/n.rs", "o_x/n-y~z"] {
        assert!(repo_ok(repo).is_ok(), "{repo}");
    }
    for repo in ["", "o", "o/", "/n", "o//n", "o/../n", "./n", "o/n?x", "o/n#x", "o/n%2F", "o/n x", "o/n\n", "o/n\u{e9}"] {
        assert!(matches!(repo_ok(repo), Err(Fail::Refused(_))), "{repo:?}");
    }
    assert!(repo_ok(&"a/".repeat(200)).is_err(), "a name that is too long");
    assert_eq!(number(1).unwrap(), "1");
    assert_eq!(number(999_999_999_999).unwrap(), "999999999999");
    assert!(number(0).is_err() && number(1_000_000_000_000).is_err() && number(u64::MAX).is_err());
    assert_eq!(comment_id("100").unwrap(), "100");
    for id in ["", "1a", "-1", "1/2", "1 ", "1234567890123456789", "\u{661}"] {
        assert!(comment_id(id).is_err(), "{id:?}");
    }
}

#[test]
fn frg_188_a_refusal_and_an_unsure_write_carry_one_clean_line_that_is_never_empty() {
    assert_eq!(refused("Not allowed.\u{202e}\u{7}"), Fail::Refused("Not allowed.".into()));
    assert_eq!(unsure("It may\nhave been made."), Fail::Unsure("It mayhave been made.".into()));
    assert_eq!(refused("\u{7}"), Fail::Refused("Nothing was written.".into()));
    assert_eq!(unsure(""), Fail::Unsure("It is not known whether the write was made.".into()));
    let long = refused("x".repeat(5000));
    assert!(matches!(&long, Fail::Refused(m) if m.chars().count() == MAX_FORGE_MESSAGE));
    for result in [ForgeActResult::from(long), ForgeActResult::from(unsure("u"))] {
        result.check().unwrap();
    }
    assert_eq!(result_of(Err(refused("no"))), ForgeActResult::Refused { message: "no".into() });
    // a read before the write refuses it, a read after it makes it unsure
    let failed: Result<(), ForgeError> = Err(ForgeError::NotFound("gone".into()));
    assert!(matches!(before_write(failed.clone(), "The labels could not be read"), Err(Fail::Refused(m)) if m.contains("The labels could not be read") && m.contains("gone") && m.contains("Nothing was written")));
    assert!(matches!(after_write(failed, "The item could not be read"), Err(Fail::Unsure(m)) if m.contains("The item could not be read") && m.contains("probably made")));
    assert!(matches!(unreadable::<()>(Err("not JSON".into()), "the request"), Err(Fail::Unsure(m)) if m.contains("accepted the request") && m.contains("may have been made")));
    assert_eq!(or_setup::<()>(Err(refused("bad"))), Err(ForgeError::Setup("bad".into())));
}

#[test]
fn frg_189_the_pages_are_followed_to_the_end_to_a_page_that_says_it_is_done_or_to_the_limit() {
    // a hit on the third page stops the search there
    let mut pages = 0;
    let hit = find_in_pages(
        |n| {
            pages += 1;
            Ok(Page { items: vec![json!({"page": n})], more: true, done: false })
        },
        |v| Ok((v["page"] == 3).then_some(3)),
    );
    assert_eq!((hit, pages), (Ok(Some(3)), 3));
    // no hit, the last page: not found, and every page was read
    let mut pages = 0;
    let none: Result<Option<()>, _> = find_in_pages(
        |n| {
            pages += 1;
            page(3, n < 4, false)
        },
        |_| Ok(None),
    );
    assert_eq!((none, pages), (Ok(None), 4));
    // a page that is done ends the search before the last
    let mut pages = 0;
    let none: Result<Option<()>, _> = find_in_pages(
        |n| {
            pages += 1;
            page(1, true, n == 2)
        },
        |_| Ok(None),
    );
    assert_eq!((none, pages), (Ok(None), 2));
    // the limit: more pages than the lookup follows is an error, never "not found"
    let mut pages = 0;
    let limit: Result<Option<()>, _> = find_in_pages(
        |_| {
            pages += 1;
            page(1, true, false)
        },
        |_| Ok(None),
    );
    assert!(matches!(limit, Err(ForgeError::Lookup(m)) if m.contains("still not known")));
    assert_eq!(pages, LOOKUP_PAGES);
    // a failing page and a failing pick end it with their error
    let failed: Result<Option<()>, _> = find_in_pages(|_| Err(ForgeError::Network("down".into())), |_| Ok(None));
    assert_eq!(failed, Err(ForgeError::Network("down".into())));
    let failed: Result<Option<()>, _> = find_in_pages(|_| page(1, false, false), |_| Err(ForgeError::Parse("odd".into())));
    assert_eq!(failed, Err(ForgeError::Parse("odd".into())));
    // all_pages: every element, and the limit is an error too
    let all = all_pages(|n| page(2, n < 3, false)).unwrap();
    assert_eq!(all.len(), 6);
    assert!(matches!(all_pages(|_| page(1, true, false)), Err(ForgeError::Lookup(_))));
}
