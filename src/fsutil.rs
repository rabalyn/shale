//! The one place where user data is read from and written to disk.
//!
//! "We never lose or corrupt data": a crash, a full disk or a second writer must never leave a
//! half-written file. Every save in Shale therefore goes through this module, so the safe
//! behaviour is written, and tested, exactly once. A test (`guard_tests::no_unsafe_file_calls_outside_fsutil`)
//! fails if any other source file of the program, of the crates below `crates/` (the add-ons) or the
//! build script calls `fs::write`, `File::create`, `File::open`, `OpenOptions`, `fs::copy`, `fs::read`,
//! `fs::read_to_string` or `fs::rename` in code that is not compiled only for tests; a place that must
//! do so is a named, reasoned exception of that test (#1366).
//!
//! - [`write_atomic`] replaces a file in one step: the new content is written to a temporary
//!   file in the same folder, synced to disk and renamed over the original. Readers see the old
//!   or the new file, never a mix. On any error the original is untouched and the temporary
//!   file is removed.
//! - [`create_new`] and [`copy_new`] create a file but never overwrite an existing one.
//! - [`rename_noreplace`] moves a file or folder but never replaces the target.
//! - [`read`] and [`read_to_string`] return errors that name the file; nothing is silently empty.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

// The safe write, create, copy, rename and read functions are the crate `shale-fsio`, which the add-ons use too (#1366); they are
// re-exported here, so every caller keeps writing `fsutil::write_atomic`.
use shale_fsio::named;
pub use shale_fsio::refuse_link_at;
#[cfg(unix)]
use shale_fsio::PRIVATE_MODE;
pub use shale_fsio::{
    copy_new, copy_new_plain_from, copy_new_scratch, create_new, create_new_private, create_new_scratch, create_new_scratch_with, ensure_no_links, is_case_only_rename, is_link, make_dirs_in, open_append, open_in_folder_no_follow,
    open_read, read, read_small, read_small_to_string, read_to_string, remove_if_in, remove_if_unchanged_in, rename_noreplace, rename_replace, replace_existing_if_unchanged_in, replace_if_unchanged_in, replace_if_unchanged_private,
    replace_unchanged_with, sync_file, sync_folder, write_atomic, write_atomic_follow, write_atomic_in, write_atomic_private,
};
#[cfg(windows)]
pub(crate) use shale_fsio::{is_open_elsewhere, winacl};

pub use shale_fsio::Replaced;

/// Make the folder `dir` of a state file that is written without its vault's root: below a `.shale` folder the vault is what holds that folder, and it must be
/// there ([`make_dirs_in`]); a folder of Shale's own, outside every vault, is made with all its parents (DATA-050).
pub fn make_state_dirs(dir: &Path) -> io::Result<()> {
    // (a folder that is there, also a `.shale` that is a link, is left to the writer)
    if dir.is_dir() {
        return Ok(());
    }
    match dir.ancestors().find(|a| a.file_name().is_some_and(|n| n == ".shale")).and_then(Path::parent) {
        Some(vault) => make_dirs_in(vault, dir),
        None => fs::create_dir_all(dir),
    }
}

/// Make the folder `dir`: with [`make_dirs_in`] when it is in the vault at `root`, else (a folder of Shale's own, outside the vault, as the device files of a
/// synced vault) with all its parents (DATA-050).
pub fn make_dirs_for(root: &Path, dir: &Path) -> io::Result<()> {
    if !root.as_os_str().is_empty() && dir.starts_with(root) {
        make_dirs_in(root, dir)
    } else {
        fs::create_dir_all(dir)
    }
}

/// Windows: what tells one file from another even when its name and times are the same: the volume
/// and the file index (the counterpart of the inode, DATA-002). A file made by an atomic save has
/// a new one. None if it cannot be read.
#[cfg(windows)]
pub fn file_identity(path: &Path) -> Option<(u32, u64)> {
    volume_and_index(&File::open(path).ok()?)
}

#[cfg(windows)]
fn volume_and_index(file: &File) -> Option<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    // SAFETY: the handle is open for as long as `file` lives and the struct is filled by the call.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return None;
    }
    Some((info.dwVolumeSerialNumber, (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)))
}

/// Windows: which file an open handle is (IMP-101). The two kinds are never equal to each other.
#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileId {
    /// the volume serial number and the 128-bit file ID (`FileIdInfo`)
    Wide(u64, [u8; 16]),
    /// the volume serial number and the 64-bit file index, where the file system has no `FileIdInfo`
    Index(u32, u64),
}

/// Windows: what of a file's state the standard library does not give (IMP-101): which file it is and when it was
/// last changed (the counterpart of the device, inode and `ctime` of Unix).
#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChangeStamp {
    pub(crate) file: FileId,
    /// `FILE_BASIC_INFO::ChangeTime`, 100 ns since 1601
    pub(crate) changed: i64,
}

/// Windows: the [`ChangeStamp`] of an open file. None when any part cannot be read, and when the file system keeps
/// no change time or gives no file number (0): a caller then has no stamp, never a weaker one.
#[cfg(windows)]
pub(crate) fn change_stamp(file: &File) -> Option<ChangeStamp> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileBasicInfo, FileIdInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO, FILE_ID_INFO};
    // SAFETY: the handle is open for as long as `file` lives; the struct is plain numbers and its size is passed.
    let mut basic: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileBasicInfo, (&raw mut basic).cast(), size_of::<FILE_BASIC_INFO>() as u32) } == 0 || basic.ChangeTime <= 0 {
        return None;
    }
    // SAFETY: as above.
    let mut id: FILE_ID_INFO = unsafe { std::mem::zeroed() };
    let wide = unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo, (&raw mut id).cast(), size_of::<FILE_ID_INFO>() as u32) } != 0 && id.FileId.Identifier != [0; 16];
    let file = if wide {
        FileId::Wide(id.VolumeSerialNumber, id.FileId.Identifier)
    } else {
        // FAT and some network shares
        let (volume, index) = volume_and_index(file).filter(|(_, index)| *index != 0)?;
        FileId::Index(volume, index)
    };
    Some(ChangeStamp { file, changed: basic.ChangeTime })
}

