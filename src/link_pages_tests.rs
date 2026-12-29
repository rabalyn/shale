use super::*;

fn next(cursor: &str) -> Option<String> {
    Some(cursor.to_string())
}

// spec: EXT-461, EXT-464
#[test]
fn ext_461_a_feed_goes_on_while_pages_bring_something_and_ends_when_they_stand_still() {
    let mut feed = Feed::first(next("a"), false);
    assert_eq!(feed.next(), Some("a"));
    // (no new row, but the cursor moved: the page's hits were all left out)
    feed.answered("a", next("b"), false, 0);
    assert_eq!(feed.next(), Some("b"));
    feed.answered("b", next("b"), false, 3);
    assert_eq!(feed.next(), Some("b"));
    feed.answered("b", next("b"), false, 0);
    assert_eq!((feed.next(), Feed::rest([&feed].into_iter())), (None, Rest::Capped));
}

// spec: EXT-461, EXT-464
#[test]
fn ext_461_the_last_line_says_failed_then_more_then_capped_then_all() {
    let (mut failed, more, capped, done) = (Feed::first(next("a"), false), Feed::first(next("a"), false), Feed::first(None, true), Feed::first(None, false));
    failed.fail();
    let rest = |feeds: &[&Feed]| Feed::rest(feeds.iter().copied());
    assert_eq!(rest(&[&done, &capped, &more, &failed]), Rest::Failed);
    assert_eq!(rest(&[&done, &capped, &more]), Rest::More);
    assert_eq!(rest(&[&done, &capped]), Rest::Capped);
    assert_eq!(rest(&[&done]), Rest::All);
    failed.retry();
    assert_eq!(rest(&[&failed]), Rest::More);
    for rest in [Rest::More, Rest::Loading, Rest::All, Rest::Capped, Rest::Failed] {
        assert!(rest.line().is_some_and(|line| !line.starts_with("link-pages")), "{rest:?}");
        assert_eq!(rest.can_ask(), matches!(rest, Rest::More | Rest::Failed));
    }
    assert!(Rest::Unknown.line().is_none() && Rest::Waiting.line().is_none());
}

// spec: EXT-461, EXT-464
#[test]
fn ext_461_near_the_end_are_the_last_four_rows() {
    assert!(!near_end(15, 20));
    assert!(near_end(16, 20) && near_end(19, 20));
    assert!(near_end(0, 0) && near_end(0, 3));
}

// spec: EXT-461, EXT-464
#[test]
fn ext_461_a_gesture_asks_once_until_rows_come_and_a_new_one_asks_again() {
    let mut gesture = Gesture::default();
    assert!(!gesture.ask(1.0, 20, false), "nothing wanted yet");
    assert!(gesture.ask(1.1, 20, true));
    assert!(!gesture.ask(1.2, 20, true) && !gesture.ask(1.4, 20, true), "the same gesture, no row more");
    assert!(gesture.ask(1.5, 40, true), "rows came: the long scroll goes on");
    assert!(!gesture.ask(1.6, 40, true));
    assert!(gesture.ask(2.0, 40, true), "after a rest the person moves anew");
}
