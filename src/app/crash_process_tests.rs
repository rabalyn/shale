//! A real panic of the window's thread (CRASH-001, CRASH-002, CRASH-006, CRASH-011, #1451): the test starts its own test program again as a child (`child` below, which does
//! nothing without the variable). The child installs the panic hook, opens a window of the app on a vault in the parent's folder with unsaved text in a note, and panics
//! inside `crash::guard` as `main` does. The parent reads the lines of the child, the report it wrote and the files of the vault, and how the child ended.
//! Nothing depends on elapsed time: the parent waits for lines of the child, with a long guard against a hang. Everything is in the parent's folder, on every system.

use super::*;
use crate::config::testing::TestConfig;
use crate::crash::Guarded;
use crate::crash_report;
use crate::program::{self, Why};
use crate::ui_test_support::Headless;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Receiver};

/// What the child is to do, and the folder the parent made for it.
const CASE: &str = "SHALE_CRASH_CASE";
const DIR: &str = "SHALE_CRASH_DIR";
const EDIT: &str = "typed before the crash";
/// The guard against a hang: far more than any run takes.
const GUARD: Duration = Duration::from_secs(120);

/// One line on stdout, at once. It starts with a newline: with one test thread libtest writes "test name ... " first and no newline.
fn say(line: &str) {
    println!("\n{line}");
    let _ = std::io::stdout().flush();
}

/// The child: a window with unsaved text that panics, or a run that does not. Not a test of its own.
#[test]
fn child() {
    let (Ok(case), Ok(dir)) = (std::env::var(CASE), std::env::var(DIR)) else { return };
    let dir = PathBuf::from(dir);
    match case.as_str() {
        "fatal" | "fatal_unwound" | "show_fails" | "disabled" => child_window(&dir, &case),
        "drop_panics" | "drop_blocks" => child_bad_drop(&case),
        "caught" => child_caught(),
        "stale" => child_stale(),
        "job" => child_job(),
        "end_now" => child_end_now(),
        "mark_killed" | "mark_ends" | "mark_session_end" => child_mark(&dir, &case),
        #[cfg(target_os = "linux")]
        "exec_first" => child_exec_first(&dir),
        #[cfg(target_os = "linux")]
        "exec_second" => child_exec_second(&dir),
        "double_unbordered" => child_double(),
        #[cfg(target_os = "linux")]
        "display_gone" => child_display_gone(),
        other => panic!("no case {other}"),
    }
}

/// How the child starts the crash window: it says so and does not start one.
fn shown(report: &Path) -> Result<(), String> {
    say(&format!("shown\t{}", report.display()));
    Ok(())
}

/// A start that fails.
fn not_shown(report: &Path) -> Result<(), String> {
    say(&format!("shown\t{}", report.display()));
    Err("the window could not be started".to_string())
}

/// The window of the app on a vault of the parent's folder, with text typed into a note that is not saved yet.
fn window_with_unsaved_text(dir: &Path) -> (ShaleApp, Headless, TestConfig, PathBuf) {
    let config = TestConfig::new("crash-child");
    let vault = dir.join("vault");
    crate::userguide::write_demo_vault(&vault).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault), view: None, keys: None }, false);
    app.cfg.cursor_blink = false;
    app.recovery.root = dir.join("recovery");
    let mut hl = Headless::new_held();
    hl.settle(&mut app);
    let rel = PathBuf::from("Start here.md");
    app.open(&rel, false);
    hl.settle(&mut app);
    let doc = app.notes.get_mut(&rel).unwrap();
    doc.text.push_str(&format!("\n{EDIT}\n"));
    doc.dirty = true;
    doc.last_edit = crate::scheduler::now();
    let text = doc.text.clone();
    app.vault.as_mut().unwrap().set_note_text(&rel, &text);
    (app, hl, config, rel)
}

