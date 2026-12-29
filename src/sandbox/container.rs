//! The AppContainer of the Windows sandbox (SEC-060, SEC-061, ADR-0055 "AppContainer (SEC-B14)"): the Win32 calls that
//! carry out what `sandbox/appcontainer.rs` decided. Shale started again as `shale --confine-exec --appcontainer …`
//! (the trampoline) does, in this order:
//!
//! 1. takes the **ledger lock** (a named mutex), takes off the permissions that runs which died left behind, writes
//!    its own **lease** (the paths it is about to give permissions on) and adds the **permissions** of the policy for
//!    the SID of Shale's AppContainer profile (`GRANT_ACCESS`, inherited for a folder), then lets the lock go;
//! 2. makes a **job object** (kill on close, the budget's limits) and starts the program with
//!    `CreateProcessW` and `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` (the profile's SID, Shale.Confined or an extension's own Shale.Addon.<id> (EXT-078), and, for a policy with the
//!    network, the `internetClient` capability, or `privateNetworkClientServer` for a server of the local network), suspended, puts the process in the job, and resumes it. The
//!    trampoline itself stays outside the job and the container: it is Shale's own code at the person's rights, and
//!    it is the process whose death closes the job and so kills the program's processes;
//! 3. waits for the program, ends the job (every process the program left behind), and takes its permissions off
//!    again, but only the ones no other live run holds (the leases), with the lock held; ends with the program's exit code.
//!
//! The container keeps what the policy does not name out of the program's reach: a file only a permission of its SID
//! (or `ALL APPLICATION PACKAGES`, which the Windows and Program Files folders have) opens, and a connection needs the
//! capability. Any step that fails stops the run with [`FAILED`]: the program never starts less confined than the policy says.

use super::appcontainer::{self, Capability, Grant, Lease};
use super::trampoline::Invocation;
use super::windows::{last, wide, Job, FAILED};
use std::ffi::{c_void, OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_SUCCESS, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetNamedSecurityInfoW, SetEntriesInAclW, SetNamedSecurityInfoW, EXPLICIT_ACCESS_W, GRANT_ACCESS, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SE_FILE_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
use windows_sys::Win32::Security::{
    AclSizeInformation, EqualSid, FreeSid, GetAce, GetAclInformation, GetLengthSid, GetSecurityDescriptorControl, ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, DACL_SECURITY_INFORMATION, NO_INHERITANCE,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_CAPABILITIES, SE_DACL_PROTECTED, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT, UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_DELETE_CHILD, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, TerminateJobObject};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, InitializeProcThreadAttributeList, OpenProcess, ReleaseMutex, ResumeThread, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, EXTENDED_STARTUPINFO_PRESENT, INFINITE, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

/// `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`: the profile is there already.
const PROFILE_EXISTS: i32 = 0x8007_00B7_u32 as i32;
/// `SE_GROUP_ENABLED`: the attribute of a capability SID that is switched on.
const SE_GROUP_ENABLED: u32 = 4;
/// `STILL_ACTIVE`: the exit code of a process that has not ended.
const STILL_ACTIVE: u32 = 259;
/// How long a run waits for the ledger lock (a holder keeps it for the time of a few permission changes), in milliseconds.
const LOCK_WAIT_MS: u32 = 30_000;
/// The name of the lock: one per session of the person (a second session's runs may meet; their leases still protect each other's permissions).
const LOCK_NAME: &str = "Local\\ShaleConfineLedger";
/// The name of the lock held while a profile is made ([`profile_sid`]).
const PROFILE_LOCK_NAME: &str = "Local\\ShaleConfineProfile";
/// What a read permission gives: read, list and run.
const READ: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
/// What a write permission gives: read, run, make, change and delete files and folders; not the right to change the permissions themselves.
const MODIFY: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE | FILE_GENERIC_WRITE | DELETE | FILE_DELETE_CHILD;

// ---------------------------------------------------------------- SIDs and the profile

/// A SID that lives in a `Vec` of its own (aligned for the 4-byte fields of the structure).
pub struct OwnedSid(Vec<u32>);

impl OwnedSid {
    fn copy_of(sid: PSID) -> OwnedSid {
        // SAFETY: `sid` is a valid SID (the caller got it from the system); it is copied byte for byte into a buffer of its length
        unsafe {
            let len = GetLengthSid(sid) as usize;
            let mut buffer = vec![0u32; len.div_ceil(4)];
            std::ptr::copy_nonoverlapping(sid.cast::<u8>(), buffer.as_mut_ptr().cast::<u8>(), len);
            OwnedSid(buffer)
        }
    }

    fn psid(&self) -> PSID {
        self.0.as_ptr().cast_mut().cast::<c_void>()
    }

    fn of_text(text: &str) -> Result<OwnedSid, String> {
        let wide_text = wide(OsStr::new(text))?;
        let mut sid: PSID = std::ptr::null_mut();
        // SAFETY: `wide_text` is NUL-terminated; the SID the call allocates is copied and freed with `LocalFree`
        if unsafe { ConvertStringSidToSidW(wide_text.as_ptr(), &mut sid) } == 0 {
            return Err(last("ConvertStringSidToSid"));
        }
        let owned = OwnedSid::copy_of(sid);
        // SAFETY: allocated by the conversion with `LocalAlloc`
        unsafe { LocalFree(sid) };
        Ok(owned)
    }
}

/// The SID of the AppContainer profile `profile` (it is a function of the name alone, so it is the same whether or not the
/// profile exists yet, and a lease that records the name records the SID). Does not make the profile.
pub fn derived_sid(profile: &str) -> Result<OwnedSid, String> {
    let name = wide(OsStr::new(profile))?;
    let mut sid: PSID = std::ptr::null_mut();
    // SAFETY: `name` is NUL-terminated; the SID returned is copied and freed with `FreeSid`
    let hr = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) };
    if hr < 0 {
        return Err(format!("DeriveAppContainerSidFromAppContainerName: HRESULT {:#010x}", hr as u32));
    }
    let owned = OwnedSid::copy_of(sid);
    // SAFETY: allocated by the call above, to be freed with `FreeSid`
    unsafe { FreeSid(sid) };
    Ok(owned)
}

