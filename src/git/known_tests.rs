//! The answer about a repository Shale knows (SYNC-076, SEC-029).

use super::tests::Env;
use super::{is_repo, known, uses_repo};
use std::ffi::OsStr;
use std::path::Path;

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

fn init(env: &Env, dir: &Path) {
    assert!(std::process::Command::new("git").arg("-C").arg(dir).args(["init", "--quiet"]).envs(env.git.env.iter().cloned()).status().unwrap().success());
}

// spec: SYNC-076, SEC-029
#[test]
fn sync_076_a_repository_is_unknown_until_answered_and_the_answer_stays_outside_the_vault() {
    let env = Env::new("known-mark");
    let v = env.folder("vault");
    assert!(!known::is_known(&v), "no .git, nothing known");
    known::trust(&v).unwrap();
    assert!(!v.join(".git").exists(), "no .git is made by an answer");
    init(&env, &v);
    assert!(!known::is_known(&v) && !known::is_trusted(&v) && !uses_repo(&v));
    known::trust(&v).unwrap();
    assert!(known::is_known(&v) && known::is_trusted(&v) && uses_repo(&v));
    let mut inside = std::fs::read_dir(v.join(".git")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
    inside.retain(|n| n.contains("known") || n.contains("trust"));
    assert!(inside.is_empty(), "nothing of the answer is inside .git: {inside:?}");
}

// spec: SEC-029
#[test]
fn sec_029_a_mark_that_comes_with_the_folder_is_not_read() {
    let env = Env::new("known-forged");
    let v = env.folder("vault");
    init(&env, &v);
    std::fs::write(v.join(".git").join("shale-known"), b"Shale has made this repository or asked about it\n").unwrap();
    assert!(!known::is_known(&v) && !known::is_trusted(&v) && !uses_repo(&v), "the old mark inside .git means nothing");
    assert!(is_repo(&v));
}

// spec: SEC-029
#[test]
fn sec_029_the_answer_belongs_to_that_very_git_directory() {
    let env = Env::new("known-identity");
    let v = env.folder("vault");
    init(&env, &v);
    known::trust(&v).unwrap();
    assert!(known::is_trusted(&v));
    // another .git in the same place (a copy, an archive unpacked over it) is another repository
    let aside = env.root.join("old-git");
    std::fs::rename(v.join(".git"), &aside).unwrap();
    init(&env, &v);
    assert!(!known::is_known(&v) && !known::is_trusted(&v), "a new .git asks again");
    // and a copy of the vault elsewhere asks too
    let copy = env.folder("copy");
    std::fs::rename(&aside, copy.join(".git")).unwrap();
    assert!(!known::is_known(&copy));
}

// spec: SYNC-076, SEC-029
#[test]
fn sync_076_the_answer_dont_use_it_is_remembered_and_trusts_nothing() {
    let env = Env::new("known-dont");
    let v = env.folder("vault");
    init(&env, &v);
    known::distrust(&v).unwrap();
    assert!(known::is_known(&v), "no question again");
    assert!(!known::is_trusted(&v) && !uses_repo(&v), "but no git runs in it");
    known::trust(&v).unwrap();
    assert!(known::is_trusted(&v), "the person can decide again");
}

// spec: SYNC-076
#[test]
fn sync_076_a_dot_git_file_is_known_with_the_folder_it_points_to() {
    let env = Env::new("known-gitfile");
    let (v, real) = (env.folder("vault"), env.folder("real"));
    std::fs::write(v.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
    assert!(is_repo(&v) && !known::is_known(&v));
    known::trust(&v).unwrap();
    assert!(known::is_known(&v));
    assert_eq!(known::git_dir(&v).as_deref(), Some(real.as_path()));
    // pointed somewhere else in place: not the repository that was answered about
    let other = env.folder("other");
    std::fs::write(v.join(".git"), format!("gitdir: {}\n", other.display())).unwrap();
    assert!(!known::is_known(&v));
    // a relative target is read from the vault
    let rel = env.folder("rel");
    std::fs::create_dir_all(rel.join("store")).unwrap();
    std::fs::write(rel.join(".git"), "gitdir: store\n").unwrap();
    known::trust(&rel).unwrap();
    assert!(known::is_known(&rel));
    // a .git file that points nowhere is a repository nobody can answer for
    let bad = env.folder("bad");
    std::fs::write(bad.join(".git"), "gitdir: nowhere\n").unwrap();
    assert!(known::trust(&bad).is_err());
    assert!(!known::is_known(&bad));
}

// spec: SEC-084
#[test]
fn sec_084_trust_is_lost_when_a_risky_key_is_added_and_kept_after_a_harmless_change() {
    let env = Env::new("sec-080-trust");
    let v = env.folder("vault");
    init(&env, &v);
    known::trust(&v).unwrap();
    let config = v.join(".git").join("config");
    let before = std::fs::read_to_string(&config).unwrap();
    // a harmless change keeps the trust
    std::fs::write(&config, format!("{before}[user]\n\tname = x\n[remote \"origin\"]\n\turl = https://example.com/a.git\n")).unwrap();
    assert!(known::is_known(&v) && known::is_trusted(&v) && uses_repo(&v));
    assert!(env.git.run(&v, args!["rev-parse", "--git-dir"]).unwrap().ok);
    // a key that makes git start a program: no run, and the question again
    std::fs::write(&config, format!("{before}[core]\n\tsshCommand = other-ssh\n")).unwrap();
    assert!(!known::is_trusted(&v) && !known::is_known(&v) && !uses_repo(&v), "the vault is asked about again");
    let e = env.git.run(&v, args!["status"]).unwrap_err();
    assert!(e.contains("changed since you trusted"), "{e}");
    // the person answers again: this is the configuration that is trusted now
    known::trust(&v).unwrap();
    assert!(known::is_trusted(&v) && env.git.run(&v, args!["status"]).is_ok());
    // what Shale writes itself is no change
    env.git.ok(&v, args!["config", "core.sshCommand", "third-ssh"]).unwrap();
    assert!(known::is_trusted(&v) && env.git.run(&v, args!["status"]).unwrap().ok);
    // the answer "don't use it" does not depend on the settings
    known::distrust(&v).unwrap();
    std::fs::write(&config, format!("{before}[core]\n\tfsmonitor = x\n")).unwrap();
    assert!(known::is_known(&v) && !known::is_trusted(&v));
}

// spec: SEC-084
#[test]
fn sec_084_a_record_without_a_digest_asks_again() {
    let env = Env::new("sec-080-old-record");
    let v = env.folder("vault");
    init(&env, &v);
    known::trust(&v).unwrap();
    let strip = |v: &Path| {
        let (path, _) = known::who(v).unwrap();
        let file = known::entry_file(&path).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(json.as_object_mut().unwrap().remove("risk").is_some(), "the record holds a digest");
        std::fs::write(&file, json.to_string()).unwrap();
    };
    strip(&v);
    assert!(!known::is_known(&v) && !known::is_trusted(&v), "a record from before the digest counts as changed");
    assert!(env.git.run(&v, args!["status"]).unwrap_err().contains("changed since you trusted"));
    known::trust(&v).unwrap();
    assert!(known::is_trusted(&v));
    // an old "don't use it" is still an answer
    known::distrust(&v).unwrap();
    strip(&v);
    assert!(known::is_known(&v) && !known::is_trusted(&v));
}

// spec: SEC-083
#[test]
fn sec_083_git_gets_a_path_without_empty_or_relative_entries() {
    let mut env = Env::new("sec-079-path");
    let v = env.folder("vault");
    let good = env.folder("bin");
    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut dirty = good.clone().into_os_string();
    dirty.push(format!("{sep}{sep}.{sep}bin{sep}"));
    env.git.env.push(("PATH".into(), dirty));
    let cmd = env.git.command(&v, args!["status"]);
    let path = cmd.get_envs().find(|(k, _)| *k == "PATH").and_then(|(_, v)| v).expect("PATH is set").to_os_string();
    assert_eq!(std::env::split_paths(&path).collect::<Vec<_>>(), vec![good]);
}
