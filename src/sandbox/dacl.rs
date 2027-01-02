//! The entries of the container in the access lists of files and folders on Windows (SEC-108): an entry is added to a list, and taken off it, **exactly**, so that
//! after a run the list is what it was, byte for byte. Every other entry stays as it is and where it is, and nothing is worked out anew.
//!
//! Each file is changed through one open handle, which follows no link. A folder that passes its entry on (`tree`) gets it first, then what is in it, each on its own;
//! it is taken off in the same order, and what cannot be changed does not keep the rest from being done.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_HANDLE_EOF, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::{
    AclSizeInformation, GetAce, GetAclInformation, GetKernelObjectSecurity, GetSecurityDescriptorControl, GetSecurityDescriptorDacl, InitializeSecurityDescriptor, SetKernelObjectSecurity, SetSecurityDescriptorControl,
    SetSecurityDescriptorDacl, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, INHERITED_ACE, OBJECT_INHERIT_ACE, PSECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR, SE_DACL_AUTO_INHERITED,
    SE_DACL_AUTO_INHERIT_REQ, SE_DACL_PROTECTED,
};
use windows_sys::Win32::Storage::FileSystem::{
    FindClose, FindFirstFileNameW, FindNextFileNameW, GetFileInformationByHandle, GetFinalPathNameByHandleW, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, READ_CONTROL, VOLUME_NAME_NONE, WRITE_DAC,
};

