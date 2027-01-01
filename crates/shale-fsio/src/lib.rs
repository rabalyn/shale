//! The one implementation of the safe file functions, for the program and for the add-ons (DATA-004, DATA-010, #1366).
//!
//! "We never lose or corrupt data" (ADR-0003): a crash, a full disk or a second writer must never leave a half-written file.
//! Every write of a file of the person goes through these functions, in `shale` (through its module `fsutil`, which
//! re-exports them) and in every add-on helper (which depends on this crate): the safe behaviour is written, and tested,
//! exactly once. A test of `shale` (`fsutil::guard_tests`) fails when any other source file calls `fs::write`,
//! `File::create`, `File::open`, `OpenOptions`, `fs::copy`, `fs::read`, `fs::read_to_string` or `fs::rename`.
//!
//! - [`write_atomic`] replaces a file in one step: the new content is written to a temporary file in the same folder,
//!   synced to disk and renamed over the original. Readers see the old or the new file, never a mix. On any error the
//!   original is untouched and the temporary file is removed.
//! - [`create_new`] and [`copy_new`] create a file but never overwrite an existing one.
//! - [`rename_noreplace`] moves a file or folder but never replaces the target.
//! - [`read`] and [`read_to_string`] return errors that name the file; nothing is silently empty.
//!
//! The crate has no dependency on another Shale crate (a guard test checks it), and uses no other external crate than
//! `libc` and `windows-sys`, which the program uses too. A helper that the sandbox confines to its folder can use it: the
//! sync of the folder that follows a rename is best effort.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(windows)]
pub mod winacl;

/// The fault hook of the tests (#1398): in a test build of this crate and with the feature `fault-injection`, never in a release build.
#[cfg(any(test, feature = "fault-injection"))]
pub mod fault;

/// A step where the tests can make something fail or stop (`fault::Step`): an `io::Result<()>`, always `Ok` in a build without the hook.
#[cfg(any(test, feature = "fault-injection"))]
macro_rules! hit {
    ($step:ident) => {
        fault::hit(fault::Step::$step)
    };
}
#[cfg(not(any(test, feature = "fault-injection")))]
macro_rules! hit {
    ($step:ident) => {
        Ok::<(), io::Error>(())
    };
}

/// Remove a file that is no longer wanted (a temporary file). Not after a simulated crash: a dead process cleans up nothing.
fn cleanup_remove(p: &Path) {
    if !simulated_crash() {
        let _ = fs::remove_file(p);
    }
}

/// Whether the tests made the process "crash" (`fault::Fault::Crash`): cleanup and undoing do nothing then.
#[cfg(any(test, feature = "fault-injection"))]
fn simulated_crash() -> bool {
    fault::crashed()
}
#[cfg(not(any(test, feature = "fault-injection")))]
fn simulated_crash() -> bool {
    false
}

/// Permission bits of a new file before the umask is applied (what `fs::write` uses).
#[cfg(unix)]
const DEFAULT_MODE: u32 = 0o666;
/// Permission bits of a private file (settings, secrets): the owner only.
#[cfg(unix)]
pub const PRIVATE_MODE: u32 = 0o600;

/// How new files get their permissions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Perms {
    /// A file that exists keeps its permissions; a new one gets the usual default.
    Normal,
    /// The file is owner-only, whatever it was before.
    Private,
}

/// Replace `path` with `bytes` in one step (see the module comment). Makes no folders.
/// An existing file keeps its permissions; a new one gets the default for new files. A link at
/// `path` is an error that names the file, never followed (SEC-047); a file that is meant to be a
/// link, one of Shale's own files outside a vault, is written with [`write_atomic_follow`].
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    refuse_link_at(path)?;
    write_atomic_with(path, Perms::Normal, false, bytes)
}

/// [`write_atomic`] for a file of Shale's own outside any vault (settings, caches, the autostart
/// entry, `known_hosts`), which a person may keep as a link (a dotfile manager does): a link at
/// `path` is followed, and the write goes to what it points at. Never for a path inside a vault.
pub fn write_atomic_follow(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(path, Perms::Normal, true, bytes)
}

/// A file that is marked read-only (Windows: the attribute; Linux and macOS: no write bit at all) is not replaced, on any system the same
/// (DATA-024, #1398): a rename over it would drop the mark without a word on Linux and macOS and fail on Windows. The person has marked
/// it so on purpose; the error says what to do, so the window can show it.
fn refuse_read_only(path: &Path, existing: Option<&fs::Permissions>) -> io::Result<()> {
    match existing {
        Some(p) if p.readonly() => Err(named(path, io::Error::new(io::ErrorKind::PermissionDenied, "the file is read-only; Shale does not replace it. Remove the read-only mark first, or save under another name"))),
        _ => Ok(()),
    }
}

/// An error naming `path` when it is a link (a symbolic link, on Windows also a junction).
pub fn refuse_link_at(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if is_link(&m) => Err(named(path, io::Error::new(io::ErrorKind::PermissionDenied, "a link: Shale does not write through links in a vault"))),
        _ => Ok(()),
    }
}

/// [`write_atomic`] for a file inside the vault `root` (SEC-056): a link at `path`, or in a folder
/// of it below `root`, is an error (`ensure_no_links`) and is never followed. Should a link appear
/// at `path` after the check, the write replaces the link itself and writes nothing into what it
/// pointed at.
pub fn write_atomic_in(root: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    ensure_no_links(root, path)?;
    write_atomic_with(path, Perms::Normal, false, bytes)
}

/// Like [`write_atomic`], for files only the owner may read (settings, tokens): the file is
/// created with mode 0600, so it is never readable by others, not even for a moment.
pub fn write_atomic_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(path, Perms::Private, true, bytes)
}

/// Create `path` with `bytes`; fails with `AlreadyExists` if something is there already.
/// The file appears complete or not at all, and an existing file is never clobbered.
pub fn create_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_new_with(path, Perms::Normal, true, None, Some(bytes), |f| f.write_all(bytes))
}

/// [`create_new`] for a file of a run's own scratch or output folder (the folder of a compile, an import or a spool: it belongs to one run and
/// is thrown away or taken whole when the run ends). The file still appears complete or not at all and never replaces one, but it is not
/// synced to disk, which would cost a flush for every file of a run that is simply started again when it is interrupted. Never for a file of
/// the person.
pub fn create_new_scratch(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_new_with(path, Perms::Normal, false, None, Some(bytes), |f| f.write_all(bytes))
}

/// [`create_new_scratch`] for content that is made while it is written (a copy that is hashed on the way): `fill` writes it into the
/// temporary file, and an error of `fill` leaves no file. The error names `path`.
pub fn create_new_scratch_with(path: &Path, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    create_new_with(path, Perms::Normal, false, None, None, fill)
}

/// [`create_new`] for a file only the owner may read (mode 0600, SEC-048): saved chats, for one.
pub fn create_new_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_new_with(path, Perms::Private, true, None, Some(bytes), |f| f.write_all(bytes))
}

/// Copy the file `src` to `dest`, which must not exist (`AlreadyExists` otherwise). Atomic like
/// [`create_new`]; the copy keeps the read and execute bits of the original, but never a setuid,
/// setgid or sticky bit, nor write access for group and others, and never more than the umask
/// allowed for a new file (SEC-049).
pub fn copy_new(src: &Path, dest: &Path) -> io::Result<()> {
    copy_new_with(src, dest, true)
}

/// [`copy_new`] for a file of a run's own scratch or output folder, not synced to disk (see [`create_new_scratch`]).
pub fn copy_new_scratch(src: &Path, dest: &Path) -> io::Result<()> {
    copy_new_with(src, dest, false)
}

/// [`copy_new`] for a file that a helper made (EXT-484), from what `from` gives (the caller opens the source, and may bound what is
/// read): the copy has the mode of a plain new file, so that nothing a helper marks executable becomes executable.
pub fn copy_new_plain_from(from: &mut dyn io::Read, dest: &Path) -> io::Result<()> {
    create_new_with(dest, Perms::Normal, true, None, None, |f| io::copy(from, f).map(|_| ()))
}

fn copy_new_with(src: &Path, dest: &Path, durable: bool) -> io::Result<()> {
    let mut from = File::open(src).map_err(|e| named(src, e))?;
    // the mode of the copy is known before a byte is written: the temporary file is owner-only and gets it when it is complete, so a copy
    // of a private file is never readable by others, not even for a moment (#1398)
    #[cfg(unix)]
    let keep = {
        use std::os::unix::fs::PermissionsExt;
        let src_mode = from.metadata().map_err(|e| named(src, e))?.permissions().mode();
        Some(fs::Permissions::from_mode(copied_mode(src_mode, new_file_mode(dir_of(dest)))))
    };
    #[cfg(not(unix))]
    let keep: Option<fs::Permissions> = None;
    create_new_with(dest, Perms::Normal, durable, keep.as_ref(), None, |f| io::copy(&mut from, f).map(|_| ()))
}

/// The mode of a copy: the owner, group and other bits of `src`, without setuid, setgid, sticky and
/// the write bits of group and others, and only what the freshly made file (`made`, which the umask
/// shaped: `0666 & !umask`) allows; the execute bits are kept for the classes that may read it.
#[cfg(unix)]
fn copied_mode(src: u32, made: u32) -> u32 {
    let mut mode = src & 0o755;
    for shift in [3, 0] {
        // the umask took the read bit of this class from a new file: it gets no access at all
        if made >> shift & 0o4 == 0 {
            mode &= !(0o7 << shift);
        }
    }
    mode
}

/// Refuse a link in the way of a write: an error when `path` or any folder of it below `root` is a
/// symbolic link (or, on Windows, a junction or other reparse point), so that a write cannot leave
/// the vault through a link another program, or a synced folder, put there (SEC-047). Components
/// that do not exist yet are fine (they are made by the caller, as plain folders); `root` itself and
/// what is above it are not looked at. `path` must be below `root`, else it is refused.
pub fn ensure_no_links(root: &Path, path: &Path) -> io::Result<()> {
    let rest = path.strip_prefix(root).map_err(|_| named(path, io::Error::new(io::ErrorKind::InvalidInput, "outside the folder")))?;
    let mut cur = root.to_path_buf();
    for c in rest.components() {
        cur.push(c);
        match fs::symlink_metadata(&cur) {
            Ok(m) if is_link(&m) => return Err(named(&cur, io::Error::new(io::ErrorKind::PermissionDenied, "a link: Shale does not write through links in a vault"))),
            Ok(_) => {}
            // nothing here yet: nothing below can be a link either
            Err(_) => break,
        }
    }
    Ok(())
}

/// Make the folder `dir` and the folders above it that are missing, but only below `root`, which must be there already (DATA-050,
/// #1933): a vault that was unmounted, renamed or removed must not be made again by a write into it. The folders are made one by one,
/// so a `root` that goes in between gives an error and not a new folder. A link below `root` is refused as in [`ensure_no_links`].
pub fn make_dirs_in(root: &Path, dir: &Path) -> io::Result<()> {
    if !root.is_dir() {
        return Err(named(root, io::Error::new(io::ErrorKind::NotFound, "the folder is not there")));
    }
    let rest = dir.strip_prefix(root).map_err(|_| named(dir, io::Error::new(io::ErrorKind::InvalidInput, "outside the folder")))?;
    ensure_no_links(root, dir)?;
    let mut cur = root.to_path_buf();
    for c in rest.components() {
        if !matches!(c, std::path::Component::Normal(_)) {
            return Err(named(dir, io::Error::new(io::ErrorKind::InvalidInput, "outside the folder")));
        }
        cur.push(c);
        match fs::create_dir(&cur) {
            Err(e) if !(e.kind() == io::ErrorKind::AlreadyExists && cur.is_dir()) => return Err(named(&cur, e)),
            _ => {}
        }
    }
    Ok(())
}

/// Is this a symbolic link, or on Windows a junction or any reparse point?
pub fn is_link(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        m.file_type().is_symlink() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    m.file_type().is_symlink()
}

/// Open a file for reading. On Windows a file that is being replaced at that moment (by an
/// atomic save of another program, or of Shale) is "access denied" for a few milliseconds, so
/// that error is tried again for a moment before it counts (DATA-013).
fn open_retrying(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        let mut tries = 0;
        loop {
            match File::open(path) {
                Err(e) if tries < 40 && e.kind() == io::ErrorKind::PermissionDenied => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                r => return r,
            }
        }
    }
    #[cfg(not(windows))]
    File::open(path)
}

/// Read a whole file. The error says which file could not be read.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    let mut buf = Vec::new();
    open_retrying(path).and_then(|mut f| f.read_to_end(&mut buf)).map_err(|e| named(path, e))?;
    Ok(buf)
}

/// Read a whole file as UTF-8 text. The error says which file, and a file that is not valid
/// UTF-8 is an `InvalidData` error, never a lossy or empty string.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    let path = path.as_ref();
    let bytes = read(path)?;
    String::from_utf8(bytes).map_err(|_| named(path, io::Error::new(io::ErrorKind::InvalidData, "not valid UTF-8 text")))
}

/// Read a small text file: `None` when it cannot be read, is not valid UTF-8 text or is `limit`
/// bytes or more (a file that big is not read whole into memory).
pub fn read_small_to_string(path: impl AsRef<Path>, limit: usize) -> Option<String> {
    String::from_utf8(read_small(path, limit)?).ok()
}

/// Read a small file whole: `None` when it cannot be read or is `limit` bytes or more.
pub fn read_small(path: impl AsRef<Path>, limit: usize) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    open_retrying(path.as_ref()).ok()?.take(limit as u64).read_to_end(&mut buf).ok()?;
    (buf.len() < limit).then_some(buf)
}

/// Open a file for reading (for files too big or too odd to read whole, such as mailboxes).
/// The error says which file could not be opened. (The Thunderbird lookup of dropped messages
/// and the sound decoder use it.)
pub fn open_read(path: impl AsRef<Path>) -> io::Result<File> {
    let path = path.as_ref();
    open_retrying(path).map_err(|e| named(path, e))
}

/// Open the file `name` of the folder `dir` for reading in a way a hostile writer of the folder cannot redirect (#1438). `name` must be one plain part.
///
/// **Unix:** the folder is opened first (`O_DIRECTORY | O_NOFOLLOW`), then the file relative to that descriptor (`openat` with `O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC`), so a folder or a
/// file swapped for a link after the open is not followed, and a FIFO or another special file put in the place does not block the open. The caller asks the **descriptor** (`File::metadata`)
/// whether it is a regular file and how big it is, and reads from it.
///
/// **Elsewhere:** the folder and the file are looked at with `symlink_metadata` and refused when they are links, then the file is opened by its path. A link put in the place between the look
/// and the open is **not** caught there; that window stays open on those systems.
pub fn open_in_folder_no_follow(dir: &Path, name: &str) -> io::Result<File> {
    let bad = name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']);
    if bad {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{name:?} is not a plain file name")));
    }
    #[cfg(unix)]
    {
        open_in_folder_unix(dir, name).map_err(|e| named(&dir.join(name), e))
    }
    #[cfg(not(unix))]
    {
        let is_link = |p: &Path| fs::symlink_metadata(p).map(|m| m.file_type().is_symlink());
        if is_link(dir).map_err(|e| named(dir, e))? || is_link(&dir.join(name)).map_err(|e| named(&dir.join(name), e))? {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is a link", dir.join(name).display())));
        }
        open_read(dir.join(name))
    }
}

