//! The gate of the send queues with made-up queues, store and clock (CHAT-584, CHAT-583).

use super::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, MutexGuard};

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 60 * 60 * 1000;

#[derive(Default)]
struct State {
    waiting: BTreeMap<String, Vec<Waiting>>,
    /// every switch, in order
    switched: Vec<(String, bool)>,
    store: HashMap<Vec<u8>, Vec<u8>>,
    removed: Vec<(String, BTreeSet<String>)>,
    unreadable: bool,
    remove_fails: bool,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<State>>);

impl Fake {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    fn put(&self, room: &str, waiting: &[Waiting]) {
        self.state().waiting.insert(room.to_string(), waiting.to_vec());
    }

    /// The switches since the last call.
    fn switched(&self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.state().switched)
    }
}

impl Kv for Fake {
    async fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, String> {
        Ok(self.state().store.get(key).cloned())
    }

    async fn set(&self, key: &[u8], value: Vec<u8>) -> Result<(), String> {
        self.state().store.insert(key.to_vec(), value);
        Ok(())
    }
}

impl Queues for Fake {
    async fn rooms(&self) -> Result<Vec<String>, String> {
        let s = self.state();
        if s.unreadable {
            return Err("damaged".to_string());
        }
        Ok(s.waiting.keys().cloned().collect())
    }

    async fn waiting(&self, room: &str) -> Result<Vec<Waiting>, String> {
        let s = self.state();
        if s.unreadable {
            return Err("damaged".to_string());
        }
        Ok(s.waiting.get(room).cloned().unwrap_or_default())
    }

    async fn switch(&self, room: &str, on: bool) {
        self.state().switched.push((room.to_string(), on));
    }

    async fn remove(&self, room: &str, keys: &BTreeSet<String>) -> Result<(), String> {
        let mut s = self.state();
        if s.remove_fails {
            return Err("the store is read-only".to_string());
        }
        s.removed.push((room.to_string(), keys.clone()));
        if let Some(w) = s.waiting.get_mut(room) {
            w.retain(|w| !keys.contains(&w.key));
        }
        Ok(())
    }
}

fn written(key: &str, ago: i64) -> Waiting {
    Waiting { key: key.to_string(), created: Some(NOW - ago), wedged: false, deletion: false }
}

fn gate(fake: &Fake) -> (Gate<Fake>, Arc<AtomicI64>) {
    let clock = Arc::new(AtomicI64::new(NOW));
    let read = clock.clone();
    (Gate::new(fake.clone(), Arc::new(move || read.load(Ordering::SeqCst))), clock)
}

fn on(room: &str) -> (String, bool) {
    (room.to_string(), true)
}

fn off(room: &str) -> (String, bool) {
    (room.to_string(), false)
}

/// The questions of a step without the numbers of their sets.
fn counts(step: &Step) -> Vec<(String, u32)> {
    step.tell.iter().map(|(room, count, _)| (room.clone(), *count)).collect()
}

fn told(room: &str, count: u32) -> Vec<(String, u32)> {
    vec![(room.to_string(), count)]
}

/// The person's answer to the question `step` asked.
fn answer(step: &Step, send: bool) -> Signal {
    let (room, _, set) = step.tell.last().expect("a question").clone();
    Signal::Answer { room, send, set }
}

fn run<T>(f: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

// spec: CHAT-584
#[test]
fn chat_584_what_is_younger_than_a_day_goes_out_when_the_connection_is_back_also_in_rooms_nobody_opened() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[written("1", HOUR)]);
        fake.put("!b", &[written("2", 23 * HOUR)]);
        let (mut g, _) = gate(&fake);
        let step = g.on(Signal::Connected).await;
        assert_eq!(step, Step::default());
        assert_eq!(fake.switched(), [on("!a"), on("!b")]);
        // an empty queue is left alone
        fake.put("!a", &[]);
        g.on(Signal::Look("!a".into())).await;
        assert_eq!(fake.switched(), []);
    });
}

