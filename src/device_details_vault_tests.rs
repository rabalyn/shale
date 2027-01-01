//! The device details on the real files of a vault: the safe writes, a change from outside, a full disk, a crash, links and the trash.

use super::VaultDisk;
use crate::device_details::store::{create, load, load_fields, remove, save_fields, scan, settle, versions, write, Disk, File};
use crate::device_details::{At, Change, DetailsId, Device, FieldId, OwnField, Refusal, Sort, Value};
use crate::git::TreeGuard;
use shale_fsio::fault::{self, Fault, Step};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

const A: &str = "format = 1\nname = \"A\"\n";

fn tree() -> &'static TreeGuard {
    TreeGuard::shared_test()
}

fn id() -> DetailsId {
    DetailsId::new([7; 16])
}

fn folder(root: &Path) -> PathBuf {
    root.join(".shale").join("devices")
}

fn main_path(root: &Path) -> PathBuf {
    folder(root).join(format!("{}.toml", id().as_hex()))
}

/// A vault with one device file of the given text.
fn vault(tag: &str, content: &str) -> TestDir {
    let dir = TestDir::new(tag);
    fs::create_dir_all(folder(dir.path())).unwrap();
    fs::write(main_path(dir.path()), content).unwrap();
    dir
}

fn value(t: &str) -> Option<Value> {
    Some(Value::Text(t.to_string()))
}

fn change(field: &str, old: Option<Value>, new: Option<Value>) -> Change {
    Change { at: At { port: None, field: FieldId::parse(field).unwrap() }, old, new }
}

fn rename() -> Vec<Change> {
    vec![change("name", value("A"), value("B"))]
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

/// Every file below `.trash/` with its text.
fn trashed(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut folders = vec![root.join(".trash")];
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.path().is_dir() {
                folders.push(entry.path());
            } else {
                out.push((entry.file_name().to_string_lossy().into_owned(), read(&entry.path())));
            }
        }
    }
    out.sort();
    out
}

// spec: SHAPE-081, SHAPE-084
#[test]
fn shape_084_the_vault_makes_changes_and_lists_device_files() {
    let dir = TestDir::new("details-new");
    let root = dir.path();
    let mut disk = VaultDisk::new(root, tree());
    assert!(disk.list().unwrap().is_empty());
    create(&mut disk, &id(), &Device::from_bytes(A.as_bytes()).unwrap()).unwrap();
    assert_eq!(read(&main_path(root)), A);
    assert!(matches!(create(&mut disk, &id(), &Device::empty()), Err(Refusal::Exists)));
    assert_eq!(read(&main_path(root)), A);
    write(&mut disk, &id(), &rename()).unwrap();
    assert_eq!(read(&main_path(root)), "format = 1\nname = \"B\"\n");
    let field = OwnField { id: "k".to_string(), label: "K".to_string(), sort: Sort::Text, choices: Vec::new(), unique: false };
    save_fields(&mut disk, None, std::slice::from_ref(&field)).unwrap();
    let (fields, seen) = load_fields(&disk).unwrap();
    assert_eq!(fields, vec![field]);
    save_fields(&mut disk, seen.as_deref(), &[]).unwrap();
    assert_eq!(read(&root.join(".shale").join("device-fields.toml")), "format = 1\n");
    let index = scan(&VaultDisk::read_only(root), None).unwrap();
    assert_eq!((index.rows.len(), index.rows[0].main), (1, true));
}

// spec: SHAPE-084
#[test]
fn shape_084_without_the_lock_nothing_is_written() {
    let dir = vault("details-readonly", A);
    let root = dir.path();
    let mut disk = VaultDisk::read_only(root);
    let seen = load(&disk, &id()).unwrap().unwrap();
    let denied = |r: Result<(), Refusal>| assert!(matches!(r, Err(Refusal::Io(ErrorKind::PermissionDenied))), "{r:?}");
    denied(write(&mut disk, &id(), &rename()).map(|_| ()));
    denied(remove(&mut disk, &id(), &seen));
    denied(create(&mut disk, &DetailsId::new([8; 16]), &Device::empty()));
    assert!(disk.keep(&File::Device(id()), b"x").is_err());
    assert_eq!((read(&main_path(root)), disk.list().unwrap().len()), (A.to_string(), 1));
    assert!(!root.join(".trash").exists());
}