#[cfg(unix)]
fn open_in_folder_unix(dir: &Path, name: &str) -> io::Result<File> {
    use std::ffi::CString;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let c_dir = CString::new(dir.as_os_str().as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the folder name has a NUL"))?;
    let c_name = CString::new(name).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the file name has a NUL"))?;
    // SAFETY: `c_dir` is a NUL-terminated string that lives through the call; the descriptor it returns is owned at once.
    let dfd = unsafe { libc::open(c_dir.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if dfd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `dfd` is a valid descriptor that nothing else owns.
    let folder = unsafe { OwnedFd::from_raw_fd(dfd) };
    // SAFETY: both strings are NUL-terminated and live through the call, and `folder` is open.
    let fd = unsafe { libc::openat(std::os::fd::AsRawFd::as_raw_fd(&folder), c_name.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` is a valid descriptor that nothing else owns.
    Ok(File::from(unsafe { OwnedFd::from_raw_fd(fd) }))
}

/// Open a file to add lines at its end; it is made when missing. What is there is never changed.
pub fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

/// Flush a file this program did not write itself (a copy another library made, such as a
/// database backup) to disk. The error says which file.
pub fn sync_file(path: &Path) -> io::Result<()> {
    // Windows' FlushFileBuffers wants write access to the file; elsewhere a read-only open is enough
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    o.write(true);
    o.open(path).and_then(|f| f.sync_all()).map_err(|e| named(path, e))
}

/// Move a file or folder to `to`, which must not exist (`AlreadyExists` otherwise). Unlike a
/// plain rename this can never replace something at the target, even if it appeared a moment
/// ago. Where the file system can't promise that, it falls back to checking first. A rename that
/// only changes the letter case of the name on a file system that ignores it (macOS, Windows:
/// `to` "exists" because it is `from` itself) goes through a temporary name (DATA-013).
pub fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    if is_case_only_rename(from, to) {
        return rename_through_temp_name(from, to);
    }
    rename_noreplace_once(from, to)
}

fn rename_noreplace_once(from: &Path, to: &Path) -> io::Result<()> {
    hit!(Rename)?;
    // the tests can say that the file system does not have the call (`Fault::Unsupported`), like an rclone mount
    let call = match hit!(NoReplace) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => None,
        Err(e) => return Err(e),
        Ok(()) => renameat2_noreplace(from, to),
    };
    match call {
        Some(r) => r,
        None => rename_noreplace_fallback(from, to),
    }
}

/// Whether `to` is `from` itself in another letter case on a file system that ignores letter case
/// (macOS, Windows): the same folder, names that differ only in letter case, `to` is found, and
/// the folder lists `from` by its own spelling but nothing spelled like `to`. On a file system
/// that tells `plan.md` from `Plan.md` this is never true: a `to` that is found is listed.
pub fn is_case_only_rename(from: &Path, to: &Path) -> bool {
    let (Some(dir), Some(a), Some(b)) = (from.parent(), from.file_name(), to.file_name()) else { return false };
    if to.parent() != Some(dir) || !differs_only_in_case(&a.to_string_lossy(), &b.to_string_lossy()) || fs::symlink_metadata(to).is_err() {
        return false;
    }
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let Ok(entries) = fs::read_dir(dir) else { return false };
    let listed: Vec<std::ffi::OsString> = entries.flatten().map(|e| e.file_name()).collect();
    listed.iter().any(|n| n == a) && !listed.iter().any(|n| n == b)
}

/// Two names that are not the same but equal when letter case is ignored.
fn differs_only_in_case(a: &str, b: &str) -> bool {
    a != b && a.to_lowercase() == b.to_lowercase()
}

/// The start of the name of a temporary file of a save (`<prefix><pid>-<n>-<nanos>`): the sweep of old temporary files removes what a crash
/// left under it after a day (NET-016). It holds nothing the person has not got elsewhere.
pub const TMP_PREFIX: &str = ".shale-tmp-";

/// The start of the name a file or folder has for a moment during a rename that only changes the letter case (`<prefix><pid>-<n>-<unix
/// seconds>-<its old name>`). The old name is part of the name, so that a later run can give it back ([`recover_interrupted_renames`]), the
/// time says how old it is, and it is no `.shale-tmp-` name, so the sweep of old temporary files never deletes it: it is the person's note
/// (#1398, DATA-013).
pub const CASE_PREFIX: &str = ".shale-case-";

/// The globs of every hidden name that this crate makes for a moment (`.shale-tmp-*`, `.shale-swap-*`, `.shale-case-*`): **the one list**
/// that a snapshot, a sync, a backup, an export and the watcher use to leave them out. (A stranded `.shale-case-*` or `.shale-swap-*` file
/// is given back or settled before anything is committed, so leaving it out never makes a note look deleted: `git::settle_hidden_names`.)
pub const HIDDEN_GLOBS: [&str; 3] = [".shale-tmp-*", ".shale-swap-*", ".shale-case-*"];

/// Whether this file name is one of the hidden names of [`HIDDEN_GLOBS`].
pub fn is_hidden_name(name: &str) -> bool {
    [TMP_PREFIX, SWAP_PREFIX, CASE_PREFIX].iter().any(|p| name.starts_with(p))
}

/// Whether a file name is what an interrupted **save** leaves beside the whole note (`.shale-tmp-*`, `.shale-swap-*`): a second text of that note, never
/// the note itself. A `.shale-case-*` name is not one of them: there the hidden file is the note, until its interrupted rename is settled.
pub fn is_save_leftover(name: &str) -> bool {
    [TMP_PREFIX, SWAP_PREFIX].iter().any(|p| name.starts_with(p))
}

/// How old a stranded name has to be before a later run touches it: another Shale (on a shared or synced folder) may be in the middle of
/// the very rename or save right now, which takes milliseconds, not minutes.
pub const STRANDED_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(120);

/// Whether this system and this folder can exchange two files in one step (the tests of the exchange only mean something where it can).
#[cfg(any(test, feature = "fault-injection"))]
pub fn exchange_supported(dir: &Path) -> bool {
    let probe = |n: &str| dir.join(format!("{TMP_PREFIX}probe-{}-{}-{n}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    let (a, b) = (probe("a"), probe("b"));
    // the old `b` is under the name the answer gives: `a` again on Linux and macOS, a backup name of its own on Windows
    let old = (fs::write(&a, b"a").is_ok() && fs::write(&b, b"b").is_ok()).then(|| exchange_files(&a, &b)).flatten().and_then(Result::ok);
    let ok = old.is_some();
    if let Some(old) = old {
        let _ = fs::remove_file(old);
    }
    let _ = fs::remove_file(&a);
    let _ = fs::remove_file(&b);
    ok
}

/// Seconds since 1970.
fn unix_secs(t: std::time::SystemTime) -> u64 {
    t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The longest name (in bytes) the temporary name of a case-only rename may have: the limit of most file systems is 255.
const MAX_NAME_BYTES: usize = 250;

/// `from` → a free name that holds its old name ([`CASE_PREFIX`]) → `to`. If the second step fails the first is undone; if the process dies
/// in between, a later run does it ([`recover_interrupted_renames`]).
fn rename_through_temp_name(from: &Path, to: &Path) -> io::Result<()> {
    let dir = from.parent().unwrap_or(Path::new(""));
    let old = from.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let secs = unix_secs(std::time::SystemTime::now());
    let tmp = (0..100)
        .map(|_| {
            let mut name = std::ffi::OsString::from(format!("{CASE_PREFIX}{}-{}-{secs}-", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
            name.push(old);
            dir.join(name)
        })
        .find(|t| fs::symlink_metadata(t).is_err())
        .ok_or_else(|| io::Error::new(io::ErrorKind::AlreadyExists, "no free temporary name"))?;
    if tmp.file_name().is_some_and(|n| n.len() > MAX_NAME_BYTES) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the name is too long to change its letter case in two steps"));
    }
    rename_noreplace_once(from, &tmp)?;
    rename_noreplace_once(&tmp, to).inspect_err(|_| {
        if !simulated_crash() {
            let _ = rename_noreplace_once(&tmp, from);
        }
    })
}

/// What a case-only rename left: `rest` is the name without [`CASE_PREFIX`], `<pid>-<n>-<secs>-<name>`; the seconds and the old name.
fn parse_case(rest: &str) -> Option<(u64, &str)> {
    let mut parts = rest.splitn(4, '-');
    let (pid, n, secs, name) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (pid.parse::<u32>().is_ok() && n.parse::<u64>().is_ok() && !name.is_empty()).then_some((secs.parse::<u64>().ok()?, name))
}

/// Whether a hidden name made at second `secs` is too young for a later run to touch it: another Shale (on a shared folder) may be in the
/// middle of the very rename or save. A time in the future counts as young only up to `min_age` (a clock that is a little ahead); further
/// ahead (a clock that was set back, another device's clock) the name is stranded like any old one, or it would be "running" for as long as
/// the clock stays behind.
fn is_young(secs: u64, now: u64, min_age: u64) -> bool {
    if secs > now {
        secs - now <= min_age
    } else {
        now - secs < min_age
    }
}

/// A hidden name that a rename left, whose old name is taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// the file or folder, under its hidden name
    pub hidden: PathBuf,
    /// the name it had, which something else has now
    pub wanted: PathBuf,
}

/// What the recovery of renames found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recovered {
    /// files and folders that got their old name back
    pub given_back: usize,
    /// names that are too young (a rename of another program may be running right now) and were left alone
    pub running: usize,
    /// old enough, but the old name is taken by something else: the caller decides (a conflict copy, or the same bytes)
    pub taken: Vec<Taken>,
    /// old enough and could not be given back for another reason (no permission, a read-only folder): a sync that leaves it out would see a
    /// note as deleted, so it always stops it
    pub stuck: Vec<PathBuf>,
    /// folders that could not be read: a name may be hidden there. Never "nothing found"; whether it matters is the caller's to decide (a
    /// `lost+found` that git knows nothing of does not)
    pub unreadable: Vec<PathBuf>,
}

/// Finish what a crash left of a rename that only changed the letter case: a file or folder that still has the temporary name of
/// [`CASE_PREFIX`] and is at least `min_age` old (by the time in its name, [`is_young`]) gets its old name back when that name is free.
/// Nothing is ever deleted: a name that cannot be given back is reported, in [`Recovered::taken`] or [`Recovered::stuck`]. Looks in `root` and
/// below, except `.git`. A sync that is about to commit must stop while `running` or `stuck` is not empty.
pub fn recover_interrupted_renames(root: &Path, now: std::time::SystemTime, min_age: std::time::Duration) -> Recovered {
    let mut out = Recovered::default();
    recover_in(root, unix_secs(now), min_age.as_secs(), &mut out);
    out
}

fn recover_in(dir: &Path, now: u64, min_age: u64, out: &mut Recovered) {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(_) => {
            out.unreadable.push(dir.to_path_buf());
            return;
        }
    };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some((secs, old)) = name.strip_prefix(CASE_PREFIX).and_then(parse_case) {
            if is_young(secs, now, min_age) {
                out.running += 1;
                continue;
            }
            let wanted = dir.join(old);
            match rename_noreplace_once(&e.path(), &wanted) {
                Ok(()) => out.given_back += 1,
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists || fs::symlink_metadata(&wanted).is_ok() => out.taken.push(Taken { hidden: e.path(), wanted }),
                Err(_) => out.stuck.push(e.path()),
            }
        } else if name != ".git" && e.file_type().is_ok_and(|t| t.is_dir()) {
            recover_in(&e.path(), now, min_age, out);
        }
    }
}

/// A file that an interrupted checked save ([`replace_if_unchanged_in`]) left under a [`SWAP_PREFIX`] name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrandedSwap {
    /// the hidden file: the new text (the crash was before the exchange) or the file that was replaced (after it)
    pub swap: PathBuf,
    /// the file it belongs to, when that is still there
    pub target: Option<PathBuf>,
    /// the name of the target as far as the swap name holds it (cut at 120 bytes)
    pub name: String,
}

/// What [`stranded_swaps`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Swaps {
    /// old enough to be settled
    pub ready: Vec<StrandedSwap>,
    /// too young: a save of another program may be running right now ([`is_young`])
    pub young: usize,
    /// folders that could not be read: swap files may be hidden there
    pub unreadable: Vec<PathBuf>,
}

/// The hidden swap files of `root` and below, those that are at least `min_age` old apart from those that are not (see
/// [`replace_if_unchanged_in`]). Settling them (compare with the target, make a conflict copy, tell the person) is up to the caller, which
/// knows the names of conflict copies; this only finds them.
pub fn stranded_swaps(root: &Path, now: std::time::SystemTime, min_age: std::time::Duration) -> Swaps {
    let mut out = Swaps::default();
    stranded_in(root, unix_secs(now), min_age.as_secs(), &mut out);
    out
}

fn stranded_in(dir: &Path, now: u64, min_age: u64, out: &mut Swaps) {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(_) => {
            out.unreadable.push(dir.to_path_buf());
            return;
        }
    };
    let entries: Vec<fs::DirEntry> = rd.flatten().collect();
    for e in &entries {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if let Some((secs, hash, short)) = name.strip_prefix(SWAP_PREFIX).and_then(parse_swap) {
            if is_young(secs, now, min_age) {
                out.young += 1;
            } else if e.file_type().is_ok_and(|t| t.is_file()) {
                let target = entries.iter().filter(|t| t.file_name().to_str().is_some_and(|n| !is_hidden_name(n) && name_hash(n) == hash)).map(|t| t.path()).next();
                out.ready.push(StrandedSwap { swap: e.path(), target, name: short.to_string() });
            }
        } else if name != ".git" && e.file_type().is_ok_and(|t| t.is_dir()) {
            stranded_in(&e.path(), now, min_age, out);
        }
    }
}

/// `<pid>-<n>-<secs>-<hash>-<name>` → the seconds, the hash of the whole target name and the name cut to 120 bytes.
fn parse_swap(rest: &str) -> Option<(u64, u64, &str)> {
    let mut parts = rest.splitn(5, '-');
    let (pid, n, secs, hash, name) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (pid.parse::<u32>().is_ok() && n.parse::<u64>().is_ok()).then_some(())?;
    Some((secs.parse().ok()?, u64::from_str_radix(hash, 16).ok()?, name))
}

/// A hash of a name (FNV-1a), to find the target of a swap file whose name is cut.
fn name_hash(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// A free name for the swap file of a checked save of `path`: `<SWAP_PREFIX><pid>-<n>-<secs>-<hash of the name>-<the name, cut at 120 bytes>`.
/// It says which file it belongs to and when it was made, so that a later run can settle it (DATA-022).
fn swap_name(path: &Path) -> io::Result<PathBuf> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut short = String::new();
    for c in name.chars() {
        if short.len() + c.len_utf8() > 120 {
            break;
        }
        short.push(c);
    }
    let (hash, secs) = (name_hash(&name), unix_secs(std::time::SystemTime::now()));
    (0..100)
        .map(|_| dir.join(format!("{SWAP_PREFIX}{}-{}-{secs}-{hash:016x}-{short}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))))
        .find(|t| fs::symlink_metadata(t).is_err())
        .ok_or_else(|| io::Error::new(io::ErrorKind::AlreadyExists, "no free temporary name"))
}

/// The way without `renameat2` (a file system that has no "rename, never replace": some network and FUSE ones): a hard link fails if the
/// target exists (files only); where the link is refused too, a **file is copied** to the target, which is made in place with `O_EXCL`
/// ([`move_by_copy`], #1424); a folder (and a link or special file, which are not copied through) takes its name first
/// ([`rename_noreplace_reserving`]).
fn rename_noreplace_fallback(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        // A server that ignores letter case holds ONE file for `Plan.md` and `PLAN.md`, and a mount that does not (rclone) shows two names:
        // another spelling of the new name is a name that is taken, and the same file as the source is a rename of the case only (#1425)
        if let Some(r) = case_twin_move(from, to) {
            return r;
        }
        let kind = fs::symlink_metadata(from);
        if kind.as_ref().map(|m| m.is_file()).unwrap_or(false) {
            match hit!(Link).and_then(|_| fs::hard_link(from, to)) {
                // both names stay when the old one cannot be removed: nothing is lost, and the error says so
                Ok(()) => return fs::remove_file(from).map_err(|e| both_stay(from, to, &e)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(e),
                Err(_) => return move_by_copy(from, to),
            }
        }
        if kind.as_ref().map(|m| m.is_dir()).unwrap_or(false) {
            // a file that rclone is still uploading is lost or split by a rename of its folder (#1424): every recent file below is read first
            settle_folder(from, 0)?;
            return rename_noreplace_reserving(from, to).map_err(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    e
                } else {
                    io::Error::new(e.kind(), format!("the folder “{}” could not be moved to “{}” ({e}): nothing was removed, its notes are in one of the two folders or split between them", from.display(), to.display()))
                }
            });
        }
    }
    rename_noreplace_reserving(from, to)
}

/// The names in the folder of `path` that are another spelling of its name: equal when letter case is ignored, and not equal. `Err` when the folder
/// cannot be read (a name cannot be called free then).
#[cfg(unix)]
fn other_spellings(path: &Path) -> io::Result<Vec<std::ffi::OsString>> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return Ok(Vec::new()) };
    spellings_in(dir, name)
}

/// The names in `dir` that are another spelling of `name`.
#[cfg(unix)]
fn spellings_in(dir: &Path, name: &std::ffi::OsStr) -> io::Result<Vec<std::ffi::OsString>> {
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let folded = name.to_string_lossy().to_lowercase();
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| named(dir, e))? {
        let found = entry.map_err(|e| named(dir, e))?.file_name();
        if found != name && found.to_string_lossy().to_lowercase() == folded {
            out.push(found);
        }
    }
    Ok(out)
}

/// A folder above `path` that has another spelling in its own folder (`Foo` for `foo`), on the file system of `path` (it stops where the device
/// changes: the root of the mount): the path of that other spelling. A server that ignores letter case holds ONE folder for both, so a new
/// `foo/a.md` is written into `Foo/a.md`, and a mount that does not shows two folders (#1425). One listing for each folder above the name, up to
/// the root of the mount. `Err` when a folder cannot be read.
#[cfg(unix)]
fn folder_twin(path: &Path) -> io::Result<Option<PathBuf>> {
    let Some(parent) = path.parent() else { return Ok(None) };
    // the device of the nearest folder that is there (the folder of a new name may not be made yet, the mkdir having failed on the mount)
    let dev = parent.ancestors().map(|a| if a.as_os_str().is_empty() { Path::new(".") } else { a }).find_map(|a| fs::metadata(a).ok().map(|_| dir_key(a).1)).unwrap_or(0);
    let mut cur = parent.to_path_buf();
    while let (Some(up), Some(name)) = (cur.parent().map(Path::to_path_buf), cur.file_name().map(std::ffi::OsStr::to_os_string)) {
        let listed = if up.as_os_str().is_empty() { PathBuf::from(".") } else { up.clone() };
        if dir_key(&listed).1 != dev {
            break;
        }
        if let Some(other) = spellings_in(&up, &name)?.first() {
            return Ok(Some(up.join(other)));
        }
        cur = up;
    }
    Ok(None)
}

/// Where the folder has no rename that never replaces (an rclone mount over a Samba server): **another spelling of a new name is taken**. The
/// server ignores letter case, so creating `plan.md` next to `Plan.md` is writing into the file `Plan.md`, and the mount shows two names and no
/// conflict (measured: the other note was replaced or emptied in 20 of 20 saves, #1425). `AlreadyExists`, with the name that is there, and the same
/// for a folder above the name that has another spelling ([`folder_twin`]). The
/// listing is the mount's own (rclone keeps a folder listing for `--dir-cache-time`): a name another device made a moment ago may not be in it.
#[cfg(unix)]
fn refuse_other_spelling(path: &Path) -> io::Result<()> {
    if let Some(folder) = folder_twin(path)? {
        return Err(named(path, io::Error::new(io::ErrorKind::AlreadyExists, format!("the folder “{}” is there, and this file system takes it for the folder this name is in", folder.display()))));
    }
    match other_spellings(path)?.first() {
        Some(other) => Err(named(path, io::Error::new(io::ErrorKind::AlreadyExists, format!("“{}” is there, and this file system takes it for the same name", other.to_string_lossy())))),
        None => Ok(()),
    }
}

/// A move where the file system has no rename that never replaces, and the new name has another spelling in its folder: the source itself (only the
/// letter case changes) goes through a temporary name that differs in more than case, so the source is gone before the new spelling is made
/// (copy, remove, copy, remove: at every moment one whole copy is on the server, under a name the recovery of `.shale-case-` names finds); another
/// file is a name that is taken (`AlreadyExists`). `None` when there is no other spelling.
#[cfg(unix)]
fn case_twin_move(from: &Path, to: &Path) -> Option<io::Result<()>> {
    match folder_twin(to) {
        Ok(None) => {}
        Ok(Some(folder)) => return Some(Err(named(to, io::Error::new(io::ErrorKind::AlreadyExists, format!("the folder “{}” is there, and this file system takes it for the folder this name is in", folder.display()))))),
        Err(e) => return Some(Err(e)),
    }
    let twins = match other_spellings(to) {
        Ok(t) if t.is_empty() => return None,
        Ok(t) => t,
        Err(e) => return Some(Err(e)),
    };
    let same_folder = from.parent() == to.parent();
    if same_folder && twins.len() == 1 && from.file_name() == Some(twins[0].as_os_str()) {
        return Some(rename_through_temp_name(from, to));
    }
    Some(Err(named(to, io::Error::new(io::ErrorKind::AlreadyExists, format!("“{}” is there, and this file system takes it for the same name", twins[0].to_string_lossy())))))
}

/// The error of a move after which **both** names may hold the file: the removal of the old name failed or could not be seen, and a connection
/// that broke may have done it. Never `AlreadyExists` (a caller would take the next free name and move again); nothing is removed on this ground.
#[cfg(unix)]
fn both_stay(from: &Path, to: &Path, why: &io::Error) -> io::Error {
    io::Error::other(format!("“{}” was copied to “{}”, but the old one could not be removed or looked at again ({why}): the note may be under both names, nothing was deleted", from.display(), to.display()))
}

/// How deep [`settle_folder`] goes below the folder; a deeper tree fails the move before anything was changed.
#[cfg(unix)]
const SETTLE_DEPTH: usize = 200;

/// Read every regular file below the folder `dir` whose modification time is within the last day or in the future, streamed, never through a
/// link (`O_NOFOLLOW`), folder after folder with a bounded depth, before the folder is renamed on a file system with no rename that never
/// replaces (#1424): rclone uploads a closed file in the background, and a folder renamed while a file in it is still being uploaded is split
/// or fails; the first read of a file waits for its upload. A file or folder that cannot be read fails the move **before anything was changed**.
///
/// "Not found" for a name that the listing shows is NOT taken as "gone" (#1425): rclone keeps a folder listing for `--dir-cache-time`, and a note
/// that was written a moment ago can answer "not found" while the mount is behind, its upload not settled; skipping it would rename the folder under
/// it. It is waited for, for the bounded time of [`empty_wait`] **for the whole folder**, and read as soon as it shows. If it still is not there the
/// move fails, naming it, and can be tried again in a moment. Only Shale's own probe files ([`is_probe_name`]), which are made and removed within
/// milliseconds and hold nothing, are skipped when they are not found.
#[cfg(unix)]
fn settle_folder(dir: &Path, depth: usize) -> io::Result<()> {
    let (tries, pause) = empty_wait();
    settle_in(dir, depth, &mut Waited { used: 0, tries, pause })
}

/// What the wait for names that are not found may still use, for the whole folder.
#[cfg(unix)]
struct Waited {
    used: u32,
    tries: u32,
    pause: std::time::Duration,
}

/// The name of a probe file of this crate ([`make_probe_file`]): `.shale-tmp-probe-…` or `.shale-tmp-umask-…`.
#[cfg(unix)]
fn is_probe_name(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&format!("{TMP_PREFIX}probe-")) || n.starts_with(&format!("{TMP_PREFIX}umask-")))
}

