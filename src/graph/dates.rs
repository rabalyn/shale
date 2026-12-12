//! Which date the year rings go by (LINK-056): the day a note was created or the day its body was last changed. The choice is the view's
//! own (part of its look, so a pull and a push copy it and its file keeps it). The rings show the chosen day as the note's day: the places,
//! the filter's years and months and the month focus all read the one `GraphNode::day`, which the build fills from the chosen date.
//! Also here: when a save that only stamps a new `modified:` makes the graph again (only for the modified date, and after the typing settled).

use crate::panel_settle;
use std::time::Instant;

/// The date the year rings go by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateBy {
    /// the day the note was created (LINK-031)
    #[default]
    Created,
    /// the day the note's body was last changed (LINK-056)
    Modified,
}

impl DateBy {
    pub const ALL: [DateBy; 2] = [DateBy::Created, DateBy::Modified];

    /// The name a view's file keeps it by; the default has none (`""`).
    pub fn name(self) -> &'static str {
        match self {
            DateBy::Created => "",
            DateBy::Modified => "modified",
        }
    }

    /// The date a name in a file stands for; a name this version does not know is the default.
    pub fn from_name(name: &str) -> DateBy {
        DateBy::ALL.into_iter().find(|d| d.name() == name).unwrap_or_default()
    }

    /// The words the menus show.
    pub fn label(self) -> &'static str {
        match self {
            DateBy::Created => "Created",
            DateBy::Modified => "Modified",
        }
    }
}

/// The heading of the switch in the toolbar and in the right-click menu, and its tip. All the visible texts of the switch are here.
pub(super) const RINGS_BY: &str = "Rings by";
pub(super) const RINGS_BY_TIP: &str = "Which date the rings go by: the day a note was created, or the day it was last changed. The years, the months and the month you focus on follow it.";

/// What [`Watch::poll`] says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Poll {
    /// nothing changed since the graph was built
    Idle,
    /// something changed, but the typing has not settled: look again at this time
    Wait(Instant),
    /// make the graph again now
    Rebuild,
}

/// Watches how often saves gave a `modified:` another value (`Vault::modified_edits`) while the rings go by the modified date. Such a save
/// moves no `index_epoch`, so the graph would not see it; the watch makes the graph again for it, but at the pace of the panels
/// (`panel_settle::due`): [`panel_settle::REST`] after the last one, never less than [`panel_settle::GAP`] after the last rebuild.
#[derive(Debug, Default)]
pub(super) struct Watch {
    /// the count the graph was built with
    built: u64,
    /// the count seen last, when a change is waiting: since when, and when the count last moved
    pending: Option<(u64, Instant, Instant)>,
    /// when the graph was made last
    updated: Option<Instant>,
}

impl Watch {
    /// The graph was made (for whatever reason) with the count `seen`.
    pub fn built(&mut self, seen: u64, now: Instant) {
        self.built = seen;
        self.pending = None;
        self.updated = Some(now);
    }

    /// Look at the count `seen` at `now`: nothing to do, a time to look again, or a rebuild.
    pub fn poll(&mut self, seen: u64, now: Instant) -> Poll {
        if seen == self.built {
            self.pending = None;
            return Poll::Idle;
        }
        let (since, last) = match self.pending {
            Some((count, since, last)) => (since, if count == seen { last } else { now }),
            None => (now, now),
        };
        self.pending = Some((seen, since, last));
        let due = panel_settle::due(since, last, self.updated);
        if now >= due {
            Poll::Rebuild
        } else {
            Poll::Wait(due)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    // spec: LINK-056
    #[test]
    fn link_056_the_date_names_round_trip_and_an_unknown_one_is_the_default() {
        assert_eq!(DateBy::from_name(DateBy::Modified.name()), DateBy::Modified);
        assert_eq!(DateBy::from_name(""), DateBy::Created);
        assert_eq!(DateBy::from_name("accessed"), DateBy::Created);
        assert_ne!(DateBy::Created.label(), DateBy::Modified.label());
    }

    // spec: LINK-056
    #[test]
    fn link_056_a_changed_modified_waits_for_the_typing_to_settle_and_then_makes_the_graph_once() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        assert_eq!(w.poll(0, t0), Poll::Idle, "nothing changed");
        assert_eq!(w.poll(1, t0), Poll::Wait(t0 + panel_settle::REST), "a save: 0.3 s of quiet first");
        assert_eq!(w.poll(1, t0 + ms(100)), Poll::Wait(t0 + panel_settle::REST), "looking again moves nothing");
        assert_eq!(w.poll(2, t0 + ms(200)), Poll::Wait(t0 + ms(200) + panel_settle::REST), "another save: the quiet starts again");
        assert_eq!(w.poll(3, t0 + ms(450)), Poll::Wait(t0 + panel_settle::GAP), "but the first one is waited for 0.5 s at most");
        assert_eq!(w.poll(3, t0 + ms(500)), Poll::Rebuild);
        w.built(3, t0 + ms(500));
        assert_eq!(w.poll(3, t0 + ms(600)), Poll::Idle, "once: the count is the one built");
        // the next save is not made sooner than 0.5 s after the last rebuild
        assert_eq!(w.poll(4, t0 + ms(600)), Poll::Wait(t0 + ms(1_000)));
        assert_eq!(w.poll(4, t0 + ms(1_000)), Poll::Rebuild);
    }
}
