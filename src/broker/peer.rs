//! The check of who connected (SEC-072, ADR-0065 section 5.2): the endpoint is a path socket, and a path can be found by
//! another process of the same user, so every accepted connection is asked whose it is. The kernel says the process id
//! at the other end (`SO_PEERCRED` on Linux, `LOCAL_PEERPID` on macOS); the process must be the sandbox's own process or
//! one of its descendants, found by walking the parent chain, or a process of the group the sandbox leads (the broker cannot read
//! `/proc` in its own sandbox on Linux, so the chain of a program that starts others, like `git` with its remote helper, is
//! not visible to it; `getpgid` is a system call, and no process of another session can join the group).
//!
//! Windows keeps the fallback of the ADR for now and has no broker, so this module is for Linux and macOS.

use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

/// The reason a refused peer is logged with.
pub const REFUSED: &str = "not the sandbox's process";

/// How many parents are looked at before the walk gives up (a chain of programs is a few deep).
const MAX_STEPS: usize = 64;

/// Whether the process at the other end of `stream` is process `sandbox` or below it. `Err`: the reason, to log.
pub fn check(stream: &UnixStream, sandbox: u32) -> Result<(), String> {
    match peer_pid(stream) {
        Ok(pid) if is_descendant(pid, sandbox, &parent_of) || in_group(pid, sandbox) => Ok(()),
        _ => Err(REFUSED.to_string()),
    }
}

/// Whether process `pid` is in the process group that process `sandbox` leads (`program::brokered::attach` makes the sandbox
/// its group's leader). Only a process of the same session could join such a group, and the sandbox is the only one in it.
fn in_group(pid: u32, sandbox: u32) -> bool {
    let (Ok(pid), Ok(leader)) = (libc::pid_t::try_from(pid), libc::pid_t::try_from(sandbox)) else { return false };
    // SAFETY: `getpgid` only reads the process table; an unknown process is -1
    sandbox != 0 && unsafe { libc::getpgid(pid) } == leader
}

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

/// No way to ask on another system: nothing is let in.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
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

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn parent_of(_pid: u32) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::process::{Child, Command};

    /// A child process that does nothing, ended when dropped.
    struct Sleeper(Child);

    impl Sleeper {
        fn start() -> Sleeper {
            Sleeper(Command::new("sleep").arg("600").spawn().expect("sleep starts"))
        }
    }

    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    // spec: SEC-072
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
    #[test]
    fn sec_072_a_peer_in_the_sandbox_is_let_in_and_one_outside_it_is_not() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(peer_pid(&ours).unwrap(), std::process::id(), "the kernel names this process");
        assert_eq!(check(&ours, std::process::id()), Ok(()));
        let other = Sleeper::start();
        assert_eq!(parent_of(other.0.id()), Some(std::process::id()), "the child's parent is this process");
        assert_eq!(check(&ours, other.0.id()), Err(REFUSED.to_string()), "this process is not below its own child");
        assert_eq!(check(&ours, 0), Err(REFUSED.to_string()));
    }
}