/// Run `step` for the listed `path` until it does not answer "not found": `None` when the path is a probe name that is gone (skipped), an error naming
/// the path when the shared wait is used up.
#[cfg(unix)]
fn listed<T>(path: &Path, waited: &mut Waited, mut step: impl FnMut() -> io::Result<T>) -> io::Result<Option<T>> {
    loop {
        match step() {
            Ok(v) => return Ok(Some(v)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if is_probe_name(path) {
                    return Ok(None);
                }
                if waited.used >= waited.tries {
                    return Err(named(path, io::Error::new(io::ErrorKind::NotFound, "it is listed but cannot be read (the mount may be behind or the file was removed); nothing was moved, try again in a moment")));
                }
                waited.used += 1;
                hit!(SettleWait).map_err(|e| named(path, e))?;
                std::thread::sleep(waited.pause);
            }
            Err(e) => return Err(named(path, e)),
        }
    }
}

#[cfg(unix)]
fn settle_in(dir: &Path, depth: usize, waited: &mut Waited) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    if depth > SETTLE_DEPTH {
        return Err(named(dir, io::Error::other("the folder is too deep to be looked at before it is moved")));
    }
    let recent = std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 3600);
    for entry in fs::read_dir(dir).map_err(|e| named(dir, e))? {
        let entry = entry.map_err(|e| named(dir, e))?;
        let path = entry.path();
        let Some(kind) = listed(&path, waited, || entry.file_type())? else { continue };
        if kind.is_dir() {
            // a folder below that cannot be listed (not found) is waited for like a file
            if listed(&path, waited, || fs::read_dir(&path).map(|_| ()))?.is_some() {
                settle_in(&path, depth + 1, waited)?;
            }
        } else if kind.is_file() {
            let Some(modified) = listed(&path, waited, || entry.metadata().and_then(|m| m.modified()))? else { continue };
            if modified < recent {
                continue;
            }
            let Some(mut f) = listed(&path, waited, || {
                hit!(SettleRead)?;
                OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&path)
            })?
            else {
                continue;
            };
            listed(&path, waited, || io::copy(&mut f, &mut io::sink()))?;
        }
    }
    Ok(())
}

/// Move the file `from` to the new name `to` where the file system has neither `RENAME_NOREPLACE` nor a hard link (an rclone mount, #1424).
/// The placeholder way (an empty file at `to`, then a rename over it) left the moved note empty on such a mount. So: the target is made in
/// place with `O_EXCL` (it can never be a file of another program: `AlreadyExists`), the source is streamed into it, with its permissions and
/// modification time, synced, closed, and both files are compared byte by byte (streamed, never all in memory); then the source is looked at
/// again (same file, same length, same modification time as before the copy) and only then removed. Anything else (a different byte, a source
/// that changed, a source that cannot be removed) removes the target this call made (only while the name still holds that very file) and
/// fails: the source is untouched, and there are never two notes from one failed move. A crash leaves both files whole, or the source and a
/// half target. A link or a special file is not copied: it takes the placeholder way (a link is renamed as a link). The price is a copy: a
/// move costs the time of writing and reading the file once on such a mount.
#[cfg(unix)]
fn move_by_copy(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut src = File::open(from)?;
    let before = src.metadata()?;
    // the name still is the file that was opened, and a plain file (a link put there meanwhile is not followed into a copy)
    match fs::symlink_metadata(from) {
        Ok(m) if m.is_file() && identity(&m) == identity(&before) => {}
        _ => return Err(io::Error::other("the file changed while it was moved")),
    }
    let mut f = OpenOptions::new().write(true).create_new(true).mode(PRIVATE_MODE).open(to)?;
    // The target is removed by this guard whenever the move fails **and the source was seen whole and unchanged** (so the target is only a
    // copy). It is never removed from the moment the old name's removal was tried, nor when the source could not be seen any more: the
    // target may be the only copy then (a connection that broke may have removed the source on the server).
    let mut own = OwnFile { path: to.to_path_buf(), id: identity(&f.metadata()?), done: false };
    hit!(Write)?;
    io::copy(&mut src, &mut f)?;
    // closed before anything is compared or removed: a file that is still open cannot be removed on some mounts (rclone with `off` or `minimal`)
    drop(src);
    // a file system that cannot set the permissions or the time (FAT-like mounts, gvfs) keeps the creation mode (owner only) and the time of the copy
    for r in [f.set_permissions(before.permissions()), before.modified().and_then(|t| f.set_modified(t))] {
        match r {
            Err(e) if !tolerated(&e) => return Err(e),
            _ => {}
        }
    }
    match hit!(SyncFile).and_then(|_| f.sync_all()) {
        Ok(()) => {}
        Err(e) if is_unsupported(&e) => note_gap(to.parent().unwrap_or(Path::new("")), true),
        Err(e) => return Err(e),
    }
    drop(f);
    hit!(MoveCompare)?;
    match same_bytes(from, to) {
        Cmp::Same => {}
        Cmp::Differ => return Err(io::Error::new(io::ErrorKind::InvalidData, "the copy differs from the file that was moved")),
        Cmp::Target(e) => return Err(e),
        // the source could not be read: it may be gone, and the copy may be the only one
        Cmp::Source(e) => {
            own.done = true;
            return Err(both_stay(from, to, &e));
        }
    }
    hit!(MoveRecheck)?;
    let now = match fs::symlink_metadata(from) {
        Ok(m) => m,
        Err(e) => {
            own.done = true;
            return Err(both_stay(from, to, &e));
        }
    };
    if !(now.is_file() && identity(&now) == identity(&before)) {
        // another file under the name, or none: seen, and not the one that was copied
        return Err(io::Error::other("the file changed while it was moved"));
    }
    // The length and the time of the source are what the file system said before the copy, and a file system that caches attributes (rclone: a
    // second) says the old ones for a file that was written a moment ago (a note that was just emptied, #1421): a difference there alone is no
    // reason to refuse. What counts is whether the source still holds what the copy holds, so a difference is settled by comparing the bytes again,
    // right before the removal; only a source that really is different stays, and the copy is removed.
    let unchanged = match (now.modified(), before.modified()) {
        (Ok(a), Ok(b)) => now.len() == before.len() && a == b,
        (Err(e), _) | (_, Err(e)) => {
            own.done = true;
            return Err(both_stay(from, to, &e));
        }
    };
    if !unchanged {
        match same_bytes(from, to) {
            Cmp::Same => {}
            Cmp::Differ | Cmp::Target(_) => return Err(io::Error::other("the file changed while it was moved")),
            Cmp::Source(e) => {
                own.done = true;
                return Err(both_stay(from, to, &e));
            }
        }
    }
    // from here on the copy stays whatever the removal does
    own.done = true;
    if let Err(e) = hit!(MoveRemove).and_then(|_| fs::remove_file(from)) {
        return Err(both_stay(from, to, &e));
    }
    sync_dir(to.parent().unwrap_or(Path::new(".")));
    Ok(())
}

/// A failure to set permissions or the time that says "this file system cannot" (or refuses it, `EPERM`): the move or the new file goes on.
#[cfg(unix)]
fn tolerated(e: &io::Error) -> bool {
    is_unsupported(e) || e.kind() == io::ErrorKind::PermissionDenied
}

/// How [`same_bytes`] ended.
#[cfg(unix)]
enum Cmp {
    Same,
    Differ,
    /// the source could not be opened or read
    Source(io::Error),
    /// the copy could not be opened or read
    Target(io::Error),
}

/// Whether the two files hold the same bytes, read in pieces; which of them failed when one cannot be read.
#[cfg(unix)]
fn same_bytes(a: &Path, b: &Path) -> Cmp {
    fn fill(f: &mut File, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0;
        while n < buf.len() {
            match f.read(&mut buf[n..])? {
                0 => break,
                k => n += k,
            }
        }
        Ok(n)
    }
    let mut fa = match File::open(a) {
        Ok(f) => f,
        Err(e) => return Cmp::Source(e),
    };
    let mut fb = match File::open(b) {
        Ok(f) => f,
        Err(e) => return Cmp::Target(e),
    };
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let na = match fill(&mut fa, &mut ba) {
            Ok(n) => n,
            Err(e) => return Cmp::Source(e),
        };
        let nb = match fill(&mut fb, &mut bb) {
            Ok(n) => n,
            Err(e) => return Cmp::Target(e),
        };
        if na != nb || ba[..na] != bb[..nb] {
            return Cmp::Differ;
        }
        if na == 0 {
            return Cmp::Same;
        }
    }
}

/// What tells one file from another on this system (the device and the inode; elsewhere nothing, and the size has to do).
fn identity(m: &fs::Metadata) -> (u64, u64) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (m.dev(), m.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        (0, 0)
    }
}

/// Move `from` to `to` without a check that a program could slip in behind (DATA-013, #1398): the name `to` is **taken first** (an empty
/// file made with `create_new`, an empty folder made with `create_dir`; both fail when the name exists, and nobody can take it from then on),
/// and the rename then replaces only our own placeholder.
///
/// - A folder: `rename` replaces an empty folder atomically and fails when another program put something in it meanwhile; that is then
///   `AlreadyExists` and what it put there stays.
/// - A file: the placeholder is looked at once more right before the rename. A program that deleted it and made a file of its own in
///   the same microseconds is seen and its file stays (`AlreadyExists`); the one window left is between that look and the rename, and
///   only a program that replaces a file without asking can hit it, one that makes it with `create_new` can not.
/// - A crash in between leaves an empty file or folder at `to` and `from` whole: nothing is lost, and the move can be done again after
///   the empty placeholder is removed.
fn rename_noreplace_reserving(from: &Path, to: &Path) -> io::Result<()> {
    // a missing source is `NotFound` before anything is made
    let is_dir = fs::symlink_metadata(from)?.is_dir();
    let mine = if is_dir {
        fs::create_dir(to)?;
        None
    } else {
        // (Windows answers "access denied" for a folder at `to`: a taken name, as the move with `MoveFileExW` says it)
        let taken = |e: io::Error| if e.kind() == io::ErrorKind::PermissionDenied && fs::symlink_metadata(to).is_ok() { io::Error::new(io::ErrorKind::AlreadyExists, e) } else { e };
        let f = OpenOptions::new().write(true).create_new(true).open(to).map_err(taken)?;
        Some(identity(&f.metadata()?))
    };
    let undo = |e: io::Error| {
        // take the placeholder away again, but only while it is still ours and empty
        let ours = match mine {
            None => !simulated_crash() && fs::remove_dir(to).is_ok(),
            Some(id) => match fs::symlink_metadata(to) {
                Ok(m) if m.is_file() && m.len() == 0 && identity(&m) == id => {
                    cleanup_remove(to);
                    true
                }
                _ => false,
            },
        };
        if ours {
            e
        } else {
            io::Error::new(io::ErrorKind::AlreadyExists, "the target appeared while it was moved")
        }
    };
    if let Err(e) = hit!(Reserve) {
        return Err(undo(e));
    }
    if let Some(id) = mine {
        match fs::symlink_metadata(to) {
            Ok(m) if m.is_file() && m.len() == 0 && identity(&m) == id => {}
            _ => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "the target appeared while it was moved")),
        }
    }
    fs::rename(from, to).map_err(undo)
}

/// `renameat2(RENAME_NOREPLACE)` on Linux. `None` when it is not available here (old kernels,
/// file systems without support).
#[cfg(target_os = "linux")]
fn renameat2_noreplace(from: &Path, to: &Path) -> Option<io::Result<()>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let a = CString::new(from.as_os_str().as_bytes()).ok()?;
    let b = CString::new(to.as_os_str().as_bytes()).ok()?;
    // SAFETY: both pointers are valid NUL-terminated strings that outlive the call.
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE) };
    if r == 0 {
        return Some(Ok(()));
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::EINVAL) | Some(libc::ENOSYS) | Some(libc::ENOTSUP) => None,
        _ => Some(Err(e)),
    }
}

/// `renamex_np(RENAME_EXCL)` on macOS. `None` when the file system does not support it.
#[cfg(target_os = "macos")]
fn renameat2_noreplace(from: &Path, to: &Path) -> Option<io::Result<()>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let a = CString::new(from.as_os_str().as_bytes()).ok()?;
    let b = CString::new(to.as_os_str().as_bytes()).ok()?;
    // SAFETY: both pointers are valid NUL-terminated strings that outlive the call.
    let r = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) };
    if r == 0 {
        return Some(Ok(()));
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::ENOTSUP) | Some(libc::EINVAL) => None,
        _ => Some(Err(e)),
    }
}

/// `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING` on Windows: it fails if the target exists
/// (`std::fs::rename` would replace it).
#[cfg(windows)]
fn renameat2_noreplace(from: &Path, to: &Path) -> Option<io::Result<()>> {
    let (a, b) = (win32_path(from), win32_path(to));
    // SAFETY: both buffers are NUL-terminated UTF-16 strings that outlive the call.
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileExW(a.as_ptr(), b.as_ptr(), 0) };
    if ok != 0 {
        return Some(Ok(()));
    }
    let e = io::Error::last_os_error();
    // ERROR_ALREADY_EXISTS (183) and ERROR_FILE_EXISTS (80) say AlreadyExists; a folder at the
    // target may also come back as access denied, so look
    if matches!(e.raw_os_error(), Some(80) | Some(183)) || (e.kind() == io::ErrorKind::PermissionDenied && fs::symlink_metadata(to).is_ok()) {
        return Some(Err(io::Error::new(io::ErrorKind::AlreadyExists, "the target exists")));
    }
    Some(Err(e))
}

