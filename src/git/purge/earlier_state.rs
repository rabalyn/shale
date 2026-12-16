//! Where the one-time new search of the history stands on this device (CHAT-576, #1483): a small file in the purge folder of the device (`purge::store_dir`), never in the vault and
//! never synced. It holds numbers and a word, never an id or a text.
//!
//! `NotFinished` (no search ran to its end yet) and `Waiting` (the question was shown and not answered) are started again at the next quiet moment after the window has been open
//! for a while, at the hourly pace; `NotNow` and `HeldBack` (the synced history is left alone because rewriting it is off) are not asked at a start, and the settings search again
//! on a click; `NothingFound` and `Done` are finished. A search that was cut off or failed leaves the phase as it was, and the time of the try keeps the pace.

use super::earlier::Found;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

/// The file, in the purge folder of the vault.
const FILE: &str = "earlier.json";

/// A search is tried at most once in this many seconds (the same pace as the queue, CHAT-447).
pub const EVERY_SECS: i64 = 3600;

/// The window has to be open this long (seconds) before a search starts by itself.
pub const OPEN_SECS: i64 = 300;

/// Where the search stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// no search has run to its end
    #[default]
    NotFinished,
    /// a search ran to its end and found nothing to clean
    NothingFound,
    /// something was found and the question is not answered
    Waiting,
    /// the person said "Not now"
    NotNow,
    /// the messages are in the synced history and rewriting it is off: nothing of it was changed
    HeldBack,
    /// cleaned
    Done,
}

/// The state: the phase and the numbers of the last search.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub phase: Phase,
    #[serde(default)]
    pub messages: usize,
    #[serde(default)]
    pub notes: usize,
    #[serde(default)]
    pub commits: usize,
    #[serde(default)]
    pub versions: usize,
    #[serde(default)]
    pub looked: usize,
    #[serde(default)]
    pub typed: usize,
    /// notes that could not be read in the last search
    #[serde(default)]
    pub unread: usize,
    /// seconds since 1970 of the last try
    #[serde(default)]
    pub last_try: i64,
}

impl State {
    /// The state `phase` with the numbers of what a search found.
    pub fn of(phase: Phase, f: &Found, last_try: i64) -> State {
        State { phase, messages: f.messages.len(), notes: f.notes, commits: f.commits, versions: f.versions, looked: f.looked, typed: f.typed, unread: f.unread, last_try }
    }
}