/// Windows: open the file at `path` to ask what it is, never to read it: a link (or another name surrogate reparse
/// point) is opened itself, not followed (SEC-047), and no other program's share mode stands in the way.
#[cfg(windows)]
pub(crate) fn open_attributes(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES};
    std::fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)
}

/// Make a folder (and its parents) that only the owner can enter (mode 0700; on Windows a
/// protected access list for the user and `SYSTEM`, DATA-014). A folder that exists gets its
/// permissions tightened.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    winacl::restrict_to_owner(path, true).map_err(|e| named(path, e))?;
    Ok(())
}

/// Make one new folder that only the owner can enter. A path that already exists (a folder or a
/// link someone else made) is an error: it is never adopted.
pub fn create_private_dir_new(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let b = {
        use std::os::unix::fs::DirBuilderExt;
        let mut b = fs::DirBuilder::new();
        b.mode(0o700);
        b
    };
    #[cfg(not(unix))]
    let b = fs::DirBuilder::new();
    b.create(path).map_err(|e| named(path, e))?;
    // Windows: the folder is empty while it still has the access list of its place (DATA-014)
    #[cfg(windows)]
    if let Err(e) = winacl::restrict_to_owner(path, true) {
        let _ = fs::remove_dir(path);
        return Err(named(path, e));
    }
    Ok(())
}

/// May `folder` be removed as the managed folder of a tool Shale installs below `<data>/shale`
/// (`what`: "the managed TeX Live")? Only one of the `allowed` folders, which is a real folder: a
/// link is never followed, and neither is a link in the place of `<data>/shale` (TEX-003, SYNC-028).
pub fn removable_folder(data: &Path, folder: &Path, allowed: &[PathBuf], what: &str) -> Result<(), String> {
    if !allowed.iter().any(|a| a == folder) {
        return Err(format!("{} is not the folder of {what}", folder.display()));
    }
    let real_dir = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink());
    if !real_dir(&data.join("shale")) {
        return Err(format!("{} is not a plain folder", data.join("shale").display()));
    }
    if !real_dir(folder) {
        return Err(format!("{} is not a plain folder (a link, or a file): nothing was removed", folder.display()));
    }
    Ok(())
}

/// A new private folder for the temporary files of one job, with everything in it removed when this is dropped.
pub struct OwnDir(PathBuf);