/// The type of an entry that allows (`ACCESS_ALLOWED_ACE_TYPE`).
const ALLOW: u8 = 0;
/// The types of the entries that deny (plain, for an object, with a condition, both).
const DENY: [u8; 4] = [1, 6, 10, 12];
const INHERITED: u8 = INHERITED_ACE as u8;
/// Passed on to the files and the folders in a folder.
const PASSED_ON: u8 = (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8;
/// The first bytes of a list: revision, size and count.
const LIST_HEAD: usize = 8;
/// `SECURITY_DESCRIPTOR_REVISION`.
const REVISION: u32 = 1;

/// One entry of a list as its bytes: type, flags, size, the rights and, for an entry that allows, the SID.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry(Vec<u8>);

impl Entry {
    fn allow(sid: &[u8], rights: u32, flags: u8) -> Entry {
        let size = (LIST_HEAD + sid.len()) as u16;
        Entry([&[ALLOW, flags][..], &size.to_le_bytes(), &rights.to_le_bytes(), sid].concat())
    }

    fn inherited(&self) -> bool {
        self.0[1] & INHERITED != 0
    }

    fn denies(&self) -> bool {
        DENY.contains(&self.0[0])
    }

    /// Whether this is an entry that allows something to `sid`.
    fn is_of(&self, sid: &[u8]) -> bool {
        self.0[0] == ALLOW && self.0.get(LIST_HEAD..) == Some(sid)
    }

    fn rights(&self) -> u32 {
        self.0.get(4..8).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// Put `new` into `list`, unless it is there: the entries made for the file itself stand before the inherited ones, and those that deny before those that allow.
fn insert(list: &mut Vec<Entry>, new: Entry) -> bool {
    if list.contains(&new) {
        return false;
    }
    let at = list.iter().position(|e| e.inherited() >= new.inherited() && !(e.inherited() == new.inherited() && e.denies())).unwrap_or(list.len());
    list.insert(at, new);
    true
}

/// The access list of one open file or folder.
struct List {
    file: File,
    /// `None`: it has no list, so everyone may do everything
    entries: Option<Vec<Entry>>,
    revision: u8,
    /// whether it takes entries from its folder, and whether they were passed on by the system
    control: u16,
}

impl List {
    /// Open `path` itself, not what a link there leads to, and read its list.
    fn open(path: &Path) -> io::Result<List> {
        use std::os::windows::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new().access_mode(READ_CONTROL | WRITE_DAC).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
        let mut need = 0;
        // SAFETY: a live handle; no buffer is given, so only the length is written
        unsafe { GetKernelObjectSecurity(file.as_raw_handle(), DACL_SECURITY_INFORMATION, std::ptr::null_mut(), 0, &mut need) };
        if need == 0 {
            return Err(io::Error::last_os_error());
        }
        // (aligned for the structures in it)
        let mut buffer = vec![0u64; (need as usize).div_ceil(8)];
        let descriptor: PSECURITY_DESCRIPTOR = buffer.as_mut_ptr().cast();
        let (mut control, mut revision) = (0, 0);
        let (mut present, mut defaulted) = (0, 0);
        let mut acl: *mut ACL = std::ptr::null_mut();
        // SAFETY: a live handle and a buffer of at least `need` bytes; the outputs are live locals
        let read = unsafe {
            GetKernelObjectSecurity(file.as_raw_handle(), DACL_SECURITY_INFORMATION, descriptor, need, &mut need) != 0
                && GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) != 0
                && GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted) != 0
        };
        if !read {
            return Err(io::Error::last_os_error());
        }
        let (mut entries, mut list_revision) = (None, 0);
        if present != 0 && !acl.is_null() {
            // SAFETY: `acl` points to a list in `buffer`, which is alive
            list_revision = unsafe { (*acl).AclRevision };
            // SAFETY: as above
            entries = Some(unsafe { entries_of(acl) }?);
        }
        Ok(List { file, entries, revision: list_revision, control })
    }

    /// Write the entries back as they are, with the list's own mark of whether it takes entries from its folder.
    fn write(&self) -> io::Result<()> {
        let Some(entries) = &self.entries else { return Ok(()) };
        let size = LIST_HEAD + entries.iter().map(|e| e.0.len()).sum::<usize>();
        let (Ok(size_field), Ok(count)) = (u16::try_from(size), u16::try_from(entries.len())) else { return Err(io::Error::other("the access list is full")) };
        let head = [&[self.revision, 0][..], &size_field.to_le_bytes(), &count.to_le_bytes(), &[0, 0]].concat();
        let bytes: Vec<u8> = head.into_iter().chain(entries.iter().flat_map(|e| e.0.iter().copied())).collect();
        // (aligned for the structure)
        let acl: Vec<u32> = bytes.chunks(4).map(|c| u32::from_ne_bytes(std::array::from_fn(|i| c.get(i).copied().unwrap_or(0)))).collect();
        let mut bits = self.control & (SE_DACL_PROTECTED | SE_DACL_AUTO_INHERITED);
        if bits & SE_DACL_AUTO_INHERITED != 0 {
            // (the system keeps the mark only when it is asked to)
            bits |= SE_DACL_AUTO_INHERIT_REQ;
        }
        // SAFETY: a plain structure for which all zeros is a valid value
        let mut descriptor: SECURITY_DESCRIPTOR = unsafe { std::mem::zeroed() };
        let sd: PSECURITY_DESCRIPTOR = std::ptr::from_mut(&mut descriptor).cast::<c_void>();
        // SAFETY: `sd` is a live structure, `acl` a whole list that outlives the calls, and the handle is open with the right to change the list
        let done = unsafe {
            InitializeSecurityDescriptor(sd, REVISION) != 0
                && SetSecurityDescriptorDacl(sd, 1, acl.as_ptr().cast::<ACL>(), 0) != 0
                && SetSecurityDescriptorControl(sd, SE_DACL_PROTECTED | SE_DACL_AUTO_INHERITED | SE_DACL_AUTO_INHERIT_REQ, bits) != 0
                && SetKernelObjectSecurity(self.file.as_raw_handle(), DACL_SECURITY_INFORMATION, sd) != 0
        };
        if done {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn add(&mut self, new: Entry) -> io::Result<()> {
        if self.entries.as_mut().is_some_and(|l| insert(l, new)) {
            self.write()?;
        }
        Ok(())
    }

    /// Take off the entries of `sid` that are inherited, or those that are not; every other one stays.
    fn remove(&mut self, sid: &[u8], inherited: bool) -> io::Result<()> {
        let Some(entries) = &mut self.entries else { return Ok(()) };
        let before = entries.len();
        entries.retain(|e| !(e.is_of(sid) && e.inherited() == inherited));
        if entries.len() == before {
            return Ok(());
        }
        self.write()
    }

    /// Whether an entry of `sid` made for the folder itself is passed on to what is in it.
    fn passes_on(&self, sid: &[u8]) -> bool {
        self.entries.iter().flatten().any(|e| e.is_of(sid) && !e.inherited() && e.0[1] & PASSED_ON == PASSED_ON)
    }
}

/// The entries of `acl`.
///
/// # Safety
/// `acl` points to a valid list, which lives as long as the call.
unsafe fn entries_of(acl: *const ACL) -> io::Result<Vec<Entry>> {
    let mut size = ACL_SIZE_INFORMATION { AceCount: 0, AclBytesInUse: 0, AclBytesFree: 0 };
    // SAFETY: a valid list (the caller), and a live structure of the length given
    if unsafe { GetAclInformation(acl, std::ptr::from_mut(&mut size).cast::<c_void>(), std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32, AclSizeInformation) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let entry = |index| {
        let mut ace: *mut c_void = std::ptr::null_mut();
        // SAFETY: `index` is below the count of the list; `ace` is a live local
        if unsafe { GetAce(acl, index, &mut ace) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: every entry begins with its header, which says how many bytes it has, all of them inside the list
        let bytes = unsafe { std::slice::from_raw_parts(ace.cast::<u8>(), usize::from((*ace.cast::<ACE_HEADER>()).AceSize)) };
        Ok(Entry(bytes.to_vec()))
    };
    (0..size.AceCount).map(entry).collect()
}

/// The most characters of a path (`\\?\` form).
const LONGEST: usize = 32_768;

/// The path of the open `file` on its volume, without the drive: the form [`names`] gives.
fn on_volume(file: &File) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; LONGEST];
    // SAFETY: a live handle and a buffer of the length given
    let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), LONGEST as u32, VOLUME_NAME_NONE) } as usize;
    if len == 0 || len >= LONGEST {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])))
}