/// The state of the folder `dir`: a file that is not there, cannot be read or is damaged is "not finished" (the search then runs again, which changes nothing).
pub fn read(dir: &Path) -> State {
    crate::fsutil::read(dir.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Write the state atomically.
pub fn write(dir: &Path, state: &State) -> io::Result<()> {
    crate::fsutil::ensure_private_dir(dir)?;
    crate::fsutil::write_atomic(&dir.join(FILE), &serde_json::to_vec_pretty(state).map_err(io::Error::other)?)
}

/// What decides whether a look starts the search by itself.
pub struct When {
    pub phase: Phase,
    /// seconds since 1970 of the last try on the disk
    pub last_try: i64,
    /// seconds since 1970 of the last start in this window (the disk may not be writable)
    pub started_here: Option<i64>,
    pub now: i64,
    /// how long the window has been open, in seconds
    pub open_secs: i64,
    /// nothing is queued, no recovery note, no sync, no LFS job, no snapshot, no other purge job
    pub quiet: bool,
    /// the person clicked the button of the settings
    pub asked: bool,
}

/// Does a look start the search? Only at a quiet moment; by itself only for a search that is not finished or waits for its answer, after the window was open for a while and not
/// more often than the hourly pace, on the disk and in memory; a click starts it at once, whatever the phase. Pure: the times are passed in.
pub fn start_wanted(w: &When) -> bool {
    if !w.quiet {
        return false;
    }
    if w.asked {
        return true;
    }
    let held = |t: i64| (0..EVERY_SECS).contains(&(w.now - t));
    matches!(w.phase, Phase::NotFinished | Phase::Waiting) && w.open_secs >= OPEN_SECS && !held(w.last_try) && !w.started_here.is_some_and(held)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn when(phase: Phase) -> When {
        When { phase, last_try: 0, started_here: None, now: 10_000, open_secs: OPEN_SECS, quiet: true, asked: false }
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_the_state_survives_a_restart_and_a_file_that_is_damaged_means_not_finished() {
        // the break: in `read` return the state of a damaged file as `NotNow` (or in `write` leave out the phase): the person would not be asked again, or asked at every start
        let d = test_dir::TestDir::new("earlier-state");
        let dir = d.join("purge").join("id");
        assert_eq!(read(&dir), State::default(), "no file: not finished");
        let found = Found { messages: vec![("a.md".into(), "2026-11-27 09:13".into())], notes: 1, commits: 3, versions: 2, looked: 40, typed: 1, ..Default::default() };
        let state = State::of(Phase::NotNow, &found, 77);
        write(&dir, &state).unwrap();
        assert_eq!(read(&dir), state);
        assert_eq!((state.messages, state.notes, state.commits, state.versions, state.looked, state.typed, state.last_try), (1, 1, 3, 2, 40, 1, 77));
        assert_eq!(state.unread, 0);
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains("not_now") && !text.contains("a.md") && !text.contains("09:13"), "numbers and a word only: {text}");
        std::fs::write(dir.join(FILE), "{ not json").unwrap();
        assert_eq!(read(&dir).phase, Phase::NotFinished);
        std::fs::write(dir.join(FILE), r#"{"phase":"something_new"}"#).unwrap();
        assert_eq!(read(&dir).phase, Phase::NotFinished, "a phase that is not known is not finished");
        std::fs::write(dir.join(FILE), r#"{"phase":"done"}"#).unwrap();
        assert_eq!(read(&dir).phase, Phase::Done, "fields that are missing are zero");
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_a_search_starts_by_itself_only_at_a_quiet_moment_for_a_phase_that_waits_and_at_the_hourly_pace() {
        // the break: in `start_wanted` drop `quiet`, the phases test, the open time or either pace
        assert!(start_wanted(&when(Phase::NotFinished)) && start_wanted(&when(Phase::Waiting)));
        for phase in [Phase::NothingFound, Phase::NotNow, Phase::HeldBack, Phase::Done] {
            assert!(!start_wanted(&when(phase)), "{phase:?} is not asked at a start");
            assert!(start_wanted(&When { asked: true, ..when(phase) }), "{phase:?}: a click searches again");
        }
        assert!(!start_wanted(&When { quiet: false, ..when(Phase::NotFinished) }) && !start_wanted(&When { quiet: false, asked: true, ..when(Phase::NotNow) }), "never while something else runs");
        assert!(!start_wanted(&When { open_secs: OPEN_SECS - 1, ..when(Phase::NotFinished) }), "the window was not open for a while");
        assert!(!start_wanted(&When { last_try: 10_000 - EVERY_SECS + 1, ..when(Phase::NotFinished) }), "the disk says a try was made within the hour");
        assert!(start_wanted(&When { last_try: 10_000 - EVERY_SECS, ..when(Phase::NotFinished) }));
        assert!(!start_wanted(&When { started_here: Some(10_000 - 5), ..when(Phase::NotFinished) }), "a disk that cannot be written does not give the window a pace of its own");
        assert!(start_wanted(&When { started_here: Some(10_000 + 5), last_try: 0, ..when(Phase::NotFinished) }), "a clock that went back holds nothing back");
        // looks counted: the disk never moves, a look every 30 seconds for two hours: a search in each hour
        let (mut started, mut runs) = (None::<i64>, 0);
        for look in 0..240i64 {
            let now = 10_000 + look * 30;
            if start_wanted(&When { started_here: started, now, ..when(Phase::NotFinished) }) {
                runs += 1;
                started = Some(now);
            }
        }
        assert_eq!(runs, 2);
    }
}
