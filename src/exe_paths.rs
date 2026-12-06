//! Finding and measuring programs and their folders, for the code that runs a program Shale
//! installed or the person has (the managed TeX and git installs). A core helper, so the git service
//! needs nothing from an add-on (EXT-093).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// `PATH` with `dir` in front, and without its empty and relative entries (SEC-083).
pub fn path_with(dir: &Path) -> OsString {
    path_with_in(dir, &std::env::var_os("PATH").unwrap_or_default())
}

/// [`path_with`] for the `PATH` value `old`.
pub(crate) fn path_with_in(dir: &Path, old: &OsStr) -> OsString {
    let old = crate::program::clean_path(old);
    let all = std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&old));
    std::env::join_paths(all).unwrap_or(old)
}

/// The name of a program file (`lualatex.exe` on Windows).
pub fn exe_name(program: &str) -> String {
    format!("{program}{}", std::env::consts::EXE_SUFFIX)
}

/// The folder in `path_var` (a `PATH`) that has this program.
pub fn find_in_path(program: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let name = exe_name(program);
    std::env::split_paths(path_var?).filter(|d| d.is_absolute()).find(|d| d.join(&name).is_file())
}

/// The size of all files below a folder; links are not followed.
pub fn folder_bytes(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(e.path());
            } else if t.is_file() {
                total += e.metadata().map_or(0, |m| m.len());
            }
        }
    }
    total
}
