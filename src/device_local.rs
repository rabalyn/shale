//! Device-local state of a vault in a folder another app syncs (NET-016, rabalyn/shale#476).
//!
//! `state.json` (open tabs, panes) and the undo histories belong to one computer. In a vault that
//! a cloud client or a network share carries, two computers would overwrite each other's copy and
//! leave `*.sync-conflict-*` files behind. So for such a vault they live outside it, in
//! `<data folder>/shale/vaults/<vault id>/`, and everything else of `.shale/` (the settings, the
//! tag words) stays in the vault and travels. [`local_dir`] says where the files are for a vault;
//! a vault that is not detected as synced keeps them in `<vault>/.shale/` as before.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Where the local state of the vaults that were placed outside is.
static OUTSIDE: Mutex<Option<HashMap<PathBuf, PathBuf>>> = Mutex::new(None);

/// The prefix of the temporary files of a save (NET-001).
const TMP_PREFIX: &str = shale_fsio::TMP_PREFIX;
/// The part of a Syncthing conflict copy's name between the file's name and its extension.
const CONFLICT: &str = ".sync-conflict-";
/// The file in the outside folder that says the files of the vault were moved out.
const MIGRATED: &str = ".migrated";
/// A temporary file younger than this may belong to a save that is still running.
const STALE: Duration = Duration::from_secs(24 * 3600);

/// The folder that holds `state.json` and `undo/` of the vault at `root`.
pub fn local_dir(root: &Path) -> PathBuf {
    let map = OUTSIDE.lock().unwrap_or_else(|e| e.into_inner());
    map.as_ref().and_then(|m| m.get(root)).cloned().unwrap_or_else(|| root.join(".shale"))
}

/// `path` for a file of the local folder ([`local_dir`]) of the vault at `root`, checked for links when that folder is
/// in the vault (`.shale/`): an error when it, or a folder of it below `root`, is a link, so a write never leaves the
/// vault (SEC-047). A local folder outside the vault is Shale's own and is not looked at.
pub fn write_path(root: &Path, path: &Path) -> std::io::Result<PathBuf> {
    if path.starts_with(root) {
        crate::vault::write_path(root, path)
    } else {
        Ok(path.to_path_buf())
    }
}

fn register(root: &Path, dir: Option<PathBuf>) {
    let mut map = OUTSIDE.lock().unwrap_or_else(|e| e.into_inner());
    let map = map.get_or_insert_with(HashMap::new);
    match dir {
        Some(d) => map.insert(root.to_path_buf(), d),
        None => map.remove(root),
    };
}

/// `<data folder>/shale/vaults`: the parent of the folders of the vaults placed outside.
pub fn default_base() -> PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("vaults")
}

/// Decide where the local state of the vault at `root` lives, before it is loaded. A vault
/// found synced (`synced`) gets an ID (`.shale/history-id`, SYNC-031) and its state goes to
/// `<base>/<id>/`; what an earlier version left in the vault is moved there. Anything that fails
/// leaves the state in the vault and is returned as a message.
pub fn place(tree: Option<&crate::git::TreeGuard>, root: &Path, synced: bool, base: &Path) -> Option<String> {
    if !synced {
        register(root, None);
        return None;
    }
    // the ID and the first move of the state files are writes in the vault: only under its lock
    const BUSY: &str = "the files of the vault are busy; this is done when it is opened again";
    let ensured = match (crate::git::history::vault_id(root), tree) {
        (Some(i), _) => Ok(i),
        (None, Some(tree)) => crate::git::history::ensure_vault_id_held(tree, root),
        (None, None) => Err(BUSY.to_string()),
    };
    let id = match ensured {
        Ok(i) => i,
        Err(e) => {
            register(root, None);
            return Some(format!("Could not keep this vault's local state outside the synced folder: {e}"));
        }
    };
    let dir = base.join(id);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        register(root, None);
        return Some(format!("Could not make {}: {e}", dir.display()));
    }
    // only the first placement on this device moves: later, a state.json in the vault belongs to another device
    let marker = dir.join(MIGRATED);
    if !marker.exists() && tree.is_none() {
        // the state is still in the vault, and it is read from there until it is moved
        register(root, None);
        return Some(format!("Could not keep this vault's local state outside the synced folder: {BUSY}"));
    }
    let moved = match tree {
        Some(tree) if !marker.exists() => migrate(tree, root, &dir).and_then(|()| crate::fsutil::write_atomic_follow(&marker, b"").map_err(|e| format!("could not write {}: {e}", marker.display()))),
        _ => Ok(()),
    };
    register(root, Some(dir));
    moved.err()
}