/// Make the AppContainer profile `profile` when it is not there yet (per person, kept: it holds no data) and return its SID.
/// `Shale.Confined` is the profile of every confined program but an extension helper; an extension helper has one of its own
/// (`Shale.Addon.<id>`, EXT-078), so the entry on its data folder is for its SID alone.
pub fn profile_sid(profile: &str) -> Result<OwnedSid, String> {
    let name = wide(OsStr::new(profile))?;
    let display = wide(OsStr::new(if profile == appcontainer::PROFILE { "Shale" } else { "Shale add-on" }))?;
    let description = wide(OsStr::new("Programs that Shale runs on files and addresses of other people"))?;
    let mut sid: PSID = std::ptr::null_mut();
    // one process at a time: two that make the same profile at the same moment get `E_UNEXPECTED`, or a profile whose folder is not
    // there yet, in which no program starts (the first use on a computer, when several downloads start together)
    let _lock = Lock::take_named(PROFILE_LOCK_NAME, "the AppContainer profile is being made by another run")?;
    // SAFETY: the strings are NUL-terminated; no capabilities (the profile has none of its own, each run names its capabilities); the SID returned is copied and freed with `FreeSid`
    let hr = unsafe { CreateAppContainerProfile(name.as_ptr(), display.as_ptr(), description.as_ptr(), std::ptr::null(), 0, &mut sid) };
    if hr >= 0 {
        let owned = OwnedSid::copy_of(sid);
        // SAFETY: allocated by the call above
        unsafe { FreeSid(sid) };
        return Ok(owned);
    }
    if hr == PROFILE_EXISTS {
        return derived_sid(profile);
    }
    Err(format!("CreateAppContainerProfile: HRESULT {:#010x}", hr as u32))
}

/// Whether the AppContainer can be used on this computer: tried once per run of Shale (SEC-061).
pub fn profile_status() -> Result<(), String> {
    static STATUS: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    STATUS.get_or_init(|| profile_sid(appcontainer::PROFILE).map(|_| ())).clone()
}

// ---------------------------------------------------------------- permissions

