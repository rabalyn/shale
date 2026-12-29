//! The Import dialog reads the files of the vault it may link in a job, never on the window's thread (IMP-101, #1531, JOB-020): the job, the import that
//! links what it proved, a cancelled and a crashed job, and files that changed after the job.

use super::drops_tests::W;
use super::Modal;
use crate::busy::Busy;
use crate::import::dialog::{ImportAction, IMPORT_PROVE};
use crate::media::dedup::{hooks, Held};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const OLD: &str = "z_media/old/a.pdf";

fn bytes(seed: u32) -> Vec<u8> {
    (0..6000u32).map(|i| ((i * seed) % 253) as u8).collect()
}

/// The window with the vault holding the bytes below `z_media` (listed in the index) and the Import dialog open for a file with the same bytes outside.
fn window(tag: &str) -> (W, PathBuf, PathBuf) {
    let mut w = W::new(tag);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    std::fs::create_dir_all(root.join("z_media/old")).unwrap();
    std::fs::write(root.join(OLD), bytes(3)).unwrap();
    crate::media::dedup::record(&root, Path::new(OLD));
    let pdf = w.file("Bericht.pdf");
    std::fs::write(&pdf, bytes(3)).unwrap();
    let nowhere = w.nowhere();
    w.drop_files(nowhere, std::slice::from_ref(&pdf));
    w.until("the Import dialog", |a| matches!(a.modal, Some(Modal::Import(_))));
    (w, root, pdf)
}

/// How many entries the media folder holds: the old folder, and the dated one when the import wrote a file.
fn media_entries(root: &Path) -> usize {
    std::fs::read_dir(root.join("z_media")).unwrap().count()
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(300);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

// spec: IMP-101, IMP-104, JOB-020
#[test]
fn imp_101_the_dialog_reads_the_files_it_may_link_in_a_job_and_the_import_on_the_windows_thread_links_what_the_job_proved() {
    let (mut w, root, _pdf) = window("prove-job");
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    d.folder = "Sub".into();
    hooks::reset();
    assert!(!w.app.import_action(&mut d, ImportAction::Import), "the dialog stays while the job reads");
    assert!(d.proving.is_some(), "the look is a job");
    assert_eq!(media_entries(&root), 1, "nothing is imported yet");
    w.app.modal = Some(Modal::Import(d));
    w.until("the import", |a| a.modal.is_none());
    // the break: in `ImportDialog::start_jobs` leave out the `start_proof` call: the import has no proof and writes its own copy
    assert_eq!(media_entries(&root), 1, "no copy was written: the old file is linked");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Linked 1 file the vault has already")), "{:?}", w.app.toasts);
    assert!(w.app.busy.list().is_empty(), "the task is gone with its job");
    // the break: in `drops.rs` give the import `Reuse::Read` in place of what the dialog proved: this thread reads the candidate (6000 bytes counted here)
    assert_eq!(hooks::read_so_far(), (0, 0), "the window's thread read no candidate");
}

// spec: IMP-101, JOB-020
#[test]
fn imp_101_a_look_that_was_cancelled_ends_the_import_and_one_that_crashed_imports_without_reuse() {
    let (mut w, root, _pdf) = window("prove-end");
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    d.folder = "Sub".into();
    // cancelled in the list of tasks: back to the dialog, nothing is imported
    d.proving = Some(Busy::default().spawn(IMPORT_PROVE, "x", || -> Option<Held> { None }, || {}).unwrap());
    wait("the cancelled job", || {
        assert!(!d.poll_proof());
        d.proving.is_none()
    });
    assert!(d.error.is_some() && d.proved.is_none(), "{:?}", d.error);
    assert_eq!(media_entries(&root), 1, "nothing is imported");
    d.error = None;
    // crashed: no failure of the look makes the import fail, it writes its own file
    d.proving = Some(Busy::default().spawn(IMPORT_PROVE, "x", || -> Option<Held> { panic!("boom") }, || {}).unwrap());
    wait("the crashed job", || d.poll_proof());
    assert!(d.error.is_none());
    // the break: in `poll_proof` answer the crash like the cancel: the import does not go on
    assert!(w.app.import_action(&mut d, ImportAction::Import), "the import is done");
    assert_eq!(media_entries(&root), 2, "an own copy was written in the dated folder");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("Saved 1 file to the media folder")), "{:?}", w.app.toasts);
}

// spec: IMP-101
#[test]
fn imp_101_files_that_changed_after_the_look_are_written_and_not_linked() {
    for change_the_vaults_file in [true, false] {
        let (mut w, root, pdf) = window(&format!("prove-changed-{change_the_vaults_file}"));
        let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
        d.folder = "Sub".into();
        assert!(d.start_proof(root.clone()), "the job runs");
        wait("the look", || d.poll_proof());
        assert!(d.proved.is_some());
        if change_the_vaults_file {
            // another program put other bytes of the same size in the old file's place, with an old time
            std::fs::write(root.join(OLD), bytes(5)).unwrap();
            let f = std::fs::File::options().write(true).open(root.join(OLD)).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap();
        } else {
            // the file to import was changed
            std::fs::write(&pdf, bytes(7)).unwrap();
        }
        hooks::reset();
        // the break: in `Held::link` skip the comparison of the stamp: the changed file is linked
        assert!(w.app.import_action(&mut d, ImportAction::Import));
        assert_eq!(media_entries(&root), 2, "the import wrote its own file (the vault's file changed: {change_the_vaults_file})");
        assert_eq!(hooks::read_so_far(), (0, 0));
    }
}

// spec: IMP-101, SYNC-151
#[test]
fn imp_101_a_proof_is_not_kept_over_a_busy_lock_and_the_next_press_reads_again() {
    let (mut w, root, _pdf) = window("prove-busy");
    let Some(Modal::Import(mut d)) = w.app.modal.take() else { panic!("no dialog") };
    d.folder = "Sub".into();
    assert!(d.start_proof(root.clone()), "the job runs");
    wait("the look", || d.poll_proof());
    let held = w.app.sync.tree.try_hold().expect("free");
    assert!(!w.app.import_action(&mut d, ImportAction::Import), "the dialog stays open");
    // the break: in `import_action` leave `d.proved` where it is until the import takes it: the old proof is still there
    assert!(d.proved.is_none(), "what was read before the wait is read again");
    drop(held);
    assert!(!w.app.import_action(&mut d, ImportAction::Import), "a job again");
    assert!(d.proving.is_some());
    w.app.modal = Some(Modal::Import(d));
    w.until("the import", |a| a.modal.is_none());
    assert_eq!(media_entries(&root), 1, "the old file is linked");
}