/// The record of the contact groups (PPL-048), a file of this folder.
pub const GROUPS_SEEN_FILE: &str = "groups-seen.json";

/// Move `state.json`, `state-private.json`, the record of the contact groups and the undo histories from `from` (`<vault>/.shale`) to `to`. A file that
/// `to` has already stays, and the copy in the vault is dropped; nothing else is touched.
fn migrate(tree: &crate::git::TreeGuard, root: &Path, to: &Path) -> Result<(), String> {
    tree.covers(root).map_err(|e| e.to_string())?;
    let from = &root.join(".shale");
    let mut first_error = None;
    let mut one = |src: &Path, dst: &Path| {
        let r = if dst.exists() { Ok(()) } else { crate::fsutil::read(src).and_then(|b| crate::fsutil::write_atomic_follow(dst, &b)) };
        if let Err(e) = r.and_then(|()| std::fs::remove_file(src)) {
            first_error.get_or_insert_with(|| format!("could not move {}: {e}", src.display()));
        }
    };
    for name in [crate::vault_state::STATE_FILE, crate::vault_state::PRIVATE_STATE_FILE] {
        let state = from.join(name);
        if state.is_file() {
            one(&state, &to.join(name));
        }
    }
    let seen = from.join(GROUPS_SEEN_FILE);
    if seen.is_file() {
        one(&seen, &to.join(GROUPS_SEEN_FILE));
    }
    if let Ok(rd) = std::fs::read_dir(from.join("undo")) {
        for e in rd.flatten() {
            if e.file_type().is_ok_and(|t| t.is_file()) {
                one(&e.path(), &to.join("undo").join(e.file_name()));
            }
        }
        let _ = std::fs::remove_dir(from.join("undo"));
    }
    first_error.map_or(Ok(()), Err)
}

/// What the sweep removed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Swept {
    /// stale `.shale-tmp-*` files of a crashed save
    pub temp: usize,
    /// conflict copies of the device-local files
    pub conflicts: usize,
    /// files and folders given back their name after a crash in the middle of a rename that only changed the letter case (DATA-013)
    pub renames: usize,
    /// what the person has to be told: an interrupted save whose text was kept as a conflict copy (DATA-022)
    pub told: Vec<String>,
    /// hidden names that are too young (a rename or save of another Shale may be running), or the tree lock was busy: look again later
    pub again: bool,
}

/// When the current vault's sweep should look again at names that were too young. Each vault load gets
/// a fresh retry so a worker finishing after the vault switch cannot schedule a sweep of the new vault.
#[derive(Clone, Default)]
pub(crate) struct SweepRetry(Arc<Mutex<Option<Instant>>>);

/// What the window does about a sweep that wanted to look again.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Due {
    /// nothing is waiting
    Nothing,
    /// not yet: wake the window after this long
    Wait(Duration),
    /// now: run the sweep again (the call took the schedule away)
    Now,
}

impl SweepRetry {
    /// Ask for another sweep. Follow-up requests keep the earliest deadline.
    pub(crate) fn schedule(&self, at: Instant) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none_or(|s| s > at) {
            *slot = Some(at);
        }
    }

    /// Asked by the window in each frame.
    pub(crate) fn due(&self, now: Instant) -> Due {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match *slot {
            None => Due::Nothing,
            Some(at) if at <= now => {
                *slot = None;
                Due::Now
            }
            Some(at) => Due::Wait(at - now),
        }
    }
}

