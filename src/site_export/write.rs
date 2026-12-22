//! Writing the site (SITE-013, SITE-014): the tree is made next to the output folder and moved in
//! only when it is complete, and only the files of an earlier export (named in its manifest) are
//! replaced or removed, so whatever else the folder holds stays.

use super::plan::{Content, Export};
use serde_json::json;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// The list of the files an export wrote, in the output folder (SITE-014).
pub const MANIFEST: &str = ".shale-export.json";

/// The files the last export wrote to `out`; none when it has no manifest or the manifest cannot be read.
fn earlier_files(out: &Path) -> BTreeSet<String> {
    let Ok(bytes) = crate::fsutil::read(out.join(MANIFEST)) else { return BTreeSet::new() };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return BTreeSet::new() };
    v["files"].as_array().map(|a| a.iter().filter_map(|f| f.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// A path of the tree is a plain relative path: nothing in it can leave the output folder.
fn plain(path: &str) -> bool {
    Path::new(path).components().all(|c| matches!(c, Component::Normal(_))) && !path.is_empty()
}

fn io_error(what: &str, path: &Path, e: std::io::Error) -> String {
    format!("could not {what} {}: {e}", path.display())
}

/// A new, empty folder to make the tree in, next to `out` (SITE-013). Its name is unique and the
/// folder is made with a call that fails when the name is taken (by a file, a folder or a link), so
/// a name somebody else put there is never used (SEC-049).
fn work_folder(out: &Path) -> Result<PathBuf, String> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "site".into());
    for _ in 0..100 {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let work = out.with_file_name(format!(".{name}.shale-tmp-{}-{n}-{nanos:x}", std::process::id()));
        match fs::create_dir(&work) {
            Ok(()) => return Ok(work),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io_error("create", &work, e)),
        }
    }
    Err(format!("could not find a free name for the working folder next to {}", out.display()))
}

fn remove_empty_parents(out: &Path, mut path: PathBuf) {
    while path.pop() && path != out && fs::remove_dir(&path).is_ok() {}
}

/// Write `export` to `out`. On an error `out` is as it was.
pub fn write(export: &Export, out: &Path) -> Result<(), String> {
    stage(export, out)?.move_in(export)
}

/// The tree of an export, made next to its output folder and not yet moved in; dropped, it is gone.
pub struct Staged {
    work: PathBuf,
    out: PathBuf,
    earlier: BTreeSet<String>,
}

impl Staged {
    /// Into the output folder, for the export it was made from. On an error the folder is as it was.
    pub fn move_in(self, export: &Export) -> Result<(), String> {
        move_in(export, &self.work, &self.out, &self.earlier)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.work);
    }
}

/// Everything of `export` that is read from the vault, made next to `out`; `out` is not touched.
pub fn stage(export: &Export, out: &Path) -> Result<Staged, String> {
    if let Some(bad) = export.files.iter().find(|f| !plain(&f.path)) {
        return Err(format!("{} is not a path inside the site", bad.path));
    }
    if out.exists() && !out.is_dir() {
        return Err(format!("{} is not a folder", out.display()));
    }
    let earlier = earlier_files(out);
    // a file that an earlier export did not write is never replaced (SITE-014)
    for f in &export.files {
        let target = out.join(&f.path);
        if target.symlink_metadata().is_ok() && !earlier.contains(&f.path) {
            return Err(format!("{} is not a file of an earlier export and is kept; nothing was written", target.display()));
        }
    }
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| io_error("create", parent, e))?;
    let staged = Staged { work: work_folder(out)?, out: out.to_path_buf(), earlier };
    make_tree(export, &staged.work)?;
    Ok(staged)
}

/// The whole tree, and the manifest, in `work`.
fn make_tree(export: &Export, work: &Path) -> Result<(), String> {
    fs::create_dir_all(work).map_err(|e| io_error("create", work, e))?;
    for f in &export.files {
        let target = work.join(&f.path);
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).map_err(|e| io_error("create", dir, e))?;
        }
        match &f.content {
            Content::Text(text) => crate::fsutil::write_atomic(&target, text.as_bytes()).map_err(|e| io_error("write", &target, e))?,
            Content::Copy(from) => crate::fsutil::copy_new(from, &target).map_err(|e| io_error("copy", from, e))?,
        }
    }
    let files: Vec<&str> = export.files.iter().map(|f| f.path.as_str()).collect();
    crate::fsutil::write_atomic(&work.join(MANIFEST), manifest_text(&files).as_bytes()).map_err(|e| io_error("write", &work.join(MANIFEST), e))
}

/// The text of a manifest that lists `files`.
fn manifest_text(files: &[&str]) -> String {
    format!("{}\n", serde_json::to_string_pretty(&json!({"version": 1, "files": files})).unwrap_or_default())
}

