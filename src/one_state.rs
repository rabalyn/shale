//! What is read from a vault to be sent or written elsewhere is **one state** of it (DATA-040): never the middle of a sync, a restore, a move of
//! folders or an import. No lock is held while reading, so a save never waits for an export or a publish. The reader notes how often a holder of the lock
//! on the files may have changed them ([`TreeLock::changes`]), reads, and then proves that the count is the same; if not, it reads again, a few times.
//! Both ends wait until nobody holds the lock. The person's own saves do not count ([`crate::git::TreeGuard::own_save`]).
//!
//! A command that runs in a process of its own cannot see the holders of a window: it also looks at both ends that no other process has the vault for
//! itself (a sync, an import; CLI-013) and that no file changed in between.

use crate::git::{TreeGuard, TreeLock};
use crate::vault_lock::VaultLock;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The cache file of the personal-data check in `.shale/`, which a reading itself writes: it says nothing about the files read.
pub(crate) const SCAN_CACHE_FILE: &str = "personal-scan.json";
/// How often a reading is tried before it gives up.
const TRIES: usize = 3;
/// How long one end of a reading waits for the files.
const WAIT: Duration = Duration::from_secs(60);

/// Where the reader runs.
#[derive(Clone, Copy)]
pub enum Side<'a> {
    /// In the process of the window: every holder is seen on its lock.
    Window,
    /// In a process of its own, with the data folder of this computer.
    Command(&'a Path),
}

/// What a reading that did not come to one state says.
pub fn busy_words() -> String {
    crate::i18n::tr("read-busy")
}

/// What was noted before a reading.
pub struct Mark {
    root: PathBuf,
    data_dir: Option<PathBuf>,
    lock: TreeLock,
    changes: u64,
    files: u64,
}

impl Mark {
    /// Waits until nobody changes the files and notes where they stand. `Err`: they stay busy, or `stop` said so.
    pub fn take(root: &Path, side: Side, stop: &dyn Fn() -> bool, waiting: &dyn Fn()) -> Result<Mark, String> {
        let root = crate::known_vaults::canonical(root);
        let lock = TreeLock::for_vault(&root);
        let data_dir = match side {
            Side::Window => None,
            Side::Command(dir) => Some(dir.to_path_buf()),
        };
        let mut mark = Mark { root, data_dir, lock, changes: 0, files: 0 };
        mark.changes = mark.free(stop, waiting)?;
        if mark.data_dir.is_some() {
            mark.files = stamp(&mark.root);
        }
        Ok(mark)
    }

    /// [`Mark::take`] for the window's own thread, which must not wait: `Err` when the files are busy right now.
    pub fn now(root: &Path) -> Result<Mark, String> {
        let root = crate::known_vaults::canonical(root);
        let lock = TreeLock::for_vault(&root);
        let guard = lock.try_hold().ok_or_else(busy_words)?;
        let changes = seen(&root, &lock, guard)?;
        Ok(Mark { root, data_dir: None, lock, changes, files: 0 })
    }

    #[cfg(test)]
    pub(crate) fn reading(&self, at: crate::git::Reading) {
        self.lock.reading(at);
    }

    /// Whether what was read since the mark is one state: nobody changed files meanwhile and nobody is about to have. Waits for a holder to end.
    pub fn holds(&self, stop: &dyn Fn() -> bool, waiting: &dyn Fn()) -> Result<bool, String> {
        let changes = self.free(stop, waiting)?;
        Ok(changes == self.changes && (self.data_dir.is_none() || stamp(&self.root) == self.files))
    }

