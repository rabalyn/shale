//! The Windows backend of the sandbox (SEC-060, SEC-061, ADR-0055): the trampoline. Shale started again as
//! `shale --confine-exec … -- <program> <arguments>` (`sandbox/trampoline.rs`) does, before anything else of the
//! app, in this order:
//!
//! 1. puts itself in a **job object** that kills every process of the job when the trampoline ends (also when it is
//!    killed) and keeps the memory and CPU limits of the policy's budget;
//! 2. gives each existing **write folder** of the policy a **low integrity label** (still with the person's medium
//!    token: lowering a label needs write access to the folder's security descriptor, which the owner has). The
//!    label is `(ML;OICI;NW;;;LW)`: new files and folders below inherit it; files that were there before keep their
//!    medium label and stay unwritable. The label stays after the run, so the folders to label are the policy's own
//!    work and temporary folders, never a folder of the person's that holds their documents;
//! 3. lowers its own token to the **low integrity level** (`S-1-16-4096`; lowering one's own level is allowed and
//!    cannot be undone) and disables every privilege the token has;
//! 4. starts the program with `std::process::Command`, so it inherits the low token, the job, the standard streams,
//!    the environment and the working directory; waits and ends with its exit code.
//!
//! What this confines: **writes**. A process of low integrity cannot write an object of a higher level (the default
//! for files, registry keys and processes of the person is medium) and cannot open a process of a higher level
//! for writing. What it does not confine: reads (every file the person can read), the network, and the objects that
//! are labelled low or have no label that forbids it. A restricted token proper (`CreateRestrictedToken`) cannot be
//! applied to a running process, and `std::process::Command` cannot start one with a given token, which is why the
//! trampoline lowers its own token. Any step that fails stops the run with exit code [`FAILED`]: the program never
//! starts less confined than the policy says.
//!
//! That is the **low integrity** path, which a program takes that cannot run in an AppContainer or where the container is
//! not available (`--confine-exec` without `--appcontainer`). With `--appcontainer` the trampoline starts the program in
//! Shale's AppContainer instead, which confines reads and the network too (`sandbox/container.rs`, ADR-0055
//! "AppContainer (SEC-B14)"); `sandbox/appcontainer.rs` decides which path a policy takes.

use super::appcontainer::{self, Facts, Mode};
use super::container;
use super::policies;
use super::trampoline::{Invocation, Spec};
use super::Policy;
use crate::program::{self, Why};
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW, SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, GetLengthSid, GetSecurityDescriptorSacl, SetTokenInformation, TokenIntegrityLevel, ACL, LABEL_SECURITY_INFORMATION, SID_AND_ATTRIBUTES, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_PRIVILEGES, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_JOB_TIME, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The exit code of a trampoline that could not confine the program (the program was not started).
pub const FAILED: i32 = 125;

/// The program `program` as a file: a path as it is (with `.exe` when it has no extension), a bare name searched in
/// the places Shale looks for programs (never in the current folder, SEC-049). `None` when there is no such file.
pub fn resolve_program(program: &OsStr) -> Option<PathBuf> {
    let path = Path::new(program);
    if path.components().count() > 1 || path.is_absolute() {
        if !path.is_absolute() {
            return None;
        }
        let with_exe = path.extension().is_none().then(|| {
            let mut name = path.as_os_str().to_owned();
            name.push(".exe");
            PathBuf::from(name)
        });
        return std::iter::once(path.to_path_buf()).chain(with_exe).find(|c| c.is_file());
    }
    let name = program.to_str()?;
    let dirs = program::search_dirs(&[]);
    if path.extension().is_some() {
        dirs.iter().filter(|d| d.is_absolute()).map(|d| d.join(name)).find(|c| c.is_file())
    } else {
        program::find_in(name, &dirs)
    }
}

