//! A program that stops at each step of a write, and writes that fail.

use super::tests::{add, file, listing, new, sender, temp, ACCOUNT, OWNER};
use super::*;
use crate::fsutil;
use serde_json::json;
use shale_fsio::fault::{self, Fault, Step};

const STEPS: [Step; 13] = [Step::NoReplace, Step::Link, Step::OpenTemp, Step::Write, Step::ShortWrite, Step::SetMode, Step::SyncFile, Step::ReadBack, Step::Rename, Step::Exchange, Step::Verify, Step::SyncDir, Step::Reserve];
/// An add writes two files (the number and the change), so each step is met up to twice.
const HITS: usize = 3;

// spec: EXT-584
#[test]
fn ext_584_a_stop_at_any_step_of_an_add_leaves_the_whole_change_or_none() {
    for step in STEPS {
        for skip in 0..HITS {
            let (_dir, store) = temp("stop-add");
            add(&store, "eggs", "6");
            let armed = fault::arm(step, skip, Fault::Crash);
            let answer = store.add(new("milk", "2 l"), 1);
            drop(armed);
            let found = listing(&store);
            assert!(found.unreadable.is_empty(), "{step:?} {skip}: {found:?}");
            let milk: Vec<&Change> = found.changes.iter().filter(|c| c.target == "milk").collect();
            assert!(milk.len() <= 1 && milk.iter().all(|c| c.wanted == json!("2 l") && c.state == State::Waiting), "{step:?} {skip}");
            if let Ok(change) = answer {
                assert_eq!(milk, [&change], "{step:?} {skip}: an add that answers is on the disk");
            }
            let next = add(&store, "bread", "1");
            assert!(found.changes.iter().all(|c| c.number < next.number), "{step:?} {skip}");
        }
    }
}

// spec: EXT-584
#[test]
fn ext_584_an_add_on_a_full_disk_says_so_and_nothing_is_to_be_sent() {
    for skip in 0..2 {
        let (_dir, store) = temp("full-disk");
        let armed = fault::arm(Step::Write, skip, Fault::NoSpace);
        assert!(matches!(store.add(new("milk", "2 l"), 1), Err(Error::Io(text)) if !text.is_empty()), "{skip}");
        drop(armed);
        assert_eq!(listing(&store), Listing::default());
    }
}

// spec: EXT-586
#[test]
fn ext_586_a_stop_at_any_step_of_a_step_leaves_the_old_state_or_the_new_one() {
    for step in STEPS {
        for skip in 0..HITS {
            let (_dir, store) = temp("stop-step");
            let change = add(&store, "milk", "2 l");
            let sender = sender(&store);
            let armed = fault::arm(step, skip, Fault::Crash);
            let answer = sender.begin(&change);
            drop(armed);
            drop(sender);
            let found = listing(&store);
            assert!(found.unreadable.is_empty(), "{step:?} {skip}: {found:?}");
            let sending = Change { state: State::Sending, ..change.clone() };
            assert!(found.changes == [change.clone()] || found.changes == [sending.clone()], "{step:?} {skip}: {found:?}");
            if answer.is_ok() {
                assert_eq!(found.changes, [sending], "{step:?} {skip}: the bytes leave only after the note");
            }
        }
    }
}

// spec: EXT-586, EXT-588
#[test]
fn ext_588_a_stop_while_a_done_change_is_removed_never_makes_it_wait_again() {
    for step in STEPS {
        for skip in 0..HITS {
            let (_dir, store) = temp("stop-done");
            let change = add(&store, "milk", "2 l");
            let sender = sender(&store);
            let sending = sender.begin(&change).unwrap();
            let armed = fault::arm(step, skip, Fault::Crash);
            let _ = sender.outcome(&sending, Outcome::Done);
            drop(armed);
            let states: Vec<State> = listing(&store).changes.into_iter().map(|c| c.state).collect();
            assert!(states.is_empty() || states == [State::Done] || states == [State::Sending], "{step:?} {skip}: {states:?}");
            assert_eq!(sender.next_to_send(OWNER, ACCOUNT).unwrap(), Next::Send(vec![]), "{step:?} {skip}");
        }
    }
}

// spec: EXT-586
#[test]
fn ext_586_a_step_that_cannot_be_written_leaves_the_old_file() {
    let (dir, store) = temp("no-space-step");
    let change = add(&store, "milk", "2 l");
    let before = fsutil::read(file(&store, &dir, 1)).unwrap();
    let sender = sender(&store);
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    assert!(matches!(sender.begin(&change), Err(Error::Io(_))));
    drop(armed);
    assert_eq!(fsutil::read(file(&store, &dir, 1)).unwrap(), before);
}

// spec: EXT-588
#[test]
fn ext_588_a_done_change_is_removed_also_when_the_disk_is_full() {
    let (_dir, store) = temp("no-space-done");
    let change = add(&store, "milk", "2 l");
    let sender = sender(&store);
    let sending = sender.begin(&change).unwrap();
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    assert_eq!(sender.outcome(&sending, Outcome::Done).unwrap().state, State::Done);
    drop(armed);
    assert_eq!(listing(&store), Listing::default());
}
