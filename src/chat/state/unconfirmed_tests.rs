//! The pure part of the wait for the add-on's answer about an ID (EXT-414): no source, no clock, no window.

use super::*;

fn wait(started: f64) -> Wait {
    Wait::new("a", "!r", None, Kind::Message, started)
}

fn id(n: usize) -> String {
    format!("{n:032x}")
}

fn one(id: &str, w: Wait) -> Unconfirmed {
    let mut u = Unconfirmed::default();
    u.start(id, w);
    u
}

// spec: EXT-414
#[test]
fn ext_414_a_wait_asks_when_the_account_is_open_pauses_after_not_now_and_asks_a_last_time_at_the_limit() {
    // To fail: ask before `open` is checked in `next`, or drop the pause (`at + PAUSE`), or let the limit expire without the last question.
    let mut w = wait(100.0);
    assert_eq!(next(&w, 100.0, false), Next::Sleep(100.0 + LIMIT), "not open: nothing is asked, the limit is the next thing");
    assert_eq!(next(&w, 100.0, true), Next::Ask);
    w.asked_at = Some(100.0);
    assert_eq!(next(&w, 101.0, true), Next::Sleep(100.0 + PAUSE));
    assert_eq!(next(&w, 100.0 + PAUSE, true), Next::Ask);
    w.not_stored = true;
    assert_eq!(next(&w, 130.0, true), Next::Sleep(100.0 + LIMIT), "not stored before the limit is not final: it is asked once more at the limit");
    assert_eq!(next(&w, 100.0 + LIMIT, true), Next::Ask);
    assert_eq!(next(&w, 100.0 + LIMIT, false), Next::Expire, "the account did not come back");
    w.final_asked = true;
    assert_eq!(next(&w, 100.0 + LIMIT, true), Next::Expire, "the last question was asked");
    w.final_asked = false;
    w.asking = true;
    assert_eq!(next(&w, 100.0 + LIMIT + 1.0, true), Next::Sleep(100.0 + LIMIT + GRACE), "the answer to the last question is awaited");
    assert_eq!(next(&w, 100.0 + LIMIT + GRACE, true), Next::Expire, "a source that never answers does not hold it for ever");
}

// spec: EXT-414
#[test]
fn ext_414_one_question_at_a_time_for_an_account_with_all_the_waiting_ids_in_it_and_at_most_200() {
    // To fail: leave out `busy`, or the `MOST_IDS` cap, in `due`.
    let mut u = Unconfirmed::default();
    for n in 0..250 {
        u.start(&id(n), wait(0.0));
    }
    let first = u.due("a", 1.0, true);
    assert_eq!((first.ask.len(), first.forget.len(), first.expire.len()), (200, 0, 0));
    let second = u.due("a", 2.0, true);
    assert!(second.ask.is_empty(), "a question is with the source");
    let answered = u.answered("a", &first.ask, StoredAnswer::NotNow, 3.0);
    assert_eq!((answered.stored.len(), answered.expire.len()), (0, 0));
    assert_eq!(u.due("a", 3.0, true).ask.len(), 50, "the ones that were not in the first question go first once it is answered, the others after their pause");
}

// spec: EXT-414
#[test]
fn ext_414_stored_is_final_not_stored_before_the_limit_is_not_and_never_ends_the_wait_at_once() {
    // To fail: make `answered` expire a wait for `Stored(vec![])` before the limit, or keep a stored one waiting.
    let mut u = Unconfirmed::default();
    for n in 0..3 {
        u.start(&id(n), wait(0.0));
    }
    let ask = u.due("a", 0.0, true).ask;
    let done = u.answered("a", &ask, StoredAnswer::Stored(vec![id(0)]), 1.0);
    assert_eq!((done.stored.iter().map(|(i, _)| i.clone()).collect::<Vec<_>>(), done.expire.len()), (vec![id(0)], 0));
    assert!(u.waits(&id(1)) && u.waits(&id(2)) && !u.waits(&id(0)), "the two that are not known wait on: a late store is possible");
    // the last question at the limit: not known is now final
    let ask = u.due("a", LIMIT, true).ask;
    assert_eq!(ask, [id(1), id(2)]);
    let done = u.answered("a", &ask, StoredAnswer::Stored(vec![id(2)]), LIMIT + 1.0);
    assert_eq!((done.stored.len(), done.expire.len()), (1, 1), "a store that came late is still found");
    // never: the connection that is open has no `chat-stored`
    let mut u = one(&id(7), wait(0.0));
    let ask = u.due("a", 0.0, true).ask;
    let done = u.answered("a", &ask, StoredAnswer::Never, 1.0);
    assert_eq!((done.stored.len(), done.expire.len(), u.waits(&id(7))), (0, 1, false));
}

