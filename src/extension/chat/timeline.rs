//! The timeline the host builds from the batches of an add-on (EXT-164, EXT-161, EXT-170): the add-on sends a `changes` batch per timeline whose list
//! edits keep the host's ordered ids the same as its own, with **stable ids** (a local echo that gets its event id is one remove and one insert in the
//! same batch); the host keeps the events of the timeline in memory (never a file, EXT-177), makes the **day dividers** from `ts` and hands the window the
//! positional diffs its reducer ([`TimelineState::apply`](crate::chat::timeline::TimelineState::apply)) takes. The add-on sends no divider and no list
//! position of a divider.
//!
//! A batch that is not a reset is turned into the **fewest** edits of the window's list that make it what it should be: items put at the start are a
//! `Prepend` (the view keeps the scroll where it was, as for a page of the history), items put at the end are an `Append`, and only what differs in
//! between is set, inserted or removed. The work is counted by the items compared, never timed.

use crate::chat::{EventItem, TimelineDiff, TimelineItem};
use crate::extension::chat::map::event_item;
use shale_source_protocol::{apply_order, Changes, ChatEvent};
use std::collections::{HashMap, HashSet};

/// The items of a window's list for these events in order: a divider, with the time of the event, before the first event of each local day.
pub fn with_dividers<'a>(events: impl Iterator<Item = &'a EventItem>) -> Vec<TimelineItem> {
    let mut out = Vec::new();
    let mut day = None;
    for e in events {
        let d = crate::time::utc_to_local(e.ts).0;
        if day != Some(d) {
            out.push(TimelineItem::DayDivider(e.ts));
            day = Some(d);
        }
        out.push(TimelineItem::Event(Box::new(e.clone())));
    }
    out
}

fn is_divider(item: &TimelineItem) -> bool {
    matches!(item, TimelineItem::DayDivider(_))
}

/// The edits that take the list `old` to the list `new`, in the order the reducer applies them (see the top of this file).
pub fn diff_items(old: &[TimelineItem], new: &[TimelineItem]) -> Vec<TimelineDiff> {
    if old == new {
        return Vec::new();
    }
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..].iter().rev().zip(new[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old_mid, new_mid) = (&old[prefix..old.len() - suffix], &new[prefix..new.len() - suffix]);
    let mut out = Vec::new();
    // items at the start of a list that goes on as it was: a page of the history. The divider that stood before the old first event may be replaced by the
    // page's own, so it is taken away first.
    let only_a_divider = old_mid.len() == 1 && is_divider(&old_mid[0]);
    if prefix == 0 && suffix > 0 && !new_mid.is_empty() && (old_mid.is_empty() || only_a_divider) {
        if only_a_divider {
            out.push(TimelineDiff::Remove { index: 0 });
        }
        out.push(TimelineDiff::Prepend(new_mid.to_vec()));
        return out;
    }
    let common = old_mid.len().min(new_mid.len());
    for (i, (was, now)) in old_mid.iter().zip(new_mid).enumerate() {
        if was != now {
            out.push(TimelineDiff::Set { index: prefix + i, item: now.clone() });
        }
    }
    if new_mid.len() > common {
        if suffix == 0 {
            out.push(TimelineDiff::Append(new_mid[common..].to_vec()));
        } else {
            out.extend(new_mid[common..].iter().enumerate().map(|(j, item)| TimelineDiff::Insert { index: prefix + common + j, item: item.clone() }));
        }
    }
    out.extend((common..old_mid.len()).map(|_| TimelineDiff::Remove { index: prefix + common }));
    out
}

/// One open timeline of an account: the ordered ids the add-on keeps the host's list to, and the events.
#[derive(Default)]
pub struct HostTimeline {
    order: Vec<String>,
    events: HashMap<String, EventItem>,
    /// What the window's list holds now, to take the next one from.
    shown: Vec<TimelineItem>,
    /// The first `Reset` was sent: the window's timeline is "here" (an empty one is not the same as one that has not arrived).
    reset_sent: bool,
}

impl HostTimeline {
    /// Applies a checked batch (`check_timeline_changes`) and says what the window's list does. A batch for a list that was never reset is a reset.
    pub fn apply(&mut self, changes: &Changes) -> Vec<TimelineDiff> {
        if changes.reset {
            self.events.clear();
        }
        for item in &changes.upserts {
            if let Some(event) = ChatEvent::from_item(item) {
                self.events.insert(item.id.clone(), event_item(&event));
            }
        }
        apply_order(&mut self.order, changes);
        // what no list edit placed is not in the timeline (a conforming add-on places every id it upserts)
        let placed: HashSet<&String> = self.order.iter().collect();
        self.events.retain(|id, _| placed.contains(id));
        let items = with_dividers(self.order.iter().filter_map(|id| self.events.get(id)));
        let diffs = if changes.reset || !self.reset_sent { vec![TimelineDiff::Reset(items.clone())] } else { diff_items(&self.shown, &items) };
        self.reset_sent = true;
        self.shown = items;
        diffs
    }

    /// The window's list as it is now.
    #[cfg(test)]
    pub fn shown(&self) -> &[TimelineItem] {
        &self.shown
    }

    /// The ids in the order of the list.
    #[cfg(test)]
    pub fn ids(&self) -> &[String] {
        &self.order
    }

    /// How many events the host holds for this timeline.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.events.len()
    }
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