/// A path for a Win32 call, NUL-terminated. A long one (from 248 UTF-16 units, where folder calls
/// already fail; `std::fs` draws the line there as well) is made absolute and gets the `\\?\`
/// prefix, without which Windows refuses paths over 260 characters (`MAX_PATH`, DATA-013): a
/// vault deep in a profile folder with a 200-byte note name is over it.
/// Whether another handle to the file or folder `path` is open, by any program: Windows then refuses to move the folder it is in (#1809). It is
/// opened for a moment with no sharing at all, which the system refuses in that case. Nothing is read.
#[cfg(windows)]
pub fn is_open_elsewhere(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};
    let opened = OpenOptions::new().read(true).share_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path);
    let refused = |e: io::Error| e.raw_os_error().is_some_and(|c| [ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION].contains(&(c as u32)));
    opened.is_err_and(refused)
}

#[cfg(windows)]
fn win32_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = p.as_os_str().encode_wide().collect();
    let mut out = if wide.len() < 248 {
        wide
    } else {
        match std::path::absolute(p) {
            Ok(abs) => verbatim(&abs.as_os_str().encode_wide().collect::<Vec<u16>>()),
            Err(_) => wide,
        }
    };
    out.push(0);
    out
}

/// An absolute Windows path (UTF-16) with the `\\?\` prefix: `C:\x` → `\\?\C:\x`, `\\server\share`
/// → `\\?\UNC\server\share`; a path that has a `\\?\` or `\\.\` prefix already stays as it is.
/// Expects what `std::path::absolute` gives on Windows (backslashes, no `.` or `..`).
#[cfg(any(windows, test))]
fn verbatim(abs: &[u16]) -> Vec<u16> {
    let starts = |pre: &str| abs.starts_with(&pre.encode_utf16().collect::<Vec<u16>>());
    if starts(r"\\?\") || starts(r"\\.\") {
        abs.to_vec()
    } else if starts(r"\\") {
        r"\\?\UNC\".encode_utf16().chain(abs[2..].iter().copied()).collect()
    } else {
        r"\\?\".encode_utf16().chain(abs.iter().copied()).collect()
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn renameat2_noreplace(_: &Path, _: &Path) -> Option<io::Result<()>> {
    None
}

/// An error that says which file it is about (the other file functions of Shale name their file the same way).
pub fn named(path: &Path, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

/// Counter that makes temporary names unique inside this process.
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Removes the temporary file when dropped, unless it was renamed into place.
struct TempGuard(Option<PathBuf>);

impl TempGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            cleanup_remove(&p);
        }
    }
}

/// The file to really write: `path` itself, or what it points to if it is a symbolic link (a
/// rename would otherwise replace the link with a plain file).
fn resolve(path: &Path) -> io::Result<PathBuf> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => fs::canonicalize(path).map_err(|e| named(path, e)),
        _ => Ok(path.to_path_buf()),
    }
}

/// A new, empty, uniquely named temporary file in the folder of `target` (created with
/// `O_EXCL`, so it can never be an existing file or somebody's link).
fn make_temp(target: &Path, perms: Perms) -> io::Result<(File, PathBuf)> {
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    hit!(OpenTemp).map_err(|e| named(target, e))?;
    // only Windows sets the owner-only list on the empty file; everywhere else the file starts 0600 for every kind
    #[cfg(not(windows))]
    let _ = perms;
    for _ in 0..100 {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let tmp = dir.join(format!("{TMP_PREFIX}{}-{n}-{nanos:x}", std::process::id()));
        let mut o = OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // every temporary file starts owner-only and is widened to what it should be only when it is complete (DATA-004, #1398)
            o.mode(PRIVATE_MODE);
        }
        match o.open(&tmp) {
            // Windows: still empty, so nothing is readable before the access list is owner-only (DATA-014)
            #[cfg(windows)]
            Ok(f) if perms == Perms::Private => match winacl::restrict_to_owner(&tmp, false) {
                Ok(()) => return Ok((f, tmp)),
                Err(e) => {
                    drop(f);
                    cleanup_remove(&tmp);
                    return Err(named(target, e));
                }
            },
            Ok(f) => return Ok((f, tmp)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(named(target, e)),
        }
    }
    Err(named(target, io::Error::new(io::ErrorKind::AlreadyExists, "no free temporary name")))
}

/// Give the new file `new` the extended attributes of the file at `old` (Linux, macOS): the tags and comments a file manager keeps, a
/// quarantine mark, and on Linux the POSIX access lists, which live in attributes (`system.posix_acl_access`). Every attribute alone is
/// best effort: one that cannot be read or set (a file system without them, a name only root may set) is skipped and the save goes on.
/// Not copied, and said in the spec (DATA-023): the owner and group, the access lists of macOS and Windows, Windows' alternate data
/// streams, and the hard links of the old file, which keep the old text.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn copy_attributes(old: &Path, new: &File) {
    use std::ffi::{c_char, c_void, CString};
    use std::os::unix::io::AsRawFd;
    fn list(fd: i32, buf: *mut c_char, len: usize) -> isize {
        #[cfg(target_os = "linux")]
        {
            // SAFETY: `buf` is null with length 0 or points to `len` writable bytes.
            unsafe { libc::flistxattr(fd, buf, len) }
        }
        #[cfg(target_os = "macos")]
        {
            // SAFETY: as above; the last argument is the options (none).
            unsafe { libc::flistxattr(fd, buf, len, 0) }
        }
    }
    fn get(fd: i32, name: &CString, buf: *mut c_void, len: usize) -> isize {
        #[cfg(target_os = "linux")]
        {
            // SAFETY: `name` is a NUL-terminated string; `buf` is null with length 0 or points to `len` writable bytes.
            unsafe { libc::fgetxattr(fd, name.as_ptr(), buf, len) }
        }
        #[cfg(target_os = "macos")]
        {
            // SAFETY: as above; position 0, options none.
            unsafe { libc::fgetxattr(fd, name.as_ptr(), buf, len, 0, 0) }
        }
    }
    fn set(fd: i32, name: &CString, value: &[u8]) -> bool {
        #[cfg(target_os = "linux")]
        {
            // SAFETY: `name` is a NUL-terminated string and `value` points to `value.len()` readable bytes.
            unsafe { libc::fsetxattr(fd, name.as_ptr(), value.as_ptr() as *const c_void, value.len(), 0) == 0 }
        }
        #[cfg(target_os = "macos")]
        {
            // SAFETY: as above; position 0, options none.
            unsafe { libc::fsetxattr(fd, name.as_ptr(), value.as_ptr() as *const c_void, value.len(), 0, 0) == 0 }
        }
    }
    let Ok(from) = File::open(old) else { return };
    let (a, b) = (from.as_raw_fd(), new.as_raw_fd());
    let size = list(a, std::ptr::null_mut(), 0);
    if size <= 0 {
        return;
    }
    let mut names = vec![0u8; size as usize];
    let got = list(a, names.as_mut_ptr() as *mut c_char, names.len());
    if got <= 0 {
        return;
    }
    names.truncate(got as usize);
    for name in names.split(|&c| c == 0).filter(|n| !n.is_empty()) {
        // the capabilities of a program (`setcap`) are not handed on to a new file: that is a privilege the person gave the old one
        if name == b"security.capability" {
            continue;
        }
        let Ok(name) = CString::new(name) else { continue };
        let len = get(a, &name, std::ptr::null_mut(), 0);
        if len < 0 {
            continue;
        }
        let mut value = vec![0u8; len as usize];
        let len = get(a, &name, value.as_mut_ptr() as *mut c_void, value.len());
        if len < 0 {
            continue;
        }
        value.truncate(len as usize);
        // an attribute that cannot be set is skipped
        let _ = set(b, &name, &value);
    }
}

/// No extended attributes to carry over here (Windows keeps what `ReplaceFileW` keeps, where that is used; see DATA-023).
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn copy_attributes(old: &Path, new: &File) {
    let _ = (old, new);
}

/// The folder a path is in; `.` for a bare file name.
#[cfg(unix)]
fn dir_of(p: &Path) -> &Path {
    match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    }
}

/// The permission bits a new file gets in `dir` (`0666` minus the umask, and what a default access list or the mount says: what `fs::write`
/// gives), found out by making a file there and looking at it: the umask of a process cannot be read without changing it, and changing it is
/// not safe with other threads. A temporary file is made owner-only and widened to this when it is complete. The answer is remembered **for
/// that folder only** (never for another: a folder with a default access list, a vfat or SMB mount say something else), at most 64 folders.
/// When the probe file cannot be made the answer is `0600`, the safe side, and it is tried again next time.
#[cfg(unix)]
fn new_file_mode(dir: &Path) -> u32 {
    mode_for(dir_key(dir), dir)
}

