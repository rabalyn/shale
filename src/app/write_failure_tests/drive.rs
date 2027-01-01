//! DATA-064 in the window: a drive or share mounted inside the vault goes away (its empty mount point stays, or the folder goes
//! too). Nothing is written, moved or deleted below it, the typed text stays in its buffer and its tab, and it is saved when the
//! drive is back. Each test compares the whole tree of the vault (without Shale's own `.shale`) before and after.

use super::texts::{open_text, type_into};
use super::*;
use crate::app::data_tests::type_text;
use crate::git::drives::{self, testing};
use crate::git::TreeGuard;
use std::collections::BTreeMap;

/// Every file (with its bytes) and folder (without) below `root`.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(root: &Path, rel: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for e in std::fs::read_dir(root.join(rel)).unwrap() {
            let e = e.unwrap();
            let r = rel.join(e.file_name());
            if r == Path::new(".shale") {
                continue;
            }
            if e.file_type().unwrap().is_dir() {
                out.insert(r.clone(), None);
                walk(root, &r, out);
            } else {
                out.insert(r.clone(), Some(crate::fsutil::read(root.join(&r)).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, Path::new(""), &mut out);
    out
}

fn at(rel: &str) -> PathBuf {
    rel.split('/').fold(PathBuf::new(), |p, part| p.join(part))
}

/// A drive mounted at a folder of the vault; what is on it waits beside the vault while it is away.
struct Drive {
    mount: PathBuf,
    beside: test_dir::TestDir,
}

impl Drive {
    fn plug(w: &World, folder: &str) -> Drive {
        let root = w.app.vault.as_ref().unwrap().root.clone();
        let mount = root.join(at(folder));
        std::fs::create_dir_all(&mount).unwrap();
        testing::mount(&mount);
        drives::note_listed(&root, || Ok(format!("{folder}/a.md\0").into_bytes())).unwrap();
        Drive { mount, beside: test_dir::TestDir::new("drive-beside") }
    }

    /// The drive goes away; `empty`: its mount point stays as an empty folder.
    fn take(&self, empty: bool) {
        testing::unmount(&self.mount);
        std::fs::rename(&self.mount, self.beside.join("drive")).unwrap();
        if empty {
            std::fs::create_dir(&self.mount).unwrap();
        }
    }

    fn back(&self) {
        if self.mount.is_dir() {
            std::fs::remove_dir(&self.mount).unwrap();
        }
        std::fs::rename(self.beside.join("drive"), &self.mount).unwrap();
        testing::mount(&self.mount);
    }

    /// What is on the drive while it is away.
    fn kept(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        tree(&self.beside.join("drive"))
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        testing::unmount(&self.mount);
    }
}

/// How many messages say that the drive is away.
fn told(app: &ShaleApp) -> usize {
    app.toasts.iter().filter(|(t, _)| t.contains("is away now")).count()
}

fn refused<T: std::fmt::Debug, E: std::fmt::Display>(done: Result<T, E>, what: &str) {
    match done {
        Ok(v) => panic!("{what} was not refused: {v:?}"),
        Err(e) => assert!(e.to_string().contains("is away now"), "{what}: {e}"),
    }
}

const FILES: &[(&str, &[u8])] = &[("Drive/a.md", b"old\n"), ("Drive2/n.md", b"beside\n"), ("N.md", b"root\n")];

// spec: DATA-064
#[test]
fn data_064_a_note_on_a_drive_that_is_away_stays_in_its_tab_and_is_saved_when_it_is_back() {
    // the break: `write_path` and `abs_checked_in` without `drives::refuse_write`, or `empty_vanished_tabs` without the dirty buffers
    for empty in [true, false] {
        let mut w = world("drive-note", FILES);
        let drive = Drive::plug(&w, "Drive");
        let rel = at("Drive/a.md");
        w.app.open(&rel, false);
        let before = tree(&w.dir);
        let on_drive = tree(&w.dir.join("Drive"));
        type_text(&mut w.app, "Drive/a.md", "typed\n");
        drive.take(empty);
        let gone = tree(&w.dir);
        w.app.rescan();
        for _ in 0..3 {
            assert!(w.app.flush_all().is_err(), "not saved");
        }
        assert_eq!(tree(&w.dir), gone, "nothing is written while the drive is away");
        assert_eq!(drive.kept(), on_drive);
        assert_eq!(w.app.current_path(), Some(rel.clone()), "the tab stays");
        assert!(w.app.notes.get(&rel).is_some_and(|d| d.dirty && plain(d.text.as_bytes()) == b"typed\n"));
        assert_eq!(told(&w.app), 1, "said once: {:?}", w.app.toasts);
        drive.back();
        w.app.rescan();
        w.app.flush_all().unwrap();
        let mut after = tree(&w.dir);
        let saved = after.insert(rel.clone(), before[&rel].clone()).unwrap().unwrap();
        assert_eq!((plain(&saved), after), (b"typed\n".to_vec(), before));
    }
}

// spec: DATA-064, DATA-003
#[test]
fn data_064_a_drive_that_comes_back_with_another_text_gets_a_conflict_copy() {
    // the break: a refused save that moves the base of the buffer
    let mut w = world("drive-conflict", FILES);
    let drive = Drive::plug(&w, "Drive");
    w.app.open(&at("Drive/a.md"), false);
    type_text(&mut w.app, "Drive/a.md", "typed\n");
    drive.take(true);
    assert!(w.app.flush_all().is_err());
    drive.back();
    std::fs::write(w.dir.join(at("Drive/a.md")), b"theirs\n").unwrap();
    let mut before = tree(&w.dir);
    let _ = w.app.flush_all();
    let after = tree(&w.dir);
    let new: Vec<&PathBuf> = after.keys().filter(|p| !before.contains_key(*p)).collect();
    assert_eq!(new.len(), 1, "one conflict copy: {new:?}");
    assert!(new[0].starts_with("Drive"));
    assert_eq!(plain(after[new[0]].as_ref().unwrap()), b"typed\n");
    before.insert(new[0].clone(), after[new[0]].clone());
    assert_eq!(after, before, "their file is as it was");
}

// spec: DATA-064
#[test]
fn data_064_a_text_file_and_a_drawing_on_a_drive_that_is_away_keep_their_text() {
    // the break: `abs_checked_in` without `drives::refuse_write`
    let scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap().to_json();
    let mut w = world("drive-files", &[("Drive/d.excalidraw", scene.as_bytes()), ("Drive/t.txt", b"old\n"), ("N.md", b"root\n")]);
    let drive = Drive::plug(&w, "Drive");
    let (d, t) = (at("Drive/d.excalidraw"), at("Drive/t.txt"));
    w.app.open(&d, false);
    open_text(&mut w.app, "Drive/t.txt");
    let before = tree(&w.dir);
    let doc = w.app.drawings.get_mut(&d).unwrap();
    doc.scene.elements.truncate(1);
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    let d_new = doc.file_text().unwrap().into_bytes();
    let t_new = type_into(&mut w.app, "Drive/t.txt", "typed\n");
    drive.take(true);
    let gone = tree(&w.dir);
    w.app.rescan();
    assert!(w.app.flush_all().is_err() && w.app.flush_all().is_err());
    assert_eq!(tree(&w.dir), gone);
    assert!(w.app.drawings.get(&d).is_some_and(|d| d.dirty));
    assert!(w.app.text_tabs.get(&t).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.dirty));
    drive.back();
    w.app.rescan();
    w.app.flush_all().unwrap();
    let mut want = before;
    want.insert(d, Some(d_new));
    want.insert(t, Some(t_new));
    assert_eq!(tree(&w.dir), want);
}

