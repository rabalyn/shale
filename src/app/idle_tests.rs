//! An idle window asks for no frame without a reason (PERF-020 to PERF-024, #1104, ADR-0066 step 3):
//! the window is run only at the frames it asks for itself, on the clock of the scheduler that a test
//! moves (`Headless::run_asked`), never on wall time. What is due at a time still happens.

use super::*;
use crate::config::testing::TestConfig;
use crate::scheduler::{self, SAFETY_EVERY};
use crate::ui_test_support::Headless;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

/// A window on the demo vault with a settings file of its own.
pub(super) struct W {
    pub(super) app: ShaleApp,
    pub(super) hl: Headless,
    pub(super) dir: test_dir::TestDir,
    t: TestConfig,
    /// Folders that the window writes into when it settles in `drop`: they go after it.
    pub(super) kept: Vec<test_dir::TestDir>,
}

impl Drop for W {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.hl.settle(&mut self.app);
        }
    }
}

impl W {
    pub(super) fn new(tag: &str) -> W {
        W::build(tag, true, Headless::new_with_virtual_clock())
    }

    /// A window for tests that keep edits pending until the session ends.
    pub(super) fn with_held_timers(tag: &str) -> W {
        W::build(tag, true, Headless::new_held())
    }

    /// A window whose vault the system does not watch: the scan polls it (NET-021).
    fn polled(tag: &str) -> W {
        W::build(tag, false, Headless::new_with_virtual_clock())
    }

    fn build(tag: &str, watched: bool, hl: Headless) -> W {
        let t = TestConfig::new(&format!("idle-{tag}"));
        let dir = test_dir::TestDir::new(&format!("idle-{tag}"));
        crate::userguide::write_demo_vault(&dir).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        // a window that blinks has a frame at the end of the 10 s of the blink (EDIT-041): the tests of the other wakes do not
        app.cfg.cursor_blink = false;
        app.persist_config = true;
        app.save_config();
        app.settings_file_baseline();
        let mut w = W { app, hl, dir, t, kept: Vec::new() };
        if watched {
            w.watch_the_vault();
        }
        w.quiet();
        w
    }

    /// The window of a test polls the vault every 3 s unless it is told otherwise: here the system watches it, as a window does.
    fn watch_the_vault(&mut self) {
        self.app.rescan.watch.with_source(super::rescan_watch::Source::system());
        crate::ui_test_support::poll_until("the vault is watched", || {
            self.hl.frames(&mut self.app, 1);
            self.app.rescan.watch.watching()
        });
    }

    /// The jobs of the start are over and what the window told is gone.
    pub(super) fn quiet(&mut self) {
        self.hl.settle(&mut self.app);
        self.app.toasts.clear();
        self.hl.frames(&mut self.app, 2);
    }

    /// The window runs for `span` at the frames it asks for.
    pub(super) fn run(&mut self, span: Duration) -> crate::ui_test_support::Asked {
        self.hl.run_asked(&mut self.app, span, |_| {})
    }

    /// Open the demo note with this text added, as the editor leaves it after typing: not saved yet.
    pub(super) fn type_into_start_note(&mut self, added: &str) -> (PathBuf, String) {
        let rel = PathBuf::from("Start here.md");
        self.app.open(&rel, false);
        self.quiet();
        let doc = self.app.notes.get_mut(&rel).unwrap();
        doc.text.push_str(added);
        doc.dirty = true;
        doc.last_edit = scheduler::now();
        let text = doc.text.clone();
        self.app.vault.as_mut().unwrap().set_note_text(&rel, &text);
        (rel, text)
    }

    pub(super) fn on_disk(&self, rel: &Path) -> String {
        crate::fsutil::read_to_string(self.dir.join(rel)).unwrap()
    }
}

/// The window has come to rest: its last waits are the safety frame.
fn calm(asked: &crate::ui_test_support::Asked) -> bool {
    // (a wait of nothing is a thread that woke the window, a job that ended: not the window asking for a frame)
    asked.waits.iter().filter(|d| !d.is_zero()).rev().take(6).filter(|d| **d >= Duration::from_secs(59)).count() == 6
}

/// How long a frame asked for, as the frame the test runs reports it, within a margin.
fn about(d: Option<Duration>, secs: u64) -> bool {
    d.is_some_and(|d| d <= Duration::from_secs(secs) && d + Duration::from_secs(2) >= Duration::from_secs(secs))
}

