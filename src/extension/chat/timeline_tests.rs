//! Tests of the timeline the host builds from the batches (EXT-164, EXT-161, EXT-170, EXT-184): the batches are made by the protocol's own `TimelineBuilder`, as an
//! add-on makes them, and what the window's list holds after the diffs must be exactly the events in the order of the add-on's list with a divider before
//! each new day. The work is counted (items, diffs), never timed.

use super::*;
use crate::chat::timeline::TimelineState;
use crate::chat::{Content, Message, MsgKind};
use crate::extension::chat::map::wire_event;
use crate::extension::chat::testkit::text_event;
use shale_source_protocol::{ChatTimeline, TimelineBuilder};

/// 12:30 UTC of a day: far from a local midnight in every time zone, so "the same day" does not depend on where the test runs.
const DAY: i64 = 86_400;
const NOON: i64 = 1_699_963_200 + 1_800;

fn at(day: i64, secs: i64) -> i64 {
    NOON + day * DAY + secs
}

fn ev(id: &str, day: i64, secs: i64) -> EventItem {
    text_event(id, at(day, secs), &format!("text of {id}"))
}

fn wire(e: &EventItem) -> ChatEvent {
    wire_event(e)
}

fn builder() -> TimelineBuilder {
    TimelineBuilder::new("m1", &ChatTimeline::room("!r:x"))
}

fn ids_of(items: &[TimelineItem]) -> Vec<String> {
    items
        .iter()
        .map(|i| match i {
            TimelineItem::Event(e) => e.event_id.clone(),
            TimelineItem::DayDivider(_) => "|".to_string(),
        })
        .collect()
}

/// The host timeline and the window's reducer, fed by one builder.
struct Rig {
    host: HostTimeline,
    window: TimelineState,
    adds: TimelineBuilder,
    /// The events the add-on holds, by id: what `with_dividers` of its order must give.
    known: HashMap<String, EventItem>,
}

impl Rig {
    fn new() -> Rig {
        Rig { host: HostTimeline::default(), window: TimelineState::default(), adds: builder(), known: HashMap::new() }
    }

    fn remember(&mut self, events: &[EventItem]) {
        self.known.extend(events.iter().map(|e| (e.event_id.clone(), e.clone())));
    }

    /// Sends the batch the builder has, applies it on the host and in the window; returns the diffs.
    fn send(&mut self) -> Vec<TimelineDiff> {
        let batch = self.adds.finish();
        let diffs = self.host.apply(&batch);
        self.window.apply(diffs.clone());
        // the window shows what the add-on's list says, with the dividers made by the host
        let expected = with_dividers(self.adds.ids().iter().filter_map(|id| self.known.get(id)));
        assert_eq!(self.window.items, expected, "the window's list is the add-on's list with its dividers");
        assert_eq!(self.host.shown(), &expected[..]);
        assert_eq!(self.host.ids(), self.adds.ids());
        diffs
    }

    fn reset(&mut self, events: &[EventItem]) -> Vec<TimelineDiff> {
        self.known.clear();
        self.remember(events);
        let wire: Vec<ChatEvent> = events.iter().map(wire).collect();
        self.adds.reset(&wire);
        self.send()
    }

    fn append(&mut self, events: &[EventItem]) -> Vec<TimelineDiff> {
        self.remember(events);
        self.adds.append(&events.iter().map(wire).collect::<Vec<_>>());
        self.send()
    }

    fn prepend(&mut self, events: &[EventItem]) -> Vec<TimelineDiff> {
        self.remember(events);
        self.adds.prepend(&events.iter().map(wire).collect::<Vec<_>>());
        self.send()
    }
}

// spec: EXT-164, EXT-161
#[test]
fn ext_164_the_first_batch_is_a_reset_with_a_divider_before_each_day_and_an_empty_one_is_a_loaded_timeline() {
    let mut rig = Rig::new();
    assert!(!rig.window.loaded);
    let diffs = rig.reset(&[]);
    assert!(rig.window.loaded && rig.window.items.is_empty(), "an empty timeline is not one that has not arrived");
    assert_eq!(diffs, vec![TimelineDiff::Reset(vec![])]);
    let diffs = rig.reset(&[ev("$1", 0, 0), ev("$2", 0, 10), ev("$3", 1, 0), ev("$4", 3, 0), ev("$5", 3, 5)]);
    assert_eq!(diffs.len(), 1, "a reset is one diff");
    assert_eq!(ids_of(&rig.window.items), ["|", "$1", "$2", "|", "$3", "|", "$4", "$5"], "a divider before the first event of each day");
    assert!(matches!(rig.window.items[0], TimelineItem::DayDivider(ts) if ts == at(0, 0)), "the divider has the time of its first event");
    assert_eq!(rig.host.len(), 5);
}

