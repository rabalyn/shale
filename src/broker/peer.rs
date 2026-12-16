//! The check of who connected (SEC-072, ADR-0065 section 5.2): the endpoint is a path socket, and a path can be found by
//! another process of the same user, so every accepted connection is asked whose it is. The kernel says the process id
//! at the other end (`SO_PEERCRED` on Linux, `LOCAL_PEERPID` on macOS); the process must be the sandbox's own process or
//! one of its descendants, found by walking the parent chain, or a process of the group the sandbox leads (the broker cannot read
//! `/proc` in its own sandbox on Linux, so the chain of a program that starts others, like `git` with its remote helper, is
//! not visible to it; `getpgid` is a system call, and no process of another session can join the group).
//!
//! Windows (#1250) asks with `SIO_AF_UNIX_GETPEERPID`, and the process must be in the sandbox's job object: the trampoline makes the
//! job under a name Shale drew at random for the run (`program/brokered.rs`), and every process the program starts is in it. The
//! broker runs at the low integrity level, which may neither see other processes in a snapshot of the process list nor open a
//! process of an AppContainer, so it cannot walk the parents there; it opens the job by its name, with the right to read it only,
//! and reads the ids of the processes in it. A name that is taken before the trampoline makes the job stops the run, so no other
//! process can make a job of that name for itself.

use super::UnixStream;
use std::io;
#[cfg(unix)]
use std::os::fd::AsRawFd;

/// The reason a refused peer is logged with.
pub const REFUSED: &str = "not the sandbox's process";

/// How many parents are looked at before the walk gives up (a chain of programs is a few deep).
#[cfg(unix)]
const MAX_STEPS: usize = 64;

/// Whether the process at the other end of `stream` belongs to the sandbox: process `sandbox` or below it (Linux, macOS), or a
/// process of the job named `job` (Windows). `Err`: the reason, to log.
pub fn check(stream: &UnixStream, sandbox: u32, job: Option<&str>) -> Result<(), String> {
    match peer_pid(stream) {
        Ok(pid) if admitted(pid, sandbox, job) => Ok(()),
        _ => Err(REFUSED.to_string()),
    }
}

#[cfg(unix)]
fn admitted(pid: u32, sandbox: u32, _job: Option<&str>) -> bool {
    is_descendant(pid, sandbox, &parent_of) || in_group(pid, sandbox)
}

#[cfg(windows)]
fn admitted(pid: u32, _sandbox: u32, job: Option<&str>) -> bool {
    job.is_some_and(|name| job_members(name).contains(&pid))
}

#[cfg(unix)]
/// Whether process `pid` is in the process group that process `sandbox` leads (`program::brokered::attach` makes the sandbox
/// its group's leader). Only a process of the same session could join such a group, and the sandbox is the only one in it.
fn in_group(pid: u32, sandbox: u32) -> bool {
    let (Ok(pid), Ok(leader)) = (libc::pid_t::try_from(pid), libc::pid_t::try_from(sandbox)) else { return false };
    // SAFETY: `getpgid` only reads the process table; an unknown process is -1
    sandbox != 0 && unsafe { libc::getpgid(pid) } == leader
}

#[cfg(unix)]
/// Whether `pid` is `root` or has `root` among its parents, within [`MAX_STEPS`] steps; `parent` says the parent of a
/// process (`None`: unknown, which ends the walk as a no).
pub fn is_descendant(pid: u32, root: u32, parent: &dyn Fn(u32) -> Option<u32>) -> bool {
    if root == 0 {
        return false;
    }
    let mut at = pid;
    for _ in 0..MAX_STEPS {
        if at == root {
            return true;
        }
        match parent(at) {
            Some(up) if up != 0 && up != at => at = up,
            _ => return false,
        }
    }
    false
}

/// The process id of the other end, as the kernel reports it.
#[cfg(target_os = "linux")]
fn peer_pid(stream: &UnixStream) -> io::Result<u32> {
    // SAFETY: a zeroed `ucred` is valid, and `getsockopt` writes at most `len` bytes into it
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = libc::socklen_t::try_from(std::mem::size_of::<libc::ucred>()).map_err(io::Error::other)?;
    // SAFETY: the descriptor is open for the whole call, the buffer and its length are those of `cred`
    if unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, std::ptr::addr_of_mut!(cred).cast(), &mut len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    u32::try_from(cred.pid).map_err(io::Error::other)
}

#[cfg(target_os = "macos")]
fn peer_pid(stream: &UnixStream) -> io::Result<u32> {
    let mut pid: libc::c_int = 0;
    let mut len = libc::socklen_t::try_from(std::mem::size_of::<libc::c_int>()).map_err(io::Error::other)?;
    // SAFETY: the descriptor is open for the whole call, the buffer and its length are those of `pid`
    if unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, std::ptr::addr_of_mut!(pid).cast(), &mut len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    u32::try_from(pid).map_err(io::Error::other)
}

