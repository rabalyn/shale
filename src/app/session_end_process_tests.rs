//! The real signals (DATA-038, DATA-028, #1456): the test starts its own test program again as a child (`child` below, which does nothing without the
//! variable), the child opens a window of the app on a vault in the parent's folder with unsaved text in a note, a drawing and a text file, installs the
//! real handler and runs `logic` each time the window is woken. The parent sends a signal to exactly that child and looks at the files and at how the child ended.
//! Nothing here depends on elapsed time: the parent waits for lines of the child, with a long guard against a hang. Without the fix there is no handler: a
//! signal ends the child at once (killed by the signal, nothing saved, no `done` line).

use super::idle_tests::W;
use super::*;
use crate::program::{self, Why};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver};

/// What the child is to do, and the folder the parent made for it.
const CASE: &str = "SHALE_SESSION_END_CASE";
const DIR: &str = "SHALE_SESSION_END_DIR";
const EDIT: &str = "typed before the signal";
/// The guard against a hang: far more than any run takes.
const GUARD: Duration = Duration::from_secs(120);

/// The child: a window with unsaved text that waits for the system. Not a test of its own.
#[test]
fn child() {
    let (Ok(case), Ok(dir)) = (std::env::var(CASE), std::env::var(DIR)) else { return };
    let dir = PathBuf::from(dir);
    if case == "ignored" {
        return child_with_ignored_hangup();
    }
    let mut w = W::new("session-end-child");
    let (note, _) = w.type_into_start_note(&format!("\n{EDIT}\n"));
    let (drawing, text) = super::tree_wake_tests::dirty_drawing_and_text(&mut w);
    w.app.recovery.root = dir.join("recovery");
    let (wake, woken) = channel::<()>();
    crate::jobs::wake_window_with(move || {
        let _ = wake.send(());
    });
    // the lock of the vault's files is held for the whole run, and the end has a short deadline
    let _held = (case == "locked").then(|| {
        w.app.program_end.deadline = Duration::from_millis(300);
        w.app.sync.tree.try_hold().expect("the tree is free")
    });
    if case == "second" {
        // the gate: the end stops in its first step until the parent has sent the second signal
        w.app.program_end.gate = Some(Box::new(|what| {
            if what == "the open files" {
                say("in-exit");
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
            }
        }));
    }
    crate::session_end::install();
    say(&format!("ready\t{}\t{}\t{}\t{}\t{}", w.dir.display(), w.app.recovery.root.display(), note.display(), drawing.display(), text.display()));
    let ctx = w.hl.ctx().clone();
    loop {
        woken.recv_timeout(GUARD).expect("the window was woken");
        eframe::App::logic(&mut w.app, &ctx, &mut eframe::Frame::_new_kittest());
        if w.app.program_end.ended_by_system() {
            break;
        }
    }
    assert!(crate::session_end::process().wait_finished(Duration::ZERO), "the work said it is done");
    say("done");
    // (no eframe here to close the window: the child ends as the program does after its close)
    std::process::exit(0);
}

/// The child that was started with SIGHUP ignored: the install leaves it ignored, takes the other two over, and a SIGHUP is no request.
fn child_with_ignored_hangup() {
    crate::session_end::install();
    let disposition = |signal: libc::c_int| {
        // SAFETY: a zeroed sigaction is valid; the call only reads the current one
        unsafe {
            let mut old: libc::sigaction = std::mem::zeroed();
            assert_eq!(libc::sigaction(signal, std::ptr::null(), &mut old), 0);
            old.sa_sigaction
        }
    };
    assert_eq!(disposition(libc::SIGHUP), libc::SIG_IGN, "SIGHUP stays ignored");
    for signal in [libc::SIGTERM, libc::SIGINT] {
        assert!(disposition(signal) != libc::SIG_IGN && disposition(signal) != libc::SIG_DFL, "signal {signal} is taken over");
    }
    say("ready");
    // the parent sends SIGHUP, then writes a line: a handled SIGHUP would have set the flag before this read returns
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    assert!(!crate::session_end::process().requested(), "an ignored SIGHUP is no request");
    say("done");
    std::process::exit(0);
}

/// One line on stdout, at once. It starts with a newline: with one test thread libtest writes "test name ... " first and no newline, and the line would not start at the
/// beginning of a line (the parent skips the empty line).
fn say(line: &str) {
    println!("\n{line}");
    let _ = std::io::stdout().flush();
}

/// The child process of a test: killed and waited for when the test ends, also when it panics, so that none stays behind.
struct Kid(Option<Child>);

impl Kid {
    fn id(&self) -> u32 {
        self.0.as_ref().map_or(0, Child::id)
    }

