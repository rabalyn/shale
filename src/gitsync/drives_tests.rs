//! SYNC-264: a drive or share inside the vault that is away is no deletion, against real git and a real bare remote. A test cannot mount a drive, so
//! `testing::mount` says that a folder is one.

use super::cycle::{commit_clashes, Heads};
use crate::git::drives::{self, testing};
use crate::git::history::{self, Outcome, Reason, Request};
use crate::git::tests::{write, Env};
use crate::git::TreeLock;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A vault whose folder `Media` is a drive, synced once.
struct World {
    env: Env,
    remote: PathBuf,
    v: PathBuf,
}

impl World {
    fn new(tag: &str) -> World {
        let env = Env::new(tag);
        let remote = env.bare();
        let v = env.vault("vault", &remote);
        write(&v, "Note.md", "a note\n");
        write(&v, "Media/a.txt", "a\n");
        write(&v, "Media/Deep/b.md", "b\n");
        testing::mount(&v.join("Media"));
        let w = World { env, remote, v };
        assert!(w.env.sync(&w.v).pushed);
        w
    }

    /// The drive is away: an empty folder is at its place. Its files are kept beside the vault.
    fn unplug(&self) {
        testing::unmount(&self.v.join("Media"));
        fs::rename(self.v.join("Media"), self.env.root.join("drive")).unwrap();
        fs::create_dir(self.v.join("Media")).unwrap();
    }

    fn plug_in(&self) {
        fs::remove_dir(self.v.join("Media")).unwrap();
        fs::rename(self.env.root.join("drive"), self.v.join("Media")).unwrap();
        testing::mount(&self.v.join("Media"));
    }

    fn remote_files(&self) -> Vec<String> {
        self.env.git(&self.remote, &["ls-tree", "-r", "--name-only", "main"]).lines().filter(|f| !f.starts_with('.')).map(String::from).collect()
    }

    fn heads(&self) -> (String, String) {
        (self.env.git(&self.v, &["rev-parse", "HEAD"]), self.env.git(&self.remote, &["rev-parse", "main"]))
    }
}

impl Drop for World {
    fn drop(&mut self) {
        testing::unmount(&self.v.join("Media"));
    }
}

const ALL: [&str; 3] = ["Media/Deep/b.md", "Media/a.txt", "Note.md"];

// spec: SYNC-264
// the break: take the look at `drives::away` out of `cycle` and `drives::check_staged` out of `commit_local`: both files are deleted on the remote
#[test]
fn sync_264_a_drive_inside_the_vault_that_is_away_stops_the_sync_and_nothing_is_committed_or_pushed() {
    let w = World::new("drives-away");
    let before = w.heads();
    w.unplug();
    write(&w.v, "New.md", "written meanwhile\n");
    let why = w.env.try_sync(&w.v).unwrap_err();
    assert!(why.contains("the folder \"Media\"") && why.contains("Connect it again") && why.contains("shale sync drop-folder \"Media\""), "{why}");
    assert_eq!((w.heads(), w.remote_files()), (before.clone(), ALL.map(String::from).to_vec()));
    // the folder itself is gone: the same
    fs::remove_dir(w.v.join("Media")).unwrap();
    assert!(w.env.try_sync(&w.v).unwrap_err().contains("\"Media\""));
    assert_eq!(w.heads(), before);
    // it is there again: the sync goes on and nothing was lost
    fs::create_dir(w.v.join("Media")).unwrap();
    w.plug_in();
    assert!(w.env.sync(&w.v).pushed);
    assert_eq!(w.remote_files(), ["Media/Deep/b.md", "Media/a.txt", "New.md", "Note.md"]);
}

// spec: SYNC-264
#[test]
fn sync_264_a_folder_that_is_meant_to_go_is_said_once_and_then_its_files_are_deleted() {
    let w = World::new("drives-goes");
    assert!(drives::drop_folder(&w.v, Path::new("Media")).is_err(), "it is there: nothing to say");
    w.unplug();
    assert!(drives::drop_folder(&w.v, Path::new("Other")).is_err());
    drives::drop_folder(&w.v, Path::new("Media")).unwrap();
    assert!(w.env.sync(&w.v).pushed);
    assert_eq!(w.remote_files(), ["Note.md"]);
}

// spec: SYNC-264
#[test]
fn sync_264_files_deleted_on_a_drive_that_is_there_and_a_plain_folder_that_is_deleted_go_as_before() {
    let w = World::new("drives-plain");
    fs::remove_file(w.v.join("Media/a.txt")).unwrap();
    write(&w.v, "Plain/c.md", "c\n");
    w.env.sync(&w.v);
    assert_eq!(w.remote_files(), ["Media/Deep/b.md", "Note.md", "Plain/c.md"]);
    fs::remove_dir_all(w.v.join("Plain")).unwrap();
    w.env.sync(&w.v);
    assert_eq!(w.remote_files(), ["Media/Deep/b.md", "Note.md"]);
}