// spec: DATA-064
#[test]
fn data_064_a_pasted_picture_is_not_saved_to_a_media_drive_that_is_away() {
    // the break: `free_media_path` without `write_path`
    for empty in [true, false] {
        let w = world("drive-media", &[("z_media/a.png", b"png"), ("N.md", b"root\n")]);
        let drive = Drive::plug(&w, "z_media");
        drive.take(empty);
        let gone = tree(&w.dir);
        let saved = crate::media::save_bytes(TreeGuard::shared_test(), &w.dir, "p.png", b"picture", (2027, 1, 1));
        refused(saved, "the picture");
        assert_eq!(tree(&w.dir), gone);
    }
}

// spec: DATA-064
#[test]
fn data_064_no_new_note_or_folder_is_made_on_a_drive_that_is_away() {
    // the break: `Vault::create_folder` without `write_path`, or a new note written without the gate
    for empty in [true, false] {
        let mut w = world("drive-new", FILES);
        let drive = Drive::plug(&w, "Drive");
        drive.take(empty);
        let gone = tree(&w.dir);
        assert_eq!(w.app.create_note(Path::new("Drive"), "New", false), None);
        assert!(w.app.create_folder(Path::new("Drive"), "sub").is_err());
        assert_eq!(tree(&w.dir), gone);
        drive.back();
        assert!(w.app.create_folder(Path::new("Drive"), "sub").is_ok(), "made once the drive is back");
    }
}

/// A vault with a drive at `Around/Drive`, a note that links into it and a trashed note of the drive.
fn around() -> (World, Drive) {
    let w = world("drive-move", &[("Around/Drive/a.md", b"on the drive\n"), ("N.md", b"[a](Around/Drive/a.md)\n"), (".trash/2027-01-01/Around/Drive/old.md", b"old\n")]);
    let drive = Drive::plug(&w, "Around/Drive");
    (w, drive)
}

