//! The user guide vault that is built into the program (DEV-020): `docs/userguide` is embedded
//! in the executable at compile time (`build.rs`), and this puts a copy of it into a folder of
//! Shale's own that is opened as a vault. No drawing and no window here, so the rules can be
//! tested alone. It works in every build on every platform: nothing is looked up next to the
//! program or in the source tree.

use crate::fsutil;
use std::io;
use std::path::{Path, PathBuf};

/// The files of a guide: path relative to the guide (with `/`) and content.
pub type Files = &'static [(&'static str, &'static [u8])];

/// The guide of this program, `docs/userguide` without what Shale writes into a vault. A `static`,
/// not a `const`: a const is copied into every codegen unit that uses it, which put the whole
/// guide into the executable twice (BUILD-044).
pub static EMBEDDED: Files = include!(concat!(env!("OUT_DIR"), "/userguide_files.rs"));

/// What of the guide is never bundled: what Shale writes into a vault it opens (`build.rs` leaves
/// the same names out of the table, and `scripts/userguide-dist.sh` out of the zip of the
/// release; tests check the three agree). Paths are relative to the guide, with `/`.
pub const NOT_COPIED: [&str; 4] = [".shale/state.json", ".shale/state-private.json", ".shale/tag-words.json", ".trash"];

/// Which guide to unpack and where its copy goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    /// the files of the guide
    pub files: Files,
    /// the folder that holds one copy per version (`userguide-<version>`)
    pub root: Option<PathBuf>,
}

impl Places {
    /// The places of a program that runs on its own: the embedded guide, the copy in Shale's data folder.
    pub fn system() -> Places {
        Places { files: EMBEDDED, root: crate::userdirs::data_dir().map(|d| d.join("shale")) }
    }

    /// Nowhere to copy the guide to (tests and screenshots, which never touch the real data folder).
    pub fn none() -> Places {
        Places { files: EMBEDDED, root: None }
    }
}

/// The folder of the copy for this version of the program.
pub fn copy_dir(root: &Path, version: &str) -> PathBuf {
    root.join(format!("userguide-{version}"))
}

/// Write every file of `files` below `dest`, which is made.
fn unpack(files: Files, dest: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dest)?;
    for (rel, bytes) in files {
        let path = dest.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        fsutil::create_new(&path, bytes)?;
    }
    Ok(())
}

/// The made-up demo vault of the screenshots (`--screenshot` without a recipe vault) and the fixture
/// of the tests that need a vault with many linked notes: the user guide itself (#728).
pub fn write_demo_vault(root: &Path) -> io::Result<()> {
    unpack_into(EMBEDDED, root)
}

const NO_DATA_FOLDER: &str = "There is no data folder on this computer to keep a copy of the user guide in.";

/// Write the files of `files` below `dest` (made when it is not there), keeping every file that is
/// there already: the sample vault (VAULT-021, VAULT-034) and the guide in a folder of the
/// person's choice (DEV-051).
pub fn unpack_into(files: Files, dest: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dest)?;
    for (rel, bytes) in files {
        let path = dest.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match fsutil::create_new(&path, bytes) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            r => r?,
        }
    }
    Ok(())
}

/// How a copy of the guide differs from the built-in one (DEV-050). Names are relative to the
/// guide, with `/`, and sorted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edits {
    /// files of the guide with other content
    pub changed: Vec<String>,
    /// files the person added
    pub added: Vec<String>,
    /// files of the guide that are not in the copy
    pub missing: Vec<String>,
}

impl Edits {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.missing.is_empty()
    }

    /// The first `max` names with what happened to each, and how many more there are.
    pub fn summary(&self, max: usize) -> (Vec<String>, usize) {
        let all: Vec<String> = self.changed.iter().map(|n| format!("{n} (changed)")).chain(self.added.iter().map(|n| format!("{n} (added)"))).chain(self.missing.iter().map(|n| format!("{n} (missing)"))).collect();
        let more = all.len().saturating_sub(max);
        (all.into_iter().take(max).collect(), more)
    }
}

/// Whether a path of the copy is what Shale writes itself or the system adds (not an edit).
fn is_ignored(rel: &str) -> bool {
    NOT_COPIED.iter().any(|n| rel == *n || rel.strip_prefix(n).is_some_and(|r| r.starts_with('/'))) || rel.rsplit('/').next() == Some(".DS_Store")
}