    /// Wait until nobody has the files, and say how often they may have changed so far. Nothing is held when this returns.
    fn free(&self, stop: &dyn Fn() -> bool, waiting: &dyn Fn()) -> Result<u64, String> {
        #[cfg(test)]
        let limit = self.lock.reader_wait().unwrap_or(WAIT);
        #[cfg(not(test))]
        let limit = WAIT;
        let stopped = || if stop() { "cancelled while the files of the vault were busy: nothing was sent or written".to_string() } else { busy_words() };
        let _other = match &self.data_dir {
            None => None,
            Some(dir) => {
                let end = Instant::now() + limit;
                let told = std::cell::Cell::new(false);
                let keep = || {
                    if !told.replace(true) {
                        waiting();
                    }
                    !stop() && Instant::now() < end
                };
                Some(VaultLock::acquire(dir, &self.root, true, Some(&keep)).map_err(|e| format!("the lock of the vault could not be taken: {e}"))?.ok_or_else(stopped)?)
            }
        };
        let guard = match self.lock.try_hold() {
            Some(guard) => guard,
            None => {
                waiting();
                self.lock.hold_for_until(limit, stop).ok_or_else(stopped)?
            }
        };
        seen(&self.root, &self.lock, guard)
    }
}

/// What every reading does with the files in hand, at both ends: how often they may have changed so far.
// Every start and end of a reading, and `Mark::now`, comes through here.
fn seen(root: &Path, lock: &TreeLock, held: TreeGuard) -> Result<u64, String> {
    held.own_save();
    refuse_pending_put_back(root)?;
    Ok(lock.changes())
}

/// Refuses while a pull of the sync has not finished: the files are as the pull left them, some may be missing, until a sync puts them right
/// (SYNC-200). Only looks for the note in the git folder of the vault (a linked worktree has its own, which is where `git rev-parse --git-path`
/// puts it): no git runs and nothing is written. A repository above the vault is not the vault's (the sync does not use it).
pub fn refuse_pending_put_back(root: &Path) -> Result<(), String> {
    let Some(git_dir) = crate::git::known::git_dir(root) else { return Ok(()) };
    // a note that cannot be looked at counts as there
    let there = |note: &str| !matches!(git_dir.join(note).try_exists(), Ok(false));
    if there(crate::git::MERGE_NOTE) || there(crate::git::REBASE_NOTE) {
        return Err(crate::i18n::tr("pull-pending"));
    }
    Ok(())
}

/// [`read`] for the window's own thread, which must not wait: `read` runs with the files in hand, so nothing replaces them meanwhile. `Err` when they are
/// busy right now or a pull has not finished (DATA-041).
pub fn at_once<T, E: From<String>>(root: &Path, read: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let root = crate::known_vaults::canonical(root);
    let lock = TreeLock::for_vault(&root);
    let held = lock.try_hold().ok_or_else(busy_words)?;
    // nothing is changed: no other reading has to start again for it
    held.own_save();
    refuse_pending_put_back(&root)?;
    read()
}

/// Run `read` until what it read is one state of the vault; an error of `read` counts only when the state held. `waiting` is told when the files are
/// busy. Whatever `read` writes outside the vault must be redone by a later run of it: nothing leaves the computer before this returns.
pub fn read<T, E: From<String>>(root: &Path, side: Side, stop: &dyn Fn() -> bool, waiting: &dyn Fn(), mut read: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    for _ in 0..TRIES {
        let mark = Mark::take(root, side, stop, waiting)?;
        #[cfg(test)]
        mark.lock.reading(crate::git::Reading::Begins);
        let got = read();
        #[cfg(test)]
        mark.lock.reading(crate::git::Reading::Ends);
        if mark.holds(stop, waiting)? {
            return got;
        }
    }
    Err(busy_words().into())
}

/// The names, sizes and times of the files below `root`, but git's own and the trash, as one number.
fn stamp(root: &Path) -> u64 {
    let mut sum = 0u64;
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name == ".git" || name == ".trash" {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let path = entry.path();
            // what the personal data check remembers about the files is written by the reading itself (SITE-099), and what this device knows of
            // the people and groups is written by a window beside a command (PPL-048): neither is read, so neither is a change of the vault
            if [SCAN_CACHE_FILE, crate::device_local::GROUPS_SEEN_FILE].iter().any(|f| path.ends_with(Path::new(".shale").join(f))) {
                continue;
            }
            let mut h = DefaultHasher::new();
            if meta.is_dir() {
                // a folder's time also moves for a file written beside and renamed: its files are compared themselves
                folders.push(path.clone());
                path.hash(&mut h);
            } else {
                (path, meta.len(), meta.modified().ok()).hash(&mut h);
            }
            sum = sum.wrapping_add(h.finish());
        }
    }
    sum
}