    /// The child ended by itself with success (not killed by a signal).
    fn ended_well(mut self) {
        let status = self.0.take().expect("the child").wait().unwrap();
        assert!(status.success(), "the child ended with {status:?} (killed by a signal when it was not taken over)");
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
fn start(case: &str, dir: &Path, hangup_ignored: bool) -> (Kid, ChildStdin, Receiver<String>) {
    let exe = std::env::current_exe().expect("the test program");
    let tmp = dir.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let mut cmd = program::unconfined(exe, Why::TestOnly);
    cmd.args(["--exact", "app::session_end_process_tests::child", "--nocapture"])
        .env(CASE, case)
        .env(DIR, dir)
        .env("TMPDIR", &tmp)
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CACHE_HOME", dir.join("cache"));
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // the child starts with SIGHUP ignored (as under `nohup`) or at its default; SIGINT it inherits from this test program, which `scripts/test-lock.sh`
    // starts with SIGINT at its default (an ignored signal would stay ignored, DATA-038)
    // SAFETY: only `signal`, which is safe between fork and exec
    unsafe {
        cmd.pre_exec(move || {
            libc::signal(libc::SIGHUP, if hangup_ignored { libc::SIG_IGN } else { libc::SIG_DFL });
            Ok(())
        });
    }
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

/// What the child said about itself: the vault, the recovery folder and the three files.
struct Ready {
    vault: PathBuf,
    recovery: PathBuf,
    files: [PathBuf; 3],
}

fn ready(rx: &Receiver<String>) -> Ready {
    let line = line_with(rx, "ready");
    let f: Vec<&str> = line.split('\t').collect();
    Ready { vault: f[1].into(), recovery: f[2].into(), files: [f[3].into(), f[4].into(), f[5].into()] }
}

fn send(child: &Kid, signal: libc::c_int) {
    // SAFETY: the pid is that of the child this test started and has not waited for
    assert_eq!(unsafe { libc::kill(child.id() as libc::pid_t, signal) }, 0);
}

fn contents(r: &Ready) -> [String; 3] {
    [0, 1, 2].map(|i| std::fs::read_to_string(r.vault.join(&r.files[i])).unwrap())
}

fn count_holding(dir: &Path, needle: &str) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.map(|e| e.unwrap().path()).map(|p| if p.is_dir() { count_holding(&p, needle) } else { usize::from(std::fs::read_to_string(&p).is_ok_and(|t| t.contains(needle))) }).sum()
}

fn saves_on(signal: libc::c_int, tag: &str) {
    let dir = test_dir::TestDir::new(tag);
    let (child, _stdin, rx) = start("plain", &dir, false);
    let r = ready(&rx);
    let before = contents(&r);
    assert!(before[0].find(EDIT).is_none(), "the text is not on disk yet");
    send(&child, signal);
    line_with(&rx, "done");
    let after = contents(&r);
    assert!(crate::note_props::unstamped(&after[0]).contains(EDIT), "the note is saved");
    assert_ne!(after[1], before[1], "the drawing is saved");
    assert!(after[2].contains("// edit"), "the text file is saved");
    assert_eq!(count_holding(&r.recovery, EDIT), 0, "nothing needed the recovery folder");
    child.ended_well();
}

// spec: DATA-038, DATA-028
#[test]
fn data_038_a_sigterm_saves_a_note_a_drawing_and_a_text_file_and_the_program_ends_in_good_order() {
    saves_on(libc::SIGTERM, "session-end-term");
}

// spec: DATA-038, DATA-028
#[test]
fn data_038_a_sighup_a_closed_terminal_saves_everything_too() {
    saves_on(libc::SIGHUP, "session-end-hup");
}

// spec: DATA-038, DATA-028
#[test]
fn data_038_a_sigint_ctrl_c_saves_everything_too() {
    saves_on(libc::SIGINT, "session-end-int");
}

// spec: DATA-038
#[test]
fn data_038_a_second_signal_during_the_saving_does_not_end_the_program() {
    let dir = test_dir::TestDir::new("session-end-second");
    let (child, mut stdin, rx) = start("second", &dir, false);
    let r = ready(&rx);
    send(&child, libc::SIGTERM);
    // the end is in its first step and waits at the gate: the second signal comes now, and the child goes on afterwards
    line_with(&rx, "in-exit");
    send(&child, libc::SIGTERM);
    writeln!(stdin, "go").unwrap();
    line_with(&rx, "done");
    assert!(crate::note_props::unstamped(&contents(&r)[0]).contains(EDIT), "everything was saved");
    child.ended_well();
}

// spec: DATA-038, DATA-028, DATA-011
#[test]
fn data_028_a_signal_while_the_vault_s_files_are_held_changes_nothing_in_the_vault_and_rescues_each_text_once() {
    let dir = test_dir::TestDir::new("session-end-held");
    let (child, _stdin, rx) = start("locked", &dir, false);
    let r = ready(&rx);
    let before = contents(&r);
    send(&child, libc::SIGTERM);
    line_with(&rx, "done");
    assert_eq!(contents(&r), before, "nothing in the vault changed");
    assert_eq!(count_holding(&r.recovery, EDIT), 1, "the note is in the recovery folder once");
    assert_eq!(count_holding(&r.recovery, "// edit"), 1, "and the text file");
    child.ended_well();
}

// spec: DATA-038
#[test]
fn data_038_a_sighup_that_was_ignored_at_the_start_stays_ignored() {
    let dir = test_dir::TestDir::new("session-end-ignored");
    let (child, mut stdin, rx) = start("ignored", &dir, true);
    line_with(&rx, "ready");
    send(&child, libc::SIGHUP);
    writeln!(stdin, "go").unwrap();
    line_with(&rx, "done");
    child.ended_well();
}