// spec: CHAT-583
#[test]
fn chat_583_one_message_older_than_a_day_holds_the_whole_room_and_tells_the_number_once() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[written("young", HOUR), written("old", 25 * HOUR)]);
        let (mut g, _) = gate(&fake);
        let step = g.on(Signal::Connected).await;
        assert_eq!(counts(&step), told("!a", 1));
        assert_eq!(fake.switched(), [], "a queue that was never on is not made just to be switched off");
        assert_eq!(g.on(Signal::Connected).await.tell, [], "told once");
        // a new message in that room asks again, and still nothing is sent
        fake.put("!a", &[written("young", HOUR), written("old", 25 * HOUR), written("new", 0)]);
        assert_eq!(counts(&g.on(Signal::Queued("!a".into())).await), told("!a", 1));
        assert_eq!(fake.switched(), []);
        // and a window that comes later asks for the question
        assert_eq!(counts(&g.on(Signal::Retell).await), told("!a", 1));
    });
}

// spec: CHAT-583
#[test]
fn chat_583_an_age_that_is_not_known_holds_and_a_clock_that_was_set_back_a_little_does_not() {
    run(async {
        for (created, held) in [(None, true), (Some(NOW + HOUR), true), (Some(NOW + CLOCK_SLACK_MS), false), (Some(NOW - TOO_OLD_MS), false), (Some(NOW - TOO_OLD_MS - 1), true)] {
            let fake = Fake::default();
            fake.put("!a", &[Waiting { key: "1".into(), created, wedged: false, deletion: false }]);
            let (mut g, _) = gate(&fake);
            let step = g.on(Signal::All).await;
            assert_eq!((counts(&step), fake.switched()), if held { (told("!a", 1), vec![]) } else { (vec![], vec![on("!a")]) }, "{created:?}");
        }
    });
}

// spec: CHAT-583
#[test]
fn chat_583_a_room_that_was_on_goes_off_when_something_in_it_becomes_too_old() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[written("1", HOUR)]);
        let (mut g, clock) = gate(&fake);
        g.on(Signal::Connected).await;
        assert_eq!(fake.switched(), [on("!a")]);
        clock.store(NOW + 24 * HOUR, Ordering::SeqCst);
        assert_eq!(counts(&g.on(Signal::Connected).await), told("!a", 1));
        assert_eq!(fake.switched(), [off("!a")]);
    });
}

// spec: CHAT-583
#[test]
fn chat_583_a_deletion_is_never_too_old_and_delete_leaves_it() {
    run(async {
        let fake = Fake::default();
        let deletion = |key: &str| Waiting { deletion: true, ..written(key, 30 * HOUR) };
        fake.put("!a", &[deletion("gone")]);
        fake.put("!b", &[written("old", 30 * HOUR), deletion("also gone")]);
        let (mut g, _) = gate(&fake);
        let step = g.on(Signal::Connected).await;
        assert_eq!(counts(&step), told("!b", 1));
        assert_eq!(fake.switched(), [on("!a")]);
        g.on(answer(&step, false)).await;
        assert_eq!(fake.state().removed, [("!b".to_string(), BTreeSet::from(["old".to_string()]))]);
        assert_eq!(fake.switched(), [on("!b")]);
    });
}

// spec: CHAT-583
#[test]
fn chat_583_send_allows_what_was_held_and_delete_removes_only_that() {
    run(async {
        for send in [true, false] {
            let fake = Fake::default();
            fake.put("!a", &[written("old", 25 * HOUR), written("young", HOUR)]);
            let (mut g, _) = gate(&fake);
            let asked = g.on(Signal::Connected).await;
            let step = g.on(answer(&asked, send)).await;
            assert_eq!(counts(&step), told("!a", 0), "send {send}");
            assert_eq!(fake.switched(), [on("!a")], "send {send}");
            let removed = fake.state().removed.clone();
            assert_eq!(removed, if send { vec![] } else { vec![("!a".to_string(), BTreeSet::from(["old".to_string()]))] });
            // an answer for a room without a question does nothing
            assert_eq!(g.on(Signal::Answer { room: "!b".into(), send: false, set: 1 }).await, Step::default());
        }
    });
}

