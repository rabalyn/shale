//! The policies of the programs that work on outside files (SEC-060, SEC-B13): pandoc (the Word import and export),
//! ffmpeg and ffprobe (the player), the screen recorder's ffmpeg. Each is a pure function from what the caller knows
//! (the program, the files it is given, the folder it writes in) to a [`Policy`], so it is tested on every system;
//! how a policy is kept is [`crate::sandbox`]'s business. The rule of them all: the program reads the folders of the
//! system, its own install folder and the files it is named, writes only where it is told to, and has no network.

pub mod git;

use super::{Budget, Env, Policy};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The folders of the system that programs and their libraries live in, and that hold nothing of the user's.
const SYSTEM_READ: [&str; 14] = ["/usr", "/lib", "/lib32", "/lib64", "/libx32", "/bin", "/sbin", "/etc", "/opt", "/nix", "/gnu", "/var/lib", "/var/cache/fontconfig", "/dev"];

/// The folders of macOS (and of Homebrew and MacPorts) that programs and their libraries live in; only read on macOS.
const MACOS_READ: [&str; 8] = ["/System", "/Library", "/private/etc", "/private/var/db", "/opt/homebrew", "/opt/local", "/Applications", "/Volumes"];

/// The variables of Shale's environment that these programs get: where programs are, the language and the clock, the
/// runtime options of pandoc's heap limit (`GHCRTS`), and what Windows needs to start any program. Nothing else, so
/// no token or key of Shale's environment reaches them.
const KEEP_ENV: [&str; 11] = ["PATH", "LANG", "LANGUAGE", "LC_ALL", "LC_CTYPE", "TZ", "GHCRTS", "SOURCE_DATE_EPOCH", "SystemRoot", "TEMP", "TMP"];

/// What a pandoc run that reads and writes no file of its own may use up while it asks (`--version`, the default
/// reference document), in CPU seconds.
const QUERY_SECS: u64 = 20;

/// The folders of the system that a confined program reads (the TeX compile uses the same).
pub fn system_read() -> Vec<PathBuf> {
    let mut read: Vec<PathBuf> = SYSTEM_READ.iter().map(PathBuf::from).collect();
    if cfg!(target_os = "macos") {
        read.extend(MACOS_READ.iter().map(PathBuf::from));
    }
    read
}

fn clean_env() -> Env {
    Env::Clean(KEEP_ENV.iter().map(std::ffi::OsString::from).collect())
}

/// The folder the program `program` is installed in, the folder of its real file when `program` is a link, and its
/// `share/pandoc` data (a program that is not in a system folder reads its libraries and data from there). A bare
/// name (`ffmpeg`) is looked up where Shale looks for programs.
pub fn install_dirs(program: &Path) -> Vec<PathBuf> {
    let found;
    let program = if program.is_absolute() {
        program
    } else {
        let Some(name) = program.to_str() else { return vec![] };
        let Some(p) = crate::program::find_in(name, &crate::program::search_dirs(&[])) else { return vec![] };
        found = p;
        &found
    };
    let real = program.canonicalize().ok();
    let mut dirs: Vec<PathBuf> = [Some(program), real.as_deref()].into_iter().flatten().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
    // `<root>/bin/pandoc` with `<root>/share/pandoc` (a relocatable install)
    for root in dirs.clone().iter().filter_map(|d| d.parent()) {
        let data = root.join("share").join("pandoc");
        if data.is_dir() {
            dirs.push(data);
        }
    }
    dirs.dedup();
    dirs
}

/// Folders that the stand-in programs of tests write their records in (a test's stand-in for pandoc notes its
/// arguments in a file of the test's folder, which no real program is allowed to write); every policy built while
/// the entry is there gets them. An entry is removed when its [`TestWrite`] guard is dropped.
#[cfg(all(test, unix))]
static TEST_WRITE: std::sync::Mutex<Vec<(u64, PathBuf)>> = std::sync::Mutex::new(Vec::new());

#[cfg(all(test, unix))]
static TEST_WRITE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The permission of [`allow_writes_in_tests`]; dropping it takes back exactly that folder.
#[cfg(all(test, unix))]
#[must_use = "the folder is allowed only while the guard lives"]
pub struct TestWrite(u64);

#[cfg(all(test, unix))]
impl Drop for TestWrite {
    fn drop(&mut self) {
        TEST_WRITE.lock().unwrap_or_else(|e| e.into_inner()).retain(|(id, _)| *id != self.0);
    }
}