#[cfg(windows)]
fn peer_pid(stream: &UnixStream) -> io::Result<u32> {
    stream.peer_pid()
}

/// The ids of the processes in the job object `name`; none when there is no such job or it cannot be read.
#[cfg(windows)]
pub fn job_members(name: &str) -> Vec<u32> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{JobObjectBasicProcessIdList, OpenJobObjectW, QueryInformationJobObject};
    /// The right to read a job: `JOB_OBJECT_QUERY` of `Win32::System::SystemServices`, a feature not built for this one value.
    const JOB_OBJECT_QUERY: u32 = 0x0004;
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name is NUL-terminated; a handle it gives is closed below
    let job = unsafe { OpenJobObjectW(JOB_OBJECT_QUERY, 0, wide.as_ptr()) };
    if job.is_null() {
        return Vec::new();
    }
    // the list is two counts of 32 bits, then the ids, each the size of a pointer; a job that has more processes than there was
    // room for is asked again with room for what the last answer counted, a few times at most
    let mut room = 64usize;
    let mut ids = Vec::new();
    for _ in 0..4 {
        let mut buf = vec![0usize; room + 1];
        let size = u32::try_from(std::mem::size_of_val(buf.as_slice())).unwrap_or(u32::MAX);
        // SAFETY: the handle is open and `buf` is writable for the size given; an answer that does not fit fills what fits
        unsafe { QueryInformationJobObject(job, JobObjectBasicProcessIdList, buf.as_mut_ptr().cast(), size, std::ptr::null_mut()) };
        let counts = buf[0].to_ne_bytes();
        let assigned = u32::from_ne_bytes([counts[0], counts[1], counts[2], counts[3]]) as usize;
        let listed = (u32::from_ne_bytes([counts[4], counts[5], counts[6], counts[7]]) as usize).min(room);
        ids = buf[1..=listed].iter().filter_map(|id| u32::try_from(*id).ok()).collect();
        if assigned <= listed {
            break;
        }
        room = assigned + 16;
    }
    // SAFETY: the handle is this function's own
    unsafe { CloseHandle(job) };
    ids
}

/// Tests: the name of a job that holds this test process, made once (the process stays in it; the job sets no limit but the one that lets a
/// child leave it), so an endpoint of the tests lets in the test's own connections on Windows as the trampoline's job does in a run.
#[cfg(all(test, windows))]
pub fn own_test_job() -> &'static str {
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let name = format!("Local\\shale-test-own-{}", crate::random::random_bytes(16).unwrap().iter().map(|b| format!("{b:02x}")).collect::<String>());
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the name is NUL-terminated; the handle is kept open for the life of the process, which keeps the job and its name
        let job = unsafe { CreateJobObjectW(std::ptr::null(), wide.as_ptr()) };
        assert!(!job.is_null(), "the test's job is made");
        // SAFETY: the struct is plain data for which all zero is "no limit"
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let size = u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap();
        // SAFETY: `info` is a live struct of the size given; the handle is open
        assert_ne!(unsafe { SetInformationJobObject(job, JobObjectExtendedLimitInformation, std::ptr::from_ref(&info).cast(), size) }, 0, "the job lets children leave");
        // SAFETY: the handle is open; the pseudo handle of this process needs no closing
        assert_ne!(unsafe { AssignProcessToJobObject(job, GetCurrentProcess()) }, 0, "the test process goes into its job");
        name
    })
}

/// No way to ask on another system: nothing is let in.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn peer_pid(_stream: &UnixStream) -> io::Result<u32> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "this system does not say who is at the other end of a socket"))
}

/// The parent of process `pid`, from `/proc/<pid>/stat`: the field after the state, which follows the command name in
/// brackets (the name may hold brackets and spaces itself, so the last `)` ends it).
#[cfg(target_os = "linux")]
pub fn parent_of(pid: u32) -> Option<u32> {
    // one line of a few hundred bytes (the command name is at most 64); /proc reports no size, so the read is capped instead
    let text = crate::fsutil::read_small_to_string(format!("/proc/{pid}/stat"), 4096)?;
    let after = &text[text.rfind(')')? + 1..];
    after.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(target_os = "macos")]
