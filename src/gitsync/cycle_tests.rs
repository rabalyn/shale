//! The sync cycle of the git sync add-on against real `git` and local bare repositories in temporary folders
//! (SYNC-001...SYNC-012, SYNC-016...), and the tests of the core git service that need a sync as their fixture.

use crate::git::tests::{assert_no_markers, media, read, remote_object, stored_pointer, write, Env, STAMP};

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

use crate::git::*;
use crate::gitsync::{connect, sync, sync_report, Files, Report};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

// spec: SEC-031
#[test]
fn sec_031_a_committed_lfsconfig_cannot_move_the_media_to_another_server() {
    let env = Env::new("sec-031-lfs");
    let v = env.folder("v");
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, "https://git.example.com/me/notes.git").unwrap();
    lfs::check_config(&env.git, &v).unwrap();
    for (text, fine) in [
        ("[lfs]\n\turl = https://git.example.com/me/notes.git/info/lfs\n", true),
        ("[core]\n\tfoo = bar\n", true),
        ("[lfs]\n\turl = https://other.example.net/x/info/lfs\n", false),
        ("[lfs]\n\turl = http://git.example.com/x/info/lfs\n", false),
        ("[remote \"origin\"]\n\tlfsurl = https://other.example.net/x\n", false),
        ("[lfs]\n\tpushurl = file:///somewhere\n", false),
    ] {
        write(&v, ".lfsconfig", text);
        let r = lfs::check_config(&env.git, &v);
        assert_eq!(r.is_ok(), fine, "{text}: {r:?}");
        if let Err(e) = r {
            assert!(e.contains(".lfsconfig"), "{e}");
        }
    }
}

// spec: SYNC-006, SYNC-002
#[test]
fn commits_everything_with_prefix_and_suffix_but_not_temp_files() {
    let env = Env::new("commit");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "hello\n");
    write(&v, ".shale/settings.json", "{}\n");
    write(&v, "sub/.shale-tmp-1-2-3", "half written");
    write(&v, ".shale-tmp-4-5-6", "half written");
    // the undo histories stay on the device (EDIT-022)
    write(&v, ".shale/undo/0123456789abcdef.json", "{}\n");
    // so does the cache of the media hashes (IMP-099, #999)
    write(&v, ".shale/media-hashes.json", "{}\n");
    // and what the personal-data check remembers (SITE-093)
    write(&v, ".shale/personal-data.json", "{}\n");
    write(&v, ".shale/personal-scan.json", "{}\n");
    let opts = Options { commit_prefix: "[notes] ".into(), commit_suffix: " #auto".into(), host: "laptop".into(), stamp: STAMP.into(), holding: None, private_folders: vec![], failed: Default::default() };
    let r = sync(&env.git, &v, &opts, &TreeLock::default()).unwrap();
    assert_eq!(r.committed, 2);
    assert!(!r.remote);
    assert_eq!(env.git(&v, &["log", "-1", "--format=%s"]), "[notes] Sync from laptop: 2 file(s) #auto");
    assert_eq!(env.git(&v, &["log", "-1", "--format=%an <%ae>"]), "Shale <shale@localhost>");
    let files = env.git(&v, &["ls-files"]);
    assert_eq!(files.lines().collect::<Vec<_>>(), vec![".shale/settings.json", "Note.md"]);
    // nothing changed: no new commit
    let r = env.sync(&v);
    assert_eq!(r.committed, 0);
    assert_eq!(env.git(&v, &["rev-list", "--count", "HEAD"]), "1");
    assert!(r.summary().contains("no remote"));
}

// spec: SYNC-006, DATA-021
#[test]
fn data_021_a_half_renamed_note_gets_its_name_back_before_the_commit_and_hidden_swap_files_are_never_committed() {
    let env = Env::new("hidden-names");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Plan.md", "my plan\n");
    let opts = Options { commit_prefix: String::new(), commit_suffix: String::new(), host: "laptop".into(), stamp: STAMP.into(), holding: None, private_folders: vec![], failed: Default::default() };
    sync(&env.git, &v, &opts, &TreeLock::default()).unwrap();
    // a crash left the note under its hidden name (long ago), and a swap file next to it
    fs::rename(v.join("Plan.md"), v.join(format!("{}1-2-0-Plan.md", shale_fsio::CASE_PREFIX))).unwrap();
    write(&v, &format!("{}1-3-0-{:016x}-Other.md", shale_fsio::SWAP_PREFIX, 0), "left over");
    let r = sync(&env.git, &v, &opts, &TreeLock::default()).unwrap();
    // the note is back under its name, so nothing is deleted; the old swap file is settled before the commit: its text is a visible conflict
    // copy (the one change of this sync), and no hidden name is ever committed
    assert_eq!(r.committed, 1);
    assert_eq!(fs::read_to_string(v.join("Plan.md")).unwrap(), "my plan\n");
    let files = env.git(&v, &["ls-files"]);
    let files: Vec<&str> = files.lines().collect();
    assert!(files.len() == 2 && files.contains(&"Plan.md") && files.iter().any(|f| f.starts_with("Other (conflict ")), "{files:?}");
    // a young swap file (a save that may be running now) and a temporary file are left out of the commit, and the sync does not wait for them
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    write(&v, &format!("{}1-9-{now}-{:016x}-Young.md", shale_fsio::SWAP_PREFIX, 0), "running");
    write(&v, &format!("{}1-9-9", shale_fsio::TMP_PREFIX), "half written");
    let r = sync(&env.git, &v, &opts, &TreeLock::default()).unwrap();
    assert_eq!(r.committed, 0);
    // a name that is too young may belong to a rename that is running now: the sync stops with an error and commits nothing
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    fs::rename(v.join("Plan.md"), v.join(format!("{}1-4-{now}-Plan.md", shale_fsio::CASE_PREFIX))).unwrap();
    let Err(e) = sync(&env.git, &v, &opts, &TreeLock::default()) else { panic!("the sync must stop") };
    assert!(e.contains("renamed"), "{e}");
    assert_eq!(env.git(&v, &["rev-list", "--count", "HEAD"]), "2");
}

// spec: SYNC-006, DATA-021, DATA-022
#[cfg(unix)]
#[test]
fn data_021_a_hidden_name_that_cannot_be_settled_stops_the_sync_and_names_the_file() {
    let env = Env::new("hidden-stuck");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "hello\n");
    let opts = Options { commit_prefix: String::new(), commit_suffix: String::new(), host: "laptop".into(), stamp: STAMP.into(), holding: None, private_folders: vec![], failed: Default::default() };
    sync(&env.git, &v, &opts, &TreeLock::default()).unwrap();
    // a hidden link whose old name is taken: it is neither a file nor a folder, so nothing can be done with it
    let hidden = v.join(format!("{}1-2-0-Link.md", shale_fsio::CASE_PREFIX));
    std::os::unix::fs::symlink("Note.md", &hidden).unwrap();
    write(&v, "Link.md", "taken\n");
    let Err(e) = sync(&env.git, &v, &opts, &TreeLock::default()) else { panic!("the sync must stop") };
    assert!(e.contains(".shale-case-") && e.contains("hidden name"), "{e}");
    assert_eq!(env.git(&v, &["rev-list", "--count", "HEAD"]), "1", "nothing was committed");
}

// spec: SYNC-006, DATA-021, DATA-022
#[cfg(unix)]
#[test]
fn data_021_an_unreadable_folder_stops_the_sync_only_when_git_tracks_files_below_it() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new("unreadable");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "hello\n");
    write(&v, "tracked/a.md", "a\n");
    let opts = Options { commit_prefix: String::new(), commit_suffix: String::new(), host: "laptop".into(), stamp: STAMP.into(), holding: None, private_folders: vec![], failed: Default::default() };
    sync(&env.git, &v, &opts, &TreeLock::default()).unwrap();
    // a `lost+found` that git knows nothing of: the sync goes on (git ignores what it cannot read only when it is no tracked folder)
    let lost = v.join("lost+found");
    fs::create_dir(&lost).unwrap();
    fs::set_permissions(&lost, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&lost).is_ok() {
        fs::set_permissions(&lost, fs::Permissions::from_mode(0o755)).unwrap();
        return; // root reads everything
    }
    write(&v, "Note.md", "changed\n");
    let r = sync(&env.git, &v, &opts, &TreeLock::default());
    // a tracked folder that cannot be read stops it, with an error that names the folder
    let tracked = v.join("tracked");
    fs::set_permissions(&tracked, fs::Permissions::from_mode(0o000)).unwrap();
    let stopped = sync(&env.git, &v, &opts, &TreeLock::default());
    fs::set_permissions(&tracked, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&lost, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(r.is_ok(), "an untracked unreadable folder does not stop the sync: {:?}", r.err());
    let Err(e) = stopped else { panic!("a tracked folder that cannot be read must stop the sync") };
    assert!(e.contains("tracked") && e.contains("cannot be read"), "{e}");
}

// spec: SYNC-007
#[test]
fn two_vaults_sync_through_a_bare_remote() {
    let env = Env::new("two");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "from a\n");
    write(&a, ".shale/settings.json", "{\"people_dir\": \"Leute\"}\n");
    let r = env.sync(&a);
    assert!(r.pushed && r.remote);
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), env.git(&a, &["rev-parse", "HEAD"]));

    // a second machine starts from an empty folder
    let b = env.vault("b", &remote);
    let r = env.sync(&b);
    assert_eq!(read(&b, "Note.md"), "from a\n");
    assert_eq!(read(&b, ".shale/settings.json"), "{\"people_dir\": \"Leute\"}\n");
    assert!(r.changed.contains(&PathBuf::from("Note.md")));
    assert!(r.changed.contains(&PathBuf::from(".shale/settings.json")));

    // b edits, a fast-forwards
    write(&b, "Note.md", "from b\n");
    write(&b, "New.md", "new\n");
    env.sync(&b);
    let r = env.sync(&a);
    assert_eq!(read(&a, "Note.md"), "from b\n");
    assert_eq!(read(&a, "New.md"), "new\n");
    let mut changed = r.changed.clone();
    changed.sort();
    assert_eq!(changed, vec![PathBuf::from("New.md"), PathBuf::from("Note.md")]);
    assert_eq!(env.git(&a, &["rev-parse", "HEAD"]), env.git(&b, &["rev-parse", "HEAD"]));
}