/// Every name of the file `path` (its hard links), each as its path on the volume.
fn names(path: &Path) -> io::Result<Vec<PathBuf>> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut buffer = vec![0u16; LONGEST];
    let mut len = LONGEST as u32;
    let mut all = vec![];
    // SAFETY: `path` is NUL-terminated; the buffer has the length given
    let search = unsafe { FindFirstFileNameW(path.as_ptr(), 0, &mut len, buffer.as_mut_ptr()) };
    if search == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let end = loop {
        all.push(PathBuf::from(std::ffi::OsString::from_wide(buffer.split(|c| *c == 0).next().unwrap_or_default())));
        len = LONGEST as u32;
        // SAFETY: the search is open; the buffer has the length given
        if unsafe { FindNextFileNameW(search, &mut len, buffer.as_mut_ptr()) } == 0 {
            // SAFETY: reads the thread's last error
            break unsafe { GetLastError() };
        }
    };
    // SAFETY: opened above, closed once
    unsafe { FindClose(search) };
    if end == ERROR_HANDLE_EOF {
        Ok(all)
    } else {
        Err(io::Error::from_raw_os_error(end as i32))
    }
}

/// Whether the open `file` at `path` also has a name outside the folder `root` (a path on the volume).
fn also_outside(file: &File, path: &Path, root: &Path) -> io::Result<bool> {
    // SAFETY: a plain structure for which all zeros is a valid value
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a live handle and a live structure
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.nNumberOfLinks > 1 && names(path)?.iter().any(|n| !super::appcontainer::under(n, root)))
}

/// The files below the folder `dir` that [`give`] leaves out, because they have a name outside it too (a local clone shares its object files with the repository it
/// was made from). Nothing is changed. A link is not followed.
pub fn shared_outside(dir: &Path) -> io::Result<Vec<PathBuf>> {
    use std::os::windows::fs::OpenOptionsExt;
    let top = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir)?;
    let root = on_volume(&top)?;
    let (mut open, mut shared) = (vec![dir.to_path_buf()], vec![]);
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                open.push(entry.path());
            } else if kind.is_file() {
                match File::open(entry.path()).and_then(|file| also_outside(&file, &entry.path(), &root)) {
                    Ok(true) => shared.push(entry.path()),
                    Ok(false) => {}
                    // git took it away meanwhile
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(named(&entry.path(), &e)),
                }
            }
        }
    }
    Ok(shared)
}