// spec: EXT-414
#[test]
fn ext_414_the_limit_with_no_open_account_ends_the_wait_and_the_wake_is_the_next_question_or_the_limit() {
    // To fail: leave the wake out of `due`, or let a wait with a closed account sleep past the limit.
    let mut u = one(&id(1), wait(10.0));
    let due = u.due("a", 10.0, false);
    assert_eq!((due.ask.len(), due.expire.len(), u.wake_in(10.0)), (0, 0, Some(LIMIT)));
    let due = u.due("a", 10.0 + LIMIT, false);
    assert_eq!(due.expire.len(), 1);
    assert_eq!(u.wake_in(10.0 + LIMIT), None, "nothing waits: the frame loop sleeps");
    let mut u = one(&id(2), wait(0.0));
    u.due("a", 0.0, true);
    u.answered("a", &[id(2)], StoredAnswer::NotNow, 0.5);
    u.due("a", 1.0, true);
    assert_eq!(u.wake_in(1.0), Some(PAUSE - 1.0), "the next question after the pause");
}

// spec: EXT-414
#[test]
fn ext_414_an_id_is_forgotten_only_when_the_source_answered_and_not_when_it_said_not_now() {
    // To fail: clear `forget` for `NotNow` in `answered`.
    let mut u = Unconfirmed::default();
    u.mark_forget("a", &id(1));
    let due = u.due("a", 0.0, true);
    assert_eq!(due.forget, [id(1)]);
    u.answered("a", &[], StoredAnswer::NotNow, 0.0);
    assert_eq!(u.due("a", PAUSE, true).forget, [id(1)], "not now: it is told again");
    u.answered("a", &[], StoredAnswer::Stored(vec![]), PAUSE);
    assert!(u.due("a", 2.0 * PAUSE, true).forget.is_empty() && u.accounts().is_empty());
    let mut closed = Unconfirmed::default();
    closed.mark_forget("a", &id(2));
    assert!(closed.due("a", 0.0, false).forget.is_empty(), "no open account, no question");
}

// spec: EXT-414
#[test]
fn ext_414_the_line_at_a_box_names_a_message_once_and_each_file_and_only_for_its_own_box() {
    // To fail: drop the `thread` comparison, or the `replace` that makes the message line once.
    let mut u = Unconfirmed::default();
    u.start(&id(1), wait(0.0));
    u.start(&id(2), wait(0.0));
    u.start(&id(3), Wait::new("a", "!r", None, Kind::File("photo.png".into()), 0.0));
    u.start(&id(4), Wait::new("a", "!r", Some("$root".into()), Kind::Message, 0.0));
    let b = |thread: Option<&str>| BoxRef { chat: crate::chat::ChatRef { account: "a".into(), room: "!r".into() }, thread: thread.map(String::from) };
    assert_eq!(u.lines_at(&b(None)), [CHECKING.to_string(), "Checking whether the file photo.png was sent…".to_string()]);
    assert_eq!(u.lines_at(&b(Some("$root"))), [CHECKING]);
    assert!(u.lines_at(&b(Some("$other"))).is_empty());
}

// spec: EXT-414
#[test]
fn ext_414_a_second_end_of_a_connection_does_not_start_the_wait_again_and_files_over_leaves_the_held_ones() {
    // To fail: use `insert` instead of `entry().or_insert` in `start`, or drop `held` in `files_over`.
    let mut u = Unconfirmed::default();
    u.start(&id(1), wait(0.0));
    u.start(&id(1), wait(50.0));
    assert!(u.due("a", LIMIT, true).ask == [id(1)], "the limit counts from the first end");
    let chat = crate::chat::ChatRef { account: "a".into(), room: "!r".into() };
    for (n, name) in ["one.png", "two.png", "three.png"].into_iter().enumerate() {
        u.gave_file(&id(10 + n), &chat, name);
    }
    let over = u.files_over("a", 1);
    assert_eq!(over.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["one.png", "two.png"], "the newest one is still held by the source");
    assert_eq!(u.file_done(None, "a", "!r", "three.png"), Some(id(12)), "a bare confirmation settles the oldest of that name");
}

// spec: EXT-414
#[test]
fn ext_414_a_question_that_is_never_answered_does_not_keep_a_wait_it_did_not_carry_for_ever() {
    // To fail: leave the `busy` arm of `Next::Ask` out of `due`.
    let mut u = one(&id(1), wait(0.0));
    assert_eq!(u.due("a", 0.0, true).ask, [id(1)]);
    u.start(&id(2), wait(0.0));
    let late = u.due("a", LIMIT + GRACE, true);
    let mut gone: Vec<String> = late.expire.into_iter().map(|(i, _)| i).collect();
    gone.sort();
    assert_eq!(gone, [id(1), id(2)], "both end with the words of #1541");
}