// spec: MEDIA-023, SYNC-007
#[test]
fn a_vault_with_outside_links_syncs_only_its_own_files_and_leaves_the_outside_files_alone() {
    let env = Env::new("outside-media");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    // the library folder and a loose file sit next to the vault, never inside it
    let videos = env.folder("Videos");
    write(&videos, "2024/clip.mp4", "outside video");
    let loose = env.folder("loose");
    write(&loose, "pic.png", "outside picture");
    let file_link = crate::media::testdata::file_address(&loose.join("pic.png"));
    let note = format!("# Trip\n\n![[@Videos/2024/clip.mp4]]\n\n![]({file_link})\n");
    write(&a, "Trip.md", &note);
    write(&a, "z_media/2026/11/261122_inside.png", "a copy in the vault");
    let outside_before = (read(&videos, "2024/clip.mp4"), read(&loose, "pic.png"), fs::metadata(videos.join("2024/clip.mp4")).unwrap().modified().unwrap());
    let r = env.sync(&a);
    assert!(r.pushed && r.remote);
    let tracked: Vec<String> = env.git(&a, &["ls-files"]).lines().map(String::from).collect();
    assert_eq!(tracked, ["Trip.md", "z_media/2026/11/261122_inside.png"], "the links are text; the files they name are not in the history");
    assert!(env.git(&remote, &["ls-tree", "-r", "--name-only", "main"]).lines().all(|f| !f.contains("clip.mp4") && !f.contains("pic.png")), "nor on the server");
    // another device gets the note with its links, and not the files
    let b = env.vault("b", &remote);
    env.sync(&b);
    assert_eq!(read(&b, "Trip.md"), note);
    assert!(!b.join("2024").exists() && !b.join("Videos").exists() && !b.join("pic.png").exists() && !b.join("clip.mp4").exists());
    // a change of the note on the second device comes back; the outside files were never touched
    write(&b, "Trip.md", &format!("{note}\nmore\n"));
    env.sync(&b);
    env.sync(&a);
    assert!(read(&a, "Trip.md").ends_with("more\n"));
    assert_eq!(outside_before, (read(&videos, "2024/clip.mp4"), read(&loose, "pic.png"), fs::metadata(videos.join("2024/clip.mp4")).unwrap().modified().unwrap()), "read-only: content and time are as they were");
    assert!(!videos.join(".git").exists() && !loose.join(".git").exists());
}

// spec: SYNC-008
#[test]
fn edits_on_both_sides_become_a_conflict_copy() {
    let env = Env::new("conflict");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Plans/Note.md", "base\n");
    write(&a, "Plan.excalidraw.md", "base drawing\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);

    write(&a, "Plans/Note.md", "a's version\n");
    write(&a, "Plan.excalidraw.md", "a's drawing\n");
    write(&a, "Only a.md", "a\n");
    env.sync(&a);
    write(&b, "Plans/Note.md", "b's version\n");
    write(&b, "Plan.excalidraw.md", "b's drawing\n");
    write(&b, "Only b.md", "b\n");
    let r = env.sync(&b);

    // the remote version stays, the local one is next to it
    assert_eq!(read(&b, "Plans/Note.md"), "a's version\n");
    assert_eq!(read(&b, "Plans/Note (conflict 2026-11-14 1200).md"), "b's version\n");
    assert_eq!(read(&b, "Plan.excalidraw.md"), "a's drawing\n");
    assert_eq!(read(&b, "Plan (conflict 2026-11-14 1200).excalidraw.md"), "b's drawing\n");
    assert_eq!(read(&b, "Only a.md"), "a\n");
    assert_eq!(read(&b, "Only b.md"), "b\n");
    assert_eq!(r.conflicts.len(), 2, "{r:?}");
    assert!(r.pushed);
    assert_no_markers(&b);
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
    // both histories are in the remote
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), env.git(&b, &["rev-parse", "HEAD"]));

    // the first machine gets both versions
    let r = env.sync(&a);
    assert_eq!(read(&a, "Plans/Note (conflict 2026-11-14 1200).md"), "b's version\n");
    assert_eq!(read(&a, "Plans/Note.md"), "a's version\n");
    assert!(r.conflicts.is_empty());
    assert_no_markers(&a);
}

// spec: SEC-056
#[test]
#[cfg(unix)]
fn sec_056_a_link_in_the_repository_is_checked_out_as_a_plain_file() {
    let env = Env::new("checkout-link");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "base\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    // another client (or a hand-made commit) puts a link into the history: `z_media` pointing out of the vault
    let outside = test_dir::TestDir::new("sync-checkout-link-outside");
    std::os::unix::fs::symlink(&*outside, a.join("z_media")).unwrap();
    let raw = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(&a).args(["-c", "user.name=t", "-c", "user.email=t@example.org", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    raw(&["add", "-A"]);
    raw(&["commit", "-q", "-m", "a link"]);
    raw(&["push", "-q", "origin", "HEAD"]);
    env.sync(&b);
    let meta = fs::symlink_metadata(b.join("z_media")).expect("the entry arrived");
    assert!(meta.is_file(), "checked out as a plain file, not a link");
    assert!(!meta.file_type().is_symlink());
    assert_eq!(fs::read_dir(&*outside).unwrap().count(), 0, "nothing was written behind the link");
}

// spec: SEC-047
#[test]
#[cfg(unix)]
fn sec_047_a_conflict_copy_is_never_written_through_a_link() {
    let env = Env::new("conflict-link");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "base\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&a, "Note.md", "a's version\n");
    env.sync(&a);
    // the name the copy would get is a (dangling) link to a file outside the vault
    let outside = test_dir::TestDir::new("sync-conflict-link-outside");
    std::os::unix::fs::symlink(outside.join("target.md"), b.join("Note (conflict 2026-11-14 1200).md")).unwrap();
    write(&b, "Note.md", "b's version\n");
    // the link's name counts as taken (SEC-056): the copy gets the next name, nothing is written behind the link
    let report = env.sync(&b);
    assert!(!outside.join("target.md").exists(), "nothing was written behind the link");
    assert_eq!(report.conflicts.len(), 1);
    assert!(fs::symlink_metadata(b.join(&report.conflicts[0].1)).unwrap().is_file(), "the copy is a plain file");
    assert!(fs::symlink_metadata(b.join("Note (conflict 2026-11-14 1200).md")).unwrap().file_type().is_symlink(), "the link is untouched");
}

// spec: SYNC-009
#[test]
fn a_file_deleted_on_one_side_and_changed_on_the_other_is_kept() {
    let env = Env::new("delete");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Gone there.md", "base\n");
    write(&a, "Gone here.md", "base\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);

    fs::remove_file(a.join("Gone there.md")).unwrap();
    write(&a, "Gone here.md", "changed by a\n");
    env.sync(&a);
    write(&b, "Gone there.md", "changed by b\n");
    fs::remove_file(b.join("Gone here.md")).unwrap();
    env.sync(&b);

    assert_eq!(read(&b, "Gone there.md"), "changed by b\n");
    assert_eq!(read(&b, "Gone here.md"), "changed by a\n");
    env.sync(&a);
    assert_eq!(read(&a, "Gone there.md"), "changed by b\n");
    assert_eq!(read(&a, "Gone here.md"), "changed by a\n");
    assert_no_markers(&a);
}

// spec: SYNC-010
#[test]
fn a_state_conflict_keeps_the_local_state_without_a_copy() {
    let env = Env::new("state");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, STATE_PATH, "{\"open_files\": []}\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&a, STATE_PATH, "{\"open_files\": [\"A.md\"]}\n");
    env.sync(&a);
    write(&b, STATE_PATH, "{\"open_files\": [\"B.md\"]}\n");
    let r = env.sync(&b);
    assert_eq!(read(&b, STATE_PATH), "{\"open_files\": [\"B.md\"]}\n");
    assert!(r.conflicts.is_empty());
    let names: Vec<_> = fs::read_dir(b.join(".shale")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names.len(), 1, "{names:?}");
}

// spec: SYNC-005
#[test]
fn refuses_to_start_during_a_rebase_a_cherry_pick_or_a_revert() {
    let env = Env::new("refuse-ops");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "base\n");
    env.sync(&v);
    let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    let commit = |text: &str| {
        write(&v, "Note.md", text);
        env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-am", text]);
    };
    env.git(&v, &["checkout", "--quiet", "-b", "side"]);
    commit("side\n");
    env.git(&v, &["checkout", "--quiet", "main"]);
    commit("main one\n");
    let first = env.git(&v, &["rev-parse", "HEAD"]);
    commit("main two\n");
    let head = env.git(&v, &["rev-parse", "HEAD"]);
    for (start, what) in [(vec!["cherry-pick", "side"], "cherry-pick"), (vec!["revert", "--no-edit", first.as_str()], "revert"), (vec!["rebase", "side"], "rebase")] {
        let mut args = who.to_vec();
        args.extend(start);
        let args: Vec<&std::ffi::OsStr> = args.into_iter().map(std::ffi::OsStr::new).collect();
        let o = env.git.run(&v, &args).unwrap();
        assert!(!o.ok, "{what} should stop on a conflict");
        let before = read(&v, "Note.md");
        let e = env.try_sync(&v).unwrap_err();
        assert!(e.contains(what), "{e}");
        assert_eq!(read(&v, "Note.md"), before, "{what}: the sync changed a file");
        env.git(&v, &[what, "--abort"]);
        assert_eq!(env.git(&v, &["rev-parse", "HEAD"]), head, "{what} aborted: back where it was");
    }
}

// spec: SYNC-005
#[test]
fn refuses_to_start_during_a_merge_or_on_a_detached_head() {
    let env = Env::new("refuse");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "base\n");
    env.sync(&v);
    env.git(&v, &["checkout", "--quiet", "-b", "side"]);
    write(&v, "Note.md", "side\n");
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-am", "side"]);
    env.git(&v, &["checkout", "--quiet", "main"]);
    write(&v, "Note.md", "main\n");
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-am", "main"]);
    let o = env.git.run(&v, args!["-c", "user.name=t", "-c", "user.email=t@t", "merge", "side"]).unwrap();
    assert!(!o.ok);
    let before = read(&v, "Note.md");
    assert!(before.contains("<<<<<<<"));
    let head = env.git(&v, &["rev-parse", "HEAD"]);
    let e = env.try_sync(&v).unwrap_err();
    assert!(e.contains("merge"), "{e}");
    assert_eq!(read(&v, "Note.md"), before);
    assert_eq!(env.git(&v, &["rev-parse", "HEAD"]), head);
    env.git(&v, &["merge", "--abort"]);

    env.git(&v, &["checkout", "--quiet", "--detach"]);
    write(&v, "Note.md", "edited while detached\n");
    let e = env.try_sync(&v).unwrap_err();
    assert!(e.contains("detached"), "{e}");
    assert_eq!(env.git(&v, &["rev-parse", "HEAD"]), head);
    assert_eq!(read(&v, "Note.md"), "edited while detached\n");
}

// spec: SYNC-011
#[cfg(unix)]
#[test]
fn a_conflict_that_cannot_be_resolved_is_undone_and_nothing_is_lost() {
    let env = Env::new("abort");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    std::os::unix::fs::symlink("one", a.join("link")).unwrap();
    write(&a, "Note.md", "base\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    fs::remove_file(a.join("link")).unwrap();
    std::os::unix::fs::symlink("two", a.join("link")).unwrap();
    env.sync(&a);
    fs::remove_file(b.join("link")).unwrap();
    std::os::unix::fs::symlink("three", b.join("link")).unwrap();
    write(&b, "Note.md", "b's edit\n");
    let e = env.try_sync(&b).unwrap_err();
    assert!(e.contains("undone"), "{e}");
    assert!(!b.join(env.git(&b, &["rev-parse", "--git-path", "MERGE_HEAD"])).exists());
    assert_eq!(read(&b, "Note.md"), "b's edit\n");
    // git runs with `core.symlinks=false` (SEC-056): after the undo the link is a plain file holding its target
    assert_eq!(read(&b, "link"), "three");
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
    assert_eq!(env.git(&b, &["show", "HEAD:Note.md"]), "b's edit");
}

// spec: SYNC-012
#[cfg(unix)]
#[test]
fn a_rejected_push_is_reported_and_both_histories_stay() {
    let env = Env::new("reject");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "base\n");
    env.sync(&a);
    let remote_head = env.git(&remote, &["rev-parse", "main"]);
    let hook = remote.join("hooks").join("pre-receive");
    crate::test_exec::write_script(&hook, "#!/bin/sh\necho no pushes today >&2\nexit 1\n");
    write(&a, "Note.md", "local change\n");
    let e = env.try_sync(&a).unwrap_err();
    assert!(e.contains("push"), "{e}");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), remote_head);
    assert_eq!(env.git(&a, &["show", "HEAD:Note.md"]), "local change");
    assert_eq!(env.git(&a, &["rev-parse", "HEAD~1"]), remote_head);
    // the code never asks git to force anything
    let src = include_str!("../git.rs");
    assert!(!src.contains("--force") && !src.contains("\"-f\"") && !src.contains("+refs"));
}