/// What the sweep has to tell the person (an interrupted save whose text is kept as a conflict copy), until the window takes it.
static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What was told once since the program started (a folder that cannot be read, DATA-021).
static TOLD_ONCE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Tell the person `message` once per program run (the same text again is not told).
pub fn tell_once(message: String) {
    let mut seen = TOLD_ONCE.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&message) {
        seen.push(message.clone());
        drop(seen);
        tell(vec![message]);
    }
}

/// Keep what the sweep has to tell the person for [`take_notices`] and wake the window.
pub fn tell(messages: Vec<String>) {
    if !messages.is_empty() {
        TOLD.lock().unwrap_or_else(|e| e.into_inner()).extend(messages);
        crate::jobs::wake_window();
    }
}

/// The vaults the person was told about a sync gap, and which gaps (DATA-025).
static GAPS_TOLD: Mutex<Vec<(PathBuf, shale_fsio::Durability)>> = Mutex::new(Vec::new());

/// What the file system of the vault `root` could not promise since the program started (`shale_fsio::durability_gaps`, DATA-025), as a
/// notice, **once per vault** (and again when another kind of gap shows up). `None` when there is no gap or the person was told.
pub fn durability_notice(root: &Path) -> Option<String> {
    let gaps = shale_fsio::durability_gaps_in(root);
    if gaps == shale_fsio::Durability::default() {
        return None;
    }
    let mut told = GAPS_TOLD.lock().unwrap_or_else(|e| e.into_inner());
    if told.iter().any(|(r, g)| r == root && *g == gaps) {
        return None;
    }
    told.retain(|(r, _)| r != root);
    told.push((root.to_path_buf(), gaps));
    let what = match (gaps.file_sync_unsupported, gaps.folder_sync_gap) {
        (true, true) => "write a file or a folder to disk for sure",
        (true, false) => "write a file to disk for sure",
        _ => "write a folder to disk for sure",
    };
    Some(format!("The file system of this vault cannot be told to {what}. Your saves are whole, but after a power cut or a crash of the computer the last ones may be missing."))
}

/// What the sweep has told since the last call: shown by the window as notices.
pub fn take_notices() -> Vec<String> {
    std::mem::take(&mut *TOLD.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Remove what crashes and sync clients left (NET-016), best effort. Only these are touched:
/// - a `.shale-tmp-*` file (NET-001) anywhere in the vault (`.git` excepted) that is older than a
///   day at `now`;
/// - a `*.sync-conflict-*` copy of `state.json` or `state-private.json`, and any conflict copy in the undo folder, in the
///   local state folder of the vault (in `.shale/` or outside, see [`local_dir`]).
///
/// A file or folder that a crash left under a hidden `.shale-case-*` name (a rename that only changed the letter case) gets its old name
/// back, and a `.shale-swap-*` file (what an exchange of the checked save put aside) is never touched: both may be the person's only copy.
///
/// Notes are never touched, and neither is a conflict copy of the settings or of the tag words:
/// those hold the other device's change.
///
/// What changes notes (the hidden names, `vault::settle_hidden`) runs under the tree lock `tree`, so it never lands in the middle of a merge or
/// a checkout of the sync; when the lock is busy, or a name is too young, `again` says to look once more later.
pub fn sweep(root: &Path, now: SystemTime, tree: &crate::git::TreeLock) -> Swept {
    let mut out = Swept::default();
    // the walk takes no lock (a large vault must not keep the saves waiting); what it found is removed under the hold below
    let mut leftovers = Vec::new();
    old_temp_files(root, now, &mut leftovers);
    match tree.try_hold() {
        Some(held) => {
            let s = crate::vault::settle_hidden(&held, root, now);
            out.renames = s.renames;
            out.told = s.told;
            out.told.extend(s.stuck.iter().map(|p| format!("“{}” is left under a hidden name and could not be given back. The sync of this vault stops until it is.", p.display())));
            out.again = s.young || s.young_swaps;
            out.temp += leftovers.iter().filter(|p| std::fs::remove_file(p).is_ok()).count();
            let local = local_dir(root);
            let mut dirs = vec![root.join(".shale")];
            if local != dirs[0] {
                dirs.push(local);
            }
            for dir in dirs {
                remove_conflicts(&dir, |stem| stem == "state" || stem == "state-private", &mut out);
                remove_conflicts(&dir.join("undo"), |_| true, &mut out);
            }
        }
        None => out.again = true,
    }
    out
}

fn old_temp_files(dir: &Path, now: SystemTime, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(t) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if t.is_dir() {
            if name != ".git" {
                old_temp_files(&e.path(), now, out);
            }
        } else if t.is_file() && name.starts_with(TMP_PREFIX) {
            let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|m| now.duration_since(m).is_ok_and(|age| age >= STALE));
            if old {
                out.push(e.path());
            }
        }
    }
}

