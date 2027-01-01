//! Work that was started before a note or folder is moved and is finished after it (VAULT-077, #1429): nothing comes back at the old place
//! and no change is lost. The move is the window's own move job; nothing is timed (DEV-130).

use super::group_update_tests::{swapped, W};
use std::path::Path;

/// Wait, without a frame, until the job's write has reached the disk. The deadline only guards against a hang.
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !done() {
        assert!(std::time::Instant::now() < end, "never: {what}");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn finish(w: &mut W) {
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 3);
    w.hl.settle(&mut w.app);
}

fn marked(w: &W, rel: &str) {
    let text = w.read(rel);
    assert!(text.contains(&w.removed("Ben")) && text.contains(&w.added("Cara")), "{rel}: {text}");
}

fn nothing_at(w: &W, rel: &str) {
    assert!(!w.dir.join(rel).exists(), "{rel} is back");
    assert!(!w.app.vault.as_ref().unwrap().notes.contains_key(Path::new(rel)), "{rel} is in the index");
}

// spec: VAULT-077
#[test]
fn vault_077_the_group_lists_that_the_save_before_a_move_starts_reach_the_moved_note() {
    let mut w = W::new("stale-group-note");
    w.dirty_edit(Path::new("Adressbuch/Team A.md"), swapped);
    w.app.rename(Path::new("Meeting.md"), "Notes").unwrap();
    finish(&mut w);
    marked(&w, "Notes.md");
    marked(&w, "Plan.md");
    nothing_at(&w, "Meeting.md");
}

// spec: VAULT-077
#[test]
fn vault_077_the_group_lists_reach_their_notes_when_the_group_note_itself_is_renamed() {
    let mut w = W::new("stale-group-renamed");
    w.dirty_edit(Path::new("Adressbuch/Team A.md"), swapped);
    w.app.rename(Path::new("Adressbuch/Team A.md"), "Team B").unwrap();
    finish(&mut w);
    marked(&w, "Meeting.md");
    marked(&w, "Plan.md");
    assert!(w.read("Meeting.md").contains("[[Team B]]"));
    nothing_at(&w, "Adressbuch/Team A.md");
}

// spec: VAULT-077
#[test]
fn vault_077_group_lists_that_wait_already_follow_a_move_of_the_folder_of_the_people() {
    let mut w = W::new("stale-group-folder");
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    w.app.rename(Path::new("Adressbuch"), "People").unwrap();
    finish(&mut w);
    marked(&w, "Meeting.md");
    marked(&w, "Plan.md");
    nothing_at(&w, "Adressbuch/Team A.md");
}

// spec: VAULT-077
#[test]
fn vault_077_group_lists_written_but_not_yet_taken_in_leave_nothing_at_the_old_path_after_a_move() {
    let mut w = W::new("stale-group-written");
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    w.hl.frame(&mut w.app, vec![]);
    assert!(w.app.history.groups.running(), "the job runs");
    let dir = w.dir.to_path_buf();
    // (on Windows a file that is being replaced cannot be read for a moment: ask again)
    wait_for("the job's writes", || ["Meeting.md", "Plan.md"].iter().all(|r| std::fs::read_to_string(dir.join(r)).is_ok_and(|t| t.contains("(added "))));
    w.app.rename(Path::new("Meeting.md"), "Notes").unwrap();
    finish(&mut w);
    marked(&w, "Notes.md");
    nothing_at(&w, "Meeting.md");
}

// spec: VAULT-077
#[test]
fn vault_077_group_lists_of_a_job_that_waits_for_the_folder_when_a_move_is_asked_for_lose_nothing() {
    let mut w = W::new("stale-group-blocked");
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    let held = w.app.sync.tree.try_hold().expect("the folder is free");
    w.hl.frame(&mut w.app, vec![]);
    assert!(w.app.history.groups.running(), "the job waits for the folder");
    w.app.start_rename(Path::new("Meeting.md"), "Notes").unwrap();
    drop(held);
    // the job or the move gets the folder first: the end is the same
    w.app.finish_move_job();
    finish(&mut w);
    marked(&w, "Notes.md");
    marked(&w, "Plan.md");
    nothing_at(&w, "Meeting.md");
}