/// The files below `dir`, as paths relative to `base` with `/`.
fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) -> io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        let rel = p.strip_prefix(base).unwrap_or(&p).components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
        if is_ignored(&rel) {
            continue;
        }
        if p.is_dir() {
            walk(base, &p, out)?;
        } else {
            out.push(rel);
        }
    }
    Ok(())
}

/// Compare the copy in `dir` with `files`: the SHA-256 of each file of the table against the file
/// of the copy (DEV-050).
pub fn compare(files: Files, dir: &Path) -> io::Result<Edits> {
    let sha = |b: &[u8]| aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, b);
    let mut there = Vec::new();
    walk(dir, dir, &mut there)?;
    let mut edits = Edits::default();
    for (rel, bytes) in files {
        match fsutil::read(dir.join(rel)) {
            Ok(mine) => {
                if sha(&mine).as_ref() != sha(bytes).as_ref() {
                    edits.changed.push((*rel).to_string());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => edits.missing.push((*rel).to_string()),
            Err(e) => return Err(e),
        }
    }
    edits.added = there.into_iter().filter(|r| !files.iter().any(|(n, _)| n == r)).collect();
    edits.added.sort();
    edits.changed.sort();
    edits.missing.sort();
    Ok(edits)
}

/// What there is of the copy for a version.
#[derive(Clone, Debug, PartialEq)]
pub enum CopyState {
    /// not made yet
    Missing,
    /// the same as the built-in guide
    Same,
    /// the person changed it
    Edited(Edits),
}

/// Look at the copy for `version` (DEV-050). The error is a sentence for the person.
pub fn inspect(places: &Places, version: &str) -> Result<CopyState, String> {
    let Some(root) = &places.root else { return Err(NO_DATA_FOLDER.into()) };
    let dir = copy_dir(root, version);
    if !dir.is_dir() {
        return Ok(CopyState::Missing);
    }
    match compare(places.files, &dir) {
        Ok(e) if e.is_empty() => Ok(CopyState::Same),
        Ok(e) => Ok(CopyState::Edited(e)),
        Err(e) => Err(format!("The copy of the user guide in {} could not be read: {e}", dir.display())),
    }
}

/// Set the copy for `version` aside as `userguide-<version>.edited-<date>` (`-2`, `-3`… when that
/// name is taken) and unpack the original in its place; returns the new copy and where the old one
/// went. Nothing is deleted or replaced (DATA-013); when the original cannot be unpacked the old
/// copy is moved back (DEV-050).
pub fn restore(places: &Places, version: &str, date: &str) -> Result<(PathBuf, Option<PathBuf>), String> {
    let Some(root) = &places.root else { return Err(NO_DATA_FOLDER.into()) };
    let copy = copy_dir(root, version);
    let mut aside = None;
    for n in 1..1000 {
        let name = if n == 1 { format!("userguide-{version}.edited-{date}") } else { format!("userguide-{version}.edited-{date}-{n}") };
        let to = root.join(name);
        match fsutil::rename_noreplace(&copy, &to) {
            Ok(()) => {
                aside = Some(to);
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            // no copy: a copy made now is the original
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(format!("The copy of the user guide could not be moved aside: {e}")),
        }
    }
    match install(places.files, root, version) {
        Ok(dir) => Ok((dir, aside)),
        Err(e) => {
            if let Some(a) = &aside {
                let _ = fsutil::rename_noreplace(a, &copy);
            }
            Err(format!("The user guide could not be unpacked into {}: {e}", root.display()))
        }
    }
}

/// Unpack `files` as the copy for `version` in `root` and return its folder. A copy that is there
/// already is returned as it is, never touched: the person may have edited it. The copy is made
/// in a folder of its own that is renamed into place when complete, so a copy that exists is
/// always whole (like DATA-004 for files).
pub fn install(files: Files, root: &Path, version: &str) -> io::Result<PathBuf> {
    let target = copy_dir(root, version);
    if target.exists() {
        return Ok(target);
    }
    std::fs::create_dir_all(root)?;
    let tmp = root.join(format!(".userguide-{version}.tmp{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    if let Err(e) = unpack(files, &tmp) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let renamed = fsutil::rename_noreplace(&tmp, &target);
    if renamed.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    match renamed {
        Ok(()) => Ok(target),
        // another Shale was faster: its copy stays
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(target),
        Err(e) => Err(e),
    }
}

/// The folder to open as a vault: the copy for `version`, made if it is not there yet. The
/// error is a sentence for the person.
pub fn prepare(places: &Places, version: &str) -> Result<PathBuf, String> {
    let Some(root) = &places.root else { return Err(NO_DATA_FOLDER.into()) };
    install(places.files, root, version).map_err(|e| format!("The user guide could not be unpacked into {}: {e}", root.display()))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs;

    /// A small guide for tests that must not unpack the whole one.
    pub const SAMPLE: Files = &[("Start here.md", b"# Start\n\n[[Other]]\n"), ("Other.md", b"other\n"), ("z_media/screenshots/a.png", &[1, 2, 3]), (".shale/settings.json", b"{}")];

    fn tmp(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("userguide-{tag}"))
    }

    // spec: DEV-020
    #[test]
    fn dev_020_the_guide_is_embedded_with_its_start_note_and_without_what_shale_writes_itself() {
        let names: Vec<&str> = EMBEDDED.iter().map(|(n, _)| *n).collect();
        assert!(names.contains(&"Start here.md"), "the start note is embedded");
        assert!(names.contains(&".shale/settings.json"), "the guide's own settings (git sync off) are embedded");
        assert!(names.iter().any(|n| n.starts_with("z_media/screenshots/")), "the pictures are embedded");
        for n in NOT_COPIED {
            assert!(!names.iter().any(|f| *f == n || f.starts_with(&format!("{n}/"))), "{n} is not embedded");
        }
        let start = EMBEDDED.iter().find(|(n, _)| *n == "Start here.md").unwrap().1;
        assert_eq!(start, fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/userguide/Start here.md")).unwrap(), "the embedded note is the one of the source tree");
    }

    // spec: DEV-018, NOTIF-071
    #[test]
    fn dev_018_no_open_task_of_the_guide_comes_due_so_a_vault_with_the_guide_posts_nothing_of_its_own() {
        let tasks: Vec<_> = EMBEDDED.iter().filter(|(name, _)| name.ends_with(".md")).flat_map(|(name, bytes)| crate::markdown::find_tasks(std::str::from_utf8(bytes).unwrap()).into_iter().map(move |t| (PathBuf::from(name), t))).collect();
        assert!(tasks.iter().any(|(_, t)| t.open() && t.due.is_some()), "the guide shows a task with a due date");
        let items = crate::notify::tasks::items(&tasks, "2090-01-01", |_| true);
        assert!(items.is_none(), "give the task a date that never comes near: {:?}", items.map(|i| (i.place.name, i.title)));
    }

    // spec: DEV-018, DEV-020, VAULT-021
    #[test]
    fn dev_018_a_sample_vault_has_publishing_off_and_no_site_address() {
        let d = tmp("sample-settings");
        let vault = d.join("sample");
        unpack_into(EMBEDDED, &vault).unwrap();
        let settings = crate::publish_rules::rules::read_settings(&vault).unwrap();
        assert!(!settings.publish.enabled && !settings.publish.all_notes, "publishing is off");
        assert_eq!(settings.publish.site_address, "", "no address of Shale's website");
        assert!(!settings.sync.enabled, "sync stays off");
        let text = fs::read_to_string(vault.join(".shale/settings.json")).unwrap();
        assert!(!text.contains("publish") && !text.contains("rabalyn"), "{text}");
        // the sample settings are the guide's own without its publishing part
        let mut guide: serde_json::Value = serde_json::from_str(&fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/userguide/.shale/settings.json")).unwrap()).unwrap();
        guide.as_object_mut().unwrap().remove("publish");
        assert_eq!(guide, serde_json::from_str::<serde_json::Value>(&text).unwrap());
    }

    // spec: DEV-020
    #[test]
    fn dev_020_unpacking_writes_every_embedded_file_per_version() {
        let d = tmp("unpack");
        let root = d.join("data");
        let c = install(EMBEDDED, &root, "1.2.3").unwrap();
        assert_eq!(c, root.join("userguide-1.2.3"));
        for (rel, bytes) in EMBEDDED {
            assert_eq!(&fs::read(c.join(rel)).unwrap(), bytes, "{rel}");
        }
        // another version is another folder, and no temporary folder is left
        let c2 = install(SAMPLE, &root, "1.3.0").unwrap();
        assert_ne!(c, c2);
        assert_eq!(fs::read(c2.join("z_media/screenshots/a.png")).unwrap(), [1, 2, 3]);
        let mut names: Vec<_> = fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["userguide-1.2.3", "userguide-1.3.0"]);
    }

    // spec: DEV-020
    #[test]
    fn dev_020_a_copy_that_exists_is_never_overwritten_and_a_failed_unpack_leaves_nothing() {
        let d = tmp("keep");
        let root = d.join("data");
        let c = install(SAMPLE, &root, "1.0.0").unwrap();
        fs::write(c.join("Start here.md"), "my notes\n").unwrap();
        assert_eq!(install(SAMPLE, &root, "1.0.0").unwrap(), c);
        assert_eq!(fs::read_to_string(c.join("Start here.md")).unwrap(), "my notes\n");
        // the same file twice cannot be written: no copy, no temporary folder
        let twice: Files = &[("a.md", b"1"), ("a.md", b"2")];
        assert!(install(twice, &root, "2.0.0").is_err());
        assert!(!copy_dir(&root, "2.0.0").exists());
        assert!(fs::read_dir(&root).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with('.')));
    }

    // spec: DEV-020
    #[test]
    fn dev_020_prepare_says_in_words_what_is_missing() {
        let d = tmp("prepare");
        let no_root = prepare(&Places::none(), "1.2.3").unwrap_err();
        assert!(no_root.contains("data folder"), "{no_root}");
        let ok = prepare(&Places { files: SAMPLE, root: Some(d.join("data")) }, "1.2.3").unwrap();
        assert!(ok.join("Start here.md").is_file());
        // a root that is a file cannot hold the copy
        fs::write(d.join("file"), "x").unwrap();
        let bad = prepare(&Places { files: SAMPLE, root: Some(d.join("file")) }, "1.2.3").unwrap_err();
        assert!(bad.contains("could not be unpacked"), "{bad}");
    }

    /// A copy of `SAMPLE` in a folder of its own.
    fn copy_of_sample(tag: &str) -> (test_dir::TestDir, PathBuf) {
        let d = tmp(tag);
        let copy = install(SAMPLE, &d.join("data"), "1.0.0").unwrap();
        (d, copy)
    }

    // spec: DEV-050
    #[test]
    fn dev_050_an_unchanged_copy_is_not_edited_and_what_shale_writes_itself_does_not_count() {
        let (d, copy) = copy_of_sample("same");
        assert_eq!(compare(SAMPLE, &copy).unwrap(), Edits::default());
        // opening a vault writes its state, the tag words and the trash; a file manager adds .DS_Store
        fs::create_dir_all(copy.join(".trash/2026-11-26")).unwrap();
        fs::write(copy.join(".trash/2026-11-26/x.md"), "x").unwrap();
        fs::write(copy.join(".shale/state.json"), "{}").unwrap();
        fs::write(copy.join(".shale/tag-words.json"), "{}").unwrap();
        fs::write(copy.join(".DS_Store"), "x").unwrap();
        fs::write(copy.join("z_media/.DS_Store"), "x").unwrap();
        assert_eq!(compare(SAMPLE, &copy).unwrap(), Edits::default());
        let places = Places { files: SAMPLE, root: Some(d.join("data")) };
        assert_eq!(inspect(&places, "1.0.0").unwrap(), CopyState::Same);
        assert_eq!(inspect(&places, "2.0.0").unwrap(), CopyState::Missing);
        assert!(inspect(&Places::none(), "1.0.0").unwrap_err().contains("data folder"));
        let _ = fs::remove_dir_all(&d);
    }

    // spec: DEV-050
    #[test]
    fn dev_050_a_changed_a_missing_and_an_added_file_are_edits() {
        let (d, copy) = copy_of_sample("edits");
        fs::write(copy.join("Start here.md"), "# My start\n").unwrap();
        fs::remove_file(copy.join("Other.md")).unwrap();
        fs::write(copy.join("My note.md"), "mine\n").unwrap();
        fs::create_dir_all(copy.join("deep/er")).unwrap();
        fs::write(copy.join("deep/er/Too.md"), "mine\n").unwrap();
        let e = compare(SAMPLE, &copy).unwrap();
        assert_eq!(e, Edits { changed: vec!["Start here.md".into()], added: vec!["My note.md".into(), "deep/er/Too.md".into()], missing: vec!["Other.md".into()] });
        let (names, more) = e.summary(2);
        assert_eq!(names, ["Start here.md (changed)", "My note.md (added)"]);
        assert_eq!(more, 2);
        let places = Places { files: SAMPLE, root: Some(d.join("data")) };
        assert_eq!(inspect(&places, "1.0.0").unwrap(), CopyState::Edited(e));
        // one byte of a picture is an edit too
        let (d2, copy2) = copy_of_sample("edits-picture");
        fs::write(copy2.join("z_media/screenshots/a.png"), [1, 2, 4]).unwrap();
        assert_eq!(compare(SAMPLE, &copy2).unwrap().changed, ["z_media/screenshots/a.png"]);
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&d2);
    }

    // spec: DEV-050, DATA-013
    #[test]
    fn dev_050_restore_moves_the_copy_aside_and_unpacks_the_original() {
        let (d, copy) = copy_of_sample("restore");
        let root = d.join("data");
        fs::write(copy.join("Start here.md"), "# My start\n").unwrap();
        fs::write(copy.join("My note.md"), "mine\n").unwrap();
        let places = Places { files: SAMPLE, root: Some(root.clone()) };
        let (new, aside) = restore(&places, "1.0.0", "2026-11-26").unwrap();
        assert_eq!(new, copy);
        assert_eq!(aside, Some(root.join("userguide-1.0.0.edited-2026-11-26")));
        let aside = aside.unwrap();
        assert_eq!(fs::read_to_string(aside.join("Start here.md")).unwrap(), "# My start\n", "the edits are kept whole");
        assert_eq!(fs::read_to_string(aside.join("My note.md")).unwrap(), "mine\n");
        assert_eq!(compare(SAMPLE, &new).unwrap(), Edits::default(), "the copy is the original again");
        // a second restore on the same day does not replace the first aside
        fs::write(new.join("Other.md"), "second edit\n").unwrap();
        let (_, second) = restore(&places, "1.0.0", "2026-11-26").unwrap();
        assert_eq!(second, Some(root.join("userguide-1.0.0.edited-2026-11-26-2")));
        assert_eq!(fs::read_to_string(aside.join("Start here.md")).unwrap(), "# My start\n", "the first aside is untouched");
        assert_eq!(fs::read_to_string(second.unwrap().join("Other.md")).unwrap(), "second edit\n");
        // no copy: the original is made and nothing is set aside
        let places2 = Places { files: SAMPLE, root: Some(d.join("other")) };
        let (made, none) = restore(&places2, "1.0.0", "2026-11-26").unwrap();
        assert!(none.is_none() && made.join("Start here.md").is_file());
        let _ = fs::remove_dir_all(&d);
    }

    // spec: DEV-050
    #[test]
    fn dev_050_a_restore_that_cannot_unpack_moves_the_copy_back() {
        let (d, copy) = copy_of_sample("restore-fails");
        fs::write(copy.join("Start here.md"), "# My start\n").unwrap();
        let twice: Files = &[("a.md", b"1"), ("a.md", b"2")];
        let err = restore(&Places { files: twice, root: Some(d.join("data")) }, "1.0.0", "2026-11-26").unwrap_err();
        assert!(err.contains("could not be unpacked"), "{err}");
        assert_eq!(fs::read_to_string(copy.join("Start here.md")).unwrap(), "# My start\n", "the person's copy is back where it was");
        assert!(!d.join("data").join("userguide-1.0.0.edited-2026-11-26").exists());
        assert!(restore(&Places::none(), "1.0.0", "2026-11-26").unwrap_err().contains("data folder"));
        let _ = fs::remove_dir_all(&d);
    }

    // spec: DEV-020, VAULT-021
    #[test]
    fn dev_020_unpacking_into_a_folder_keeps_what_is_there_and_makes_the_folder() {
        let d = tmp("into");
        let dest = d.join("new").join("deeper");
        unpack_into(SAMPLE, &dest).unwrap();
        assert_eq!(fs::read(dest.join("z_media/screenshots/a.png")).unwrap(), [1, 2, 3]);
        fs::write(dest.join("Start here.md"), "mine\n").unwrap();
        unpack_into(SAMPLE, &dest).unwrap();
        assert_eq!(fs::read_to_string(dest.join("Start here.md")).unwrap(), "mine\n", "a file that is there stays");
        // the whole guide: every file is the built-in one
        let all = d.join("all");
        unpack_into(EMBEDDED, &all).unwrap();
        assert_eq!(compare(EMBEDDED, &all).unwrap(), Edits::default());
        let _ = fs::remove_dir_all(&d);
    }
}