// spec: SHAPE-084, DATA-004
#[test]
fn shape_084_a_full_disk_loses_nothing() {
    // at a change of a file
    let dir = vault("details-full", A);
    let root = dir.path();
    let mut disk = VaultDisk::new(root, tree());
    for step in [Step::Write, Step::ShortWrite, Step::SyncFile] {
        let _armed = fault::arm(step, 0, Fault::NoSpace);
        assert!(write(&mut disk, &id(), &rename()).is_err(), "{step:?}");
        assert_eq!(read(&main_path(root)), A);
    }
    // at a new file: none, or a whole one
    let other = DetailsId::new([8; 16]);
    {
        let _armed = fault::arm(Step::ShortWrite, 0, Fault::NoSpace);
        assert!(create(&mut disk, &other, &Device::empty()).is_err());
    }
    assert!(load(&disk, &other).unwrap().is_none());
    // at the copy of the old text: nothing is rewritten
    let hand = "# mine\nname = 'A'\n";
    fs::write(main_path(root), hand).unwrap();
    {
        let _armed = fault::arm(Step::Write, 0, Fault::NoSpace);
        assert!(write(&mut disk, &id(), &rename()).is_err());
    }
    assert_eq!(read(&main_path(root)), hand);
    // and at the write after the copy was made: the old text is in both places
    {
        let _armed = fault::arm(Step::Write, 1, Fault::NoSpace);
        assert!(write(&mut disk, &id(), &rename()).is_err());
    }
    assert_eq!(read(&main_path(root)), hand);
    assert!(trashed(root).iter().any(|(_, text)| text == hand));
}

// spec: SHAPE-084, DATA-004
#[test]
fn shape_084_a_crash_in_the_middle_of_a_write_leaves_the_old_or_the_new_text() {
    let new = "format = 1\nname = \"B\"\n";
    for step in [Step::OpenTemp, Step::ShortWrite, Step::SyncFile, Step::Exchange, Step::Verify, Step::SyncDir] {
        let dir = vault("details-crash", A);
        let root = dir.path();
        {
            let _armed = fault::arm(step, 0, Fault::Crash);
            let _ = write(&mut VaultDisk::new(root, tree()), &id(), &rename());
        }
        let now = read(&main_path(root));
        assert!(now == A || now == new, "{step:?}: {now:?}");
        assert_eq!(VaultDisk::read_only(root).list().unwrap().len(), 1, "a temporary file is no device file: {step:?}");
    }
}

// spec: SHAPE-084, DATA-022
#[test]
fn shape_084_a_change_from_outside_between_read_and_write_stays() {
    let theirs = "format = 1\nname = \"A\"\nrole = \"theirs\"\n";
    let dir = vault("details-outside", A);
    let root = dir.path();
    let mut disk = VaultDisk::new(root, tree());
    let other = |path: PathBuf, text: &'static str| Fault::Run(Box::new(move || fs::write(path, text).unwrap()));
    {
        let _armed = fault::arm(Step::Exchange, 0, other(main_path(root), theirs));
        write(&mut disk, &id(), &rename()).unwrap();
    }
    assert_eq!(read(&main_path(root)), "format = 1\nname = \"B\"\nrole = \"theirs\"\n", "both changes");
    fs::write(main_path(root), A).unwrap();
    {
        let _armed = fault::arm(Step::Exchange, 0, other(main_path(root), "format = 1\nname = \"T\"\n"));
        assert!(matches!(write(&mut disk, &id(), &rename()), Err(Refusal::Changed(_))));
    }
    assert_eq!(read(&main_path(root)), "format = 1\nname = \"T\"\n");
}

// spec: SHAPE-092, VAULT-017
#[test]
fn shape_092_deleted_details_go_to_the_trash() {
    let dir = vault("details-delete", A);
    let root = dir.path();
    let mut disk = VaultDisk::new(root, tree());
    let seen = load(&disk, &id()).unwrap().unwrap();
    fs::write(main_path(root), "format = 1\nname = \"T\"\n").unwrap();
    assert!(matches!(remove(&mut disk, &id(), &seen), Err(Refusal::Changed(_))));
    assert!(main_path(root).exists() && !root.join(".trash").exists());
    let seen = load(&disk, &id()).unwrap().unwrap();
    remove(&mut disk, &id(), &seen).unwrap();
    assert!(!main_path(root).exists());
    assert_eq!(trashed(root), vec![(File::Device(id()).name(), "format = 1\nname = \"T\"\n".to_string())]);
    assert!(matches!(remove(&mut disk, &id(), &seen), Err(Refusal::Gone)));
    // a second delete of the same name never replaces the first
    create(&mut disk, &id(), &seen.device).unwrap();
    remove(&mut disk, &id(), &seen).unwrap();
    assert_eq!(trashed(root).len(), 2);
}

