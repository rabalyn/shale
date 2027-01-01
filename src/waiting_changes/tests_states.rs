//! The table of the states and the steps of the sender.

use super::model::Recovery;
use super::states::allowed;
use super::tests::{add, file, listing, sender, temp, ACCOUNT, OWNER};
use super::*;
use crate::fsutil;
use serde_json::json;

fn every_state() -> [State; 7] {
    [State::Waiting, State::Sending, State::Refused { reason: Reason::new(Refusal::NotThere, "gone") }, State::Different { now: json!("9 l") }, State::NotKnown { seen_there: false }, State::NotKnown { seen_there: true }, State::Done]
}

// spec: EXT-586
#[test]
fn ext_586_the_table_allows_exactly_these_steps() {
    // rows: from; columns: to; both in the order of `every_state`
    let table = ["_x_____", "x_xxx_x", "x______", "x______", "x__x_xx", "x__x__x", "_______"];
    for (from, row) in every_state().iter().zip(table) {
        for (to, mark) in every_state().iter().zip(row.chars()) {
            assert_eq!(allowed(from, to), mark == 'x', "{from:?} -> {to:?}");
        }
    }
}

/// A store with one change brought into `state` over the sender.
fn in_state(store: &Store, state: &State) -> Change {
    let change = add(store, "milk", "2 l");
    let sender = sender(store);
    if *state == State::Waiting {
        return change;
    }
    let sending = sender.begin(&change).unwrap();
    match state {
        State::Sending => sending,
        State::Refused { reason } => sender.outcome(&sending, Outcome::Refused(reason.clone())).unwrap(),
        State::Different { now } => sender.outcome(&sending, Outcome::Different(now.clone())).unwrap(),
        State::NotKnown { seen_there } => {
            let lost = sender.outcome(&sending, Outcome::Lost).unwrap();
            if *seen_there {
                sender.looked(&lost, json!("1 l"), false).unwrap()
            } else {
                lost
            }
        }
        State::Done => sender.outcome(&sending, Outcome::Done).unwrap(),
        State::Waiting => unreachable!(),
    }
}

// spec: EXT-586
#[test]
fn ext_586_a_step_from_the_wrong_state_is_an_error_and_changes_nothing() {
    for state in every_state() {
        let (dir, store) = temp("wrong-step");
        let change = in_state(&store, &state);
        assert_eq!(change.state, state);
        let path = file(&store, &dir, change.number);
        let before = path.exists().then(|| fsutil::read(&path).unwrap());
        let sender = sender(&store);
        let mut refused = Vec::new();
        if state != State::Waiting {
            refused.push(sender.begin(&change));
        }
        if state != State::Sending {
            for outcome in [Outcome::Done, Outcome::NotSent, Outcome::Lost, Outcome::Different(json!("5")), Outcome::Refused(Reason::new(Refusal::Other, "no"))] {
                refused.push(sender.outcome(&change, outcome));
            }
        }
        if !matches!(state, State::NotKnown { .. }) {
            refused.push(sender.looked(&change, json!("2 l"), true));
        }
        if !matches!(state, State::Different { .. }) {
            refused.push(sender.take_mine(&change));
            assert_eq!(sender.keep_theirs(&change), Err(Error::Step));
        }
        if !matches!(state, State::Refused { .. } | State::NotKnown { seen_there: true }) {
            refused.push(sender.send_again(&change));
        }
        assert!(refused.iter().all(|r| *r == Err(Error::Step)), "{state:?}: {refused:?}");
        assert_eq!(path.exists().then(|| fsutil::read(&path).unwrap()), before, "{state:?}");
    }
}

// spec: EXT-586
#[test]
fn ext_586_each_outcome_is_on_the_disk() {
    for state in every_state() {
        if state == State::Done {
            continue;
        }
        let (_dir, store) = temp("on-disk");
        let change = in_state(&store, &state);
        assert_eq!(listing(&store).changes, vec![change]);
    }
    let (_dir, store) = temp("not-sent");
    let change = add(&store, "milk", "2 l");
    let sender = sender(&store);
    let sending = sender.begin(&change).unwrap();
    assert_eq!(sender.outcome(&sending, Outcome::NotSent).unwrap(), change);
    assert_eq!(listing(&store).changes, vec![change]);
}

// spec: EXT-586
#[test]
fn ext_586_what_is_found_sending_at_the_start_is_not_known() {
    let (dir, store) = temp("recover");
    let change = add(&store, "milk", "2 l");
    let waiting = add(&store, "eggs", "6");
    let sending = sender(&store).begin(&change).unwrap();
    let again = Store::new(dir.join("waiting"));
    let sender = sender(&again);
    let recovery: Recovery = sender.recover(OWNER, ACCOUNT).unwrap();
    let not_known = Change { state: State::NotKnown { seen_there: false }, ..sending };
    assert_eq!((recovery.not_known, recovery.failed), (vec![not_known.clone()], vec![]));
    assert_eq!(listing(&again).changes, vec![not_known.clone(), waiting.clone()]);
    assert_eq!(sender.next_to_send(OWNER, ACCOUNT).unwrap(), Next::Send(vec![waiting]));
    assert_eq!(sender.begin(&not_known), Err(Error::Step), "never sent again by itself");
}