impl OwnDir {
    /// A folder below `base` (made when missing). One that is there, left by a Shale that was stopped or made by another one, is never adopted.
    pub fn new_in(base: &Path) -> io::Result<OwnDir> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        fs::create_dir_all(base)?;
        loop {
            let dir = base.join(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_string());
            match create_private_dir_new(&dir) {
                Ok(()) => return Ok(OwnDir(dir)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for OwnDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A folder `<prefix>-<user id>` for temporary files that must stay private: in the user's runtime
/// folder when there is one (already private), else in the system temp folder, where an existing
/// path of that name that is not a folder of the current user is refused.
pub fn private_temp_root(prefix: &str) -> io::Result<PathBuf> {
    private_temp_root_in(&crate::userdirs::runtime_dir().unwrap_or_else(crate::userdirs::temp_dir), prefix)
}

/// [`private_temp_root`] below the folder `base`, which the caller picked (a short one, for a socket).
pub fn private_temp_root_in(base: &Path, prefix: &str) -> io::Result<PathBuf> {
    #[cfg(unix)]
    let who = unsafe { libc::geteuid() }.to_string();
    // Windows: the system temp folder is the user's own (`%TEMP%` inside the profile, DATA-014)
    #[cfg(not(unix))]
    let who = String::from("user");
    let dir = base.join(format!("{prefix}-{who}"));
    if let Ok(m) = fs::symlink_metadata(&dir) {
        #[cfg(unix)]
        let ours = {
            use std::os::unix::fs::MetadataExt;
            m.is_dir() && m.uid() == unsafe { libc::geteuid() }
        };
        // no owner id to compare here: a plain folder (not a link) in the user's own temp folder
        #[cfg(not(unix))]
        let ours = m.is_dir() && !m.file_type().is_symlink();
        if !ours {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the temp folder is not ours"));
        }
    }
    ensure_private_dir(&dir)?;
    Ok(dir)
}

/// An advisory lock on a file, held as long as the value (or a [`handle`](FileLock::handle) of it) lives. Dropping it
/// unlocks the file **before** it is closed: a lock belongs to the open file, and a child process that another
/// thread is starting at this moment (between `fork` and `exec`) holds a copy of every open file for a few
/// milliseconds, so closing alone would leave the lock held until the child's `exec`.
pub struct FileLock {
    file: std::sync::Arc<File>,
}

impl FileLock {
    /// Another handle on the same lock (for a job that converts it on another thread): it is one lock, released when the
    /// last handle is dropped.
    pub fn handle(&self) -> FileLock {
        FileLock { file: self.file.clone() }
    }
}

impl std::ops::Deref for FileLock {
    type Target = File;

    fn deref(&self) -> &File {
        &self.file
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        if let Some(file) = std::sync::Arc::get_mut(&mut self.file) {
            // (a lock that cannot be given back is let go when the file is closed)
            let _ = file.unlock();
        }
    }
}

/// Open (creating it owner-only) a lock file and take an exclusive advisory lock on it without
/// waiting. `Ok(Some(lock))`: the lock is held as long as the value lives; the operating
/// system releases it when the process ends, also after a crash. `Ok(None)`: another process
/// (or another open of the file) holds it. Any other problem is an error.
/// (`flock` on Linux and macOS, `LockFileEx` on Windows, through the standard library.)
pub fn try_lock_file(path: &Path) -> io::Result<Option<FileLock>> {
    try_lock_file_as(path, false)
}

/// [`try_lock_file`] for a lock that many may hold together (`shared`) while no exclusive one is
/// held, as the vault lock needs it (CLI-013): the window holds it shared while a vault is open,
/// a sync takes it exclusive.
pub fn try_lock_file_as(path: &Path, shared: bool) -> io::Result<Option<FileLock>> {
    lock_at(path, shared, true)
}

/// [`try_lock_file`] for a lock file in a folder that other people or programs share, such as the `.git` folder of a vault on a
/// network share: the folder is left exactly as it is (no tightened permissions or access list), and the lock file is made
/// readable by anyone who may use the folder, so that every computer and user that syncs the vault meets the same lock (SYNC-126).
/// An error means this folder cannot hold a lock (a file system without locking, no right to write).
pub fn try_lock_file_in_place(path: &Path) -> io::Result<Option<FileLock>> {
    lock_at(path, false, false)
}

fn lock_at(path: &Path, shared: bool, private: bool) -> io::Result<Option<FileLock>> {
    if private {
        if let Some(dir) = path.parent() {
            ensure_private_dir(dir)?;
        }
    }
    let mut o = OpenOptions::new();
    o.create(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(if private { PRIVATE_MODE } else { 0o666 });
    }
    let f = o.open(path).map_err(|e| named(path, e))?;
    #[cfg(windows)]
    if private {
        winacl::restrict_to_owner(path, false).map_err(|e| named(path, e))?;
    }
    match if shared { f.try_lock_shared() } else { f.try_lock() } {
        Ok(()) => Ok(Some(FileLock { file: std::sync::Arc::new(f) })),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(named(path, e)),
    }
}

/// Change the lock `file` holds (taken by [`try_lock_file_as`]) to shared or exclusive without
/// opening the file again: `flock` locks of two opens conflict even in one process, so a holder
/// that wants the other kind must convert its own. `Ok(true)`: it holds the new kind now.
/// `Ok(false)`: another holder is in the way and the old kind is held again (the conversion is not
/// atomic: the old lock goes first, so it is taken back, which can fail when someone got between;
/// that is an error).
pub fn convert_lock(file: &File, shared: bool) -> io::Result<bool> {
    // (Windows cannot convert a lock: it lets go first)
    #[cfg(windows)]
    file.unlock()?;
    let take = |shared: bool| if shared { file.try_lock_shared() } else { file.try_lock() };
    match take(shared) {
        Ok(()) => Ok(true),
        Err(fs::TryLockError::Error(e)) => Err(e),
        Err(fs::TryLockError::WouldBlock) => match take(!shared) {
            Ok(()) => Ok(false),
            Err(fs::TryLockError::WouldBlock) => Err(io::Error::new(io::ErrorKind::WouldBlock, "the lock was taken by another process meanwhile")),
            Err(fs::TryLockError::Error(e)) => Err(e),
        },
    }
}

/// `YYYY-MM-DD-HHMMSS` in local time: the date of a `.broken-` name.
pub fn broken_stamp() -> String {
    let (days, sod) = crate::time::utc_to_local(crate::time::now());
    let (y, m, d) = crate::time::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}-{:02}{:02}{:02}", sod / 3600, sod % 3600 / 60, sod % 60)
}

/// `name.broken-YYYY-MM-DD-HHMMSS` next to the file (a number is added if that is taken).
pub fn broken_name(path: &Path) -> PathBuf {
    let stamp = broken_stamp();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = path.with_file_name(format!("{name}.broken-{stamp}"));
    let mut n = 1;
    while std::fs::symlink_metadata(&out).is_ok() {
        out = path.with_file_name(format!("{name}.broken-{stamp}-{n}"));
        n += 1;
    }
    out
}

/// Keep the damaged file at `path` beside itself under [`broken_name`] and say where; nothing is replaced.
pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let kept = broken_name(path);
    rename_noreplace(path, &kept)?;
    Ok(kept)
}

/// Keep the unusable record `path` of the vault `root` beside itself under [`broken_name`], so that a new one can start and nothing is lost (#1433): the move is made only
/// after [`ensure_no_links`], so a link in the way (`.shale`, the trash folder) is an error and nothing outside the vault is renamed (SEC-047, SEC-056). Never over a file.
/// `Some(new path)` when it was moved, `None` when it is gone already; a warning says where it went, `what` names it ("the record of downloaded files").
pub fn keep_beside(root: &Path, path: &Path, what: &str) -> io::Result<Option<PathBuf>> {
    ensure_no_links(root, path)?;
    let kept = broken_name(path);
    match rename_noreplace(path, &kept) {
        Ok(()) => {
            tracing::warn!("{what} could not be used; it is kept as {}", kept.display());
            Ok(Some(kept))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Open an owner-only file for a debug log (not user data): started empty, or with `append`
/// added to. Created with mode 0600. A link at `path` is an error and is never followed (#1360).
pub fn open_private_log(path: &Path, append: bool) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        ensure_private_dir(dir)?;
    }
    refuse_link_at(path)?;
    let mut o = OpenOptions::new();
    o.create(true);
    if append {
        o.append(true);
    } else {
        o.write(true).truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        // O_NOFOLLOW: a link that appears after the check above is refused by the open itself
        o.mode(PRIVATE_MODE).custom_flags(libc::O_NOFOLLOW);
        let f = o.open(path)?;
        // an older file may have been created with wider permissions
        f.set_permissions(fs::Permissions::from_mode(PRIVATE_MODE))?;
        Ok(f)
    }
    #[cfg(not(unix))]
    {
        let f = o.open(path)?;
        #[cfg(windows)]
        winacl::restrict_to_owner(path, false)?;
        Ok(f)
    }
}

/// What names this very file or folder, not only its path: the device and inode, on Windows the
/// volume and file index. Two paths with the same identity are the same thing; a folder that was
/// replaced by a copy has another one. None when the system cannot say (SEC-029).
#[cfg(unix)]
pub fn entry_identity(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(path).ok()?;
    Some(format!("unix:{}:{}", m.dev(), m.ino()))
}

#[cfg(windows)]
pub fn entry_identity(path: &Path) -> Option<String> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS};
    // backup semantics: a folder can be opened like this
    let file = fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path).ok()?;
    // SAFETY: the handle is open for the whole call, and the structure is plain data.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return None;
    }
    Some(format!("win:{:x}:{:x}:{:x}", info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow))
}