/// Add (`GRANT_ACCESS`) or take off (`REVOKE_ACCESS`: every permission of the SID that the folder itself holds) a
/// permission of `sid` on `path`. The protection of the folder's list of permissions (blocking what a parent would
/// pass on) is kept as it is (said to the system explicitly), and the change goes on to what is inherited below. What the
/// system rewrites on the way is the spelling of the entries: ones that the parent passes on too come back marked as
/// inherited, which changes no right.
fn modify_dacl(path: &Path, sid: &OwnedSid, mode: i32, access: u32, inherit: u32) -> Result<(), String> {
    let name = wide(path.as_os_str())?;
    let mut old: *mut ACL = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `name` is NUL-terminated; the outputs are live locals; the descriptor is freed with `LocalFree` below
    let code = unsafe { GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), &mut old, std::ptr::null_mut(), &mut descriptor) };
    if code != ERROR_SUCCESS {
        return Err(format!("GetNamedSecurityInfo {}: {}", path.display(), std::io::Error::from_raw_os_error(code as i32)));
    }
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: access,
        grfAccessMode: mode,
        grfInheritance: inherit,
        Trustee: TRUSTEE_W { pMultipleTrustee: std::ptr::null_mut(), MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE, TrusteeForm: TRUSTEE_IS_SID, TrusteeType: TRUSTEE_IS_UNKNOWN, ptstrName: sid.psid().cast() },
    };
    let mut new: *mut ACL = std::ptr::null_mut();
    // SAFETY: one live entry whose trustee is the SID (kept alive by `sid`); `old` points into `descriptor`, alive until the `LocalFree` below
    let code = unsafe { SetEntriesInAclW(1, &entry, old, &mut new) };
    let result = if code != ERROR_SUCCESS {
        Err(format!("SetEntriesInAcl {}: {}", path.display(), std::io::Error::from_raw_os_error(code as i32)))
    } else {
        // `SetNamedSecurityInfo` with neither flag leaves the protection to its own reading of the list; saying it makes
        // sure a folder that blocks what its parent passes on (protected) is not given the parent's entries, and one that
        // takes them keeps taking them
        let mut control = 0u16;
        let mut revision = 0u32;
        // SAFETY: `descriptor` is the valid descriptor read above; the outputs are live locals
        if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
            // the protection is not known: the list is not written, so that it cannot be changed by a guess
            return finish(new, descriptor, Err(last("GetSecurityDescriptorControl")));
        }
        let protection = if control & SE_DACL_PROTECTED != 0 { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
        // SAFETY: `name` is NUL-terminated; `new` is the list made above, alive until the `LocalFree` below
        let code = unsafe { SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | protection, std::ptr::null_mut(), std::ptr::null_mut(), new, std::ptr::null()) };
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("SetNamedSecurityInfo {}: {}", path.display(), std::io::Error::from_raw_os_error(code as i32)))
        }
    };
    finish(new, descriptor, result)
}

/// Free what `modify_dacl` allocated (both with `LocalAlloc`) and hand its result on.
fn finish(new: *mut ACL, descriptor: PSECURITY_DESCRIPTOR, result: Result<(), String>) -> Result<(), String> {
    // SAFETY: both were allocated by the calls of `modify_dacl` and are not used after this
    unsafe {
        if !new.is_null() {
            LocalFree(new.cast());
        }
        LocalFree(descriptor);
    }
    result
}

fn apply(sid: &OwnedSid, g: &Grant) -> Result<(), String> {
    modify_dacl(&g.path, sid, GRANT_ACCESS, if g.write { MODIFY } else { READ }, if g.tree { SUB_CONTAINERS_AND_OBJECTS_INHERIT } else { NO_INHERITANCE })
}

/// The ACE type of an allow entry (`ACCESS_ALLOWED_ACE_TYPE`).
const ACCESS_ALLOWED: u8 = 0;