/// A folder that Windows names (its known-folder id), asked of the system and not of the environment: the trampoline's
/// environment is the program's, which a policy may have cleaned of everything (SEC-060).
fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: `id` is a valid GUID; no flags and no token (the current person's); on success `text` is a NUL-terminated string that is freed below
    let hr = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut text) };
    let folder = (hr >= 0 && !text.is_null()).then(|| {
        // SAFETY: the call gave a NUL-terminated string, read before it is freed
        let wide = unsafe { std::slice::from_raw_parts(text, (0..).take_while(|&i| *text.add(i) != 0).count()) };
        PathBuf::from(std::ffi::OsString::from_wide(wide))
    });
    // SAFETY: the memory is the shell's, to be freed with `CoTaskMemFree` also when the call failed
    unsafe { CoTaskMemFree(text.cast()) };
    folder
}

/// The folders every AppContainer may read already: the Windows folder and the Program Files folders, from the system.
pub(super) fn system_roots() -> Vec<PathBuf> {
    use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_Windows};
    [FOLDERID_Windows, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_ProgramFilesX64].iter().filter_map(known_folder).collect()
}

/// The folder of Shale's per-person files (`%LOCALAPPDATA%`), from the system.
pub(super) fn local_app_data() -> Option<PathBuf> {
    known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData)
}

/// Shale's data folder, which the folders of `Policy::kept` must lie in (`appcontainer::kept_refusal`). In a test build the test
/// may name another one ([`test_root`]); in any other build it is `userdirs::data_dir()`, always.
pub(super) fn data_root() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(root) = test_root::get() {
        return Some(root);
    }
    crate::userdirs::data_dir()
}

/// Test builds only: the data folder of a helper that a test starts in the container. The data folder of a test is a folder of the test
/// (the real one of `userdirs` is a folder of the test process, and the trampoline, a second process, has another), and the check of
/// a kept folder is the same in the process that decides and in the trampoline that starts. The test's launcher names its folder for
/// its own thread ([`set`]) and hands it to the trampoline in [`VAR`], which only a test build reads, and which the trampoline takes
/// out of the environment before the program is started. A build that is no test has no such code.
#[cfg(test)]
pub mod test_root {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    /// The variable that carries the folder to the trampoline of a test.
    pub const VAR: &str = "SHALE_TEST_DATA_ROOT";

    thread_local! {
        static ROOT: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    }

    /// Puts the folder back that this thread had before.
    pub struct Guard(Option<PathBuf>);

    impl Drop for Guard {
        fn drop(&mut self) {
            ROOT.with(|r| *r.borrow_mut() = self.0.take());
        }
    }

    /// The data folder of this thread is `root` until the guard is dropped.
    pub fn set(root: &Path) -> Guard {
        Guard(ROOT.with(|r| r.borrow_mut().replace(root.to_path_buf())))
    }

    /// The folder of this thread, else the one the process was started with.
    pub fn get() -> Option<PathBuf> {
        ROOT.with(|r| r.borrow().clone()).or_else(|| std::env::var_os(VAR).map(PathBuf::from))
    }

    /// The trampoline of a test takes the variable out, so the program it starts does not see it.
    pub fn forget() {
        std::env::remove_var(VAR);
    }
}

/// How `program` is confined under `policy` on this computer (see [`appcontainer::decide`]) and the program as a file.
pub fn mode_of(program: &OsStr, policy: &Policy) -> (Mode, Option<PathBuf>) {
    mode_with_profile(program, policy, crate::userdirs::home_dir())
}

/// [`mode_of`] with the person's profile folder given (a test of the real one: the home of the tests is a folder below the temporary folder).
fn mode_with_profile(program: &OsStr, policy: &Policy, profile: Option<PathBuf>) -> (Mode, Option<PathBuf>) {
    let exe = resolve_program(program);
    let temp = std::env::temp_dir();
    let roots = system_roots();
    let install = exe.as_deref().map(policies::install_dirs).unwrap_or_default();
    let unavailable = container::profile_status().err();
    let data_root = data_root();
    let facts = Facts {
        temp: &temp,
        profile: profile.as_deref(),
        system_roots: &roots,
        exists: &|p| p.exists(),
        is_dir: &|p| p.is_dir(),
        program: exe.as_deref(),
        install: &install,
        unavailable: unavailable.as_deref(),
        entries: &appcontainer::count_entries,
        can_grant: &can_change_dacl,
        data_root: data_root.as_deref(),
    };
    (appcontainer::decide(policy, &facts), exe)
}