#[cfg(not(any(unix, windows)))]
pub fn entry_identity(_path: &Path) -> Option<String> {
    None
}

/// A path as people and Windows programs write it: `canonicalize` makes `\\?\C:\x` of `C:\x`, and
/// Shale never stores or shows that prefix. On other systems the path is returned as it is.
pub fn plain_path(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        if let Some(p) = without_verbatim(&path.to_string_lossy()) {
            return PathBuf::from(p);
        }
    }
    path
}

/// `C:\x` for `\\?\C:\x` and `\\server\share\x` for `\\?\UNC\server\share\x`; None for any other
/// path (also for the verbatim names of devices and volume GUIDs, which have no ordinary form).
/// Pure text, so it can be tested on every system.
pub fn without_verbatim(p: &str) -> Option<String> {
    if let Some(unc) = p.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{unc}"));
    }
    let drive = p.strip_prefix(r"\\?\")?;
    let b = drive.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| drive.to_string())
}

/// A file or folder name that works on Linux, macOS and Windows (VAULT-026): the characters that
/// Windows forbids (`< > : " / \ | ? *`) and control characters become `-`, trailing dots and
/// spaces are trimmed, a Windows device name (`CON`, `NUL`, `COM1`, …, any case, with or without
/// an extension) gets `_` added after its stem, and the name is cut at a character boundary to
/// `max_bytes` bytes (UTF-8) with its extension kept. A name with nothing left stays empty: the
/// caller chooses what to call it.
pub fn portable_name(name: &str, max_bytes: usize) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c }).collect();
    let clean = clean.trim_end_matches(['.', ' ']);
    let mut budget = max_bytes;
    loop {
        let cut = cut_keeping_extension(clean, budget);
        let fixed = avoid_device_name(&cut);
        if fixed.len() <= max_bytes || budget == 0 {
            return fixed;
        }
        budget -= 1;
    }
}

/// The longest name the user types for a note, folder or file (VAULT-027).
pub const TYPED_NAME_MAX: usize = 200;
/// The longest name Shale makes itself (imports, the media folder; VAULT-026).
pub const MADE_NAME_MAX: usize = 127;

/// What about `name` would not work on Windows or on a file system with a shorter limit, one
/// sentence each (VAULT-027, VAULT-028): `` `:` is not allowed on Windows``. Empty when
/// [`portable_name`] would leave the name as it is (the outer spaces do not count: they are always
/// trimmed).
pub fn portable_problems(name: &str, max_bytes: usize) -> Vec<String> {
    let name = name.trim();
    let mut out = Vec::new();
    let mut bad: Vec<char> = Vec::new();
    for c in name.chars().filter(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')) {
        if !bad.contains(&c) {
            bad.push(c);
        }
    }
    if !bad.is_empty() {
        let list = bad.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(" ");
        out.push(format!("{list} {} not allowed on Windows", if bad.len() == 1 { "is" } else { "are" }));
    }
    if name.chars().any(char::is_control) {
        out.push("control characters are not allowed on Windows".into());
    }
    if name.ends_with('.') {
        out.push("a name can't end in a dot on Windows".into());
    }
    let device = avoid_device_name(name);
    if device != name {
        let base = name.split('.').next().unwrap_or("").trim_end();
        out.push(format!("`{base}` is a reserved name on Windows"));
    }
    if name.len() > max_bytes {
        out.push(format!("the name is longer than {max_bytes} bytes"));
    }
    out
}

/// The toast for a name the user typed that [`portable_name`] had to change, `None` when nothing
/// had to change (VAULT-027): "Saved as `a-b.md`: `:` is not allowed on Windows". `typed` may be a
/// path (each part is looked at); `got` is the name the file really got; `verb` starts the text
/// (`Saved as`, `Renamed to`).
pub fn portable_notice(verb: &str, typed: &str, got: &str, max_bytes: usize) -> Option<String> {
    let mut problems: Vec<String> = Vec::new();
    for part in typed.split('/') {
        for p in portable_problems(part, max_bytes) {
            if !problems.contains(&p) {
                problems.push(p);
            }
        }
    }
    (!problems.is_empty()).then(|| format!("{verb} `{got}`: {}", problems.join("; ")))
}

/// `name` cut to `max` bytes at a character boundary, the extension (from the last dot) kept when
/// it is shorter than `max`.
fn cut_keeping_extension(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i < max => name.split_at(i),
        _ => (name, ""),
    };
    let mut end = max - ext.len();
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", stem[..end].trim_end_matches(['.', ' ']))
}

