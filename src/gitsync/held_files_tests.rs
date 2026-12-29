//! A held file stays on this computer and the rest is sent (#1681, SYNC-236 to SYNC-238), and the switch "this server is mine"
//! (SYNC-240 to SYNC-243), with real git and a real bare remote.

use crate::git::tests::{write, Env};
use crate::git::*;
use crate::gitsync::{sync, Report};
use std::path::{Path, PathBuf};

const PERSON: &str = "---\ntype: person\n---\nBerta Beispiel lives at the end of the road\n";

fn opts(env: &Env) -> Options {
    Options { private_folders: vec!["Adressbuch".into()], ..env.opts("test") }
}

fn run(env: &Env, v: &Path) -> Report {
    sync(&env.git, v, &opts(env), &TreeLock::default()).unwrap()
}

fn on_remote(env: &Env, remote: &Path) -> Vec<String> {
    env.git(remote, &["ls-tree", "-r", "--name-only", "main"]).lines().map(String::from).collect()
}

/// Every name and every blob of every object the remote holds, as one text.
fn everything_on(env: &Env, remote: &Path) -> String {
    let objects = env.git(remote, &["rev-list", "--objects", "--all"]);
    let mut all = objects.clone();
    for line in objects.lines() {
        let id = line.split(' ').next().unwrap();
        if env.git(remote, &["cat-file", "-t", id]) == "blob" {
            all.push_str(&env.git(remote, &["cat-file", "blob", id]));
        }
    }
    all
}

fn move_file(v: &Path, from: &str, to: &str) {
    let to = v.join(to);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::rename(v.join(from), to).unwrap();
}

fn commit_all(env: &Env, v: &Path, message: &str) {
    env.git(v, &["add", "-A"]);
    env.git(v, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", message]);
}

// spec: SYNC-236
#[test]
fn sync_236_a_held_contact_stays_and_the_changed_note_arrives() {
    let env = Env::new("held-rest");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    assert!(run(&env, &v).pushed);
    write(&v, "Note.md", "two\n");
    write(&v, "Adressbuch/Berta Beispiel.md", PERSON);
    let r = run(&env, &v);
    assert!(r.pushed, "{r:?}");
    assert_eq!(env.git(&remote, &["show", "main:Note.md"]), "two");
    let all = everything_on(&env, &remote);
    assert!(!all.contains("Berta") && !all.contains("end of the road"), "neither the name nor the text is on the server: {all}");
    assert!(v.join("Adressbuch/Berta Beispiel.md").is_file());
}

// spec: SYNC-236
#[test]
fn sync_236_a_held_file_in_an_unpushed_commit_stops_the_push() {
    let env = Env::new("held-committed");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    assert!(run(&env, &v).pushed);
    let tip = env.git(&remote, &["rev-parse", "main"]);
    write(&v, "Adressbuch/Berta.md", PERSON);
    commit_all(&env, &v, "by hand");
    // a later version that is held too does not hide the committed one
    write(&v, "Adressbuch/Berta.md", "---\ntype: person\n---\nanother version\n");
    let r = run(&env, &v);
    assert!(!r.pushed, "{r:?}");
    assert!(r.blocked.iter().any(|f| f.committed && f.path == "Adressbuch/Berta.md"), "{r:?}");
    assert!(r.summary().contains("push held back"), "{}", r.summary());
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), tip);
}

// spec: SYNC-237
#[test]
fn sync_237_a_move_into_a_held_place_leaves_the_file_on_the_server_and_on_the_other_device() {
    let env = Env::new("held-move");
    let remote = env.bare();
    let v = env.vault("a", &remote);
    write(&v, "Berta.md", "a note about the garden\n");
    write(&v, "Note.md", "one\n");
    assert!(run(&env, &v).pushed);
    let other = env.vault("b", &remote);
    assert!(run(&env, &other).blocked.is_empty());
    // moved into the folder of the address book: the new half is held, the removal must wait
    move_file(&v, "Berta.md", "Adressbuch/Berta.md");
    write(&v, "Note.md", "two\n");
    let r = run(&env, &v);
    assert!(r.pushed, "{r:?}");
    assert_eq!(r.held_moves.iter().map(|m| (m.from.clone(), m.to.clone())).collect::<Vec<_>>(), [(PathBuf::from("Berta.md"), PathBuf::from("Adressbuch/Berta.md"))]);
    assert_eq!(on_remote(&env, &remote), ["Berta.md", "Note.md"]);
    run(&env, &other);
    assert!(other.join("Berta.md").is_file(), "the file did not vanish on the other device");
    // and at every later sync
    let r = run(&env, &v);
    assert_eq!(r.held_moves.len(), 1, "{r:?}");
    assert_eq!(on_remote(&env, &remote), ["Berta.md", "Note.md"]);
}

