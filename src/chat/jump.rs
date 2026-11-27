//! A search hit opens its room scrolled to the message (CHAT-419): the request waits here until
//! the message is in the timeline, asking for older pages when it is not, then the view scrolls to
//! it and highlights it.

use super::state::ChatState;
use super::{ChatRef, Pagination, TimelineId, TimelineItem};

/// How many pages of older messages a jump asks for before it gives up.
pub const MAX_PAGES: u32 = 20;

/// A message to bring into view: in the room's timeline, or in the thread's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump {
    pub account: String,
    pub id: TimelineId,
    pub event: String,
    /// pages of older messages asked for so far
    pub pages: u32,
}

impl ChatState {
    /// Show `event` of `chat`: the room's timeline is started, and for a message of a thread the
    /// thread is opened beside the room and is the timeline that scrolls. The view does the rest
    /// (`resolve_jumps`, every poll).
    pub fn jump_to(&mut self, chat: &ChatRef, event: &str, thread: Option<&str>) {
        self.open_room(&chat.account, &chat.room);
        let id = match thread {
            Some(root) => {
                self.open_thread(&chat.account, &chat.room, root);
                TimelineId::thread(&chat.room, root)
            }
            None => TimelineId::room(&chat.room),
        };
        self.jumps.retain(|j| !(j.account == chat.account && j.id == id));
        self.jumps.push(Jump { account: chat.account.clone(), id, event: event.into(), pages: 0 });
    }

    /// Move the waiting jumps on: found → scroll and highlight; not there → one more page; the
    /// start reached or too many pages → say so and stop.
    pub(crate) fn resolve_jumps(&mut self) {
        let mut waiting = vec![];
        for mut j in std::mem::take(&mut self.jumps) {
            let Some(a) = self.accounts.iter().find(|a| a.entry.id == j.account) else { continue };
            // (a timeline that was closed, a thread that was closed again: nothing to wait for)
            let Some(tl) = a.timelines.get(&j.id) else { continue };
            if !tl.loaded {
                waiting.push(j);
                continue;
            }
            if tl.items.iter().any(|i| matches!(i, TimelineItem::Event(e) if e.event_id == j.event)) {
                self.view.show_event(&j.account, &j.id, &j.event);
                continue;
            }
            match tl.pagination {
                Pagination::Loading => waiting.push(j),
                Pagination::Idle if j.pages < MAX_PAGES => {
                    j.pages += 1;
                    self.paginate(&j.account, &j.id);
                    waiting.push(j);
                }
                Pagination::Idle | Pagination::Done => self.messages.push("The message is not loaded: it is further back than this window looks.".into()),
            }
        }
        self.jumps = waiting;
    }
}

/// How strong the highlight of a message is, `seconds` after it was first drawn: full for a moment,
/// then fading out.
pub fn highlight_strength(seconds: f64) -> f32 {
    const HOLD: f64 = 1.0;
    const FADE: f64 = 2.0;
    if seconds <= HOLD {
        1.0
    } else {
        (1.0 - (seconds - HOLD) / FADE).clamp(0.0, 1.0) as f32
    }
}
