//! The folders of a vault that cannot be read (DATA-063). The scan takes such a folder for an empty one, which is right for a window that looks again a
//! moment later. What is made of the whole vault and takes the place of something earlier (a site, a push) must not: the notes in it would look deleted.

use super::rel_to_string;
use std::io;
use std::path::{Path, PathBuf};

/// Look into every folder of the vault at `root` that the scan reads. An error names the first that cannot be read now (a drive that fails, a share that
/// does not answer). Those the person may not read come back as words to say: they are that way at every look (`lost+found` of a drive), and stop nothing.
pub(crate) fn refuse(root: &Path) -> Result<Vec<String>, String> {
    let mut told = Vec::new();
    let mut left = vec![PathBuf::new()];
    while let Some(rel) = left.pop() {
        match folders_in(&root.join(&rel)) {
            Ok(names) => left.extend(names.into_iter().map(|n| rel.join(n))),
            // it went since its name was read: that is a deletion
            Err(e) if e.kind() == io::ErrorKind::NotFound && !rel.as_os_str().is_empty() => {}
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && !rel.as_os_str().is_empty() => told.push(format!("the folder \"{}\" may not be read, so nothing of it is taken", rel_to_string(&rel))),
            Err(e) => {
                let what = if rel.as_os_str().is_empty() { "the folder of the vault".to_string() } else { format!("the folder \"{}\"", rel_to_string(&rel)) };
                return Err(format!("{what} cannot be read now ({e}), so nothing is made or sent: its notes and files would look deleted. Try again when it can be read"));
            }
        }
    }
    told.sort();
    Ok(told)
}

/// The names of the folders in `dir` that the scan goes into: not a hidden one, not a link.
fn folders_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    #[cfg(test)]
    testing::fails(dir)?;
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with('.') && entry.file_type()?.is_dir() {
            out.push(PathBuf::from(name));
        }
    }
    Ok(out)
}

/// A folder that fails to be read, on the thread of the test.
#[cfg(test)]
pub(crate) mod testing {
    use std::cell::RefCell;
    use std::io;
    use std::path::{Path, PathBuf};

    thread_local! {
        static FAILS: RefCell<Option<(PathBuf, io::ErrorKind)>> = const { RefCell::new(None) };
    }

    pub(crate) fn fail(dir: Option<(&Path, io::ErrorKind)>) {
        FAILS.with(|f| *f.borrow_mut() = dir.map(|(d, k)| (d.to_path_buf(), k)));
    }

    pub(super) fn fails(dir: &Path) -> io::Result<()> {
        FAILS.with(|f| match &*f.borrow() {
            Some((d, kind)) if d == dir => Err((*kind).into()),
            _ => Ok(()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DATA-063
    #[test]
    fn data_063_a_folder_that_cannot_be_read_is_named_and_one_that_may_not_be_read_or_went_is_no_reason_to_stop() {
        let d = test_dir::TestDir::new("unread-folders");
        std::fs::create_dir_all(d.join("A/Deep")).unwrap();
        std::fs::create_dir_all(d.join(".hidden")).unwrap();
        assert_eq!(refuse(&d), Ok(vec![]));
        let with = |dir: &Path, kind| {
            testing::fail(Some((dir, kind)));
            let r = refuse(&d);
            testing::fail(None);
            r
        };
        let why = with(&d.join("A").join("Deep"), io::ErrorKind::TimedOut).unwrap_err();
        assert!(why.contains("the folder \"A/Deep\" cannot be read now"), "{why}");
        assert_eq!(with(&d.join("A"), io::ErrorKind::PermissionDenied).unwrap(), ["the folder \"A\" may not be read, so nothing of it is taken"]);
        assert_eq!(with(&d.join("A"), io::ErrorKind::NotFound), Ok(vec![]));
        assert_eq!(with(&d.join(".hidden"), io::ErrorKind::TimedOut), Ok(vec![]), "the scan does not look into it");
        for kind in [io::ErrorKind::NotFound, io::ErrorKind::PermissionDenied] {
            assert!(with(&d, kind).unwrap_err().contains("the folder of the vault"), "{kind:?}");
        }
    }
}