/// Whether the list of permissions of the folder `path` holds an allow entry of `sid` that gives `need` and passes it on to
/// what is in the folder ([`appcontainer::entry_covers`]). A folder without a list (everyone may do everything) or with an
/// unreadable one says no, and the entry is made again.
fn has_entry(path: &Path, sid: &OwnedSid, need: u32) -> Result<bool, String> {
    let name = wide(path.as_os_str())?;
    let mut acl: *mut ACL = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `name` is NUL-terminated; the outputs are live locals; the descriptor is freed with `LocalFree` below
    let code = unsafe { GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), &mut acl, std::ptr::null_mut(), &mut descriptor) };
    if code != ERROR_SUCCESS {
        return Err(format!("GetNamedSecurityInfo {}: {}", path.display(), std::io::Error::from_raw_os_error(code as i32)));
    }
    let mut found = false;
    if !acl.is_null() {
        let mut size = ACL_SIZE_INFORMATION { AceCount: 0, AclBytesInUse: 0, AclBytesFree: 0 };
        // SAFETY: `acl` points into `descriptor`, alive until the `LocalFree` below; `size` is a live struct of the length given
        let got = unsafe { GetAclInformation(acl, std::ptr::from_mut(&mut size).cast::<c_void>(), std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32, AclSizeInformation) };
        if got != 0 {
            for index in 0..size.AceCount {
                let mut ace: *mut c_void = std::ptr::null_mut();
                // SAFETY: `index` is below the count of the list; `ace` is a live local that gets a pointer into the list
                if unsafe { GetAce(acl, index, &mut ace) } == 0 || ace.is_null() {
                    continue;
                }
                // SAFETY: every entry begins with the header; an allow entry is the header, the mask and then the SID (`SidStart` is its first word)
                let (kind, flags, mask, trustee) = unsafe {
                    let entry = ace.cast::<ACCESS_ALLOWED_ACE>();
                    ((*entry).Header.AceType, (*entry).Header.AceFlags, (*entry).Mask, std::ptr::addr_of_mut!((*entry).SidStart).cast::<c_void>())
                };
                // SAFETY: both are valid SIDs (the entry's lies inside the list, ours inside `sid`)
                if kind == ACCESS_ALLOWED && unsafe { EqualSid(trustee, sid.psid()) } != 0 && appcontainer::entry_covers(mask, u32::from(flags), need) {
                    found = true;
                    break;
                }
            }
        }
    }
    // SAFETY: allocated by the call above with `LocalAlloc`
    unsafe { LocalFree(descriptor) };
    Ok(found)
}

/// Make sure the kept folder `path` (EXT-068) has the permission of `sid` for good: read, write and delete, passed on to
/// what is in it. Checked first, so a folder that has it is not written to again (the change goes onto every file in it);
/// one that lost it (restored from a backup, copied, reset) gets it back. The permission is never taken off by a run.
fn ensure_kept(sid: &OwnedSid, path: &Path) -> Result<(), String> {
    if has_entry(path, sid, MODIFY)? {
        return Ok(());
    }
    modify_dacl(path, sid, GRANT_ACCESS, MODIFY, SUB_CONTAINERS_AND_OBJECTS_INHERIT)
}

/// Take the permissions of the SID off `path`; a path that is gone has none.
fn revoke(sid: &OwnedSid, path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    modify_dacl(path, sid, REVOKE_ACCESS, 0, NO_INHERITANCE)
}

// ---------------------------------------------------------------- the ledger

/// The ledger lock, held while permissions are added or taken off and the leases looked at, not while the program runs.
struct Lock(HANDLE);

impl Lock {
    fn take() -> Result<Lock, String> {
        Lock::take_named(LOCK_NAME, "the ledger of the AppContainer's permissions is locked by another run")
    }

    /// The mutex `name` of the session, waited for at most [`LOCK_WAIT_MS`]; `busy` is the error when it stays taken.
    fn take_named(name: &str, busy: &str) -> Result<Lock, String> {
        let name = wide(OsStr::new(name))?;
        // SAFETY: no security attributes, not owned at the start; the name is NUL-terminated
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(last("CreateMutex"));
        }
        // SAFETY: the handle was made above
        let waited = unsafe { WaitForSingleObject(handle, LOCK_WAIT_MS) };
        if waited == WAIT_OBJECT_0 || waited == WAIT_ABANDONED {
            Ok(Lock(handle))
        } else {
            // SAFETY: the handle is ours
            unsafe { CloseHandle(handle) };
            Err(busy.into())
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: we hold the mutex and the handle is ours
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

fn ledger_dir() -> Result<PathBuf, String> {
    // from the system: the environment of the trampoline is the program's, which a policy may have emptied
    let base = super::windows::local_app_data().ok_or("the folder of the local application data is not known")?;
    let dir = base.join("Shale").join("confine");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

fn filetime(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

/// The creation time of the process behind `process`.
fn started(process: HANDLE) -> Option<u64> {
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut a, mut b, mut c) = (zero, zero, zero, zero);
    // SAFETY: the handle is a process handle with query rights; the outputs are live locals
    (unsafe { GetProcessTimes(process, &mut created, &mut a, &mut b, &mut c) } != 0).then(|| filetime(created))
}

/// Whether the process of `lease` still runs (the same process, not another one that got its id).
fn alive(lease: &Lease) -> bool {
    // SAFETY: a plain query; the handle is closed below
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, lease.pid) };
    if process.is_null() {
        // a process that we may not even query exists
        // SAFETY: reads the thread's last error
        return unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
    }
    let mut code = 0;
    // SAFETY: the handle was opened above; `code` is a live local
    let running = unsafe { GetExitCodeProcess(process, &mut code) } != 0 && code == STILL_ACTIVE;
    let same = started(process) == Some(lease.started);
    // SAFETY: the handle was opened above
    unsafe { CloseHandle(process) };
    running && same
}

fn read_leases(dir: &Path) -> Vec<(PathBuf, Option<Lease>)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "lease"))
        .map(|p| {
            let lease = crate::fsutil::read_to_string(&p).ok().and_then(|t| Lease::parse(&t));
            (p, lease)
        })
        .collect()
}

