//! Where the chat notifications of an add-on wait for the source of their account (EXT-170, EXT-164, EXT-165): the host drains an add-on once per
//! frame (`app::wired`), and what is for the chat (the timeline batches, the room list and the other notices) is put here by account; the
//! [`ProtocolChatSource`](super::source::ProtocolChatSource) of the account takes it. One inbox per add-on id for the whole run, so a source that is
//! made again finds what waited.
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
/// Built for tests only until the window starts a source for an add-on's account (EXT-170, L4).
#[cfg(test)]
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
    /// Built for tests only until the window starts a source for an add-on's account (EXT-170, L4).
    #[cfg(test)]
    pub fn take(&self, account: &str) -> Taken {
        let mut queues = lock(&self.queues);
        let items = queues.waiting.get_mut(account).map(|q| q.drain(..).collect()).unwrap_or_default();
        Taken { items, overflowed: queues.overflowed.remove(account) }
    }

    /// The call of the window's waker when something is pushed.
    /// Built for tests only until the window starts a source for an add-on's account (EXT-170, L4).
    #[cfg(test)]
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
        Inbound::Notice(ChatNotification { account: account.into(), notice: ChatNotice::Queued { room: "!r:x".into() } })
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
        inbox.push(Inbound::Rooms(ChatRooms { account: "b".into(), reset: true, rooms: vec![] }));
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

    // spec: EXT-170
    #[test]
    fn ext_170_one_inbox_per_add_on_for_the_whole_run() {
        assert!(Arc::ptr_eq(&inbox_for("inbox-test-a"), &inbox_for("inbox-test-a")));
        assert!(!Arc::ptr_eq(&inbox_for("inbox-test-a"), &inbox_for("inbox-test-b")));
    }
}