// spec: PERF-020, PERF-024
#[test]
fn perf_020_an_idle_window_asks_for_the_safety_frame_only_with_and_without_a_note_open() {
    let mut w = W::new("idle");
    // ten minutes with nothing open: one frame a minute, no more
    let asked = w.run(Duration::from_secs(600));
    assert!(asked.frames <= 20 && calm(&asked), "{} frames in ten minutes of nothing, waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
    assert!(about(asked.next, SAFETY_EVERY.as_secs()), "{:?}", asked.next);
    // a note open and nothing in it dirty: the same
    w.app.open(Path::new("Start here.md"), false);
    w.quiet();
    assert!(!w.app.notes.values().any(|d| d.dirty));
    let asked = w.run(Duration::from_secs(600));
    assert!(asked.frames <= 20 && calm(&asked), "{} frames in ten minutes with a note open, waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
    assert!(about(asked.next, SAFETY_EVERY.as_secs()), "{:?}", asked.next);
}

// spec: PERF-021
#[test]
fn perf_021_a_typed_note_is_saved_at_its_due_time_with_no_other_frame_than_the_one_it_asked_for() {
    let mut w = W::new("autosave");
    let (rel, text) = w.type_into_start_note("\nsaved by the due time\n");
    let mut waits = vec![];
    let asked = w.hl.run_asked(&mut w.app, Duration::from_secs(10), |d| waits.push(d));
    assert!(crate::note_props::unstamped(&w.on_disk(&rel)).contains("saved by the due time"), "the autosave happened");
    assert!(!w.app.notes[&rel].dirty);
    let _ = text;
    // it asked first for the panels' look at the typed note (PERF-060: within 0.5 s), then for the end of the rest of the note
    // (0.8 s after the last edit, in all), not for a poll every 0.3 s
    assert!(waits[0] <= crate::panel_settle::GAP, "{:?}", waits);
    let saved_at = waits[0] + waits[1];
    assert!(saved_at > Duration::from_millis(500) && saved_at <= Duration::from_millis(800), "{:?}", waits);
    // the frames it asked for itself; the vault's watcher adds one for each batch of notices, and a busy machine cuts them into more
    // batches (a poll every 0.3 s would be more than thirty of either)
    assert!(asked.waits.len() < 10 && asked.frames <= 20, "{} frames in ten seconds, waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
    assert!(about(asked.next, SAFETY_EVERY.as_secs()), "nothing is due any more: {:?}", asked.next);
}

// spec: PERF-021
#[test]
fn perf_021_a_save_held_back_by_a_running_sync_is_tried_again_soon_and_not_in_a_loop() {
    let mut w = W::new("autosave-held");
    let (rel, _) = w.type_into_start_note("\nheld back\n");
    let hold = w.app.sync.tree.clone();
    let held = hold.try_hold().expect("the lock is free");
    let asked = w.run(Duration::from_secs(3));
    assert!(w.app.notes[&rel].dirty, "a sync holds the tree: nothing is saved into the middle of it");
    assert!(asked.frames > 2 && asked.frames <= 40, "tried again soon, not in a loop: {} frames", asked.frames);
    drop(held);
    let asked = w.run(Duration::from_secs(3));
    assert!(!w.app.notes[&rel].dirty && asked.frames <= 8, "saved once the sync let go ({} frames, {:?}: {:?})", asked.frames, asked.waits, asked.causes);
}

// spec: PERF-021
#[test]
fn perf_021_the_session_state_is_saved_by_a_frame_it_asked_for_and_then_the_window_rests() {
    let mut w = W::new("state");
    w.hl.settle(&mut w.app);
    let before = w.app.vdata.state.clone();
    w.app.open(Path::new("Start here.md"), false);
    // (a note of its own, with no picture that moves)
    crate::fsutil::write_atomic(&w.dir.join("Plain.md"), b"Plain text.\n").unwrap();
    w.app.rescan();
    w.quiet();
    let other = PathBuf::from("Plain.md");
    w.app.open(&other, true);
    w.hl.frames(&mut w.app, 2);
    let asked = w.run(Duration::from_secs(30));
    let saved = w.app.state_tick.1.clone().expect("the state was looked at and saved");
    assert_ne!(saved, before, "the tabs that were opened are in it");
    assert_eq!(saved, w.app.vdata.state);
    assert!(asked.frames <= 8, "{} frames in 30 s: {:?}", asked.frames, asked.causes);
    // nothing moved since: no more frame for the state, only the safety frame
    assert!(!w.app.state_tick.2);
    let asked = w.run(Duration::from_secs(600));
    assert!(calm(&asked), "it settles to the safety frame: {:?}: {:?}", asked.waits, asked.causes);
}

// spec: PERF-021
#[test]
fn perf_021_the_undo_history_is_written_three_seconds_after_the_change_by_a_frame_it_asked_for() {
    let _clock = crate::time::pin_now(crate::time::now());
    let mut w = W::new("undo");
    let rel = Path::new("Start here.md");
    w.app.open(rel, false);
    w.quiet();
    w.app.undo.of(rel).checkpoint("a");
    w.app.undo.of(rel).checkpoint("ab");
    assert!(w.app.undo.has_pending());
    let mut waits = vec![];
    let asked = w.hl.run_asked(&mut w.app, Duration::from_secs(10), |d| waits.push(d));
    assert!(!w.app.undo.has_pending(), "written");
    assert!(waits.iter().any(|d| *d >= Duration::from_secs(2) && *d <= Duration::from_secs(3)), "it asked for the end of the three seconds: {waits:?}");
    assert!(asked.frames <= 10, "{} frames, waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
}

// spec: PERF-022
#[test]
fn perf_022_the_settings_file_is_not_looked_at_by_the_clock_and_a_change_wakes_the_window() {
    let mut w = W::new("settings");
    w.app.open_settings_file();
    w.quiet();
    // the writes of the start have been seen; none is on its way
    crate::ui_test_support::poll_until("the first look at the file", || {
        w.hl.frames(&mut w.app, 1);
        w.app.sf.looks > 0
    });
    std::thread::sleep(Duration::from_millis(300));
    w.hl.frames(&mut w.app, 2);
    let looks = w.app.sf.looks;
    let asked = w.run(Duration::from_secs(600));
    assert_eq!(w.app.sf.looks, looks, "ten minutes with no change of the file: no look at it");
    assert!(asked.frames <= 20 && calm(&asked), "{} frames, waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
    // another program replaces the file: the watching wakes the window with no frame in between
    let wakes = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = wakes.clone();
    w.hl.ctx().set_repaint_observer(move |info| log.lock().unwrap().push(info.delay));
    let edited = w.t.file().exists().then(|| std::fs::read_to_string(w.t.file()).unwrap()).unwrap().replace("toolbar_size = 110", "toolbar_size = 23");
    crate::config::write_private(&w.t.file(), edited.as_bytes()).unwrap();
    crate::ui_test_support::poll_until("the watching woke the window", || wakes.lock().unwrap().contains(&Duration::ZERO));
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.app.cfg.toolbar_size, 23, "picked up");
    assert!(w.app.sf.looks > looks);
}

// spec: PERF-021
#[test]
fn perf_021_the_text_of_the_settings_tab_is_saved_when_it_has_rested_by_a_frame_it_asked_for() {
    let mut w = W::new("settings-rest");
    w.app.open_settings_file();
    w.quiet();
    assert_eq!(w.app.settings_file_due(), None);
    w.app.sf.text = w.app.sf.text.replace("toolbar_size = 110", "toolbar_size = 14");
    w.app.sf.dirty = true;
    w.app.sf.last_edit = scheduler::now();
    assert!(w.app.settings_file_due().is_some());
    let asked = w.hl.run_asked(&mut w.app, Duration::from_secs(5), |_| {});
    assert!(!w.app.sf.dirty && w.app.cfg.toolbar_size == 14, "saved and used");
    assert!(std::fs::read_to_string(w.t.file()).unwrap().contains("toolbar_size = 14"));
    assert!(asked.frames <= 10, "{} frames, waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
}

// spec: PERF-022
#[test]
fn perf_022_a_window_that_keeps_no_settings_file_does_not_watch_one() {
    let mut w = W::new("no-settings");
    w.app.persist_config = false;
    w.app.config_kept = false;
    w.app.sf = crate::settings_file::SettingsFile::new();
    let asked = w.run(Duration::from_secs(120));
    assert_eq!(w.app.settings_file_due(), None);
    assert!(asked.frames <= 5, "{} frames, waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
}

/// A window with a calendar "Home" holding one event with a reminder 15 minutes before it, and a clock
/// the test moves that the reminders use.
fn reminder_window(tag: &str, start: i64, clock: &Arc<AtomicI64>) -> (ShaleApp, Headless, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("idle-{tag}"));
    crate::userguide::write_demo_vault(&d).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    let c = clock.clone();
    app.notify.set_clock(move || c.load(Ordering::SeqCst));
    let src = app.calendar.new_local_source("Home", &[]);
    let event = crate::calendar::ics::Event { uid: "u1".into(), summary: "Dentist".into(), start, end: start + 1800, alarms: vec![crate::calendar::ics::Alarm::before_start(900)], ..Default::default() };
    app.calendar.events.insert(src.id.clone(), vec![event]);
    app.calendar.sources = vec![src];
    app.calendar.generation += 1;
    app.rescan.watch.with_source(super::rescan_watch::Source::system());
    let mut hl = Headless::new();
    crate::ui_test_support::poll_until("the vault is watched", || {
        hl.frames(&mut app, 1);
        app.rescan.watch.watching()
    });
    hl.settle(&mut app);
    (app, hl, d)
}

// spec: PERF-024, NOTIF-086
#[test]
fn perf_024_a_reminder_that_is_due_still_comes_with_only_the_frames_the_window_asked_for() {
    const START: i64 = 1_800_000_000;
    let clock = Arc::new(AtomicI64::new(START - 900 - 45));
    let (mut app, mut hl, _d) = reminder_window("reminder", START, &clock);
    hl.frames(&mut app, 2);
    assert_eq!(app.notify.entries().count(), 0, "45 seconds early");
    let c = clock.clone();
    let asked = hl.run_asked(&mut app, Duration::from_secs(120), move |d| {
        c.fetch_add(d.as_secs() as i64, Ordering::SeqCst);
    });
    assert_eq!(app.notify.entries().count(), 1, "the reminder came");
    assert!(asked.frames <= 12, "{} frames, waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
}

// spec: PERF-023
#[test]
fn perf_023_the_window_wakes_when_the_day_changes() {
    let day = crate::time::days_from_civil(2026, 12, 7) * 86_400;
    let _pin = crate::time::pin_now(day - crate::time::local_offset(day) + 86_400 - 30);
    let mut w = W::new("midnight");
    let asked = w.run(Duration::from_secs(20));
    assert!(about(asked.next, 31), "thirty seconds before local midnight the window asks for the second after it: {:?} {:?}", asked.next, asked.causes);
}

// spec: PERF-023
#[test]
fn perf_023_the_net_scan_of_the_vault_asks_for_a_frame_only_where_it_is_the_one_way_to_see_a_change() {
    let mut state = super::rescan::RescanState::new();
    assert!(!state.watch.watching());
    assert!(state.next_due().is_some(), "no watcher: the poll of 3 s is the way, so it is a due time");
    state.reset();
    let due = state.next_due().expect("polling");
    assert!(due <= Instant::now() + crate::vault::RESCAN_EVERY.max(Duration::from_secs(3)));
}

// spec: PERF-025, DATA-009
#[test]
fn perf_025_a_note_that_cannot_be_saved_is_tried_a_few_times_a_minute_and_saved_once_it_can_be() {
    let mut w = W::new("failing");
    let (rel, _) = w.type_into_start_note("\nsaved late\n");
    // the file cannot be written into: the note is not editable on disk (a full disk, no permission and a refusal all keep it dirty)
    w.app.notes.get_mut(&rel).unwrap().unreadable = Some("test: cannot be written".into());
    // a thread wakes the window at every wait, as a watcher or an ending job does on a slow machine (DEV-130)
    let ctx = w.hl.ctx().clone();
    let asked = w.hl.run_asked(&mut w.app, Duration::from_secs(60), move |_| ctx.request_repaint());
    let doc = &w.app.notes[&rel];
    assert!(doc.dirty && doc.save_error.is_some(), "still dirty, and says why");
    // 1 s, 2 s, 4 s, 8 s, 16 s and 30 s: about six tries and the frames of the other wakes, not one every 100 ms
    // what the window asked for itself is counted: a wait of nothing and a frame for a wake of a thread are not its asking (as in `calm`;
    // a loop of waits of nothing ends at the most frames `run_asked` allows)
    // the break: count `asked.frames`
    let own = asked.waits.iter().filter(|d| !d.is_zero()).count();
    assert!(asked.frames >= asked.waits.len() + own, "the wakes ran frames of their own: {} frames, waits {:?}", asked.frames, asked.waits);
    assert!((4..=14).contains(&own), "{own} waits asked for in a minute ({} frames): waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
    // the waits grow
    let longest = asked.waits.iter().max().copied().unwrap_or_default();
    assert!(longest >= Duration::from_secs(8), "{:?}", asked.waits);
    // it can be written now, and a new edit tries at once (no wait of the failures)
    let doc = w.app.notes.get_mut(&rel).unwrap();
    doc.unreadable = None;
    doc.last_edit = scheduler::now();
    let asked = w.run(Duration::from_secs(5));
    assert!(!w.app.notes[&rel].dirty && w.app.notes[&rel].save_error.is_none(), "saved: {:?}", asked.waits);
    assert!(crate::note_props::unstamped(&w.on_disk(&rel)).contains("saved late"));
    // the messages stay as they were: a refusal of this kind said nothing as a toast
    assert!(w.app.toasts.iter().all(|(m, _)| !m.contains("Could not save")), "{:?}", w.app.toasts);
}

/// What a thread that waits for the window to be woken sees: how often the context was asked for a frame at once.
fn count_wakes(w: &W) -> Arc<std::sync::atomic::AtomicUsize> {
    let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let c = n.clone();
    w.hl.ctx().set_repaint_observer(move |info| {
        if info.delay.is_zero() {
            c.fetch_add(1, Ordering::SeqCst);
        }
    });
    n
}

// spec: PERF-022
#[cfg(unix)]
#[test]
fn perf_022_a_settings_file_that_is_a_symlink_is_watched_by_its_target() {
    let mut w = W::new("symlink");
    let (link, dir) = (w.t.file(), w.dir.join("dotfiles"));
    std::fs::create_dir(&dir).unwrap();
    let target = dir.join("config.toml");
    std::fs::rename(&link, &target).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    // a window that looks at the file for the first time
    w.app.sf = crate::settings_file::SettingsFile::new();
    w.app.settings_file_baseline();
    crate::ui_test_support::poll_until("the first look", || {
        w.hl.frames(&mut w.app, 1);
        w.app.sf.looks > 0
    });
    assert!(w.app.watched_by_stamps(), "the events of the folder of the link say nothing of its target");
    let wakes = count_wakes(&w);
    let edited = std::fs::read_to_string(&target).unwrap().replace("toolbar_size = 110", "toolbar_size = 24");
    crate::config::write_private(&target, edited.as_bytes()).unwrap();
    crate::ui_test_support::poll_until("the change of the target is picked up", || {
        w.hl.frames(&mut w.app, 1);
        w.app.cfg.toolbar_size == 24
    });
    assert!(wakes.load(Ordering::SeqCst) > 0, "and the window was woken for it");
}

// spec: PERF-022
#[test]
fn perf_022_a_watcher_that_is_lost_is_replaced_by_the_stamp_thread() {
    let mut w = W::new("lost");
    w.app.open_settings_file();
    w.quiet();
    assert!(!w.app.watched_by_stamps(), "the system watches the folder");
    w.app.lose_settings_watch();
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.watched_by_stamps(), "the stamp thread took over");
    let wakes = count_wakes(&w);
    let edited = std::fs::read_to_string(w.t.file()).unwrap().replace("toolbar_size = 110", "toolbar_size = 25");
    crate::config::write_private(&w.t.file(), edited.as_bytes()).unwrap();
    crate::ui_test_support::poll_until("the change is picked up", || {
        w.hl.frames(&mut w.app, 1);
        w.app.cfg.toolbar_size == 25
    });
    assert!(wakes.load(Ordering::SeqCst) > 0);
}

// spec: PERF-022
#[cfg(target_os = "linux")]
#[test]
fn perf_022_a_folder_that_is_removed_and_made_again_does_not_leave_the_file_unwatched() {
    let mut w = W::new("folder-gone");
    w.app.open_settings_file();
    w.quiet();
    let (file, dir) = (w.t.file(), w.t.file().parent().unwrap().to_path_buf());
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    crate::ui_test_support::poll_until("the loss of the folder was seen", || {
        w.hl.frames(&mut w.app, 1);
        w.app.watched_by_stamps()
    });
    std::fs::create_dir_all(&dir).unwrap();
    let wakes = count_wakes(&w);
    crate::config::write_private(&file, text.replace("toolbar_size = 110", "toolbar_size = 26").as_bytes()).unwrap();
    crate::ui_test_support::poll_until("the change is picked up", || {
        w.hl.frames(&mut w.app, 1);
        w.app.cfg.toolbar_size == 26
    });
    assert!(wakes.load(Ordering::SeqCst) > 0);
}

// spec: PERF-024, CHAT-101
#[test]
fn perf_024_a_chat_message_that_arrives_wakes_the_window_and_shows_with_only_the_frames_it_asked_for() {
    use crate::chat::state::testing::{entry, Script};
    use crate::chat::timeline::text_event;
    use crate::chat::{ChatUpdate, RoomDiff, TimelineDiff, TimelineId};
    let mut w = W::new("chat");
    let (e, script) = (entry("ada"), Script::default());
    w.app.cfg.chat_accounts = vec![e.clone()];
    w.app.chat.attach(e.clone(), Ok(Box::new(script.clone())));
    let room = "!r:x";
    script.push(ChatUpdate::Rooms(vec![RoomDiff::Reset(vec![crate::chat::rooms::room(room, "R", crate::chat::RoomKind::Room, 5)])]));
    w.app.chat.open_room(&e.id, room);
    script.push(ChatUpdate::Timeline { id: TimelineId::room(room), diffs: vec![TimelineDiff::Reset(vec![text_event("$1", 1, "old")])] });
    w.quiet();
    let items = |w: &W| w.app.chat.timeline(&e.id, &TimelineId::room(room)).map_or(0, |t| t.items.len());
    assert_eq!(items(&w), 1);
    // the client's thread queues the message and wakes the window, as the Matrix thread does after each event
    let wakes = count_wakes(&w);
    let (wake, queue) = (w.app.chat.waker(), script.clone());
    std::thread::spawn(move || {
        queue.push(ChatUpdate::Timeline { id: TimelineId::room("!r:x"), diffs: vec![TimelineDiff::Append(vec![text_event("$2", 2, "lunch?")])] });
        wake();
    })
    .join()
    .unwrap();
    assert!(wakes.load(Ordering::SeqCst) > 0, "the thread that queued the message woke the window, no frame had run");
    let asked = w.run(Duration::from_secs(5));
    assert_eq!(items(&w), 2, "the message is in the timeline");
    assert!(asked.frames <= 10, "{} frames: {:?}", asked.frames, asked.causes);
}

// spec: PERF-022
#[test]
fn perf_022_a_change_made_before_the_stamp_thread_has_run_is_not_lost() {
    let mut w = W::new("stamp-gap");
    w.app.open_settings_file();
    w.quiet();
    // the thread of the stand-in is slow to start (a loaded machine): the file changes before its first look
    crate::settings_file::delay_stamp_thread(Duration::from_millis(1500));
    w.app.lose_settings_watch();
    w.hl.frames(&mut w.app, 2);
    assert!(w.app.watched_by_stamps());
    let edited = std::fs::read_to_string(w.t.file()).unwrap().replace("toolbar_size = 110", "toolbar_size = 27");
    crate::config::write_private(&w.t.file(), edited.as_bytes()).unwrap();
    let picked = {
        let end = Instant::now() + test_dir::HANG_GUARD;
        while Instant::now() < end && w.app.cfg.toolbar_size != 27 {
            w.hl.frames(&mut w.app, 1);
            std::thread::sleep(Duration::from_millis(5));
        }
        w.app.cfg.toolbar_size == 27
    };
    crate::settings_file::delay_stamp_thread(Duration::ZERO);
    assert!(picked, "a change before the first stamp of the thread is looked at once by the fall back, not taken for the known state");
}

/// The window with the cursor in the start note, blinking, and the last input just now.
fn blinking_note(tag: &str) -> W {
    let mut w = W::new(tag);
    w.app.cfg.cursor_blink = true;
    w.app.cfg.vim_mode = false;
    w.app.open(Path::new("Start here.md"), false);
    w.quiet();
    w.app.focus_editor();
    w.input_key(egui::Key::ArrowRight);
    w
}

impl W {
    fn input_key(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
        }
        self.hl.frames(&mut self.app, 2);
    }

    /// The window runs on until the cursor rests: from then on no frame is asked for within a second of the last (the
    /// blink is a frame every half second; the session state and the undo files have their own, later, due times),
    /// and there are only a few frames in two minutes.
    fn rest(&mut self) {
        self.run(Duration::from_secs(12));
        let asked = self.run(Duration::from_secs(120));
        assert!(asked.frames <= 8 && asked.waits.iter().all(|d| d.is_zero() || *d >= Duration::from_secs(1)), "{} frames in two minutes of rest, waits {:?}: {:?}", asked.frames, asked.waits, asked.causes);
    }

    /// The window blinks: a frame for every half second.
    fn blinks(&mut self) -> bool {
        let asked = self.run(Duration::from_secs(4));
        asked.waits.iter().filter(|d| **d <= Duration::from_millis(600)).count() >= 5
    }

    /// How many accent-coloured cursor shapes (a rectangle of the note editor, a line of a text field) a frame painted.
    fn cursors_painted(&mut self) -> usize {
        fn walk(s: &egui::epaint::Shape, n: &mut usize) {
            let accent = crate::theme::palette().accent;
            match s {
                egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| walk(s, n)),
                egui::epaint::Shape::Rect(r) if r.fill == accent && r.rect.width() == 2.0 => *n += 1,
                egui::epaint::Shape::LineSegment { points, stroke } if stroke.color == accent && stroke.width == 2.0 && points[0].x == points[1].x => *n += 1,
                _ => {}
            }
        }
        let out = self.hl.frame(&mut self.app, vec![]);
        let mut n = 0;
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut n));
        n
    }
}

// spec: EDIT-041, PERF-020
#[test]
fn edit_041_a_cursor_in_a_note_blinks_for_ten_seconds_then_rests_shown_with_only_the_safety_frame_asked_for() {
    let mut w = blinking_note("rest-note");
    let asked = w.run(Duration::from_secs(9));
    assert!(asked.frames >= 14, "the cursor blinks twice a second for the first ten seconds: {} frames", asked.frames);
    w.rest();
    assert!(!w.hl.ctx().global_style().visuals.text_cursor.blink, "egui's own cursors stand still too");
    for _ in 0..4 {
        assert_eq!(w.cursors_painted(), 1, "the resting cursor is shown, in every frame");
    }
}

// spec: EDIT-041, PERF-020
#[test]
fn edit_041_a_key_a_click_and_a_focus_gain_start_a_resting_cursor_again_and_a_pointer_move_does_not() {
    let mut w = blinking_note("rest-wake");
    w.rest();
    // the pointer moves: still at rest
    w.hl.frame(&mut w.app, vec![egui::Event::PointerMoved(egui::pos2(300.0, 300.0))]);
    let asked = w.run(Duration::from_secs(120));
    assert!(asked.frames <= 8 && asked.waits.iter().all(|d| d.is_zero() || *d >= Duration::from_secs(1)), "{} frames after a pointer move: {:?}", asked.frames, asked.waits);
    // a key
    w.input_key(egui::Key::ArrowLeft);
    assert!(w.blinks(), "a key");
    w.rest();
    // a click into the note
    let boxes = w.hl.text_boxes(&mut w.app);
    let note = boxes.iter().max_by(|a, b| a.area().total_cmp(&b.area())).expect("the note").center();
    w.hl.click(&mut w.app, note, egui::PointerButton::Primary);
    assert!(w.blinks(), "a click");
    w.rest();
    // the window gets the focus
    w.hl.frame(&mut w.app, vec![egui::Event::WindowFocused(true)]);
    assert!(w.blinks(), "a focus gain");
}

// spec: EDIT-041, PERF-020
#[test]
fn edit_041_the_cursor_of_an_ordinary_text_field_rests_and_wakes_the_same_way() {
    let mut w = blinking_note("rest-field");
    // the find bar is an ordinary text field of egui
    let ctrl = egui::Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
    for pressed in [true, false] {
        w.hl.frame(&mut w.app, vec![egui::Event::Key { key: egui::Key::F, physical_key: None, pressed, repeat: false, modifiers: ctrl }]);
    }
    w.hl.frames(&mut w.app, 3);
    let note = w.app.tabbar.tabs[w.app.tabbar.active].editor.id;
    let field = w.hl.ctx().memory(|m| m.focused());
    assert!(w.app.tabbar.tabs[w.app.tabbar.active].editor.find.open && field.is_some() && field != Some(note), "the find field has the keyboard, not the note");
    assert!(w.blinks(), "the field blinks after the key");
    w.rest();
    assert!(w.cursors_painted() >= 1, "the resting field shows its cursor");
    w.hl.frame(&mut w.app, vec![egui::Event::Text("a".into())]);
    assert!(w.blinks(), "a key in the field");
}

// spec: EDIT-041, PERF-020
#[test]
fn edit_041_a_steady_cursor_setting_keeps_the_cursor_steady_and_asks_for_no_blink_frame() {
    let mut w = blinking_note("rest-steady");
    w.app.cfg.cursor_blink = false;
    // Apply the setting to egui's cursor style before observing the steady cursor.
    w.hl.frames(&mut w.app, 2);
    let asked = w.run(Duration::from_secs(60));
    assert!(asked.waits.iter().all(|d| d.is_zero() || *d >= Duration::from_secs(1)), "{} frames: {:?}", asked.frames, asked.waits);
    assert_eq!(w.cursors_painted(), 1);
}

// spec: EDIT-041
#[test]
fn edit_041_a_change_of_the_theme_does_not_make_a_resting_or_steady_cursor_blink() {
    let mut w = blinking_note("rest-theme");
    w.rest();
    crate::theme::apply(w.hl.ctx());
    // and whatever puts egui's own default (blinking) back, as `set_visuals` of a fresh `Visuals` does
    w.hl.ctx().set_visuals(egui::Visuals::dark());
    assert!(w.hl.ctx().global_style().visuals.text_cursor.blink, "the visuals were reset");
    let asked = w.run(Duration::from_secs(120));
    // (a text field painted before the tick of the end of the frame may ask for one blink frame, never more)
    let blinks = asked.waits.iter().filter(|d| !d.is_zero() && **d < Duration::from_secs(1)).count();
    assert!(asked.frames <= 8 && blinks <= 1, "{} frames after a theme change: {:?}", asked.frames, asked.waits);
    assert!(!w.hl.ctx().global_style().visuals.text_cursor.blink);
    // a steady cursor: the style says no blink after a change of the theme too
    w.app.cfg.cursor_blink = false;
    w.hl.frames(&mut w.app, 2);
    crate::theme::apply(w.hl.ctx());
    w.hl.ctx().set_visuals(egui::Visuals::light());
    w.hl.frames(&mut w.app, 2);
    assert!(!w.hl.ctx().global_style().visuals.text_cursor.blink);
}

/// Every cause that asked for a frame and every wait, for the message of a failed count (#1364).
fn named(asked: &crate::ui_test_support::Asked) -> String {
    format!("{} frames; causes {:?}; waits {:?}", asked.frames, asked.causes, asked.waits)
}

// spec: PERF-027, PERF-021, DEV-130
#[test]
fn perf_027_a_save_held_back_for_a_minute_is_tried_with_growing_waits_and_saved_at_once_after_the_release() {
    let mut w = W::new("autosave-backoff");
    let (rel, _) = w.type_into_start_note("\nheld back for a minute\n");
    let hold = w.app.sync.tree.clone();
    let held = hold.try_hold().expect("the lock is free");
    let asked = w.run(Duration::from_secs(60));
    assert!(w.app.notes[&rel].dirty, "a sync holds the tree: nothing is saved into the middle of it");
    // the waits grow (0.1, 0.2, 0.4 ... 3.2 s, then 5 s each): about 17 tries, not 600 at a tenth of a second
    assert!(asked.frames <= 25, "{} frames in a minute of a held save; causes {:?}; waits {:?}; notices {:?}", asked.frames, asked.causes, asked.waits, w.app.toasts);
    drop(held);
    // the release wakes the window: the save is in the first frame after it, with no wait of the backoff in between (PERF-027)
    w.hl.frames(&mut w.app, 1);
    assert!(!w.app.notes[&rel].dirty, "saved by the first frame after the release");
}

// spec: PERF-027, PERF-023, DEV-130
#[test]
fn perf_027_a_polled_window_polls_every_three_seconds_and_not_every_tenth_of_a_second() {
    let mut w = W::polled("idle-polled");
    w.app.open(Path::new("Start here.md"), false);
    w.quiet();
    let asked = w.run(Duration::from_secs(60));
    // the scan of the vault folder is due every 3 s (twenty in a minute) and a frame takes in its result, so a few frames each
    let short = asked.waits.iter().filter(|d| **d < Duration::from_secs(1)).count();
    assert!(short <= 6, "waits of under a second: {short}; {}; notices {:?}", named(&asked), w.app.toasts);
    assert!(asked.frames <= 20 * 4, "{}", named(&asked));
}

// spec: DATA-022
#[test]
fn data_022_a_window_shows_what_is_told_for_the_process() {
    let mut w = W::new("idle-told");
    // as the window of the program does: the other windows of this test process leave these notices alone
    w.app.process_notices = true;
    let said = format!("told to the window of {}", w.dir.display());
    crate::device_local::tell(vec![said.clone()]);
    w.hl.frames(&mut w.app, 1);
    assert!(w.app.toasts.iter().any(|(m, _)| *m == said), "{:?}", w.app.toasts);
}