/// Call `each` for everything below the folder `dir`, with its path and whether it is a folder; `each` says whether to go on into it. A link is neither changed nor
/// followed, and what is gone by the time it is its turn needs nothing. An error ends it with `stop`; without, everything else is done first, and the first error is given.
fn below(dir: &Path, stop: bool, each: &mut dyn FnMut(&mut List, &Path, bool) -> io::Result<bool>) -> io::Result<()> {
    let mut open = vec![dir.to_path_buf()];
    let mut first = None;
    let mut done = |r: io::Result<bool>, path: &Path| match r {
        Ok(on) => Ok(on),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) if stop => Err(named(path, &e)),
        Err(e) => {
            first.get_or_insert(named(path, &e));
            Ok(false)
        }
    };
    while let Some(folder) = open.pop() {
        let items = match std::fs::read_dir(&folder) {
            Ok(items) => items,
            Err(e) => {
                done(Err(e), &folder)?;
                continue;
            }
        };
        for item in items {
            let path = match item {
                Ok(item) => item.path(),
                Err(e) => {
                    done(Err(e), &folder)?;
                    // (asked again, a folder that cannot be listed could give the same error for ever)
                    break;
                }
            };
            let kind = match std::fs::symlink_metadata(&path) {
                Ok(m) => m.file_type(),
                Err(e) => {
                    done(Err(e), &path)?;
                    continue;
                }
            };
            if kind.is_symlink() {
                continue;
            }
            let on = List::open(&path).and_then(|mut list| each(&mut list, &path, kind.is_dir()));
            if done(on, &path)? && kind.is_dir() {
                open.push(path);
            }
        }
    }
    first.map_or(Ok(()), Err)
}

fn named(path: &Path, e: &io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("the access list of {}: {e}", path.display()))
}

/// Give `sid` the `rights` on `path`, with `tree` also on everything in the folder and what is made in it later. A file in the folder that has a name outside it too
/// (a hard link) is not given: the permission is for the folder, and that file is somebody else's as well. Gives how many
/// files were left out for that.
pub fn give(path: &Path, sid: &[u8], rights: u32, tree: bool) -> Result<usize, String> {
    let own = Entry::allow(sid, rights, if tree { PASSED_ON } else { 0 });
    let mut top = List::open(path).map_err(|e| named(path, &e).to_string())?;
    top.add(own).map_err(|e| named(path, &e).to_string())?;
    if !tree {
        return Ok(0);
    }
    let root = on_volume(&top.file).map_err(|e| named(path, &e).to_string())?;
    let mut left_out = 0;
    let mut each = |list: &mut List, path: &Path, folder: bool| {
        // (a list that takes nothing from its folder gets nothing)
        if list.control & SE_DACL_PROTECTED != 0 {
            return Ok(false);
        }
        if folder || !also_outside(&list.file, path, &root)? {
            list.add(Entry::allow(sid, rights, INHERITED | if folder { PASSED_ON } else { 0 }))?;
        } else {
            left_out += 1;
        }
        Ok(true)
    };
    below(path, true, &mut each).map_err(|e| e.to_string())?;
    Ok(left_out)
}

/// Take what [`give`] gave `sid` on `path` off again; a path that is gone has nothing. A folder in it that `sid` was given on its own keeps that, and what is in it too. The program may have
/// made a file whose list nobody can change: everything else is done all the same, and the error says that something is left.
pub fn take(path: &Path, sid: &[u8]) -> Result<(), String> {
    let mut list = match List::open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        r => r.map_err(|e| named(path, &e).to_string())?,
    };
    // (the folder first: what is made in it from here on has nothing)
    let own = list.remove(sid, false).map_err(|e| named(path, &e).to_string());
    let mut each = |list: &mut List, _: &Path, _: bool| {
        list.remove(sid, true)?;
        Ok(!list.passes_on(sid))
    };
    let rest = match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => below(path, false, &mut each).map_err(|e| e.to_string()),
        _ => Ok(()),
    };
    own.and(rest)
}

/// Whether the list of the folder `path` has an entry that gives `sid` the rights `need` and passes them on ([`super::appcontainer::entry_covers`]).
pub fn covers(path: &Path, sid: &[u8], need: u32) -> Result<bool, String> {
    let list = List::open(path).map_err(|e| named(path, &e).to_string())?;
    Ok(list.entries.iter().flatten().any(|e| e.is_of(sid) && super::appcontainer::entry_covers(e.rights(), u32::from(e.0[1]), need)))
}

#[cfg(test)]
#[path = "dacl_tests.rs"]
mod tests;
