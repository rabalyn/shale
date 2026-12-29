//! Where the chat notifications of an add-on wait for the source of their account (EXT-170, EXT-164, EXT-165): the host drains an add-on once per
//! frame (`app::wired`), and what is for the chat (the timeline batches, the room list and the other notices) is put here by account; the
//! [`ProtocolChatSource`](super::source::ProtocolChatSource) of the account takes it. One inbox per add-on id for the whole run, so a source that is
//! made again finds what waited.
//!
//! The inbox also numbers the connections (#1532, EXT-308): a source takes a new number each time it sends `account/open` (the first time, and again after the add-on
//! stopped), puts it on its commands, and the add-on returns it on the outcome of a command. A number is used once in a run. The queue is by account id and outlives a
//! source and a process, so a notice of an older connection may reach a newer one; the number tells it apart ([`ChatInbox::is_late`], the one place that decides).
//!
//! The queue of an account is **bounded**: a flood from an add-on never fills the memory, and what is dropped is counted, so the source asks for its
//! timelines again (a batch that is missing would leave its list wrong).

use crate::chat::Waker;
use shale_source_protocol::{Changes, ChatNotification, ChatRooms};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The most notifications that wait for one account; more are dropped and the source is told.
pub const MAX_WAITING: usize = 20_000;

/// One notification for the chat, checked (`check::check`).
#[derive(Debug, Clone, PartialEq)]
pub enum Inbound {
    /// A batch for a timeline (EXT-164).
    Timeline(Changes),
    /// The room list (EXT-163).
    Rooms(ChatRooms),
    /// Everything else (EXT-165).
    Notice(ChatNotification),
}

impl Inbound {
    /// The account it is for.
    pub fn account(&self) -> &str {
        match self {
            Inbound::Timeline(c) => &c.account,
            Inbound::Rooms(r) => &r.account,
            Inbound::Notice(n) => &n.account,
        }
    }
}

/// What [`ChatInbox::take`] hands out.
#[derive(Debug, Default, PartialEq)]
pub struct Taken {
    pub items: Vec<Inbound>,
    /// Something was dropped since the last take: the source's lists may be wrong, it asks for them again.
    pub overflowed: bool,
}

#[derive(Default)]
struct Queues {
    waiting: HashMap<String, VecDeque<Inbound>>,
    overflowed: HashSet<String>,
    /// the last connection number given
    last: u64,
    /// how many numbers each account has taken in this run
    connections: HashMap<String, u64>,
    /// the number of the latest connection of each account that is not over
    live: HashMap<String, u64>,
}

/// The chat notifications of one add-on, by account.
#[derive(Default)]
pub struct ChatInbox {
    queues: Mutex<Queues>,
    wake: Mutex<Option<Waker>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl ChatInbox {
    /// Puts a notification in the queue of its account and wakes the window, so that the source is polled again.
    pub fn push(&self, item: Inbound) {
        {
            let mut queues = lock(&self.queues);
            let account = item.account().to_string();
            let full = queues.waiting.get(&account).is_some_and(|q| q.len() >= MAX_WAITING);
            if full {
                queues.overflowed.insert(account);
                return;
            }
            queues.waiting.entry(account).or_default().push_back(item);
        }
        if let Some(wake) = lock(&self.wake).as_ref() {
            wake();
        }
    }

    /// What waits for `account`, in the order it came.
    pub fn take(&self, account: &str) -> Taken {
        let mut queues = lock(&self.queues);
        let items = queues.waiting.get_mut(account).map(|q| q.drain(..).collect()).unwrap_or_default();
        Taken { items, overflowed: queues.overflowed.remove(account) }
    }

    /// A connection of `account` is opened: its new number, never 0 and never given twice in this run.
    pub fn connect(&self, account: &str) -> u64 {
        let mut queues = lock(&self.queues);
        queues.last += 1;
        *queues.connections.entry(account.to_string()).or_default() += 1;
        let number = queues.last;
        queues.live.insert(account.to_string(), number);
        number
    }

    /// The latest connection of `account` is over (the add-on stopped, or a new open follows): a notice without a number is in doubt from now on.
    pub fn over(&self, account: &str) {
        lock(&self.queues).live.remove(account);
    }

    /// Is the outcome notice of `account` with this number (none: the add-on returned none) not of the connection `current` (0: none opened yet)? The one rule (#1532):
    /// a notice is the connection's own only when the account's **live** connection is `current` and the notice carries that number, or carries none and the account had
    /// exactly one connection in this run (an add-on that does not return the number: in doubt otherwise, as it was before the number for one connection). Everything else is
    /// late: another or an unknown number, any notice after the connection is over (the source keeps its number until its next open, but a notice of the process that just
    /// died is not a confirmation of what the source only holds), and any notice for `current` 0. Decided by the orchestrator, owner to confirm (#1532). The count is the
    /// inbox's, by account id, and is never set back in a run.
    pub fn is_late(&self, account: &str, notice: Option<u64>, current: u64) -> bool {
        let queues = lock(&self.queues);
        let live = queues.live.get(account) == Some(&current);
        match notice {
            Some(number) => !(live && number == current),
            None => !(live && queues.connections.get(account) == Some(&1)),
        }
    }

    /// The call of the window's waker when something is pushed.
    pub fn set_waker(&self, wake: Waker) {
        *lock(&self.wake) = Some(wake);
    }
}

/// The inbox of add-on `addon`: one for the whole run.
pub fn inbox_for(addon: &str) -> Arc<ChatInbox> {
    static INBOXES: OnceLock<Mutex<HashMap<String, Arc<ChatInbox>>>> = OnceLock::new();
    Arc::clone(lock(INBOXES.get_or_init(Default::default)).entry(addon.to_string()).or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use shale_source_protocol::{ChatNotice, ChatRooms};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn notice(account: &str) -> Inbound {
        Inbound::Notice(ChatNotification { account: account.into(), notice: ChatNotice::Queued { room: "!r:x".into() }, connection: None, send_id: None })
    }

    // spec: EXT-170, CHAT-156
    #[test]
    fn ext_170_the_notifications_wait_by_account_in_order_and_wake_the_window() {
        let inbox = ChatInbox::default();
        let woken = Arc::new(AtomicUsize::new(0));
        let w = Arc::clone(&woken);
        inbox.set_waker(Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }));
        inbox.push(notice("a"));
        inbox.push(Inbound::Rooms(ChatRooms { account: "b".into(), reset: true, rooms: vec![], part: None }));
        inbox.push(notice("a"));
        assert_eq!(woken.load(Ordering::SeqCst), 3, "one wake for each");
        let a = inbox.take("a");
        assert_eq!((a.items.len(), a.overflowed), (2, false));
        assert!(matches!(&a.items[0], Inbound::Notice(n) if n.account == "a"));
        assert_eq!(inbox.take("a"), Taken::default(), "taken once");
        assert_eq!(inbox.take("b").items.len(), 1);
    }