// spec: VAULT-077, VAULT-072
#[test]
fn vault_077_a_note_that_goes_to_the_trash_while_group_lists_are_on_their_way_does_not_come_back() {
    for blocked in [false, true] {
        let mut w = W::new(if blocked { "stale-group-trash-blocked" } else { "stale-group-trash" });
        w.quiet_edit("Adressbuch/Team A.md", swapped);
        let held = blocked.then(|| w.app.sync.tree.try_hold().expect("the folder is free"));
        w.hl.frame(&mut w.app, vec![]);
        assert!(w.app.history.groups.running(), "the job runs");
        if !blocked {
            let dir = w.dir.to_path_buf();
            wait_for("the job's writes", || ["Meeting.md", "Plan.md"].iter().all(|r| std::fs::read_to_string(dir.join(r)).is_ok_and(|t| t.contains("(added "))));
        }
        w.app.start_trash(Path::new("Meeting.md"), Vec::new());
        drop(held);
        w.app.finish_move_job();
        finish(&mut w);
        nothing_at(&w, "Meeting.md");
        marked(&w, "Plan.md");
    }
}

/// The note with the lists is moved as the move of the source folders does it: on the disk, while somebody else has the window's lock.
/// (The move job keeps the lock until the window has followed it, also when the job is lost.)
fn renamed_without_the_lock(tag: &str) -> (W, crate::git::TreeGuard) {
    let mut w = W::new(tag);
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    let other = w.app.sync.tree.try_hold().expect("the folder is free");
    std::fs::rename(w.dir.join("Meeting.md"), w.dir.join("Notes.md")).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.follow_later(Path::new("Meeting.md"), Path::new("Notes.md"));
    (w, other)
}

// spec: VAULT-077, VAULT-072
#[test]
fn vault_077_group_lists_that_wait_reach_the_note_of_a_rename_whose_job_was_lost() {
    let mut w = W::new("stale-group-job-lost");
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    w.app.move_job.after = Some(Box::new(|| panic!("the job is lost")));
    w.app.start_rename(Path::new("Meeting.md"), "Notes").unwrap();
    w.app.finish_move_job();
    finish(&mut w);
    marked(&w, "Notes.md");
    marked(&w, "Plan.md");
    nothing_at(&w, "Meeting.md");
}

// spec: VAULT-077
#[test]
fn vault_077_group_lists_follow_a_move_that_ended_without_the_lock_once_the_lock_is_free() {
    let (mut w, other) = renamed_without_the_lock("stale-group-lost");
    w.hl.frames(&mut w.app, 3);
    assert!(!w.app.history.groups.job_started(), "no update starts with the old paths");
    drop(other);
    finish(&mut w);
    marked(&w, "Notes.md");
    marked(&w, "Plan.md");
    nothing_at(&w, "Meeting.md");
}

// spec: VAULT-077
#[test]
fn vault_077_group_lists_that_a_close_finishes_follow_a_move_that_ended_without_the_lock() {
    let (mut w, other) = renamed_without_the_lock("stale-group-lost-close");
    drop(other);
    assert!(w.app.groups_finish_now().is_empty());
    marked(&w, "Notes.md");
    marked(&w, "Plan.md");
    nothing_at(&w, "Meeting.md");
}

// spec: VAULT-077
#[test]
fn vault_077_a_move_that_a_close_could_not_follow_is_not_applied_in_the_next_vault() {
    let (mut w, other) = renamed_without_the_lock("stale-group-lost-left");
    w.app.sync.tree_wait = Some(std::time::Duration::from_millis(20));
    assert!(!w.app.groups_finish_now().is_empty(), "the notes that got nothing are named");
    assert!(!w.app.moves_unfollowed(), "the move belongs to the vault that is closed");
    drop(other);
    nothing_at(&w, "Meeting.md");
}

// spec: VAULT-077
#[test]
fn vault_077_the_update_of_another_vault_is_not_stopped_by_a_move() {
    let mut w = W::new("stale-group-other-vault");
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    let held = w.app.sync.tree.try_hold().expect("the folder is free");
    w.hl.frame(&mut w.app, vec![]);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    w.app.vault.as_mut().unwrap().root = root.join("another");
    w.app.groups_before_move();
    assert!(w.app.history.groups.job_started(), "the job goes on");
    w.app.vault.as_mut().unwrap().root = root;
    drop(held);
    finish(&mut w);
    marked(&w, "Meeting.md");
    marked(&w, "Plan.md");
}