/// [`new_file_mode`] for the folder `key` (its path and the device it is on, [`dir_key`]), so a file system mounted over the folder after the answer
/// was found is asked again (#1421).
#[cfg(unix)]
fn mode_for(key: (PathBuf, u64), dir: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    static KNOWN: Remembered<u32> = Remembered::new();
    if let Some(mode) = KNOWN.get(&key) {
        return mode;
    }
    let probe = || -> io::Result<u32> {
        let name = dir.join(format!("{TMP_PREFIX}umask-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        let f = make_probe_file(&name, Some(DEFAULT_MODE))?;
        let mode = f.metadata().map(|m| m.permissions().mode() & 0o777);
        drop(f);
        cleanup_remove(&name);
        mode
    };
    match probe() {
        Ok(mode) => {
            KNOWN.put(key, mode);
            mode
        }
        // the probe says nothing: the safe mode, and it is asked again next time
        Err(_) => PRIVATE_MODE,
    }
}

/// Write a temporary file with `fill`, and make it durable (data synced) with the right permissions. `expect`: the bytes `fill` writes, when
/// the caller has them (not a streamed copy): the file is then read back and compared, see [`finish_file`].
fn write_temp(target: &Path, perms: Perms, keep: Option<&fs::Permissions>, old: Option<&Path>, durable: bool, expect: Option<&[u8]>, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<(TempGuard, PathBuf)> {
    let (f, tmp) = make_temp(target, perms)?;
    let guard = TempGuard(Some(tmp.clone()));
    finish_file(f, &tmp, &Finish { target, perms, keep, old, durable, expect, in_place: false }, fill)?;
    Ok((guard, tmp))
}

/// The read-back of a file made in place: `first` is the first answer; while it is "not found" the file is read again, for the bounded time of
/// [`empty_wait`].
#[cfg(unix)]
fn reread_until_visible(first: io::Result<Vec<u8>>, at: &Path) -> io::Result<Vec<u8>> {
    let (tries, pause) = empty_wait();
    let mut read = first;
    for _ in 0..tries {
        if !matches!(&read, Err(e) if e.kind() == io::ErrorKind::NotFound) {
            break;
        }
        std::thread::sleep(pause);
        read = hit!(ReadBack).and_then(|_| fs::read(at));
    }
    read
}

/// What [`finish_file`] needs to know about the file it completes.
struct Finish<'a> {
    /// the file the content is for (named in errors, its folder decides the mode)
    target: &'a Path,
    perms: Perms,
    keep: Option<&'a fs::Permissions>,
    old: Option<&'a Path>,
    durable: bool,
    expect: Option<&'a [u8]>,
    /// the file was made in place on a mount with no exclusive rename ([`create_in_place`]): the read-back waits for a name that is not visible yet
    in_place: bool,
}

/// Fill the new file `f` (at `at`, a temporary file, or the final file of [`create_in_place`]), give it its permissions, sync it, close it and,
/// when `expect` is given and the file is durable, **read it back and compare** (#1421). The read does two things. A network or FUSE client that
/// uploads a file after it was closed (rclone over FUSE with `--vfs-write-back 0s`) loses or misplaces a file that is renamed within
/// milliseconds of the close, and reading it first settles that (measured; see DATA-022). And a file system that stored something else than
/// it was given fails the save, the old file untouched. The cost is one read of what was just written (from the page cache on a local disk);
/// a streamed copy has no bytes to compare and is not read back, and neither is a scratch file (`durable` false).
fn finish_file(mut f: File, at: &Path, spec: &Finish, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let Finish { target, perms, keep, old, durable, expect, in_place } = *spec;
    hit!(Write).map_err(|e| named(target, e))?;
    fill(&mut f).map_err(|e| named(target, e))?;
    #[cfg(any(test, feature = "fault-injection"))]
    if let Err(e) = hit!(ShortWrite) {
        // the write stopped half way: the file keeps half of the content
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let _ = f.set_len(len / 2);
        return Err(named(target, e));
    }
    // what belongs to the old file besides its text (tags, access lists) goes along where the system allows; never a reason to fail a save
    if let Some(old) = old {
        if hit!(CopyAttrs).is_ok() {
            copy_attributes(old, &f);
        }
    }
    hit!(SetMode).map_err(|e| named(target, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let want = match (perms, keep) {
            (Perms::Private, _) => fs::Permissions::from_mode(PRIVATE_MODE),
            (_, Some(p)) => p.clone(),
            (_, None) => fs::Permissions::from_mode(new_file_mode(dir_of(target))),
        };
        // a file system that cannot set a mode (FAT-like mounts, gvfs: unsupported, or EPERM) leaves the file as it was made, owner only: never wider
        if let Err(e) = f.set_permissions(want) {
            if !tolerated(&e) {
                return Err(named(target, e));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (perms, keep);
    if durable {
        match hit!(SyncFile).and_then(|_| f.sync_all()) {
            Ok(()) => {}
            // a file system that cannot sync a file: the save goes on, and the program can learn it (DATA-025)
            Err(e) if is_unsupported(&e) => note_gap(target.parent().unwrap_or(Path::new("")), true),
            // a real error (the disk, EIO, a full disk) fails the save
            Err(e) => return Err(named(target, e)),
        }
    }
    drop(f);
    if let (true, Some(bytes)) = (durable, expect) {
        let read = hit!(ReadBack).and_then(|_| fs::read(at));
        // A file made in place on a mount (rclone) can be not visible for a moment after it was written and closed (a folder made a moment before, a listing
        // that is behind): "not found" for a file this very call made is waited for, bounded, never taken as "not made" (#1425). The file is there: an error
        // would send the caller on to the next free name, and two notes would stay.
        #[cfg(unix)]
        let read = if in_place { reread_until_visible(read, at) } else { read };
        #[cfg(not(unix))]
        let _ = in_place;
        match read {
            Ok(b) if b == bytes => {}
            Ok(_) => return Err(named(target, io::Error::new(io::ErrorKind::InvalidData, "the file reads back differently from what was written"))),
            Err(e) => return Err(named(target, e)),
        }
    }
    Ok(())
}

/// The folders where a sync was refused or failed, and which: the newest 32 (a bounded list; the program asks per vault, DATA-025).
static GAPS: std::sync::Mutex<Vec<(PathBuf, bool)>> = std::sync::Mutex::new(Vec::new());

/// Remember that the file system of `dir` could not sync a file (`file` true) or a folder.
fn note_gap(dir: &Path, file: bool) {
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let mut gaps = GAPS.lock().unwrap_or_else(|e| e.into_inner());
    if gaps.iter().any(|(d, f)| d == dir && *f == file) {
        return;
    }
    if gaps.len() >= 32 {
        gaps.remove(0);
    }
    gaps.push((dir.to_path_buf(), file));
}

/// What a file system could not promise (DATA-025): the saves worked, but there is no guarantee that they survive a power cut. The program
/// tells the person once per vault.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Durability {
    /// a file system refused to sync a file (a network or FUSE file system, some others): a save may be lost in a power cut
    pub file_sync_unsupported: bool,
    /// a folder could not be synced after a rename: the rename may be lost in a power cut (Windows has no folder sync and is not counted)
    pub folder_sync_gap: bool,
}

/// What could not be promised in `root` or below (a vault), since the program started: a gap of the settings folder or of another vault
/// is not this one's.
pub fn durability_gaps_in(root: &Path) -> Durability {
    let gaps = GAPS.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Durability::default();
    for (_, file) in gaps.iter().filter(|(d, _)| d.starts_with(root)) {
        if *file {
            out.file_sync_unsupported = true;
        } else {
            out.folder_sync_gap = true;
        }
    }
    out
}

/// Whether the error says the system cannot do the call at all (`ENOSYS`, `ENOTSUP`, `EOPNOTSUPP`, `EINVAL`; on Windows
/// `ERROR_INVALID_FUNCTION` and `ERROR_NOT_SUPPORTED`), not that something went wrong with the disk.
fn is_unsupported(e: &io::Error) -> bool {
    if e.kind() == io::ErrorKind::Unsupported {
        return true;
    }
    let code = e.raw_os_error();
    #[cfg(unix)]
    {
        code == Some(libc::ENOSYS) || code == Some(libc::ENOTSUP) || code == Some(libc::EOPNOTSUPP) || code == Some(libc::EINVAL)
    }
    #[cfg(windows)]
    {
        code == Some(1) || code == Some(50)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = code;
        false
    }
}

/// Makes the entries of the folder `dir` durable, such as a folder that was just made in it. Best effort, like the sync after a rename:
/// a failure is remembered ([`durability_gaps`]).
pub fn sync_folder(dir: &Path) {
    sync_dir(dir);
}

/// Make the rename of a file in `dir` durable. Best effort: the content is already in place and some file systems can't sync a folder, so a
/// failure here is not reported as a failed save; it is remembered ([`durability_gaps`]).
fn sync_dir(dir: &Path) {
    let synced = hit!(SyncDir).and_then(|_| sync_dir_now(dir));
    if synced.is_err() && !simulated_crash() {
        note_gap(dir, false);
    }
}

fn sync_dir_now(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
        File::open(dir).and_then(|d| d.sync_all())
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

/// Rename `from` over `to` (the replacing rename of an atomic save, DATA-013). On Windows the
/// target can be held open for a moment by a program that reads it (a virus scanner, the search
/// indexer, another reader of Shale): the rename then fails with "access denied" or "sharing
/// violation" and works a moment later, so it is tried again for about a second. Also the way an
/// update puts the program files in place (UPD-014 to UPD-017; a running program can be replaced
/// like this on Linux and macOS).
pub fn rename_replace(from: &Path, to: &Path) -> io::Result<()> {
    hit!(Rename)?;
    #[cfg(windows)]
    {
        let mut tries = 0;
        loop {
            match fs::rename(from, to) {
                Err(e) if tries < 40 && (e.kind() == io::ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(32) | Some(33))) => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                r => return r,
            }
        }
    }
    #[cfg(not(windows))]
    fs::rename(from, to)
}

/// The one body of the replacing writes. It takes the bytes and writes exactly them, so the decision on `bytes.is_empty()` below and the content
/// of the file cannot differ.
fn write_atomic_with(path: &Path, perms: Perms, follow_link: bool, bytes: &[u8]) -> io::Result<()> {
    let target = if follow_link { resolve(path)? } else { path.to_path_buf() };
    let existing = match fs::metadata(&target) {
        Ok(m) if m.is_dir() => return Err(named(path, io::Error::other("is a folder"))),
        Ok(m) => Some(m.permissions()),
        Err(_) => None,
    };
    refuse_read_only(path, existing.as_ref())?;
    // Where the folder has no rename that never replaces (an rclone mount), asked ONCE for both decisions below, so they cannot disagree:
    // - a file that is not there: another spelling of its name is the file that is there (a server that ignores letter case), and the rename of
    //   the temporary file would replace it (#1425);
    // - an empty text: no temporary file, see `empty_in_place` (#1421).
    #[cfg(unix)]
    if (existing.is_none() || bytes.is_empty()) && !folder_renames_noreplace(target.parent().unwrap_or(Path::new(""))) {
        if existing.is_none() {
            refuse_other_spelling(&target)?;
        }
        if bytes.is_empty() {
            return empty_in_place(&target, perms);
        }
    }
    let (mut guard, tmp) = write_temp(&target, perms, existing.as_ref(), existing.as_ref().map(|_| target.as_path()), true, Some(bytes), |f| f.write_all(bytes))?;
    rename_replace(&tmp, &target).map_err(|e| named(path, e))?;
    guard.disarm();
    sync_dir(target.parent().unwrap_or(Path::new(".")));
    Ok(())
}

/// Put what `fill` writes in the place of the file at `path`, **only while that file still holds exactly `expected`**: a temporary file
/// next to it, flushed, then exchanged with it like in [`replace_if_unchanged_in`], so `path` never holds a half and a version that
/// another program saves just before the exchange is put back. Where the file system cannot exchange, the file is read again just before
/// the one rename. The new text is streamed by `fill` and never held in memory. `false`: the file is gone or holds something else, and
/// nothing was changed. The permissions are those of the old file; a link below `root`, and a read-only file, are refused. An error
/// names the file where another version was kept, in the rare case that it could not be put back.
pub fn replace_unchanged_with(root: &Path, path: &Path, expected: &[u8], fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<bool> {
    ensure_no_links(root, path)?;
    let Ok(meta) = fs::metadata(path) else { return Ok(false) };
    refuse_read_only(path, Some(&meta.permissions()))?;
    let dir = path.parent().unwrap_or(Path::new(""));
    let exchange = folder_exchanges(dir);
    let (mut guard, tmp) = write_temp(path, Perms::Normal, Some(&meta.permissions()), Some(path), true, None, fill)?;
    if !matches!(fs::read(path), Ok(now) if now == expected) {
        return Ok(false);
    }
    let ours = digest(&tmp).map_err(|e| named(path, e))?;
    let is_ours = |p: &Path| digest(p).is_ok_and(|d| d == ours);
    let how = (Gone::Refuse, Perms::Normal);
    // (`Gone::Refuse`: the new text is never made again from memory, so none is passed)
    let done = if exchange { replace_by_exchange(path, expected, (&[], &is_ours), &tmp, guard, how) } else { replace_without_exchange(path, expected, &[], &tmp, &mut guard, how) };
    let kept = match done {
        Ok(Replaced::Done) => return Ok(true),
        Ok(Replaced::Changed { kept: None }) => return Ok(false),
        Ok(Replaced::Changed { kept: Some(p) }) | Ok(Replaced::Swapped { theirs: p }) => p,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    Err(named(path, io::Error::other(format!("it was saved by another program meanwhile; that version is kept as {}", kept.display()))))
}

/// The length and a hash of what the file at `path` holds, read in pieces: enough to tell our own new file from one that another program saved.
fn digest(path: &Path) -> io::Result<(u64, u64)> {
    use std::hash::Hasher;
    let mut file = File::open(path)?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let mut piece = vec![0; 1 << 16];
    let mut length = 0;
    loop {
        // a piece is filled to its end, so that equal contents are hashed in equal pieces
        let mut filled = 0;
        while filled < piece.len() {
            match file.read(&mut piece[filled..])? {
                0 => break,
                n => filled += n,
            }
        }
        hash.write(&piece[..filled]);
        length += filled as u64;
        if filled < piece.len() {
            return Ok((length, hash.finish()));
        }
    }
}

/// Remove the file at `path` in the vault `root` **only if it holds `expected`** (the caller read it and decided it may go): it is first
/// renamed aside, what was put aside is compared, and only then removed, so a version that another program saves after the caller's look is
/// never removed. `false`: it held something else and is back (or was gone already). A link below `root` is refused.
pub fn remove_if_unchanged_in(root: &Path, path: &Path, expected: &[u8]) -> io::Result<bool> {
    remove_if_in(root, path, |aside| Ok(fs::read(aside)? == expected))
}

/// [`remove_if_unchanged_in`] for a caller that knows the file another way than by its bytes in memory (its size and hash): `may_go` looks at
/// the file **after** it was put aside, at the path it gets, and says whether it may be removed. `false` or an error of `may_go`: the file is
/// back where it was.
pub fn remove_if_in(root: &Path, path: &Path, may_go: impl FnOnce(&Path) -> io::Result<bool>) -> io::Result<bool> {
    ensure_no_links(root, path)?;
    let dir = path.parent().unwrap_or(Path::new(""));
    let aside = swap_name(path).map_err(|e| named(path, e))?;
    match rename_noreplace(path, &aside) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(named(path, e)),
    }
    let looked = may_go(&aside);
    if matches!(looked, Ok(true)) {
        fs::remove_file(&aside).map_err(|e| named(path, e))?;
        sync_dir(dir);
        return Ok(true);
    }
    // not ours to remove: back where it was, over nothing (a file saved at the name meanwhile stays, and this one is kept beside it)
    rename_noreplace(&aside, path).map_err(|e| named(path, io::Error::new(e.kind(), format!("{e}; the file that was there is kept as {}", aside.display()))))?;
    looked.map_err(|e| named(path, e))
}

/// The start of the name of a file that an exchange (`replace_if_unchanged_in`) put aside: it holds the new text before the exchange and
/// the file that was replaced after it. The sweep of old temporary files (`.shale-tmp-`) never touches such a file: after a crash it may
/// hold the only copy of what another program wrote (#1398).
pub const SWAP_PREFIX: &str = ".shale-swap-";

/// How [`replace_if_unchanged_in`] ended. Nothing is ever lost in any of them.
#[derive(Debug, PartialEq, Eq)]
pub enum Replaced {
    /// The file was what the caller expected; it holds the new bytes now.
    Done,
    /// Another program changed the file after the caller looked: its version is still at the path, the new bytes were not written
    /// (the caller keeps them, as a conflict copy). `kept` is set in the rare case that a third version came out of the exchange: that
    /// file is kept at this path (hidden, never swept) and the caller should tell the person.
    Changed { kept: Option<PathBuf> },
    /// The new bytes are at the path, and the version of another program, which was there a moment before, could not be put back: it is
    /// kept at `theirs` (hidden, never swept); the caller should make it a conflict copy.
    Swapped { theirs: PathBuf },
}

/// Replace `path` with `bytes` only if it still holds `expected` (`None`: it must not exist), for the file inside the vault `root` (a link
/// is refused like in [`write_atomic_in`]). The caller read the file, decided that it is unchanged and wants the new text in; another program
/// can write between that look and the replacing rename, and its version would be gone (DATA-003, #1398). So the file is not renamed over:
///
/// 0. before anything is written it is found out, once per folder, whether the file system of the folder can **exchange** two files at all
///    ([`folder_exchanges`]); this decides how the new file is named, because a file that is renamed twice in a row is lost on some file
///    systems (see the end);
/// 1. the new bytes go to a temporary file, which is read back and compared (the file system may still be busy with it) and, where the file
///    system can exchange, renamed to a name that starts with [`SWAP_PREFIX`];
/// 2. that file and `path` are **exchanged** in one step (Linux `renameat2(RENAME_EXCHANGE)`, macOS `renamex_np(RENAME_SWAP)`, Windows
///    `ReplaceFileW` with a backup name), so the version that was at `path` is not destroyed but sits at the swap name;
/// 3. the swapped-out file is read: when it is what the caller expected it is removed ([`Replaced::Done`]); when it is not, the
///    exchange is made again, which puts the other program's version back ([`Replaced::Changed`]).
///
/// A crash between 2 and 3 leaves the swapped-out file under its hidden swap name, which nothing deletes. **A file system that cannot
/// exchange** (found out in step 0) gets the plain way and only that: the temporary file keeps its `.shale-tmp-` name, the file is read
/// again, and it is renamed over `path` **once**; the window between that read and the rename is microseconds long, and a version written
/// in it is lost. A crash there leaves the old note whole and a temporary file that the sweep may delete (the new text was never the only
/// copy: it is still in the editor). A file that was deleted meanwhile is written anew.
///
/// Why not rename twice (#1421): on an SMB share mounted with rclone over FUSE the client uploads a file after it was closed, and a
/// file that is renamed within a few milliseconds of its close or of the creation of its target is uploaded under the old name, or as an
/// empty file, or not at all, while the mount shows the right text until it forgets it. Two renames in a row (`.shale-tmp-X` to the
/// swap name, then over the note) lost the text or left a hidden file per save there. The read of the temporary file before the rename
/// is what settles the upload; it also proves that what is on disk is what the caller meant to write.
pub fn replace_if_unchanged_in(root: &Path, path: &Path, expected: Option<&[u8]>, bytes: &[u8]) -> io::Result<Replaced> {
    replace_checked(Some(root), path, expected, bytes, Gone::Renew, Perms::Normal)
}

/// [`replace_if_unchanged_in`] for a file of Shale's own outside any vault that holds secrets (the settings file, #1534): owner-only like
/// [`write_atomic_private`], and a link at `path` is followed like there (a dotfile manager keeps the file as a link): the temporary file is made
/// beside what the link points at and the checked replace is made there. The same outcomes, the same one implementation. Never for a path inside a vault:
/// those go through [`replace_if_unchanged_in`], which refuses a link.
pub fn replace_if_unchanged_private(path: &Path, expected: Option<&[u8]>, bytes: &[u8]) -> io::Result<Replaced> {
    replace_checked(None, path, expected, bytes, Gone::Renew, Perms::Private)
}

/// [`replace_if_unchanged_in`] for a file that must be there: the same checked replace with the same outcomes, but a file that is not there when
/// it starts, or that was deleted between the caller's look and the replace, is **not made again**: the answer is an error of kind
/// [`io::ErrorKind::NotFound`] that names the path, and no temporary or swap file stays. For a caller that edits a file that it read: a note that
/// the person or another program deleted must stay deleted (DATA-003, #1430).
pub fn replace_existing_if_unchanged_in(root: &Path, path: &Path, expected: &[u8], bytes: &[u8]) -> io::Result<Replaced> {
    replace_checked(Some(root), path, Some(expected), bytes, Gone::Refuse, Perms::Normal)
}

/// What a checked replace does with a file that is gone: write it anew ([`replace_if_unchanged_in`]) or refuse
/// ([`replace_existing_if_unchanged_in`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gone {
    Renew,
    Refuse,
}

/// The error of a file that was deleted meanwhile, for [`Gone::Refuse`].
fn deleted_meanwhile(path: &Path) -> io::Error {
    named(path, io::Error::new(io::ErrorKind::NotFound, "it was deleted meanwhile"))
}

/// The one implementation of [`replace_if_unchanged_in`], [`replace_existing_if_unchanged_in`] and [`replace_if_unchanged_private`]. `root`: the vault the
/// file is in, and a link at the path or in a folder of it below `root` is refused; `None`: a file of Shale's own, and a link at `path` is followed.
fn replace_checked(root: Option<&Path>, path: &Path, expected: Option<&[u8]>, bytes: &[u8], gone: Gone, perms: Perms) -> io::Result<Replaced> {
    let followed;
    let path = match root {
        Some(root) => {
            ensure_no_links(root, path)?;
            path
        }
        None => {
            followed = resolve(path)?;
            followed.as_path()
        }
    };
    let existing = match fs::metadata(path) {
        Ok(m) if m.is_dir() => return Err(named(path, io::Error::other("is a folder"))),
        Ok(m) => Some(m.permissions()),
        Err(e) if gone == Gone::Refuse && e.kind() == io::ErrorKind::NotFound => return Err(named(path, e)),
        Err(_) => None,
    };
    refuse_read_only(path, existing.as_ref())?;
    let dir = path.parent().unwrap_or(Path::new(""));
    // no file, and a file system that has neither a rename that never replaces nor a link: the file is made in place (#1423)
    #[cfg(unix)]
    if expected.is_none() && !folder_renames_noreplace(dir) {
        return match create_in_place(path, perms, true, None, Some(bytes), |f| f.write_all(bytes)) {
            Ok(()) => Ok(Replaced::Done),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Replaced::Changed { kept: None }),
            Err(e) => Err(e),
        };
    }
    // decided before the new file gets a name: a file system without an exchange never sees a swap name
    let exchange = expected.is_none() || folder_exchanges(dir);
    // an empty new text where the folder has neither an exchange nor a rename that never replaces: no temporary file, see `empty_in_place`
    #[cfg(unix)]
    if let (Some(want), true, false) = (expected, bytes.is_empty(), exchange) {
        if !folder_renames_noreplace(dir) {
            return replace_empty_in_place(path, want, gone, perms);
        }
    }
    let (mut guard, tmp) = write_temp(path, perms, existing.as_ref(), existing.as_ref().map(|_| path), true, Some(bytes), |f| f.write_all(bytes))?;
    let Some(want) = expected else {
        // there was no file: the rename that never replaces decides, so nothing of another program can be replaced
        return match rename_noreplace(&tmp, path) {
            Ok(()) => {
                guard.disarm();
                sync_dir(dir);
                Ok(Replaced::Done)
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Replaced::Changed { kept: None }),
            Err(e) => Err(named(path, e)),
        };
    };
    if !exchange {
        // one rename, from the temporary name: the guard (it holds `tmp`) removes the file when the save does not happen
        return replace_without_exchange(path, want, bytes, &tmp, &mut guard, (gone, perms));
    }
    replace_by_exchange(path, want, (bytes, &|p: &Path| fs::read(p).is_ok_and(|b| b == bytes)), &tmp, guard, (gone, perms))
}

/// Whether the file at a path is the new one of this save.
type IsOurs<'a> = &'a dyn Fn(&Path) -> bool;

/// The exchange way of [`replace_checked`]: the new file `tmp` (held by `guard`) gets its swap name and is exchanged with `path`. `bytes` is its
/// text for the ways that may write it again, `is_ours` says whether a file that comes out of an exchange is that new file.
fn replace_by_exchange(path: &Path, want: &[u8], (bytes, is_ours): (&[u8], IsOurs), tmp: &Path, mut guard: TempGuard, (gone, perms): (Gone, Perms)) -> io::Result<Replaced> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let swap = swap_name(path).map_err(|e| named(path, e))?;
    rename_noreplace(tmp, &swap).map_err(|e| named(path, e))?;
    // until the exchange the swap file holds only the new text: the guard removes it when the save fails
    guard.0 = Some(swap.clone());
    match exchange_files(&swap, path) {
        None => replace_without_exchange(path, want, bytes, &swap, &mut guard, (gone, perms)),
        // deleted meanwhile (the guard removes the swap file when this returns)
        Some(Err(e)) if gone == Gone::Refuse && e.kind() == io::ErrorKind::NotFound => Err(deleted_meanwhile(path)),
        Some(Err(e)) if e.kind() == io::ErrorKind::NotFound => {
            // deleted meanwhile (or never there): no conflict, the text is written anew, and only into a free name
            match rename_noreplace(&swap, path) {
                Ok(()) => {
                    guard.disarm();
                    sync_dir(dir);
                    Ok(Replaced::Done)
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Replaced::Changed { kept: None }),
                Err(e) => Err(named(path, e)),
            }
        }
        Some(Err(e)) => Err(named(path, e)),
        Some(Ok(old_at)) => {
            // from here the file that was replaced lives only at `old_at`: the guard must never remove it
            guard.disarm();
            match hit!(Verify).and_then(|_| fs::read(&old_at)) {
                Ok(came_out) if came_out == want => {
                    // the folder first, then the removal: a power cut cannot leave only the removal of the old file (DATA-022)
                    sync_dir(dir);
                    cleanup_remove(&old_at);
                    Ok(Replaced::Done)
                }
                Ok(_) => put_back(path, is_ours, &old_at),
                // it cannot be looked at: undo the exchange when possible, else both files stay where they are, and the error says where the other version is
                Err(e) => match exchange_files(&old_at, path) {
                    // theirs is back at the path; what came out is removed only when it is ours (a third program may have saved in that moment: then it is kept)
                    Some(Ok(ours_at)) if is_ours(&ours_at) => {
                        cleanup_remove(&ours_at);
                        Err(named(path, e))
                    }
                    Some(Ok(ours_at)) => Err(named(path, io::Error::new(e.kind(), format!("{e}; a version that was saved meanwhile is kept as {}", ours_at.display())))),
                    _ => Err(named(path, io::Error::new(e.kind(), format!("{e}; the version that was replaced is kept as {}", old_at.display())))),
                },
            }
        }
    }
}

/// The exchange found another program's version at `path` (now at `theirs_at`, ours at `path`): exchange again, so that theirs is back at `path`.
fn put_back(path: &Path, is_ours: IsOurs, theirs_at: &Path) -> io::Result<Replaced> {
    match exchange_files(theirs_at, path) {
        Some(Ok(ours_at)) if is_ours(&ours_at) => {
            cleanup_remove(&ours_at);
            Ok(Replaced::Changed { kept: None })
        }
        // a third program wrote in the same moment: what came out is not ours, and is kept
        Some(Ok(ours_at)) => Ok(Replaced::Changed { kept: Some(ours_at) }),
        // the first exchange cannot be undone: ours is at the path, theirs is kept
        _ => Ok(Replaced::Swapped { theirs: theirs_at.to_path_buf() }),
    }
}

/// [`replace_if_unchanged_in`] where the file system cannot exchange: look again, then rename `from` over the note, once (the window is
/// documented there). `from` is the temporary file, or, where the exchange was tried and refused after the file had its swap name (only a
/// system whose answer of [`folder_exchanges`] was wrong or is not asked, Windows), the swap file.
fn replace_without_exchange(path: &Path, want: &[u8], bytes: &[u8], from: &Path, guard: &mut TempGuard, (gone, perms): (Gone, Perms)) -> io::Result<Replaced> {
    #[cfg(not(unix))]
    let _ = (bytes, perms);
    let dir = path.parent().unwrap_or(Path::new(""));
    match fs::read(path) {
        Ok(now) if now == want => {
            rename_replace(from, path).map_err(|e| named(path, e))?;
            guard.disarm();
            sync_dir(dir);
            Ok(Replaced::Done)
        }
        Ok(_) => Ok(Replaced::Changed { kept: None }),
        // deleted meanwhile and not to be made again: the guard removes `from` when this returns
        Err(e) if gone == Gone::Refuse && e.kind() == io::ErrorKind::NotFound => Err(deleted_meanwhile(path)),
        // deleted meanwhile: written anew. Where the file system has no rename that never replaces the file is made in place; the guard
        // removes `from` when this returns
        #[cfg(unix)]
        Err(e) if e.kind() == io::ErrorKind::NotFound && !folder_renames_noreplace(dir) => match create_in_place(path, perms, true, None, Some(bytes), |f| f.write_all(bytes)) {
            Ok(()) => Ok(Replaced::Done),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Replaced::Changed { kept: None }),
            Err(e) => Err(e),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => match rename_noreplace(from, path) {
            Ok(()) => {
                guard.disarm();
                sync_dir(dir);
                Ok(Replaced::Done)
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Replaced::Changed { kept: None }),
            Err(e) => Err(named(path, e)),
        },
        Err(e) => Err(named(path, e)),
    }
}

/// Make the probe file `path` (a name that does not exist yet, made with `O_EXCL`) hold one byte, synced and read back. A probe file is made and
/// removed within milliseconds, and an EMPTY file that is made and removed at once stays on the server on an rclone mount with
/// `--vfs-cache-mode minimal` or `off` (the default): 40 of 40 probes were left there. One byte, read back before the removal, left none (#1421).
#[cfg(unix)]
fn make_probe_file(path: &Path, mode: Option<u32>) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut o = OpenOptions::new();
    o.write(true).create_new(true);
    if let Some(mode) = mode {
        o.mode(mode);
    }
    let mut f = o.open(path)?;
    // an error from here on (a full disk) removes the file again: the answer is then not remembered, and every save would leave another one
    if let Err(e) = hit!(ProbeWrite).and_then(|_| f.write_all(b"x")) {
        drop(f);
        cleanup_remove(path);
        return Err(e);
    }
    let _ = f.sync_all();
    let _ = fs::read(path);
    Ok(f)
}

/// Whether the file system of `dir` can exchange two files in one step, found out by trying it on two empty probe files (`.shale-tmp-probe-…`,
/// removed again, swept after a day when a crash leaves one) and remembered **for that folder only**, at most 64 folders: a mount below it is
/// another folder, and its answer is asked for itself. A probe that cannot be made or that fails for another reason than "not supported" (no
/// permission, a folder that cannot be written) says nothing and is not remembered: the save then goes the way that tries the exchange for
/// real. Windows is not asked (`ReplaceFileW` has no probe; its refusal is handled by [`replace_without_exchange`]); a system without any
/// exchange says no.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn folder_exchanges(dir: &Path) -> bool {
    static KNOWN: Remembered<bool> = Remembered::new();
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let key = dir_key(dir);
    if let Some(yes) = KNOWN.get(&key) {
        return yes;
    }
    match hit!(ProbeExchange) {
        // the tests say no: that is not what the file system said, so it is not remembered
        Err(e) if e.kind() == io::ErrorKind::Unsupported => return false,
        Err(_) => return true,
        Ok(()) => {}
    }
    let Some(answer) = probe_exchange(dir) else { return true };
    KNOWN.put(key, answer);
    answer
}

/// `Some(true)`: two files in `dir` were exchanged; `Some(false)`: the file system said "not supported"; `None`: the probe says nothing.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn probe_exchange(dir: &Path) -> Option<bool> {
    let make = |tag: &str| -> Option<PathBuf> {
        for _ in 0..100 {
            let p = dir.join(format!("{TMP_PREFIX}probe-{}-{}-{tag}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
            match make_probe_file(&p, None) {
                Ok(_) => return Some(p),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return None,
            }
        }
        None
    };
    let a = make("a")?;
    let Some(b) = make("b") else {
        cleanup_remove(&a);
        return None;
    };
    let answer = match exchange_raw(&a, &b) {
        None => Some(false),
        Some(Ok(_)) => Some(true),
        Some(Err(_)) => None,
    };
    cleanup_remove(&a);
    cleanup_remove(&b);
    answer
}

/// Windows and the rest ask nothing (the hook of the tests excepted): `ReplaceFileW` has no probe, and its refusal is handled by
/// [`replace_without_exchange`]; a system without any exchange says no.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn folder_exchanges(_: &Path) -> bool {
    !matches!(hit!(ProbeExchange), Err(e) if e.kind() == io::ErrorKind::Unsupported) && cfg!(windows)
}

/// Exchange the files `new` and `path`: `new` is at `path` afterwards and what was at `path` is in the file the answer names (on Linux
/// and macOS the name `new` itself; on Windows `ReplaceFileW` moves it to a backup name). `None` when the system or the file system has
/// no such call.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn exchange_files(new: &Path, path: &Path) -> Option<io::Result<PathBuf>> {
    match hit!(Exchange) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => return None,
        Err(e) => return Some(Err(e)),
        Ok(()) => {}
    }
    exchange_raw(new, path)
}