/// `NUL` → `NUL_`, `con.txt` → `con_.txt`: Windows treats the part before the first dot as a device.
pub(crate) fn avoid_device_name(name: &str) -> String {
    let base = name.split('.').next().unwrap_or("");
    let upper = base.trim_end().to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (upper.len() == 4 && (upper.starts_with("COM") || upper.starts_with("LPT")) && matches!(upper.as_bytes()[3], b'1'..=b'9'));
    if device {
        format!("{base}_{}", &name[base.len()..])
    } else {
        name.to_string()
    }
}

/// A Unix socket listening at `path`, however long the path is (a test helper).
///
/// A socket path has a small limit (`sun_path`: 104 bytes on macOS, 108 on Linux), and macOS's
/// temp folder (`/var/folders/xx/…/T/`) alone takes about 49 of them, so a test that binds a socket
/// deep in a temp tree panics with "path must be shorter than SUN_LEN" there (#551). The limit is on
/// the string given to `bind`, not on where the socket ends up, and the kernel resolves symbolic
/// links in the folders of that string. So the socket is bound through a short link,
/// `/tmp/shale-s<pid>-<n>`, to the folder of `path`: it is created in the real folder, under its
/// name, and the link is removed straight away (the listener does not need the name it was bound
/// by). `path`'s folder must exist; `/tmp` is tried first, then the system temp folder, when that
/// is short enough.
///
/// # Panics
/// When the folder cannot be resolved, or no short enough link can be made, or `bind` fails.
#[cfg(test)]
#[cfg(unix)]
pub(crate) fn bind_unix_socket(path: &Path) -> std::os::unix::net::UnixListener {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    const SHORT: usize = 90; // under SUN_LEN of every Unix, with room for the NUL
    let name = path.file_name().expect("a socket path has a file name");
    let folder = path.parent().expect("a socket path has a folder").canonicalize().expect("the folder of the socket exists");
    let link_name = format!("shale-s{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
    for base in [PathBuf::from("/tmp"), std::env::temp_dir()] {
        let link = base.join(&link_name);
        if link.join(name).as_os_str().len() >= SHORT || std::os::unix::fs::symlink(&folder, &link).is_err() {
            continue;
        }
        let bound = std::os::unix::net::UnixListener::bind(link.join(name));
        let _ = fs::remove_file(&link);
        return bound.unwrap_or_else(|e| panic!("cannot bind the socket {} through {}: {e}", path.display(), link.display()));
    }
    panic!("no short folder to make a link in (/tmp and {} do not work), for the socket {}", std::env::temp_dir().display(), path.display());
}

/// Test helper: run `check` until it is true, for at most two seconds (every 10 ms); the last
/// answer. For a lock that was just released (`drop`, the end of a job) and is asked for again.
///
/// A `flock` belongs to the open file description, not to the `File` value: a child process that
/// another test thread is forking at this moment holds a copy of every open descriptor until its
/// `exec` (CLOEXEC acts only there), so right after the holder dropped its `File` the lock can
/// still be held for a few milliseconds when all tests run as threads of one process (#659).
/// Use it only for "the lock is free again"; a check that a HELD lock is refused is not racy.
#[cfg(test)]
pub(crate) fn eventually(mut check: impl FnMut() -> bool) -> bool {
    (0..200).any(|_| {
        let ok = check();
        if !ok {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        ok
    })
}

#[cfg(test)]
/// A symbolic link `link` to `target`, or false when this system does not let the test make one.
pub(crate) fn try_link(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = if target.is_dir() { std::os::windows::fs::symlink_dir(target, link) } else { std::os::windows::fs::symlink_file(target, link) };
    made.is_ok()
}

#[cfg(test)]
/// A symbolic link `link` to `target`, or a failed test that says why it could not be made: on
/// Windows that needs Developer Mode or an administrator. Never a silent skip (DEV-049).
pub(crate) fn must_link(target: &Path, link: &Path) {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = if link.parent().unwrap_or(Path::new("")).join(target).is_dir() { std::os::windows::fs::symlink_dir(target, link) } else { std::os::windows::fs::symlink_file(target, link) };
    if let Err(e) = made {
        panic!("this test needs a symbolic link from {} to {}, which this system does not let it make ({e}); on Windows turn on Developer Mode or run as an administrator", link.display(), target.display());
    }
}

/// A junction `link` to the folder `target` (Windows: no privilege is needed for one), or a failed test.
#[cfg(test)]
#[cfg(windows)]
pub(crate) fn must_junction(target: &Path, link: &Path) {
    let out = crate::program::unconfined("cmd", crate::program::Why::TestOnly).arg("/C").arg("mklink").arg("/J").arg(link).arg(target).output().expect("cmd runs");
    assert!(out.status.success(), "mklink /J failed: {}", String::from_utf8_lossy(&out.stdout));
}

/// Opens a plain file for reading: a link is not followed and nothing but a file is read (a pipe would block), EXT-482.
pub fn open_plain_file(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: the link itself is opened, and it is not a file
        options.custom_flags(0x0020_0000);
    }
    let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
    let file = options.open(path).map_err(named)?;
    if !file.metadata().map_err(named)?.is_file() {
        return Err(io::Error::other(format!("{} is not a file", path.display())));
    }
    Ok(file)
}

#[cfg(test)]
mod guard_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> test_dir::TestDir {
        let d = test_dir::TestDir::new(&format!("fsutil-{tag}"));
        d
    }

    #[cfg(unix)]
    #[test]
    fn a_socket_is_bound_at_a_long_path_through_a_short_link() {
        use std::os::unix::fs::FileTypeExt;
        let dir = test_dir::TestDir::new("sock-test");
        let long = dir.join("x".repeat(120)).join("inner");
        fs::create_dir_all(&long).unwrap();
        let path = long.join("s");
        assert!(path.as_os_str().len() > 120, "longer than any socket path may be");
        assert!(std::os::unix::net::UnixListener::bind(&path).is_err(), "the plain bind refuses it");
        let listener = bind_unix_socket(&path);
        assert!(fs::symlink_metadata(&path).unwrap().file_type().is_socket(), "the socket is at the long path");
        drop(listener);
        // only the links to this test's own folder: another test thread's links are in flight at the same time
        let folder = long.canonicalize().unwrap();
        let leftovers = fs::read_dir("/tmp").unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("shale-s{}-", std::process::id())) && fs::read_link(e.path()).is_ok_and(|to| to == folder)).count();
        assert_eq!(leftovers, 0, "the link is gone");
    }

    // spec: CLI-013
    #[test]
    fn cli_013_a_shared_lock_is_shared_and_conflicts_with_an_exclusive_one_and_can_be_converted() {
        let dir = test_dir::TestDir::new("lock-shared-test");
        let path = dir.join("sub").join("vault.lock");
        let a = try_lock_file_as(&path, true).unwrap().expect("a shared lock");
        let b = try_lock_file_as(&path, true).unwrap().expect("another shared lock beside it");
        assert!(try_lock_file_as(&path, false).unwrap().is_none(), "no exclusive lock beside shared ones");
        assert!(try_lock_file(&path).unwrap().is_none(), "try_lock_file is the exclusive one");
        // a holder converts its own lock; with the other shared one in the way it cannot, and keeps what it had
        assert!(!convert_lock(&a, false).unwrap());
        drop(b);
        assert!(eventually(|| convert_lock(&a, false).unwrap()), "alone, it takes the exclusive lock");
        assert!(try_lock_file_as(&path, true).unwrap().is_none(), "exclusive: no shared lock beside it");
        assert!(convert_lock(&a, true).unwrap());
        assert!(try_lock_file_as(&path, true).unwrap().is_some(), "and shared again");
    }

    // spec: DATA-012
    #[test]
    fn a_lock_file_can_be_taken_once_and_again_after_it_is_dropped() {
        let dir = test_dir::TestDir::new("lock-test");
        let path = dir.join("sub").join("instance.lock");
        let first = try_lock_file(&path).unwrap();
        assert!(first.is_some());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(try_lock_file(&path).unwrap().is_none(), "a second lock must be refused");
        drop(first);
        assert!(try_lock_file(&path).unwrap().is_some(), "the lock is free after the first is dropped");
    }

    #[test]
    fn a_private_log_is_started_empty_or_appended_and_owner_only() {
        let d = tmp("log");
        let p = d.join("sub").join("x.log");
        #[cfg(unix)]
        {
            // #1360: a link at the log is refused and its target is left as it is
            let target = d.join("target.txt");
            fs::write(&target, "keep").unwrap();
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&target, &p).unwrap();
            assert!(open_private_log(&p, true).is_err() && open_private_log(&p, false).is_err());
            assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
            fs::remove_file(&p).unwrap();
        }
        use std::io::Write;
        open_private_log(&p, false).unwrap().write_all(b"one").unwrap();
        open_private_log(&p, true).unwrap().write_all(b"two").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "onetwo");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // an older, wider file is narrowed again
            fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
            drop(open_private_log(&p, true).unwrap());
            assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(p.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        open_private_log(&p, false).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "", "started empty");
    }

    // spec: DATA-014
    #[cfg(windows)]
    #[test]
    fn private_files_on_windows_carry_no_access_entry_for_other_users() {
        let d = tmp("acl");
        let p = d.join("sub").join("config.json");
        ensure_private_dir(p.parent().unwrap()).unwrap();
        write_atomic_private(&p, b"secret").unwrap();
        let root = private_temp_root("shale-acl-test").unwrap();
        // Shale's own folders are in the user's profile, where only the user, SYSTEM and the
        // administrators have access by default
        // (compared after canonicalize: the temp folder may be spelled with 8.3 short names)
        let real = |p: PathBuf| fs::canonicalize(&p).unwrap_or(p);
        let (home, config, data) = crate::userdirs::real_folders();
        let home = real(home);
        assert!(real(config).starts_with(&home), "the config folder is in the profile");
        assert!(real(data).starts_with(&home), "the data folder is in the profile");
        assert!(real(std::env::temp_dir()).starts_with(&home), "the temp folder is in the profile");
        for path in [&p, p.parent().unwrap(), &root] {
            let out = std::process::Command::new("icacls").arg(path).output().expect("icacls");
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            assert!(out.status.success(), "{text}");
            for other in ["Everyone", "BUILTIN\\Users", "Authenticated Users"] {
                assert!(!text.contains(other), "{} gives access to {other}:\n{text}", path.display());
            }
        }
        // and since DATA-014 the list is Shale's own: protected, the user and SYSTEM only
        for path in [&p, p.parent().unwrap(), &root] {
            winacl::assert_owner_only(path);
        }
        let _ = fs::remove_dir(&root);
    }

    // spec: DATA-014
    #[cfg(windows)]
    #[test]
    fn private_files_on_windows_have_a_protected_access_list_for_the_user_and_system_only() {
        use winacl::{assert_only_user_and_system, assert_owner_only};
        let d = tmp("acl-own");
        // an empty folder that exists has the list of its place (open to others as far as that goes): it is closed
        let old = d.join("old");
        fs::create_dir(&old).unwrap();
        ensure_private_dir(&old).unwrap();
        assert_owner_only(&old);
        // a file made by an atomic save is protected itself, and keeps the list over a second save
        let settings = old.join("settings.json");
        write_atomic_private(&settings, b"one").unwrap();
        write_atomic_private(&settings, b"two").unwrap();
        assert_owner_only(&settings);
        assert_eq!(fs::read(&settings).unwrap(), b"two");
        // a folder made in one go; what is made in it has the same two entries, inherited
        let made = d.join("made");
        create_private_dir_new(&made).unwrap();
        assert_owner_only(&made);
        fs::write(made.join("in.txt"), b"x").unwrap();
        assert_only_user_and_system(&made.join("in.txt"), false);
        assert!(create_private_dir_new(&made).is_err(), "one that is there is never adopted");
        // the lock file with its folder, and a log, also one that existed with the list of its place
        let lock = d.join("data").join("instance.lock");
        let held = try_lock_file(&lock).unwrap().expect("the lock is free");
        assert_owner_only(&lock);
        assert_owner_only(lock.parent().unwrap());
        drop(held);
        let log = d.join("logs").join("a.log");
        drop(open_private_log(&log, false).unwrap());
        assert_owner_only(&log);
        let old_log = d.join("old.log");
        fs::write(&old_log, "old").unwrap();
        drop(open_private_log(&old_log, true).unwrap());
        assert_owner_only(&old_log);
        // the private temp root
        let root = private_temp_root("shale-acl-own-test").unwrap();
        assert_owner_only(&root);
        let _ = fs::remove_dir(&root);
        // a folder that has files keeps its list (setting one would walk over everything in it)
        let full = d.join("full");
        fs::create_dir(&full).unwrap();
        fs::write(full.join("a.md"), b"x").unwrap();
        ensure_private_dir(&full).unwrap();
        assert!(!winacl::entries(&full).0, "a folder with files keeps the list of its place");
        // an ordinary save does not change the list of its place
        let plain = d.join("plain.md");
        write_atomic(&plain, b"note").unwrap();
        assert!(!winacl::entries(&plain).0, "an ordinary file keeps the list of its place");
    }

    // spec: DATA-014
    #[cfg(unix)]
    #[test]
    fn a_private_folder_is_owner_only_and_an_older_wider_one_is_tightened() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("private-dir");
        let p = d.join("sub").join("private");
        ensure_private_dir(&p).unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o700);
        let wide = d.join("wide");
        fs::create_dir(&wide).unwrap();
        fs::set_permissions(&wide, fs::Permissions::from_mode(0o755)).unwrap();
        ensure_private_dir(&wide).unwrap();
        assert_eq!(fs::metadata(&wide).unwrap().permissions().mode() & 0o777, 0o700);
        let one = d.join("one");
        create_private_dir_new(&one).unwrap();
        assert_eq!(fs::metadata(&one).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(create_private_dir_new(&one).is_err(), "one that is there is never adopted");
    }

    // spec: MEDIA-020
    #[test]
    fn the_verbatim_prefix_of_a_canonical_windows_path_is_removed_where_the_rest_is_an_ordinary_path() {
        assert_eq!(without_verbatim(r"\\?\C:\Users\a.mp4").as_deref(), Some(r"C:\Users\a.mp4"));
        assert_eq!(without_verbatim(r"\\?\d:\").as_deref(), Some(r"d:\"));
        assert_eq!(without_verbatim(r"\\?\UNC\nas\share\a.mp4").as_deref(), Some(r"\\nas\share\a.mp4"));
        for same in [r"C:\Users\a.mp4", r"\\nas\share\a.mp4", r"\\?\Volume{0f1e}\a", r"\\?\pipe\x", r"\\.\C:\x", r"\\?\C", "/home/ada/a.mp4", ""] {
            assert_eq!(without_verbatim(same), None, "{same}");
        }
        // plain_path acts on Windows only: a Unix name may well start with a backslash
        let odd = PathBuf::from(r"\\?\C:\x");
        assert_eq!(plain_path(odd.clone()), if cfg!(windows) { PathBuf::from(r"C:\x") } else { odd });
    }

    // spec: DATA-010, EXT-288
    #[test]
    fn data_010_a_damaged_file_is_kept_whole_beside_itself_and_a_line_is_added_at_the_end_of_what_is_there() {
        use std::io::Write;
        let d = test_dir::TestDir::new("fsutil-aside");
        let file = d.join("a.jsonl");
        std::fs::write(&file, "one").unwrap();
        let first = set_aside(&file).unwrap();
        assert!(!file.exists() && first.file_name().unwrap().to_string_lossy().starts_with("a.jsonl.broken-"));
        std::fs::write(&file, "two").unwrap();
        let second = set_aside(&file).unwrap();
        assert_ne!(first, second, "an earlier one is never replaced");
        assert_eq!((std::fs::read(&first).unwrap(), std::fs::read(&second).unwrap()), (b"one".to_vec(), b"two".to_vec()));
        assert_eq!(set_aside(&file).unwrap_err().kind(), io::ErrorKind::NotFound);
        for line in ["x\n", "y\n"] {
            open_append(&file).unwrap().write_all(line.as_bytes()).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "x\ny\n");
    }

    // spec: VAULT-026
    #[test]
    fn portable_names_have_no_forbidden_or_control_characters() {
        assert_eq!(portable_name("a<b>c:d\"e/f\\g|h?i*j", 127), "a-b-c-d-e-f-g-h-i-j");
        assert_eq!(portable_name("tab\there\nnew\u{7f}del\u{85}x", 127), "tab-here-new-del-x");
        assert_eq!(portable_name("Bericht 2026 – Übersicht.docx", 127), "Bericht 2026 – Übersicht.docx", "everything else stays");
    }

    // spec: VAULT-026
    #[test]
    fn portable_names_lose_trailing_dots_and_spaces() {
        assert_eq!(portable_name("name. . ", 127), "name");
        assert_eq!(portable_name("a.txt.", 127), "a.txt");
        assert_eq!(portable_name(".hidden", 127), ".hidden", "a leading dot stays");
        assert_eq!(portable_name("...", 127), "");
        assert_eq!(portable_name("  ", 127), "");
    }

    // spec: VAULT-026
    #[test]
    fn portable_names_avoid_windows_device_names_in_any_case_with_or_without_an_extension() {
        for d in ["CON", "PRN", "AUX", "NUL", "COM1", "COM9", "LPT1", "LPT9", "con", "Nul", "cOm5", "lpt3"] {
            assert_eq!(portable_name(d, 127), format!("{d}_"), "{d}");
            assert_eq!(portable_name(&format!("{d}.txt"), 127), format!("{d}_.txt"), "{d}.txt");
        }
        assert_eq!(portable_name("aux.tar.gz", 127), "aux_.tar.gz", "the part before the first dot decides");
        for ok in ["COM0", "COM10", "COMX", "CONSOLE", "LPT", "console.txt", "xcon", "a.con"] {
            assert_eq!(portable_name(ok, 127), ok, "{ok} is no device name");
        }
    }

    // spec: VAULT-026
    #[test]
    fn portable_names_are_cut_at_a_character_boundary_and_keep_their_extension() {
        let long = "a".repeat(300);
        assert_eq!(portable_name(&long, 127).len(), 127);
        let with_ext = format!("{long}.docx");
        let cut = portable_name(&with_ext, 127);
        assert_eq!(cut.len(), 127);
        assert!(cut.ends_with(".docx") && cut.starts_with("aaa"), "{cut}");
        // two-byte letters: never cut in the middle of one
        let umlauts = "ä".repeat(100);
        let cut = portable_name(&format!("{umlauts}.md"), 127);
        assert_eq!(cut, format!("{}.md", "ä".repeat(62)), "62 letters = 124 bytes + 3");
        assert!(cut.len() <= 127);
        let cut = portable_name(&"€".repeat(100), 10);
        assert_eq!(cut, "€€€", "three bytes each");
        // the stem does not end in a dot or space after the cut
        assert_eq!(portable_name("ab c.txt", 6), "ab.txt", "'ab ' loses its space before the extension");
        // an extension as long as the limit is not kept
        assert_eq!(portable_name("a.0123456789", 5), "a.012");
        // a name that is short enough is not touched
        assert_eq!(portable_name("short.md", 127), "short.md");
    }

    // spec: VAULT-026
    #[test]
    fn a_cut_that_makes_a_device_name_or_the_added_underscore_still_fits() {
        assert_eq!(portable_name("CONSOLE.txt", 7), "CO.txt", "cut to CON.txt, then CON_.txt is one byte over: cut again");
        assert_eq!(portable_name("CONSOLE", 3), "CO");
        assert!(portable_name("NULL.txt", 7).len() <= 7);
        assert_eq!(portable_name("x", 0), "");
        assert_eq!(portable_name("", 127), "");
    }

    // spec: VAULT-027
    #[test]
    fn portable_problems_name_each_reason_and_nothing_for_a_good_name() {
        assert!(portable_problems("Plan 2026 – Übersicht.md", TYPED_NAME_MAX).is_empty());
        assert!(portable_problems("  padded  ", TYPED_NAME_MAX).is_empty(), "outer spaces are trimmed, not a problem");
        assert_eq!(portable_problems("a:b", TYPED_NAME_MAX), vec!["`:` is not allowed on Windows"]);
        assert_eq!(portable_problems("a:b?c:d", TYPED_NAME_MAX), vec!["`:` `?` are not allowed on Windows"]);
        assert_eq!(portable_problems("tab\there", TYPED_NAME_MAX), vec!["control characters are not allowed on Windows"]);
        assert_eq!(portable_problems("end.", TYPED_NAME_MAX), vec!["a name can't end in a dot on Windows"]);
        assert_eq!(portable_problems("con.txt", TYPED_NAME_MAX), vec!["`con` is a reserved name on Windows"]);
        assert_eq!(portable_problems(&"x".repeat(201), TYPED_NAME_MAX), vec!["the name is longer than 200 bytes"]);
        assert!(portable_problems(&"x".repeat(200), TYPED_NAME_MAX).is_empty());
        assert_eq!(portable_problems(&"ü".repeat(101), TYPED_NAME_MAX).len(), 1, "bytes, not characters");
    }

    // spec: VAULT-027
    #[test]
    fn the_notice_says_what_a_typed_name_became_and_is_silent_when_nothing_changed() {
        assert_eq!(portable_notice("Saved as", "a:b", "a-b.md", TYPED_NAME_MAX).as_deref(), Some("Saved as `a-b.md`: `:` is not allowed on Windows"));
        assert_eq!(portable_notice("Renamed to", "Plan", "Plan.md", TYPED_NAME_MAX), None);
        // a path: every part is looked at, a reason is told once
        assert_eq!(portable_notice("Saved as", "x:y/z:w/CON", "CON_.md", TYPED_NAME_MAX).as_deref(), Some("Saved as `CON_.md`: `:` is not allowed on Windows; `CON` is a reserved name on Windows"));
        assert_eq!(portable_notice("Saved as", &"n".repeat(300), "n.md", TYPED_NAME_MAX).as_deref(), Some("Saved as `n.md`: the name is longer than 200 bytes"));
    }
}
