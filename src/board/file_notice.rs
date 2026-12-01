//! The migration of `file:` (QUERY-040, ADR-0052). Until then a lane query `file:x` asked for the
//! front matter property `file`; now it asks for file names. The first time a board is opened after
//! the change, the lanes whose query has a `file:` term are marked, and a lane stays marked (its
//! header says what changed) until its query is saved again. What was seen is kept in the vault's
//! local state, `board-file-terms.json`: for each lane a number made of its query, which a saved
//! change of the query makes different.

use super::file::Board;
use crate::search_all::query::{Checked, TermKind};
use crate::search_sources::Prefixes;
use std::collections::HashMap;
use std::path::Path;

/// What the lane's header says.
pub const NOTICE: &str = "This lane searched the property file; it now searches file names. Write [file:…] for the property.";

/// The lane is no longer marked (its query was saved since).
const SEEN: u64 = 0;

/// Does the query have a `file:` term (of the language as it is now)?
pub fn has_file_term(query: &str) -> bool {
    let checked = Checked::lane(query, Prefixes::default());
    checked.expr().is_some_and(|e| e.any_term(&|k| matches!(k, TermKind::File(_) | TermKind::Regex { target: crate::search_all::query::ReTarget::File, .. })))
}

fn file_of(root: &Path) -> std::path::PathBuf {
    crate::device_local::local_dir(root).join("board-file-terms.json")
}

fn number(query: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    query.hash(&mut h);
    h.finish().max(1)
}

/// For each lane of the board `rel` of the vault at `root`: is it marked? A lane that has a `file:`
/// term and was not seen before is marked now and remembered; a marked lane whose query changed is
/// let go.
pub fn marked(root: &Path, rel: &Path, board: &Board) -> Vec<bool> {
    let terms: Vec<bool> = board.lanes.iter().map(|l| has_file_term(l.query())).collect();
    let path = file_of(root);
    let mut seen: HashMap<String, u64> = crate::fsutil::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut changed = false;
    let key = |name: &str| format!("{}\u{1}{}", crate::vault::rel_to_string(rel), name);
    let marks = board
        .lanes
        .iter()
        .zip(&terms)
        .map(|(lane, has)| {
            let k = key(&lane.name);
            let n = number(lane.query());
            match seen.get(&k).copied() {
                None if *has => {
                    seen.insert(k, n);
                    changed = true;
                    true
                }
                Some(old) if old != SEEN && old == n => *has,
                Some(old) if old != SEEN => {
                    // the query was saved again: the lane is let go
                    seen.insert(k, SEEN);
                    changed = true;
                    false
                }
                _ => false,
            }
        })
        .collect();
    if changed {
        if let Ok(text) = serde_json::to_string(&seen) {
            // a link at the file or in a folder of it is never followed: from the vault root when the
            // folder is inside the vault, else from the folder itself (SEC-056)
            let dir = path.parent().unwrap_or(Path::new(""));
            let base = if path.starts_with(root) { root } else { dir };
            // (a note kept only to say what changed: when it cannot be written, the notice shows again next time)
            if crate::fsutil::ensure_no_links(base, &path).is_ok() {
                let _ = std::fs::create_dir_all(dir);
                let _ = crate::fsutil::write_atomic_in(base, &path, text.as_bytes());
            }
        }
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(queries: &[&str]) -> Board {
        let text: String = queries.iter().enumerate().map(|(i, q)| format!("## Lane {i}\nquery: {q}\n\n")).collect();
        Board::parse(&format!("---\nshale: board\n---\n{text}"))
    }

    // spec: QUERY-040
    #[test]
    fn query_040_a_lane_with_a_file_term_is_marked_once_and_let_go_when_its_query_is_saved() {
        let d = test_dir::TestDir::new("board-file-notice");
        let rel = Path::new("Boards/Work.md");
        let first = board(&["file:plan", "status:doing"]);
        assert_eq!(marked(&d, rel, &first), [true, false], "the first open after the change");
        assert_eq!(marked(&d, rel, &first), [true, false], "it stays while the query is as it was");
        let saved = board(&["file:plan AND status:doing", "status:doing"]);
        assert_eq!(marked(&d, rel, &saved), [false, false], "saved again: let go");
        assert_eq!(marked(&d, rel, &saved), [false, false]);
        let typed_later = board(&["file:other", "status:doing"]);
        assert_eq!(marked(&d, rel, &typed_later), [false, false], "a term written after the change is no legacy");
    }

    // spec: QUERY-040
    #[test]
    fn query_040_only_file_terms_are_found() {
        assert!(has_file_term("status:doing file:x"));
        assert!(has_file_term("NOT file:/^a/"));
        assert!(!has_file_term("[file:x]"), "the property in brackets is the property");
        assert!(!has_file_term("profile:x"));
        assert!(!has_file_term(""));
    }

    // spec: SEC-056
    #[cfg(unix)]
    #[test]
    fn sec_056_the_notice_note_is_written_normally_and_never_through_a_link() {
        let rel = Path::new("Boards/Work.md");
        let first = board(&["file:plan"]);
        let d = test_dir::TestDir::new("board-file-notice-ok");
        assert_eq!(marked(&d, rel, &first), [true]);
        assert!(file_of(&d).is_file(), "the note is written");
        // the file is a link
        let d = test_dir::TestDir::new("board-file-notice-link");
        let outside = test_dir::TestDir::new("board-file-notice-out");
        std::fs::create_dir_all(d.join(".shale")).unwrap();
        std::fs::write(outside.join("target.json"), "outside").unwrap();
        std::os::unix::fs::symlink(outside.join("target.json"), file_of(&d)).unwrap();
        marked(&d, rel, &first);
        assert_eq!(std::fs::read_to_string(outside.join("target.json")).unwrap(), "outside");
        // the folder is a link
        let d = test_dir::TestDir::new("board-file-notice-dirlink");
        std::os::unix::fs::symlink(&*outside, d.join(".shale")).unwrap();
        marked(&d, rel, &first);
        assert!(!outside.join("board-file-terms.json").exists(), "nothing is written behind a linked folder");
    }
}
