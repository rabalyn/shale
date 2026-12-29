//! What a look at an add-on's folder means (EXT-493): the reactions, over time. The clock is the caller's.

use super::scan::Seen;
use crate::data_usage::human_bytes;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

/// How long an unknown file may be there before it counts: a temporary file is gone by then.
pub(super) const GRACE: Duration = Duration::from_secs(10);
/// The files that appear while the add-on runs, nobody declared and that stay, before it is stopped.
const UNKNOWN_STOPS: usize = 3;
/// Less than this free on the disk is nearly full.
const NEARLY_FULL: u64 = 512 << 20;
/// "Far beyond the limit in a short time": twice the limit, and grown by the limit within this time.
const SHORT: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The person is told; the add-on goes on.
    Tell(String),
    /// The add-on is stopped.
    Stop(String),
}

pub(super) struct Judge {
    name: String,
    limit: u64,
    /// [`GRACE`]; a test may take a shorter one.
    pub(super) grace: Duration,
    /// Unknown files that are waiting out the grace time, with when they were first seen.
    waiting: BTreeMap<String, Duration>,
    /// Unknown files the person was told of.
    told: BTreeSet<String>,
    /// The unknown files of the first look: they were there before this run.
    before: Option<BTreeSet<String>>,
    added: usize,
    told_size: bool,
    sizes: VecDeque<(Duration, u64)>,
}

impl Judge {
    /// `name` is the add-on's, `limit` the `max_size` of its manifest.
    pub(super) fn new(name: &str, limit: u64) -> Judge {
        Judge { name: name.into(), limit, grace: GRACE, waiting: BTreeMap::new(), told: BTreeSet::new(), before: None, added: 0, told_size: false, sizes: VecDeque::new() }
    }

    /// Whether a file waits out the grace time, so that another look is due without a change.
    pub(super) fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// The reactions to what was `seen` at `now`, with `free` bytes left on the disk (none: not known).
    pub(super) fn judge(&mut self, seen: &Seen, free: Option<u64>, now: Duration) -> Vec<Verdict> {
        if let Some(why) = &seen.harm {
            return vec![self.stop(why)];
        }
        if free.is_some_and(|f| f < NEARLY_FULL) {
            return vec![self.stop("the disk is nearly full")];
        }
        if self.ran_away(seen.size, now) {
            return vec![self.stop(&format!("its files grew to {}, far beyond the {} it asked for", human_bytes(seen.size), human_bytes(self.limit)))];
        }
        let mut verdicts = Vec::new();
        if seen.size > self.limit && !self.told_size {
            self.told_size = true;
            verdicts.push(Verdict::Tell(format!("The files of {} take {}, more than the {} it asked for. It goes on running.", self.name, human_bytes(seen.size), human_bytes(self.limit))));
        }
        self.unknown(seen, now, &mut verdicts);
        verdicts
    }

    fn stop(&self, why: &str) -> Verdict {
        let why: String = why.chars().map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect();
        Verdict::Stop(format!("{} was stopped because {why}. Nothing was deleted or moved. Start it again when that is put right.", self.name))
    }

    fn ran_away(&mut self, size: u64, now: Duration) -> bool {
        while self.sizes.front().is_some_and(|(at, _)| now.saturating_sub(*at) > SHORT) {
            self.sizes.pop_front();
        }
        let least = self.sizes.iter().map(|(_, s)| *s).min().unwrap_or(size);
        self.sizes.push_back((now, size));
        size > self.limit.saturating_mul(2) && size - least.min(size) > self.limit
    }

    fn unknown(&mut self, seen: &Seen, now: Duration, verdicts: &mut Vec<Verdict>) {
        let before = self.before.get_or_insert_with(|| seen.unknown.clone());
        self.waiting.retain(|name, _| seen.unknown.contains(name));
        for name in &seen.unknown {
            if self.told.contains(name) || now.saturating_sub(*self.waiting.entry(name.clone()).or_insert(now)) < self.grace {
                continue;
            }
            self.added += usize::from(!before.contains(name));
            self.told.insert(name.clone());
            let shown: String = name.chars().map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect();
            tracing::warn!(extension = %self.name, "keeps a file it did not declare: {shown}");
            verdicts.push(Verdict::Tell(format!("{} keeps a file it did not declare: {shown}. It goes on running.", self.name)));
        }
        self.waiting.retain(|name, _| !self.told.contains(name));
        if self.added >= UNKNOWN_STOPS {
            verdicts.push(self.stop("it goes on adding files it did not declare"));
        }
    }
}
