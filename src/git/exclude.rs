//! A line in the repository's own `info/exclude` for the file of this device (SYNC-235): a git that knows nothing of it (an older
//! Shale, `git add .` by hand) leaves it out too. The file is never synced, unlike a `.gitignore`.

use std::io;
use std::path::{Path, PathBuf};

/// The private session state and its copies, in the vault at any depth of the work tree.
const LINE: &str = "**/.shale/state-private*";

/// Put the line in the repository of the vault: its own `.git`, or the one of a folder around it. Only the missing line is added. A
/// line that cannot be written is logged and nothing else (the sync leaves the file out by itself). False: the vault is in no
/// repository, so there is nothing to do yet.
pub fn private_state(vault: &Path) -> bool {
    let vault = crate::known_vaults::canonical(vault);
    let Some(git_dir) = vault.ancestors().find_map(super::known::git_dir) else { return false };
    let common = common_dir(&git_dir);
    // (a `.git` file that came with the folder may name any folder: only one that is a git folder is written to)
    if common.join("HEAD").is_file() {
        if let Err(e) = add_line(&common) {
            tracing::warn!("the private session state could not be excluded in {}: {e}", common.display());
        }
    }
    true
}

/// The folder of the files that all work trees of a repository share, `info/exclude` among them.
fn common_dir(git_dir: &Path) -> PathBuf {
    let named = crate::fsutil::read_to_string(git_dir.join("commondir")).unwrap_or_default();
    match named.trim() {
        "" => git_dir.to_path_buf(),
        name => git_dir.join(name),
    }
}

fn add_line(common: &Path) -> io::Result<()> {
    let info = common.join("info");
    let path = info.join("exclude");
    // neither `info` nor the file is followed out of the git folder
    crate::fsutil::ensure_no_links(common, &path)?;
    let old = match crate::fsutil::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let Some(new) = with_line(old.as_deref().unwrap_or_default()) else { return Ok(()) };
    match old {
        None => {
            std::fs::create_dir_all(&info)?;
            crate::fsutil::create_new(&path, &new)
        }
        Some(old) => match crate::fsutil::replace_existing_if_unchanged_in(common, &path, &old, &new)? {
            crate::fsutil::Replaced::Done => Ok(()),
            other => Err(io::Error::other(format!("{} was changed meanwhile: {other:?}", path.display()))),
        },
    }
}

/// `old` with the line at its end; None when it is there. Every byte of `old` stays.
fn with_line(old: &[u8]) -> Option<Vec<u8>> {
    if old.split(|&b| b == b'\n').any(|l| l.strip_suffix(b"\r").unwrap_or(l) == LINE.as_bytes()) {
        return None;
    }
    let end: &[u8] = if old.windows(2).any(|w| w == b"\r\n") { b"\r\n" } else { b"\n" };
    let mut new = old.to_vec();
    if !new.is_empty() && !new.ends_with(b"\n") {
        new.extend_from_slice(end);
    }
    new.extend_from_slice(LINE.as_bytes());
    new.extend_from_slice(end);
    Some(new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::Git;
    use std::ffi::{OsStr, OsString};

    /// A git without the settings of this computer.
    fn git() -> Git {
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let env = [("GIT_CONFIG_GLOBAL", null), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_AUTHOR_NAME", "t"), ("GIT_AUTHOR_EMAIL", "t@localhost"), ("GIT_COMMITTER_NAME", "t"), ("GIT_COMMITTER_EMAIL", "t@localhost")];
        Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() }
    }

    fn run(dir: &Path, args: &[&str]) -> String {
        run_in(dir, dir, args)
    }

    /// Git for the folder `repo`, started in `root`: git may write below the folder it is started in only, and a linked work tree
    /// or a separate git folder writes beside its own.
    fn run_in(root: &Path, repo: &Path, args: &[&str]) -> String {
        let mut args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        args.splice(0..0, [OsStr::new("-C"), repo.as_os_str()]);
        let out = git().run(root, &args).unwrap();
        assert!(out.ok, "git {args:?}: {}", out.stderr);
        out.text()
    }

    fn put(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(path, bytes).unwrap();
    }

    /// The vault with a note and the private file; what a plain `git add -A` in `repo` takes.
    fn added(root: &Path, repo: &Path, vault: &Path) -> String {
        put(&vault.join("Note.md"), b"n\n");
        put(&vault.join(".shale/state-private.json"), b"{}\n");
        run_in(root, repo, &["add", "-A"]);
        run_in(root, repo, &["ls-files"])
    }

    // spec: SYNC-235
    #[test]
    fn sync_235_the_exclude_line_is_added_once_and_every_other_byte_stays() {
        let d = test_dir::TestDir::new("exclude-bytes");
        run(&d, &["init", "--quiet"]);
        let path = d.join(".git/info/exclude");
        let old: &[u8] = b"# mine\r\n*.tmp\r\n\xff\xfe\r\nlast";
        put(&path, old);
        assert!(private_state(&d));
        let new = crate::fsutil::read(&path).unwrap();
        assert_eq!(new, [old, b"\r\n", LINE.as_bytes(), b"\r\n"].concat());
        assert!(private_state(&d));
        assert_eq!(crate::fsutil::read(&path).unwrap(), new);
        assert_eq!(added(&d, &d, &d).trim(), "Note.md");
    }

    // spec: SYNC-235
    #[test]
    fn sync_235_the_exclude_line_goes_to_the_common_folder_of_a_worktree_and_to_a_separate_git_folder() {
        let d = test_dir::TestDir::new("exclude-worktree");
        let (main, tree) = (d.join("main"), d.join("tree"));
        std::fs::create_dir_all(&main).unwrap();
        run(&main, &["init", "--quiet"]);
        run(&main, &["commit", "--quiet", "--allow-empty", "-m", "start"]);
        run_in(&d, &main, &["worktree", "add", "--quiet", "-b", "other", "../tree"]);
        assert!(private_state(&tree));
        assert!(crate::fsutil::read_to_string(main.join(".git/info/exclude")).unwrap().contains(LINE));
        assert_eq!(added(&d, &tree, &tree).trim(), "Note.md");

        let (vault, kept) = (d.join("vault"), d.join("kept.git"));
        std::fs::create_dir_all(&vault).unwrap();
        run_in(&d, &vault, &["init", "--quiet", "--separate-git-dir", "../kept.git"]);
        assert!(private_state(&vault));
        assert!(crate::fsutil::read_to_string(kept.join("info/exclude")).unwrap().contains(LINE));
        assert_eq!(added(&d, &vault, &vault).trim(), "Note.md");
    }

    // spec: SYNC-235
    #[test]
    fn sync_235_the_exclude_line_matches_in_a_vault_below_the_root_of_its_repository() {
        let d = test_dir::TestDir::new("exclude-below");
        run(&d, &["init", "--quiet"]);
        let vault = d.join("a").join("notes");
        std::fs::create_dir_all(&vault).unwrap();
        assert!(private_state(&vault));
        assert_eq!(added(&d, &d, &vault).trim(), "a/notes/Note.md");
    }

    // spec: SYNC-235
    #[cfg(unix)]
    #[test]
    fn sync_235_a_link_in_the_place_of_the_exclude_file_is_not_followed() {
        let d = test_dir::TestDir::new("exclude-link");
        let vault = d.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        run(&vault, &["init", "--quiet"]);
        let outside = d.join("outside");
        put(&outside, b"mine\n");
        let path = vault.join(".git/info/exclude");
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        assert!(private_state(&vault));
        assert_eq!(crate::fsutil::read(&outside).unwrap(), b"mine\n");
    }
}
