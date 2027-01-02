//! The rescan on a worker thread (NET-013): the frame does not wait for it, one scan runs at a
//! time, and the result of a scan that has gone stale changes nothing.

use super::rescan::{scan, DrawingProbe, Outcome};
use super::*;
use crate::vault::ScanInput;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

fn app_in(tag: &str, files: &[(&str, &[u8])]) -> (ShaleApp, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("rescan-{tag}"));
    for (name, bytes) in files {
        crate::fsutil::write_atomic(&d.join(name), bytes).unwrap();
    }
    let app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    (app, d)
}

/// Control over the scan of one test: it waits for `start`, scans, says so on `scanned`, and
/// hands its result over when `done` is sent. `calls` counts the scans begun.
struct Gates {
    start: Sender<()>,
    scanned: Receiver<()>,
    done: Sender<()>,
    calls: Arc<AtomicUsize>,
}

impl Gates {
    fn new(app: &mut ShaleApp) -> Gates {
        let (start, start_rx) = channel::<()>();
        let (scanned_tx, scanned) = channel::<()>();
        let (done, done_rx) = channel::<()>();
        let calls = Arc::new(AtomicUsize::new(0));
        let (start_rx, scanned_tx, done_rx, n) = (Mutex::new(start_rx), Mutex::new(scanned_tx), Mutex::new(done_rx), calls.clone());
        app.rescan.with_runner(move |input: ScanInput, probes: Vec<DrawingProbe>| {
            n.fetch_add(1, Ordering::SeqCst);
            start_rx.lock().unwrap().recv_timeout(test_dir::HANG_GUARD).expect("the test lets the scan start");
            let out: Outcome = scan(input, probes);
            let _ = scanned_tx.lock().unwrap().send(());
            let _ = done_rx.lock().unwrap().recv_timeout(test_dir::HANG_GUARD);
            out
        });
        Gates { start, scanned, done, calls }
    }

    /// Let the scan run and wait until it has read the files.
    fn scan_now(&self) {
        self.start.send(()).unwrap();
        self.scanned.recv_timeout(test_dir::HANG_GUARD).expect("the scan ends");
    }

    fn deliver(&self) {
        self.done.send(()).unwrap();
    }
}

fn frame(app: &mut ShaleApp, ctx: &egui::Context) {
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.run_frame(ui));
    out.textures_delta.clear();
}