// spec: VAULT-077
#[test]
fn vault_077_a_note_written_by_a_job_that_is_gone_by_then_gets_no_entry_in_the_index() {
    let dir = test_dir::TestDir::new("stale-index");
    std::fs::write(dir.join("A.md"), "one\n").unwrap();
    let mut vault = crate::vault::Vault::open(&dir).unwrap();
    std::fs::rename(dir.join("A.md"), dir.join("B.md")).unwrap();
    vault.rescan();
    vault.index_written(Path::new("A.md"), "written before the move\n");
    assert!(!vault.notes.contains_key(Path::new("A.md")));
    assert!(vault.files.iter().all(|f| f.rel != Path::new("A.md")));
    assert!(!dir.join("A.md").exists());
}

/// A window whose meeting note is a saved post, which the one-time move of the source folders takes into the addons folder.
fn with_a_saved_post(tag: &str) -> W {
    let meeting = format!("---\ntype: social-post\n---\n\n{}", W::new(&format!("{tag}-text")).read("Meeting.md"));
    let mut w = W::with(tag, &[("Meeting.md", &meeting)]);
    w.quiet_edit("Adressbuch/Team A.md", swapped);
    w
}

/// Where the move took the meeting note, relative to the vault.
fn moved_meeting(w: &W) -> Option<std::path::PathBuf> {
    let mut folders = vec![w.dir.join("addons")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.path().is_dir() {
                folders.push(entry.path());
            } else if entry.file_name() == "Meeting.md" {
                return entry.path().strip_prefix(&w.dir).ok().map(Path::to_path_buf);
            }
        }
    }
    None
}

fn marked_after_the_source_move(w: &mut W) {
    finish(w);
    let moved = moved_meeting(w).expect("the post was moved");
    marked(w, &moved.to_string_lossy());
    marked(w, "Plan.md");
    nothing_at(w, "Meeting.md");
}

// spec: VAULT-077, ADDON-023
#[test]
fn vault_077_group_lists_that_wait_follow_the_move_of_the_source_folders() {
    let mut w = with_a_saved_post("stale-source-waiting");
    assert!(w.app.addons_move_start(false));
    // without a frame, so that no update of the lists starts before the file has moved
    wait_for("the post is moved", || moved_meeting(&w).is_some() && !w.dir.join("Meeting.md").exists());
    marked_after_the_source_move(&mut w);
}

// spec: VAULT-077, ADDON-023
#[test]
fn vault_077_the_update_that_waits_for_the_lock_is_held_back_by_the_move_of_the_source_folders() {
    let mut w = with_a_saved_post("stale-source-blocked");
    let held = w.app.sync.tree.try_hold().expect("the folder is free");
    w.hl.frame(&mut w.app, vec![]);
    assert!(w.app.history.groups.job_started(), "the job waits for the folder");
    assert!(w.app.addons_move_start(false));
    assert!(!w.app.history.groups.job_started(), "stopped before the move takes the folder");
    w.hl.frame(&mut w.app, vec![]);
    assert!(!w.app.history.groups.job_started(), "none starts while the folders move");
    drop(held);
    marked_after_the_source_move(&mut w);
}

// spec: VAULT-077, PPL-057
#[test]
fn vault_077_the_end_of_the_program_follows_the_move_of_the_source_folders_before_it_finishes_the_group_lists() {
    let mut w = with_a_saved_post("stale-source-end");
    assert!(w.app.addons_move_start(false));
    wait_for("the post is moved", || moved_meeting(&w).is_some() && !w.dir.join("Meeting.md").exists());
    let left = w.app.groups_finish_now();
    assert!(left.is_empty(), "every note was updated: {}", left.len());
    marked_after_the_source_move(&mut w);
}

#[cfg(target_os = "linux")]
mod dropped {
    use super::super::drops_tests::W;
    use std::path::Path;