    // spec: EXT-170
    #[test]
    fn ext_170_a_flood_is_bounded_and_the_source_is_told_that_something_was_dropped() {
        let inbox = ChatInbox::default();
        for _ in 0..MAX_WAITING + 5 {
            inbox.push(notice("a"));
        }
        inbox.push(notice("other"));
        let a = inbox.take("a");
        assert_eq!((a.items.len(), a.overflowed), (MAX_WAITING, true));
        assert!(!inbox.take("a").overflowed, "told once");
        assert_eq!(inbox.take("other"), Taken { items: vec![notice("other")], overflowed: false }, "another account is not touched");
    }

    // spec: EXT-308, #1532
    #[test]
    fn ext_308_a_number_is_given_once_and_a_notice_without_one_counts_only_for_the_one_live_connection() {
        let inbox = ChatInbox::default();
        let first = inbox.connect("a");
        // to fail: return `false` for `None` in `is_late` (the one live connection is no longer the only one that counts)
        assert!(!inbox.is_late("a", None, first), "one connection, no number: its own, as before");
        assert!(!inbox.is_late("a", Some(first), first));
        inbox.over("a");
        assert!(inbox.is_late("a", None, first), "the only connection is over: in doubt");
        // to fail: drop the `live &&` of the `Some` arm of `is_late` (a notice of the process that just died is taken for the own of the source that still has its number)
        assert!(inbox.is_late("a", Some(first), first), "a connection that is over confirms nothing, though the source still has its number");
        let second = inbox.connect("a");
        let other = inbox.connect("b");
        assert!(first != second && second != other && [first, second, other].iter().all(|n| *n != 0));
        // to fail: count only the connections of the live source (a count that is set back)
        assert!(inbox.is_late("a", None, second), "the second connection of the account: in doubt, also for its own");
        assert!(!inbox.is_late("b", None, other), "another account counts for itself");
        assert!(inbox.is_late("a", Some(first), second), "another number");
        assert!(inbox.is_late("a", Some(9999), second), "a number never given out");
        assert!(inbox.is_late("a", Some(second), 0), "no connection opened yet by the source that asks");
        // to fail: drop the `== Some(&current)` of the `None` rule (a new source that is not open yet, `current` 0, takes the old connection's late notice for its own)
        let lone = ChatInbox::default();
        let only = lone.connect("a");
        assert!(lone.is_late("a", None, 0) && !lone.is_late("a", None, only));
    }

    // spec: EXT-170
    #[test]
    fn ext_170_one_inbox_per_add_on_for_the_whole_run() {
        assert!(Arc::ptr_eq(&inbox_for("inbox-test-a"), &inbox_for("inbox-test-a")));
        assert!(!Arc::ptr_eq(&inbox_for("inbox-test-a"), &inbox_for("inbox-test-b")));
    }
}