/// Tell the parent where everything is (and `extra`), then wait for its word to go on.
fn ready_and_wait(vault: &Path, rel: &Path, recovery: &Path, extra: &str) {
    say(&format!("ready\t{}\t{}\t{}\t{}\t{extra}", crash_report::default_dir().display(), vault.display(), rel.display(), recovery.display()));
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

/// `main` for the cases with a window: install the hook for a run that takes part and panic in a callback (`border`), as the app does. `fatal_unwound` panics outside
/// every border, so that the window is dropped by the unwinding and the net (`guard`) writes the report.
fn child_window(dir: &Path, case: &str) {
    let (app, hl, _config, rel) = window_with_unsaved_text(dir);
    let normal_window = case != "disabled";
    if crate::crash::takes_part(!normal_window, false) {
        crate::crash::install(if case == "show_fails" { not_shown } else { shown });
        crate::crash::note_facts("note", "empty", || r#"{"shale":"test"}"#.to_string());
    }
    ready_and_wait(&dir.join("vault"), &rel, &dir.join("recovery"), "");
    if case == "fatal" || case == "show_fails" {
        // (the app is not dropped: the process ends at the border)
        let _window = (app, hl);
        crate::crash::border(|| -> u8 { panic!("the lamp broke") });
        say("returned");
        std::process::exit(3)
    }
    let ran = crate::crash::guard(normal_window, move || -> u8 {
        // (the app is dropped while the panic unwinds, as it is when eframe's frames go)
        let _window = (app, hl);
        panic!("the lamp broke")
    });
    let Guarded::Crashed(crashed) = ran else {
        say("returned");
        std::process::exit(3)
    };
    crashed.end(&shown)
}

/// What owns the window and is dropped late: a destructor that panics, or one that never returns.
struct BadDrop(bool);

impl Drop for BadDrop {
    fn drop(&mut self) {
        if self.0 {
            panic!("a destructor that panics");
        }
        let mut line = String::new();
        loop {
            // (the parent keeps the pipe open and says nothing more: this never returns)
            let _ = std::io::stdin().read_line(&mut line);
            std::thread::park();
        }
    }
}

/// The panic is in a callback and the owner of the window has a bad destructor: the report is written and the process ends at the border, before the destructor runs.
fn child_bad_drop(case: &str) {
    crate::crash::install(shown);
    let _owner = BadDrop(case == "drop_panics");
    ready_and_wait(Path::new(""), Path::new(""), Path::new(""), "");
    crate::crash::border(|| -> u8 { panic!("the lamp broke") });
    say("returned");
}

/// Panics that Shale catches or that are of another thread: no report, and the run goes on.
fn child_caught() {
    crate::crash::install(shown);
    ready_and_wait(Path::new(""), Path::new(""), Path::new(""), "");
    let caught = crate::jobs::catch(|| -> u8 { panic!("caught by a job") });
    assert!(caught.is_err());
    let caught_elsewhere = std::panic::catch_unwind(|| -> u8 { panic!("caught by another part") });
    assert!(caught_elsewhere.is_err());
    assert!(std::thread::spawn(|| -> u8 { panic!("a worker thread") }).join().is_err());
    // (a border that nothing panics in gives the value back)
    assert_eq!(crate::crash::border(|| 7u8), 7);
    let Guarded::Done(value) = crate::crash::guard(true, || 7u8) else { panic!("nothing ended the run") };
    assert_eq!(value, 7);
    say("done");
    // (no `exit`: its exit handler removes the folder of the test home, with the reports the parent looks at)
    crate::crash::end_now(0)
}

/// The line of the caller.
#[track_caller]
fn here() -> u32 {
    std::panic::Location::caller().line()
}

/// A panic at the line of the call.
#[track_caller]
fn boom(message: &str) -> u8 {
    panic!("{message}")
}

/// The mark of a run (CRASH-009, CRASH-010) in a folder of the parent's: the run writes it, and then it is killed, ends in good order, or hears the end of the session.
fn child_mark(dir: &Path, case: &str) {
    let folder = dir.join("run-mark");
    let started = match case {
        "mark_killed" => 111,
        "mark_ends" => 222,
        _ => 333,
    };
    crate::run_mark::start_at(&folder, &crate::run_mark::boot::current(), started, "0.9.0", &[]).expect("the mark is written");
    say(&format!("ready\t\t\t\t\t{}", folder.display()));
    match case {
        "mark_killed" => loop {
            // (the parent kills this process)
            std::thread::park();
        },
        "mark_ends" => crate::run_mark::end(),
        _ => crate::session_end::process().request(),
    }
    say("done");
    crate::crash::end_now(0)
}

/// The start after the wait for the old Shale (CRASH-007): the first life holds the instance lock, lets it go and starts itself again with `exec`, with a marker in the
/// environment and the options of the wait among its arguments.
#[cfg(target_os = "linux")]
fn child_exec_first(dir: &Path) {
    let folder = dir.join("lock-folder");
    std::fs::create_dir_all(&folder).unwrap();
    let held = crate::instance::acquire(&folder, Duration::ZERO).unwrap().expect("the lock is free");
    say(&format!("first\t{}", std::process::id()));
    drop(held);
    // (the child has one thread: nothing else reads the environment)
    std::env::set_var("SHALE_EXEC_MARK", "inherited");
    std::env::set_var(CASE, "exec_second");
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    args.extend(["--restarted", "--after-crash", "unknown", "--test-threads", "1"].map(std::ffi::OsString::from));
    let error = crate::instance::exec_again(&std::env::current_exe().unwrap(), &crate::instance::args_after_wait(args));
    say(&format!("the exec failed\t{error}"));
    std::process::exit(5)
}

/// The second life of the program above: the same process, its arguments and variable, and the lock is free to take.
#[cfg(target_os = "linux")]
fn child_exec_second(dir: &Path) {
    let free = crate::instance::acquire(&dir.join("lock-folder"), Duration::ZERO).unwrap().is_some();
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    say(&format!("second\t{}\t{}\t{free}\t{}", std::process::id(), std::env::var("SHALE_EXEC_MARK").unwrap_or_default(), args.join("\u{1f}")));
    crate::crash::end_now(0)
}

/// An exit handler of the C library, which `std::process::exit` would run.
#[cfg(unix)]
extern "C" fn at_exit() {
    say("the exit handler ran");
}

/// How the child starts the crash window: it says so and leaves its last words on stderr.
fn last_words(report: &Path) -> Result<(), String> {
    say(&format!("shown\t{}", report.display()));
    eprintln!("last words");
    Ok(())
}

/// A crash with an exit handler registered: the process ends without running it.
fn child_end_now() {
    crate::crash::install(last_words);
    #[cfg(unix)]
    // SAFETY: registers a function of this program that only prints
    assert_eq!(unsafe { libc::atexit(at_exit) }, 0);
    ready_and_wait(Path::new(""), Path::new(""), Path::new(""), "");
    crate::crash::border(|| boom("the lamp broke"));
    say("returned");
}

/// A panic that is caught at one place, then a fatal one at another: the report names the second.
fn child_stale() {
    crate::crash::install(shown);
    let first = here();
    let _ = crate::jobs::catch(|| boom("old"));
    ready_and_wait(Path::new(""), Path::new(""), Path::new(""), &(first + 1).to_string());
    crate::crash::border(|| boom("new"));
    say("returned");
}

/// Jobs of other threads that fail (CRASH-012): a real panic in a worker, three times at one place and once at another, a panic that is caught on purpose, and then a fatal
/// panic of the window's thread at a place of its own.
fn child_job() {
    use crate::job_failure::Job;
    crate::crash::install(shown);
    ready_and_wait(Path::new(""), Path::new(""), Path::new(""), "");
    for _ in 0..3 {
        let told = std::thread::spawn(|| crate::jobs::catch_job(Job::Search, || boom("the worker broke"))).join().expect("the thread ends");
        assert!(told.is_err(), "the job is told that it failed");
    }
    let told = std::thread::spawn(|| crate::jobs::catch_job(Job::Fonts, || boom("a font broke"))).join().expect("the thread ends");
    assert!(told.is_err());
    // an expected result (a damaged picture) is no error in Shale: it says nothing of its own
    let caught = std::thread::spawn(|| crate::jobs::catch(|| boom("a damaged picture"))).join().expect("the thread ends");
    assert!(caught.is_err());
    let mut seen = 0;
    let notes = crate::job_failure::changes(&mut seen).expect("the window is told");
    eprintln!("notes\t{}", notes.iter().map(|n| format!("{}:{}:{}", n.job.code(), n.times, n.places)).collect::<Vec<_>>().join(","));
    crate::crash::border(|| boom("the window broke"));
    say("returned");
}

/// The X server is gone: a panic of a callback is a session end (DATA-029), it is not reported and goes on to the watch.
#[cfg(target_os = "linux")]
fn child_display_gone() {
    crate::crash::install(shown);
    ready_and_wait(Path::new(""), Path::new(""), Path::new(""), "");
    crate::session_end::process().lose_display();
    let went_on = std::panic::catch_unwind(|| crate::crash::border(|| boom("the display is gone")));
    assert!(went_on.is_err(), "the panic goes on to the X11 watch");
    say("done");
    // (no `exit`: its exit handler removes the folder of the test home, with the reports the parent looks at)
    crate::crash::end_now(0)
}

/// A panic while the program is already unwinding outside every border: the process ends at once.
fn child_double() {
    crate::crash::install(shown);
    ready_and_wait(Path::new(""), Path::new(""), Path::new(""), "");
    struct Bad;
    impl Drop for Bad {
        fn drop(&mut self) {
            panic!("a destructor that panics")
        }
    }
    let _ = crate::crash::guard(true, || -> u8 {
        let _bad = Bad;
        panic!("the first panic")
    });
    say("returned");
}

/// The child process of a test: killed and waited for when the test ends, also when it panics, so that none stays behind.
struct Kid(Option<Child>);

impl Kid {
    fn wait(mut self) -> ExitStatus {
        self.0.take().expect("the child").wait().unwrap()
    }
}

impl Drop for Kid {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The child, running as `case`, with every folder it makes below `dir` (the parent's test folder).
fn start(case: &str, dir: &Path) -> (Kid, ChildStdin, Receiver<String>) {
    let exe = std::env::current_exe().expect("the test program");
    let tmp = dir.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let mut cmd = program::unconfined(exe, Why::TestOnly);
    cmd.args(["--exact", "app::crash_process_tests::child", "--nocapture"])
        .env(CASE, case)
        .env(DIR, dir)
        .env("TMPDIR", &tmp)
        .env("TMP", &tmp)
        .env("TEMP", &tmp)
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CACHE_HOME", dir.join("cache"));
    let errors = std::fs::File::create(dir.join("stderr.txt")).unwrap();
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::from(errors));
    let mut child = program::spawn(&mut cmd).expect("the child starts");
    let stdin = child.stdin.take().unwrap();
    let out = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    (Kid(Some(child)), stdin, rx)
}

/// The next line that starts with `word` (the test program's own lines are skipped).
fn line_with(rx: &Receiver<String>, word: &str) -> String {
    loop {
        let line = rx.recv_timeout(GUARD).unwrap_or_else(|e| panic!("no {word:?} line from the child: {e}"));
        if line.starts_with(word) {
            return line;
        }
    }
}

/// What the child said about where everything is.
struct Ready {
    reports: PathBuf,
    vault: PathBuf,
    recovery: PathBuf,
    extra: String,
}

/// Every file of the vault, `.shale/` with its state and its histories included, by name, with its bytes.
fn files_of(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                out.insert(path.strip_prefix(root).unwrap().display().to_string(), crate::fsutil::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// What a run of `case` left: the vault before and after, the files of the reports, the line the child said when it showed the report, and how it ended.
struct Ran {
    ready: Ready,
    before: BTreeMap<String, Vec<u8>>,
    after: BTreeMap<String, Vec<u8>>,
    shown: Option<PathBuf>,
    status: ExitStatus,
    /// the lines the child said after it was ready, used to check the Unix exit handler
    #[cfg(unix)]
    rest: Vec<String>,
    stderr: String,
    /// the parent's folder of the run, held for as long as the result: the reports are in it (in the child's test home below its `tmp`)
    _dir: test_dir::TestDir,
}

/// Start the child as `case`, let it go on once it is ready, and wait for its end.
fn run(tag: &str, case: &str) -> Ran {
    let dir = test_dir::TestDir::new(tag);
    let (kid, mut stdin, rx) = start(case, &dir);
    let line = line_with(&rx, "ready");
    let f: Vec<&str> = line.split('\t').collect();
    let ready = Ready { reports: f[1].into(), vault: f[2].into(), recovery: f[4].into(), extra: f.get(5).copied().unwrap_or_default().to_string() };
    let before = if ready.vault.as_os_str().is_empty() { BTreeMap::new() } else { files_of(&ready.vault) };
    writeln!(stdin, "go").unwrap();
    stdin.flush().unwrap();
    let shown = match case {
        "fatal" | "fatal_unwound" | "show_fails" | "drop_panics" | "drop_blocks" | "stale" | "end_now" | "job" => Some(PathBuf::from(line_with(&rx, "shown").split('\t').nth(1).unwrap())),
        _ => None,
    };
    let status = kid.wait();
    let after = if ready.vault.as_os_str().is_empty() { BTreeMap::new() } else { files_of(&ready.vault) };
    let stderr = std::fs::read_to_string(dir.join("stderr.txt")).unwrap_or_default();
    Ran {
        ready,
        before,
        after,
        shown,
        status,
        #[cfg(unix)]
        rest: rx.iter().collect(),
        stderr,
        _dir: dir,
    }
}

// spec: CRASH-002
#[test]
fn crash_002_a_panic_of_the_window_s_thread_writes_one_report_with_place_view_and_facts() {
    let ran = run("crash-process-fatal", "fatal");
    assert_eq!(ran.status.code(), Some(crate::crash::EXIT_CODE), "the program ends with the exit code of a panic");
    let files = crash_report::list(&ran.ready.reports);
    assert_eq!(files.len(), 1, "one report: {files:?}");
    assert_eq!(ran.shown.as_deref(), Some(files[0].as_path()), "the crash window is shown the report that was written");
    let report = crash_report::load(&ran.ready.reports, &files[0]).expect("the report reads back");
    assert_eq!(report.message, "the lamp broke");
    assert!(report.place.starts_with("src/app/crash_process_tests.rs:"), "the place is in Shale's source, without the folders of the builder: {}", report.place);
    assert!(!report.place.contains("home") && !report.place.contains('\\'), "{}", report.place);
    assert_eq!(report.view, "note", "the kind of the open view, and no name or path");
    assert_eq!(report.facts, r#"{"shale":"test"}"#);
    assert_eq!(report.version, env!("CARGO_PKG_VERSION"));
    assert!(report.started > 0 && report.crashed >= report.started);
    assert_eq!(crash_report::unseen(&ran.ready.reports), files, "the window of the test never draws: the report stays marked as not shown");
    // the typed text is in no file of the report folder
    assert!(!std::fs::read_to_string(&files[0]).unwrap().contains(EDIT));
}

// spec: CRASH-001
#[test]
fn crash_001_a_panic_saves_no_note_and_changes_nothing_in_the_vault() {
    // at the border (the process ends there) and in the net (the window is dropped by the unwinding)
    for (tag, case) in [("crash-process-saves-nothing", "fatal"), ("crash-process-saves-nothing-unwound", "fatal_unwound")] {
        let ran = run(tag, case);
        assert!(ran.before.keys().any(|k| k.contains("Start here")), "the vault is read: {:?}", ran.before.keys().collect::<Vec<_>>());
        assert!(ran.before.keys().any(|k| k.starts_with(".shale")), "the files of `.shale/` are compared too: {:?}", ran.before.keys().collect::<Vec<_>>());
        assert!(!ran.before.values().any(|b| String::from_utf8_lossy(b).contains(EDIT)), "{case}: the text is not on disk before the panic");
        assert_eq!(ran.after, ran.before, "{case}: no file of the vault changed, was added or went: nothing was saved");
        assert!(!ran.ready.recovery.exists(), "{case}: nothing was rescued either: the crash path writes nothing of the person's");
        assert_eq!(ran.status.code(), Some(crate::crash::EXIT_CODE));
    }
}

// spec: CRASH-002
#[test]
fn crash_002_a_destructor_that_panics_or_blocks_cannot_keep_the_report_from_being_written() {
    for case in ["drop_panics", "drop_blocks"] {
        let ran = run(&format!("crash-process-{case}"), case);
        assert_eq!(ran.status.code(), Some(crate::crash::EXIT_CODE), "{case}: the process ends at the border, before the destructor runs: {:?}", ran.status);
        let files = crash_report::list(&ran.ready.reports);
        assert_eq!(files.len(), 1, "{case}: {files:?}");
        assert_eq!(ran.shown.as_deref(), Some(files[0].as_path()), "{case}: and the crash window is started");
        assert_eq!(crash_report::load(&ran.ready.reports, &files[0]).unwrap().message, "the lamp broke");
    }
}

// spec: CRASH-002
#[test]
fn crash_002_a_caught_panic_at_one_place_then_a_fatal_one_at_another_names_the_second() {
    let ran = run("crash-process-stale", "stale");
    let files = crash_report::list(&ran.ready.reports);
    assert_eq!(files.len(), 1, "one crash, one report");
    let report = crash_report::load(&ran.ready.reports, &files[0]).unwrap();
    assert_eq!(report.message, "new");
    let first_line = &ran.ready.extra;
    assert!(report.place.starts_with("src/app/crash_process_tests.rs:"), "{}", report.place);
    assert!(!report.place.contains(&format!("crash_process_tests.rs:{first_line}:")), "the place of the panic that was caught is not the place of the crash: {}", report.place);
}

// spec: CRASH-012
#[test]
fn crash_012_a_real_panic_in_a_worker_is_one_job_report_for_its_place_and_no_crash() {
    let ran = run("crash-process-job", "job");
    assert_eq!(ran.status.code(), Some(crate::crash::EXIT_CODE), "the window's own panic ended the run as a crash");
    let crashes = crash_report::list(&ran.ready.reports);
    assert_eq!(crashes.len(), 1, "one crash report, and none for the jobs: {crashes:?}");
    let crash = crash_report::load(&ran.ready.reports, &crashes[0]).unwrap();
    assert_eq!((crash.message.as_str(), crash.job.as_deref()), ("the window broke", None));
    let jobs = crash_report::list_jobs(&ran.ready.reports);
    assert_eq!(jobs.len(), 2, "one report for each place of a job, though the search failed three times: {jobs:?}");
    let mut found: Vec<_> = jobs.iter().map(|f| crash_report::load(&ran.ready.reports, f).unwrap()).collect();
    found.sort_by(|a, b| a.job.cmp(&b.job));
    assert_eq!(found.iter().map(|r| r.job.as_deref().unwrap()).collect::<Vec<_>>(), ["fonts", "search"]);
    assert_eq!(found[1].message, "the worker broke");
    for r in &found {
        assert!(r.place.starts_with("src/app/crash_process_tests.rs:"), "the place is the one of the worker's panic: {}", r.place);
        assert_ne!(r.place, crash.place, "and not the place of the window's crash");
    }
    assert!(ran.stderr.contains("notes\tsearch:3:1,fonts:1:1"), "the window is told once for each job, with the count: {}", ran.stderr);
    assert_eq!(crash_report::started_times(&ran.ready.reports), [crash.started], "only the crash explains the run");
}

// spec: CRASH-002
#[test]
fn crash_002_a_panic_that_is_caught_or_of_another_thread_writes_no_report() {
    let ran = run("crash-process-caught", "caught");
    assert!(ran.status.success(), "the run went on to its end: {:?}", ran.status);
    assert!(crash_report::list(&ran.ready.reports).is_empty(), "a panic that Shale catches, and one of another thread, make no report");
}

// spec: CRASH-002
#[test]
fn crash_002_a_panic_in_a_destructor_during_unwinding_ends_the_process_without_a_report() {
    // outside every border: the net writes only after the unwinding, and a destructor that panics then aborts the process
    let ran = run("crash-process-double", "double_unbordered");
    assert!(!ran.status.success() && ran.status.code() != Some(crate::crash::EXIT_CODE), "the process is aborted, not ended by a panic: {:?}", ran.status);
    assert!(crash_report::list(&ran.ready.reports).is_empty(), "there is no report: nothing runs after an abort");
}

// spec: CRASH-002
#[cfg(target_os = "linux")]
#[test]
fn crash_002_a_panic_with_the_display_gone_is_a_session_end_and_leaves_no_report() {
    let ran = run("crash-process-display-gone", "display_gone");
    assert!(ran.status.success(), "the panic went on to the watch and the run went on: {:?}", ran.status);
    assert!(crash_report::list(&ran.ready.reports).is_empty(), "no report: the session end saves instead (DATA-029)");
}

// spec: CRASH-011
#[test]
fn crash_011_a_run_that_is_not_a_normal_window_writes_no_report() {
    let ran = run("crash-process-disabled", "disabled");
    assert!(!ran.status.success(), "the panic ends the run as it always did");
    assert!(crash_report::list(&ran.ready.reports).is_empty(), "no hook, no report");
    assert!(!ran.ready.reports.exists());
}

// spec: CRASH-006
#[test]
fn crash_006_a_failure_to_start_the_window_marks_the_report_for_the_next_start() {
    let ran = run("crash-process-no-window", "show_fails");
    assert_eq!(ran.status.code(), Some(crate::crash::EXIT_CODE), "the program still ends");
    let files = crash_report::list(&ran.ready.reports);
    assert_eq!(files.len(), 1);
    assert_eq!(crash_report::unseen(&ran.ready.reports), files, "the next start of the normal window shows the report");
}

// spec: CRASH-001
#[cfg(unix)]
#[test]
fn crash_001_the_end_of_a_crash_runs_no_exit_handler_and_leaves_the_last_words_on_stderr() {
    let ran = run("crash-process-end-now", "end_now");
    assert_eq!(ran.status.code(), Some(crate::crash::EXIT_CODE), "the exit code is that of a panic");
    assert!(ran.shown.is_some(), "the crash window was started before the end");
    assert!(!ran.rest.iter().any(|l| l.contains("the exit handler ran")), "the handler of the C library did not run: {:?}", ran.rest);
    let last = ran.stderr.lines().rev().find(|l| !l.trim().is_empty());
    assert_eq!(last, Some("last words"), "what was written to stderr before the end is there, and nothing came after it: {}", ran.stderr);
}

/// Run a child that writes the mark in `dir`, wait until it says it is ready, and give back what it said of the folder.
fn mark_child(case: &str, dir: &Path) -> (Kid, PathBuf) {
    let (kid, _stdin, rx) = start(case, dir);
    let line = line_with(&rx, "ready");
    let folder = PathBuf::from(line.split('\t').nth(5).unwrap());
    if case != "mark_killed" {
        line_with(&rx, "done");
    }
    (kid, folder)
}

// spec: CRASH-009, CRASH-010
#[test]
fn crash_009_a_run_that_was_killed_is_said_once_at_the_next_start_and_a_run_that_ends_in_good_order_says_nothing() {
    use crate::run_mark::{self, Read};
    let dir = test_dir::TestDir::new("crash-process-mark");
    if run_mark::boot::current().is_empty() {
        // a system that does not tell the start of the computer says nothing, by rule (CRASH-010)
        return;
    }
    // the first run is killed: its mark is still there
    let (killed, folder) = mark_child("mark_killed", &dir);
    let mark = folder.join("run-mark.json");
    assert!(matches!(run_mark::read(&mark), Read::Mark(m) if m.started == 111), "the mark is written");
    drop(killed);
    assert!(mark.exists(), "a kill takes nothing away");
    // the next start, which ends in good order, finds it, says so, and takes its own mark away at its end
    let (next, _) = mark_child("mark_ends", &dir);
    assert_eq!(run_mark::notice(&folder).map(|m| m.started), Some(111), "the notice is about the run that was killed");
    assert!(!mark.exists(), "a run that ended in good order leaves no mark");
    drop(next);
    // the person closes the notice; the runs after it say nothing, whoever ended in good order
    run_mark::dismiss_notice(&folder);
    let (after, _) = mark_child("mark_ends", &dir);
    assert_eq!(run_mark::notice(&folder), None, "said once");
    assert!(!mark.exists());
    drop(after);
}

// spec: CRASH-010
#[test]
fn crash_010_a_run_that_hears_the_end_of_the_session_takes_its_mark_away_at_once() {
    use crate::run_mark;
    let dir = test_dir::TestDir::new("crash-process-mark-session");
    let (kid, folder) = mark_child("mark_session_end", &dir);
    assert!(!folder.join("run-mark.json").exists(), "a logout or a shutdown is never a crash: the mark went when the end was heard");
    drop(kid);
    // so the next start says nothing
    let (next, _) = mark_child("mark_ends", &dir);
    assert_eq!(run_mark::notice(&folder), None);
    drop(next);
}

// spec: CRASH-007
#[cfg(target_os = "linux")]
#[test]
fn crash_007_the_start_after_the_wait_is_the_same_process_with_the_arguments_without_the_options_of_the_wait() {
    let dir = test_dir::TestDir::new("crash-process-exec");
    let (kid, _stdin, rx) = start("exec_first", &dir);
    let first: Vec<String> = line_with(&rx, "first").split('\t').map(str::to_string).collect();
    let second: Vec<String> = line_with(&rx, "second").split('\t').map(str::to_string).collect();
    assert_eq!(first[1], second[1], "the same process id: it was replaced, not followed by another");
    assert_eq!(second[2], "inherited", "the environment is as it was");
    assert_eq!(second[3], "true", "the lock that the first life let go can be taken by the second");
    let expected = ["--exact", "app::crash_process_tests::child", "--nocapture", "--test-threads", "1"].join("\u{1f}");
    assert_eq!(second[4], expected, "its own arguments, without `--restarted` and `--after-crash unknown`, the others in order");
    assert!(kid.wait().success());
}