/// The call itself, without the hook of the tests (the probe of [`folder_exchanges`] uses it too).
#[cfg(target_os = "linux")]
fn exchange_raw(new: &Path, path: &Path) -> Option<io::Result<PathBuf>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let a = CString::new(new.as_os_str().as_bytes()).ok()?;
    let b = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: both pointers are valid NUL-terminated strings that outlive the call.
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_EXCHANGE) };
    if r == 0 {
        return Some(Ok(new.to_path_buf()));
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::EINVAL) | Some(libc::ENOSYS) | Some(libc::ENOTSUP) => None,
        _ => Some(Err(e)),
    }
}

/// See the Linux version: `renamex_np(RENAME_SWAP)`.
#[cfg(target_os = "macos")]
fn exchange_raw(new: &Path, path: &Path) -> Option<io::Result<PathBuf>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let a = CString::new(new.as_os_str().as_bytes()).ok()?;
    let b = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: both pointers are valid NUL-terminated strings that outlive the call.
    let r = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) };
    if r == 0 {
        return Some(Ok(new.to_path_buf()));
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::ENOTSUP) | Some(libc::EINVAL) => None,
        _ => Some(Err(e)),
    }
}

/// See the Linux version: `ReplaceFileW` puts `new` in place of `path` and keeps the old file under a backup name (a file name of its own
/// that starts with [`SWAP_PREFIX`]); it also keeps the attributes of the old file.
#[cfg(windows)]
fn exchange_files(new: &Path, path: &Path) -> Option<io::Result<PathBuf>> {
    match hit!(Exchange) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => return None,
        Err(e) => return Some(Err(e)),
        Ok(()) => {}
    }
    let backup = match swap_name(path) {
        Ok(b) => b,
        Err(e) => return Some(Err(e)),
    };
    let (replaced, replacement, backup_w) = (win32_path(path), win32_path(new), win32_path(&backup));
    let mut tries = 0;
    loop {
        // SAFETY: the three buffers are NUL-terminated UTF-16 strings that outlive the call; the last two arguments must be null.
        let ok = unsafe { windows_sys::Win32::Storage::FileSystem::ReplaceFileW(replaced.as_ptr(), replacement.as_ptr(), backup_w.as_ptr(), 0, std::ptr::null(), std::ptr::null()) };
        if ok != 0 {
            return Some(Ok(backup));
        }
        let e = io::Error::last_os_error();
        // a scanner or an indexer holds the file for a moment (as `rename_replace` has it): when nothing was moved, try again
        let moved = fs::symlink_metadata(path).is_err();
        if !moved && tries < 40 && (e.kind() == io::ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(32) | Some(33))) {
            tries += 1;
            std::thread::sleep(std::time::Duration::from_millis(25));
            continue;
        }
        // ERROR_UNABLE_TO_MOVE_REPLACEMENT_2 (1177): the old file is under the backup name and nothing is at the path. 1175 and 1176 leave
        // everything where it was, which the same look finds out.
        if moved && fs::symlink_metadata(&backup).is_ok() {
            return Some(Err(put_backup_back(path, &backup, e)));
        }
        return match e.raw_os_error() {
            // the file to replace is gone (ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND): the same answer as `renameat2`
            Some(2) | Some(3) => Some(Err(io::Error::new(io::ErrorKind::NotFound, e))),
            // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED: a file system that does not do it
            Some(1) | Some(50) => None,
            _ => Some(Err(e)),
        };
    }
}

/// `ReplaceFileW` failed after it moved the old file to `backup`: move it back to `path`, never over another file (the rename that does not
/// replace). The error to answer is `e` when that worked, else one that names where the file is.
#[cfg(any(windows, test))]
fn put_backup_back(path: &Path, backup: &Path, e: io::Error) -> io::Error {
    match rename_noreplace_once(backup, path) {
        Ok(()) => e,
        Err(back) => io::Error::new(back.kind(), format!("{}: the file could not be put back and is kept as {}: {back} (after: {e})", path.display(), backup.display())),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn exchange_files(_: &Path, _: &Path) -> Option<io::Result<PathBuf>> {
    None
}

/// Make the file `target` empty where the file system has neither an exchange nor a rename that never replaces (an rclone mount, #1421), and
/// the new content is nothing. The rename of a temporary file loses an empty file there: a read of nothing never waits for the upload that rclone
/// starts at the close, and the rename that follows is lost, so the OLD text stays on the server while the mount shows an empty note. So there
/// is no temporary file: a file that is not there is made in place ([`create_in_place`]), one that is there is **truncated in place**; the whole
/// new content is nothing, so no half state exists. The read-only refusal and the link check were made by the caller; a link is not followed
/// here (`O_NOFOLLOW`), the file keeps its mode (`Perms::Private`: owner only), it is synced, and an error says which file.
#[cfg(unix)]
fn empty_in_place(target: &Path, perms: Perms) -> io::Result<()> {
    // a file that comes and goes between the two steps is tried a few times, not for ever
    for _ in 0..5 {
        match truncate_in_place(target, perms) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => match create_in_place(target, perms, true, None, Some(b""), |_| Ok(())) {
                // another program made it in this moment: truncate that one, as the rename would have replaced it
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                r => return r,
            },
            r => return r,
        }
    }
    Err(named(target, io::Error::other("the file keeps appearing and disappearing")))
}

/// Truncate the existing file `target` to nothing, in place. `NotFound` when it is not there.
#[cfg(unix)]
fn truncate_in_place(target: &Path, perms: Perms) -> io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    // nothing is changed before this step: an error leaves the old text
    hit!(Truncate).map_err(|e| named(target, e))?;
    let f = OpenOptions::new().write(true).truncate(true).custom_flags(libc::O_NOFOLLOW).open(target).map_err(|e| named(target, e))?;
    if perms == Perms::Private {
        if let Err(e) = f.set_permissions(fs::Permissions::from_mode(PRIVATE_MODE)) {
            if !tolerated(&e) {
                return Err(named(target, e));
            }
        }
    }
    match hit!(SyncFile).and_then(|_| f.sync_all()) {
        Ok(()) => {}
        Err(e) if is_unsupported(&e) => note_gap(target.parent().unwrap_or(Path::new("")), true),
        Err(e) => return Err(named(target, e)),
    }
    drop(f);
    wait_until_empty(target)
}

/// How long [`wait_until_empty`] waits: the tries and the pause between them. A mount that caches what it read (rclone with `--vfs-cache-mode off` or
/// `minimal`) answered the OLD text for up to 1 to 5 ms after the file was emptied, and nothing later (40 of 40 notes empty from 5 ms on, #1421);
/// 400 tries of 5 ms are 2 s, which is ample. Only while a fault is armed on this thread (a test of a fault) the wait is three tries of a millisecond:
/// a test against a real mount waits as long as the program does.
#[cfg(unix)]
fn empty_wait() -> (u32, std::time::Duration) {
    #[cfg(any(test, feature = "fault-injection"))]
    if fault::armed() {
        return (3, std::time::Duration::from_millis(1));
    }
    (400, std::time::Duration::from_millis(5))
}

/// `Ok` only when the file reads back **empty**. The truncation is done and synced, and the file system the next read goes through may still show the
/// old text for a moment; a save that reported "done" at that moment would be taken for a change of another program by the next scan (the old text
/// comes back into the editor, or the person's text becomes a conflict copy). So the file is read until it is empty, for a bounded time; an error that
/// names the file when it is not (the caller keeps the edit as unsaved and tries again, DATA-009). An `EIO` of a look counts as "not yet" within the
/// same bound: rclone (`--vfs-cache-mode off`) answers the first read of a file that was just emptied with `EIO`, because it seeks to the size it
/// still has in its directory cache in a file that is empty now (#1421); the next look is fine. Every other error ends the wait at once, and when the
/// bound ends on an `EIO` that is the error. Only called where the folder has no rename that never replaces.
#[cfg(unix)]
fn wait_until_empty(target: &Path) -> io::Result<()> {
    let (tries, pause) = empty_wait();
    let mut eio = None;
    for attempt in 0..tries {
        if attempt > 0 {
            std::thread::sleep(pause);
        }
        // a test leaves the old text in place here (the file system that does not catch up), or fails the look
        match hit!(EmptyCheck).and_then(|_| fs::read(target)) {
            Ok(b) if b.is_empty() => return Ok(()),
            Ok(_) => eio = None,
            Err(e) if e.raw_os_error() == Some(libc::EIO) => eio = Some(e),
            Err(e) => return Err(named(target, e)),
        }
    }
    Err(named(target, eio.unwrap_or_else(|| io::Error::other("it was emptied, but it still shows its old text: the file system has not caught up, and the save will be tried again"))))
}

/// The checked save of an empty text where the folder cannot exchange and has no rename that never replaces: look at the note again, and
/// truncate it in place when it still is what the caller expected (the window between the look and the truncation is the one of the rename
/// way); a note that was deleted meanwhile is made anew, only into a free name.
#[cfg(unix)]
fn replace_empty_in_place(path: &Path, want: &[u8], gone: Gone, perms: Perms) -> io::Result<Replaced> {
    match fs::read(path) {
        Ok(now) if now == want => truncate_in_place(path, perms).map(|()| Replaced::Done),
        Ok(_) => Ok(Replaced::Changed { kept: None }),
        Err(e) if gone == Gone::Refuse && e.kind() == io::ErrorKind::NotFound => Err(deleted_meanwhile(path)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => match create_in_place(path, perms, true, None, Some(b""), |_| Ok(())) {
            Ok(()) => Ok(Replaced::Done),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Replaced::Changed { kept: None }),
            Err(e) => Err(e),
        },
        Err(e) => Err(named(path, e)),
    }
}

