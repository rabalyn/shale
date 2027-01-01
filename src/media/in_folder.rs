//! A file saved into a folder the caller names (the chat archive's `data/<YYYY>/<MM>/<note> files/`,
//! ADDON-014), private to the owner (SEC-048). The folder is checked by the caller (ADDON-006); here
//! it is only made, never through a link (SEC-047), and a taken name is never overwritten.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// How many numbered names are tried before a save gives up with an error (SEC-056).
const MAX_TRIES: u32 = 10_000;

/// The `i`th name of a file called `name` in a folder: `name`, `name 2`, `name 3` … before its extension,
/// portable (VAULT-026) and inside the links (`[[…]]`) of a note.
fn numbered(name: &str, i: u32) -> String {
    let clean = super::outside_file_name(name);
    let safe = crate::fsutil::portable_name(&crate::markdown::link_safe_name(&clean), crate::fsutil::MADE_NAME_MAX);
    let safe = if safe.trim().is_empty() { "file".to_string() } else { safe };
    if i <= 1 {
        return safe;
    }
    let stem = Path::new(&safe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = Path::new(&safe).extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let suffix = format!(" {i}");
    let stem = crate::fsutil::portable_name(&stem, crate::fsutil::MADE_NAME_MAX.saturating_sub(ext.len() + suffix.len()));
    format!("{stem}{suffix}{ext}")
}

/// Save `data` as a file called `name` in the vault folder `dir` (vault-relative, made when missing; a number is
/// added when the name is taken) with mode 0600. With `reuse`, a file of that name (or of a numbered variant) that
/// holds exactly these bytes is kept and nothing is written: what an earlier, interrupted save left (CHAT-425).
/// Returns the vault-relative path, and true when it was there already. The file comes from a server, so
/// its name gets the harmless suffix of a type that does not open at once and a new file is marked as
/// downloaded (SEC-091).
pub fn save_private(tree: &crate::git::TreeGuard, vault_root: &Path, dir: &Path, name: &str, data: &[u8], reuse: bool) -> io::Result<(PathBuf, bool)> {
    tree.covers(vault_root)?;
    // the folder is never reached through a link (SEC-047)
    crate::vault::write_path(vault_root, &vault_root.join(dir))?;
    let name = crate::opener::remote_file_name(name);
    for i in 1..=MAX_TRIES {
        let rel = dir.join(numbered(&name, i));
        let abs = vault_root.join(&rel);
        // a link is no file to reuse (SEC-056): it is stepped over like anything else that is there
        match fs::symlink_metadata(&abs) {
            Ok(m) if reuse && m.is_file() && m.len() == data.len() as u64 && crate::fsutil::read(&abs)? == data => return Ok((rel, true)),
            Ok(_) => continue,
            Err(_) => {}
        }
        crate::fsutil::make_dirs_in(vault_root, &vault_root.join(dir))?;
        match crate::fsutil::create_new_private(&abs, data) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            r => {
                r?;
                // marked as coming from outside, so the system asks before it runs anything (SEC-091)
                let _ = crate::opener::mark_downloaded(&abs, None);
                return Ok((rel, false));
            }
        }
    }
    Err(io::Error::other("no free name for the file"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: ADDON-014, CHAT-425
    #[test]
    fn a_file_is_saved_in_the_folder_named_a_taken_name_gets_a_number_and_equal_bytes_are_reused() {
        let d = test_dir::TestDir::new("media-in-folder");
        let dir = Path::new("addons").join("Chat").join("data").join("2026").join("11").join("Dev 2026-11-27 files");
        let (a, again) = save_private(crate::git::TreeGuard::shared_test(), &d, &dir, "a/b.png", b"one", false).unwrap();
        assert_eq!((a.as_path(), again), (dir.join("a_b.png").as_path(), false));
        let (b, _) = save_private(crate::git::TreeGuard::shared_test(), &d, &dir, "a/b.png", b"two", true).unwrap();
        assert_eq!(b, dir.join("a_b 2.png"), "another content: another name, nothing overwritten");
        assert_eq!(fs::read(d.join(&a)).unwrap(), b"one");
        let (c, again) = save_private(crate::git::TreeGuard::shared_test(), &d, &dir, "a/b.png", b"two", true).unwrap();
        assert_eq!((c, again), (b, true), "an interrupted save's file is reused");
        let (n, _) = save_private(crate::git::TreeGuard::shared_test(), &d, &dir, "notes.md", b"x", false).unwrap();
        assert_eq!(n, dir.join("notes.md.txt"), "a file from outside is never a note (SEC-041)");
    }

    // spec: SEC-091
    #[test]
    fn sec_091_a_chat_file_of_a_type_that_does_not_open_at_once_gets_the_download_suffix_and_a_picture_keeps_its_name() {
        let d = test_dir::TestDir::new("media-in-folder-suffix");
        let dir = Path::new("addons").join("Chat").join("data").join("2026").join("11").join("Dev files");
        let (a, _) = save_private(crate::git::TreeGuard::shared_test(), &d, &dir, "setup.pyz", b"x", false).unwrap();
        assert_eq!(a, dir.join("setup.pyz.download"));
        let (b, again) = save_private(crate::git::TreeGuard::shared_test(), &d, &dir, "setup.pyz", b"x", true).unwrap();
        assert_eq!((b, again), (a.clone(), true), "an interrupted save's file is found under its suffixed name");
        let (c, _) = save_private(crate::git::TreeGuard::shared_test(), &d, &dir, "scan.pdf", b"x", false).unwrap();
        assert_eq!(c, dir.join("scan.pdf"));
        // Windows: the file carries the Zone.Identifier stream of a download
        #[cfg(windows)]
        {
            let mut stream = d.join(&a).into_os_string();
            stream.push(":Zone.Identifier");
            assert!(fs::read_to_string(stream).unwrap().contains("ZoneId=3"));
        }
    }

    // spec: SEC-048
    #[cfg(unix)]
    #[test]
    fn sec_048_a_chat_file_is_saved_readable_by_the_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = test_dir::TestDir::new("media-in-folder-private");
        let (rel, _) = save_private(crate::git::TreeGuard::shared_test(), &d, Path::new("addons/Chat/data/2026/01/x files"), "pic.png", b"x", false).unwrap();
        assert_eq!(fs::metadata(d.join(rel)).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // spec: SEC-056
    #[test]
    fn sec_056_a_dangling_link_as_the_next_free_name_does_not_loop_and_is_not_reused() {
        let d = test_dir::TestDir::new("media-in-folder-dangling");
        let dir = Path::new("data");
        fs::create_dir_all(d.join(dir)).unwrap();
        let gone = d.join("gone");
        if !crate::fsutil::try_link(&gone, &d.join(dir).join("pic.png")) {
            println!("sec_056: no link can be made here, skipped");
            return;
        }
        let (rel, again) = save_private(crate::git::TreeGuard::shared_test(), &d, dir, "pic.png", b"x", true).unwrap();
        assert_eq!((rel.as_path(), again), (dir.join("pic 2.png").as_path(), false), "the link's name is taken");
        assert!(!gone.exists(), "nothing was written behind the link");
    }

    // spec: ADDON-014
    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_a_link_is_never_written_through() {
        let d = test_dir::TestDir::new("media-in-folder-link");
        let out = test_dir::TestDir::new("media-in-folder-out");
        fs::create_dir_all(d.join("data")).unwrap();
        std::os::unix::fs::symlink(&*out, d.join("data").join("2026")).unwrap();
        assert!(save_private(crate::git::TreeGuard::shared_test(), &d, Path::new("data/2026/11"), "a.png", b"x", false).is_err());
        assert_eq!(fs::read_dir(&*out).unwrap().count(), 0);
    }
}