/// The finished tree into `out`: its files replace those of the earlier export, the files of the
/// earlier export that are not in this one go, the manifest comes last (it names what could not be removed).
fn move_in(export: &Export, work: &Path, out: &Path, earlier: &BTreeSet<String>) -> Result<(), String> {
    if !out.exists() {
        return crate::fsutil::rename_noreplace(work, out).map_err(|e| io_error("move the site to", out, e));
    }
    let paths: Vec<&str> = export.files.iter().map(|f| f.path.as_str()).collect();
    // the manifest first names the old and the new files (#1391, DATA-020): the files are moved one by one, and after a failure
    // in the middle the next export must find its own files in the manifest, not refuse them as foreign; the final
    // manifest, which names only the new files, comes last
    let both: Vec<&str> = earlier.iter().map(String::as_str).chain(paths.iter().copied()).collect::<BTreeSet<&str>>().into_iter().collect();
    let first = out.join(MANIFEST);
    crate::fsutil::write_atomic(&first, manifest_text(&both).as_bytes()).map_err(|e| io_error("write", &first, e))?;
    for path in &paths {
        let target = out.join(path);
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).map_err(|e| io_error("create", dir, e))?;
        }
        crate::fsutil::rename_replace(&work.join(path), &target).map_err(|e| io_error("write", &target, e))?;
    }
    // the files of the earlier export that this one does not have go first; one that cannot be removed stays in the final
    // manifest, else the next export would take it for a foreign file (#1391)
    let now: BTreeSet<&str> = paths.iter().copied().collect();
    let mut stuck: Vec<&str> = vec![];
    for gone in earlier.iter().filter(|p| !now.contains(p.as_str()) && plain(p)) {
        let target = out.join(gone);
        match fs::remove_file(&target) {
            Ok(()) => remove_empty_parents(out, target),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => stuck.push(gone.as_str()),
        }
    }
    if stuck.is_empty() {
        let manifest = out.join(MANIFEST);
        return crate::fsutil::rename_replace(&work.join(MANIFEST), &manifest).map_err(|e| io_error("write", &manifest, e));
    }
    let mut listed = paths;
    listed.extend(stuck);
    let manifest = out.join(MANIFEST);
    crate::fsutil::write_atomic(&manifest, manifest_text(&listed).as_bytes()).map_err(|e| io_error("write", &manifest, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::site_export::plan::OutFile;

    fn export_of(files: &[(&str, &str)]) -> Export {
        Export {
            files: files.iter().map(|(p, t)| OutFile { path: (*p).to_string(), content: Content::Text((*t).to_string()) }).collect(),
            notes: vec![],
            media: vec![],
            text_files: vec![],
            links: 0,
            plain: 0,
            warnings: vec![],
            empty_because: None,
        }
    }

    // spec: DATA-020
    #[test]
    fn data_020_after_a_failure_in_the_middle_of_the_move_the_next_export_finds_its_own_files_in_the_manifest() {
        let d = test_dir::TestDir::new("site-move-fails");
        let out = d.join("site");
        write(&export_of(&[("old.html", "1")]), &out).unwrap();
        // the second export fails after `new.html` is in: a file stands where its folder `sub` is to be made
        fs::write(out.join("sub"), "not a folder").unwrap();
        let second = export_of(&[("new.html", "2"), ("sub/page.html", "3")]);
        assert!(write(&second, &out).is_err());
        assert_eq!(fs::read_to_string(out.join("new.html")).unwrap(), "2", "the file that was moved in before the failure is there");
        // the person clears the way; the same export must not take its own `new.html` for a foreign file
        fs::remove_file(out.join("sub")).unwrap();
        write(&second, &out).unwrap();
        assert_eq!(fs::read_to_string(out.join("sub").join("page.html")).unwrap(), "3");
        assert!(!out.join("old.html").exists(), "the file of the first export that the last one does not have is gone");
        let manifest = fs::read_to_string(out.join(MANIFEST)).unwrap();
        assert!(manifest.contains("new.html") && manifest.contains("sub/page.html") && !manifest.contains("old.html"), "{manifest}");
    }

    // spec: DATA-020
    #[test]
    fn data_020_a_file_of_the_earlier_export_that_cannot_be_removed_stays_in_the_manifest() {
        let d = test_dir::TestDir::new("site-stuck-file");
        let out = d.join("site");
        write(&export_of(&[("keep.html", "1"), ("gone.html", "2")]), &out).unwrap();
        // the file cannot be removed: a folder with content stands in its place
        fs::remove_file(out.join("gone.html")).unwrap();
        fs::create_dir(out.join("gone.html")).unwrap();
        fs::write(out.join("gone.html").join("inner"), "x").unwrap();
        write(&export_of(&[("keep.html", "3")]), &out).unwrap();
        let manifest = fs::read_to_string(out.join(MANIFEST)).unwrap();
        assert!(manifest.contains("keep.html") && manifest.contains("gone.html"), "{manifest}");
        // so the next export still knows it as its own and does not refuse it
        fs::remove_dir_all(out.join("gone.html")).unwrap();
        write(&export_of(&[("keep.html", "4"), ("gone.html", "5")]), &out).unwrap();
        assert_eq!(fs::read_to_string(out.join("gone.html")).unwrap(), "5");
    }

    // spec: SEC-049
    #[test]
    fn sec_049_the_working_folder_is_new_every_time_and_a_taken_name_is_never_used() {
        let d = test_dir::TestDir::new("site-work-folder");
        let out = d.join("site");
        let a = work_folder(&out).unwrap();
        let b = work_folder(&out).unwrap();
        assert_ne!(a, b);
        assert!(a.is_dir() && b.is_dir() && a.parent() == Some(&*d));
        // the old, guessable name does not matter: whatever is there stays untouched
        let old = d.join(format!(".site.shale-tmp-{}", std::process::id()));
        fs::write(&old, "mine").unwrap();
        let c = work_folder(&out).unwrap();
        assert_ne!(c, old);
        assert_eq!(fs::read_to_string(&old).unwrap(), "mine");
    }
}