/// Take off the permissions of the runs that died (their lease names a process that is gone), with the lock held. Each lease
/// names the profile whose SID holds its permissions (EXT-078).
fn sweep_locked(dir: &Path) {
    let all = read_leases(dir);
    let live: Vec<Lease> = all.iter().filter_map(|(_, l)| l.clone()).filter(alive).collect();
    for (file, lease) in &all {
        let Some(lease) = lease else {
            // not a lease (cut short by a crash while it was written): there is nothing to take off, as the permissions come after the file
            let _ = std::fs::remove_file(file);
            continue;
        };
        if alive(lease) {
            continue;
        }
        let Ok(sid) = derived_sid(&lease.profile) else { continue };
        let failed = appcontainer::releasable(lease, &live).iter().filter_map(|p| revoke(&sid, p).err()).inspect(|e| tracing::debug!(error = e, "a permission of a run that died could not be taken off")).count();
        if failed == 0 {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Clean up after runs that died (Shale calls it once when it starts; every run does it too).
pub fn sweep_stale() {
    let (Ok(dir), Ok(_lock)) = (ledger_dir(), Lock::take()) else { return };
    sweep_locked(&dir);
}

/// The permissions that one run added, taken off again when it is dropped.
struct Held {
    dir: PathBuf,
    sid: OwnedSid,
    lease: Lease,
    file: PathBuf,
}

impl Held {
    fn acquire(profile: &str, grants: &[Grant]) -> Result<Held, String> {
        let sid = derived_sid(profile)?;
        let dir = ledger_dir()?;
        let _lock = Lock::take()?;
        sweep_locked(&dir);
        // SAFETY: the pseudo handle of the process is always valid
        let me = started(unsafe { GetCurrentProcess() }).ok_or_else(|| last("GetProcessTimes"))?;
        let mut paths: Vec<PathBuf> = grants.iter().map(|g| g.path.clone()).collect();
        paths.dedup();
        let lease = Lease { profile: profile.to_string(), pid: std::process::id(), started: me, paths };
        let file = dir.join(lease.file_name());
        // the claim first, the permissions after: a run that dies in between leaves a claim that the next one cleans up
        crate::fsutil::write_atomic_private(&file, lease.render().as_bytes()).map_err(|e| format!("{}: {e}", file.display()))?;
        let held = Held { dir, sid, lease, file };
        for g in grants {
            // on a failure `held` is dropped here and takes off what was added
            apply(&held.sid, g)?;
        }
        Ok(held)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let Ok(_lock) = Lock::take() else { return };
        let live: Vec<Lease> = read_leases(&self.dir).into_iter().filter(|(f, _)| *f != self.file).filter_map(|(_, l)| l).filter(alive).collect();
        let failed = appcontainer::releasable(&self.lease, &live).iter().filter_map(|p| revoke(&self.sid, p).err()).inspect(|e| eprintln!("shale: a permission for a run could not be taken off: {e}")).count();
        if failed == 0 {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

// ---------------------------------------------------------------- the run

fn os_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().collect()
}

/// Run an AppContainer start: add the permissions, start the program in the container, wait, take the permissions off,
/// return the exit code of the program. `job` is the name of the job of a brokered run ([`Job::new`]).
pub fn run(inv: &Invocation, job: Option<&OsStr>) -> i32 {
    match contained(inv, job) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("shale: cannot confine {} in the AppContainer: {e}", Path::new(&inv.program).display());
            FAILED
        }
    }
}

fn contained(inv: &Invocation, job: Option<&OsStr>) -> Result<i32, String> {
    let spec = &inv.spec;
    let exe = PathBuf::from(&inv.program);
    if !exe.is_absolute() {
        return Err("the program is not an absolute path".into());
    }
    let profile = crate::userdirs::home_dir();
    appcontainer::check_grants(&spec.grants, profile.as_deref())?;
    appcontainer::check_kept(&spec.keep, super::windows::data_root().as_deref())?;
    // a test build may have been told another data folder; the program does not see how
    #[cfg(test)]
    super::windows::test_root::forget();
    let profile = appcontainer::check_profile(&spec.profile, &spec.keep)?;
    let sid = profile_sid(&profile)?;
    let mut caps: Vec<OwnedSid> = vec![];
    if spec.network {
        caps.push(OwnedSid::of_text(Capability::InternetClient.sid())?);
    }
    if spec.private_network {
        caps.push(OwnedSid::of_text(Capability::PrivateNetworkClientServer.sid())?);
    }
    let job = Job::new(spec, false, job)?;
    let held = Held::acquire(&profile, &spec.grants)?;
    {
        // the kept folders keep their permission after the run, so they are no part of `held`; the lock keeps two starts of one extension from doing it at once
        let _lock = Lock::take()?;
        for folder in &spec.keep {
            ensure_kept(&held.sid, folder)?;
        }
    }
    let roots = super::windows::system_roots();
    let cwd = std::env::current_dir().map_err(|e| format!("the working directory: {e}"))?;
    // a kept folder is as good as a permission of the run for the working directory (an extension starts in its own folder)
    let mut places = spec.grants.clone();
    places.extend(spec.keep.iter().map(|k| Grant { path: k.clone(), write: true, tree: true }));
    let cwd = appcontainer::child_cwd(&cwd, &places, &roots, &exe);
    // Windows refuses to start a program in an AppContainer (error 203, `ERROR_ENVVAR_NOT_FOUND`) whose environment has no
    // LOCALAPPDATA (a policy that cleans the environment leaves none), because it makes the program's own folder from it:
    // `<LOCALAPPDATA>\Packages\<profile>\AC` (and `\Temp`), whatever LOCALAPPDATA, TEMP and TMP were, so the program sees those
    // names as its own folders. The system's real folder is set always, so a cleaned or odd environment cannot move that folder.
    // The trampoline has one thread here, which makes the change safe.
    let local = super::windows::local_app_data().ok_or("the folder of the local application data is not known")?;
    std::env::set_var("LOCALAPPDATA", local);
    let code = start(&Request { exe: &exe, args: &inv.args, cwd: &cwd, job: &job }, &sid, &caps);
    // the program's processes end before the permissions come off: nothing of it may use them afterwards
    // SAFETY: the job handle is ours
    unsafe { TerminateJobObject(job.0, 1) };
    drop(held);
    code
}

/// The standard handles of this process that can be given to the program (inheritable), `null` for one that cannot.
fn std_handles() -> [HANDLE; 3] {
    [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| {
        // SAFETY: a plain query
        let h = unsafe { GetStdHandle(which) };
        // SAFETY: the handle is one of this process's own; the flag only lets a child inherit it
        let inheritable =
            !h.is_null() && h != INVALID_HANDLE_VALUE && unsafe { windows_sys::Win32::Foundation::SetHandleInformation(h, windows_sys::Win32::Foundation::HANDLE_FLAG_INHERIT, windows_sys::Win32::Foundation::HANDLE_FLAG_INHERIT) } != 0;
        if inheritable {
            h
        } else {
            std::ptr::null_mut()
        }
    })
}

/// What one start needs besides the container: the program, its arguments and working directory, the job it goes in.
struct Request<'a> {
    exe: &'a Path,
    args: &'a [OsString],
    cwd: &'a Path,
    job: &'a Job,
}

/// What the attribute list of the start points to; it must stay alive until the process is made.
struct Attributes {
    security: SECURITY_CAPABILITIES,
    /// the handles the program inherits (no others), without repeats
    inherit: Vec<HANDLE>,
    /// the standard handles it gets, `null` for one it gets none
    std: [HANDLE; 3],
}

/// Start the program in the AppContainer of `sid` with `caps`, put it in the job, wait and return its exit code.
fn start(req: &Request, sid: &OwnedSid, caps: &[OwnedSid]) -> Result<i32, String> {
    let mut cap_list: Vec<SID_AND_ATTRIBUTES> = caps.iter().map(|c| SID_AND_ATTRIBUTES { Sid: c.psid(), Attributes: SE_GROUP_ENABLED }).collect();
    let security = SECURITY_CAPABILITIES { AppContainerSid: sid.psid(), Capabilities: if cap_list.is_empty() { std::ptr::null_mut() } else { cap_list.as_mut_ptr() }, CapabilityCount: cap_list.len() as u32, Reserved: 0 };
    let std = std_handles();
    let mut inherit: Vec<HANDLE> = vec![];
    for h in std.iter().copied().filter(|h| !h.is_null()) {
        if !inherit.contains(&h) {
            inherit.push(h);
        }
    }
    let mut attrs = Attributes { security, inherit, std };
    let count = if attrs.inherit.is_empty() { 1 } else { 2 };
    let mut size = 0usize;
    // SAFETY: the first call only asks for the size (it fails with ERROR_INSUFFICIENT_BUFFER and sets `size`)
    unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), count, 0, &mut size) };
    if size == 0 {
        return Err(last("InitializeProcThreadAttributeList (size)"));
    }
    let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
    let list: *mut c_void = buffer.as_mut_ptr().cast();
    // SAFETY: `list` points to `size` bytes, aligned for a pointer
    if unsafe { InitializeProcThreadAttributeList(list, count, 0, &mut size) } == 0 {
        return Err(last("InitializeProcThreadAttributeList"));
    }
    let result = start_with(list, req, &mut attrs);
    // SAFETY: initialised above
    unsafe { DeleteProcThreadAttributeList(list) };
    // the capability list is read by the call above, so it lives until here
    drop(cap_list);
    result
}