// spec: EXT-586
#[test]
fn ext_586_the_look_after_a_lost_answer_decides_by_the_value() {
    let lost = State::NotKnown { seen_there: false };
    let asked = State::NotKnown { seen_there: true };
    let cases = [
        (&lost, json!("2 l"), false, State::Done),
        (&lost, json!("1 l"), true, State::Waiting),
        (&lost, json!("1 l"), false, asked.clone()),
        (&lost, json!("9 l"), true, State::Different { now: json!("9 l") }),
        (&asked, json!("1 l"), false, asked.clone()),
        (&asked, json!("2 l"), false, State::Done),
    ];
    for (from, now, may_repeat, to) in cases {
        let (_dir, store) = temp("look");
        let change = in_state(&store, from);
        let sender = sender(&store);
        assert_eq!(sender.looked(&change, now, may_repeat).unwrap().state, to);
        let left: Vec<State> = listing(&store).changes.into_iter().map(|c| c.state).collect();
        assert_eq!(left, if to == State::Done { vec![] } else { vec![to] });
    }
    for from in [asked, State::Refused { reason: Reason::new(Refusal::NotAllowed, "token") }] {
        let (_dir, store) = temp("send-again");
        let change = in_state(&store, &from);
        assert_eq!(sender(&store).send_again(&change).unwrap().state, State::Waiting);
    }
}

// spec: EXT-586
#[test]
fn ext_586_a_step_is_refused_when_the_file_is_not_what_the_caller_saw() {
    let (dir, store) = temp("changed");
    let change = add(&store, "milk", "2 l");
    let path = file(&store, &dir, 1);
    let other = Change { wanted: json!("5 l"), ..change.clone() };
    let bytes = serde_json::to_vec(&other).unwrap();
    fsutil::write_atomic(&path, &bytes).unwrap();
    let sender = sender(&store);
    assert_eq!(sender.begin(&change), Err(Error::Changed { kept: None }));
    assert_eq!(sender.discard(&change), Err(Error::Changed { kept: None }));
    assert_eq!(fsutil::read(&path).unwrap(), bytes);
    fsutil::write_atomic(&path, b"junk").unwrap();
    assert_eq!(sender.discard(&change), Err(Error::Unreadable(Unreadable { path: path.clone(), why: Why::Damaged })));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(sender.discard(&change), Err(Error::Gone));
}

// spec: EXT-586
#[test]
fn ext_586_the_server_text_is_cut_and_said_to_be_cut() {
    let short = Reason::new(Refusal::NotAccepted, "no");
    assert_eq!((short.why, short.text.as_str(), short.cut), (Refusal::NotAccepted, "no", false));
    let long = Reason::new(Refusal::Other, &"ä".repeat(MAX_TEXT));
    assert_eq!((long.text.len(), long.cut), (MAX_TEXT, true));
    let odd = Reason::new(Refusal::Other, &format!("a{}", "ä".repeat(MAX_TEXT)));
    assert_eq!(odd.text.len(), MAX_TEXT - 1);
}

// spec: EXT-589
#[test]
fn ext_589_taking_mine_makes_the_servers_value_the_one_seen() {
    let (_dir, store) = temp("mine");
    let different = in_state(&store, &State::Different { now: json!("9 l") });
    assert_eq!((&different.seen, &different.wanted), (&json!("1 l"), &json!("2 l")));
    let sender = sender(&store);
    let waiting = sender.take_mine(&different).unwrap();
    assert_eq!((&waiting.seen, &waiting.wanted, &waiting.state), (&json!("9 l"), &json!("2 l"), &State::Waiting));
    assert_eq!(listing(&store).changes, vec![waiting]);
}

// spec: EXT-589
#[test]
fn ext_589_keeping_theirs_discards_the_change() {
    let (_dir, store) = temp("theirs");
    let different = in_state(&store, &State::Different { now: json!("9 l") });
    let to = sender(&store).keep_theirs(&different).unwrap();
    assert!(to.exists());
    assert_eq!(listing(&store), Listing::default());
}

// spec: EXT-585, EXT-589
#[test]
fn ext_585_a_value_of_the_server_over_64_kib_is_not_written() {
    let (_dir, store) = temp("big-now");
    let sending = in_state(&store, &State::Sending);
    let big = json!("x".repeat(MAX_CHANGE));
    assert_eq!(sender(&store).outcome(&sending, Outcome::Different(big)), Err(Error::TooBig));
    assert_eq!(listing(&store).changes, vec![sending]);
}

// spec: EXT-585, EXT-589
#[test]
fn ext_585_taking_mine_is_refused_when_the_change_would_pass_64_kib() {
    let (_dir, store) = temp("big-mine");
    let different = in_state(&store, &State::Different { now: json!("x".repeat(MAX_CHANGE - 50)) });
    assert_eq!(sender(&store).take_mine(&different), Err(Error::TooBig));
    assert_eq!(listing(&store).changes, vec![different]);
}
