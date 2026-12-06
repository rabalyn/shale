//! The one place where tests make a link to a folder (a symbolic link, on Windows a junction): path_tests, import/addon_tests, zammad/sync_tests
//! and migrate_tests share it, so the shell call that makes a junction is written once (DEV-049).

use std::path::Path;

/// A link (a junction on Windows, which needs no privilege) at `link` to the folder `target`; false, with the reason said,
/// where the system does not let a test make one.
#[cfg(test)]
pub fn link_dir(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link).is_ok();
    #[cfg(windows)]
    let made = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(target).output().is_ok_and(|o| o.status.success());
    if !made {
        println!("skipped: this system does not let the test make a link from {} to {}", link.display(), target.display());
    }
    made
}