fn create_new_with(path: &Path, perms: Perms, durable: bool, keep: Option<&fs::Permissions>, expect: Option<&[u8]>, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok() {
        return Err(named(path, io::Error::new(io::ErrorKind::AlreadyExists, "the file exists")));
    }
    // a file system that refuses both `RENAME_NOREPLACE` and a hard link (an rclone mount) gets no temporary file and no rename at all: the
    // placeholder of the fallback loses the text there (#1423)
    #[cfg(unix)]
    if !folder_renames_noreplace(path.parent().unwrap_or(Path::new(""))) {
        return create_in_place(path, perms, durable, keep, expect, fill);
    }
    let (_guard, tmp) = write_temp(path, perms, keep, None, durable, expect, fill)?;
    // the guard removes the temporary name whether the move worked (it is gone then) or not
    rename_noreplace(&tmp, path).map_err(|e| named(path, e))?;
    if durable {
        sync_dir(path.parent().unwrap_or(Path::new(".")));
    }
    Ok(())
}

/// Removes the file a call made itself (`create_in_place`) when dropped, unless it was completed: only while the name still holds that very
/// file (device and inode), so a file that another program put there meanwhile is never removed. Not after a simulated crash.
#[cfg(unix)]
struct OwnFile {
    path: PathBuf,
    id: (u64, u64),
    done: bool,
}

#[cfg(unix)]
impl Drop for OwnFile {
    fn drop(&mut self) {
        if !self.done && fs::symlink_metadata(&self.path).is_ok_and(|m| m.is_file() && identity(&m) == self.id) {
            cleanup_remove(&self.path);
        }
    }
}

/// Make the new file `path` where the file system can neither rename without replacing nor link (see [`folder_renames_noreplace`]): the
/// target itself is created with `O_EXCL` (so it can never be a file of another program, whatever happens), filled, synced, closed and read
/// back, with no temporary file, no placeholder and no rename (#1423). A failed write removes only the file this call made. The price: a
/// crash in the middle leaves a half-written file under its final name (the spec row DATA-013 says what each caller loses then).
#[cfg(unix)]
fn create_in_place(path: &Path, perms: Perms, durable: bool, keep: Option<&fs::Permissions>, expect: Option<&[u8]>, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    hit!(OpenTemp).map_err(|e| named(path, e))?;
    refuse_other_spelling(path)?;
    let f = OpenOptions::new().write(true).create_new(true).mode(PRIVATE_MODE).open(path).map_err(|e| named(path, e))?;
    let mut own = OwnFile { path: path.to_path_buf(), id: identity(&f.metadata().map_err(|e| named(path, e))?), done: false };
    finish_file(f, path, &Finish { target: path, perms, keep, old: None, durable, expect, in_place: true }, fill)?;
    own.done = true;
    if durable {
        sync_dir(path.parent().unwrap_or(Path::new(".")));
    }
    Ok(())
}

/// Whether the file system of `dir` has a way to move a file without replacing something: `renameat2(RENAME_NOREPLACE)` (`renamex_np` on
/// macOS) or a hard link, tried on two empty probe files (`.shale-tmp-probe-…`) once per folder, remembered for that folder only (at most 64).
/// `false` only when both are refused as "not supported" (`EINVAL`, `ENOSYS`, `ENOTSUP`, `EPERM`: an rclone mount); an inconclusive probe
/// says `true` and is not remembered. Windows has the call and is never asked.
#[cfg(unix)]
fn folder_renames_noreplace(dir: &Path) -> bool {
    static KNOWN: Remembered<bool> = Remembered::new();
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let key = dir_key(dir);
    if let Some(yes) = KNOWN.get(&key) {
        return yes;
    }
    match hit!(ProbeNoReplace) {
        // the tests say no: not what the file system said, so not remembered
        Err(e) if e.kind() == io::ErrorKind::Unsupported => return false,
        Err(_) => return true,
        Ok(()) => {}
    }
    let Some(answer) = probe_noreplace(dir) else { return true };
    KNOWN.put(key, answer);
    answer
}

/// What a folder is for the answers that are remembered: its path **and the device it is on**, so a file system mounted over the same folder
/// after the question was asked (rclone over a vault folder) is asked again (#1424).
#[cfg(unix)]
fn dir_key(dir: &Path) -> (PathBuf, u64) {
    use std::os::unix::fs::MetadataExt;
    (dir.to_path_buf(), fs::metadata(dir).map(|m| m.dev()).unwrap_or(0))
}

/// The remembered answers about folders (yes or no, a mode), at most 64, the oldest goes first.
#[cfg(unix)]
struct Remembered<T>(std::sync::Mutex<Vec<((PathBuf, u64), T)>>);

#[cfg(unix)]
impl<T: Copy> Remembered<T> {
    const fn new() -> Remembered<T> {
        Remembered(std::sync::Mutex::new(Vec::new()))
    }

    fn get(&self, key: &(PathBuf, u64)) -> Option<T> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| k == key).map(|(_, yes)| *yes)
    }

    fn put(&self, key: (PathBuf, u64), answer: T) {
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if known.len() >= 64 {
            known.remove(0);
        }
        known.push((key, answer));
    }
}

