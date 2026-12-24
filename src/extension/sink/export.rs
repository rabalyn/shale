//! The mode `files` of a run (EXT-133): `shale export <alias> <out>` is a run in which the helper writes what it would send into its output folder
//! and the host copies that folder to the folder the person named, reading no network. The helper never sees `<out>`; the host never overwrites a
//! file there, and a link in the output folder is not followed (the helper is hostile input, EXT-136).

use crate::git::TreeGuard;
use crate::vault::ExportPlace;
use std::path::Path;

/// Copy the folders and plain files of `from` below `to` (made when it is not there), never over a file that is there. How many files were copied.
/// What goes into the vault at `vault` is written under `tree`, the guard of its files (SYNC-160); without it nothing is made there.
pub fn copy_output(tree: Option<&TreeGuard>, vault: &Path, from: &Path, to: &Path) -> Result<usize, String> {
    ExportPlace::of(vault, to, tree).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(to).map_err(|e| format!("{} could not be made ({e})", to.display()))?;
    let mut copied = 0;
    let entries = std::fs::read_dir(from).map_err(|e| format!("the output of the add-on could not be read ({e})"))?;
    for entry in entries.flatten() {
        let (src, dest) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().map_err(|e| format!("{} could not be read ({e})", dest.display()))?;
        if kind.is_symlink() {
            return Err(format!("{} is a link: the output of the add-on is not copied", entry.file_name().to_string_lossy()));
        }
        if kind.is_dir() {
            copied += copy_output(tree, vault, &src, &dest)?;
        } else if kind.is_file() {
            ExportPlace::of(vault, &dest, tree).map_err(|e| e.to_string())?;
            crate::fsutil::copy_new_plain(&src, &dest).map_err(|e| format!("{} could not be written ({e}): nothing is written over a file that is there", dest.display()))?;
            copied += 1;
        }
    }
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SYNC-160, SYNC-149
    #[test]
    fn sync_160_the_output_of_a_sink_is_not_copied_into_the_vault_without_its_lock() {
        let (vault, out) = (test_dir::TestDir::new("sink-export-vault"), test_dir::TestDir::new("sink-export-out"));
        std::fs::write(out.join("page.txt"), "x").unwrap();
        let to = vault.join("Exported");
        assert!(copy_output(None, &vault, &out, &to).is_err());
        assert!(!to.exists(), "nothing was made");
        let held = crate::git::TreeLock::for_vault(&vault).try_hold().unwrap();
        assert_eq!(copy_output(Some(&held), &vault, &out, &to), Ok(1));
        // outside every vault no lock is needed
        let elsewhere = test_dir::TestDir::new("sink-export-elsewhere");
        assert_eq!(copy_output(None, &vault, &out, &elsewhere.join("new")), Ok(1));
    }

    // spec: EXT-484
    #[cfg(unix)]
    #[test]
    fn ext_484_a_file_the_helper_marked_executable_is_exported_as_a_plain_file() {
        use std::os::unix::fs::PermissionsExt;
        let (vault, out) = (test_dir::TestDir::new("sink-export-mode-vault"), test_dir::TestDir::new("sink-export-mode-out"));
        std::fs::write(out.join("run.sh"), "x").unwrap();
        std::fs::set_permissions(out.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let elsewhere = test_dir::TestDir::new("sink-export-mode-to");
        assert_eq!(copy_output(None, &vault, &out, &elsewhere.join("new")), Ok(1));
        assert_eq!(std::fs::metadata(elsewhere.join("new").join("run.sh")).unwrap().permissions().mode() & 0o111, 0);
    }
}
