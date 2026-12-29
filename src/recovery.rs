//! Text that could not be saved when the app quit (DATA-011).
//!
//! If a note's buffer still cannot be written to the vault at exit, the text is put into
//! `<data folder>/shale/recovery/<date>/<path of the note in the vault>` instead of being lost.
//! Nothing there is ever overwritten: a second rescue of the same note gets a numbered name.
//! At the next start the person is told, with a way to open the folder.

use crate::fsutil;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Marker file: this day's folder has been announced and dismissed.
const SEEN: &str = ".seen";

/// The recovery state of the app: the folder rescued text goes to, and what the person has not seen yet.
pub struct RecoveryState {
    /// where text that could not be saved at exit is put (DATA-011)
    pub root: PathBuf,
    /// recovery folders from earlier runs the person has not dismissed yet
    pub notice: Vec<PathBuf>,
}

/// The default recovery folder.
pub fn default_root() -> PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("recovery")
}

/// Keep only the normal parts of a vault-relative path, so a rescue can never leave its folder (the copy that "Save a copy elsewhere" makes, DATA-037,
/// is put below its folder by the same rule).
pub fn safe_rel(rel: &Path) -> PathBuf {
    let p: PathBuf = rel.components().filter_map(|c| if let Component::Normal(n) = c { Some(n) } else { None }).collect();
    if p.as_os_str().is_empty() {
        PathBuf::from("note.md")
    } else {
        p
    }
}

/// `Name.md` → `Name (2).md`, worked on the bytes of the name, so that a name that is not UTF-8 keeps them (#1535): `caf\xe9.md` → `caf\xe9 (2).md`, never a name with U+FFFD
/// that no file has. A name that is text gets what the text reading gave (`Path::file_stem` and `extension`: after the last dot, a dot at the start is no extension).
fn numbered(p: &Path, n: u32) -> PathBuf {
    use crate::git::names::{os_string, raw_bytes};
    let name = p.file_name().map(|s| raw_bytes(Path::new(s))).unwrap_or_default();
    let dot = name.iter().rposition(|b| *b == b'.').filter(|i| *i > 0);
    let mut new = name[..dot.unwrap_or(name.len())].to_vec();
    new.extend(format!(" ({n})").bytes());
    if let Some(i) = dot {
        new.extend_from_slice(&name[i..]);
    }
    p.with_file_name(os_string(new))
}

/// Write `bytes` for the note `rel` into `root/<date>/<rel>` and return where they went. Never
/// replaces a file that is there already.
pub fn rescue(root: &Path, date: &str, rel: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let _flow = tracing::info_span!("flow.recovery_rescue", peer = "app").entered();
    let target = root.join(date).join(safe_rel(rel));
    if let Some(dir) = target.parent() {
        fsutil::ensure_private_dir(root)?;
        std::fs::create_dir_all(dir)?;
    }
    create_numbered(&target, bytes)
}

/// Create the file `target` with `bytes`, or when the name is taken `Name (2).md`, `Name (3).md`…: never over a file that is there. The path that was made. The folder
/// of `target` is there already.
pub fn create_numbered(target: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let mut candidate = target.to_path_buf();
    for n in 2..1000 {
        match tracing::info_span!("flow.recovery_rescue.write_copy", peer = "disk").in_scope(|| fsutil::create_new(&candidate, bytes)) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => candidate = numbered(target, n),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many rescued copies of the same note"))
}

/// The day folders in `root` that have not been dismissed yet, oldest first.
pub fn unseen(root: &Path) -> Vec<PathBuf> {
    let _flow = tracing::info_span!("flow.recovery_unseen", peer = "app").entered();
    let Ok(rd) = tracing::info_span!("flow.recovery_unseen.list_days", peer = "disk").in_scope(|| std::fs::read_dir(root)) else { return vec![] };
    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && !p.join(SEEN).exists()).collect();
    v.sort();
    v
}