// spec: SYNC-264
// the break: take the `git reset` out of `drives::check_staged`: the deletions stay staged, and the next commit of anybody takes them
#[test]
fn sync_264_a_drive_that_goes_while_everything_is_added_leaves_no_deletion_staged() {
    let w = World::new("drives-race");
    w.unplug();
    w.env.git(&w.v, &["add", "-A"]);
    assert!(w.env.git(&w.v, &["diff", "--cached", "--name-only"]).contains("Media/a.txt"));
    assert!(drives::check_staged(&w.env.git, &w.v).is_err());
    assert_eq!(w.env.git(&w.v, &["diff", "--cached", "--name-only"]), "");
}

// spec: SYNC-264, CHAT-443
// the break: take `check_staged` out of `commit_clashes`: it commits the deletion of `Media/a.txt`; or leave out the `reset` after it: `Note.md` stays staged
#[test]
fn sync_264_a_drive_that_goes_before_a_held_file_that_the_remote_changed_is_committed_is_no_deletion() {
    let w = World::new("drives-clash");
    let before = w.heads();
    write(&w.v, "Note.md", "theirs\n");
    write(&w.v, "Media/a.txt", "theirs\n");
    w.env.git(&w.v, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "--no-verify", "-a", "-m", "theirs"]);
    let theirs = w.env.git(&w.v, &["rev-parse", "HEAD"]);
    w.env.git(&w.v, &["reset", "--quiet", "--hard", &before.0]);
    write(&w.v, "Note.md", "mine\n");
    let held = [PathBuf::from("Media/a.txt"), PathBuf::from("Note.md")];
    let ident = ["-c", "user.name=t", "-c", "user.email=t@t"].map(String::from);
    let run = || commit_clashes(&w.env.git, &w.v, &w.env.opts("test"), &TreeLock::default(), &ident, &held, Heads { local: Some(&before.0), theirs: &theirs });
    w.unplug();
    assert!(run().unwrap_err().contains("the folder \"Media\""));
    assert_eq!(w.heads(), before);
    assert_eq!(w.env.git(&w.v, &["diff", "--cached", "--name-only"]), "", "nothing stays staged");
    // it is there again: the held file is committed, and nothing of the drive is deleted
    w.plug_in();
    run().unwrap();
    assert_eq!(w.env.git(&w.v, &["diff", "--name-status", &before.0, "HEAD"]).trim(), "M\tNote.md");
}