// spec: DATA-064
#[test]
fn data_064_nothing_is_moved_into_out_of_or_around_a_drive_that_is_away() {
    // the break: `relocate_files_as`, `move_to_trash` or `restore_to` without their look at the drives
    for empty in [true, false] {
        let (mut w, drive) = around();
        let on_drive = tree(&w.dir.join(at("Around/Drive")));
        drive.take(empty);
        // a file that somebody else wrote into the empty mount point
        if empty {
            std::fs::write(w.dir.join(at("Around/Drive/stray.md")), b"stray\n").unwrap();
        }
        w.app.rescan();
        let gone = tree(&w.dir);
        let guard = TreeGuard::shared_test();
        let v = w.app.vault.as_mut().unwrap();
        if empty {
            refused(v.move_into(guard, Path::new("N.md"), &at("Around/Drive")), "a move into it");
            refused(v.move_into(guard, &at("Around/Drive/stray.md"), Path::new("")), "a move out of it");
            refused(v.trash(guard, &at("Around/Drive/stray.md")), "a delete in it");
        }
        refused(v.rename(guard, Path::new("Around"), Path::new("Other"), true), "a rename of the folder around it");
        refused(v.trash(guard, Path::new("Around")), "a delete of the folder around it");
        refused(v.restore(guard, &at(".trash/2027-01-01/Around/Drive/old.md")), "a restore into it");
        assert_eq!(tree(&w.dir), gone, "nothing moved, no link rewritten");
        assert_eq!(drive.kept(), on_drive);
    }
}

// spec: DATA-064
#[test]
fn data_064_conflict_copies_and_exports_are_not_written_to_a_drive_that_is_away() {
    // the break: `write_conflict_copy` or `ExportPlace::of` without their look at the drives
    let w = world("drive-others", FILES);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    testing::away_drive(&root, "Drive");
    let before = tree(&w.dir);
    let guard = TreeGuard::shared_test();
    refused(crate::vault::write_conflict_copy(guard, &root, &at("Drive/c.md"), b"x"), "a conflict copy");
    refused(crate::vault::ExportPlace::of(&root, &root.join("Drive").join("x.html"), Some(guard)).map(|_| ()), "an export");
    assert_eq!(tree(&w.dir), before);
}

// spec: DATA-064, DATA-011
#[test]
fn data_064_quitting_while_the_drive_is_away_puts_its_texts_in_the_recovery_folder() {
    // the break: `write_path` and `abs_checked_in` without `drives::refuse_write`
    let scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap().to_json();
    let mut w = world("drive-quit", &[("Drive/n.md", b"old\n"), ("Drive/d.excalidraw", scene.as_bytes()), ("Drive/t.txt", b"old\n")]);
    let drive = Drive::plug(&w, "Drive");
    let d = at("Drive/d.excalidraw");
    w.app.open(&at("Drive/n.md"), false);
    w.app.open(&d, true);
    open_text(&mut w.app, "Drive/t.txt");
    type_text(&mut w.app, "Drive/n.md", "NOTE typed\n");
    let doc = w.app.drawings.get_mut(&d).unwrap();
    doc.scene.elements.truncate(1);
    doc.dirty = true;
    let d_new = doc.file_text().unwrap().into_bytes();
    let t_new = type_into(&mut w.app, "Drive/t.txt", "TEXT typed\n");
    drive.take(true);
    let gone = tree(&w.dir);
    eframe::App::on_exit(&mut w.app);
    assert_eq!(tree(&w.dir), gone);
    let rescued = all_files(&w.rec);
    for want in [b"NOTE typed\n".to_vec(), d_new, t_new] {
        assert!(rescued.iter().any(|(_, b)| *b == want || plain(b) == want), "not in the recovery folder: {}", String::from_utf8_lossy(&want));
    }
}

/// Types into `rel` and saves: the save goes through, and that file is the only change.
fn saves(w: &mut World, rel: &str) {
    let path = at(rel);
    w.app.open(&path, false);
    let mut before = tree(&w.dir);
    type_text(&mut w.app, rel, "typed\n");
    w.app.flush_all().unwrap();
    let mut after = tree(&w.dir);
    assert_eq!(after.remove(&path).flatten().map(|b| plain(&b)), Some(b"typed\n".to_vec()), "{rel}");
    before.remove(&path);
    assert_eq!(after, before, "{rel}");
}

// spec: DATA-064
#[test]
fn data_064_a_note_of_the_drives_that_cannot_be_read_stops_no_save() {
    // the break: `refuse_in` refusing when the note cannot be read
    let mut w = world("drive-garbled", FILES);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    testing::away_drive(&root, "Drive");
    testing::garble(&root);
    saves(&mut w, "Drive/a.md");
}

// spec: DATA-064
#[test]
fn data_064_a_folder_that_is_meant_to_go_is_written_like_any_other() {
    // the break: `refuse_in` asking the disk and not the note
    let mut w = world("drive-dropped", FILES);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    testing::away_drive(&root, "Drive");
    drives::drop_folder(&root, Path::new("Drive")).unwrap();
    saves(&mut w, "Drive/a.md");
}

// spec: DATA-064
#[test]
fn data_064_the_folder_beside_the_drive_and_the_root_are_saved_while_it_is_away() {
    // the break: `refuse_in` comparing names as text, so `Drive2` is taken for `Drive`
    let mut w = world("drive-neighbour", FILES);
    let root = w.app.vault.as_ref().unwrap().root.clone();
    testing::away_drive(&root, "Drive");
    saves(&mut w, "Drive2/n.md");
    saves(&mut w, "N.md");
}
