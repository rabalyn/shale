//! The holding window against real `git` (CHAT-443): sync commits and file history snapshots leave the young
//! chat notes and their files out, and take them when they are old enough.

use crate::git::history::{self, Reason, Request};
use crate::git::holding::Holding;
use crate::git::tests::{read, write, Env};
use crate::git::*;
use crate::gitsync::sync;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const NOTE: &str = "addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27.md";
const ARCHIVE: &str = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\n---\n\n# Dev\n\n![[z_media/2026/11/a.png]] ^m-1\n";

fn opts_held(env: &Env, hours: u32, later: Duration) -> Options {
    Options { holding: Some(Holding { folders: vec!["addons/Chat".into()], addons: "addons".into(), window: Duration::from_secs(u64::from(hours) * 3600), now: SystemTime::now() + later }), ..env.opts("laptop") }
}

fn vault_with_chat(vault: &Path) {
    write(vault, NOTE, ARCHIVE);
    write(vault, "z_media/2026/11/a.png", "png");
    write(vault, "z_media/2026/11/other.png", "png");
    write(vault, "Notes/Plain.md", "a note\n");
}

fn tracked(env: &Env, vault: &Path) -> Vec<String> {
    env.git(vault, &["ls-files"]).lines().map(str::to_string).collect()
}

// spec: CHAT-443
#[test]
fn a_sync_leaves_the_young_chat_note_and_its_file_out_and_takes_them_after_the_window() {
    let env = Env::new("hold-sync");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    vault_with_chat(&v);
    let tree = TreeLock::default();
    let r = sync(&env.git, &v, &opts_held(&env, 24, Duration::ZERO), &tree).unwrap();
    assert!(r.pushed);
    let files = tracked(&env, &v);
    assert!(files.contains(&"Notes/Plain.md".to_string()) && files.contains(&"z_media/2026/11/other.png".to_string()), "{files:?}");
    assert!(!files.iter().any(|f| f.starts_with("addons/Chat/") || f == "z_media/2026/11/a.png"), "held: {files:?}");
    assert_eq!(read(&v, NOTE), ARCHIVE, "the file stays where it is, untouched");
    // a second sync inside the window changes nothing, and does not lose the file
    assert_eq!(sync(&env.git, &v, &opts_held(&env, 24, Duration::from_secs(3600)), &tree).unwrap().committed, 0);
    assert_eq!(read(&v, NOTE), ARCHIVE);
    // unchanged for the window: committed like any note
    let r = sync(&env.git, &v, &opts_held(&env, 24, Duration::from_secs(25 * 3600)), &tree).unwrap();
    assert_eq!(r.committed, 2);
    let files = tracked(&env, &v);
    assert!(files.contains(&NOTE.to_string()) && files.contains(&"z_media/2026/11/a.png".to_string()), "{files:?}");
    // off (0 hours): nothing is held
    write(&v, NOTE, &format!("{ARCHIVE}\nmore\n"));
    assert_eq!(sync(&env.git, &v, &opts_held(&env, 0, Duration::ZERO), &tree).unwrap().committed, 1);
}

// spec: CHAT-443
#[test]
fn a_held_file_the_remote_changed_too_is_committed_before_the_merge_and_nothing_is_lost() {
    let env = Env::new("hold-clash");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&b, NOTE, &ARCHIVE.replace("# Dev", "# Dev from b"));
    env.sync(&b);
    write(&a, NOTE, &ARCHIVE.replace("# Dev", "# Dev from a"));
    let r = sync(&env.git, &a, &opts_held(&env, 24, Duration::ZERO), &TreeLock::default()).unwrap();
    assert!(r.pushed, "{r:?}");
    let all: String = tracked(&env, &a).iter().filter(|f| f.starts_with("addons/Chat/")).map(|f| read(&a, f)).collect();
    assert!(all.contains("from a") && all.contains("from b"), "both sides survive (as a conflict copy): {all}");
}

fn repo_files(repo: &history::Repo) -> Vec<String> {
    repo.run_for_test(&["ls-tree", "-r", "--name-only", "HEAD"]).lines().map(str::to_string).collect()
}

// spec: CHAT-443
#[test]
fn a_snapshot_of_the_file_history_leaves_the_young_chat_note_out_and_takes_it_later() {
    let env = Env::new("hold-snap");
    let vault = env.folder("vault");
    let root = env.folder("data/history");
    let repo = history::locate(&env.git, &vault, &root).unwrap();
    history::ensure(&repo).unwrap();
    vault_with_chat(&vault);
    let paths = vec![PathBuf::from(NOTE), PathBuf::from("Notes/Plain.md")];
    let snap = |o: &Options, req: Request| history::snapshot(&repo, o, &req, &TreeLock::default(), Duration::from_secs(5)).unwrap();
    let young = opts_held(&env, 24, Duration::ZERO);
    assert!(matches!(snap(&young, Request::new(Reason::Save, paths.clone())), history::Outcome::Committed(_)));
    assert_eq!(repo_files(&repo), vec!["Notes/Plain.md"]);
    assert_eq!(snap(&young, Request::new(Reason::Save, vec![PathBuf::from("addons/Chat")])), history::Outcome::Unchanged, "a folder as well");
    // after the window
    let old = opts_held(&env, 24, Duration::from_secs(25 * 3600));
    assert!(matches!(snap(&old, Request::new(Reason::Save, paths)), history::Outcome::Committed(_)));
    assert_eq!(repo_files(&repo), vec!["Notes/Plain.md", NOTE]);
}

// spec: CHAT-443
#[test]
fn the_holding_window_of_the_settings_is_the_one_of_the_window_and_of_the_command_line_and_a_bad_folder_holds_nothing() {
    let dir = test_dir::TestDir::new("holding-of-config");
    let vdata = crate::vault_state::VaultData::load(&dir).0;
    let mut cfg = crate::config::Config { chat_archive_folder: "Chat".into(), chat_hold_hours: 6, ..Default::default() };
    let h = Holding::of_config(&vdata, &cfg).expect("a folder of the vault holds");
    // the folder below the addons folder only: the setting names no old vault folder (ADDON-039)
    assert_eq!((h.folders, h.addons, h.window), (vec![std::path::PathBuf::from("addons/Chat")], "addons".to_string(), Duration::from_secs(6 * 3600)));
    cfg.chat_archive_folder = "../outside".into();
    assert!(Holding::of_config(&vdata, &cfg).is_none(), "a folder that is no folder of the vault holds nothing");
}