/// Whether the permissions of the file `path` can be changed by this process: it opens with `READ_CONTROL | WRITE_DAC`
/// (no data access), which a read-only share, another owner's file or a network drive without that right refuses.
/// Asked before the start so the run can fall back to the low integrity level (SEC-060); nothing is changed.
fn can_change_dacl(path: &Path) -> bool {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, READ_CONTROL, WRITE_DAC};
    let Ok(name) = wide(path.as_os_str()) else { return false };
    // SAFETY: `name` is NUL-terminated; no security attributes and no template; the handle (when valid) is closed below
    let handle = unsafe { CreateFileW(name.as_ptr(), READ_CONTROL | WRITE_DAC, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, std::ptr::null_mut()) };
    if handle == INVALID_HANDLE_VALUE {
        return false;
    }
    // SAFETY: the handle was made above and is closed once
    unsafe { CloseHandle(handle) };
    true
}

/// The mandatory label that gives a folder and what is made in it the low level and forbids writes from below it
/// (`NW` = no write up, which is the default for the objects of the level above; the label SID is `LW`, low).
const LOW_LABEL: &str = "S:(ML;OICI;NW;;;LW)";
/// `SE_GROUP_INTEGRITY`: the attribute of the SID of an integrity level in a token.
const SE_GROUP_INTEGRITY: u32 = 0x20;
/// The low mandatory level.
const LOW_SID: &str = "S-1-16-4096";

pub(super) fn wide(s: &OsStr) -> Result<Vec<u16>, String> {
    let mut w: Vec<u16> = s.encode_wide().collect();
    if w.contains(&0) {
        return Err(format!("{} has a NUL in it", Path::new(s).display()));
    }
    w.push(0);
    Ok(w)
}

pub(super) fn last(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}

/// Run a trampoline start: confine this process, start the program, return its exit code. The mark of a brokered run (#1250) is the name of
/// the job to make, which the connection broker reads the processes of; it is Shale's, not
/// the program's, so it goes first (one thread runs here, which makes the change safe).
pub fn run(inv: Invocation) -> i32 {
    let job = std::env::var_os(program::BROKER_RUN_VAR);
    std::env::remove_var(program::BROKER_RUN_VAR);
    if inv.spec.appcontainer {
        return super::container::run(&inv, job.as_deref());
    }
    match confine(&inv.spec, job.as_deref()) {
        Ok(()) => start(&inv),
        Err(e) => {
            eprintln!("shale: cannot confine {}: {e}", Path::new(&inv.program).display());
            FAILED
        }
    }
}

fn start(inv: &Invocation) -> i32 {
    let mut cmd = program::unconfined(&inv.program, Why::InsideTrampoline);
    cmd.args(&inv.args);
    match program::spawn(&mut cmd).and_then(|mut child| child.wait()) {
        // a program that was ended by the system has no code
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("shale: cannot start {}: {e}", Path::new(&inv.program).display());
            FAILED
        }
    }
}

/// Put this process in its job, label the write folders and lower the token.
fn confine(spec: &Spec, job: Option<&OsStr>) -> Result<(), String> {
    // the job holds this very process: closing its last handle would end the trampoline at once with the job's own exit code 0,
    // before it returned the program's code, or said what went wrong below. So the handle stays open from here on; the system
    // closes it when the process has ended, which kills the processes the program left behind
    Job::new(spec, true, job)?.keep_until_exit();
    if spec.job_only {
        return Ok(());
    }
    for folder in spec.write.iter().filter(|f| f.exists()) {
        label_low(folder)?;
    }
    lower_token()
}