// spec: SYNC-007
#[test]
fn a_vault_with_notes_joins_a_remote_with_notes_and_another_branch_name() {
    let env = Env::new("unrelated");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "From a.md", "a\n");
    write(&a, "Same.md", "a's\n");
    env.sync(&a);

    // an existing vault, `git init` by hand with branch master, then connected in the settings
    let c = env.folder("c");
    env.git(&c, &["init", "--quiet", "-b", "master"]);
    write(&c, "From c.md", "c\n");
    write(&c, "Same.md", "c's\n");
    connect(crate::git::TreeGuard::shared_test(), &env.git, &c, remote.to_str().unwrap()).unwrap();
    let r = env.sync(&c);
    assert_eq!(env.git(&c, &["symbolic-ref", "--short", "HEAD"]), "main");
    assert_eq!(read(&c, "From a.md"), "a\n");
    assert_eq!(read(&c, "From c.md"), "c\n");
    assert_eq!(read(&c, "Same.md"), "a's\n");
    assert_eq!(read(&c, "Same (conflict 2026-11-14 1200).md"), "c's\n");
    assert_eq!(r.conflicts.len(), 1);
    assert!(env.git(&remote, &["branch", "--list"]).lines().all(|l| l.trim_start_matches(['*', ' ']) == "main"));
    env.sync(&a);
    assert_eq!(read(&a, "From c.md"), "c\n");
}

// spec: SYNC-007
#[test]
fn an_empty_vault_and_an_empty_remote_sync_without_errors() {
    let env = Env::new("empty");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    let r = env.sync(&v);
    // nothing came in and no file was written (PERF-086)
    assert_eq!(r, Report { remote: true, files: Files::Untouched, ..Report::default() });
    write(&v, "First.md", "x\n");
    assert!(env.sync(&v).pushed);
}

// spec: PERF-086
#[test]
fn perf_086_the_report_says_untouched_only_when_no_file_was_written() {
    let env = Env::new("untouched");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, "N.md", "one\n");
    env.sync(&a);
    assert_eq!(env.sync(&b).files, Files::Written, "a note came in");
    assert_eq!(env.sync(&b).files, Files::Untouched, "nothing came in");
    write(&b, "Own.md", "b\n");
    let own = env.sync(&b);
    assert_eq!((own.committed, own.files), (1, Files::Untouched), "its own file only goes out");
    assert_ne!(own.head_before, own.head_after, "the commit of this sync");
    assert_eq!(env.sync(&b).head_before, own.head_after);
    // the note of a merge that was cut off: what putting it right writes is not all in the report
    fs::write(b.join(".git").join(MERGE_NOTE), "x").unwrap();
    assert_eq!(env.sync(&b).files, Files::Written);
    // a failed sync proves nothing
    env.git(&b, &["remote", "set-url", "origin", b.join("gone.git").to_str().unwrap()]);
    let failed = sync_report(&env.git, &b, &Options::default(), &TreeLock::default()).expect_err("there is no remote");
    assert_ne!(failed.report.files, Files::Untouched);
}

// spec: SYNC-004
#[test]
fn connect_creates_the_repository_and_updates_the_url() {
    let env = Env::new("connect");
    let v = env.folder("v");
    assert!(!is_repo(&v));
    // an absolute folder path (on Windows that needs a drive)
    let abs = if cfg!(windows) { r"C:\srv\notes.git" } else { "/srv/notes.git" };
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, abs).unwrap();
    assert!(is_repo(&v));
    assert_eq!(remote_url(&env.git, &v).as_deref(), Some(abs));
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, " https://example.org/me/notes.git ").unwrap();
    assert_eq!(remote_url(&env.git, &v).as_deref(), Some("https://example.org/me/notes.git"));
    assert!(connect(crate::git::TreeGuard::shared_test(), &env.git, &v, "ext::sh -c touch% /tmp/pwned").is_err());
    assert_eq!(remote_url(&env.git, &v).as_deref(), Some("https://example.org/me/notes.git"));
}

// spec: SYNC-004
#[test]
fn connect_hands_a_folder_with_a_space_to_git_as_one_argument() {
    let env = Env::new("connect-space");
    let v = env.folder("v");
    let spaced = env.root.join("my notes; touch pwned").join("remote.git");
    std::fs::create_dir_all(&spaced).unwrap();
    let spaced = spaced.to_string_lossy().into_owned();
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, &spaced).unwrap();
    assert_eq!(remote_url(&env.git, &v).as_deref(), Some(spaced.as_str()));
    assert!(!env.root.join("pwned").exists() && !v.join("pwned").exists());
    // a Windows path is kept as typed
    let win = r"C:\Users\Ada\OneDrive - Company\notes.git";
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, win).unwrap();
    assert_eq!(remote_url(&env.git, &v).as_deref(), Some(win));
}

// spec: SYNC-004
#[test]
fn a_vault_syncs_with_a_remote_in_a_folder_with_a_space() {
    let env = Env::new("sync-space");
    let remote = env.root.join("my notes").join("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    assert!(env.git.ok(&remote, args!["init", "--quiet", "--bare"]).is_ok());
    let v = env.folder("v");
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
    write(&v, "First.md", "x\n");
    assert!(env.sync(&v).pushed);
}

// spec: SYNC-003
#[test]
fn without_git_the_sync_reports_it() {
    let env = Env::new("nogit");
    let v = env.folder("v");
    fs::create_dir_all(v.join(".git")).unwrap();
    known::trust(&v).unwrap();
    let missing = Git { program: env.root.join("no-such-git"), env: vec![] };
    assert_eq!(missing.version(), None);
    let e = sync(&missing, &v, &env.opts("x"), &TreeLock::default()).unwrap_err();
    assert!(e.contains("could not be started"), "{e}");
    assert!(env.git.version().unwrap().starts_with("git version"));
}

// spec: SYNC-002
#[test]
fn a_repository_in_a_parent_folder_is_not_used() {
    let env = Env::new("parent");
    let outer = env.folder("outer");
    env.git(&outer, &["init", "--quiet"]);
    let v = env.folder("outer/vault");
    write(&v, "Note.md", "x\n");
    assert!(!is_repo(&v));
    assert!(env.try_sync(&v).is_err());
    assert_eq!(env.git(&outer, &["rev-list", "--all", "--count"]), "0");
}

// spec: SYNC-097, SYNC-098, SYNC-096
#[test]
fn sync_097_pictures_and_pdfs_already_committed_stay_plain_and_new_ones_go_to_lfs_after_the_block_is_current() {
    let Some(env) = Env::lfs("lfs-pictures") else { return };
    let remote = env.bare();
    let v = env.folder("v");
    env.git(&v, &["init", "--quiet"]);
    let (photo, plan, song) = (media(11), media(12), media(13));
    crate::fsutil::write_atomic(&v.join("Photo.png"), &photo).unwrap();
    crate::fsutil::write_atomic(&v.join("Plan.pdf"), &plan).unwrap();
    crate::fsutil::write_atomic(&v.join("Song.mp3"), &song).unwrap();
    write(&v, "Note.md", "a note\n");
    // old files, as in a vault that has been used for a while (git re-reads a file whose time is not older than its index)
    for old in ["Photo.png", "Plan.pdf"] {
        fs::File::options().write(true).open(v.join(old)).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)).unwrap();
    }
    env.git(&v, &["remote", "add", "origin", remote.to_str().unwrap()]);
    env.sync(&v);
    assert!(stored_pointer(&env, &v, "HEAD:Photo.png").is_none(), "plain so far");

    // setting LFS up converts the sounds and videos only (SYNC-097)
    let opts = env.opts("t");
    let tree = TreeLock::default();
    assert_eq!(lfs::setup(&env.git, &v, &opts, &tree).unwrap(), 2, ".gitattributes and the song");
    assert!(stored_pointer(&env, &v, "HEAD:Song.mp3").is_some());
    assert!(stored_pointer(&env, &v, "HEAD:Photo.png").is_none(), "an old picture stays a plain file");
    assert!(stored_pointer(&env, &v, "HEAD:Plan.pdf").is_none(), "an old PDF stays a plain file");
    assert!(read(&v, ".gitattributes").contains("*.png filter=lfs"));

    // a new picture and PDF go to LFS, an SVG stays plain, the old ones are not touched by a sync
    crate::fsutil::write_atomic(&v.join("New.png"), &media(14)).unwrap();
    crate::fsutil::write_atomic(&v.join("New.PDF"), &media(15)).unwrap();
    write(&v, "Formula.svg", "<svg/>\n");
    env.sync(&v);
    assert_eq!(stored_pointer(&env, &v, "HEAD:New.png").unwrap().size, 70);
    assert!(stored_pointer(&env, &v, "HEAD:New.PDF").is_some());
    assert!(stored_pointer(&env, &v, "HEAD:Formula.svg").is_none());
    assert!(stored_pointer(&env, &v, "HEAD:Photo.png").is_none());
    assert_eq!(crate::fsutil::read(v.join("New.png")).unwrap(), media(14), "the work tree keeps the real file");

    // a vault set up by an older Shale (sounds and videos only in its block) gets the pictures with its next sync (SYNC-098)
    let w = env.folder("old");
    env.git(&w, &["init", "--quiet"]);
    lfs::prepare_new(crate::git::TreeGuard::shared_test(), &env.git, &w, lfs::Routes::Site).unwrap();
    assert!(!read(&w, ".gitattributes").contains("*.png"));
    crate::fsutil::write_atomic(&w.join("Later.jpg"), &media(16)).unwrap();
    env.sync(&w);
    assert!(read(&w, ".gitattributes").contains("*.jpg filter=lfs"), "the block was brought up to date");
    assert_eq!(stored_pointer(&env, &w, "HEAD:Later.jpg").unwrap().size, 70);
}

