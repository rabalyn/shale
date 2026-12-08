//! When the panels that read the open note's text look at it again (PERF-060 to PERF-065, #1104,
//! ADR-0066 step 5). Typing changes the text at every key; the outline, the list of links, the
//! counts of the status bar, the open note's tasks and the local graph would read it again at every
//! key. They work from **what settled** instead: a copy of the text and a number (`epoch`) that
//! moves when the panels may look at the note again. This is the one place that says when, as one
//! function ([`due`]); no panel has a timer of its own.
//!
//! - **Typing waits.** Keys typed into the open note only make an update *pending*. It is due
//!   [`REST`] (0.3 s) after the last key, and never less than [`GAP`] (0.5 s: at most two a second)
//!   after the one before, however long the typing goes on. The wake is a due time of the
//!   scheduler (`scheduler::Scheduler`), so the last change always shows without any further input,
//!   and a settled window asks for nothing.
//! - **Everything else is at once**: another note (tab, pane), another vault, any change of the
//!   vault that is not a key or a save of the open note (an outside change, a rename, a new note),
//!   and a click or a key of a shortcut or of no text field (the frame after it, so that the
//!   click lands on the entry the person saw, see `outline_follow::refind`).
//! - **The text is copied once per update**, not per key, and not at all when it is the one kept.
//!   What the panels draw is made from that copy and kept per `epoch` (`vault_cache`,
//!   `outline_follow`); between updates they read no new text.

use crate::vault::Vault;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The quiet after the last key that the panels wait for.
pub const REST: Duration = Duration::from_millis(300);

/// The least time between two updates, and the most a key waits for one while the typing goes on: two a second at most.
pub const GAP: Duration = Duration::from_millis(500);

/// When an update is due: [`REST`] after `last_key`, but not later than [`GAP`] after the first key (`since`) that is waiting, and not
/// earlier than [`GAP`] after `updated`, the last one. The one rule of the panels' pace.
pub fn due(since: Instant, last_key: Instant, updated: Option<Instant>) -> Instant {
    let quiet = (last_key + REST).min(since + GAP);
    updated.map_or(quiet, |u| quiet.max(u + GAP))
}

/// What a frame knows of the vault, for the note it shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VaultState {
    pub uid: u64,
    /// moves at every change of the vault, also at a key of the open note
    pub generation: u64,
    /// stays while only the text and the times of the open note change (`Vault::generation_without`)
    pub without: u64,
    /// `Vault::index_epoch`
    pub index_epoch: u64,
}

impl VaultState {
    pub fn of(v: &Vault, rel: &Path) -> VaultState {
        VaultState { uid: v.uid, generation: v.generation, without: v.generation_without(rel), index_epoch: v.index_epoch() }
    }
}

/// What a frame hands to [`Settle::tick`].
pub struct Frame<'a> {
    pub now: Instant,
    /// the open note, none for a view or a drawing
    pub rel: Option<&'a Path>,
    pub vault: Option<VaultState>,
    /// the text of the open note, read only when an update is made
    pub live: Option<&'a str>,
    /// a click is going on (a button pressed, down or released in this frame), or a key that is not typing was pressed: the
    /// panels are drawn as they were until the frame after it, so that the click lands on what the person saw (PERF-063)
    pub pressed: bool,
}

/// Keys typed that no panel has looked at yet.
#[derive(Clone, Copy)]
struct Pending {
    since: Instant,
    last_key: Instant,
}

/// How the lines of the live text map to the lines of the settled one (the lines between `at` and the end of the changed lines).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct LineShift {
    at: usize,
    old_lines: usize,
    new_lines: usize,
}

impl LineShift {
    fn between(settled: &str, live: &str) -> Option<LineShift> {
        let span = crate::markdown::line_edit::Span::between(settled, live)?;
        let lines = |s: &str| s.bytes().filter(|b| *b == b'\n').count();
        Some(LineShift { at: crate::markdown::line_index::line_of(live, span.start), old_lines: lines(&settled[span.start..span.old_end]) + 1, new_lines: lines(&live[span.start..span.new_end]) + 1 })
    }

    /// The line of the live text that `line` of the settled one is (the other way of [`LineShift::settled`]).
    fn live(self, line: usize) -> usize {
        if line < self.at {
            line
        } else if line >= self.at + self.old_lines {
            line + self.new_lines - self.old_lines
        } else {
            self.at + (line - self.at).min(self.new_lines - 1)
        }
    }

    /// The line of the settled text that `line` of the live one is: the same line before the change, the same distance from the end
    /// after it, and inside the changed lines the one at the same place (or the last of them).
    fn settled(self, line: usize) -> usize {
        if line < self.at {
            line
        } else if line >= self.at + self.new_lines {
            line + self.old_lines - self.new_lines
        } else {
            self.at + (line - self.at).min(self.old_lines - 1)
        }
    }
}