pub(super) struct Job(pub(super) HANDLE);

impl Job {
    /// A job with the limits of `spec`, holding this process when `assign_self`. A `name` is the one Shale drew for a brokered run: the
    /// broker lets in the processes of the job of that name. A job of that name that is there already was not made by this run, so it is
    /// an error: the program would run in a job someone else can see into.
    pub(super) fn new(spec: &Spec, assign_self: bool, name: Option<&OsStr>) -> Result<Job, String> {
        let name = name.map(wide).transpose()?;
        // SAFETY: no security attributes (the default: the job is the person's, at the trampoline's level, which a lower process cannot
        // write to), the name is none or NUL-terminated; the handle is closed in `drop`
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr())) };
        if handle.is_null() {
            return Err(last("CreateJobObject"));
        }
        let existed = name.is_some() && std::io::Error::last_os_error().raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32);
        let job = Job(handle);
        if existed {
            return Err("the job of the connection broker's run is there already".into());
        }
        // SAFETY: the struct is plain data for which all zero is "no limit"
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if let Some(bytes) = spec.memory {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            info.ProcessMemoryLimit = usize::try_from(bytes).unwrap_or(usize::MAX);
        }
        if let Some(secs) = spec.cpu_secs {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_TIME;
            // in 100 nanosecond ticks
            info.BasicLimitInformation.PerJobUserTimeLimit = i64::try_from(secs.saturating_mul(10_000_000)).unwrap_or(i64::MAX);
        }
        // SAFETY: `info` is a live struct of the size given
        let set = unsafe { SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, std::ptr::from_ref(&info).cast::<c_void>(), std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) };
        if set == 0 {
            return Err(last("SetInformationJobObject"));
        }
        // SAFETY: both handles are valid; the job outlives the call
        if assign_self && unsafe { AssignProcessToJobObject(job.0, GetCurrentProcess()) } == 0 {
            return Err(last("AssignProcessToJobObject"));
        }
        Ok(job)
    }
}

impl Job {
    /// Leave the handle open until this process ends (the system closes it then and the job kills what is left in it).
    fn keep_until_exit(self) {
        std::mem::forget(self);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed once
        unsafe { CloseHandle(self.0) };
    }
}

/// Give `folder` the low label of [`LOW_LABEL`].
pub(super) fn label_low(folder: &Path) -> Result<(), String> {
    let name = wide(folder.as_os_str())?;
    let sddl = wide(OsStr::new(LOW_LABEL))?;
    let mut descriptor: *mut c_void = std::ptr::null_mut();
    // SAFETY: `sddl` is a NUL-terminated string; the descriptor it returns is freed with `LocalFree` below
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, std::ptr::null_mut()) } == 0 {
        return Err(last("ConvertStringSecurityDescriptorToSecurityDescriptor"));
    }
    let (mut present, mut defaulted) = (0, 0);
    let mut sacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: `descriptor` is the valid descriptor made above; the outputs are live locals
    let got = unsafe { GetSecurityDescriptorSacl(descriptor, &mut present, &mut sacl, &mut defaulted) };
    let result = if got == 0 || present == 0 {
        Err(last("GetSecurityDescriptorSacl"))
    } else {
        // SAFETY: `name` is NUL-terminated; `sacl` points into `descriptor`, which is alive until the `LocalFree` below
        let code = unsafe { SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, LABEL_SECURITY_INFORMATION, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null(), sacl) };
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("SetNamedSecurityInfo {}: {}", folder.display(), std::io::Error::from_raw_os_error(code as i32)))
        }
    };
    // SAFETY: allocated by the conversion with `LocalAlloc`
    unsafe { LocalFree(descriptor) };
    result
}

/// Lower the token of this process to the low integrity level and disable its privileges.
fn lower_token() -> Result<(), String> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of the process is always valid; the token is closed below
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) } == 0 {
        return Err(last("OpenProcessToken"));
    }
    let result = lower(token);
    // SAFETY: the handle was opened above
    unsafe { CloseHandle(token) };
    result
}