fn start_with(list: *mut c_void, req: &Request, attrs: &mut Attributes) -> Result<i32, String> {
    // SAFETY: `attrs` stays alive until the process is made; the sizes are those of the values
    unsafe {
        if UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
            std::ptr::from_mut(&mut attrs.security).cast::<c_void>(),
            std::mem::size_of::<SECURITY_CAPABILITIES>(),
            std::ptr::null_mut(),
            std::ptr::null(),
        ) == 0
        {
            return Err(last("UpdateProcThreadAttribute (security capabilities)"));
        }
        if !attrs.inherit.is_empty()
            && UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, attrs.inherit.as_mut_ptr().cast::<c_void>(), std::mem::size_of_val(attrs.inherit.as_slice()), std::ptr::null_mut(), std::ptr::null()) == 0
        {
            return Err(last("UpdateProcThreadAttribute (handle list)"));
        }
    }
    // SAFETY: all zero is the empty start-up information
    let mut info: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    info.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    [info.StartupInfo.hStdInput, info.StartupInfo.hStdOutput, info.StartupInfo.hStdError] = attrs.std;
    info.lpAttributeList = list;
    let program = wide(req.exe.as_os_str())?;
    let mut command = Vec::new();
    appcontainer::append_arg(&mut command, &os_wide(req.exe.as_os_str()));
    for a in req.args {
        if a.encode_wide().any(|c| c == 0) {
            return Err("an argument has a NUL in it".into());
        }
        appcontainer::append_arg(&mut command, &os_wide(a));
    }
    command.push(0);
    let dir = wide(req.cwd.as_os_str())?;
    // SAFETY: all zero is the empty process information, filled by the call
    let mut process: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the strings are NUL-terminated (the command line is writable, as the call needs); `info` holds the attribute list that is alive; no environment given means ours
    let made = unsafe {
        CreateProcessW(
            program.as_ptr(),
            command.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            i32::from(!attrs.inherit.is_empty()),
            EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_NO_WINDOW,
            std::ptr::null(),
            dir.as_ptr(),
            &info.StartupInfo,
            &mut process,
        )
    };
    if made == 0 {
        return Err(last("CreateProcess"));
    }
    // SAFETY: both handles came from the call above and are closed once; the job handle is valid
    unsafe {
        if AssignProcessToJobObject(req.job.0, process.hProcess) == 0 {
            let e = last("AssignProcessToJobObject");
            TerminateProcess(process.hProcess, 1);
            CloseHandle(process.hThread);
            CloseHandle(process.hProcess);
            return Err(e);
        }
        ResumeThread(process.hThread);
        CloseHandle(process.hThread);
        WaitForSingleObject(process.hProcess, INFINITE);
        let mut code = 1u32;
        GetExitCodeProcess(process.hProcess, &mut code);
        CloseHandle(process.hProcess);
        // a program that the system ended has a large code; the caller treats anything but 0 as a failure
        Ok(code as i32)
    }
}