// spec: SYNC-264, SYNC-031
// the break: give `plan` of `git/history.rs` an empty list for `away`: the step commits the deletion of `Media/a.txt`
#[test]
fn sync_264_a_history_step_does_not_take_the_files_of_a_drive_that_is_away_for_deleted() {
    let w = World::new("drives-history");
    w.unplug();
    write(&w.v, "Note.md", "changed\n");
    let repo = history::Repo { git: w.env.git.clone(), vault: w.v.clone(), git_dir: None };
    let step = |paths: &[&str]| {
        let req = Request::new(Reason::Save, paths.iter().map(PathBuf::from).collect());
        history::snapshot(&repo, &w.env.opts("test"), &req, &TreeLock::default(), Duration::from_secs(5)).unwrap()
    };
    assert_eq!(step(&["Media/a.txt", "Media/Deep", "Media"]), Outcome::Unchanged);
    assert!(matches!(step(&["Note.md", "Media/a.txt", "Media/Deep/b.md"]), Outcome::Committed(_)));
    let files = w.env.git(&w.v, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(ALL.iter().all(|f| files.lines().any(|l| l == *f)), "{files}");
}

// spec: SYNC-264: what the system says of a real other file system, without a test's word for it
#[cfg(target_os = "linux")]
#[test]
fn sync_264_the_system_tells_a_drive_from_a_folder() {
    assert!(testing::is_drive(Path::new("/proc")));
    let dir = test_dir::TestDir::new("drives-real");
    fs::create_dir(dir.join("plain")).unwrap();
    assert!(!testing::is_drive(&dir.join("plain")) && !testing::is_drive(&dir.join("gone")));
}

// spec: SYNC-264
// the break: take `note_drives` out of `commit_local`: nothing knows that `Disk` is a drive, and the sync after the failed push deletes its file on the remote
#[test]
fn sync_264_a_drive_is_noted_as_soon_as_it_is_committed_so_a_push_that_fails_leaves_it_known() {
    let w = World::new("drives-early");
    write(&w.v, "Disk/x.md", "x\n");
    w.env.sync(&w.v);
    let disk = w.v.join("Disk");
    testing::mount(&disk);
    write(&w.v, "Disk/y.md", "y\n");
    let nowhere = w.env.root.join("nowhere.git");
    w.env.git(&w.v, &["remote", "set-url", "--push", "origin", nowhere.to_str().unwrap()]);
    // (the address is a setting of the repository: the person allows it again)
    crate::git::known::trust(&w.v).unwrap();
    let why = w.env.try_sync(&w.v).unwrap_err();
    assert!(why.contains("nowhere.git"), "the push fails: {why}");
    assert!(w.env.git(&w.v, &["ls-tree", "-r", "--name-only", "HEAD"]).contains("Disk/y.md"), "committed before it failed");
    w.env.git(&w.v, &["config", "--unset", "remote.origin.pushurl"]);
    crate::git::known::trust(&w.v).unwrap();
    testing::unmount(&disk);
    fs::remove_dir_all(&disk).unwrap();
    let why = w.env.try_sync(&w.v).unwrap_err();
    assert!(why.contains("the folder \"Disk\""), "{why}");
    assert!(w.remote_files().iter().any(|f| f == "Disk/x.md"), "the remote keeps the file");
}

// spec: SYNC-264
// the break: keep in `note_listed` only what is a drive now (the noted one drops out), or return early while a noted one is away (the new one is not noted)
#[test]
fn sync_264_a_noted_drive_does_not_drop_out_and_a_new_one_is_noted_while_another_is_away() {
    let w = World::new("drives-stays");
    let media = w.v.join("Media");
    // it goes while git lists the files
    drives::note_listed(&w.v, || {
        testing::unmount(&media);
        Ok(b"Media/a.txt\0Note.md\0".to_vec())
    })
    .unwrap();
    assert_eq!(drives::away(&w.v).unwrap(), [PathBuf::from("Media")]);
    write(&w.v, "Disk/x.md", "x\n");
    let disk = w.v.join("Disk");
    testing::mount(&disk);
    drives::note_listed(&w.v, || Ok(b"Media/a.txt\0Disk/x.md\0".to_vec())).unwrap();
    testing::unmount(&disk);
    assert_eq!(drives::away(&w.v).unwrap(), [PathBuf::from("Disk"), PathBuf::from("Media")]);
}

// spec: SYNC-264
// the break: let `drop_folder` refuse a folder that holds files: a drive whose files were copied to the disk stops the sync for good
#[test]
fn sync_264_a_folder_that_is_a_plain_folder_again_waits_until_it_is_said_once_and_loses_nothing() {
    let w = World::new("drives-copied");
    // the files were copied to the disk and the drive is gone for good
    testing::unmount(&w.v.join("Media"));
    let why = w.env.try_sync(&w.v).unwrap_err();
    assert!(why.contains("is a plain folder now"), "{why}");
    drives::drop_folder(&w.v, Path::new("Media")).unwrap();
    w.env.sync(&w.v);
    assert_eq!(w.remote_files(), ALL);
    assert!(drives::away(&w.v).unwrap().is_empty());
}

// spec: SYNC-264
// the break: let `away` ask only `is_drive`: the sync deletes both files of the emptied drive on the remote
#[test]
fn sync_264_a_drive_that_is_connected_but_empty_is_away_until_it_is_said_once() {
    let w = World::new("drives-empty");
    fs::remove_file(w.v.join("Media/a.txt")).unwrap();
    fs::remove_dir_all(w.v.join("Media/Deep")).unwrap();
    let why = w.env.try_sync(&w.v).unwrap_err();
    assert!(why.contains("the folder \"Media\"") && why.contains("is connected but empty"), "{why}");
    // what a system puts there by itself does not fill it, in any case of the letters
    fs::create_dir(w.v.join("Media/lost+found")).unwrap();
    fs::create_dir(w.v.join("Media/System Volume Information")).unwrap();
    write(&w.v, "Media/.Trash-1000/old.md", "old\n");
    write(&w.v, "Media/.ds_store", "x");
    assert_eq!(drives::away(&w.v).unwrap(), [PathBuf::from("Media")]);
    write(&w.v, "Media/real.txt", "r\n");
    assert!(drives::away(&w.v).unwrap().is_empty(), "one file of the person's");
    fs::remove_file(w.v.join("Media/real.txt")).unwrap();
    assert_eq!(w.remote_files(), ALL);
    drives::drop_folder(&w.v, Path::new("Media")).unwrap();
    // a history step that commits something else meanwhile does not note it again (the break: take `is_empty` out of `to_note` in `note_listed`)
    drives::note_listed(&w.v, || Ok(b"Media/a.txt\0Note.md\0".to_vec())).unwrap();
    assert!(drives::away(&w.v).unwrap().is_empty(), "it was said once");
    w.env.sync(&w.v);
    assert!(!w.remote_files().iter().any(|f| f == "Media/a.txt" || f == "Media/Deep/b.md"), "{:?}", w.remote_files());
    // what the system keeps there does not note the drive again
    write(&w.v, "Note.md", "changed\n");
    w.env.sync(&w.v);
    assert!(drives::away(&w.v).unwrap().is_empty());
}