fn lower(token: HANDLE) -> Result<(), String> {
    // all privileges off first: nothing is left to do with them once the level is low
    // SAFETY: `DisableAllPrivileges` ignores the new state, which may then be null
    if unsafe { AdjustTokenPrivileges(token, 1, std::ptr::null(), 0, std::ptr::null_mut(), std::ptr::null_mut()) } == 0 {
        return Err(last("AdjustTokenPrivileges"));
    }
    let sid_text = wide(OsStr::new(LOW_SID))?;
    let mut sid = std::ptr::null_mut();
    // SAFETY: `sid_text` is NUL-terminated; the SID is freed below
    if unsafe { ConvertStringSidToSidW(sid_text.as_ptr(), &mut sid) } == 0 {
        return Err(last("ConvertStringSidToSid"));
    }
    let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: sid, Attributes: SE_GROUP_INTEGRITY } };
    // SAFETY: `label` and the SID it points to are alive; the length is that of the struct plus the SID, as the documentation gives
    let set = unsafe { SetTokenInformation(token, TokenIntegrityLevel, std::ptr::from_ref(&label).cast::<c_void>(), std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(sid)) };
    let result = if set == 0 { Err(last("SetTokenInformation")) } else { Ok(()) };
    // SAFETY: allocated by the conversion with `LocalAlloc`
    unsafe { LocalFree(sid) };
    result
}

/// In a test build the test program is the trampoline, as on Linux (`confine_exec`'s `TEST_IMAGE`): `Command` starts
/// `current_exe()` with `--confine-exec …`, and the test harness would refuse the option. The function sits in the CRT's
/// initializer table (`.CRT$XCU`, the section the C runtime of MSVC and of MinGW walks before it calls `main`), so it runs
/// before the harness reads its arguments. What it needs is ready then: `std::env::args_os` reads `GetCommandLineW` each time
/// it is called, the standard handles are the process's own, and an executable's CRT initializers run from its entry point,
/// not under the loader lock (that is a DLL's). What the standard library sets up before `main` (the handler for a stack overflow,
/// the name of the main thread) is not needed to start a process and wait.
#[cfg(test)]
#[used]
#[link_section = ".CRT$XCU"]
static TEST_IMAGE: extern "C" fn() = test_image;

