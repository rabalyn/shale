//! The answer about a repository Shale knows (SYNC-076, SEC-029).

use super::tests::Env;
use super::{connect, is_repo, known, uses_repo};
use std::path::Path;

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

// spec: SYNC-076, SYNC-004, SEC-029
#[test]
fn sync_076_connect_trusts_the_repository_it_makes_and_refuses_the_one_it_finds_untrusted() {
    let env = Env::new("known-connect");
    let (made, found) = (env.folder("made"), env.folder("found"));
    connect(&env.git, &made, "git@example.com:me/notes.git").unwrap();
    assert!(known::is_known(&made) && known::is_trusted(&made), "Shale made this .git (SYNC-004)");
    init(&env, &found);
    let e = connect(&env.git, &found, "git@example.com:me/notes.git").unwrap_err();
    assert!(e.contains("not trusted"), "{e}");
    assert!(super::remote_url(&env.git, &found).is_none());
    known::trust(&found).unwrap();
    connect(&env.git, &found, "git@example.com:me/notes.git").unwrap();
    assert_eq!(super::remote_url(&env.git, &found).as_deref(), Some("git@example.com:me/notes.git"));
}