// spec: EXT-164
#[test]
fn ext_164_a_new_message_is_an_append_and_a_new_day_brings_its_divider() {
    let mut rig = Rig::new();
    rig.reset(&[ev("$1", 0, 0)]);
    let diffs = rig.append(&[ev("$2", 0, 20)]);
    assert!(matches!(&diffs[..], [TimelineDiff::Append(items)] if ids_of(items) == ["$2"]), "same day: the event alone, {diffs:?}");
    let diffs = rig.append(&[ev("$3", 1, 0)]);
    assert!(matches!(&diffs[..], [TimelineDiff::Append(items)] if ids_of(items) == ["|", "$3"]), "a new day: its divider first, {diffs:?}");
    assert_eq!(ids_of(&rig.window.items), ["|", "$1", "$2", "|", "$3"]);
}

// spec: EXT-164
#[test]
fn ext_164_a_page_of_the_history_is_a_prepend_so_the_view_keeps_its_scroll() {
    let mut rig = Rig::new();
    rig.reset(&[ev("$5", 2, 0), ev("$6", 2, 5)]);
    // older events of an earlier day: the page and its divider go in front, nothing else changes
    let diffs = rig.prepend(&[ev("$3", 1, 0), ev("$4", 1, 9)]);
    assert!(matches!(&diffs[..], [TimelineDiff::Prepend(items)] if ids_of(items) == ["|", "$3", "$4"]), "{diffs:?}");
    assert_eq!(rig.window.prepends, 1);
    // older events of the same day as the first one: the old divider goes, the page brings its own
    let diffs = rig.prepend(&[ev("$1", 1, -100), ev("$2", 1, -50)]);
    assert!(matches!(&diffs[..], [TimelineDiff::Remove { index: 0 }, TimelineDiff::Prepend(items)] if ids_of(items) == ["|", "$1", "$2"]), "{diffs:?}");
    assert_eq!(ids_of(&rig.window.items), ["|", "$1", "$2", "$3", "$4", "|", "$5", "$6"]);
    // a page that ends in the day the list starts with takes that day's divider off first
    let mut rig = Rig::new();
    rig.reset(&[ev("$3", 1, 0), ev("$4", 1, 9)]);
    let diffs = rig.prepend(&[ev("$1", 1, -100), ev("$2", 1, -50)]);
    assert!(matches!(&diffs[..], [TimelineDiff::Remove { index: 0 }, TimelineDiff::Prepend(items)] if ids_of(items) == ["|", "$1", "$2"]), "{diffs:?}");
    assert_eq!(rig.window.prepends, 1, "the scroll is kept");
    assert_eq!(ids_of(&rig.window.items), ["|", "$1", "$2", "$3", "$4"]);
}

// spec: EXT-164
#[test]
fn ext_164_a_local_echo_that_gets_its_event_id_is_one_remove_and_one_insert_and_stays_where_it_was() {
    let mut rig = Rig::new();
    rig.reset(&[ev("$1", 0, 0), ev("$2", 0, 10)]);
    let mut echo = ev("txn-1", 0, 20);
    echo.own = true;
    echo.send = Some(crate::chat::SendState::Sending);
    rig.append(&[echo.clone()]);
    assert!(rig.window.event("txn-1").is_some_and(|e| e.send.is_some()));
    // a message of someone else arrives behind the echo, then the echo is confirmed with its event id
    rig.append(&[ev("$3", 0, 25)]);
    let mut sent = echo;
    sent.event_id = "$echo".into();
    sent.send = None;
    rig.adds.set(2, &wire(&sent)).unwrap();
    rig.remember(&[sent]);
    let diffs = rig.send();
    assert_eq!(ids_of(&rig.window.items), ["|", "$1", "$2", "$echo", "$3"], "the event id takes the place of the echo's");
    assert!(rig.window.event("txn-1").is_none() && rig.window.event("$echo").is_some_and(|e| e.send.is_none()));
    assert_eq!(diffs.len(), 1, "one edit of the window's list: the echo's place is set: {diffs:?}");
    assert!(matches!(&diffs[0], TimelineDiff::Set { index: 3, item: TimelineItem::Event(e) } if e.event_id == "$echo"));
    assert_eq!(rig.host.len(), 4, "the host keeps no event the list dropped");
}

// spec: EXT-164
#[test]
fn ext_164_an_edit_is_a_set_and_a_removed_event_takes_its_divider_when_the_day_is_empty() {
    let mut rig = Rig::new();
    rig.reset(&[ev("$1", 0, 0), ev("$2", 1, 0), ev("$3", 1, 10)]);
    let mut edited = ev("$3", 1, 10);
    edited.content = Content::Message(Message { kind: MsgKind::Text, body: "changed".into(), formatted: None, edited: true, attachment: None });
    rig.adds.set(2, &wire(&edited)).unwrap();
    rig.remember(&[edited]);
    let diffs = rig.send();
    assert!(matches!(&diffs[..], [TimelineDiff::Set { index: 4, .. }]), "{diffs:?}");
    // the only event of a day is removed: its divider goes with it
    rig.adds.remove(0).unwrap();
    let diffs = rig.send();
    assert_eq!(diffs, vec![TimelineDiff::Remove { index: 0 }, TimelineDiff::Remove { index: 0 }], "the divider and the event");
    assert_eq!(ids_of(&rig.window.items), ["|", "$2", "$3"]);
    // an event removed from the middle of a day
    rig.adds.remove(0).unwrap();
    rig.send();
    assert_eq!(ids_of(&rig.window.items), ["|", "$3"]);
}