#[cfg(test)]
extern "C" fn test_image() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(start) = super::trampoline::decode(&args) {
        std::process::exit(match start {
            Ok(inv) => run(inv),
            Err(e) => {
                eprintln!("shale: {e}");
                FAILED
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::sandbox::{self, trampoline, Policy};
    use std::ffi::OsString;

    /// A program that is there on every Windows, by its full path (`launch` wraps only a program that it finds).
    fn where_exe() -> std::path::PathBuf {
        std::path::PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot")).join("System32").join("where.exe")
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_confined_command_starts_shale_as_the_trampoline_with_the_program_after_the_dashes() {
        let dir = test_dir::TestDir::new("trampoline-launch");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let policy = Policy { write: vec![work.clone()], ..Policy::default() };
        let exe = where_exe();
        let cmd = crate::program::confined(&exe, &policy);
        assert_eq!(cmd.get_program(), std::env::current_exe().unwrap().as_os_str());
        let args: Vec<OsString> = cmd.get_args().map(OsString::from).collect();
        let got = trampoline::decode(&args).expect("the trampoline flag").expect("valid");
        // the program as a file by the path of its real file (a container start needs it; the low integrity start keeps what was given)
        let program = std::path::PathBuf::from(&got.program);
        assert_eq!(program.to_string_lossy().to_lowercase(), exe.to_string_lossy().to_lowercase());
        // the write folder is a permission of the container, or a folder of the low integrity level (which also labels it)
        if got.spec.appcontainer {
            let real = work.canonicalize().map(crate::fsutil::plain_path).unwrap();
            assert!(got.spec.grants.iter().any(|g| g.path == real && g.write && g.tree), "{:?}", got.spec.grants);
        } else {
            assert_eq!(got.spec.write, policy.write);
        }
        assert!(got.args.is_empty());
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_program_that_is_not_found_is_started_plainly_so_that_the_start_reports_it() {
        let dir = test_dir::TestDir::new("trampoline-missing");
        let policy = Policy { write: vec![dir.join("work")], ..Policy::default() };
        let cmd = crate::program::confined("shale-no-such-program.exe", &policy);
        assert_eq!(cmd.get_program(), "shale-no-such-program.exe");
        assert_eq!(cmd.get_args().count(), 0);
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_write_folder_outside_the_temporary_folder_keeps_the_program_unconfined_with_a_reason() {
        let policy = Policy { write: vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))], ..Policy::default() };
        let exe = where_exe();
        let cmd = crate::program::confined(&exe, &policy);
        assert_eq!(cmd.get_program(), exe.as_os_str(), "started as it is");
        assert!(sandbox::unconfined_reason(&policy).contains("not a temporary folder"));
    }

    // spec: SEC-060
    #[test]
    fn sec_060_the_dev_null_of_the_policies_does_not_keep_a_program_with_temporary_write_folders_unconfined() {
        // `policies::base` lists `/dev/null` beside the write folders; on Windows it is no folder and no reason
        let work = std::env::temp_dir().join("shale-devnull-work");
        let policy = Policy { write: vec![std::path::PathBuf::from("/dev/null"), work], ..Policy::default() };
        let cmd = crate::program::confined(where_exe(), &policy);
        assert_eq!(cmd.get_program(), std::env::current_exe().unwrap().as_os_str(), "the program is wrapped in the trampoline");
        assert!(!sandbox::unconfined_reason(&policy).contains("not a temporary folder"));
    }

    /// The real profile folder of the person (the home of the tests is a folder below the temporary folder).
    fn real_profile() -> std::path::PathBuf {
        crate::userdirs::real_folders().0
    }

    /// A copy of this test program called `<stem>.exe` in a new folder `rel` below the real profile (removed at the end by the guard).
    struct Installed {
        dir: std::path::PathBuf,
        exe: std::path::PathBuf,
    }

    impl Installed {
        fn new(rel: &[&str], stem: &str) -> Installed {
            let mut dir = real_profile();
            dir.extend(rel);
            std::fs::create_dir_all(&dir).unwrap();
            let exe = dir.join(format!("{stem}.exe"));
            std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
            Installed { dir, exe }
        }
    }

    impl Drop for Installed {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    // spec: SEC-060
    // proves on a real profile: a program that sits directly in a folder of `AppData\Local` that is not a package layout is not given a
    // container-readable tree over it; the real `mode_of` (real paths, the real count of entries) picks the low integrity level and says why
    #[test]
    fn sec_060_a_program_in_a_folder_of_appdata_local_runs_at_low_integrity_and_a_program_in_the_programs_layout_in_the_container() {
        let unique = format!("shale-test-{}", std::process::id());
        let policy = Policy::default();
        let stray = Installed::new(&["AppData", "Local", &unique], "pandoc");
        let (mode, _) = super::mode_with_profile(stray.exe.as_os_str(), &policy, Some(real_profile()));
        match mode {
            super::Mode::LowIntegrity { why } => assert!(why.contains("apps' data") || why.contains("AppContainer is not available"), "{why}"),
            other => panic!("not at low integrity: {other:?}"),
        }
        let own = Installed::new(&["AppData", "Local", "Programs", &unique], "pandoc");
        let (mode, _) = super::mode_with_profile(own.exe.as_os_str(), &policy, Some(real_profile()));
        match (mode, super::container::profile_status()) {
            (super::Mode::AppContainer { grants, .. }, Ok(())) => assert!(grants.iter().any(|g| g.tree && g.path == own.dir.canonicalize().map(crate::fsutil::plain_path).unwrap()), "{grants:?}"),
            (super::Mode::LowIntegrity { why }, Err(_)) => assert!(why.contains("AppContainer is not available"), "{why}"),
            (other, status) => panic!("{other:?} with the profile {status:?}"),
        }
    }

    /// Take the privileges that let a process change the permissions of any file out of the token of this process for good; the
    /// names of the ones the token had.
    fn remove_privileges_that_override_permissions() -> Vec<&'static str> {
        use windows_sys::Win32::Foundation::{GetLastError, LUID};
        use windows_sys::Win32::Security::{LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_REMOVED, TOKEN_PRIVILEGES};
        let mut token: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo handle of the process is valid; the token is closed below
        assert!(unsafe { super::OpenProcessToken(super::GetCurrentProcess(), super::TOKEN_ADJUST_PRIVILEGES | super::TOKEN_QUERY, &mut token) } != 0, "the token of the test can be opened");
        let mut removed = vec![];
        for name in ["SeBackupPrivilege", "SeRestorePrivilege", "SeTakeOwnershipPrivilege"] {
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            let mut luid = LUID { LowPart: 0, HighPart: 0 };
            // SAFETY: `wide` is NUL-terminated; `luid` is a live local the call fills
            if unsafe { LookupPrivilegeValueW(std::ptr::null(), wide.as_ptr(), &mut luid) } == 0 {
                continue;
            }
            let state = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_REMOVED }] };
            // SAFETY: `state` is a live structure with one entry; "not all assigned" (an error code, success otherwise) says the token has no such privilege
            let done = unsafe { super::AdjustTokenPrivileges(token, 0, &state, 0, std::ptr::null_mut(), std::ptr::null_mut()) } != 0 && unsafe { GetLastError() } == 0;
            if done {
                removed.push(name);
            }
        }
        // SAFETY: opened above
        unsafe { super::CloseHandle(token) };
        removed
    }

    // spec: SEC-060
    // proves on a real file system: the probe says yes for a file of the person's own, and no for one whose permissions the person may
    // not change (an OWNER RIGHTS entry that gives read control only and an entry that denies WRITE_DAC to everyone, which holds for an
    // administrator's token as well: its backup and restore privileges are not enabled); the decision then falls back to low
    // integrity naming the file, where before the run failed with 125
    #[test]
    fn sec_060_a_file_without_the_right_to_change_its_permissions_is_not_given_to_the_container() {
        if let Some(file) = std::env::var_os("SHALE_NO_WDAC_FILE") {
            // the copy: the file the parent made, and this token without the privileges (a shell of the msys runtime enables them and
            // its children inherit them enabled, and an open with backup intent then ignores the permissions)
            let file = std::path::PathBuf::from(file);
            let removed = remove_privileges_that_override_permissions();
            println!("note: privileges taken out of the token: {removed:?}");
            assert!(!super::can_change_dacl(&file), "no WRITE_DAC for anyone (privileges taken out: {removed:?})");
            let policy = Policy { read: vec![file.clone()], ..Policy::default() };
            let (mode, _) = super::mode_of(where_exe().as_os_str(), &policy);
            match mode {
                super::Mode::LowIntegrity { why } => assert!(why.contains("cannot give the container access to") || why.contains("AppContainer is not available"), "{why}"),
                other => panic!("not at low integrity: {other:?}"),
            }
            println!("checked=1");
            return;
        }
        let dir = test_dir::TestDir::new("win-no-wdac");
        let file = dir.join("input.docx");
        std::fs::write(&file, b"x").unwrap();
        assert!(super::can_change_dacl(&file), "an ordinary file of the person's own");
        // the owner may read the permissions and delete the file (so the folder is removed at the end: the deny below cannot be taken off
        // again, nobody may change the permissions of the file any more)
        let icacls = |args: &[&str]| {
            let out = std::process::Command::new("icacls").arg(&file).args(args).output().unwrap();
            assert!(out.status.success(), "{out:?}");
        };
        // (in one call: after the first of two the owner could not make the second change)
        icacls(&["/inheritance:r", "/grant:r", "*S-1-3-4:(RC,D)", "/deny", "*S-1-1-0:(WDAC)"]);
        let exe = std::env::current_exe().unwrap();
        let name = "sandbox::windows::tests::sec_060_a_file_without_the_right_to_change_its_permissions_is_not_given_to_the_container";
        let out = std::process::Command::new(exe).args(["--exact", name, "--nocapture"]).env("SHALE_NO_WDAC_FILE", &file).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        println!("{}", text.lines().filter(|l| l.starts_with("note:")).collect::<Vec<_>>().join("\n"));
        assert!(out.status.success() && text.contains("checked=1"), "{text}{}", String::from_utf8_lossy(&out.stderr));
    }

    // spec: SEC-108
    // Shale's program is such a file: a git that signs in may read it, and the connection broker of the next run is started from it at the low level
    #[test]
    fn sec_108_a_program_starts_at_the_low_level_while_a_run_in_the_container_may_read_it() {
        use std::io::{BufRead, BufReader, Write};
        use std::process::Stdio;
        if super::container::profile_status().is_err() {
            return; // no AppContainer here (SEC-061 says why)
        }
        let dir = test_dir::TestDir::new("low-beside-container");
        let system = super::system_roots()[0].join("System32");
        let program = dir.join("shared.exe");
        std::fs::copy(system.join("whoami.exe"), &program).unwrap();
        let trampoline = |args: &[&std::ffi::OsStr]| {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.arg("--confine-exec").args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
            cmd
        };
        let cmd_exe = system.join("cmd.exe");
        // it opens the file (`<`: without a look at its folder, which it may not read), says so, and stays until its input ends
        let script = format!("ver <{} >nul && echo ready && findstr end", program.display());
        let mut holder = trampoline(&["--appcontainer".as_ref(), "--grant".as_ref(), "read".as_ref(), program.as_os_str(), "--".as_ref(), cmd_exe.as_os_str(), "/c".as_ref(), script.as_ref()]).stdin(Stdio::piped()).spawn().unwrap();
        let mut said = String::new();
        BufReader::new(holder.stdout.take().unwrap()).read_line(&mut said).unwrap();
        let beside = trampoline(&["--".as_ref(), program.as_os_str()]).output().unwrap();
        holder.stdin.take().unwrap().write_all(b"end\r\n").unwrap();
        holder.wait().unwrap();
        assert_eq!(said.trim(), "ready", "the run in the container reads the file");
        assert!(beside.status.success(), "{}", String::from_utf8_lossy(&beside.stderr));
    }

    // spec: SEC-060
    // the first use on a computer: several programs start together and each makes the profile when it is not there
    #[test]
    fn sec_060_a_profile_that_many_starts_make_at_the_same_moment_is_made_once_and_works_for_all() {
        if super::container::profile_status().is_err() {
            return; // no AppContainer here (SEC-061 says why)
        }
        let name = format!("Shale.Test.{}", std::process::id());
        let made: Vec<_> = std::thread::scope(|s| {
            let starts: Vec<_> = (0..8).map(|_| s.spawn(|| super::container::profile_sid(&name).map(|_| ()))).collect();
            starts.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is NUL-terminated; the profile is the one this test made
        unsafe { windows_sys::Win32::Security::Isolation::DeleteAppContainerProfile(wide.as_ptr()) };
        assert!(made.iter().all(Result::is_ok), "{made:?}");
    }

    // spec: SEC-061
    #[test]
    fn sec_061_windows_says_what_the_container_confines_or_why_it_is_not_there() {
        let s = sandbox::support();
        match super::container::profile_status() {
            Ok(()) => assert!(s.files && s.network && s.how.starts_with("AppContainer") && s.describe().starts_with("partly confined (AppContainer"), "{}", s.describe()),
            Err(e) => assert!(s.files && !s.network && s.describe().starts_with("partly confined (low integrity level") && s.describe().contains(&e), "{}", s.describe()),
        }
    }
}