// spec: SYNC-100, SYNC-097, SYNC-012
#[test]
fn sync_100_the_convert_moves_plain_pictures_and_pdfs_into_lfs_in_one_commit_and_rewrites_nothing() {
    let Some(env) = Env::lfs("lfs-convert") else { return };
    let remote = env.bare();
    let v = env.folder("v");
    env.git(&v, &["init", "--quiet"]);
    fs::create_dir_all(v.join("Sub dir")).unwrap();
    crate::fsutil::write_atomic(&v.join("Photo.png"), &media(11)).unwrap();
    crate::fsutil::write_atomic(&v.join("Plan.pdf"), &media(12)).unwrap();
    crate::fsutil::write_atomic(&v.join("Sub dir/Old Pic.JPG"), &media(13)).unwrap();
    crate::fsutil::write_atomic(&v.join("Song.mp3"), &media(14)).unwrap();
    write(&v, "Formula.svg", "<svg/>\n");
    write(&v, "Note.md", "a note\n");
    for old in ["Photo.png", "Plan.pdf", "Sub dir/Old Pic.JPG"] {
        fs::File::options().write(true).open(v.join(old)).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)).unwrap();
    }
    env.git(&v, &["remote", "add", "origin", remote.to_str().unwrap()]);
    env.sync(&v);
    let (opts, tree) = (env.opts("t"), TreeLock::default());
    lfs::setup(&env.git, &v, &opts, &tree).unwrap();
    let old_head = env.git(&v, &["rev-parse", "HEAD"]).trim().to_string();
    let count = |env: &Env| env.git(&v, &["rev-list", "--count", "HEAD"]).trim().parse::<usize>().unwrap();
    let commits = count(&env);

    // counted: the pictures and PDFs that are plain, not the sound that is stored already, not the SVG
    let found = lfs::plain_documents(&env.git, &v).unwrap();
    let mut names = found.files.clone();
    names.sort();
    assert_eq!(names, ["Photo.png", "Plan.pdf", "Sub dir/Old Pic.JPG"]);
    assert_eq!(found.bytes, 3 * media(11).len() as u64);
    assert_eq!(count(&env), commits, "counting commits nothing");

    // moved: one commit, the work tree keeps the real files
    assert_eq!(lfs::convert_documents(&env.git, &v, &opts, &tree).unwrap(), 3);
    assert_eq!(count(&env), commits + 1, "one commit");
    assert!(env.git(&v, &["log", "-1", "--format=%s"]).contains("Move pictures and PDFs to Git LFS"));
    for file in ["Photo.png", "Plan.pdf", "Sub dir/Old Pic.JPG", "Song.mp3"] {
        assert!(stored_pointer(&env, &v, &format!("HEAD:{file}")).is_some(), "{file} is a pointer now");
    }
    assert!(stored_pointer(&env, &v, "HEAD:Formula.svg").is_none() && stored_pointer(&env, &v, "HEAD:Note.md").is_none());
    assert_eq!(crate::fsutil::read(v.join("Photo.png")).unwrap(), media(11), "the work tree keeps the real file");
    // nothing was rewritten: the old commit is still there and holds the plain file
    assert_eq!(env.git(&v, &["merge-base", "--is-ancestor", &old_head, "HEAD"]), "");
    assert!(stored_pointer(&env, &v, &format!("{old_head}:Photo.png")).is_none(), "the old version stays a plain file in the history");

    // nothing left: the count is empty and a second move commits nothing
    assert_eq!(lfs::plain_documents(&env.git, &v).unwrap(), lfs::Plain::default());
    assert_eq!(lfs::convert_documents(&env.git, &v, &opts, &tree).unwrap(), 0);
    assert_eq!(count(&env), commits + 1);
    // and a sync uploads them
    env.sync(&v);
    assert!(stored_pointer(&env, &v, "origin/main:Photo.png").is_some());
}

// spec: SYNC-016
#[test]
fn a_missing_git_lfs_is_reported_and_nothing_changes() {
    let env = Env::new("lfs-missing");
    assert_eq!(env.git.lfs_version(), None);
    let v = env.folder("v");
    env.git(&v, &["init", "--quiet"]);
    assert_eq!(lfs::status(&env.git, &v), lfs::Status::default());
    write(&v, "Song.mp3", "raw");
    let e = lfs::setup(&env.git, &v, &env.opts("x"), &TreeLock::default()).unwrap_err();
    assert!(e.contains("not installed") && e.contains("git-lfs.com"), "{e}");
    assert!(!v.join(".gitattributes").exists(), "nothing was written");
    // a new repository made by connect stays as it was without git-lfs
    let remote = env.bare();
    let w = env.vault("w", &remote);
    assert!(!w.join(".gitattributes").exists());
    assert!(!lfs::configured(&env.git, &w));
}

// spec: SYNC-019
#[test]
fn without_git_lfs_a_repository_that_uses_it_commits_nothing() {
    let env = Env::new("lfs-guard");
    let v = env.folder("v");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "a note\n");
    env.sync(&v);
    let head = env.git(&v, &["rev-parse", "HEAD"]);
    // another machine set LFS up: its lines are here, this computer has no git-lfs
    write(&v, ".gitattributes", "# mine\n*.mp3 filter=lfs diff=lfs merge=lfs -text\n");
    write(&v, "Song.mp3", "raw media");
    let e = env.try_sync(&v).unwrap_err();
    assert!(e.contains("Git LFS is not installed") && e.contains("Nothing was committed"), "{e}");
    assert_eq!(env.git(&v, &["rev-parse", "HEAD"]), head, "no commit");
    assert_eq!(env.git(&v, &["diff", "--cached", "--name-only"]), "", "nothing staged");
    assert!(env.git(&v, &["ls-files"]).lines().all(|f| f != "Song.mp3"));
    // without LFS lines everything is as it always was
    fs::remove_file(v.join(".gitattributes")).unwrap();
    let r = env.sync(&v);
    assert_eq!(r.committed, 1, "Song.mp3 is an ordinary file in a repository that does not use LFS");
}

// spec: SYNC-017, SYNC-018, SYNC-005
#[test]
fn storing_media_with_lfs_converts_what_is_tracked_in_one_commit_and_rewrites_nothing() {
    let Some(env) = Env::lfs("lfs-setup") else { return };
    let v = env.folder("v");
    env.git(&v, &["init", "--quiet"]);
    let song = media(3);
    write(&v, "Note.md", "a note\n");
    write(&v, ".gitattributes", "# mine\n*.md text eol=lf\n");
    fs::create_dir_all(v.join("z_media")).unwrap();
    crate::fsutil::write_atomic(&v.join("z_media/Song.mp3"), &song).unwrap();
    crate::fsutil::write_atomic(&v.join("Clip.MOV"), &media(4)).unwrap();
    env.sync(&v);
    let before = env.git(&v, &["rev-parse", "HEAD"]);
    assert!(stored_pointer(&env, &v, "HEAD:z_media/Song.mp3").is_none(), "tracked as a plain file so far");

    let opts = Options { commit_prefix: "[n] ".into(), commit_suffix: " #a".into(), ..env.opts("t") };
    let tree = TreeLock::default();
    // SYNC-005: not while a merge runs
    write(&v, ".git/MERGE_HEAD", &format!("{before}\n"));
    let e = lfs::setup(&env.git, &v, &opts, &tree).unwrap_err();
    assert!(e.contains("merge"), "{e}");
    assert!(!lfs::configured(&env.git, &v), "nothing set up");
    fs::remove_file(v.join(".git/MERGE_HEAD")).unwrap();

    assert_eq!(lfs::setup(&env.git, &v, &opts, &tree).unwrap(), 3, ".gitattributes and the two media files");
    assert!(tree.try_hold().is_some(), "the tree lock is released");
    assert_eq!(env.git(&v, &["log", "-1", "--format=%s"]), "[n] Store media files with Git LFS #a");
    assert_eq!(env.git(&v, &["rev-list", "--count", "HEAD"]), "2", "history is not rewritten");
    assert_eq!(env.git(&v, &["rev-parse", "HEAD^"]), before);
    assert_eq!(stored_pointer(&env, &v, "HEAD:z_media/Song.mp3").unwrap().size, 70);
    assert!(stored_pointer(&env, &v, "HEAD:Clip.MOV").is_some());
    assert_eq!(crate::fsutil::read(v.join("z_media/Song.mp3")).unwrap(), song, "the work tree keeps the real file");
    let attrs = read(&v, ".gitattributes");
    assert!(attrs.starts_with("# mine\n*.md text eol=lf\n") && attrs.contains("# shale-media-begin\n"), "{attrs}");
    assert!(env.git(&v, &["config", "--local", "--get", "filter.lfs.smudge"]).contains("--skip"), "pointers stay pointers on checkout");
    assert!(lfs::status(&env.git, &v).stores_media);
    assert!(env.git.run(&v, args!["config", "--global", "--list"]).unwrap().text().is_empty(), "the global config is never touched");

    // again: nothing to do, no commit
    assert_eq!(lfs::setup(&env.git, &v, &opts, &tree).unwrap(), 0);
    assert_eq!(env.git(&v, &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(read(&v, ".gitattributes"), attrs);
}

// spec: SYNC-017
#[test]
fn connect_sets_a_new_repository_up_for_lfs_and_leaves_an_existing_one_alone() {
    let Some(env) = Env::lfs("lfs-connect") else { return };
    let remote = env.bare();
    let v = env.vault("new", &remote);
    assert!(lfs::status(&env.git, &v).stores_media);
    assert!(read(&v, ".gitattributes").contains("*.mp3 filter=lfs"));
    assert!(!env.git.run(&v, args!["rev-parse", "--verify", "--quiet", "HEAD"]).unwrap().ok, "nothing is committed by connect");
    let old = env.folder("old");
    env.git(&old, &["init", "--quiet"]);
    connect(crate::git::TreeGuard::shared_test(), &env.git, &old, remote.to_str().unwrap()).unwrap();
    assert!(!old.join(".gitattributes").exists() && !lfs::configured(&env.git, &old));
}

// spec: SYNC-021, SYNC-017
#[test]
fn the_sync_uploads_the_lfs_files_and_another_computer_downloads_them_on_demand() {
    let Some(env) = Env::lfs("lfs-push") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let song = media(5);
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &song).unwrap();
    write(&a, "Note.md", "a note\n");
    let r = env.sync(&a);
    assert!(r.pushed);
    let p = stored_pointer(&env, &a, "HEAD:Song.mp3").expect("committed as a pointer");
    assert!(remote_object(&remote, &p.oid).is_file(), "the file reached the remote's LFS store");
    assert!(stored_pointer(&env, &remote, "main:Song.mp3").is_some(), "the history holds only the pointer");

    // another computer: pointer files (no smudge), the real file when asked for
    let b = env.vault("b", &remote);
    env.sync(&b);
    assert_eq!(lfs::parse_pointer(&crate::fsutil::read(b.join("Song.mp3")).unwrap()), Some(p));
    assert_eq!(read(&b, "Note.md"), "a note\n");
    env.git(&b, &["lfs", "pull", "--include=Song.mp3", "--exclude="]);
    assert_eq!(crate::fsutil::read(b.join("Song.mp3")).unwrap(), song);
    // the pulled file is no change for the next sync
    assert_eq!(env.sync(&b).committed, 0);
}

// spec: SYNC-019
#[test]
fn a_merge_that_brings_in_lfs_lines_sets_this_repository_up() {
    let Some(env) = Env::lfs("lfs-merge") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &media(6)).unwrap();
    env.sync(&a);
    // an older repository without LFS, with notes of its own
    let b = env.folder("b");
    env.git(&b, &["init", "--quiet"]);
    connect(crate::git::TreeGuard::shared_test(), &env.git, &b, remote.to_str().unwrap()).unwrap();
    write(&b, "Mine.md", "mine\n");
    assert!(!lfs::configured(&env.git, &b));
    let r = env.sync(&b);
    assert!(r.pushed);
    assert!(lfs::configured(&env.git, &b), "set up after the merge");
    assert!(env.git(&b, &["config", "--local", "--get", "filter.lfs.smudge"]).contains("--skip"));
    assert!(lfs::parse_pointer(&crate::fsutil::read(b.join("Song.mp3")).unwrap()).is_some());
    assert_eq!(read(&b, "Mine.md"), "mine\n");
    // media added here from now on goes to LFS
    crate::fsutil::write_atomic(&b.join("Two.ogg"), &media(7)).unwrap();
    env.sync(&b);
    assert!(stored_pointer(&env, &b, "HEAD:Two.ogg").is_some());
}