// spec: SYNC-237, SYNC-089
#[test]
fn sync_237_a_folder_moved_into_an_ignored_private_folder_keeps_the_server_files() {
    let env = Env::new("held-folder");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Friends/Berta.md", "garden\n");
    write(&v, "Friends/Cem.md", "boat\n");
    write(&v, "Note.md", "one\n");
    write(&v, ".gitignore", "/Adressbuch/\n");
    assert!(run(&env, &v).pushed);
    move_file(&v, "Friends", "Adressbuch/Friends");
    let r = run(&env, &v);
    assert_eq!(r.held_moves.len(), 2, "{r:?}");
    let files = on_remote(&env, &remote);
    assert!(files.contains(&"Friends/Berta.md".to_string()) && files.contains(&"Friends/Cem.md".to_string()), "{files:?}");
    assert!(!files.iter().any(|f| f.starts_with("Adressbuch/")), "{files:?}");
}

// spec: SYNC-237
#[test]
fn sync_237_a_note_that_becomes_private_keeps_its_server_version_and_no_removal_is_made() {
    let env = Env::new("held-private");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Berta.md", "a note about the garden\n");
    assert!(run(&env, &v).pushed);
    write(&v, "Berta.md", PERSON);
    let r = run(&env, &v);
    assert_eq!(r.blocked.len(), 1, "{r:?}");
    assert_eq!(env.git(&remote, &["show", "main:Berta.md"]), "a note about the garden");
    assert!(!everything_on(&env, &remote).contains("end of the road"));
}

// spec: SYNC-238
#[test]
fn sync_238_a_change_of_the_other_side_to_a_held_file_stops_the_sync_and_loses_neither_text() {
    let env = Env::new("held-clash");
    let remote = env.bare();
    let v = env.vault("a", &remote);
    write(&v, "Berta.md", "first\n");
    write(&v, "Note.md", "one\n");
    assert!(run(&env, &v).pushed);
    let other = env.vault("b", &remote);
    run(&env, &other);
    write(&other, "Berta.md", "changed on the other device\n");
    assert!(run(&env, &other).pushed);
    write(&v, "Berta.md", PERSON);
    write(&v, "Note.md", "two\n");
    let err = sync(&env.git, &v, &opts(&env), &TreeLock::default()).unwrap_err();
    assert!(err.contains("Berta.md") && err.contains("stays on this computer"), "{err}");
    assert_eq!(std::fs::read_to_string(v.join("Berta.md")).unwrap(), PERSON);
    assert_eq!(env.git(&remote, &["show", "main:Berta.md"]), "changed on the other device");
    // the way out: rename it, the server's version comes in and ours stays beside it
    move_file(&v, "Berta.md", "Adressbuch/Berta.md");
    let r = run(&env, &v);
    assert!(r.pushed, "{r:?}");
    assert_eq!(std::fs::read_to_string(v.join("Adressbuch/Berta.md")).unwrap(), PERSON);
    assert_eq!(std::fs::read_to_string(v.join("Berta.md")).unwrap(), "changed on the other device\n");
}

// spec: SYNC-238
#[test]
fn sync_238_a_merge_while_a_file_is_held_leaves_it_alone() {
    let env = Env::new("held-merge");
    let remote = env.bare();
    let v = env.vault("a", &remote);
    write(&v, "Note.md", "one\n");
    assert!(run(&env, &v).pushed);
    let other = env.vault("b", &remote);
    run(&env, &other);
    write(&other, "Other.md", "from the other device\n");
    assert!(run(&env, &other).pushed);
    write(&v, "Adressbuch/Berta.md", PERSON);
    write(&v, "Note.md", "two\n");
    let r = run(&env, &v);
    assert!(r.pushed, "{r:?}");
    assert!(v.join("Other.md").is_file());
    assert_eq!(std::fs::read_to_string(v.join("Adressbuch/Berta.md")).unwrap(), PERSON);
    assert!(!everything_on(&env, &remote).contains("end of the road"));
}

// spec: SYNC-240, SYNC-241
#[test]
fn sync_241_with_the_switch_on_everything_goes() {
    let env = Env::new("own-on");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    write(&v, "Adressbuch/Berta.md", PERSON);
    own_server::turn_on(&env.git, &v).unwrap();
    let r = run(&env, &v);
    assert!(r.pushed && r.blocked.is_empty() && r.own_server == own_server::Standing::On, "{r:?}");
    assert!(on_remote(&env, &remote).contains(&"Adressbuch/Berta.md".to_string()));
}

// spec: SYNC-242
#[test]
fn sync_242_another_address_switches_it_off_again() {
    let env = Env::new("own-moved");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    own_server::turn_on(&env.git, &v).unwrap();
    assert!(run(&env, &v).pushed);
    let second = env.folder("second.git");
    env.git(&second, &["init", "--quiet", "--bare"]);
    env.git(&v, &["remote", "set-url", "origin", second.to_str().unwrap()]);
    write(&v, "Adressbuch/Berta.md", PERSON);
    let r = run(&env, &v);
    assert_eq!(r.own_server, own_server::Standing::Changed, "{r:?}");
    assert_eq!(r.blocked.len(), 1, "{r:?}");
    assert!(!own_server::is_on(&v) && own_server::needs_resave(&v));
    assert!(!everything_on(&env, &second).contains("Berta"));
}