#[cfg(unix)]
fn probe_noreplace(dir: &Path) -> Option<bool> {
    let name = |tag: &str| dir.join(format!("{TMP_PREFIX}probe-{}-{}-{tag}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    let (a, b) = (name("a"), name("b"));
    make_probe_file(&a, None).ok()?;
    let answer = match renameat2_noreplace(&a, &b) {
        Some(Ok(())) => Some(true),
        Some(Err(_)) => None,
        None => match fs::hard_link(&a, &b) {
            Ok(()) => Some(true),
            Err(e) if is_unsupported(&e) || e.kind() == io::ErrorKind::PermissionDenied => Some(false),
            Err(_) => None,
        },
    };
    cleanup_remove(&a);
    cleanup_remove(&b);
    answer
}

#[cfg(test)]
mod fault_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::Arc;

    /// A symbolic link `link` to `target`, or false when this system does not let the test make one.
    fn try_link(target: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(target, link);
        #[cfg(windows)]
        let made = if target.is_dir() { std::os::windows::fs::symlink_dir(target, link) } else { std::os::windows::fs::symlink_file(target, link) };
        made.is_ok()
    }

    /// A small deterministic random generator, so the tests need no extra crate.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn bytes(&mut self) -> Vec<u8> {
            // many empty and small contents, some large; bytes are arbitrary (not UTF-8)
            let len = match self.next() % 8 {
                0 => 0,
                1 => 1,
                2 => 1 + (self.next() % 4096) as usize,
                3 => 200_000 + (self.next() % 300_000) as usize,
                _ => (self.next() % 300) as usize,
            };
            (0..len).map(|_| (self.next() >> 24) as u8).collect()
        }
    }

    fn tmp(tag: &str) -> test_dir::TestDir {
        let d = test_dir::TestDir::new(&format!("fsutil-{tag}"));
        d
    }

    /// The names in a folder.
    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    // spec: DATA-022
    #[test]
    fn data_022_asking_whether_two_files_can_be_exchanged_leaves_nothing_in_the_folder() {
        let d = tmp("probe");
        fs::write(d.join("a.md"), b"one").unwrap();
        exchange_supported(&d);
        assert_eq!(names(&d), vec!["a.md"]);
    }

    // spec: DATA-004
    #[test]
    fn write_atomic_writes_and_replaces() {
        let d = tmp("basic");
        let p = d.join("a.md");
        write_atomic(&p, b"one").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"one");
        write_atomic(&p, b"two, longer").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two, longer");
        write_atomic(&p, b"x").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"x");
        assert_eq!(names(&d), vec!["a.md"]);
    }

    // spec: DATA-004
    #[test]
    fn random_contents_survive_repeated_overwrites() {
        let d = tmp("fuzz");
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let paths: Vec<PathBuf> = (0..4).map(|i| d.join(format!("note {i} ü.md"))).collect();
        let mut expect: Vec<Option<Vec<u8>>> = vec![None; paths.len()];
        for _ in 0..300 {
            let i = (rng.next() % paths.len() as u64) as usize;
            let data = rng.bytes();
            write_atomic(&paths[i], &data).unwrap();
            expect[i] = Some(data);
            // every file written so far still holds exactly its last content
            for (p, e) in paths.iter().zip(&expect) {
                match e {
                    Some(e) => assert_eq!(&fs::read(p).unwrap(), e),
                    None => assert!(!p.exists()),
                }
            }
        }
        assert_eq!(names(&d).len(), paths.len(), "no temporary files left: {:?}", names(&d));
    }

    // spec: DATA-004
    #[test]
    fn empty_large_and_non_utf8_contents() {
        let d = tmp("sizes");
        let p = d.join("f.bin");
        for data in [vec![], vec![0u8], vec![0xff, 0xfe, 0x00, 0xc3], vec![7u8; 5_000_000], "Müll ✓ 日本語".as_bytes().to_vec()] {
            write_atomic(&p, &data).unwrap();
            assert_eq!(read(&p).unwrap(), data);
        }
    }

    // spec: DATA-004, DATA-024
    #[cfg(unix)]
    #[test]
    fn existing_permissions_are_kept_and_new_files_get_the_default() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("perms");
        let p = d.join("run.sh");
        fs::write(&p, "old").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o750)).unwrap();
        write_atomic(&p, b"new").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o750);
        let q = d.join("ro.md");
        fs::write(&q, "old").unwrap();
        fs::set_permissions(&q, fs::Permissions::from_mode(0o444)).unwrap();
        // a read-only file is refused, whoever asks (DATA-024); the other modes are kept
        let e = write_atomic(&q, b"new").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert!(e.to_string().contains("read-only") && e.to_string().contains("ro.md"), "{e}");
        assert_eq!(fs::metadata(&q).unwrap().permissions().mode() & 0o777, 0o444);
        assert_eq!(fs::read(&q).unwrap(), b"old");
        let w = d.join("rw.md");
        fs::write(&w, "old").unwrap();
        fs::set_permissions(&w, fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&w, b"new").unwrap();
        assert_eq!(fs::metadata(&w).unwrap().permissions().mode() & 0o777, 0o640);
        // a new file: like fs::write (0666 minus the umask), so never executable
        let n = d.join("new.md");
        write_atomic(&n, b"x").unwrap();
        let mode = fs::metadata(&n).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o111, 0);
        assert_eq!(mode & 0o600, 0o600);
    }

    // spec: DATA-004, DATA-014
    #[cfg(unix)]
    #[test]
    fn private_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("private");
        let p = d.join("sub").join("config.json");
        fs::create_dir(p.parent().unwrap()).unwrap();
        fs::set_permissions(p.parent().unwrap(), fs::Permissions::from_mode(0o700)).unwrap();
        write_atomic_private(&p, b"one").unwrap();
        write_atomic_private(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(p.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        // a file that was wider before becomes owner-only
        let w = d.join("wide");
        fs::write(&w, "x").unwrap();
        fs::set_permissions(&w, fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic_private(&w, b"y").unwrap();
        assert_eq!(fs::metadata(&w).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // spec: DATA-004
    #[cfg(unix)]
    #[test]
    fn failed_writes_leave_the_original_and_no_temp_file() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("readonly");
        let p = d.join("a.md");
        write_atomic(&p, b"precious").unwrap();
        fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
        // root ignores folder permissions, so only check when the folder really is closed
        let closed = File::create(d.join("probe")).is_err();
        let r = write_atomic(&p, b"new");
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        if closed {
            assert!(r.is_err());
            assert_eq!(fs::read(&p).unwrap(), b"precious");
            assert_eq!(names(&d), vec!["a.md"]);
        }
    }

    // spec: DATA-004
    #[test]
    fn errors_name_the_file_and_touch_nothing() {
        let d = tmp("errors");
        // a missing folder is an error (no folders are made), and nothing appears
        let p = d.join("no").join("such").join("a.md");
        let e = write_atomic(&p, b"x").unwrap_err();
        assert!(e.to_string().contains("a.md"), "{e}");
        assert!(!d.join("no").exists());
        // writing "over" a folder fails and leaves it alone
        let sub = d.join("folder");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("inside"), "keep").unwrap();
        assert!(write_atomic(&sub, b"x").is_err());
        assert_eq!(fs::read(sub.join("inside")).unwrap(), b"keep");
        assert_eq!(names(&d), vec!["folder"]);
    }

    // spec: DATA-004, SEC-079
    #[cfg(unix)]
    #[test]
    fn writing_through_a_symlink_keeps_the_link() {
        let d = tmp("symlink");
        let real = d.join("real.md");
        let link = d.join("link.md");
        fs::write(&real, "old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic_follow(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"new");
    }

    // spec: CFG-095, DATA-003, SEC-047
    #[test]
    fn cfg_095_the_private_checked_replace_follows_a_link_at_the_path_and_the_vault_one_still_refuses_it() {
        // the break: in `replace_checked` let the `None` arm of `root` read `followed = path.to_path_buf();` (the link is replaced, not followed)
        let d = tmp("private-link");
        let outside = tmp("private-link-outside");
        let real = outside.join("real.toml");
        fs::write(&real, b"old").unwrap();
        let link = d.join("config.toml");
        if !try_link(&real, &link) {
            println!("cfg_095: no link can be made here, skipped");
            return;
        }
        assert_eq!(replace_if_unchanged_private(&link, Some(b"old"), b"new").unwrap(), Replaced::Done);
        assert!(is_link(&fs::symlink_metadata(&link).unwrap()), "the link stays a link");
        assert_eq!(fs::read(&real).unwrap(), b"new", "its target got the text");
        // a vault never follows: the same link is refused and nothing is written behind it
        let err = replace_if_unchanged_in(&d, &link, Some(b"new"), b"again").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&real).unwrap(), b"new");
    }

    // spec: CFG-095, DATA-003
    #[test]
    fn cfg_095_the_private_checked_replace_leaves_a_changed_file_alone_and_makes_an_owner_only_file() {
        // the break: in `replace_checked` pass `Perms::Normal` to the `write_temp` call (the file is not owner-only, on unix); or delete the comparison of the bytes (the changed file is replaced)
        let d = tmp("private-changed");
        let p = d.join("config.toml");
        fs::write(&p, b"theirs").unwrap();
        assert_eq!(replace_if_unchanged_private(&p, Some(b"old"), b"new").unwrap(), Replaced::Changed { kept: None });
        assert_eq!(fs::read(&p).unwrap(), b"theirs");
        assert_eq!(names(&d), vec!["config.toml"], "nothing of ours is left behind");
        fs::write(&p, b"old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        }
        assert_eq!(replace_if_unchanged_private(&p, Some(b"old"), b"new").unwrap(), Replaced::Done);
        assert_eq!(fs::read(&p).unwrap(), b"new");
        // no file: it is made, owner-only
        let q = d.join("fresh.toml");
        assert_eq!(replace_if_unchanged_private(&q, None, b"x").unwrap(), Replaced::Done);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for f in [&p, &q] {
                assert_eq!(fs::metadata(f).unwrap().permissions().mode() & 0o777, PRIVATE_MODE, "{} is owner-only", f.display());
            }
        }
    }

    // spec: SEC-047, SEC-056, SEC-079
    #[test]
    fn sec_047_write_atomic_refuses_a_link_at_the_target() {
        let d = tmp("plain-nolink");
        let outside = tmp("plain-nolink-outside");
        fs::write(outside.join("f"), "outside").unwrap();
        if !try_link(&outside.join("f"), &d.join("note.md")) {
            println!("sec_047: no link can be made here, skipped");
            return;
        }
        let err = write_atomic(&d.join("note.md"), b"new").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(err.to_string().contains("note.md"), "the error names the file: {err}");
        assert_eq!(fs::read_to_string(outside.join("f")).unwrap(), "outside");
        write_atomic_follow(&d.join("note.md"), b"followed").unwrap();
        assert_eq!(fs::read_to_string(outside.join("f")).unwrap(), "followed");
    }

    // spec: DATA-004
    #[test]
    fn create_new_never_clobbers() {
        let d = tmp("create");
        let p = d.join("a.md");
        create_new(&p, b"first").unwrap();
        let e = create_new(&p, b"second").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&p).unwrap(), b"first");
        assert_eq!(names(&d), vec!["a.md"]);
        // not even a dangling link or a folder is replaced
        #[cfg(unix)]
        {
            let l = d.join("dangling");
            std::os::unix::fs::symlink(d.join("nowhere"), &l).unwrap();
            assert!(create_new(&l, b"x").is_err());
            assert!(!d.join("nowhere").exists());
        }
        let f = d.join("folder");
        fs::create_dir(&f).unwrap();
        assert!(create_new(&f, b"x").is_err());
        assert!(f.is_dir());
        create_new(&d.join("empty"), b"").unwrap();
        assert_eq!(fs::read(d.join("empty")).unwrap(), b"");
    }

    // spec: DATA-004, DATA-013
    #[test]
    fn only_one_of_many_creators_wins() {
        let d = tmp("race-create");
        let p = Arc::new(d.join("a.md"));
        let handles: Vec<_> = (0..8u8)
            .map(|i| {
                let p = p.clone();
                std::thread::spawn(move || create_new(&p, &[i; 1000]).is_ok())
            })
            .collect();
        let wins = handles.into_iter().map(|h| h.join().unwrap()).filter(|w| *w).count();
        assert_eq!(wins, 1);
        let data = fs::read(&*p).unwrap();
        assert_eq!(data.len(), 1000);
        assert!(data.iter().all(|b| *b == data[0]));
        assert_eq!(names(&d), vec!["a.md"]);
    }

    // spec: DATA-004
    #[test]
    fn copy_new_copies_without_clobbering() {
        let d = tmp("copy");
        let mut rng = Rng(42);
        let data = rng.bytes();
        fs::write(d.join("src"), &data).unwrap();
        copy_new(&d.join("src"), &d.join("dest")).unwrap();
        assert_eq!(fs::read(d.join("dest")).unwrap(), data);
        assert_eq!(copy_new(&d.join("src"), &d.join("dest")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert!(copy_new(&d.join("missing"), &d.join("other")).is_err());
        assert!(!d.join("other").exists());
        assert_eq!(names(&d), vec!["dest", "src"]);
    }

    // spec: DATA-004
    #[test]
    fn the_scratch_variants_appear_whole_never_replace_and_leave_no_temporary_file() {
        let d = tmp("scratch");
        create_new_scratch(&d.join("a"), b"one").unwrap();
        assert_eq!(fs::read(d.join("a")).unwrap(), b"one");
        assert_eq!(create_new_scratch(&d.join("a"), b"two").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(d.join("a")).unwrap(), b"one", "a file that is there is never replaced");
        // a link that is there is no free name either, and nothing is written through it
        let outside = tmp("scratch-outside");
        fs::write(outside.join("f"), "keep").unwrap();
        if try_link(&outside.join("f"), &d.join("planted")) {
            assert_eq!(create_new_scratch(&d.join("planted"), b"x").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(outside.join("f")).unwrap(), b"keep");
        }
        // content that is made while it is written: a failure halfway leaves no file and no temporary file
        let e = create_new_scratch_with(&d.join("b"), |f| {
            f.write_all(b"half")?;
            Err(io::Error::other("the source broke"))
        })
        .unwrap_err();
        assert!(e.to_string().contains(&d.join("b").display().to_string()) && e.to_string().contains("the source broke"), "{e}");
        assert!(!d.join("b").exists());
        create_new_scratch_with(&d.join("c"), |f| f.write_all(b"whole")).unwrap();
        assert_eq!(fs::read(d.join("c")).unwrap(), b"whole");
        // a copy
        fs::write(d.join("src"), b"copied").unwrap();
        copy_new_scratch(&d.join("src"), &d.join("dest")).unwrap();
        assert_eq!(fs::read(d.join("dest")).unwrap(), b"copied");
        assert_eq!(copy_new_scratch(&d.join("src"), &d.join("dest")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert!(copy_new_scratch(&d.join("missing"), &d.join("other")).is_err());
        assert!(!d.join("other").exists());
        let mut found = names(&d);
        found.retain(|n| n != "planted");
        assert_eq!(found, vec!["a", "c", "dest", "src"]);
    }

    // spec: SEC-047
    #[cfg(unix)]
    #[test]
    fn sec_047_a_link_in_the_path_below_the_root_is_refused() {
        let d = tmp("nolinks");
        let outside = tmp("nolinks-outside");
        fs::create_dir_all(d.join("a/b")).unwrap();
        fs::write(outside.join("f"), "x").unwrap();
        std::os::unix::fs::symlink(&*outside, d.join("a/link")).unwrap();
        std::os::unix::fs::symlink(outside.join("f"), d.join("a/filelink")).unwrap();
        ensure_no_links(&d, &d.join("a/b/new/deeper.md")).unwrap();
        ensure_no_links(&d, &d).unwrap();
        for bad in [d.join("a/link"), d.join("a/link/x.md"), d.join("a/link/x/y.md"), d.join("a/filelink")] {
            assert_eq!(ensure_no_links(&d, &bad).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "{}", bad.display());
        }
        assert_eq!(ensure_no_links(&d, &outside.join("f")).unwrap_err().kind(), io::ErrorKind::InvalidInput, "a path outside the root");
    }

    // spec: SEC-056, SEC-062
    #[test]
    fn sec_056_write_atomic_in_never_writes_into_what_a_link_points_at() {
        let d = tmp("writein");
        let outside = tmp("writein-outside");
        fs::write(outside.join("f"), "outside").unwrap();
        if !try_link(&outside.join("f"), &d.join("note.md")) {
            println!("sec_056: no link can be made here, skipped");
            return;
        }
        let err = write_atomic_in(&d, &d.join("note.md"), b"new").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read_to_string(outside.join("f")).unwrap(), "outside", "the target of the link is untouched");
        // a plain file, or none, is written
        write_atomic_in(&d, &d.join("plain.md"), b"one").unwrap();
        write_atomic_in(&d, &d.join("plain.md"), b"two").unwrap();
        assert_eq!(fs::read_to_string(d.join("plain.md")).unwrap(), "two");
    }

    // spec: SEC-049
    #[cfg(unix)]
    #[test]
    fn sec_049_a_copy_has_no_special_bits_and_no_write_access_for_others() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("copymode");
        fs::write(d.join("src"), "x").unwrap();
        fs::set_permissions(d.join("src"), fs::Permissions::from_mode(0o6777)).unwrap();
        copy_new(&d.join("src"), &d.join("dest")).unwrap();
        let mode = fs::metadata(d.join("dest")).unwrap().permissions().mode();
        assert_eq!(mode & 0o7000, 0, "no setuid, setgid or sticky bit: {mode:o}");
        assert_eq!(mode & 0o022, 0, "no write access for group and others: {mode:o}");
        assert_eq!(mode & 0o700, 0o700, "the owner keeps what the original gave: {mode:o}");
        assert_eq!(copied_mode(0o777, 0o600), 0o700, "a umask of 077 leaves nothing to group and others");
        assert_eq!(copied_mode(0o664, 0o644), 0o644);
    }

    // spec: SEC-048
    #[cfg(unix)]
    #[test]
    fn sec_048_a_private_new_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("newprivate");
        create_new_private(&d.join("chat.md"), b"hi").unwrap();
        assert_eq!(fs::metadata(d.join("chat.md")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(create_new_private(&d.join("chat.md"), b"again").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    }

    // spec: DATA-004, DATA-013
    #[test]
    fn rename_noreplace_moves_files_and_folders_but_never_replaces() {
        let d = tmp("rename");
        fs::write(d.join("a"), "A").unwrap();
        fs::write(d.join("b"), "B").unwrap();
        assert_eq!(rename_noreplace(&d.join("a"), &d.join("b")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(d.join("a")).unwrap(), b"A");
        assert_eq!(fs::read(d.join("b")).unwrap(), b"B");
        rename_noreplace(&d.join("a"), &d.join("c")).unwrap();
        assert_eq!(fs::read(d.join("c")).unwrap(), b"A");
        assert!(!d.join("a").exists());
        fs::create_dir(d.join("dir1")).unwrap();
        fs::create_dir(d.join("dir2")).unwrap();
        assert_eq!(rename_noreplace(&d.join("dir1"), &d.join("dir2")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        // a file onto a folder and a folder onto a file are refused too, and nothing is lost
        fs::write(d.join("f"), "F").unwrap();
        assert!(rename_noreplace(&d.join("f"), &d.join("dir2")).is_err());
        assert!(rename_noreplace(&d.join("dir2"), &d.join("f")).is_err());
        assert_eq!(fs::read(d.join("f")).unwrap(), b"F");
        assert!(d.join("dir2").is_dir());
        rename_noreplace(&d.join("dir1"), &d.join("dir3")).unwrap();
        assert!(d.join("dir3").is_dir() && !d.join("dir1").exists());
        assert!(rename_noreplace(&d.join("missing"), &d.join("x")).is_err());
    }

    // spec: DATA-013, NET-005
    #[test]
    fn a_rename_that_only_changes_letter_case_works_also_where_letter_case_is_ignored() {
        let d = tmp("case-rename");
        fs::write(d.join("plan.md"), "P").unwrap();
        fs::create_dir(d.join("notes")).unwrap();
        fs::write(d.join("notes").join("x"), "X").unwrap();
        // on every system: afterwards the folder lists the new spelling, and the content is kept
        rename_noreplace(&d.join("plan.md"), &d.join("Plan.md")).unwrap();
        rename_noreplace(&d.join("notes"), &d.join("Notes")).unwrap();
        assert_eq!(names(&d), vec!["Notes", "Plan.md"]);
        assert_eq!(fs::read(d.join("Plan.md")).unwrap(), b"P");
        assert_eq!(fs::read(d.join("Notes").join("x")).unwrap(), b"X");
        // the two steps on their own (macOS and Windows take them): the temporary name is gone
        rename_through_temp_name(&d.join("Plan.md"), &d.join("PLAN.md")).unwrap();
        assert_eq!(names(&d), vec!["Notes", "PLAN.md"]);
        // a second step that fails is undone: nothing is replaced and nothing is lost
        fs::write(d.join("other"), "O").unwrap();
        assert_eq!(rename_through_temp_name(&d.join("PLAN.md"), &d.join("other")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(names(&d), vec!["Notes", "PLAN.md", "other"]);
        assert_eq!((fs::read(d.join("PLAN.md")).unwrap(), fs::read(d.join("other")).unwrap()), (b"P".to_vec(), b"O".to_vec()));
        // another name, another folder, or a target that is not there is no case-only rename
        assert!(!is_case_only_rename(&d.join("PLAN.md"), &d.join("other")));
        assert!(!is_case_only_rename(&d.join("PLAN.md"), &d.join("Notes").join("plan.md")));
        assert!(!is_case_only_rename(&d.join("PLAN.md"), &d.join("plan 2.md")));
        // where letter case counts, two real files are two names, and one never replaces the other
        if fs::write(d.join("plan.md"), "Q").is_ok() && names(&d).len() == 4 {
            assert!(!is_case_only_rename(&d.join("PLAN.md"), &d.join("plan.md")));
            assert_eq!(rename_noreplace(&d.join("PLAN.md"), &d.join("plan.md")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(d.join("plan.md")).unwrap(), b"Q");
        } else {
            // where it does not, the other spelling is the same file
            assert!(is_case_only_rename(&d.join("PLAN.md"), &d.join("plan.md")));
            println!("this file system ignores letter case: the part with two files that differ in it is skipped");
        }
    }

    // spec: DATA-013
    #[test]
    fn rename_noreplace_works_on_paths_longer_than_260_characters() {
        // Windows refuses a path over 260 characters without the \\?\ prefix
        let d = tmp("rename-long");
        let deep = d.join("f".repeat(120)).join("g".repeat(120));
        fs::create_dir_all(&deep).unwrap();
        let (a, b) = (deep.join(format!("{}.md", "a".repeat(150))), deep.join(format!("{}.md", "b".repeat(150))));
        assert!(b.as_os_str().len() > 300);
        create_new(&a, b"A").unwrap();
        rename_noreplace(&a, &b).unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"A");
        create_new(&a, b"A2").unwrap();
        assert_eq!(rename_noreplace(&a, &b).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&b).unwrap(), b"A");
    }

    // spec: DATA-013
    #[test]
    fn a_long_windows_path_gets_the_verbatim_prefix_once() {
        let v = |p: &str| String::from_utf16(&verbatim(&p.encode_utf16().collect::<Vec<u16>>())).unwrap();
        assert_eq!(v(r"C:\Users\me\vault\note.md"), r"\\?\C:\Users\me\vault\note.md");
        assert_eq!(v(r"\\server\share\vault\note.md"), r"\\?\UNC\server\share\vault\note.md");
        assert_eq!(v(r"\\?\C:\already"), r"\\?\C:\already");
        assert_eq!(v(r"\\.\pipe\x"), r"\\.\pipe\x");
    }

    // spec: DATA-004
    #[test]
    fn the_fallback_without_renameat2_has_the_same_no_replace_guarantee() {
        let d = tmp("rename-fallback");
        fs::write(d.join("a"), "A").unwrap();
        fs::write(d.join("b"), "B").unwrap();
        // name taken: nothing moves, nothing is replaced
        assert_eq!(rename_noreplace_fallback(&d.join("a"), &d.join("b")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(d.join("a")).unwrap(), b"A");
        assert_eq!(fs::read(d.join("b")).unwrap(), b"B");
        // free name: the file is moved (no second name is left behind)
        rename_noreplace_fallback(&d.join("a"), &d.join("c")).unwrap();
        assert_eq!(fs::read(d.join("c")).unwrap(), b"A");
        assert_eq!(names(&d), vec!["b", "c"]);
        // folders: no hard link, so the exists check decides (also for an empty target folder)
        fs::create_dir(d.join("dir1")).unwrap();
        fs::write(d.join("dir1/x"), "X").unwrap();
        fs::create_dir(d.join("dir2")).unwrap();
        assert_eq!(rename_noreplace_fallback(&d.join("dir1"), &d.join("dir2")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        rename_noreplace_fallback(&d.join("dir1"), &d.join("dir3")).unwrap();
        assert_eq!(fs::read(d.join("dir3/x")).unwrap(), b"X");
        assert!(!d.join("dir1").exists());
        // a file onto a folder, a missing source, a missing target folder
        assert_eq!(rename_noreplace_fallback(&d.join("b"), &d.join("dir2")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(rename_noreplace_fallback(&d.join("missing"), &d.join("y")).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(rename_noreplace_fallback(&d.join("b"), &d.join("nodir/z")).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(fs::read(d.join("b")).unwrap(), b"B");
    }

    // spec: DATA-004
    #[test]
    fn a_file_another_library_wrote_can_be_synced_and_a_missing_one_is_named() {
        // Windows refuses to flush a file that was opened for reading only: a regression of the
        // mail index backup ("Access is denied")
        let d = tmp("sync");
        fs::write(d.join("backup.sqlite"), "data").unwrap();
        sync_file(&d.join("backup.sqlite")).unwrap();
        assert!(sync_file(&d.join("missing.sqlite")).unwrap_err().to_string().contains("missing.sqlite"));
    }

    // spec: DATA-013
    #[test]
    fn the_atomic_save_replaces_but_the_no_replace_rename_does_not() {
        // std::fs::rename replaces the target on Windows and Unix alike: that is what a save
        // needs, and what rename_noreplace must never do
        let d = tmp("replace-vs-noreplace");
        fs::write(d.join("old"), "old").unwrap();
        fs::write(d.join("new"), "new").unwrap();
        fs::rename(d.join("new"), d.join("old")).unwrap();
        assert_eq!(fs::read(d.join("old")).unwrap(), b"new");
        fs::write(d.join("again"), "again").unwrap();
        assert_eq!(rename_noreplace(&d.join("again"), &d.join("old")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(d.join("old")).unwrap(), b"new");
        assert_eq!(fs::read(d.join("again")).unwrap(), b"again");
    }

    // spec: DATA-004, DATA-010
    #[test]
    fn reads_report_errors_with_the_name() {
        let d = tmp("read");
        let e = read(d.join("missing.md")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert!(e.to_string().contains("missing.md"));
        fs::write(d.join("bad.md"), [0x66, 0xff, 0xfe]).unwrap();
        let e = read_to_string(d.join("bad.md")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        assert!(e.to_string().contains("bad.md"));
        assert_eq!(read(d.join("bad.md")).unwrap(), vec![0x66, 0xff, 0xfe]);
        assert!(read(&d).is_err(), "a folder is not readable as a file");
        fs::write(d.join("ok.md"), "Müll").unwrap();
        assert_eq!(read_to_string(d.join("ok.md")).unwrap(), "Müll");
        fs::write(d.join("empty.md"), "").unwrap();
        assert_eq!(read_to_string(d.join("empty.md")).unwrap(), "");
    }

    // spec: DATA-004, DATA-013
    #[test]
    fn concurrent_writers_never_produce_a_torn_file() {
        let d = tmp("race");
        let p = Arc::new(d.join("shared.md"));
        let mut rng = Rng(7);
        // each writer has its own content (different sizes), so a mix would be visible
        let contents: Arc<Vec<Vec<u8>>> = Arc::new((0..6u8).map(|i| vec![i + 1; 1 + (rng.next() % 400_000) as usize]).collect());
        write_atomic(&p, &contents[0]).unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // all seven threads start together, so the reader runs while the writers write
        let start = Arc::new(std::sync::Barrier::new(7));
        let reader = {
            let (p, c, stop, start) = (p.clone(), contents.clone(), stop.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                let mut seen = 0;
                // at least one read even if the writers were done first on a busy machine
                while seen == 0 || !stop.load(Ordering::Relaxed) {
                    let data = read(&*p).unwrap();
                    assert!(c.contains(&data), "torn read of {} bytes", data.len());
                    seen += 1;
                }
                seen
            })
        };
        let writers: Vec<_> = (0..6)
            .map(|i| {
                let (p, c, start) = (p.clone(), contents.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    for _ in 0..25 {
                        write_atomic(&p, &c[i]).unwrap();
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        stop.store(true, Ordering::Relaxed);
        assert!(reader.join().unwrap() > 0);
        let last = fs::read(&*p).unwrap();
        assert!(contents.contains(&last));
        assert_eq!(names(&d), vec!["shared.md"], "no temporary files left");
    }

    #[test]
    fn temporary_names_are_unique() {
        let d = tmp("names");
        let mut seen = HashSet::new();
        let mut files = Vec::new();
        for _ in 0..50 {
            let (f, p) = make_temp(&d.join("x"), Perms::Normal).unwrap();
            assert!(seen.insert(p.clone()));
            files.push((f, p));
        }
    }

    // spec: DATA-010
    #[test]
    fn a_small_text_file_is_read_and_a_big_or_odd_one_is_none() {
        let d = test_dir::TestDir::new("fsutil-small");
        std::fs::write(d.join("a.txt"), "abc").unwrap();
        std::fs::write(d.join("bin"), [0xff, 0xfe]).unwrap();
        std::fs::write(d.join("big"), "x".repeat(10)).unwrap();
        assert_eq!(read_small_to_string(d.join("a.txt"), 10).as_deref(), Some("abc"));
        assert_eq!(read_small_to_string(d.join("big"), 10), None, "the limit is exclusive");
        assert_eq!(read_small_to_string(d.join("big"), 11).as_deref(), Some("xxxxxxxxxx"));
        assert_eq!(read_small_to_string(d.join("bin"), 10), None, "not UTF-8");
        assert_eq!(read_small_to_string(d.join("missing"), 10), None);
    }
}