pub fn parent_of(pid: u32) -> Option<u32> {
    // SAFETY: a zeroed `proc_bsdinfo` (integers and byte arrays) is valid
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = libc::c_int::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: the buffer is a `proc_bsdinfo` of `size` bytes, which `proc_pidinfo` fills (it returns the bytes it wrote)
    let got = unsafe { libc::proc_pidinfo(libc::c_int::try_from(pid).ok()?, libc::PROC_PIDTBSDINFO, 0, std::ptr::addr_of_mut!(info).cast(), size) };
    (got == size).then_some(info.pbi_ppid)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn parent_of(_pid: u32) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::collections::HashMap;
    use std::process::{Child, Command};

    /// A child process that does nothing, ended when dropped.
    struct Sleeper(Child);

    impl Sleeper {
        fn start() -> Sleeper {
            // Windows has no `sleep`: `ping` of this computer waits a second between its 600 echoes
            #[cfg(windows)]
            let mut cmd = Command::new("ping");
            #[cfg(windows)]
            cmd.args(["-n", "600", "127.0.0.1"]).stdout(std::process::Stdio::null());
            #[cfg(unix)]
            let mut cmd = Command::new("sleep");
            #[cfg(unix)]
            cmd.arg("600");
            Sleeper(cmd.spawn().expect("the sleeper starts"))
        }
    }

    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    // spec: SEC-072
    #[cfg(unix)]
    #[test]
    fn sec_072_a_process_of_the_sandboxs_own_group_is_let_in_without_a_walk_up_the_parents() {
        use std::os::unix::process::CommandExt;
        let mut leader = Command::new("sleep");
        leader.arg("600").process_group(0);
        let leader = Sleeper(leader.spawn().expect("sleep starts"));
        let other = Sleeper::start();
        assert!(in_group(leader.0.id(), leader.0.id()), "the leader is in its own group");
        assert!(!in_group(other.0.id(), leader.0.id()), "a process of another group is not");
        assert!(!in_group(other.0.id(), 0), "process 0 leads no sandbox");
        assert!(!in_group(u32::MAX, leader.0.id()), "an unknown process is not");
    }

    // spec: SEC-072
    #[cfg(unix)]
    #[test]
    fn sec_072_the_walk_up_the_parents_finds_the_root_or_gives_up() {
        let tree: HashMap<u32, u32> = HashMap::from([(30, 20), (20, 10), (10, 1), (5, 5), (7, 0)]);
        let parent = |p: u32| tree.get(&p).copied();
        assert!(is_descendant(30, 30, &parent) && is_descendant(30, 20, &parent) && is_descendant(30, 10, &parent));
        assert!(!is_descendant(10, 30, &parent), "a parent is not below its child");
        assert!(!is_descendant(30, 99, &parent) && !is_descendant(99, 10, &parent), "unknown ends the walk");
        assert!(!is_descendant(5, 10, &parent) && !is_descendant(7, 10, &parent), "a loop or a missing parent is a no");
        assert!(!is_descendant(30, 0, &parent), "process 0 is nobody's sandbox");
        let deep = |p: u32| Some(p + 1);
        assert!(!is_descendant(1, 1000, &deep), "the walk is bounded");
        assert!(is_descendant(1, 40, &deep));
    }

    // spec: SEC-072
    #[cfg(unix)]
    #[test]
    fn sec_072_a_peer_in_the_sandbox_is_let_in_and_one_outside_it_is_not() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(peer_pid(&ours).unwrap(), std::process::id(), "the kernel names this process");
        assert_eq!(check(&ours, std::process::id(), None), Ok(()));
        let other = Sleeper::start();
        assert_eq!(parent_of(other.0.id()), Some(std::process::id()), "the child's parent is this process");
        assert_eq!(check(&ours, other.0.id(), None), Err(REFUSED.to_string()), "this process is not below its own child");
        assert_eq!(check(&ours, 0, None), Err(REFUSED.to_string()));
    }

    // spec: SEC-072
    #[cfg(windows)]
    #[test]
    fn sec_072_on_windows_a_process_of_the_sandboxs_job_is_let_in_and_one_outside_it_is_not() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
        let name = format!("Local\\shale-test-job-{}", crate::random::random_bytes(16).unwrap().iter().map(|b| format!("{b:02x}")).collect::<String>());
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the name is NUL-terminated; the handle is closed at the end
        let job = unsafe { CreateJobObjectW(std::ptr::null(), wide.as_ptr()) };
        assert!(!job.is_null(), "the job is made");
        let inside = Sleeper::start();
        let outside = Sleeper::start();
        // SAFETY: both handles are open
        assert_ne!(unsafe { AssignProcessToJobObject(job, inside.0.as_raw_handle()) }, 0, "the sleeper goes into the job");
        assert_eq!(job_members(&name), vec![inside.0.id()], "the job holds the one process put in it");
        assert!(admitted(inside.0.id(), 0, Some(&name)), "a process of the job is let in");
        assert!(!admitted(outside.0.id(), inside.0.id(), Some(&name)), "a process outside it is not, whoever its parent is");
        assert!(!admitted(inside.0.id(), 0, None), "without a job nothing is let in");
        assert!(job_members(&format!("{name}-gone")).is_empty(), "a job that is not there has no processes");
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(peer_pid(&ours).unwrap(), std::process::id(), "the system names this process");
        assert_eq!(check(&ours, std::process::id(), Some(&name)), Err(REFUSED.to_string()), "this process is not in the job, not even as the sandbox");
        drop(inside);
        // SAFETY: the handle is this test's own
        unsafe { CloseHandle(job) };
    }
}