#[cfg(all(test, unix))]
std::thread_local! {
    static HELD: std::cell::RefCell<Vec<TestWrite>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Let the programs of the policies built from now on write in `dir` too (for the records of a stand-in program),
/// until the guard is dropped.
#[cfg(all(test, unix))]
pub fn allow_writes_in_tests(dir: &Path) -> TestWrite {
    let id = TEST_WRITE_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    TEST_WRITE.lock().unwrap_or_else(|e| e.into_inner()).push((id, dir.to_path_buf()));
    TestWrite(id)
}

/// [`allow_writes_in_tests`] for as long as the calling thread lives, which is one test: the helper that makes a
/// stand-in program cannot hand the guard to the test, and the permission ends with the test's thread.
#[cfg(all(test, unix))]
pub fn allow_writes_for_this_test(dir: &Path) {
    let guard = allow_writes_in_tests(dir);
    HELD.with(|h| h.borrow_mut().push(guard));
}

#[cfg(all(test, unix))]
fn test_writes() -> Vec<PathBuf> {
    TEST_WRITE.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, d)| d.clone()).collect()
}

#[cfg(not(all(test, unix)))]
fn test_writes() -> Vec<PathBuf> {
    Vec::new()
}

/// The base of every policy: the system folders and the install folders of `program`; `/dev/null` is writable.
fn base(program: &Path) -> Policy {
    let mut read = system_read();
    read.extend(install_dirs(program));
    let write = std::iter::once(PathBuf::from("/dev/null")).chain(test_writes()).collect();
    Policy { read, write, env: clean_env(), ..Policy::default() }
}

/// Put the private folder `home` in the environment of `cmd` as the home and the temporary folder, so a program
/// that wants a cache or a configuration finds an empty one that is its own (it must be in the policy's `write`).
pub fn private_home(cmd: &mut Command, home: &Path) {
    for name in ["HOME", "USERPROFILE", "TMPDIR", "TEMP", "TMP", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"] {
        cmd.env(name, home);
    }
}

/// pandoc asked something that needs no file (`--version`, `--print-default-data-file`): it writes nothing.
pub fn pandoc_query(pandoc: &Path) -> Policy {
    Policy { budget: Budget { cpu_secs: Some(QUERY_SECS), ..Budget::default() }, ..base(pandoc) }
}

/// The Word import (IMP-035): pandoc reads the Word file `input` (the tagged copy is in `work`), the Lua filter and
/// the system, and writes in `work`, the import's temporary folder (the pictures, the note, its own home). `limit`
/// is the time the import allows; the CPU budget is the same.
pub fn pandoc_import(pandoc: &Path, input: &Path, filter: &Path, work: &Path, limit: Duration) -> Policy {
    let mut p = base(pandoc);
    p.read.extend([input.to_path_buf(), filter.to_path_buf()]);
    p.write.push(work.to_path_buf());
    p.budget = Budget { cpu_secs: Some(limit.as_secs().max(1)), ..Budget::default() };
    p
}

/// The Word export (DOCX-002): pandoc reads the system, the vault (the pictures of the note, which the filter vets,
/// SEC-038), the folders `pictures` of the web pictures that Shale wrote, and its work folder `work` (the note, the
/// filter, the reference document, the bibliography), and writes only in `work`.
pub fn pandoc_export(pandoc: &Path, vault: &Path, pictures: &[PathBuf], work: &Path, limit: Duration) -> Policy {
    let mut p = base(pandoc);
    p.read.push(vault.to_path_buf());
    p.read.extend(pictures.iter().cloned());
    p.write.push(work.to_path_buf());
    p.budget = Budget { cpu_secs: Some(limit.as_secs().max(1)), ..Budget::default() };
    p
}

/// ffmpeg or ffprobe (MEDIA-009): reads the one file `input` and the system, writes nothing (its output is a pipe).
pub fn media(program: &Path, input: &Path) -> Policy {
    let mut p = base(program);
    p.read.push(std::path::absolute(input).unwrap_or_else(|_| input.to_path_buf()));
    p
}

/// The recorder's ffmpeg (DEV-019): reads the system, writes in the folder `out` of the clip, takes frames on a pipe.
pub fn recorder(program: &Path, out: &Path) -> Policy {
    let mut p = base(program);
    p.write.push(std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf()));
    p
}

#[cfg(test)]
#[path = "policies_tests.rs"]
mod tests;
