//! Scenarios of the purge of deleted chat messages from the local history (CHAT-573, BUILD-038): one very large chat note with many versions, and a history of some thousand commits.
//! The history is made with `git fast-import`, once per run (the purge changes it, so the scenarios run once each); the run is the whole purge as the app does it. While it runs, a
//! thread looks at the tree lock a thousand times a second and the scenario says how long the lock was held in all (stderr): that is the time that saves and the autosave could wait.
//! Whatever needs git is skipped with the reason when git is not installed.

use super::scen_io::{git_available, hermetic, sync_options};
use super::scenarios::{Fixtures, Prep, Scenario};
use crate::git::history::{self, Repo};
use crate::git::purge::{self, Consent, Redaction};
use crate::git::TreeLock;
use std::ffi::OsString;
use std::hint::black_box;
use std::io::Write;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const NOTE: &str = "addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27.md";
const EVENT: &str = "$secret:x";

fn redaction() -> Redaction {
    Redaction { note: NOTE.into(), event_id: EVENT.into(), also: vec![], files: vec![], blocks_of: None, blocks: vec![], answered: 0, block_ids: vec![] }
}

/// The text of a chat note of about `mb` MB (0: a short one): messages with block ids, the message of the deleted event when `secret`, and the number of the version at the end.
fn note_text(mb: usize, version: usize, secret: bool) -> Vec<u8> {
    let mut t = String::from("---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27\n---\n\n# Dev\n\n");
    let mut i = 0u64;
    while t.len() < mb << 20 {
        t.push_str(&format!("#### 09:{:02} · ada:x\n\n*@ada:x*\n\nfiller message number {i} of the benchmark note ^m-{i:016x}\n\n", i % 60));
        i += 1;
    }
    if secret {
        t.push_str(&format!("*09:13*\n\nThe password is hunter2 ^{}\n\n", crate::chat::archive::render::anchor(EVENT)));
    }
    t.push_str(&format!("version {version}\n"));
    t.into_bytes()
}

/// The history of `versions` commits of the note, written with one `git fast-import`: `text(i)` is the note of the commit `i`.
fn import(repo: &Repo, versions: usize, text: &dyn Fn(usize) -> Vec<u8>) -> Result<(), String> {
    let args: Vec<OsString> = ["fast-import", "--quiet", "--force"].iter().map(OsString::from).collect();
    let mut cmd = repo.command(&args);
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().ok_or("no input of git fast-import")?;
    let put = |stdin: &mut std::process::ChildStdin, i: usize| -> std::io::Result<()> {
        let body = text(i);
        let msg = format!("version {i}");
        write!(stdin, "commit refs/heads/main\ncommitter bench <bench@localhost> {} +0000\ndata {}\n{msg}\nM 100644 inline {NOTE}\ndata {}\n", 1_700_000_000 + i, msg.len(), body.len())?;
        stdin.write_all(&body)?;
        stdin.write_all(b"\n")
    };
    for i in 0..versions {
        put(&mut stdin, i).map_err(|e| e.to_string())?;
    }
    drop(stdin);
    let status = child.wait().map_err(|e| e.to_string())?;
    status.success().then_some(()).ok_or_else(|| "git fast-import failed".to_string())
}

/// A repository in Shale's own folder for the history, with `versions` commits made by `text`.
fn repository(fx: &mut Fixtures, versions: usize, text: &dyn Fn(usize) -> Vec<u8>) -> Result<Repo, String> {
    git_available()?;
    let (vault, root) = (fx.scratch("purge-vault"), fx.scratch("purge-history"));
    let repo = history::locate(&hermetic(), &vault, &root)?;
    history::ensure(&repo)?;
    import(&repo, versions, text)?;
    Ok(repo)
}

/// The purge of `repo` as a run of the app makes it, with a thread that counts how long the tree lock was held; it says so on stderr.
fn run_with_lock_watch(repo: &Repo) {
    let tree = TreeLock::for_vault(&repo.vault);
    let (stop, held) = (Arc::new(AtomicBool::new(false)), Arc::new(std::sync::atomic::AtomicU64::new(0)));
    let watcher = {
        let (tree, stop, held) = (tree.clone(), stop.clone(), held.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if tree.is_held() {
                    held.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let began = Instant::now();
    let outcome = purge::run(repo, &sync_options(), &tree, &[redaction()], &Consent::No).expect("the purge runs");
    stop.store(true, Ordering::SeqCst);
    let _ = watcher.join();
    eprintln!("purge: the tree lock was held for about {} ms of {} ms", held.load(Ordering::SeqCst), began.elapsed().as_millis());
    black_box(outcome);
}

/// One very large chat note (about `purge_mb` MB) with many versions, the deleted message in all but the first.
fn purge_note_large(fx: &mut Fixtures) -> Prep {
    let (mb, versions) = (fx.scale.purge_mb, fx.scale.purge_versions);
    let repo = repository(fx, versions, &|i| note_text(mb, i, i > 0))?;
    Ok(Box::new(move || run_with_lock_watch(&repo)))
}

/// A history of some thousand commits of a short note, the deleted message in the last few: the lock is held for the check and the move of the refs, whatever the length of the history.
fn purge_history_long(fx: &mut Fixtures) -> Prep {
    let commits = fx.scale.purge_commits;
    let repo = repository(fx, commits, &|i| note_text(0, i, i + 5 >= commits))?;
    Ok(Box::new(move || run_with_lock_watch(&repo)))
}

pub fn list() -> Vec<Scenario> {
    let m = Scenario::maybe;
    vec![m("git.purge.note.large", 1, false, purge_note_large).cold(), m("git.purge.history.long", 1, false, purge_history_long).cold()]
}