// spec: SYNC-022, SYNC-008
#[test]
fn the_conflict_copy_of_an_lfs_file_is_stored_in_lfs_too() {
    let Some(env) = Env::lfs("lfs-copy") else { return };
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &media(1)).unwrap();
    env.sync(&a);
    env.sync(&b);
    // both change the file
    let (theirs, ours) = (media(2), media(3));
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &theirs).unwrap();
    env.sync(&a);
    crate::fsutil::write_atomic(&b.join("Song.mp3"), &ours).unwrap();
    let r = env.sync(&b);
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    let copy = r.conflicts[0].1.clone();
    assert_eq!(copy, PathBuf::from("Song (conflict 2026-11-14 1200).mp3"));
    // the remote's version stays at the path (a pointer here, its file was never downloaded);
    // the local version, whose file is here, is a real file again under the copy's name
    assert!(lfs::parse_pointer(&crate::fsutil::read(b.join("Song.mp3")).unwrap()).is_some());
    assert_eq!(crate::fsutil::read(b.join(&copy)).unwrap(), ours);
    // both are in LFS: pointers in the history, files in the remote's store
    let copy_name = copy.to_string_lossy().into_owned();
    let p = stored_pointer(&env, &b, &format!("HEAD:{copy_name}")).expect("the copy is a pointer in the history");
    assert!(stored_pointer(&env, &b, "HEAD:Song.mp3").is_some());
    assert!(r.pushed && remote_object(&remote, &p.oid).is_file());
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "", "nothing is left over");
    // the other computer gets the copy and can download it
    env.sync(&a);
    assert!(lfs::parse_pointer(&crate::fsutil::read(a.join(&copy)).unwrap()).is_some());
    env.git(&a, &["lfs", "pull", &format!("--include={copy_name}"), "--exclude="]);
    assert_eq!(crate::fsutil::read(a.join(&copy)).unwrap(), ours);
}

// spec: SYNC-020
#[test]
fn a_download_without_git_lfs_or_outside_the_vault_says_why_and_changes_nothing() {
    let env = Env::new("lfs-dl-missing");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc\nsize 5\n";
    write(&v, "Song.mp3", pointer);
    let e = lfs::download(&env.git, &v, Path::new("Song.mp3"), &TreeLock::default()).unwrap_err();
    assert!(e.contains("not installed") && e.contains("git-lfs.com"), "{e}");
    assert_eq!(read(&v, "Song.mp3"), pointer);
    let e = lfs::download(&env.git, &v, Path::new("../x.mp3"), &TreeLock::default()).unwrap_err();
    assert!(e.contains("not a file in the vault"), "{e}");
    let plain = env.folder("plain");
    assert!(lfs::download(&env.git, &plain, Path::new("Song.mp3"), &TreeLock::default()).unwrap_err().contains("not a git repository"));
    assert!(lfs::pull_all(&env.git, &v, &TreeLock::default()).unwrap_err().contains("not installed"));
}

// spec: SYNC-250
#[test]
fn sync_250_a_damaged_object_is_brought_again_from_a_folder_remote_and_kept_when_that_lacks_it() {
    let Some(env) = Env::lfs("lfs-damaged-folder") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let (song, damaged) = (media(13), media(14));
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &song).unwrap();
    assert!(env.sync(&a).pushed);
    let b = env.vault("b", &remote);
    env.sync(&b);
    let p = lfs::parse_pointer(&crate::fsutil::read(b.join("Song.mp3")).unwrap()).unwrap();
    let store = b.join(".git").join("lfs");
    let object = store.join("objects").join(&p.oid[..2]).join(&p.oid[2..4]).join(&p.oid);
    let kept = store.join("bad").join(&p.oid);
    fs::create_dir_all(object.parent().unwrap()).unwrap();
    crate::fsutil::write_atomic(&object, &damaged).unwrap();
    // the remote cannot deliver
    let away = env.root.join("away");
    fs::rename(remote_object(&remote, &p.oid), &away).unwrap();
    let e = lfs::download(&env.git, &b, Path::new("Song.mp3"), &TreeLock::default()).unwrap_err();
    assert!(e.contains("Song.mp3"), "{e}");
    assert_eq!(crate::fsutil::read(&kept).unwrap(), damaged, "the damaged object is kept");
    assert_eq!(lfs::parse_pointer(&crate::fsutil::read(b.join("Song.mp3")).unwrap()), Some(p.clone()));
    // it can, and the object is damaged again
    fs::rename(&away, remote_object(&remote, &p.oid)).unwrap();
    crate::fsutil::write_atomic(&object, &damaged).unwrap();
    lfs::download(&env.git, &b, Path::new("Song.mp3"), &TreeLock::default()).unwrap();
    assert_eq!(crate::fsutil::read(b.join("Song.mp3")).unwrap(), song);
    assert_eq!(crate::fsutil::read(&object).unwrap(), song);
}

/// A song committed and not pushed, whose object is damaged here, and a file of `there`'s bytes as the remote's copy of it.
/// Returns the song, the pointer's oid and the remote's copy.
fn damaged_before_the_push(env: &Env, a: &Path, remote: &Path, there: &[u8]) -> (Vec<u8>, String, PathBuf) {
    let song = media(15);
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &song).unwrap();
    env.git(a, &["add", "-A"]);
    env.git(a, &["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "song"]);
    let p = stored_pointer(env, a, "HEAD:Song.mp3").expect("committed as a pointer");
    let object = a.join(".git").join("lfs").join("objects").join(&p.oid[..2]).join(&p.oid[2..4]).join(&p.oid);
    crate::fsutil::write_atomic(&object, &media(16)).unwrap();
    let copy = remote_object(remote, &p.oid);
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(&copy, there).unwrap();
    (song, p.oid, copy)
}

// spec: SYNC-250
#[test]
fn sync_250_a_damaged_copy_in_a_folder_remote_is_replaced_when_the_object_here_was_damaged() {
    let Some(env) = Env::lfs("lfs-remote-damaged") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "a note\n");
    assert!(env.sync(&a).pushed);
    let (song, _, copy) = damaged_before_the_push(&env, &a, &remote, &media(17));
    assert_eq!(media(17).len(), media(15).len(), "a damaged copy of the right size");
    assert!(env.sync(&a).pushed);
    assert_eq!(crate::fsutil::read(&copy).unwrap(), song);
}

// spec: SYNC-250
#[test]
fn sync_250_a_whole_copy_in_a_folder_remote_is_left_alone() {
    let Some(env) = Env::lfs("lfs-remote-whole") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "a note\n");
    assert!(env.sync(&a).pushed);
    let (song, _, copy) = damaged_before_the_push(&env, &a, &remote, &media(15));
    let long_ago = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    std::fs::File::options().write(true).open(&copy).unwrap().set_modified(long_ago).unwrap();
    assert!(env.sync(&a).pushed);
    assert_eq!(std::fs::metadata(&copy).unwrap().modified().unwrap(), long_ago, "not written again");
    assert_eq!(crate::fsutil::read(&copy).unwrap(), song);
}

// spec: SYNC-250
#[cfg(unix)]
#[test]
fn sync_250_a_damaged_copy_in_a_folder_remote_that_cannot_be_replaced_stops_the_push_every_time() {
    use std::os::unix::fs::PermissionsExt;
    let Some(env) = Env::lfs("lfs-remote-locked") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "a note\n");
    assert!(env.sync(&a).pushed);
    let before = env.git(&remote, &["rev-parse", "main"]);
    let (song, _, copy) = damaged_before_the_push(&env, &a, &remote, &media(17));
    let folder = copy.parent().unwrap();
    let set = |mode| std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
    set(0o555);
    if std::fs::File::create(folder.join("probe")).is_ok() {
        set(0o755);
        eprintln!("skipping: a read-only folder still takes files here (running as root)");
        return;
    }
    // twice: what the first try left behind must not make the second one pass
    let errors = [env.try_sync(&a), env.try_sync(&a)].map(|r| r.err());
    set(0o755);
    for e in errors {
        let e = e.expect("the sync fails");
        assert!(e.contains("Song.mp3") && e.contains("remote folder is damaged") && e.contains("nothing was pushed"), "{e}");
    }
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), before, "the branch has not moved");
    assert!(env.sync(&a).pushed);
    assert_eq!(crate::fsutil::read(&copy).unwrap(), song);
}

// spec: SYNC-250
#[test]
fn sync_250_a_damaged_object_is_made_again_from_the_file_and_stops_the_push_when_the_file_differs_too() {
    let Some(env) = Env::lfs("lfs-damaged-push") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "a note\n");
    assert!(env.sync(&a).pushed);
    let before = env.git(&remote, &["rev-parse", "main"]);
    // committed, not yet pushed
    let (song, damaged) = (media(15), media(16));
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &song).unwrap();
    env.git(&a, &["add", "-A"]);
    env.git(&a, &["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "song"]);
    let p = stored_pointer(&env, &a, "HEAD:Song.mp3").expect("committed as a pointer");
    let object = a.join(".git").join("lfs").join("objects").join(&p.oid[..2]).join(&p.oid[2..4]).join(&p.oid);
    crate::fsutil::write_atomic(&object, &damaged).unwrap();
    // the file of the vault is another one too: nothing to make the object from
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &media(17)).unwrap();
    let e = env.try_sync(&a).unwrap_err();
    assert!(e.contains("Song.mp3") && e.contains("nothing was pushed") && e.contains("damaged"), "{e}");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), before, "the branch has not moved");
    assert!(!remote_object(&remote, &p.oid).exists(), "nothing of the file reached the remote");
    // the right file is in the vault again: the damaged object is made from it, and the file is not touched
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &song).unwrap();
    assert!(env.sync(&a).pushed);
    assert_eq!(crate::fsutil::read(&object).unwrap(), song);
    assert_eq!(crate::fsutil::read(a.join("Song.mp3")).unwrap(), song);
    assert_eq!(crate::fsutil::read(remote_object(&remote, &p.oid)).unwrap(), song);
}

// spec: SYNC-020
#[test]
fn a_pointer_is_downloaded_on_demand_from_the_remote_and_only_that_file() {
    let Some(env) = Env::lfs("lfs-download") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let (one, two) = (media(11), media(12));
    crate::fsutil::write_atomic(&a.join("One.mp3"), &one).unwrap();
    crate::fsutil::write_atomic(&a.join("Two.mp3"), &two).unwrap();
    assert!(env.sync(&a).pushed);
    // another computer: pointers only
    let b = env.vault("b", &remote);
    env.sync(&b);
    assert!(lfs::parse_pointer(&crate::fsutil::read(b.join("One.mp3")).unwrap()).is_some());
    let tree = TreeLock::default();
    lfs::download(&env.git, &b, Path::new("One.mp3"), &tree).unwrap();
    assert_eq!(crate::fsutil::read(b.join("One.mp3")).unwrap(), one);
    assert!(lfs::parse_pointer(&crate::fsutil::read(b.join("Two.mp3")).unwrap()).is_some(), "only the file asked for");
    assert!(tree.try_hold().is_some(), "the tree lock is free again");
    assert_eq!(env.sync(&b).committed, 0, "the downloaded file is no change");
    // the whole repository, as the setting `always` does after a sync
    lfs::pull_all(&env.git, &b, &tree).unwrap();
    assert_eq!(crate::fsutil::read(b.join("Two.mp3")).unwrap(), two);
    // a file whose upload never happened is an error in words, not a silent pointer
    let ghost = "version https://git-lfs.github.com/spec/v1\noid sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd\nsize 5\n";
    write(&b, "Ghost.mp3", ghost);
    let e = lfs::download(&env.git, &b, Path::new("Ghost.mp3"), &tree).unwrap_err();
    assert!(!e.is_empty(), "{e}");
}

