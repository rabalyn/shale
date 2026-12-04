//! A repository that came with the folder runs nothing of its own (SEC-029), also not through the sync cycle.
//! The fixtures (a hostile `.git`, what it planted) are the core's (`git::trust_tests`).

use crate::git::history;
use crate::git::tests::{write, Env};
use crate::git::trust_tests::{control, hostile, snapshot};
use crate::git::*;
use std::ffi::OsStr;

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

// spec: SEC-029, SYNC-030, SYNC-076
#[test]
fn sec_029_a_planted_fsmonitor_hook_or_gpg_program_never_runs() {
    let env = Env::new("sec-029");
    let (vault, planted) = hostile(&env, "hostile");
    let (twin, twin_planted) = hostile(&env, "twin");
    control(&env, &twin, &twin_planted);
    let history_root = env.root.join("history");

    // 1. the folder is opened, edited, snapshotted and offered to sync, and nobody answered
    assert!(!known::is_known(&vault), "the mark that came with the folder is not read");
    assert!(!uses_repo(&vault));
    assert!(remote_url(&env.git, &vault).is_none());
    assert!(env.try_sync(&vault).is_err(), "no sync of an untrusted repository");
    write(&vault, "Note.md", "edited\n");
    let repo = history::locate(&env.git, &vault, &history_root).unwrap();
    assert!(repo.git_dir.is_some(), "the history goes to the store outside the vault");
    snapshot(&env, &vault, &history_root).unwrap();
    // git, asked to work in it anyway, is not started there
    assert!(!env.git.run(&vault, args!["status", "--porcelain"]).unwrap().ok);
    assert!(!env.git.run(&vault, args!["add", "-A"]).unwrap().ok);
    assert!(planted.ran().is_empty(), "nothing of the repository ran before the person trusted it: {:?}", planted.ran());

    // 2. the person said to use it: git works there, and still starts none of it
    known::trust(&vault).unwrap();
    assert!(uses_repo(&vault));
    write(&vault, "Note.md", "edited again\n");
    snapshot(&env, &vault, &history_root).unwrap();
    let r = env.try_sync(&vault);
    assert!(r.is_err(), "the remote cannot be reached, that is all: {r:?}");
    write(&vault, "Other.md", "more\n");
    let _ = env.try_sync(&vault);
    assert!(!env.git(&vault, &["log", "--format=%s"]).is_empty(), "the snapshots and the sync made commits");
    assert!(planted.ran().is_empty(), "no hook, file system monitor or signing program ran: {:?}", planted.ran());
}