/// The person has seen the notice: it is not shown again for these folders.
pub fn dismiss(dirs: &[PathBuf]) {
    let _flow = tracing::info_span!("flow.recovery_dismiss", peer = "app").entered();
    for d in dirs {
        // a marker that already exists is fine
        let _ = tracing::info_span!("flow.recovery_dismiss.mark_seen", peer = "disk").in_scope(|| fsutil::create_new(&d.join(SEEN), b""));
    }
}

/// Is `file` a plain file inside the recovery folder `root`, the only kind that Shale removes (DATA-044)? Not with `..`, not a link, and not through a
/// folder that leads out.
pub fn is_own_file(root: &Path, file: &Path) -> bool {
    if file.components().any(|c| c == Component::ParentDir) || !std::fs::symlink_metadata(file).is_ok_and(|m| m.is_file()) {
        return false;
    }
    matches!((std::fs::canonicalize(root), std::fs::canonicalize(file)), (Ok(root), Ok(file)) if file.starts_with(&root))
}

/// Is `p` a folder inside the recovery folder (the only place [`crate::opener`] opens for this)?
pub fn is_inside(root: &Path, p: &Path) -> bool {
    match (std::fs::canonicalize(root), std::fs::canonicalize(p)) {
        (Ok(r), Ok(p)) => p.starts_with(r) && p.is_dir(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("recovery-{tag}"))
    }

    // spec: DATA-011
    #[test]
    fn a_rescued_note_lands_under_its_vault_path_and_is_never_overwritten() {
        let root = tmp("rescue");
        let a = rescue(&root, "2026-11-14", Path::new("Projects/Plan.md"), b"one").unwrap();
        assert_eq!(a, root.join("2026-11-14/Projects/Plan.md"));
        let b = rescue(&root, "2026-11-14", Path::new("Projects/Plan.md"), b"two").unwrap();
        assert_eq!(b, root.join("2026-11-14/Projects/Plan (2).md"));
        assert_eq!(std::fs::read(&a).unwrap(), b"one");
        assert_eq!(std::fs::read(&b).unwrap(), b"two");
        // a path that tries to climb out stays inside
        let c = rescue(&root, "2026-11-14", Path::new("../../evil.md"), b"x").unwrap();
        assert!(c.starts_with(&root), "{c:?}");
    }

    // spec: SYNC-148, DATA-011
    #[test]
    fn sync_148_the_number_of_a_rescued_copy_goes_into_the_name_as_the_text_reading_did_for_a_name_that_is_text() {
        // the break: in `numbered` cut the name at the first dot (`rposition` replaced by `position`) or leave the extension out
        assert_eq!(numbered(&Path::new("d").join("Plan.md"), 2), Path::new("d").join("Plan (2).md"));
        assert_eq!(numbered(Path::new("Plan"), 3), Path::new("Plan (3)"));
        assert_eq!(numbered(Path::new("a.tar.gz"), 2), Path::new("a.tar (2).gz"));
        assert_eq!(numbered(Path::new(".hidden"), 2), Path::new(".hidden (2)"));
        assert_eq!(numbered(Path::new("Ünï.excalidraw.md"), 2), Path::new("Ünï.excalidraw (2).md"));
    }

    // spec: SYNC-148, SYNC-144
    #[cfg(target_os = "linux")]
    #[test]
    fn sync_148_a_second_rescued_copy_of_a_name_that_is_not_text_is_numbered_in_bytes_and_the_look_alike_is_apart() {
        use crate::git::names::path_of;
        let root = tmp("rescue-bytes");
        let odd = path_of(b"Projects/caf\xe9.md").unwrap();
        let a = rescue(&root, "2026-11-14", &odd, b"one").unwrap();
        assert_eq!(a, root.join("2026-11-14").join(&odd));
        // the break: in `numbered` read the name with `to_string_lossy` again: the second copy is `caf\u{FFFD} (2).md`, a name that the note never had
        let b = rescue(&root, "2026-11-14", &odd, b"two").unwrap();
        assert_eq!(b, root.join("2026-11-14").join(path_of(b"Projects/caf\xe9 (2).md").unwrap()));
        // a note really called `caf\u{FFFD}.md` is another note: its copy is its own, and nothing is replaced
        let alike = rescue(&root, "2026-11-14", Path::new("Projects/caf\u{FFFD}.md"), b"alike").unwrap();
        assert_eq!(alike, root.join("2026-11-14/Projects/caf\u{FFFD}.md"));
        let c = rescue(&root, "2026-11-14", &odd, b"three").unwrap();
        assert_eq!(c, root.join("2026-11-14").join(path_of(b"Projects/caf\xe9 (3).md").unwrap()));
        assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap(), std::fs::read(&alike).unwrap(), std::fs::read(&c).unwrap()), (b"one".to_vec(), b"two".to_vec(), b"alike".to_vec(), b"three".to_vec()));
    }

    // spec: DATA-011
    #[test]
    fn a_notice_is_shown_until_it_is_dismissed() {
        let root = tmp("notice");
        assert!(unseen(&root).is_empty());
        rescue(&root, "2026-11-13", Path::new("A.md"), b"a").unwrap();
        rescue(&root, "2026-11-14", Path::new("B.md"), b"b").unwrap();
        let u = unseen(&root);
        assert_eq!(u.len(), 2);
        assert!(is_inside(&root, &u[0]) && !is_inside(&root, Path::new("/")));
        dismiss(&u);
        dismiss(&u); // twice is fine
        assert!(unseen(&root).is_empty());
        rescue(&root, "2026-11-15", Path::new("C.md"), b"c").unwrap();
        assert_eq!(unseen(&root).len(), 1, "only the new day");
    }

    // spec: DEV-031
    #[test]
    fn dataflow_recovery_rescue() {
        let root = tmp("dataflow-rescue");
        let flow = crate::dataflow::record(|| {
            let first = rescue(&root, "2026-11-14", Path::new("Projects/Plan.md"), b"one").unwrap();
            // the name is taken: the copy gets a numbered name and the first stays as it was
            let second = rescue(&root, "2026-11-14", Path::new("Projects/Plan.md"), b"two").unwrap();
            assert_ne!(first, second);
            assert_eq!(std::fs::read(&first).unwrap(), b"one");
        });
        crate::dataflow::verify(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/recovery.md"), "recovery_rescue", &crate::dataflow::render_mermaid(&flow));
    }

    // spec: DEV-031
    #[test]
    fn dataflow_recovery_unseen() {
        let root = tmp("dataflow-unseen");
        rescue(&root, "2026-11-14", Path::new("Plan.md"), b"one").unwrap();
        let flow = crate::dataflow::record(|| {
            assert_eq!(unseen(&root).len(), 1);
        });
        crate::dataflow::verify(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/recovery.md"), "recovery_unseen", &crate::dataflow::render_mermaid(&flow));
    }

    // spec: DEV-031
    #[test]
    fn dataflow_recovery_dismiss() {
        let root = tmp("dataflow-dismiss");
        rescue(&root, "2026-11-14", Path::new("Plan.md"), b"one").unwrap();
        let days = unseen(&root);
        let flow = crate::dataflow::record(|| dismiss(&days));
        crate::dataflow::verify(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/recovery.md"), "recovery_dismiss", &crate::dataflow::render_mermaid(&flow));
    }

    // spec: DATA-044
    #[test]
    fn data_044_only_a_plain_file_inside_the_recovery_folder_is_one_to_remove() {
        let t = tmp("own-file");
        let (root, outside) = (t.join("recovery"), t.join("outside"));
        for dir in [&root, &outside] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("a.md"), "a").unwrap();
        }
        assert!(is_own_file(&root, &root.join("a.md")));
        assert!(!is_own_file(&root, &outside.join("a.md")));
        // break: the check for `..` (the path leads into the folder again, and is refused all the same)
        assert!(!is_own_file(&root, &root.join("..").join("recovery").join("a.md")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("a.md"), root.join("link.md")).unwrap();
            std::os::unix::fs::symlink(&outside, root.join("out")).unwrap();
            // break: `is_file` (a link to a file of the folder), then `starts_with` (a folder that leads out)
            assert!(!is_own_file(&root, &root.join("link.md")));
            assert!(!is_own_file(&root, &root.join("out").join("a.md")));
        }
    }
}