// spec: CHAT-583
#[test]
fn chat_583_an_answer_for_another_set_than_is_held_now_changes_nothing_and_asks_again() {
    run(async {
        for send in [true, false] {
            let fake = Fake::default();
            fake.put("!a", &[written("old", 25 * HOUR), written("soon", 23 * HOUR)]);
            let (mut g, clock) = gate(&fake);
            let asked = g.on(Signal::Connected).await;
            assert_eq!(counts(&asked), told("!a", 1));
            // the second one passes a day while the question is open, and nothing says so
            clock.store(NOW + 2 * HOUR, Ordering::SeqCst);
            let step = g.on(answer(&asked, send)).await;
            assert_eq!(counts(&step), told("!a", 2), "send {send}");
            assert!(fake.state().removed.is_empty(), "nobody was asked about the second: send {send}");
            assert_eq!(fake.switched(), [], "send {send}");
            // the same for an answer with no number or a made-up one: the question comes again, nothing happens
            for set in [0, 12345] {
                let again = g.on(Signal::Answer { room: "!a".into(), send, set }).await;
                assert_eq!(counts(&again), told("!a", 2), "set {set}, send {send}");
                assert!(fake.state().removed.is_empty() && fake.switched().is_empty(), "set {set}, send {send}");
            }
            // the answer for the new question does what it says
            let done = g.on(answer(&step, send)).await;
            assert_eq!(counts(&done), told("!a", 0), "send {send}");
            assert_eq!(fake.state().removed.len(), usize::from(!send));
        }
    });
}

// spec: CHAT-583
#[test]
fn chat_583_a_removal_that_fails_says_so_and_keeps_the_room_held() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[written("old", 25 * HOUR)]);
        fake.state().remove_fails = true;
        let (mut g, _) = gate(&fake);
        let asked = g.on(Signal::Connected).await;
        let step = g.on(answer(&asked, false)).await;
        assert!(step.error.as_deref().is_some_and(|e| e.contains("the store is read-only")), "{step:?}");
        assert_eq!(counts(&step), told("!a", 1), "the question comes again");
        assert_eq!(fake.switched(), [], "never switched on");
        assert_eq!(counts(&g.on(Signal::Retell).await), told("!a", 1));
    });
}

// spec: CHAT-583
#[test]
fn chat_583_the_first_seen_time_counts_after_a_restart_and_after_an_upload_dated_the_request_anew() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[written("file", 23 * HOUR)]);
        let (mut g, clock) = gate(&fake);
        g.on(Signal::Connected).await;
        assert_eq!(fake.switched(), [on("!a")]);
        // the upload ended: the SDK dates the event's request with that moment
        clock.store(NOW + 2 * HOUR, Ordering::SeqCst);
        fake.put("!a", &[written("file", -2 * HOUR)]);
        let (mut again, _) = gate(&fake);
        again.now = g.now.clone();
        assert_eq!(counts(&again.on(Signal::Connected).await), told("!a", 1));
    });
}

// spec: CHAT-583
#[test]
fn chat_583_what_the_person_allowed_counts_for_this_run_only() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[written("old", 25 * HOUR)]);
        let (mut g, _) = gate(&fake);
        let asked = g.on(Signal::Connected).await;
        g.on(answer(&asked, true)).await;
        assert_eq!(fake.switched(), [on("!a")]);
        // still allowed after the connection was lost
        g.on(Signal::Connected).await;
        assert_eq!(fake.switched(), [on("!a")]);
        let (mut restarted, _) = gate(&fake);
        assert_eq!(counts(&restarted.on(Signal::Connected).await), told("!a", 1));
        assert_eq!(fake.switched(), []);
    });
}

// spec: CHAT-584
#[test]
fn chat_584_after_a_send_error_that_can_pass_the_wait_doubles_to_five_minutes_and_starts_again_after_a_success() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[written("1", 0)]);
        let (mut g, _) = gate(&fake);
        g.on(Signal::Connected).await;
        let mut waits = Vec::new();
        for _ in 0..8 {
            let step = g.on(Signal::Failed { room: "!a".into(), passes: true }).await;
            let (room, wait) = step.again.expect("another try");
            assert_eq!(room, "!a");
            waits.push(wait.as_secs());
            g.on(Signal::Look(room)).await;
        }
        assert_eq!(waits, [5, 10, 20, 40, 80, 160, 300, 300]);
        g.on(Signal::Sent { room: "!a".into(), key: "1".into() }).await;
        assert_eq!(g.on(Signal::Failed { room: "!a".into(), passes: true }).await.again.map(|a| a.1), Some(FIRST_WAIT));
        g.on(Signal::Connected).await;
        assert_eq!(g.on(Signal::Failed { room: "!a".into(), passes: true }).await.again.map(|a| a.1), Some(FIRST_WAIT));
        // an error that does not pass is not tried again
        assert_eq!(g.on(Signal::Failed { room: "!a".into(), passes: false }).await.again, None);
    });
}

