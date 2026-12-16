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
        "fatal" | "show_fails" | "disabled" => child_window(&dir, &case),
        "caught" => child_caught(),
        "double" => child_double(),
        other => panic!("no case {other}"),
    }
}

/// The window of the app on a vault of the parent's folder, with text typed into a note that is not saved yet.
fn window_with_unsaved_text(dir: &Path) -> (ShaleApp, Headless, TestConfig, PathBuf) {
    let config = TestConfig::new("crash-child");
    let vault = dir.join("vault");
    crate::userguide::write_demo_vault(&vault).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault), view: None, keys: None }, false);
    app.cfg.cursor_blink = false;
    app.recovery.root = dir.join("recovery");
    let mut hl = Headless::new();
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

/// Tell the parent where everything is, then wait for its word to go on.
fn ready_and_wait(vault: &Path, rel: &Path, recovery: &Path) {
    say(&format!("ready\t{}\t{}\t{}\t{}", crash_report::default_dir().display(), vault.display(), rel.display(), recovery.display()));
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

/// `main` for the cases with a window: install the hook for a run that takes part, panic inside the guard with the window dropped by the unwinding, then show the report.
fn child_window(dir: &Path, case: &str) {
    let (app, hl, _config, rel) = window_with_unsaved_text(dir);
    let normal_window = case != "disabled";
    if crate::crash::takes_part(!normal_window, false) {
        crate::crash::install();
        crate::crash::note_facts("note", "empty", || r#"{"shale":"test"}"#.to_string());
    }
    ready_and_wait(&dir.join("vault"), &rel, &dir.join("recovery"));
    let ran = crate::crash::guard(normal_window, move || -> u8 {
        // (the app is dropped while the panic unwinds, as it is when eframe's frames go)
        let _window = (app, hl);
        panic!("the lamp broke")
    });
    let Guarded::Crashed(crashed) = ran else {
        say("returned");
        std::process::exit(3)
    };
    let fails = case == "show_fails";
    crashed.end(&move |report| {
        say(&format!("shown\t{}", report.display()));
        if fails {
            Err("the window could not be started".to_string())
        } else {
            Ok(())
        }
    })
}

/// Panics that Shale catches or that are of another thread: no report, and the run goes on.
fn child_caught() {
    crate::crash::install();
    say(&format!("ready\t{}\t\t\t", crash_report::default_dir().display()));
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    let caught = crate::jobs::catch(|| -> u8 { panic!("caught by a job") });
    assert!(caught.is_err());
    let caught_elsewhere = std::panic::catch_unwind(|| -> u8 { panic!("caught by another part") });
    assert!(caught_elsewhere.is_err());
    assert!(std::thread::spawn(|| -> u8 { panic!("a worker thread") }).join().is_err());
    let Guarded::Done(value) = crate::crash::guard(true, || 7u8) else { panic!("nothing ended the run") };
    assert_eq!(value, 7);
    say("done");
    std::process::exit(0);
}

/// A panic while the program is already unwinding: the process ends at once.
fn child_double() {
    crate::crash::install();
    say(&format!("ready\t{}\t\t\t", crash_report::default_dir().display()));
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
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
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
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
}

/// The files of the vault (not the hidden folders, where the app keeps its own state), by name, with their bytes.
fn files_of(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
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
}

/// Start the child as `case`, let it go on once it is ready, and wait for its end.
fn run(tag: &str, case: &str) -> Ran {
    let dir = test_dir::TestDir::new(tag);
    let (kid, mut stdin, rx) = start(case, &dir);
    let line = line_with(&rx, "ready");
    let f: Vec<&str> = line.split('\t').collect();
    let ready = Ready { reports: f[1].into(), vault: f[2].into(), recovery: f[4].into() };
    let before = if ready.vault.as_os_str().is_empty() { BTreeMap::new() } else { files_of(&ready.vault) };
    writeln!(stdin, "go").unwrap();
    stdin.flush().unwrap();
    let shown = match case {
        "fatal" | "show_fails" => Some(PathBuf::from(line_with(&rx, "shown").split('\t').nth(1).unwrap())),
        _ => None,
    };
    let status = kid.wait();
    let after = if ready.vault.as_os_str().is_empty() { BTreeMap::new() } else { files_of(&ready.vault) };
    Ran { ready, before, after, shown, status }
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
    assert!(crash_report::unseen(&ran.ready.reports).is_empty(), "the window was started: nothing is left for the next start");
    // the typed text is in no file of the report folder
    assert!(!std::fs::read_to_string(&files[0]).unwrap().contains(EDIT));
}

// spec: CRASH-001
#[test]
fn crash_001_a_panic_saves_no_note_and_changes_nothing_in_the_vault() {
    let ran = run("crash-process-saves-nothing", "fatal");
    assert!(ran.before.keys().any(|k| k.contains("Start here")), "the vault is read: {:?}", ran.before.keys().collect::<Vec<_>>());
    assert!(!ran.before.values().any(|b| String::from_utf8_lossy(b).contains(EDIT)), "the text is not on disk before the panic");
    assert_eq!(ran.after, ran.before, "no file of the vault changed, was added or went: the app was dropped by the unwinding and saved nothing");
    assert!(!ran.after.values().any(|b| String::from_utf8_lossy(b).contains(EDIT)));
    assert!(!ran.ready.recovery.exists(), "nothing was rescued either: the crash path writes nothing of the person's");
    assert_eq!(ran.status.code(), Some(crate::crash::EXIT_CODE));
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
    let ran = run("crash-process-double", "double");
    assert!(!ran.status.success() && ran.status.code() != Some(crate::crash::EXIT_CODE), "the process is aborted, not ended by a panic: {:?}", ran.status);
    assert!(crash_report::list(&ran.ready.reports).is_empty(), "there is no report: nothing runs after an abort");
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
