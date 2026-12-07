//! The items of one timeline and the reducer that applies the source's diffs to them (CHAT-102).

use super::{Pagination, TimelineDiff, TimelineItem};

#[derive(Clone, Debug, Default)]
pub struct TimelineState {
    pub items: Vec<TimelineItem>,
    pub pagination: Pagination,
    /// the first `Reset` has arrived (a timeline that is empty is not the same as "not here yet")
    pub loaded: bool,
    /// how many times older items were put in front: the view keeps the scroll where it was
    pub prepends: u32,
}

impl TimelineState {
    /// Apply diffs in order. A position past the end is a source's mistake: an insert goes to the
    /// end, a change or removal there is ignored.
    pub fn apply(&mut self, diffs: Vec<TimelineDiff>) {
        for d in diffs {
            match d {
                TimelineDiff::Reset(items) => {
                    self.items = items;
                    self.loaded = true;
                }
                TimelineDiff::Append(mut items) => self.items.append(&mut items),
                TimelineDiff::Prepend(mut items) => {
                    if !items.is_empty() {
                        items.append(&mut self.items);
                        self.items = items;
                        self.prepends += 1;
                    }
                }
                TimelineDiff::Insert { index, item } => self.items.insert(index.min(self.items.len()), item),
                TimelineDiff::Set { index, item } => {
                    if let Some(x) = self.items.get_mut(index) {
                        *x = item;
                    }
                }
                TimelineDiff::Remove { index } => {
                    if index < self.items.len() {
                        self.items.remove(index);
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub fn event(&self, event_id: &str) -> Option<&super::EventItem> {
        self.items.iter().find_map(|i| match i {
            TimelineItem::Event(e) if e.event_id == event_id => Some(&**e),
            _ => None,
        })
    }

    /// The events, without the dividers.
    #[cfg(test)]
    pub fn events(&self) -> impl Iterator<Item = &super::EventItem> {
        self.items.iter().filter_map(|i| match i {
            TimelineItem::Event(e) => Some(&**e),
            TimelineItem::DayDivider(_) => None,
        })
    }
}

#[cfg(test)]
pub(crate) fn text_event(id: &str, ts: i64, body: &str) -> TimelineItem {
    use crate::chat::{Content, EventItem, Message, MsgKind, Sender};
    TimelineItem::Event(Box::new(EventItem {
        event_id: id.into(),
        room_id: "!r:x".into(),
        sender: Sender { user_id: "@ben:x".into(), name: "Ben".into(), avatar: None },
        ts,
        own: false,
        content: Content::Message(Message { kind: MsgKind::Text, body: body.into(), formatted: None, edited: false, attachment: None }),
        reactions: vec![],
        in_reply_to: None,
        thread_root: None,
        thread: None,
        shield: crate::chat::Shield::Sound,
        send: None,
        change: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(t: &TimelineState) -> Vec<String> {
        t.items
            .iter()
            .map(|i| match i {
                TimelineItem::Event(e) => e.event_id.clone(),
                TimelineItem::DayDivider(d) => format!("day{d}"),
            })
            .collect()
    }

    // spec: CHAT-102
    #[test]
    fn diffs_reset_append_prepend_insert_set_and_remove() {
        let mut t = TimelineState::default();
        assert!(!t.loaded);
        t.apply(vec![TimelineDiff::Reset(vec![text_event("$2", 20, "two")]), TimelineDiff::Append(vec![text_event("$3", 30, "three")])]);
        assert!(t.loaded);
        t.apply(vec![TimelineDiff::Prepend(vec![TimelineItem::DayDivider(0), text_event("$1", 10, "one")])]);
        assert_eq!(ids(&t), ["day0", "$1", "$2", "$3"]);
        assert_eq!(t.prepends, 1);
        t.apply(vec![TimelineDiff::Prepend(vec![])]);
        assert_eq!(t.prepends, 1, "an empty page is not a prepend");
        t.apply(vec![TimelineDiff::Insert { index: 2, item: text_event("$1b", 15, "between") }, TimelineDiff::Set { index: 3, item: text_event("$2", 20, "two, edited") }, TimelineDiff::Remove { index: 0 }]);
        assert_eq!(ids(&t), ["$1", "$1b", "$2", "$3"]);
        assert!(matches!(&t.event("$2").unwrap().content, super::super::Content::Message(m) if m.body == "two, edited"));
        assert_eq!(t.events().count(), 4);
        t.apply(vec![TimelineDiff::Reset(vec![])]);
        assert!(t.items.is_empty() && t.loaded);
    }

    // spec: CHAT-102
    #[test]
    fn a_position_past_the_end_does_no_harm() {
        let mut t = TimelineState::default();
        t.apply(vec![TimelineDiff::Insert { index: 9, item: text_event("$1", 1, "a") }, TimelineDiff::Set { index: 9, item: text_event("$x", 1, "b") }, TimelineDiff::Remove { index: 9 }]);
        assert_eq!(ids(&t), ["$1"]);
        assert!(t.event("$nothing").is_none());
    }
}