/// A holder that comes in the middle of the first reading of the vault at `root`: it takes `file` away under the lock when the reading begins and puts it
/// back before the reading is proven, as a sync or a restore replaces files. What this returns counts the readings.
#[cfg(test)]
pub(crate) fn holder_in_the_middle(root: &Path, file: &str) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let root = crate::known_vaults::canonical(root);
    let (lock, path, reads) = (TreeLock::for_vault(&root), root.join(file), std::sync::Arc::new(AtomicUsize::new(0)));
    let bytes = std::fs::read(&path).expect("the file the holder replaces");
    let (count, own) = (reads.clone(), lock.clone());
    lock.on_reading(move |at| match at {
        crate::git::Reading::Begins => {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                let _held = own.hold();
                std::fs::remove_file(&path).unwrap();
            }
        }
        crate::git::Reading::Ends => {
            if count.load(Ordering::SeqCst) == 1 {
                let _held = own.hold();
                std::fs::write(&path, &bytes).unwrap();
            }
        }
    });
    reads
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::Reading;
    use std::sync::atomic::Ordering;
    use test_dir::TestDir;

    fn vault(tag: &str) -> TestDir {
        let d = TestDir::new(tag);
        std::fs::write(d.join("A.md"), "a\n").unwrap();
        d
    }

    fn lock(d: &TestDir) -> TreeLock {
        TreeLock::for_vault(&crate::known_vaults::canonical(d))
    }

    /// Reads whether `A.md` is there, and counts the readings.
    fn there(d: &TestDir, side: Side, stop: bool) -> (Result<bool, String>, usize) {
        let mut reads = 0;
        let got = read::<_, String>(d, side, &|| stop, &|| {}, || {
            reads += 1;
            Ok(d.join("A.md").exists())
        });
        (got, reads)
    }

    fn there_in(dir: &Path, side: Side) -> (Result<bool, String>, usize) {
        let mut reads = 0;
        let got = read::<_, String>(dir, side, &|| false, &|| {}, || {
            reads += 1;
            Ok(dir.join("A.md").exists())
        });
        (got, reads)
    }

    // spec: DATA-040, PPL-048
    #[test]
    fn data_040_the_two_files_that_say_nothing_about_the_vault_do_not_change_its_stamp() {
        let d = vault("one-state-own-files");
        std::fs::create_dir(d.join(".shale")).unwrap();
        let before = stamp(&d);
        for name in [SCAN_CACHE_FILE, crate::device_local::GROUPS_SEEN_FILE] {
            std::fs::write(d.join(".shale").join(name), "{}").unwrap();
            assert_eq!(stamp(&d), before, "{name}");
        }
        std::fs::write(d.join(".shale").join("settings.json"), "{}").unwrap();
        assert_ne!(stamp(&d), before);
    }

    // spec: DATA-040
    #[test]
    fn data_040_what_is_read_while_a_holder_replaces_files_is_read_again() {
        let d = vault("one-state-again");
        let count = holder_in_the_middle(&d, "A.md");
        assert_eq!(there(&d, Side::Window, false), (Ok(true), 2));
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    // spec: DATA-040
    #[test]
    fn data_040_a_save_of_the_open_texts_goes_through_during_a_reading_and_costs_nothing() {
        let d = vault("one-state-save");
        let tree = lock(&d);
        let mut reads = 0;
        read::<_, String>(&d, Side::Window, &|| false, &|| {}, || {
            reads += 1;
            // the break: hold the lock while reading, and the save does not get it
            let held = tree.try_hold().ok_or("a reading holds no lock")?;
            held.own_save();
            std::fs::write(d.join("A.md"), "typed\n").map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(reads, 1);
    }

    // spec: DATA-040
    #[test]
    fn data_040_while_the_files_stay_busy_nothing_is_read_and_cancel_ends_the_wait() {
        let d = vault("one-state-busy");
        let tree = lock(&d);
        tree.set_reader_wait(Duration::from_millis(20));
        let held = tree.try_hold().unwrap();
        assert_eq!(there(&d, Side::Window, false), (Err(busy_words()), 0));
        let (got, reads) = there(&d, Side::Window, true);
        assert!(got.unwrap_err().starts_with("cancelled while"));
        assert_eq!(reads, 0);
        assert_eq!(Mark::now(&d).err(), Some(busy_words()));
        drop(held);
        assert_eq!(there(&d, Side::Window, false), (Ok(true), 1));
    }

    // spec: DATA-040
    #[test]
    fn data_040_files_that_change_during_every_reading_end_it_after_a_few_tries() {
        let d = vault("one-state-tries");
        let tree = lock(&d);
        let own = tree.clone();
        tree.on_reading(move |at| {
            if at == Reading::Ends {
                drop(own.hold());
            }
        });
        assert_eq!(there(&d, Side::Window, false), (Err(busy_words()), TRIES));
    }

    // spec: DATA-040, CLI-013
    #[test]
    fn data_040_a_command_of_its_own_sees_a_change_of_another_process_and_waits_for_its_lock() {
        let d = vault("one-state-command");
        let data = TestDir::new("one-state-command-data");
        let mut reads = 0;
        // no lock of this process tells of it: another process wrote
        read::<_, String>(&d, Side::Command(&data), &|| false, &|| {}, || {
            reads += 1;
            if reads == 1 {
                std::fs::write(d.join("B.md"), "from elsewhere\n").map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(reads, 2);
        // held in a variable: the lock of a vault lives only as long as somebody holds it
        let tree = lock(&d);
        tree.set_reader_wait(Duration::from_millis(20));
        let root = crate::known_vaults::canonical(&d);
        let _sync = VaultLock::acquire(&data, &root, false, None).unwrap().unwrap();
        assert_eq!(there(&d, Side::Command(&data), false), (Err(busy_words()), 0));
    }

    // spec: DATA-040, SYNC-200
    #[test]
    fn data_040_a_pending_put_back_in_the_git_folder_of_a_linked_worktree_refuses_at_once() {
        let d = vault("one-state-worktree");
        let (main, linked) = (d.join("main"), d.join("linked"));
        std::fs::create_dir_all(&main).unwrap();
        // git itself, without Shale's sandbox: under it a git folder outside the vault cannot be reached
        let env = crate::site_export::publish::publish_tests::hermetic(false).env;
        let run = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).envs(env.iter().cloned()).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        run(&main, &["init", "--quiet"]);
        run(&main, &["-c", "user.name=t", "-c", "user.email=t@localhost", "commit", "--quiet", "--allow-empty", "-m", "start"]);
        run(&main, &["worktree", "add", "--quiet", "-b", "other", "../linked"]);
        std::fs::write(linked.join("A.md"), "a\n").unwrap();
        for note in [crate::git::MERGE_NOTE, crate::git::REBASE_NOTE] {
            // where git itself puts the note of a worktree
            let path = linked.join(run(&linked, &["rev-parse", "--git-path", note]));
            std::fs::write(&path, "{}").unwrap();
            let (got, reads) = there_in(&linked, Side::Window);
            assert_eq!((got, reads), (Err(crate::i18n::tr("pull-pending")), 0), "{note}");
            assert_eq!(Mark::now(&linked).err(), Some(crate::i18n::tr("pull-pending")));
            // the other worktree of the repository is not touched by it
            assert_eq!(refuse_pending_put_back(&main), Ok(()));
            std::fs::remove_file(path).unwrap();
            assert_eq!(there_in(&linked, Side::Window), (Ok(true), 1));
        }
    }
}