/// What the panels work from, for the open note.
#[derive(Default)]
pub struct Settle {
    rel: Option<PathBuf>,
    text: Option<Arc<str>>,
    epoch: u64,
    index_epoch: u64,
    /// the vault and its state without the open note's own changes, when the last update was made
    seen: Option<(u64, u64)>,
    /// the vault's `generation` and the length of the live text when a frame last looked: a key (or any other writer) moved one
    looked: (u64, usize),
    pending: Option<Pending>,
    updated: Option<Instant>,
    /// a click or a key was seen in the last frame: the next frame updates what is pending
    armed: bool,
    /// the shift of the lines since the settled text, for one state of `looked`
    shift: Option<((u64, usize), Option<LineShift>)>,
    /// copies of the text made (tests, PERF-065)
    #[cfg(test)]
    pub(crate) copies: usize,
    /// updates made (tests)
    #[cfg(test)]
    pub(crate) updates: usize,
}

impl Settle {
    /// A frame begins: whether the panels were given a new `epoch` (they are made again from the vault and the text). Call it before
    /// anything that reads what the panels read is drawn.
    pub fn tick(&mut self, f: &Frame) -> bool {
        let key = f.vault.map(|v| (v.uid, v.without));
        let moved = self.rel.as_deref() != f.rel || self.seen != key;
        if !moved {
            self.look(f);
            let at_once = self.armed && !f.pressed && self.pending.is_some();
            let ripe = self.pending.is_some_and(|p| f.now >= due(p.since, p.last_key, self.updated));
            self.armed = f.pressed;
            if !at_once && !ripe {
                return false;
            }
        }
        self.update(f, key);
        true
    }

    /// Whether the live text is still the settled one: when it is not, an update is pending, and the last key is the last frame that
    /// saw the vault or the length of the text move. The two texts are compared (a `memcmp`, which stops at the first byte that
    /// differs), so a writer of the buffer that tells the vault nothing is seen as well, and a save, which moves the vault and not the
    /// text, is no reason (PERF-061).
    fn look(&mut self, f: &Frame) {
        let looked = (f.vault.map_or(0, |v| v.generation), f.live.map_or(0, str::len));
        let touched = std::mem::replace(&mut self.looked, looked) != looked;
        let differs = match (f.live, self.text.as_deref()) {
            (Some(live), Some(settled)) => live != settled,
            (live, _) => live.is_some(),
        };
        self.pending = match (differs, self.pending) {
            (false, _) => None,
            (true, Some(p)) => Some(Pending { last_key: if touched { f.now } else { p.last_key }, ..p }),
            (true, None) => Some(Pending { since: f.now, last_key: f.now }),
        };
    }

    fn update(&mut self, f: &Frame, key: Option<(u64, u64)>) {
        #[cfg(test)]
        {
            self.updates += 1;
        }
        let same_note = self.rel.as_deref() == f.rel;
        match f.live {
            Some(live) if same_note && self.text.as_deref() == Some(live) => {}
            Some(live) => {
                #[cfg(test)]
                {
                    self.copies += 1;
                }
                self.text = Some(Arc::from(live));
            }
            None => self.text = None,
        }
        if !same_note {
            self.rel = f.rel.map(Path::to_path_buf);
        }
        self.epoch += 1;
        self.index_epoch = f.vault.map_or(0, |v| v.index_epoch);
        self.looked = (f.vault.map_or(0, |v| v.generation), f.live.map_or(0, str::len));
        self.seen = key;
        self.pending = None;
        self.updated = Some(f.now);
        self.armed = false;
        self.shift = None;
    }

    /// When the next update is due, none when nothing is pending: the due time the scheduler wakes the window at.
    pub fn due(&self) -> Option<Instant> {
        self.pending.map(|p| due(p.since, p.last_key, self.updated))
    }

    /// An update waits for the frame after a click (the window asks for it).
    pub fn is_armed(&self) -> bool {
        self.armed && self.pending.is_some()
    }

    /// Keys were typed that the panels have not looked at yet.
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The number the panels keep what they made by: it moves at every update.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// `Vault::index_epoch` as it was at the last update (the local graph is built from the vault when this moves).
    pub fn index_epoch(&self) -> u64 {
        self.index_epoch
    }

    /// The text of the note `rel` the panels work from; none for another note (the next [`tick`](Settle::tick) makes it the one).
    pub fn text_of(&self, rel: &Path) -> Option<&Arc<str>> {
        self.text.as_ref().filter(|_| self.rel.as_deref() == Some(rel))
    }