/// Run frames until `ready` holds.
fn frames_until(app: &mut ShaleApp, what: &str, mut ready: impl FnMut(&ShaleApp) -> bool) {
    let ctx = egui::Context::default();
    let end = Instant::now() + test_dir::HANG_GUARD;
    while !ready(app) {
        frame(app, &ctx);
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn type_text(app: &mut ShaleApp, rel: &str, text: &str) {
    let doc = app.notes.get_mut(Path::new(rel)).unwrap();
    doc.text = text.to_string().into();
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    app.vault.as_mut().unwrap().set_note_text(Path::new(rel), text);
}

fn write(d: &Path, name: &str, text: &str) {
    crate::fsutil::write_atomic(&d.join(name), text.as_bytes()).unwrap();
}

// spec: NET-013
#[test]
fn net_013_the_frame_does_not_wait_for_the_scan_and_the_change_arrives_when_it_is_done() {
    let (mut app, d) = app_in("frame", &[("N.md", b"one\n")]);
    app.open(Path::new("N.md"), false);
    let gates = Gates::new(&mut app);
    write(&d, "N.md", "two\n");
    app.rescan.due_now();
    let ctx = egui::Context::default();
    let began = Instant::now();
    frame(&mut app, &ctx);
    assert!(began.elapsed() < Duration::from_secs(60), "the frame waited for the scan (the scan is held shut: a guard against a hang, DEV-130)");
    assert!(app.rescan.in_flight(), "the scan runs in the background");
    assert_eq!(app.notes[Path::new("N.md")].text, "one\n", "nothing is applied before the scan is done");
    gates.scan_now();
    gates.deliver();
    frames_until(&mut app, "the change did not arrive", |a| a.notes[Path::new("N.md")].text == "two\n");
    assert!(!app.notes[Path::new("N.md")].dirty);
    assert!(!app.rescan.in_flight());
}

// spec: NET-013, DATA-002
#[test]
fn net_013_an_outside_change_is_reloaded_by_the_frames_alone() {
    let (mut app, d) = app_in("settle", &[("N.md", b"one\n")]);
    app.open(Path::new("N.md"), false);
    write(&d, "N.md", "two\n");
    app.rescan.due_now();
    frames_until(&mut app, "the change did not arrive", |a| a.notes[Path::new("N.md")].text == "two\n");
    write(&d, "New.md", "fresh\n");
    app.rescan.due_now();
    frames_until(&mut app, "the new note did not arrive", |a| a.vault.as_ref().unwrap().notes.contains_key(Path::new("New.md")));
}

// spec: VAULT-005, NET-013
#[test]
fn vault_005_a_scan_starts_when_the_3_seconds_have_passed_and_not_before() {
    assert_eq!(crate::vault::RESCAN_EVERY, Duration::from_secs(3));
    let (mut app, _d) = app_in("three-seconds", &[("N.md", b"one\n")]);
    let gates = Gates::new(&mut app);
    let ctx = egui::Context::default();
    // a scan has just begun: the frames that follow start none
    app.rescan.postpone();
    for _ in 0..3 {
        frame(&mut app, &ctx);
    }
    assert!(!app.rescan.in_flight(), "no scan before the interval is over");
    // the interval is over: the next frame starts the scan
    app.rescan.due_now();
    frame(&mut app, &ctx);
    assert!(app.rescan.in_flight(), "a scan after the interval");
    gates.scan_now();
    assert_eq!(gates.calls.load(Ordering::SeqCst), 1);
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
    // and then it waits again
    app.rescan.postpone();
    frame(&mut app, &ctx);
    assert!(!app.rescan.in_flight());
    assert_eq!(gates.calls.load(Ordering::SeqCst), 1);
}

// spec: NET-013
#[test]
fn net_013_only_one_scan_runs_at_a_time() {
    let (mut app, _d) = app_in("single", &[("N.md", b"one\n")]);
    let gates = Gates::new(&mut app);
    let ctx = egui::Context::default();
    // the first scan has begun (its worker thread may be slow to get going)
    let end = Instant::now() + test_dir::HANG_GUARD;
    while gates.calls.load(Ordering::SeqCst) == 0 {
        app.rescan.due_now();
        frame(&mut app, &ctx);
        assert!(Instant::now() < end, "the first scan did not begin");
        std::thread::sleep(Duration::from_millis(5));
    }
    // while it runs, more frames with a scan due must not begin another
    for _ in 0..10 {
        app.rescan.due_now();
        frame(&mut app, &ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(gates.calls.load(Ordering::SeqCst), 1, "a second scan began while the first was running");
    app.rescan.postpone();
    gates.scan_now();
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
    assert_eq!(gates.calls.load(Ordering::SeqCst), 1);
}

// spec: NET-013, DATA-002
#[test]
fn net_013_a_result_does_not_overwrite_an_unsaved_edit() {
    let (mut app, d) = app_in("unsaved", &[("N.md", b"one\n")]);
    app.open(Path::new("N.md"), false);
    let gates = Gates::new(&mut app);
    write(&d, "N.md", "two\n");
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    gates.scan_now();
    // typed while the scan was running, not saved yet (the frames below must not autosave it)
    type_text(&mut app, "N.md", "mine\n");
    app.notes.get_mut(Path::new("N.md")).unwrap().last_edit = Instant::now() + Duration::from_secs(60);
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
    let doc = &app.notes[Path::new("N.md")];
    assert_eq!((doc.text.as_str(), doc.dirty), ("mine\n", true), "the unsaved edit stays");
    // and it is saved as a conflict copy, not over the outside change (DATA-003)
    app.notes.get_mut(Path::new("N.md")).unwrap().last_edit = Instant::now() - Duration::from_secs(5);
    app.autosave();
    assert_eq!(std::fs::read_to_string(d.join("N.md")).unwrap(), "two\n");
}

// spec: NET-013
#[test]
fn net_013_a_result_does_not_overwrite_a_note_saved_while_the_scan_ran() {
    let (mut app, d) = app_in("saved", &[("N.md", b"one\n")]);
    app.open(Path::new("N.md"), false);
    let gates = Gates::new(&mut app);
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    // saved while the scan has not looked yet, and again after it read that save
    type_text(&mut app, "N.md", "two\n");
    app.autosave();
    gates.scan_now();
    type_text(&mut app, "N.md", "three\n");
    app.autosave();
    assert!(!app.notes[Path::new("N.md")].dirty);
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
    assert_eq!(crate::note_props::unstamped(&app.notes[Path::new("N.md")].text), "three\n", "the older read does not replace the newer save");
    assert_eq!(crate::note_props::unstamped(&app.vault.as_ref().unwrap().notes[Path::new("N.md")].text), "three\n");
    assert_eq!(crate::note_props::unstamped(&std::fs::read_to_string(d.join("N.md")).unwrap()), "three\n");
}

// spec: NET-013
#[test]
fn net_013_a_result_does_not_overwrite_a_drawing_saved_while_the_scan_ran() {
    let scene = |n: usize| {
        let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
        s.elements.truncate(n);
        s.to_json()
    };
    let (mut app, _d) = app_in("drawing", &[("D.excalidraw", scene(3).as_bytes())]);
    let rel = PathBuf::from("D.excalidraw");
    app.open(&rel, false);
    let gates = Gates::new(&mut app);
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    gates.scan_now();
    // the drawing is edited and saved after the scan read the file
    let doc = app.drawings.get_mut(&rel).unwrap();
    doc.scene.elements.truncate(1);
    doc.dirty = true;
    app.save_drawing(crate::git::TreeGuard::shared_test(), &rel);
    assert!(!app.drawings[&rel].dirty);
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
    assert_eq!(app.drawings[&rel].scene.elements.len(), 1, "the older read does not replace the saved drawing");
}

// spec: NET-013, DATA-002, DATA-003
#[test]
fn net_013_a_result_does_not_overwrite_a_drawing_edited_while_the_scan_ran() {
    let scene = |n: usize| {
        let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
        s.elements.truncate(n);
        s.to_json()
    };
    let (mut app, d) = app_in("drawing-edited", &[("D.excalidraw", scene(3).as_bytes())]);
    let rel = PathBuf::from("D.excalidraw");
    app.open(&rel, false);
    let gates = Gates::new(&mut app);
    let theirs = scene(2);
    write(&d, "D.excalidraw", &theirs);
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    gates.scan_now();
    // the scan has read the other program's version; the drawing was clean then and is edited only now, not saved yet
    let doc = app.drawings.get_mut(&rel).unwrap();
    assert!(!doc.dirty && doc.scene.elements.len() == 3, "nothing was applied yet");
    doc.scene.elements.truncate(1);
    doc.dirty = true;
    doc.last_edit = Instant::now() + Duration::from_secs(60);
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
    let doc = &app.drawings[&rel];
    assert_eq!((doc.scene.elements.len(), doc.dirty), (1, true), "the unsaved edit stays");
    assert_eq!(crate::fsutil::read_to_string(d.join("D.excalidraw")).unwrap(), theirs, "and the other version too");
}

// spec: NET-013
#[test]
fn net_013_a_result_for_another_vault_is_dropped_and_the_new_vault_is_scanned() {
    let (mut app, _d) = app_in("switch", &[("Old.md", b"old\n")]);
    let other = test_dir::TestDir::new("rescan-switch2");
    write(&other, "New.md", "new\n");
    let gates = Gates::new(&mut app);
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    gates.scan_now();
    *app.vault = Some(Vault::open(&other).unwrap());
    gates.deliver();
    frames_until(&mut app, "the old scan was not dropped", |a| !a.rescan.in_flight());
    let v = app.vault.as_ref().unwrap();
    assert!(v.notes.contains_key(Path::new("New.md")) && !v.notes.contains_key(Path::new("Old.md")), "the new vault is untouched");
    // closed: nothing to apply to
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    *app.vault = None;
    gates.scan_now();
    gates.deliver();
    frames_until(&mut app, "the scan of the closed vault did not end", |a| !a.rescan.in_flight());
    assert!(app.vault.is_none());
}

// spec: NET-013
#[test]
fn net_013_a_result_from_before_a_rename_is_dropped_and_the_next_scan_shows_the_new_state() {
    let (mut app, _d) = app_in("rename", &[("A.md", b"a\n")]);
    let gates = Gates::new(&mut app);
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    gates.scan_now();
    app.rename(Path::new("A.md"), "B").unwrap();
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
    let v = app.vault.as_ref().unwrap();
    assert!(v.notes.contains_key(Path::new("B.md")) && !v.notes.contains_key(Path::new("A.md")), "the old file list did not come back");
}

/// How often another thread (a job, not a frame of the test) asked a context for a frame at once.
fn wakes_of(ctx: &egui::Context) -> Arc<AtomicUsize> {
    let n = Arc::new(AtomicUsize::new(0));
    let (count, frames) = (n.clone(), std::thread::current().id());
    ctx.set_repaint_observer(move |info| {
        if info.delay.is_zero() && std::thread::current().id() != frames {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    n
}

/// Start a scan that finds nothing new or, with `change`, what was changed before it looks; `late` frames come while it runs, when the next one is
/// due already. The wakes its end made; the result is not taken in yet.
fn wakes_of_a_scan(app: &mut ShaleApp, gates: &Gates, change: impl FnOnce(), late: bool) -> usize {
    // the other jobs of the window wake it at their end too: they are over first
    app.rescan.postpone();
    // two looks in a row with nothing running, so a frame between them: what a frame made due (a scan that was taken in lets the media of the vault be read
    // again) is only started by the next frame, and that job would wake `ctx` at its end
    let mut quiet = 0;
    frames_until(app, "the jobs of the window did not end", |a| {
        quiet = if a.busy_jobs().is_empty() { quiet + 1 } else { 0 };
        quiet == 2
    });
    let ctx = egui::Context::default();
    app.rescan.due_now();
    frame(app, &ctx);
    assert!(app.rescan.in_flight());
    assert_eq!(app.busy_jobs(), ["the rescan of the vault"], "only the scan can wake the window");
    if late {
        app.rescan.due_now();
        frame(app, &ctx);
    }
    change();
    gates.scan_now();
    let wakes = wakes_of(&ctx);
    gates.deliver();
    crate::ui_test_support::poll_until("the job of the scan is over", || app.rescan.job_over());
    wakes.load(Ordering::SeqCst)
}

// spec: NET-013, PERF-024
#[test]
fn net_013_a_scan_wakes_the_window_only_when_it_brings_something_or_a_frame_waits_for_its_end() {
    let (mut app, d) = app_in("quiet-end", &[("N.md", b"one\n")]);
    app.open(Path::new("N.md"), false);
    // the vault is polled, and a first scan was applied: the next ones are compared with it
    frames_until(&mut app, "the vault is not polled", |a| a.rescan.watch.mode_name() == "polling");
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    frames_until(&mut app, "the first scan did not end", |a| !a.rescan.in_flight() && !a.rescan.watch.is_pending());
    let gates = Gates::new(&mut app);
    // (no scan of this test is slow enough to be listed, also on a loaded machine)
    app.rescan.list_after(Duration::from_secs(3600));
    let end = |app: &mut ShaleApp| frames_until(app, "the result was not taken in", |a| !a.rescan.in_flight());
    assert_eq!(wakes_of_a_scan(&mut app, &gates, || {}, false), 0, "nothing new: no frame for it");
    assert!(app.rescan.next_due().is_some(), "a vault that is polled has its next scan as a due time, though the result was not taken in");
    app.rescan.postpone();
    end(&mut app);
    // what another program wrote arrives with no frame in between
    assert!(wakes_of_a_scan(&mut app, &gates, || write(&d, "N.md", "two, written outside\n"), false) > 0, "a change wakes the window");
    app.rescan.postpone();
    end(&mut app);
    assert_eq!(app.notes[Path::new("N.md")].text, "two, written outside\n");
    // the next scan was due while this one ran (the watcher said something, or the poll): its end is waited for
    assert!(wakes_of_a_scan(&mut app, &gates, || {}, true) > 0, "a frame waits for the end of the scan");
    app.rescan.postpone();
    end(&mut app);
}

// spec: NET-013, JOB-022, PERF-024
#[test]
fn net_013_a_scan_that_takes_long_enough_to_be_listed_wakes_the_window_while_it_runs() {
    let (mut app, _d) = app_in("listed-wake", &[("N.md", b"one\n")]);
    let gates = Gates::new(&mut app);
    app.rescan.postpone();
    frames_until(&mut app, "the jobs of the window did not end", |a| a.busy_jobs().is_empty());
    app.rescan.list_after(Duration::ZERO);
    let ctx = egui::Context::default();
    app.rescan.due_now();
    let wakes = wakes_of(&ctx);
    frame(&mut app, &ctx);
    // the scan is held by its gate: only the time at which it is listed can wake the window
    crate::ui_test_support::poll_until("the window was woken to list the scan", || wakes.load(Ordering::SeqCst) > 0);
    assert!(app.rescan.in_flight() && !app.rescan.job_over());
    gates.scan_now();
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
}

// spec: NET-013, JOB-022
#[test]
fn net_013_a_scan_is_a_task_that_is_listed_only_when_it_takes_two_seconds() {
    use super::rescan::VAULT_RESCAN;
    let (mut app, _d) = app_in("listed", &[("N.md", b"one\n")]);
    let gates = Gates::new(&mut app);
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    assert!(app.rescan.in_flight());
    let info = app.busy.info(&VAULT_RESCAN).expect("the scan is a task from its start");
    assert_eq!((info.label.as_str(), info.cancellable), ("Reading the vault folder…", false));
    // the clock is given: the scan is held by the gate, nothing waits for two seconds. Only the scan is looked at: other tasks of the window that began at the
    // opening of the vault (counting who is linked most, PPL) have their own two seconds
    let scans = |at: std::time::Instant| app.busy.list_at(at).into_iter().filter(|t| t.label == info.label).count();
    assert_eq!(scans(info.started), 0, "a scan that has just begun is nothing to show");
    assert_eq!(scans(info.started + Duration::from_millis(1999)), 0);
    assert_eq!(scans(info.started + Duration::from_secs(2)), 1, "listed once it takes two seconds");
    gates.scan_now();
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
    assert!(app.busy.info(&VAULT_RESCAN).is_none() && !app.busy.list_at(info.started + Duration::from_secs(60)).iter().any(|t| t.label == info.label), "gone with the scan");
}

// spec: NET-013, JOB-022, VAULT-037
#[test]
fn net_013_the_task_of_a_scan_ends_when_the_vault_is_dropped_and_the_new_vault_can_be_scanned() {
    use super::rescan::VAULT_RESCAN;
    let (mut app, _d) = app_in("task-switch", &[("N.md", b"one\n")]);
    let gates = Gates::new(&mut app);
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    assert!(app.busy.is_running(&VAULT_RESCAN));
    app.drop_vault_state();
    assert!(!app.busy.is_running(&VAULT_RESCAN), "the old vault's scan is no task of the window any more");
    // the new vault's scan begins though the old worker still holds on
    app.rescan.due_now();
    frame(&mut app, &egui::Context::default());
    assert!(app.busy.is_running(&VAULT_RESCAN) && app.rescan.in_flight());
    gates.scan_now();
    gates.scan_now();
    gates.deliver();
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
}

// The file watching (NET-020, NET-021): a fake watcher whose events the test sends itself.

use super::rescan_watch::{Source, WatchState, QUIET, QUIET_MAX, RESCAN_SLOW};
use crate::vault_watch::{Signal, Sink, StartError};

/// A watcher source for a test: the sink the app gave the watcher, and how often one was started.
struct Fake {
    sink: Arc<Mutex<Option<Sink>>>,
    starts: Arc<AtomicUsize>,
}

impl Fake {
    /// `network`: the reason the folder is a share; `fails`: the watcher cannot start.
    fn install(app: &mut ShaleApp, network: Option<&'static str>, fails: bool) -> Fake {
        let (sink, starts) = (Arc::new(Mutex::new(None)), Arc::new(AtomicUsize::new(0)));
        let (s, n) = (sink.clone(), starts.clone());
        app.rescan.watch.with_source(Source::with(
            move |_| network.map(String::from),
            move |_, got| {
                n.fetch_add(1, Ordering::SeqCst);
                if fails {
                    return Err(StartError { reason: "no more watches".into(), hint: Some("raise fs.inotify.max_user_watches".into()) });
                }
                *s.lock().unwrap() = Some(got);
                Ok(Box::new(()))
            },
        ));
        Fake { sink, starts }
    }

    fn send(&self, signal: Signal) {
        let sink = self.sink.lock().unwrap().clone().expect("a watcher was started");
        sink(signal);
    }
}

/// A vault with an open note and a watcher in the state `mode`, with the scan that follows the start of a watcher done.
fn watched(tag: &str, network: Option<&'static str>, fails: bool, mode: &'static str) -> (ShaleApp, test_dir::TestDir, Fake, egui::Context) {
    let (mut app, d) = app_in(tag, &[("N.md", b"one\n")]);
    app.open(Path::new("N.md"), false);
    let fake = Fake::install(&mut app, network, fails);
    frames_until(&mut app, "the watcher did not reach its state", |a| a.rescan.watch.mode_name() == mode);
    frames_until(&mut app, "the scan at the start did not end", |a| !a.rescan.in_flight() && !a.rescan.watch.is_pending());
    (app, d, fake, egui::Context::default())
}

// spec: NET-020, DATA-002
#[test]
fn net_020_an_event_starts_a_scan_after_the_quiet_time_not_before() {
    let (mut app, d, fake, ctx) = watched("quiet", None, false, "watching");
    assert_eq!(fake.starts.load(Ordering::SeqCst), 1);
    let gates = Gates::new(&mut app);
    app.rescan.postpone();
    write(&d, "New.md", "fresh\n");
    fake.send(Signal::Changed(vec![d.join("New.md")]));
    frame(&mut app, &ctx);
    // the quiet time is checked against a clock that is passed in, not waited for
    let (first, last) = app.rescan.watch.burst().expect("the event is taken in");
    assert!(!app.rescan.watch.is_due_at(last + QUIET - Duration::from_millis(1)));
    assert!(app.rescan.watch.is_due_at(last + QUIET));
    // a burst that never stops is scanned after 2 s all the same
    let almost = first + QUIET_MAX - Duration::from_millis(1);
    app.rescan.watch.set_burst(first, almost);
    assert!(!app.rescan.watch.is_due_at(almost), "an event a moment ago and the burst not yet 2 s old");
    assert!(app.rescan.watch.is_due_at(first + QUIET_MAX), "the burst is 2 s old");
    app.rescan.watch.set_burst(first, last);
    // the quiet time is over: the scan starts, and it is the scan of NET-013
    app.rescan.watch.settle();
    frame(&mut app, &ctx);
    assert!(app.rescan.in_flight());
    gates.scan_now();
    gates.deliver();
    frames_until(&mut app, "the new note did not arrive", |a| a.vault.as_ref().unwrap().notes.contains_key(Path::new("New.md")));
    assert!(!app.rescan.watch.is_pending(), "the scan took the events in");
    assert_eq!(gates.calls.load(Ordering::SeqCst), 1);
}

// spec: NET-021, NET-020, VAULT-005
#[test]
fn net_021_with_a_watcher_the_poll_waits_30_seconds_and_without_one_3() {
    assert_eq!(RESCAN_SLOW, Duration::from_secs(30));
    let (mut app, _d, _fake, ctx) = watched("slow", None, false, "watching");
    assert_eq!(app.rescan.interval(), Duration::from_secs(30));
    let gates = Gates::new(&mut app);
    app.rescan.age(Duration::from_secs(10));
    frame(&mut app, &ctx);
    assert!(!app.rescan.in_flight(), "10 s are no reason to scan while the watcher runs");
    app.rescan.age(Duration::from_secs(31));
    frame(&mut app, &ctx);
    assert!(app.rescan.in_flight(), "the slow poll catches what the watcher missed");
    gates.scan_now();
    gates.deliver();
    frames_until(&mut app, "the scan did not end", |a| !a.rescan.in_flight());
    assert_eq!(gates.calls.load(Ordering::SeqCst), 1);
}

// spec: NET-021
#[test]
fn net_021_an_overflow_starts_a_scan_at_once() {
    let (mut app, d, fake, ctx) = watched("overflow", None, false, "watching");
    let gates = Gates::new(&mut app);
    app.rescan.postpone();
    write(&d, "Lost.md", "no event came\n");
    fake.send(Signal::Rescan);
    frame(&mut app, &ctx);
    assert!(app.rescan.in_flight(), "no quiet time after an overflow");
    gates.scan_now();
    gates.deliver();
    frames_until(&mut app, "the note was not found", |a| a.vault.as_ref().unwrap().notes.contains_key(Path::new("Lost.md")));
    assert_eq!(app.rescan.watch.mode_name(), "watching", "the watcher goes on");
}

// spec: NET-021
#[test]
fn net_021_a_network_share_is_polled_every_3_seconds_and_no_watcher_starts() {
    let (mut app, d, fake, _ctx) = watched("share", Some("the vault is on a network folder (nfs4)"), false, "polling");
    assert_eq!(fake.starts.load(Ordering::SeqCst), 0, "no watcher on a share");
    assert_eq!(app.rescan.interval(), Duration::from_secs(3));
    write(&d, "Remote.md", "from another machine\n");
    app.rescan.age(Duration::from_secs(4));
    frames_until(&mut app, "the 3 s poll did not find the note", |a| a.vault.as_ref().unwrap().notes.contains_key(Path::new("Remote.md")));
}

// spec: NET-021
#[test]
fn net_021_a_watcher_that_cannot_start_leaves_the_3_second_poll() {
    let (mut app, d, fake, _ctx) = watched("cannot-start", None, true, "polling");
    assert_eq!(fake.starts.load(Ordering::SeqCst), 1, "it was tried");
    assert_eq!(app.rescan.interval(), Duration::from_secs(3));
    write(&d, "Poll.md", "found by the poll\n");
    app.rescan.age(Duration::from_secs(4));
    frames_until(&mut app, "the 3 s poll did not find the note", |a| a.vault.as_ref().unwrap().notes.contains_key(Path::new("Poll.md")));
}

// spec: NET-021
#[test]
fn net_021_a_watcher_error_falls_back_to_the_3_second_poll() {
    let (mut app, d, fake, _ctx) = watched("error", None, false, "watching");
    write(&d, "Before.md", "written before the error\n");
    fake.send(Signal::Failed("the watch was removed".into()));
    frames_until(&mut app, "the scan after the error did not find the note", |a| a.vault.as_ref().unwrap().notes.contains_key(Path::new("Before.md")));
    assert_eq!(app.rescan.watch.mode_name(), "polling");
    assert_eq!(app.rescan.interval(), Duration::from_secs(3));
}

// spec: NET-022
#[test]
fn net_022_a_running_watcher_is_reported_as_watched() {
    let (app, _d, _fake, _ctx) = watched("state-watched", None, false, "watching");
    assert_eq!(app.vault_watch_state(), WatchState::Watched);
    assert!(ShaleApp::watching_text(&app.vault_watch_state()).contains("30 seconds"));
}

// spec: NET-022
#[test]
fn net_022_a_share_is_reported_as_polled_with_its_reason_and_no_hint() {
    let (app, _d, _fake, _ctx) = watched("state-share", Some("the vault is on a network folder (nfs4)"), false, "polling");
    assert_eq!(app.vault_watch_state(), WatchState::Polled { reason: "the vault is on a network folder (nfs4)".into(), hint: None });
    assert!(ShaleApp::watching_text(&app.vault_watch_state()).contains("3 seconds"));
}

// spec: NET-022
#[test]
fn net_022_a_watcher_that_cannot_start_is_reported_with_the_system_s_reason_and_hint() {
    let (app, _d, _fake, _ctx) = watched("state-cannot", None, true, "polling");
    assert_eq!(app.vault_watch_state(), WatchState::Polled { reason: "no more watches".into(), hint: Some("raise fs.inotify.max_user_watches".into()) });
}

// spec: NET-022
#[test]
fn net_022_a_watcher_error_is_reported_as_the_reason_of_the_poll() {
    let (mut app, _d, fake, _ctx) = watched("state-error", None, false, "watching");
    fake.send(Signal::Failed("the watch was removed".into()));
    frames_until(&mut app, "the error did not switch to the poll", |a| a.rescan.watch.mode_name() == "polling");
    match app.vault_watch_state() {
        WatchState::Polled { reason, hint } => {
            assert!(reason.contains("the watch was removed"), "{reason}");
            assert_eq!(hint, None);
        }
        other => panic!("expected the poll, got {other:?}"),
    }
}

// spec: NET-020, DATA-003
#[test]
fn net_020_shales_own_save_is_not_an_outside_change() {
    let (mut app, d, fake, ctx) = watched("echo", None, false, "watching");
    type_text(&mut app, "N.md", "my text\n");
    app.autosave();
    assert!(!app.notes[Path::new("N.md")].dirty, "saved");
    // the system reports Shale's own write like any other
    fake.send(Signal::Changed(vec![d.join("N.md")]));
    frame(&mut app, &ctx);
    app.rescan.watch.settle();
    frames_until(&mut app, "the scan after the event did not run", |a| !a.rescan.in_flight() && !a.rescan.watch.is_pending());
    let doc = &app.notes[Path::new("N.md")];
    assert!(!doc.dirty);
    assert_eq!(crate::note_props::unstamped(&doc.text), "my text\n", "the buffer is not reloaded from its own file");
    let mut files: Vec<String> = std::fs::read_dir(&*d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    files.sort();
    assert_eq!(files, ["N.md"], "no conflict copy of an echo");
    assert!(!app.toasts.iter().any(|(t, _)| t.contains("onflict")), "nothing is said about a conflict");
}

/// Count the scans that begin, without holding any of them back.
fn counting(app: &mut ShaleApp) -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let n = calls.clone();
    app.rescan.with_runner(move |input: ScanInput, probes: Vec<DrawingProbe>| {
        n.fetch_add(1, Ordering::SeqCst);
        scan(input, probes)
    });
    calls
}

/// Save the open note `rel` with `text` the way the autosave does.
fn save_note(app: &mut ShaleApp, rel: &str, text: &str) {
    type_text(app, rel, text);
    app.autosave();
    assert!(!app.notes[Path::new(rel)].dirty, "saved");
}

/// Send `paths` as one event, let the quiet time pass and run frames until nothing is left to do.
fn event_and_settle(app: &mut ShaleApp, fake: &Fake, ctx: &egui::Context, paths: Vec<PathBuf>) {
    fake.send(Signal::Changed(paths));
    frame(app, ctx);
    app.rescan.watch.settle();
    frame(app, ctx);
    frames_until(app, "the scan after the event did not end", |a| !a.rescan.in_flight() && !a.rescan.watch.is_pending());
}

// spec: NET-023, NET-020
#[test]
fn net_023_an_own_save_starts_no_scan_and_keeps_the_times_of_the_file_list() {
    let (mut app, d, fake, ctx) = watched("own-save", None, false, "watching");
    let calls = counting(&mut app);
    save_note(&mut app, "N.md", "my text\n");
    let disk = std::fs::metadata(d.join("N.md")).unwrap();
    // what a scan would put in the file list, held at the save
    assert_eq!(app.vault.as_ref().unwrap().file(Path::new("N.md")).unwrap().modified, disk.modified().ok());
    event_and_settle(&mut app, &fake, &ctx, vec![d.join("N.md")]);
    assert_eq!(calls.load(Ordering::SeqCst), 0, "the event of our own save is no reason to scan");
    assert!(!app.rescan.in_flight() && !app.rescan.watch.is_pending());
    // the same path twice in one event
    event_and_settle(&mut app, &fake, &ctx, vec![d.join("N.md"), d.join("N.md")]);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(app.notes[Path::new("N.md")].text.contains("my text"));
}

// spec: NET-023, DATA-002
#[test]
fn net_023_a_foreign_write_after_our_save_is_scanned_even_inside_one_timestamp_tick() {
    let (mut app, d, fake, ctx) = watched("foreign-after-save", None, false, "watching");
    let calls = counting(&mut app);
    save_note(&mut app, "N.md", "my text\n");
    event_and_settle(&mut app, &fake, &ctx, vec![d.join("N.md")]);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // another program replaces the file with text of the same length, and the file system gives
    // it the same modification time (coarse timestamps): the scan sees it by inode and change time
    let on_disk = std::fs::read_to_string(d.join("N.md")).unwrap();
    let before = std::fs::metadata(d.join("N.md")).unwrap().modified().unwrap();
    let theirs = on_disk.replace("my text", "MY TEXT");
    assert_eq!(theirs.len(), on_disk.len());
    crate::fsutil::write_atomic(&d.join("N.md"), theirs.as_bytes()).unwrap();
    std::fs::File::options().write(true).open(d.join("N.md")).unwrap().set_modified(before).unwrap();
    event_and_settle(&mut app, &fake, &ctx, vec![d.join("N.md")]);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the foreign write is scanned");
    assert!(app.notes[Path::new("N.md")].text.contains("MY TEXT"), "and the buffer follows it");
    // an in-place write of the same length, again with the old time. Windows has no inode change
    // time, so the stamp cannot tell this one (the content stamp of the save, DATA-003, can): Unix only
    #[cfg(unix)]
    {
        let ours = std::fs::read_to_string(d.join("N.md")).unwrap();
        std::fs::write(d.join("N.md"), ours.replace("MY TEXT", "my text")).unwrap();
        std::fs::File::options().write(true).open(d.join("N.md")).unwrap().set_modified(before).unwrap();
        event_and_settle(&mut app, &fake, &ctx, vec![d.join("N.md")]);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(app.notes[Path::new("N.md")].text.contains("my text"));
    }
}

// spec: NET-023
#[test]
fn net_023_a_deletion_and_a_rename_are_scanned() {
    let (mut app, d, fake, ctx) = watched("delete-rename", None, false, "watching");
    write(&d, "Gone.md", "to go\n");
    write(&d, "Old.md", "to rename\n");
    app.rescan();
    let calls = counting(&mut app);
    std::fs::remove_file(d.join("Gone.md")).unwrap();
    event_and_settle(&mut app, &fake, &ctx, vec![d.join("Gone.md")]);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "a deletion is scanned");
    assert!(!app.vault.as_ref().unwrap().notes.contains_key(Path::new("Gone.md")));
    std::fs::rename(d.join("Old.md"), d.join("New.md")).unwrap();
    // the old name and the new one, as the system names them in one event
    event_and_settle(&mut app, &fake, &ctx, vec![d.join("Old.md"), d.join("New.md")]);
    assert_eq!(calls.load(Ordering::SeqCst), 2, "a rename is scanned");
    let notes = &app.vault.as_ref().unwrap().notes;
    assert!(notes.contains_key(Path::new("New.md")) && !notes.contains_key(Path::new("Old.md")));
}

// spec: NET-023
#[test]
fn net_023_an_event_for_a_folder_or_several_files_scans_what_is_not_proven_ours() {
    let (mut app, d, fake, ctx) = watched("several", None, false, "watching");
    write(&d, "Two.md", "two\n");
    app.rescan();
    let calls = counting(&mut app);
    save_note(&mut app, "N.md", "mine\n");
    // two notes that are as the index holds them: nothing to scan
    event_and_settle(&mut app, &fake, &ctx, vec![d.join("N.md"), d.join("Two.md")]);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // one of them is ours, the other is new to the index: scanned
    write(&d, "Three.md", "from outside\n");
    event_and_settle(&mut app, &fake, &ctx, vec![d.join("N.md"), d.join("Three.md")]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(app.vault.as_ref().unwrap().notes.contains_key(Path::new("Three.md")));
    // a folder with a note in it, named by the folder only
    std::fs::create_dir(d.join("sub")).unwrap();
    write(&d.join("sub"), "Inner.md", "inside\n");
    event_and_settle(&mut app, &fake, &ctx, vec![d.join("sub")]);
    assert_eq!(calls.load(Ordering::SeqCst), 2, "a folder proves nothing");
    assert!(app.vault.as_ref().unwrap().notes.contains_key(&Path::new("sub").join("Inner.md")));
    // a path outside the vault proves nothing either
    event_and_settle(&mut app, &fake, &ctx, vec![std::env::temp_dir().join("elsewhere.md")]);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    // an event that names no path at all is scanned too
    event_and_settle(&mut app, &fake, &ctx, vec![]);
    assert_eq!(calls.load(Ordering::SeqCst), 4);
}

// spec: NET-023
#[test]
fn net_023_an_event_with_too_many_paths_is_scanned() {
    use super::rescan_watch::{echo_of_the_index, MAX_CHECKED_PATHS};
    let paths: Vec<PathBuf> = (0..=MAX_CHECKED_PATHS).map(|i| PathBuf::from(format!("n{i}.md"))).collect();
    let echo = |p: &[PathBuf], is_own: &dyn Fn(&Path) -> bool| echo_of_the_index(p, &mut 1000, &is_own);
    assert!(echo(&paths[..MAX_CHECKED_PATHS], &|_| true));
    assert!(!echo(&paths, &|_| true), "more paths than are checked");
    assert!(!echo(&[], &|_| true), "no path proves nothing");
    assert!(!echo(&paths[..2], &|p| p == paths[0]), "one path that is not proven is enough to scan");
    let mut budget = 1;
    assert!(!echo_of_the_index(&paths[..2], &mut budget, &|_| true), "more paths than the budget left");
    assert_eq!(budget, 1, "nothing was checked");
}

// spec: NET-023
#[test]
fn net_023_no_path_is_checked_once_a_scan_is_due_and_a_burst_checks_at_most_64_paths() {
    use super::rescan_watch::MAX_CHECKED_PER_TICK;
    assert_eq!(MAX_CHECKED_PER_TICK, 64);
    let (mut app, d, fake, ctx) = watched("budget", None, false, "watching");
    let (uid, root) = {
        let v = app.vault.as_ref().unwrap();
        (v.uid, v.root.clone())
    };
    let calls = AtomicUsize::new(0);
    // one foreign event, then many more: the scan is due, so none of the others is checked
    fake.send(Signal::Changed(vec![d.join("Foreign.md")]));
    for i in 0..50 {
        fake.send(Signal::Changed(vec![d.join(format!("n{i}.md")), d.join("N.md")]));
    }
    app.rescan.watch.tick(uid, &root, &ctx, |_| {
        calls.fetch_add(1, Ordering::SeqCst);
        false
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1, "only the first event was checked");
    assert!(app.rescan.watch.is_pending());
    // a burst of events that all pass: the budget of one frame is spent, the rest counts as a change
    app.rescan.watch.scan_started();
    calls.store(0, Ordering::SeqCst);
    for i in 0..MAX_CHECKED_PER_TICK {
        fake.send(Signal::Changed(vec![d.join(format!("own{i}.md"))]));
    }
    app.rescan.watch.tick(uid, &root, &ctx, |_| {
        calls.fetch_add(1, Ordering::SeqCst);
        true
    });
    assert_eq!(calls.load(Ordering::SeqCst), MAX_CHECKED_PER_TICK);
    assert!(!app.rescan.watch.is_pending(), "64 paths are within the budget and all are ours");
    fake.send(Signal::Changed(vec![d.join("own-one-more.md")]));
    for i in 0..MAX_CHECKED_PER_TICK {
        fake.send(Signal::Changed(vec![d.join(format!("again{i}.md"))]));
    }
    calls.store(0, Ordering::SeqCst);
    app.rescan.watch.tick(uid, &root, &ctx, |_| {
        calls.fetch_add(1, Ordering::SeqCst);
        true
    });
    assert_eq!(calls.load(Ordering::SeqCst), MAX_CHECKED_PER_TICK, "the cap holds");
    assert!(app.rescan.watch.is_pending(), "beyond the cap an event counts as a change");
}

// spec: IMP-100, JOB-022
#[test]
fn imp_100_the_first_read_of_the_media_is_listed_only_when_it_takes_two_seconds() {
    use super::media_index::MEDIA_HASH_INDEX;
    let pdf = vec![7u8; 8 * 1024];
    let files: Vec<(String, Vec<u8>)> = (0..300u32).map(|i| (format!("f{i}.pdf"), [pdf.as_slice(), &i.to_le_bytes()].concat())).collect();
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let (mut app, d) = app_in("media-listed", &refs);
    // the files lie in the vault root: the index lists all media, reuse is limited elsewhere (IMP-107)
    assert!(!crate::media::dedup::is_complete(d.path()), "a new vault has no index yet");
    app.media_index_tick(&egui::Context::default());
    // the read runs on its own: right after it begins it is not in the indicator
    let media = |list: Vec<crate::busy::TaskInfo>| list.into_iter().filter(|t| t.label.starts_with("Reading the media of the vault")).count();
    assert_eq!(media(app.busy.list()), 0, "{:?}", app.busy.list());
    if let Some(info) = app.busy.info(&MEDIA_HASH_INDEX) {
        assert_eq!(media(app.busy.list_at(info.started + Duration::from_millis(1999))), 0);
        assert_eq!(media(app.busy.list_at(info.started + Duration::from_secs(2))), 1, "listed once it takes two seconds");
    }
    // the read writes its index in the vault: wait for it, or it makes the folder again after the test removed it (DEV-052)
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while app.busy.info(&MEDIA_HASH_INDEX).is_some() {
        assert!(std::time::Instant::now() < end, "the read of the media did not end");
        app.media_index_tick(&egui::Context::default());
        std::thread::sleep(Duration::from_millis(10));
    }
}

// spec: PERF-096, NET-020
#[test]
fn perf_096_a_job_that_writes_many_files_wakes_the_window_once_not_for_each_event() {
    let (mut app, d) = app_in("flood", &[("N.md", b"one\n")]);
    let fake = Fake::install(&mut app, None, false);
    // the frames run in the context the watcher is armed with
    let ctx = egui::Context::default();
    crate::ui_test_support::poll_until("the watcher did not start", || {
        frame(&mut app, &ctx);
        app.rescan.watch.watching() && !app.rescan.in_flight() && !app.rescan.watch.is_pending()
    });
    let gates = Gates::new(&mut app);
    app.rescan.postpone();
    let asked = Arc::new(AtomicUsize::new(0));
    // only the requests of the events, which the test sends from its own thread
    let (count, sender) = (asked.clone(), std::thread::current().id());
    ctx.set_repaint_observer(move |info| {
        if info.delay.is_zero() && std::thread::current().id() == sender {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let event = |n: usize| Signal::Changed(vec![d.join(format!("W{n}.md"))]);
    for n in 0..1000 {
        fake.send(event(n));
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1, "one picture for a thousand events");
    // an overflow is always told
    fake.send(Signal::Rescan);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    // the scan starts and takes the events in: the next event wakes the window again, and only the first one
    frame(&mut app, &ctx);
    assert!(app.rescan.in_flight());
    asked.store(0, Ordering::SeqCst);
    fake.send(event(1000));
    fake.send(event(1001));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    gates.scan_now();
    gates.deliver();
}