// spec: CHAT-584
#[test]
fn chat_584_a_head_that_was_refused_for_good_keeps_its_room_off_and_is_not_asked_about() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[Waiting { wedged: true, ..written("refused", 30 * HOUR) }, written("young", HOUR)]);
        let (mut g, _) = gate(&fake);
        assert_eq!(g.on(Signal::Connected).await, Step::default());
        assert_eq!(fake.switched(), []);
        // discarded: what was behind it goes
        fake.put("!a", &[written("young", HOUR)]);
        g.on(Signal::Look("!a".into())).await;
        assert_eq!(fake.switched(), [on("!a")]);
    });
}

// spec: CHAT-584
#[test]
fn chat_584_a_queue_that_cannot_be_read_is_not_sent() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[written("1", 0)]);
        let (mut g, _) = gate(&fake);
        g.on(Signal::Connected).await;
        fake.state().unreadable = true;
        let step = g.on(Signal::Look("!a".into())).await;
        assert!(step.error.is_some_and(|e| e.contains("damaged")));
        assert_eq!(fake.switched(), [on("!a"), off("!a")]);
        assert!(g.on(Signal::All).await.error.is_some());
    });
}

// spec: CHAT-583
#[test]
fn chat_583_the_stored_times_are_bounded_and_a_damaged_value_counts_as_none() {
    assert_eq!(parse_ages(b"not json"), []);
    assert_eq!(parse_ages(&vec![b' '; MAX_AGES_BYTES + 1]), []);
    run(async {
        let fake = Fake::default();
        let many: Vec<Waiting> = (0..KEPT_AGES + 5).map(|n| written(&format!("{n:05}"), 0)).collect();
        fake.put("!a", &many);
        let (mut g, _) = gate(&fake);
        g.on(Signal::All).await;
        let stored = fake.state().store.get(AGES_KEY).cloned().unwrap();
        assert_eq!(parse_ages(&stored).len(), KEPT_AGES);
    });
}

// spec: CHAT-584
#[test]
fn chat_584_the_updates_of_the_sdk_are_taken_as_signals() {
    let update = |update| SendQueueUpdate { room_id: "!r:x".try_into().unwrap(), update };
    let cancelled = RoomSendQueueUpdate::CancelledLocalEvent { transaction_id: "t".into() };
    assert_eq!(signal_of(&update(cancelled)), Some(Signal::Look("!r:x".into())));
    let retried = RoomSendQueueUpdate::RetryEvent { transaction_id: "t".into() };
    assert_eq!(signal_of(&update(retried)), Some(Signal::Look("!r:x".into())));
    let sent = RoomSendQueueUpdate::SentEvent { transaction_id: "t".into(), event_id: "$e:x".try_into().unwrap() };
    assert_eq!(signal_of(&update(sent)), Some(Signal::Sent { room: "!r:x".into(), key: "t".into() }));
}

// spec: CHAT-583
#[test]
fn chat_583_the_loop_tells_the_window_the_question() {
    run(async {
        let fake = Fake::default();
        fake.put("!a", &[written("old", 25 * HOUR)]);
        let (g, _) = gate(&fake);
        let (signals, heard) = tokio::sync::mpsc::unbounded_channel();
        let (told_to, mut window) = tokio::sync::mpsc::unbounded_channel();
        let running = tokio::spawn(drive(g, heard, signals.clone(), move |update| {
            let _ = told_to.send(update);
        }));
        signals.send(Signal::Connected).unwrap();
        // (only a guard against a hang)
        let update = tokio::time::timeout(Duration::from_secs(60), window.recv()).await.expect("no question came").expect("the loop ended");
        assert!(matches!(update, ChatUpdate::Held { ref room, count: 1, set } if room == "!a" && set != 0), "{update:?}");
        running.abort();
    });
}
