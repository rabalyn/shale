//! Which vault a command acts on (CLI-004).

use std::path::{Path, PathBuf};

/// Folders that mark a vault (Shale's own, and Obsidian's).
const MARKERS: [&str; 2] = [".shale", ".obsidian"];

/// Why no vault could be chosen.
#[derive(Debug, PartialEq, Eq)]
pub enum NoVault {
    /// `--vault` names something that is no folder
    NotAFolder(PathBuf),
    /// nothing applies
    None,
}

impl NoVault {
    pub fn message(&self) -> String {
        match self {
            NoVault::NotAFolder(p) => format!("{} is not a folder", p.display()),
            NoVault::None => "no vault to act on: use --vault <folder>, a path inside a vault, or run it in a vault folder".to_string(),
        }
    }
}

/// The vault `path` is in: its nearest folder (itself included) with a `.shale` or `.obsidian` folder.
pub fn holding(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|dir| MARKERS.iter().any(|m| dir.join(m).is_dir())).map(Path::to_path_buf)
}

/// Whether two paths are the same folder (links followed, as far as they exist).
pub fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || std::fs::canonicalize(a).ok().is_some_and(|a| std::fs::canonicalize(b).ok() == Some(a))
}

/// `path`, a file or folder inside the vault whose stored path is `root`, named below `root`: the folder of `path` that is the vault
/// (links followed) gives way to `root`, and what is below it stays as written (a link inside the vault is not followed here).
/// A path that does not lie in the vault comes back as it is.
pub fn rebased(root: &Path, path: &Path) -> PathBuf {
    path.ancestors().find(|a| same_folder(a, root)).and_then(|a| path.strip_prefix(a).ok()).map_or_else(|| path.to_path_buf(), |rest| root.components().chain(rest.components()).collect())
}

/// `path` made absolute and with `.`/`..` removed, as a command run in `cwd` means it. A link is not followed.
pub fn absolute(path: &Path, cwd: &Path) -> PathBuf {
    let joined = if path.is_absolute() { path.to_path_buf() } else { cwd.join(path) };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The vault, the first of these that applies (CLI-004): `explicit` (`--vault`); the vault that holds
/// `source` (a folder with no vault above it is a vault itself, BOOK-011); the vault that holds `cwd`;
/// the vault the running Shale has open. A command never falls back to the vault opened last.
pub fn resolve(explicit: Option<&Path>, source: Option<&Path>, cwd: &Path, running: Option<&Path>) -> Result<PathBuf, NoVault> {
    if let Some(v) = explicit {
        let v = absolute(v, cwd);
        return if v.is_dir() { Ok(v) } else { Err(NoVault::NotAFolder(v)) };
    }
    if let Some(source) = source {
        let source = absolute(source, cwd);
        if let Some(v) = holding(&source) {
            return Ok(v);
        }
        if source.is_dir() {
            return Ok(source);
        }
    }
    if let Some(v) = holding(cwd) {
        return Ok(v);
    }
    running.map(Path::to_path_buf).ok_or(NoVault::None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TestDir;

    fn tree() -> TestDir {
        let d = TestDir::new("cli-vault");
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        std::fs::create_dir_all(d.join("v/Deep/er")).unwrap();
        std::fs::create_dir_all(d.join("plain/sub")).unwrap();
        std::fs::write(d.join("v/Deep/n.md"), "x").unwrap();
        d
    }

    // spec: CLI-004
    #[test]
    fn cli_004_the_option_wins_and_must_be_a_folder() {
        let d = tree();
        assert_eq!(resolve(Some(&d.join("plain")), Some(&d.join("v/Deep")), &d.join("v"), None), Ok(d.join("plain")));
        assert_eq!(resolve(Some(&d.join("nope")), None, &d, None), Err(NoVault::NotAFolder(d.join("nope"))));
        assert!(NoVault::NotAFolder(d.join("nope")).message().contains("is not a folder"));
        // a relative one is read from the current folder
        assert_eq!(resolve(Some(Path::new("plain/sub/..")), None, &d, None), Ok(d.join("plain")));
    }

    // spec: CLI-004
    #[test]
    fn cli_004_then_the_vault_of_the_source_path_then_of_the_current_folder_then_the_running_one() {
        let d = tree();
        assert_eq!(resolve(None, Some(&d.join("v/Deep/n.md")), &d.join("plain"), None), Ok(d.join("v")), "a note in a vault");
        assert_eq!(resolve(None, Some(Path::new("Deep/er")), &d.join("v"), None), Ok(d.join("v")), "a relative path");
        assert_eq!(resolve(None, Some(&d.join("plain/sub")), &d.join("v"), None), Ok(d.join("plain/sub")), "a folder outside any vault is a vault (BOOK-011)");
        assert_eq!(resolve(None, None, &d.join("v/Deep/er"), None), Ok(d.join("v")), "the current folder is in a vault");
        assert_eq!(resolve(None, Some(&d.join("plain/none.md")), &d.join("v"), None), Ok(d.join("v")), "a source that is no folder falls through");
        assert_eq!(resolve(None, None, &d.join("plain"), Some(&d.join("running"))), Ok(d.join("running")));
    }

    // spec: CLI-004
    #[test]
    fn cli_004_without_any_it_is_an_error_that_names_the_options() {
        let d = tree();
        let e = resolve(None, None, &d.join("plain"), None).unwrap_err();
        assert_eq!(e, NoVault::None);
        assert!(e.message().contains("--vault <folder>"), "{}", e.message());
    }

    // spec: CLI-004 (unix: a link to a folder needs no right there; Windows asks for one)
    #[cfg(unix)]
    #[test]
    fn cli_004_a_path_given_through_a_link_to_the_vault_is_named_below_its_stored_path() {
        let d = tree();
        let (root, link) = (crate::known_vaults::canonical(&d.join("v")), d.join("link"));
        std::os::unix::fs::symlink(d.join("v"), &link).unwrap();
        std::os::unix::fs::symlink(d.join("plain"), d.join("v/out")).unwrap();
        assert_eq!(rebased(&root, &link), root);
        assert_eq!(rebased(&root, &link.join("Deep/n.md")), root.join("Deep").join("n.md"));
        // a link inside the vault stays as written, and a path outside comes back as it is
        assert_eq!(rebased(&root, &link.join("out/sub")), root.join("out").join("sub"));
        assert_eq!(rebased(&root, &d.join("plain")), d.join("plain"));
    }

    // spec: CLI-004
    #[test]
    fn cli_004_a_dot_dot_is_resolved_without_following_links() {
        let d = tree();
        assert_eq!(absolute(Path::new("a/../b/./c"), &d), d.join("b").join("c"));
        assert_eq!(absolute(&d.join("y").join("z").join(".."), &d), d.join("y"));
    }
}