    /// A drop whose read has not ended: the test ends it after the move.
    fn drop_then_move(folder: &str, note: Option<&str>, rel: &str, to: &str) -> W {
        let mut w = W::new(&format!("stale-drop-{to}"));
        let (tx, rx) = std::sync::mpsc::channel();
        w.app.drag.read_started(&w.app.busy, "Reading the dropped files…", rx, Some((folder.into(), note.map(Into::into))));
        w.app.rename(Path::new(rel), to).unwrap();
        let file = w.file("second.md");
        tx.send(Ok(crate::import::items_from_paths(&[file]))).unwrap();
        w.until("the Import dialog", |a| a.drag.pending_drops.is_empty() && a.modal.is_some());
        w
    }

    // spec: VAULT-077
    #[test]
    fn vault_077_a_drop_that_is_still_being_read_is_not_aimed_at_what_went_to_the_trash() {
        for (at, note, gone) in [("Sub", None, "Sub"), ("Sub", Some("Sub/Inner.md"), "Sub/Inner.md")] {
            let mut w = W::new(&format!("stale-drop-trash-{}", note.is_some()));
            let (tx, rx) = std::sync::mpsc::channel();
            w.app.drag.read_started(&w.app.busy, "Reading the dropped files…", rx, Some((at.into(), note.map(Into::into))));
            w.app.trash(Path::new(gone));
            let file = w.file("second.md");
            tx.send(Ok(crate::import::items_from_paths(&[file]))).unwrap();
            w.until("the Import dialog", |a| a.drag.pending_drops.is_empty() && a.modal.is_some());
            assert_ne!(w.dialog().link_into.as_deref(), Some(Path::new("Sub/Inner.md")), "{gone}");
            assert_eq!(w.dialog().folder.as_str() == "Sub", note.is_some(), "{gone}: the folder is kept when only its note went");
        }
    }

    // spec: VAULT-077
    #[test]
    fn vault_077_a_drop_that_is_still_being_read_goes_to_the_renamed_folder() {
        let w = drop_then_move("Sub", None, "Sub", "Renamed");
        assert_eq!(w.dialog().folder.as_str(), "Renamed");
    }

    // spec: VAULT-077
    #[test]
    fn vault_077_a_drop_that_is_still_being_read_is_linked_from_the_renamed_note() {
        let w = drop_then_move("Sub", Some("Sub/Inner.md"), "Sub/Inner.md", "Other");
        assert_eq!(w.dialog().link_into.as_deref(), Some(Path::new("Sub/Other.md")));
    }
}

// spec: VAULT-077, DMS-040
#[test]
fn vault_077_a_paperless_download_for_a_renamed_note_reaches_it_under_its_new_name() {
    let mut w = W::new("stale-dms-down");
    let blob_path = w.dir.join("..").join(format!("{}-blob.tmp", w.dir.file_name().unwrap().to_string_lossy()));
    std::fs::write(&blob_path, b"%PDF-1.4 x").unwrap();
    let blob = crate::dms::seam::Blob { path: blob_path, name: "Doc.pdf".into(), len: 10, sha256: crate::digest::sha256_hex(b"%PDF-1.4 x") };
    let job = w.app.busy.spawn_quiet(crate::busy::Key::new("stale-dms"), "x", move || Ok(blob), || {}).unwrap();
    let vault = w.app.vault.as_ref().unwrap().root.clone();
    w.app.dms.downloads.push(crate::dms::fetch::Running { id: 7, title: "Doc".into(), note: "Host.md".into(), vault, base: "https://p.example".into(), link: "First line".into(), job });
    w.app.rename(Path::new("Host.md"), "Guest").unwrap();
    wait_for("the download", || {
        let ctx = w.hl.ctx().clone();
        w.app.dms_tick(&ctx);
        w.app.dms.downloads.is_empty() && w.app.dms.arrived.is_empty()
    });
    nothing_at(&w, "Host.md");
    // the download follows the rename (VAULT-072): its link is put where the placeholder was
    assert!(w.read("Guest.md").starts_with("[[z_media/"), "{}", w.read("Guest.md"));
    assert!(w.app.toasts.iter().any(|(m, _)| m.contains("saved")), "{:?}", w.app.toasts);
}