// spec: DEV-026, DEV-029
#[test]
fn dev_029_dataflow_of_a_first_sync_a_pull_and_an_incremental_sync_with_lfs() {
    let Some(env) = Env::lfs("dataflow-sync") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let b = env.vault("b", &remote);
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &media(21)).unwrap();
    write(&a, "Note.md", "from a\n");
    let flow = crate::dataflow::record(|| {
        // a's first sync commits and pushes, b's first sync fast-forwards from the remote
        assert!(env.sync(&a).pushed);
        env.sync(&b);
        // b edits and pushes, a pulls it, and a sync with nothing new changes nothing
        write(&b, "Note.md", "from b\n");
        env.sync(&b);
        env.sync(&a);
        assert_eq!(env.sync(&a).committed, 0);
        // both change the note before either syncs: b pushes, a merges, and the clash is kept as a conflict copy
        write(&a, "Note.md", "a again\n");
        write(&b, "Note.md", "b again\n");
        env.sync(&b);
        assert_eq!(env.sync(&a).conflicts.len(), 1);
        // b edits other notes while a merges the changes of b and pushes it (a merge without a clash)
        write(&b, "Other.md", "only b\n");
        write(&a, "Mine.md", "only a\n");
        env.sync(&b);
        env.sync(&a);
    });
    crate::dataflow::verify(&Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/git-sync.md"), "git_sync", &crate::dataflow::render_mermaid(&flow));
}

// spec: DEV-026, DEV-029
#[test]
fn dev_029_dataflow_of_an_lfs_download_on_demand() {
    let Some(env) = Env::lfs("dataflow-lfs-dl") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    crate::fsutil::write_atomic(&a.join("One.mp3"), &media(22)).unwrap();
    assert!(env.sync(&a).pushed);
    let b = env.vault("b", &remote);
    env.sync(&b);
    let tree = TreeLock::default();
    let flow = crate::dataflow::record(|| lfs::download(&env.git, &b, Path::new("One.mp3"), &tree).unwrap());
    crate::dataflow::verify(&Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/git-lfs-download.md"), "git_lfs_download", &crate::dataflow::render_mermaid(&flow));
}

// spec: DEV-026, DEV-029
#[test]
fn dev_029_dataflow_of_setting_lfs_up_and_pulling_everything() {
    let Some(env) = Env::lfs("dataflow-lfs-setup") else { return };
    let remote = env.bare();
    // a repository without a remote yet, as the vault of someone who has used git for a while; the song is committed as a plain file
    let a = env.folder("a");
    env.git(&a, &["init", "--quiet"]);
    crate::fsutil::write_atomic(&a.join("Song.mp3"), &media(31)).unwrap();
    write(&a, "Note.md", "a note\n");
    // an old file, as in a vault that has been used for a while (git re-reads a file whose time is not older than its index)
    fs::File::options().write(true).open(a.join("Song.mp3")).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)).unwrap();
    env.sync(&a);
    let tree = TreeLock::default();
    let opts = env.opts("test");
    let setup_flow = crate::dataflow::record(|| assert_eq!(lfs::setup(&env.git, &a, &opts, &tree).unwrap(), 2));
    crate::dataflow::verify(&Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/git-lfs-setup.md"), "git_lfs_setup", &crate::dataflow::render_mermaid(&setup_flow));
    env.git(&a, &["remote", "add", "origin", remote.to_str().unwrap()]);
    assert!(env.sync(&a).pushed);
    // another computer holds pointers only; the setting `always` pulls every file after a sync
    let b = env.vault("b", &remote);
    env.sync(&b);
    let pull_flow = crate::dataflow::record(|| lfs::pull_all(&env.git, &b, &tree).unwrap());
    crate::dataflow::verify(&Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/git-lfs-pull-all.md"), "git_lfs_pull_all", &crate::dataflow::render_mermaid(&pull_flow));
}

// spec: SYNC-076, SYNC-004, SEC-029
#[test]
fn sync_076_connect_trusts_the_repository_it_makes_and_refuses_the_one_it_finds_untrusted() {
    let env = Env::new("known-connect");
    let (made, found) = (env.folder("made"), env.folder("found"));
    connect(crate::git::TreeGuard::shared_test(), &env.git, &made, "git@example.com:me/notes.git").unwrap();
    assert!(known::is_known(&made) && known::is_trusted(&made), "Shale made this .git (SYNC-004)");
    init(&env, &found);
    let e = connect(crate::git::TreeGuard::shared_test(), &env.git, &found, "git@example.com:me/notes.git").unwrap_err();
    assert!(e.contains("not trusted"), "{e}");
    assert!(crate::git::remote_url(&env.git, &found).is_none());
    known::trust(&found).unwrap();
    connect(crate::git::TreeGuard::shared_test(), &env.git, &found, "git@example.com:me/notes.git").unwrap();
    assert_eq!(crate::git::remote_url(&env.git, &found).as_deref(), Some("git@example.com:me/notes.git"));
}

fn init(env: &Env, dir: &Path) {
    assert!(std::process::Command::new("git").arg("-C").arg(dir).args(["init", "--quiet"]).envs(env.git.env.iter().cloned()).status().unwrap().success());
}

// spec: SEC-083
#[test]
fn sec_083_every_git_call_resets_the_credential_helpers_and_pins_the_ssh_command_and_the_protocols() {
    let mut env = Env::new("sec-079-args");
    let global = env.root.join("global-config");
    std::fs::write(&global, "[credential]\n\thelper = store\n[credential \"https://example.com\"]\n\thelper = cache\n[core]\n\tsshCommand = ssh -F /x/config\n").unwrap();
    env.git.env.push(("GIT_CONFIG_GLOBAL".into(), global.into_os_string()));
    let v = env.folder("vault");
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, "git@example.com:me/notes.git").unwrap();
    let config = v.join(".git").join("config");
    let kept = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("{kept}[credential]\n\thelper = !repo-helper\n")).unwrap();
    known::trust(&v).unwrap();
    let list = |dir: &Path| -> Vec<String> { env.git.command(dir, args!["status"]).get_args().map(|a| a.to_string_lossy().into_owned()).collect() };
    let all = list(&v);
    let at = |want: &str| all.iter().position(|a| a == want);
    let reset = at("credential.helper=").expect("the list of helpers is cleared");
    assert!(at("credential.helper=store").is_some_and(|i| i > reset), "the person's helper is set again after the reset: {all:?}");
    assert!(at("credential.https://example.com.helper=cache").is_some_and(|i| i > reset), "also one for a server");
    assert!(!all.iter().any(|a| a.contains("repo-helper")), "the repository's own helper is not");
    assert!(at("core.sshCommand=ssh -F /x/config").is_some(), "the person's ssh command is pinned: {all:?}");
    for want in [
        "core.pager=cat",
        "core.editor=false",
        "sequence.editor=false",
        "protocol.allow=never",
        "protocol.https.allow=always",
        "protocol.ssh.allow=always",
        "protocol.file.allow=always",
        "protocol.ext.allow=never",
        "protocol.fd.allow=never",
    ] {
        assert!(at(want).is_some_and(|i| i < at("-C").unwrap()), "{want} comes before the command in {all:?}");
    }
    // the key the wizard stores in the repository is the repository's ssh command
    std::fs::write(&config, format!("{kept}[core]\n\tsshCommand = ssh -i /k/key\n")).unwrap();
    known::trust(&v).unwrap();
    assert!(list(&v).iter().any(|a| a == "core.sshCommand=ssh -i /k/key"));
    // no command anywhere: plain ssh
    let plain = Env::new("sec-079-plain");
    let folder = plain.folder("f");
    if std::env::var_os("GIT_SSH").is_none() {
        let all: Vec<String> = plain.git.command(&folder, args!["status"]).get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(all.iter().any(|a| a == "core.sshCommand=ssh"), "{all:?}");
    }
}

// spec: SEC-085
#[test]
fn sec_085_a_run_refuses_a_driver_in_the_attributes_or_a_program_in_the_settings() {
    let env = Env::new("sec-081-run");
    let v = env.folder("vault");
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, "git@example.com:me/notes.git").unwrap();
    assert!(env.git.run(&v, args!["status"]).unwrap().ok);
    let attributes = v.join(".gitattributes");
    let kept = std::fs::read_to_string(&attributes).unwrap_or_default();
    std::fs::write(&attributes, format!("{kept}*.md filter=evil\n")).unwrap();
    let e = env.git.run(&v, args!["status"]).unwrap_err();
    assert!(e.contains("driver"), "{e}");
    std::fs::write(&attributes, &kept).unwrap();
    assert!(env.git.run(&v, args!["status"]).unwrap().ok);
    // a program a remote starts, even when the person trusted that very configuration
    let config = v.join(".git").join("config");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("{text}[remote \"origin\"]\n\tuploadpack = prog\n")).unwrap();
    known::trust(&v).unwrap();
    let e = env.git.run(&v, args!["status"]).unwrap_err();
    assert!(e.contains("program git would start"), "{e}");
}

/// The paths in every commit that any branch of the repository `dir` reaches.
fn ever_committed(env: &Env, dir: &Path) -> String {
    env.git(dir, &["log", "--all", "--name-only", "--format="])
}

/// The automatic colour of the person note at `path`, as the vault's cache would hold it.
fn colours_of(path: &str, index: u8) -> crate::people::colour::auto::Assigned {
    crate::people::colour::auto::Assigned { people: [(path.to_string(), index)].into() }
}

// spec: PPL-008, SYNC-006
#[test]
fn ppl_008_the_cache_of_the_person_colours_is_in_no_commit_and_never_on_the_remote_and_each_device_keeps_its_own() {
    use crate::people::colour::auto::{file_in, load, save_choice};
    let env = Env::new("person-colours");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    let (of_a, of_b) = (colours_of("Adressbuch/Anna Berg.md", 1), colours_of("Adressbuch/Anna Berg.md", 2));
    write(&a, "Note.md", "one\n");
    write(&a, ".shale/settings.json", "{}\n");
    save_choice(&a, &of_a);
    env.sync(&a);
    // the other device counted for itself; both change their choice and a note, and sync in turns
    save_choice(&b, &of_b);
    for n in 0..2 {
        for (v, name) in [(&a, "a"), (&b, "b")] {
            env.sync(v);
            write(v, "Note.md", &format!("{n} from {name}\n"));
            save_choice(v, &colours_of("Adressbuch/Bob Berg.md", n));
            let r = env.sync(v);
            assert!(r.pushed && r.conflicts.is_empty(), "{r:?}");
        }
    }
    for dir in [&a, &b, &remote] {
        let ever = ever_committed(&env, dir);
        assert!(ever.contains(".shale/settings.json") && !ever.contains("person-colours"), "{ever}");
    }
    save_choice(&a, &of_a);
    env.sync(&a);
    env.sync(&b);
    assert_eq!((load(&a), load(&b)), (of_a, colours_of("Adressbuch/Bob Berg.md", 1)), "each device has its own");
    // and there is no copy of the cache beside it
    for v in [&a, &b] {
        let name = file_in(v).file_name().unwrap().to_owned();
        let found: Vec<_> = fs::read_dir(v.join(".shale")).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().contains("person-colours")).collect();
        assert_eq!(found, [name]);
    }
}