// spec: EXT-164
#[test]
fn ext_164_the_window_list_is_the_add_on_list_with_dividers_after_any_run_of_batches() {
    // a fixed pseudo-random run (no clock, no thread): the same operations every time
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let mut rig = Rig::new();
    rig.reset(&[ev("e0", 0, 0)]);
    let mut serial = 1;
    let mut oldest = 0;
    let mut diffs_seen = 0;
    for _ in 0..300 {
        let len = rig.adds.ids().len();
        let fresh = |serial: &mut i64, day: i64, secs: i64| {
            *serial += 1;
            ev(&format!("e{serial}"), day, secs)
        };
        match next(7) {
            0 => {
                let e = fresh(&mut serial, next(6) as i64, next(1000) as i64);
                rig.remember(std::slice::from_ref(&e));
                rig.adds.append(&[wire(&e)]);
            }
            1 => {
                oldest -= 1;
                let page = [fresh(&mut serial, oldest, 0), fresh(&mut serial, oldest, 5)];
                rig.remember(&page);
                rig.adds.prepend(&page.iter().map(wire).collect::<Vec<_>>());
            }
            2 if len > 0 => {
                let at = next(len as u64) as usize;
                let e = fresh(&mut serial, next(6) as i64, next(1000) as i64);
                rig.remember(std::slice::from_ref(&e));
                rig.adds.insert(at, &wire(&e));
            }
            3 if len > 0 => {
                // the echo gets its event id, or an event is edited in place
                let at = next(len as u64) as usize;
                let id = rig.adds.ids()[at].clone();
                let mut e = rig.known[&id].clone();
                if next(2) == 0 {
                    serial += 1;
                    e.event_id = format!("e{serial}");
                } else {
                    e.reactions.clear();
                }
                rig.remember(std::slice::from_ref(&e));
                rig.adds.set(at, &wire(&e)).unwrap();
            }
            4 if len > 1 => {
                rig.adds.remove(next(len as u64) as usize).unwrap();
            }
            5 => {
                let n = next(4) as usize;
                let events: Vec<EventItem> = (0..n).map(|i| fresh(&mut serial, i as i64, i as i64)).collect();
                rig.known.clear();
                rig.remember(&events);
                rig.adds.reset(&events.iter().map(wire).collect::<Vec<_>>());
            }
            _ => {}
        }
        if !rig.adds.is_empty() {
            diffs_seen += rig.send().len();
        }
    }
    assert!(diffs_seen > 100, "the run did work: {diffs_seen}");
}

// spec: EXT-164
#[test]
fn ext_164_an_item_that_is_no_chat_event_or_is_not_placed_is_not_in_the_timeline() {
    let mut host = HostTimeline::default();
    let mut b = builder();
    b.reset(&[wire(&ev("$1", 0, 0))]);
    let mut batch = b.finish();
    // an upsert that no list edit placed, and an item of another family
    let mut stray = batch.upserts[0].clone();
    stray.id = "$stray".into();
    let mut other = batch.upserts[0].clone();
    other.id = "$other".into();
    other.family = shale_source_protocol::Family::Post;
    other.payload = None;
    batch.upserts.extend([stray, other]);
    host.apply(&batch);
    assert_eq!(host.ids(), ["$1"]);
    assert_eq!(host.len(), 1, "a conforming add-on places every id it upserts, and nothing else is shown or kept");
    assert_eq!(ids_of(host.shown()), ["|", "$1"]);
}

// spec: EXT-164
#[test]
fn ext_164_the_diff_of_two_lists_is_empty_when_they_are_the_same_and_counts_its_edits_otherwise() {
    let a = with_dividers([ev("$1", 0, 0), ev("$2", 0, 5)].iter());
    assert!(diff_items(&a, &a).is_empty());
    let b = with_dividers([ev("$1", 0, 0), ev("$2", 0, 5), ev("$3", 0, 9)].iter());
    assert_eq!(diff_items(&a, &b).len(), 1, "one append");
    let c = with_dividers([ev("$1", 0, 0), ev("$1b", 0, 2), ev("$2", 0, 5)].iter());
    assert!(matches!(&diff_items(&a, &c)[..], [TimelineDiff::Insert { index: 2, .. }]));
    // anything the first rules do not cover still ends up as the second list
    let (d, e) = (with_dividers([ev("$1", 0, 0), ev("$2", 1, 5)].iter()), with_dividers([ev("$9", 0, 0), ev("$8", 0, 1), ev("$7", 2, 5), ev("$6", 2, 9)].iter()));
    let mut window = TimelineState { items: d.clone(), ..TimelineState::default() };
    window.apply(diff_items(&d, &e));
    assert_eq!(window.items, e);
    let mut window = TimelineState { items: e.clone(), ..TimelineState::default() };
    window.apply(diff_items(&e, &d));
    assert_eq!(window.items, d);
}