/// Remove `<stem>.sync-conflict-…` files of `dir` whose stem `wanted` accepts.
fn remove_conflicts(dir: &Path, wanted: impl Fn(&str) -> bool, out: &mut Swept) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some((stem, _)) = name.split_once(CONFLICT) else { continue };
        if e.file_type().is_ok_and(|t| t.is_file()) && wanted(stem) && std::fs::remove_file(e.path()).is_ok() {
            out.conflicts += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DATA-013, DATA-022
    #[test]
    fn data_013_a_sweep_retry_belongs_to_the_open_vault() {
        let mut retry = SweepRetry::default();
        let worker = retry.clone();
        let now = Instant::now();
        let later = Duration::from_secs(30);
        worker.schedule(now + later);
        worker.schedule(now + 2 * later);
        assert_eq!(retry.due(now), Due::Wait(later));
        assert_eq!(retry.due(now + later), Due::Now);
        assert_eq!(retry.due(now + later), Due::Nothing);

        retry = SweepRetry::default();
        worker.schedule(now + later);
        assert_eq!(retry.due(now + later), Due::Nothing);
    }
    use crate::vault_state::{NothingPrivate, VaultData};

    fn tmp(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("devlocal-{tag}"))
    }

    fn put(p: &Path, body: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    fn set_age(p: &Path, age: Duration) {
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
    }

    // spec: NET-016, DATA-013, DATA-022
    #[test]
    fn data_013_the_sweep_gives_a_stranded_case_rename_its_name_back_and_settles_an_old_swap_file_instead_of_deleting_it() {
        let root = tmp("stranded");
        let stranded = root.join(format!("sub/{}1-2-0-plan.md", shale_fsio::CASE_PREFIX));
        // the file it belonged to is gone: its text is kept as a conflict copy, and the person is told
        let swapped = root.join(format!("sub/{}1-3-0-{:016x}-gone.md", shale_fsio::SWAP_PREFIX, 0));
        put(&stranded, "my plan");
        put(&swapped, "theirs");
        // a young one may belong to a save that is running right now
        let young = root.join(format!("sub/{}1-4-{}-{:016x}-new.md", shale_fsio::SWAP_PREFIX, std::time::UNIX_EPOCH.elapsed().unwrap().as_secs(), 0));
        put(&young, "running");
        let swept = sweep(&root, SystemTime::now(), &crate::git::TreeLock::default());
        assert_eq!((swept.temp, swept.renames), (0, 1));
        assert_eq!(std::fs::read_to_string(root.join("sub/plan.md")).unwrap(), "my plan");
        assert!(!swapped.exists(), "settled");
        assert_eq!(swept.told.len(), 1, "{:?}", swept.told);
        let copies: Vec<_> = std::fs::read_dir(root.join("sub")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("gone (conflict ")).collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(std::fs::read_to_string(root.join("sub").join(&copies[0])).unwrap(), "theirs");
        assert_eq!(std::fs::read_to_string(&young).unwrap(), "running", "a young swap file is left alone");
    }

    // spec: DATA-025
    #[test]
    fn data_025_a_sync_gap_is_told_once_and_only_for_the_vault_that_has_it() {
        use shale_fsio::fault::{self, Fault, Step};
        let (one, two, elsewhere) = (tmp("gap-one"), tmp("gap-two"), tmp("gap-settings"));
        // a gap of another folder (the settings folder, another vault) is nobody's here
        let armed = fault::arm(Step::SyncFile, 0, Fault::Unsupported);
        shale_fsio::write_atomic(&elsewhere.join("settings.json"), b"x").unwrap();
        drop(armed);
        assert_eq!(durability_notice(&one), None);
        let armed = fault::arm(Step::SyncFile, 0, Fault::Unsupported);
        shale_fsio::write_atomic(&one.join("a.md"), b"x").unwrap();
        drop(armed);
        let first = durability_notice(&one).expect("told");
        assert!(first.contains("write a file"), "{first}");
        assert_eq!(durability_notice(&one), None, "once per vault");
        assert_eq!(durability_notice(&two), None, "the other vault has no gap");
    }

    // spec: DATA-013, DATA-022, SYNC-163
    #[test]
    fn data_013_the_sweep_waits_for_the_tree_lock_and_for_young_names_and_says_so() {
        let root = tmp("again");
        let young = root.join(format!("{}1-2-{}-plan.md", shale_fsio::CASE_PREFIX, std::time::UNIX_EPOCH.elapsed().unwrap().as_secs()));
        put(&young, "n");
        let tree = crate::git::TreeLock::default();
        // young: left alone, look again
        let s = sweep(&root, SystemTime::now(), &tree);
        assert!(s.again && young.exists(), "{s:?}");
        // the lock is held by a merge: nothing is touched, look again
        let old = root.join(format!("{}1-3-0-old.md", shale_fsio::CASE_PREFIX));
        put(&old, "o");
        // and a conflict copy of the state (spec: SYNC-163)
        let conflict = root.join(".shale").join("state.sync-conflict-1.json");
        put(&conflict, "c");
        let held = tree.try_hold().unwrap();
        let s = sweep(&root, SystemTime::now(), &tree);
        assert!(s.again && old.exists() && s.renames == 0, "{s:?}");
        assert!(conflict.exists() && s.conflicts == 0, "{s:?}");
        drop(held);
        let s = sweep(&root, SystemTime::now() + Duration::from_secs(600), &tree);
        assert!(!s.again && root.join("old.md").exists() && root.join("plan.md").exists(), "{s:?}");
    }

    // spec: NET-016
    #[test]
    fn a_vault_that_is_not_synced_keeps_its_state_in_the_vault() {
        let (root, base) = (tmp("plain-v"), tmp("plain-b"));
        assert_eq!(place(Some(crate::git::TreeGuard::shared_test()), &root, false, &base), None);
        assert_eq!(local_dir(&root), root.join(".shale"));
        assert!(std::fs::read_dir(&base).unwrap().next().is_none(), "nothing is made outside");
        assert!(!root.join(".shale").exists(), "and nothing in the vault");
    }

    // spec: NET-016
    #[test]
    fn a_synced_vault_keeps_state_and_undo_outside_under_its_id_and_the_settings_stay() {
        let (root, base) = (tmp("synced-v"), tmp("synced-b"));
        assert_eq!(place(Some(crate::git::TreeGuard::shared_test()), &root, true, &base), None);
        let id = crate::git::history::vault_id(&root).expect("the vault got an ID");
        assert_eq!(local_dir(&root), base.join(&id));
        assert_eq!(VaultData::state_path(&root), base.join(&id).join("state.json"));
        let (mut d, problems) = VaultData::load(&root);
        assert!(problems.is_empty());
        d.state.recent_tags = vec!["t".into()];
        d.settings.people_dir = "People".into();
        d.save_state_checked(&NothingPrivate).unwrap();
        d.save().unwrap();
        assert!(base.join(&id).join("state.json").is_file());
        assert!(!root.join(".shale").join("state.json").exists(), "the state is not in the vault");
        assert!(root.join(".shale").join("settings.json").is_file(), "the settings travel with the vault");
        // a second open finds the same ID and the same folder
        assert_eq!(place(Some(crate::git::TreeGuard::shared_test()), &root, true, &base), None);
        assert_eq!(local_dir(&root), base.join(&id));
        assert_eq!(VaultData::load(&root).0.state.recent_tags, ["t"]);
    }

    // spec: NET-016
    #[test]
    fn the_state_and_undo_files_an_earlier_version_left_in_the_vault_move_out() {
        let (root, base) = (tmp("migrate-v"), tmp("migrate-b"));
        put(&root.join(".shale/state.json"), r#"{"version":2,"recent_tags":["old"]}"#);
        put(&root.join(".shale/undo/aaaa.json"), "u1");
        put(&root.join(".shale/undo/bbbb.json"), "u2");
        put(&root.join(".shale/settings.json"), "{}");
        put(&root.join("note.md"), "text");
        let id = crate::git::history::ensure_vault_id(&root).unwrap();
        // a file the outside folder has already wins, the one in the vault is dropped
        put(&base.join(&id).join("undo/bbbb.json"), "newer");
        assert_eq!(place(Some(crate::git::TreeGuard::shared_test()), &root, true, &base), None);
        let out = base.join(&id);
        assert!(std::fs::read_to_string(out.join("state.json")).unwrap().contains("old"));
        assert_eq!(std::fs::read_to_string(out.join("undo/aaaa.json")).unwrap(), "u1");
        assert_eq!(std::fs::read_to_string(out.join("undo/bbbb.json")).unwrap(), "newer");
        assert!(!root.join(".shale/state.json").exists());
        assert!(!root.join(".shale/undo").exists(), "the empty folder goes too");
        assert!(root.join(".shale/settings.json").is_file());
        assert_eq!(std::fs::read_to_string(root.join("note.md")).unwrap(), "text");
        assert_eq!(VaultData::load(&root).0.state.recent_tags, ["old"]);
        // later opens leave what appears in the vault alone: it belongs to another device
        put(&root.join(".shale/state.json"), r#"{"version":2,"recent_tags":["other-device"]}"#);
        put(&root.join(".shale/undo/cccc.json"), "u3");
        assert_eq!(place(Some(crate::git::TreeGuard::shared_test()), &root, true, &base), None);
        assert!(std::fs::read_to_string(root.join(".shale/state.json")).unwrap().contains("other-device"));
        assert!(root.join(".shale/undo/cccc.json").is_file());
        assert_eq!(VaultData::load(&root).0.state.recent_tags, ["old"]);
    }

    // spec: NET-016
    #[test]
    fn two_devices_with_the_same_vault_id_keep_separate_state() {
        let (a, b) = (tmp("two-a"), tmp("two-b"));
        let (base_a, base_b) = (tmp("two-base-a"), tmp("two-base-b"));
        assert_eq!(place(Some(crate::git::TreeGuard::shared_test()), &a, true, &base_a), None);
        // the ID file is synced to the other device
        put(&b.join(crate::git::history::ID_FILE), &std::fs::read_to_string(a.join(crate::git::history::ID_FILE)).unwrap());
        assert_eq!(place(Some(crate::git::TreeGuard::shared_test()), &b, true, &base_b), None);
        let (mut da, mut db) = (VaultData::load(&a).0, VaultData::load(&b).0);
        da.state.recent_tags = vec!["from-a".into()];
        db.state.recent_tags = vec!["from-b".into()];
        da.save().unwrap();
        db.save().unwrap();
        assert_eq!(VaultData::load(&a).0.state.recent_tags, ["from-a"]);
        assert_eq!(VaultData::load(&b).0.state.recent_tags, ["from-b"]);
    }

    // spec: NET-016
    #[test]
    fn a_failed_placement_keeps_the_state_in_the_vault_and_says_why() {
        let (root, base) = (tmp("fail-v"), tmp("fail-b"));
        // the base is a file, so no folder can be made in it
        put(&base.join("file"), "x");
        let msg = place(Some(crate::git::TreeGuard::shared_test()), &root, true, &base.join("file")).expect("a message");
        assert!(msg.contains("Could not make"), "{msg}");
        assert_eq!(local_dir(&root), root.join(".shale"));
        // an ID that cannot be written (the vault is a file)
        let not_a_dir = base.join("file");
        let msg = place(Some(crate::git::TreeGuard::shared_test()), &not_a_dir, true, &base).expect("a message");
        assert!(msg.contains("outside the synced folder"), "{msg}");
    }

    // spec: NET-016
    #[test]
    fn the_sweep_removes_stale_temp_files_and_conflict_copies_of_the_local_files_only() {
        let root = tmp("sweep");
        let day = Duration::from_secs(24 * 3600);
        let old_tmp = root.join("sub/.shale-tmp-1-2-3");
        let old_tmp_shale = root.join(".shale/.shale-tmp-9-9");
        let new_tmp = root.join("sub/.shale-tmp-4-5-6");
        let git_tmp = root.join(".git/.shale-tmp-1-1");
        for (p, age) in [(&old_tmp, 2 * day), (&old_tmp_shale, 3 * day), (&new_tmp, Duration::from_secs(60)), (&git_tmp, 5 * day)] {
            put(p, "x");
            set_age(p, age);
        }
        let notes = ["a.md", "sub/b.md", "sub/c.sync-conflict-20260101-000000-ABC.md", "sub/.shale-tmpfile", "sub/shale-tmp-x"];
        for n in notes {
            put(&root.join(n), "note");
            set_age(&root.join(n), 9 * day);
        }
        let gone = [".shale/state.sync-conflict-20260101-000000-ABC.json", ".shale/undo/0123.sync-conflict-20260101-000000-ABC.json"];
        let kept = [".shale/state.json", ".shale/undo/0123.json", ".shale/settings.sync-conflict-20260101-000000-ABC.json", ".shale/tag-words.sync-conflict-20260101-000000-ABC.json", ".shale/state.json.broken-2026"];
        for n in gone.iter().chain(&kept) {
            put(&root.join(n), "x");
        }
        let swept = sweep(&root, SystemTime::now(), &crate::git::TreeLock::default());
        assert_eq!(swept, Swept { temp: 2, conflicts: 2, ..Swept::default() });
        assert!(!old_tmp.exists() && !old_tmp_shale.exists());
        assert!(new_tmp.exists(), "a young temp file may belong to a running save");
        assert!(git_tmp.exists(), "nothing in .git is touched");
        for n in notes.iter().chain(&kept) {
            assert!(root.join(n).exists(), "{n} must stay");
        }
        for n in gone {
            assert!(!root.join(n).exists(), "{n} must go");
        }
        assert_eq!(sweep(&root, SystemTime::now(), &crate::git::TreeLock::default()), Swept::default());
    }

    // spec: NET-016
    #[test]
    fn the_sweep_also_cleans_the_folder_outside_the_vault() {
        let (root, base) = (tmp("sweep-out-v"), tmp("sweep-out-b"));
        assert_eq!(place(Some(crate::git::TreeGuard::shared_test()), &root, true, &base), None);
        let out = local_dir(&root);
        put(&out.join("state.sync-conflict-20260101-000000-ABC.json"), "x");
        put(&out.join("undo/1.sync-conflict-20260101-000000-ABC.json"), "x");
        put(&out.join("state.json"), "{}");
        assert_eq!(sweep(&root, SystemTime::now(), &crate::git::TreeLock::default()), Swept { temp: 0, conflicts: 2, ..Swept::default() });
        assert!(out.join("state.json").is_file());
    }
}