// spec: PPL-008, SYNC-006
#[test]
fn ppl_008_a_copy_that_the_sweep_made_of_an_interrupted_save_of_the_person_colours_is_in_no_commit() {
    let env = Env::new("person-colours-copy");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    let copy = ".shale/person-colours (conflict 2026-12-16 1200).json";
    write(&v, "Note.md", "one\n");
    write(&v, ".shale/settings.json", "{}\n");
    write(&v, copy, "{\"people\":{\"Adressbuch/Anna Berg.md\":1}}\n");
    let r = env.sync(&v);
    assert!(r.pushed && v.join(copy).is_file(), "{r:?}");
    for dir in [&v, &remote] {
        let ever = ever_committed(&env, dir);
        assert!(ever.contains(".shale/settings.json") && !ever.contains("person-colours"), "{ever}");
    }
}

// spec: PPL-008, SYNC-006
#[test]
fn ppl_008_a_cache_that_git_tracks_already_stays_as_it_was_committed_and_the_sync_goes_on() {
    use crate::people::colour::auto::{load, save_choice};
    let env = Env::new("person-colours-tracked");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    env.sync(&v);
    save_choice(&v, &colours_of("Adressbuch/Anna Berg.md", 1));
    // as a program without the rule did
    env.git(&v, &["add", "-A"]);
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "x"]);
    env.sync(&v);
    let committed = || env.git(&remote, &["show", "main:.shale/person-colours.json"]);
    let before = committed();
    assert!(before.contains("Anna Berg"));
    // a new choice, with a new name in it: it is kept on the device and not sent
    let now = colours_of("Adressbuch/Bob Berg.md", 2);
    save_choice(&v, &now);
    write(&v, "Note.md", "two\n");
    let r = env.sync(&v);
    assert!(r.committed == 1 && r.pushed, "the note only: {r:?}");
    assert_eq!(committed(), before, "the old text stays until the person takes the file out of git");
    assert_eq!(load(&v), now);
    // what the person can do: git forgets the file, the device keeps it
    env.git(&v, &["rm", "--cached", "--quiet", ".shale/person-colours.json"]);
    env.sync(&v);
    assert!(!env.git(&remote, &["ls-tree", "-r", "--name-only", "main"]).contains("person-colours"));
    assert_eq!(load(&v), now);
}

// spec: CLI-024
#[test]
fn cli_024_the_status_counts_what_a_sync_would_commit_push_and_fetch() {
    let env = Env::new("status");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "A.md", "a\n");
    env.sync(&v);
    let s = crate::git::status::status(&env.git, &v).unwrap();
    assert_eq!((s.branch.as_deref(), s.changed, s.ahead, s.behind), (Some("main"), 0, Some(0), Some(0)), "{s:?}");
    assert!(s.remote.is_some());
    write(&v, "B.md", "b\n");
    write(&v, "A.md", "changed\n");
    assert_eq!(crate::git::status::status(&env.git, &v).unwrap().changed, 2);
    // a commit that is not pushed yet
    env.git(&v, &["add", "-A"]);
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "x"]);
    let s = crate::git::status::status(&env.git, &v).unwrap();
    assert_eq!((s.changed, s.ahead, s.behind), (0, Some(1), Some(0)));
}

// spec: CLI-024, SYNC-006
#[test]
fn cli_024_the_count_leaves_out_what_a_sync_leaves_out_and_keeps_the_settings_that_it_commits() {
    let env = Env::new("status-left-out");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "A.md", "a\n");
    env.sync(&v);
    write(&v, ".shale/settings.json", "{}\n");
    write(&v, ".shale/undo/0123456789abcdef.json", "{}\n");
    write(&v, ".shale/personal-data.json", "{}\n");
    write(&v, ".shale/personal-scan.json", "{}\n");
    write(&v, ".shale/media-hashes.json", "{}\n");
    // a hidden name of the temporary files, which no sync commits
    let hidden = format!("sub/{}1-2-3", shale_fsio::TMP_PREFIX);
    write(&v, &hidden, "half written");
    let changed = || crate::git::status::status(&env.git, &v).unwrap().changed;
    // only the settings are counted
    assert_eq!(changed(), 1);
    assert_eq!(env.sync(&v).committed, 1);
    assert_eq!(changed(), 0);
    let tracked = env.git(&v, &["ls-files"]);
    assert!(tracked.lines().any(|f| f == ".shale/settings.json") && tracked.lines().any(|f| f == "A.md"), "{tracked}");
    for left_out in [".shale/undo/0123456789abcdef.json", ".shale/personal-data.json", ".shale/personal-scan.json", ".shale/media-hashes.json", hidden.as_str()] {
        assert!(v.join(left_out).is_file(), "{left_out}");
        assert!(!tracked.lines().any(|f| f == left_out), "{left_out}");
    }
    // a settings file that is committed counts when it changes
    write(&v, ".shale/settings.json", "{\"a\": 1}\n");
    assert_eq!(changed(), 1);
}

// spec: CLI-024
#[test]
fn cli_024_a_new_folder_counts_every_note_and_the_number_is_what_the_sync_commits() {
    let env = Env::new("status-new-folder");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "A.md", "a\n");
    env.sync(&v);
    for n in 1..=5 {
        write(&v, &format!("Folder/N{n}.md"), "note\n");
    }
    // `status.showUntrackedFiles=no` of the person does not hide them
    env.git(&v, &["config", "status.showUntrackedFiles", "no"]);
    let counted = crate::git::status::status(&env.git, &v).unwrap().changed;
    assert_eq!(counted, 5);
    assert_eq!(env.sync(&v).committed, counted);
}

// spec: SYNC-120
#[test]
fn a_merge_is_checked_for_deletions_of_files_the_person_never_had_here() {
    let env = Env::new("foreign-deletions");
    let v = env.folder("vault");
    let commit = |why: &str| {
        env.git(&v, &["add", "-A"]);
        env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", why]);
        env.git(&v, &["rev-parse", "HEAD"])
    };
    env.git(&v, &["init", "--quiet"]);
    write(&v, "A.md", "a\n");
    write(&v, "Gone.md", "was here, deleted by the person\n");
    commit("ours 1");
    fs::remove_file(v.join("Gone.md")).unwrap();
    let ours = commit("ours 2");
    // the remote's own line: it still has Gone.md and has a note this history never saw
    env.git(&v, &["checkout", "-q", "--orphan", "other"]);
    env.git(&v, &["rm", "-rfq", "."]);
    write(&v, "A.md", "a\n");
    write(&v, "Gone.md", "was here, deleted by the person\n");
    write(&v, "Theirs.md", "written by another device\n");
    let theirs = commit("theirs");
    // a result that has neither (what `reset --mixed` + `add -A` made of it)
    env.git(&v, &["checkout", "-q", "--orphan", "result"]);
    env.git(&v, &["rm", "-rfq", "."]);
    write(&v, "A.md", "a\n");
    let new = commit("result");
    // the line to undo: the `.filter(|p| !known.contains(p))` of `foreign_deletions` (every deletion then counts as the person's)
    let foreign = crate::gitsync::foreign::foreign_deletions(&env.git, &v, &ours, &theirs, &new).unwrap();
    assert_eq!(foreign, vec![PathBuf::from("Theirs.md")], "Gone.md was deleted by the person, Theirs.md was never here");
    assert!(crate::gitsync::foreign::foreign_deletions(&env.git, &v, &ours, &theirs, &theirs).unwrap().is_empty());
}

// spec: SYNC-121
#[test]
fn a_merge_and_a_fast_forward_keep_an_ignored_file_of_this_device_as_a_copy_before_they_replace_it() {
    let env = Env::new("ignored-clash");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    // a (no ignore rule) syncs an address book file; b ignores that folder and holds its own, never committed file there
    write(&a, "Adressbuch/Max.md", "a's Max\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    write(&b, ".gitignore", "/Adressbuch/\n");
    write(&b, "Adressbuch/Max.md", "b's own Max\n");
    write(&b, "Own.md", "b's note\n");
    // a merge (unrelated histories): git would replace the ignored file and say nothing
    let r = env.sync(&b);
    // the line to undo: the `keep_clashing` call at the top of `integrate` (without it the local text is gone)
    assert_eq!(read(&b, "Adressbuch/Max.md"), "a's Max\n", "the shared one is in place");
    assert_eq!(read(&b, "Adressbuch/Max (conflict 2026-11-14 1200).md"), "b's own Max\n", "and the local text is kept next to it");
    assert_eq!(r.conflicts, vec![(PathBuf::from("Adressbuch/Max.md"), PathBuf::from("Adressbuch/Max (conflict 2026-11-14 1200).md"))]);
    assert!(r.changed.contains(&PathBuf::from("Adressbuch/Max (conflict 2026-11-14 1200).md")), "{r:?}");
    assert!(!env.git(&b, &["ls-files"]).contains("conflict"), "an ignored copy stays out of the history");
    // a fast-forward: a adds another file, b has an ignored one at the same path and nothing of its own to merge
    write(&a, "Adressbuch/Eva.md", "a's Eva\n");
    env.git(&a, &["add", "-f", "Adressbuch/Eva.md"]);
    env.sync(&a);
    env.sync(&b);
    // now b is level with the remote; the next change of a is a fast-forward for b
    write(&b, "Adressbuch/Zoe.md", "b's own Zoe\n");
    write(&a, "Adressbuch/Zoe.md", "a's Zoe\n");
    env.git(&a, &["add", "-f", "Adressbuch/Zoe.md"]);
    env.sync(&a);
    env.sync(&b);
    assert_eq!(read(&b, "Adressbuch/Zoe.md"), "a's Zoe\n");
    assert_eq!(read(&b, "Adressbuch/Zoe (conflict 2026-11-14 1200).md"), "b's own Zoe\n");
    assert_eq!(read(&b, "Adressbuch/Eva.md"), "a's Eva\n");
}

// spec: SYNC-122, SYNC-008
#[test]
fn a_note_renamed_differently_on_two_devices_stays_whole_under_both_names_without_markers() {
    let env = Env::new("rename-rename");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let base: String = (1..=12).map(|n| format!("line {n} of the note, long enough for git to see the same file\n")).collect();
    write(&a, "Note.md", &base);
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    // each device renames the note and edits another line of it
    let (a_text, b_text) = (base.replace("line 2 ", "a's line 2 "), base.replace("line 10 ", "b's line 10 "));
    fs::remove_file(a.join("Note.md")).unwrap();
    write(&a, "Renamed by a.md", &a_text);
    env.sync(&a);
    fs::remove_file(b.join("Note.md")).unwrap();
    write(&b, "Renamed by b.md", &b_text);
    let r = env.sync(&b);
    // the lines to undo: `-X no-renames` of the merge and the `side` function of `resolve`, which takes the commit's text and not git's stage
    assert_eq!(read(&b, "Renamed by a.md"), a_text);
    assert_eq!(read(&b, "Renamed by b.md"), b_text);
    assert!(!b.join("Note.md").exists());
    assert_no_markers(&b);
    assert!(r.pushed, "{r:?}");
    env.sync(&a);
    assert_eq!(read(&a, "Renamed by b.md"), b_text);
    assert_eq!(read(&a, "Renamed by a.md"), a_text);
    assert_no_markers(&a);
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
}

// spec: SYNC-123, SYNC-014
#[cfg(unix)]
#[test]
fn a_push_that_fails_after_a_good_merge_hands_back_what_the_merge_did() {
    let env = Env::new("failed-push-report");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "base\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&a, "Note.md", "a's version\n");
    write(&a, "New.md", "from a\n");
    env.sync(&a);
    write(&b, "Note.md", "b's version\n");
    // the server refuses every push from now on
    crate::test_exec::write_script(&remote.join("hooks").join("pre-receive"), "#!/bin/sh\necho no >&2\nexit 1\n");
    let failure = crate::gitsync::sync_report(&env.git, &b, &env.opts("test"), &TreeLock::default()).unwrap_err();
    assert!(failure.error.contains("git push"), "{}", failure.error);
    // the line to undo: `Err(error) => Err(SyncFailure { error, report })` of `sync_report` (without it the report is empty)
    let r = &failure.report;
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    assert!(r.changed.contains(&PathBuf::from("New.md")) && r.changed.contains(&r.conflicts[0].1), "{r:?}");
    let mut unique = r.changed.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), r.changed.len(), "no file twice, although the push was tried three times: {r:?}");
    assert!(r.changed.len() >= r.conflicts.len(), "the count of the summary cannot underflow");
    assert!(!r.pushed && r.summary().contains("conflict copy"), "{}", r.summary());
    // the merge is there and nothing is lost
    assert_eq!(read(&b, "Note.md"), "a's version\n");
    assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "b's version\n");
    assert_eq!(read(&b, "New.md"), "from a\n");
}