// spec: SYNC-236, SYNC-242
#[test]
fn sync_242_private_notes_sent_to_the_old_server_do_not_follow_to_a_new_one() {
    let env = Env::new("own-follow");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    write(&v, "Adressbuch/Berta.md", PERSON);
    own_server::turn_on(&env.git, &v).unwrap();
    assert!(run(&env, &v).pushed);
    let second = env.folder("second.git");
    env.git(&second, &["init", "--quiet", "--bare"]);
    env.git(&v, &["remote", "set-url", "origin", second.to_str().unwrap()]);
    let r = run(&env, &v);
    assert!(!r.pushed && r.blocked.iter().any(|f| f.committed), "{r:?}");
    assert!(env.git(&second, &["for-each-ref"]).is_empty(), "nothing went to the new server");
}

// spec: SYNC-236
#[test]
fn sync_236_with_another_push_address_the_check_looks_at_what_that_server_lacks() {
    let env = Env::new("push-url");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    write(&v, "Adressbuch/Berta.md", PERSON);
    commit_all(&env, &v, "by hand");
    // (the address that is fetched from has the commit, the one that is pushed to has nothing)
    env.git(&v, &["push", "--quiet", "origin", "HEAD:refs/heads/main"]);
    let second = env.folder("second.git");
    env.git(&second, &["init", "--quiet", "--bare"]);
    env.git(&v, &["remote", "set-url", "--push", "origin", second.to_str().unwrap()]);
    crate::git::known::trust(&v).unwrap();
    let r = run(&env, &v);
    assert!(!r.pushed && r.blocked.iter().any(|f| f.committed), "{r:?}");
    assert!(env.git(&second, &["for-each-ref"]).is_empty(), "nothing went to the push address");
}

// spec: SYNC-242
#[test]
fn sync_242_an_address_that_git_rewrites_counts_as_the_one_used() {
    let env = Env::new("own-rewrite");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    own_server::turn_on(&env.git, &v).unwrap();
    assert_eq!(own_server::check(&env.git, &v), own_server::Standing::On);
    // the address in the settings is the same; git sends the push elsewhere
    let second = env.folder("second.git");
    env.git(&second, &["init", "--quiet", "--bare"]);
    let key = format!("url.{}.pushInsteadOf", second.to_str().unwrap());
    env.git(&v, &["config", &key, remote.to_str().unwrap()]);
    assert_eq!(own_server::check(&env.git, &v), own_server::Standing::Changed);
}

// spec: SYNC-240
#[test]
fn sync_240_the_switch_is_in_no_file_of_the_vault() {
    let env = Env::new("own-private");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    own_server::turn_on(&env.git, &v).unwrap();
    run(&env, &v);
    let status = env.git(&v, &["status", "--porcelain", "--ignored"]);
    assert!(status.is_empty(), "{status}");
    assert_eq!(on_remote(&env, &remote), ["Note.md"]);
}

// spec: SYNC-243
#[test]
fn sync_243_after_switching_off_the_old_state_file_is_not_committed_until_it_is_written_again() {
    let env = Env::new("own-resave");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    own_server::turn_on(&env.git, &v).unwrap();
    assert!(run(&env, &v).pushed);
    own_server::turn_off(&v).unwrap();
    write(&v, ".shale/state.json", "{\"note\": \"whole\"}\n");
    run(&env, &v);
    assert!(!on_remote(&env, &remote).contains(&".shale/state.json".to_string()));
    own_server::resaved(&v).unwrap();
    run(&env, &v);
    assert!(on_remote(&env, &remote).contains(&".shale/state.json".to_string()));
}

// spec: SYNC-244
#[test]
fn sync_244_a_sync_with_a_held_note_opens_the_vault_at_most_once() {
    use crate::git::seen::WORK;
    let env = Env::new("held-opens");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    write(&v, "Mail.md", "---\ntype: email\n---\nhi\n");
    let opens = || {
        let before = WORK.get().0;
        let r = run(&env, &v);
        assert_eq!(r.blocked.len(), 1, "{r:?}");
        WORK.get().0 - before
    };
    // the commit's check and the push's check share one opening (only Unix can tell that nothing changed between them)
    assert_eq!(opens(), if cfg!(unix) { 1 } else { 2 });
    // nothing changed: the held note is judged again, without the vault (only Unix can tell that nothing changed)
    assert_eq!(opens(), if cfg!(unix) { 0 } else { 1 });
    write(&v, "Note.md", "two\n");
    assert_eq!(opens(), if cfg!(unix) { 1 } else { 2 });
}

// spec: SYNC-244, SYNC-241
#[test]
fn sync_244_a_contact_added_while_the_switch_was_on_is_seen_when_it_is_off_again() {
    let env = Env::new("held-switch");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    assert!(run(&env, &v).blocked.is_empty());
    own_server::turn_on(&env.git, &v).unwrap();
    write(&v, "Contact.md", "---\ntype: person\nname: Grace Hopper\n---\n");
    assert!(run(&env, &v).pushed);
    own_server::turn_off(&v).unwrap();
    write(&v, "Meeting.md", "Met Grace Hopper today.\n");
    let r = run(&env, &v);
    assert!(r.blocked.iter().any(|f| f.path == "Meeting.md"), "{r:?}");
}