// spec: SHAPE-082
#[test]
fn shape_082_a_conflict_copy_in_the_folder_is_a_second_version() {
    let dir = vault("details-two", A);
    let root = dir.path();
    let copy = folder(root).join(format!("{}.sync-conflict-20261230.toml", id().as_hex()));
    fs::write(&copy, "name = \"B\"\n").unwrap();
    let mut disk = VaultDisk::new(root, tree());
    let seen: Vec<(File, Vec<u8>)> = versions(&disk, &id()).unwrap().into_iter().map(|(f, l)| (f, l.unwrap().bytes)).collect();
    assert_eq!(seen.len(), 2);
    settle(&mut disk, &id(), &rename(), &seen).unwrap();
    assert_eq!(read(&main_path(root)), "format = 1\nname = \"B\"\n");
    assert!(!copy.exists());
    assert_eq!(trashed(root).iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), vec!["name = \"B\"\n"]);
}

// spec: SHAPE-084, DATA-022
#[test]
fn shape_084_a_save_that_was_cut_off_in_the_folder_becomes_a_second_version() {
    let dir = vault("details-stranded", A);
    let root = dir.path();
    let name = File::Device(id()).name();
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    let swap = folder(root).join(format!(".shale-swap-1-1-0-{hash:x}-{name}"));
    fs::write(&swap, "name = \"left\"\n").unwrap();
    assert_eq!(VaultDisk::read_only(root).list().unwrap().len(), 1);
    let settled = crate::vault::settle_hidden(tree(), root, std::time::SystemTime::now());
    assert_eq!(settled.told.len(), 1, "{settled:?}");
    assert!(!swap.exists());
    let index = scan(&VaultDisk::read_only(root), None).unwrap();
    assert_eq!((index.rows.len(), index.rows[0].copies.len()), (1, 1));
}

// spec: SHAPE-084, SEC-047
#[cfg(unix)]
#[test]
fn shape_084_a_link_instead_of_a_file_or_folder_is_never_followed() {
    use std::os::unix::fs::symlink;
    // the file is a link
    let dir = vault("details-link", A);
    let root = dir.path();
    let outside = TestDir::new("details-link-outside");
    let target = outside.path().join("target.toml");
    fs::write(&target, A).unwrap();
    fs::remove_file(main_path(root)).unwrap();
    symlink(&target, main_path(root)).unwrap();
    let mut disk = VaultDisk::new(root, tree());
    assert!(load(&disk, &id()).is_err());
    assert!(write(&mut disk, &id(), &rename()).is_err());
    assert!(create(&mut disk, &id(), &Device::empty()).is_err());
    assert!(scan(&disk, None).unwrap().rows[0].state.is_err());
    assert_eq!(read(&target), A);
    // the folder of the devices is a link
    fs::remove_dir_all(folder(root)).unwrap();
    symlink(outside.path(), folder(root)).unwrap();
    assert!(disk.list().is_err());
    assert!(create(&mut disk, &DetailsId::new([8; 16]), &Device::empty()).is_err());
    assert!(disk.create(&File::Device(DetailsId::new([8; 16])), b"x").is_err());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
    // a folder of the trash is a link: the file stays
    fs::remove_file(folder(root)).unwrap();
    fs::create_dir_all(folder(root)).unwrap();
    fs::write(main_path(root), A).unwrap();
    let elsewhere = TestDir::new("details-link-trash");
    let day = root.join(".trash").join(crate::today::today_string());
    fs::create_dir_all(&day).unwrap();
    symlink(elsewhere.path(), day.join(".shale")).unwrap();
    let seen = load(&disk, &id()).unwrap().unwrap();
    assert!(remove(&mut disk, &id(), &seen).is_err());
    assert!(disk.keep(&File::Device(id()), b"x").is_err());
    assert_eq!(read(&main_path(root)), A);
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
}

// spec: SHAPE-084
#[test]
fn shape_084_only_names_of_the_store_reach_the_files() {
    let dir = vault("details-names", A);
    let mut disk = VaultDisk::new(dir.path(), tree());
    let bad = File::Copy(id(), "../../note.md".to_string());
    let calls =
        [("read", disk.read(&bad, 10).map(|_| ())), ("create", disk.create(&bad, b"x").map(|_| ())), ("replace", disk.replace(&bad, b"", b"x").map(|_| ())), ("keep", disk.keep(&bad, b"x")), ("trash", disk.trash(&bad, b"").map(|_| ()))];
    for (call, r) in calls {
        assert_eq!(r.map_err(|e| e.kind()), Err(ErrorKind::InvalidInput), "{call}");
    }
    assert!(!dir.path().join(".trash").exists(), "nothing was written");
    let other = File::Copy(DetailsId::new([8; 16]), format!("{}-x.toml", id().as_hex()));
    assert!(disk.read(&other, 10).is_err());
}
