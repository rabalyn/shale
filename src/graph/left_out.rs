//! The notes a graph leaves out (LINK-030): the list is kept in the vault's settings
//! (`graph_left_out`), these are its small operations and the words the lists show.

use std::path::{Path, PathBuf};

/// Leave `key` out: the list stays sorted and holds a key once. Whether it changed.
pub fn leave_out(list: &mut Vec<String>, key: &str) -> bool {
    match list.binary_search_by(|k| k.as_str().cmp(key)) {
        Ok(_) => false,
        Err(at) => {
            list.insert(at, key.to_string());
            true
        }
    }
}

/// Bring `key` back; whether it was in the list.
pub fn bring_back(list: &mut Vec<String>, key: &str) -> bool {
    let n = list.len();
    list.retain(|k| k != key);
    list.len() != n
}

/// The entries follow a rename or move: `remap` gives the new path of a path that moved (a folder moves its notes with it).
/// A key that is no path in the vault (a missing note) stays. Whether anything changed.
pub fn moved(list: &mut Vec<String>, remap: impl Fn(&Path) -> Option<PathBuf>) -> bool {
    let mut changed = false;
    for key in list.iter_mut() {
        if key.starts_with(MISSING) {
            continue;
        }
        if let Some(to) = remap(Path::new(key.as_str())) {
            *key = crate::vault::rel_to_string(&to);
            changed = true;
        }
    }
    if changed {
        list.sort();
        list.dedup();
    }
    changed
}

/// What the key of a missing note starts with (`Vault::graph`).
const MISSING: &str = "missing:";

/// How an entry of the list is shown: the name of the note or drawing without its extension, a missing note by its (lower-cased) name.
pub fn label(key: &str) -> String {
    match key.strip_prefix(MISSING) {
        Some(name) => name.to_string(),
        None => crate::markdown::strip_md_ext(key).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: LINK-030
    #[test]
    fn link_030_the_list_is_sorted_holds_a_key_once_and_follows_a_move() {
        let mut list = vec![];
        assert!(leave_out(&mut list, "b.md") && leave_out(&mut list, "a/x.md") && leave_out(&mut list, "missing:m"));
        assert!(!leave_out(&mut list, "b.md"));
        assert_eq!(list, vec!["a/x.md", "b.md", "missing:m"]);
        // the folder a is renamed c, b.md moves into it: two entries would be the same
        let remap = |p: &Path| match p {
            p if p == Path::new("b.md") => Some(PathBuf::from("c/x.md")),
            p => p.strip_prefix("a").ok().map(|rest| Path::new("c").join(rest)),
        };
        assert!(moved(&mut list, remap));
        assert_eq!(list, vec!["c/x.md", "missing:m"], "sorted, once");
        assert!(!moved(&mut list, |_| None));
        assert!(bring_back(&mut list, "missing:m") && !bring_back(&mut list, "missing:m"));
    }

    // spec: LINK-030
    #[test]
    fn link_030_an_entry_is_shown_by_the_name_of_the_note() {
        assert_eq!(label("Projects/Plan.md"), "Projects/Plan");
        assert_eq!(label("Sketch.excalidraw.md"), "Sketch.excalidraw");
        assert_eq!(label("missing:ghost"), "ghost");
    }
}