// spec: SYNC-126, SYNC-008
#[test]
fn a_text_written_into_a_conflicted_file_while_the_merge_runs_is_kept_as_a_copy() {
    let env = Env::new("edit-during-merge");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\ntwo\nthree\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&a, "Note.md", "one\ntwo by a\nthree\n");
    env.sync(&a);
    write(&b, "Note.md", "one\ntwo by b\nthree\n");
    env.git(&b, &["add", "-A"]);
    env.git(&b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b"]);
    env.git(&b, &["fetch", "-q", "origin"]);
    let m = env.git.run(&b, args!["-c", "user.name=t", "-c", "user.email=t@example.org", "merge", "--no-ff", "--no-edit", "refs/remotes/origin/main"]).unwrap();
    assert!(!m.ok, "the merge stops with a conflict");
    // git's merge has ended; then another program (or a second computer on a shared folder) writes the file
    let seen = crate::gitsync::cycle::merge_fingerprints(&env.git, &b).unwrap();
    write(&b, "Note.md", "typed by another program\n");
    let mut report = Report::default();
    let ident = identity(&env.git, &b).unwrap();
    // the line to undo: the `now.is_some() && seen.get(path) != Some(&now)` test in `resolve` (without it the text is overwritten and gone)
    crate::gitsync::cycle::resolve(crate::git::TreeGuard::shared_test(), &env.git, &b, &env.opts("test"), &ident, &mut report, &seen).unwrap();
    assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n");
    let mut texts: Vec<String> = report.conflicts.iter().map(|(_, c)| read(&b, &c.to_string_lossy())).collect();
    texts.sort();
    assert_eq!(texts, vec!["one\ntwo by b\nthree\n".to_string(), "typed by another program\n".to_string()], "{report:?}");
    assert_no_markers(&b);
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
}

// spec: SYNC-126
#[test]
fn a_text_written_after_the_commit_is_kept_before_a_hard_reset_puts_the_commit_over_it() {
    let env = Env::new("keep-edited");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "committed\n");
    write(&v, "Clean.md", "unchanged\n");
    env.git(&v, &["add", "-A"]);
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "c"]);
    assert!(crate::git::incoming::keep_edited(&env.git, &v, STAMP).unwrap().is_empty(), "nothing differs");
    write(&v, "Note.md", "edited by another program\n");
    let made = crate::git::incoming::keep_edited(&env.git, &v, STAMP).unwrap();
    assert_eq!(made, vec![(PathBuf::from("Note.md"), PathBuf::from("Note (conflict 2026-11-14 1200).md"))]);
    assert_eq!(read(&v, "Note (conflict 2026-11-14 1200).md"), "edited by another program\n");
    assert_eq!(read(&v, "Note.md"), "edited by another program\n", "the file itself is for the caller's reset to change");
}

// spec: SYNC-126
#[test]
fn a_sync_waits_for_the_lock_of_the_git_folder_and_says_when_the_folder_cannot_hold_one() {
    let env = Env::new("repo-lock");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "x\n");
    env.sync(&a);
    let lock_path = a.join(".git").join("shale-sync.lock");
    assert!(lock_path.exists(), "the first sync made the lock file in the git folder");
    #[cfg(unix)]
    let mode = |p: &std::path::Path| std::os::unix::fs::PermissionsExt::mode(&fs::metadata(p).unwrap().permissions());
    #[cfg(unix)]
    let before = mode(&a.join(".git"));
    // another computer (or another program) holds the lock: this sync stops and says why
    let held = crate::fsutil::try_lock_file_in_place(&lock_path).unwrap().expect("free between syncs");
    let e = env.try_sync(&a).unwrap_err();
    assert!(e.contains("Another computer or program is syncing"), "{e}");
    drop(held);
    assert!(env.sync(&a).no_lock.is_none());
    #[cfg(unix)]
    assert_eq!(mode(&a.join(".git")), before, "the folder others share is left as it is");
    // a folder that cannot hold a lock: the sync goes on and says so
    fs::remove_file(&lock_path).unwrap();
    fs::create_dir(&lock_path).unwrap();
    let r = env.sync(&a);
    assert!(r.no_lock.is_some() && r.summary().contains("no lock in this folder"), "{r:?}");
}

// spec: SYNC-121
#[test]
fn an_ignored_file_where_a_folder_comes_and_an_ignored_folder_where_a_file_comes_are_kept() {
    // (a) here an ignored FILE `priv`, incoming `priv/a.md`
    let env = Env::new("clash-file-folder");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "priv/a.md", "a's note\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    write(&b, ".gitignore", "priv\n");
    write(&b, "priv", "b's local file\n");
    write(&b, "Own.md", "own\n");
    let r = env.sync(&b);
    // the lines to undo: the walk over the parents of the incoming path in `incoming::keep_clashing`
    assert_eq!(read(&b, "priv/a.md"), "a's note\n");
    assert_eq!(read(&b, "priv (conflict 2026-11-14 1200)"), "b's local file\n", "the file that was in the way is kept");
    assert!(r.conflicts.contains(&(PathBuf::from("priv"), PathBuf::from("priv (conflict 2026-11-14 1200)"))), "{r:?}");
    // (b) here an ignored FOLDER `priv` with files, incoming the file `priv`
    let env = Env::new("clash-folder-file");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "priv", "a's file\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    write(&b, ".gitignore", "priv\n");
    write(&b, "priv/x.md", "b's first\n");
    write(&b, "priv/sub/y.md", "b's second\n");
    write(&b, "Own.md", "own\n");
    let r = env.sync(&b);
    assert_eq!(read(&b, "priv"), "a's file\n");
    assert_eq!(read(&b, "priv (conflict 2026-11-14 1200)/x.md"), "b's first\n");
    assert_eq!(read(&b, "priv (conflict 2026-11-14 1200)/sub/y.md"), "b's second\n");
    assert_eq!(r.conflicts.len(), 2, "{r:?}");
    assert_no_markers(&b);
}

// spec: SYNC-121
#[test]
fn a_copy_is_not_made_again_by_the_next_try_a_link_in_the_way_stops_the_sync_and_a_replaced_file_is_put_back() {
    let env = Env::new("clash-again");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Adressbuch/Max.md", "a's Max\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    write(&b, "Adressbuch/Max.md", "b's own Max\n");
    env.git(&b, &["fetch", "-q", "origin"]);
    let theirs = "refs/remotes/origin/main";
    let first = crate::git::incoming::keep_clashing(&env.git, &b, STAMP, theirs).unwrap();
    assert_eq!(first.len(), 1);
    assert!(first[0].new);
    // the sync failed after that and tries again, later (another stamp): the same text is not copied a second time, but the pair is still named
    let again = crate::git::incoming::keep_clashing(&env.git, &b, "2026-11-15 0900", theirs).unwrap();
    assert_eq!(again.len(), 1);
    assert!(!again[0].new, "nothing new is reported");
    assert_eq!((again[0].file.clone(), again[0].copy.clone()), first[0].pair(), "the pair is the same, so the note and the restore still have it");
    let copies = fs::read_dir(b.join("Adressbuch")).unwrap().count();
    assert_eq!(copies, 2, "the file and one copy");
    let first = crate::git::incoming::all_pairs(&first);
    // the file was replaced (what an undone merge leaves): it comes back under its own name from the copy
    fs::remove_file(b.join("Adressbuch/Max.md")).unwrap();
    crate::git::incoming::restore_kept(&b, &first).unwrap();
    assert_eq!(read(&b, "Adressbuch/Max.md"), "b's own Max\n");
    // a link where an incoming folder needs a place: nothing is replaced, the sync stops with the reason
    #[cfg(unix)]
    {
        let outside = test_dir::TestDir::new("clash-link-outside");
        let a2 = env.vault("a2", &remote);
        write(&a2, "lnk/a.md", "x\n");
        env.sync(&a2);
        let c = env.vault("c", &remote);
        std::os::unix::fs::symlink(&*outside, c.join("lnk")).unwrap();
        env.git(&c, &["fetch", "-q", "origin"]);
        let e = crate::git::incoming::keep_clashing(&env.git, &c, STAMP, theirs).unwrap_err();
        assert!(e.contains("link"), "{e}");
    }
}

// spec: SYNC-124
#[test]
fn the_text_written_into_a_conflict_copy_is_kept_as_a_copy_of_it_and_never_taken_for_its_own_copy() {
    // found by the randomised test (SYNC-127): a text typed into `Note (conflict …).md` was "the same copy" as the file itself, so no copy was made and the reset took it away
    let env = Env::new("copy-of-a-copy");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note (conflict 2026-11-14 1200).md", "a copy that was made earlier\n");
    env.git(&v, &["add", "-A"]);
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "c"]);
    write(&v, "Note (conflict 2026-11-14 1200).md", "a copy that was made earlier\ntyped into the copy\n");
    let made = crate::git::incoming::keep_edited(&env.git, &v, STAMP).unwrap();
    // the line to undo: the `.filter(|p| p != orig)` and the `rfind` of `conflict_siblings`
    assert_eq!(made.len(), 1, "{made:?}");
    assert_ne!(made[0].0, made[0].1, "the copy is another file than the original");
    assert_eq!(read(&v, &made[0].1.to_string_lossy()), "a copy that was made earlier\ntyped into the copy\n");
}

// spec: SYNC-235, SYNC-006
#[test]
fn sync_235_the_private_state_is_never_committed() {
    let env = Env::new("state-private");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "hello\n");
    // no `.gitignore` names it
    write(&v, ".shale/state-private.json", "{}\n");
    write(&v, ".shale/state-private.json.broken-2026-01-01", "{}\n");
    env.sync(&v);
    assert_eq!(env.git(&v, &["ls-files"]), "Note.md");
    assert!(crate::git::history::skipped(std::path::Path::new(".shale/state-private.json")));
}