    /// Where line `line` of the settled text is in the live text `live`, which a click has to find an entry of the outline in (PERF-063):
    /// the line the entry has now, or near it when its own lines were typed in. Worked out for the click, not kept.
    pub fn in_live(&self, live: &str, line: usize) -> usize {
        match self.text.as_deref().and_then(|settled| LineShift::between(settled, live)) {
            Some(shift) => shift.live(line),
            None => line,
        }
    }

    /// The line of the settled text that line `line` of the live text `live` is, so that what is compared with the settled lines (the
    /// section in view of the outline) is right while text typed above it has not settled. Worked out once for a state of the live text.
    pub fn settled_line(&mut self, live: &str, line: usize) -> usize {
        if !self.is_pending() {
            return line;
        }
        let Some(settled) = self.text.as_deref() else { return line };
        let shift = match self.shift {
            Some((g, s)) if g == self.looked => s,
            _ => {
                let s = LineShift::between(settled, live);
                self.shift = Some((self.looked, s));
                s
            }
        };
        shift.map_or(line, |s| s.settled(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn vault(generation: u64) -> Option<VaultState> {
        Some(VaultState { uid: 1, generation, without: 10, index_epoch: 5 })
    }

    fn frame<'a>(t0: Instant, at: u64, generation: u64, live: &'a str, pressed: bool) -> Frame<'a> {
        Frame { now: t0 + ms(at), rel: Some(Path::new("A.md")), vault: vault(generation), live: Some(live), pressed }
    }

    // spec: PERF-060
    #[test]
    fn perf_060_one_function_says_when_an_update_is_due() {
        let t0 = Instant::now();
        assert_eq!(due(t0, t0, None), t0 + REST, "a key: 0.3 s after it");
        assert_eq!(due(t0, t0 + ms(200), None), t0 + ms(500), "keys go on: the first one is waited for 0.5 s at most");
        assert_eq!(due(t0 + ms(100), t0 + ms(110), Some(t0)), t0 + ms(500), "never less than 0.5 s after the last update");
        assert_eq!(due(t0 + ms(900), t0 + ms(900), Some(t0)), t0 + ms(1_200), "and 0.3 s after the key when that is later");
    }

    // spec: PERF-060
    #[test]
    fn perf_060_keys_within_the_window_make_at_most_two_updates_a_second_and_the_last_one_shows() {
        let t0 = Instant::now();
        let mut s = Settle::default();
        assert!(s.tick(&frame(t0, 0, 1, "", false)), "the first frame makes the first update");
        let (mut text, mut generation) = (String::new(), 1);
        // 3 seconds of keys, one every 50 ms, a frame at every key and one every 16 ms between
        let mut shown = Vec::new();
        for at in (16..3_000).step_by(16) {
            if at % 48 < 16 {
                text.push('x');
                generation += 1;
            }
            if s.tick(&frame(t0, at, generation, &text, false)) {
                shown.push(at);
            }
        }
        assert!(shown.len() <= 7, "3 s of nonstop typing: at most 2 a second, and one more: {shown:?}");
        assert!(shown.windows(2).all(|w| w[1] - w[0] >= 500), "{shown:?}");
        assert!(shown.len() >= 5, "and typing does not starve the panels: {shown:?}");
        // the typing stops: the pending keys show without any further input than the frames the window is woken for
        let mut at = 3_000;
        while s.is_pending() {
            at += 16;
            s.tick(&frame(t0, at, generation, &text, false));
            assert!(at < 4_000, "a pending update comes");
        }
        assert_eq!(s.text_of(Path::new("A.md")).map(|t| &**t), Some(text.as_str()));
        // one key in a quiet window: 0.3 s later, not before
        let (quiet, epoch) = (at + 1_000, s.epoch());
        text.push('!');
        generation += 1;
        assert!(!s.tick(&frame(t0, quiet, generation, &text, false)));
        assert_eq!(s.due(), Some(t0 + ms(quiet) + REST), "the wake is a due time of the scheduler");
        assert!(!s.tick(&frame(t0, quiet + 250, generation, &text, false)), "not before 0.3 s");
        assert!(s.tick(&frame(t0, quiet + 300, generation, &text, false)), "after it");
        assert_eq!((s.epoch(), s.text_of(Path::new("A.md")).map(|t| &**t)), (epoch + 1, Some(text.as_str())));
        assert_eq!(s.due(), None, "nothing is due once settled");
        for later in 1..10 {
            assert!(!s.tick(&frame(t0, quiet + 300 + later * 1_000, generation, &text, false)), "and nothing wakes it");
        }
    }

    // spec: PERF-061
    #[test]
    fn perf_061_a_note_switch_a_click_and_a_change_of_the_vault_update_at_once() {
        let t0 = Instant::now();
        let mut s = Settle::default();
        s.tick(&frame(t0, 0, 1, "a", false));
        // a key, then another note
        assert!(!s.tick(&frame(t0, 1_000, 2, "ab", false)));
        let other = Frame { rel: Some(Path::new("B.md")), live: Some("other"), ..frame(t0, 1_010, 2, "", false) };
        assert!(s.tick(&other), "another note: at once");
        assert_eq!(s.text_of(Path::new("B.md")).map(|t| &**t), Some("other"));
        assert_eq!(s.text_of(Path::new("A.md")), None);
        // a key, then a click: the frame of the click draws what was drawn, the next one updates
        let b = |at, generation, pressed| Frame { rel: Some(Path::new("B.md")), live: Some("other!"), ..frame(t0, at, generation, "", pressed) };
        assert!(!s.tick(&b(2_000, 3, false)));
        assert!(!s.tick(&b(2_010, 3, true)), "the click is drawn from what the person saw");
        assert!(s.is_armed());
        assert!(s.tick(&b(2_020, 3, false)), "the frame after it updates");
        // a key, then a change of another note (an outside change, a rename): at once
        assert!(!s.tick(&Frame { live: Some("other!!"), ..b(3_000, 4, false) }));
        let outside = Frame { vault: Some(VaultState { uid: 1, generation: 5, without: 11, index_epoch: 6 }), ..b(3_010, 5, false) };
        assert!(s.tick(&outside));
        assert_eq!(s.index_epoch(), 6);
        // another vault
        let v2 = Frame { vault: Some(VaultState { uid: 2, generation: 5, without: 11, index_epoch: 6 }), ..b(3_020, 5, false) };
        assert!(s.tick(&v2));
        // a click with nothing pending changes nothing
        assert!(!s.tick(&Frame { vault: v2.vault, ..b(4_000, 5, true) }) && !s.tick(&Frame { vault: v2.vault, ..b(4_016, 5, false) }));
    }

    // spec: PERF-065
    #[test]
    fn perf_065_the_text_is_copied_once_per_update_and_not_when_it_is_the_one_kept() {
        let t0 = Instant::now();
        let mut s = Settle::default();
        s.tick(&frame(t0, 0, 1, "text", false));
        assert_eq!(s.copies, 1);
        let mut text = String::from("text");
        for (at, generation) in (1..=20).zip(2..) {
            text.push('x');
            assert!(!s.tick(&frame(t0, 100 + at * 5, generation, &text, false)) || at == 20);
        }
        assert_eq!(s.copies, 1, "twenty keys copy nothing");
        assert!(s.tick(&frame(t0, 2_000, 22, &text, false)));
        assert_eq!(s.copies, 2, "the update copies once");
        // an update for a reason other than the text (a save: the vault moves, the text is the same)
        let outside = Frame { vault: Some(VaultState { uid: 1, generation: 23, without: 11, index_epoch: 5 }), ..frame(t0, 3_000, 23, &text, false) };
        assert!(s.tick(&outside));
        assert_eq!(s.copies, 2, "the same text is not copied again");
    }

    // spec: PERF-064
    #[test]
    fn perf_064_a_line_of_the_live_text_is_found_in_the_settled_text() {
        let t0 = Instant::now();
        let settled = "# One\nalpha\n# Two\nbeta\ngamma\n# Three\n";
        let mut s = Settle::default();
        s.tick(&frame(t0, 0, 1, settled, false));
        assert_eq!(s.settled_line(settled, 3), 3, "nothing typed: the same line");
        // two lines typed after "# One": every line after them is two lines further down
        let live = "# One\nnew\nnew\nalpha\n# Two\nbeta\ngamma\n# Three\n";
        s.tick(&frame(t0, 10, 2, live, false));
        assert!(s.is_pending());
        let lines: Vec<usize> = (0..9).map(|l| s.settled_line(live, l)).collect();
        assert_eq!(lines, [0, 1, 1, 1, 2, 3, 4, 5, 6], "{lines:?}");
        assert_eq!((0..8).map(|l| s.in_live(live, l)).collect::<Vec<_>>(), [0, 1, 4, 5, 6, 7, 8, 9], "and the other way, for a click on an entry of the outline");
        // text typed below the section in view moves nothing above it
        let below = "# One\nalpha\n# Two\nbeta\ngamma\n# Three\nmore\n";
        s.tick(&frame(t0, 20, 3, below, false));
        assert_eq!((0..6).map(|l| s.settled_line(below, l)).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
        // a line removed above
        let cut = "# One\n# Two\nbeta\ngamma\n# Three\n";
        s.tick(&frame(t0, 30, 4, cut, false));
        assert_eq!((0..5).map(|l| s.settled_line(cut, l)).collect::<Vec<_>>(), [0, 1, 3, 4, 5], "the changed lines are one place; the lines after them keep their distance from the end");
    }
}
