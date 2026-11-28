//! Running a program with the files and the network it needs and nothing more (SEC-037). The TeX programs
//! (`lualatex`, `biber`) run what a note or a template carries (Lua in a `.bib`, in a template), so they are
//! started in a sandbox that the kernel keeps: on Linux **Landlock** (kernel 5.13 or newer, `landlock_*`
//! system calls; the network rule needs 6.7): the program reads only the folders it is given (the system's,
//! the TeX installation, the template folders) and writes only in its work folder, and it cannot open a TCP
//! connection. Where the kernel has no Landlock, and on macOS and Windows, [`confine`] says so and the program
//! runs as before (SEC-037 names what is left to do there).

use std::path::PathBuf;
use std::process::Command;

/// What a confined program may do: where it may read and run programs, and where it may write.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    /// folders (or files) it may read and run programs from; one that is not there is left out
    pub read: Vec<PathBuf>,
    /// folders it may read and write in, make and remove files in; or files it may read and write (`/dev/null`)
    pub write: Vec<PathBuf>,
}

/// Make `cmd` start inside the sandbox of `policy`. The rules are set up here, in the program that starts it, and
/// kept by the kernel from the program's first instruction on; the program cannot take them off again. Whether it
/// was done: `false` where this system cannot confine a program (the program then runs as it is).
pub fn confine(cmd: &mut Command, policy: &Policy) -> bool {
    imp::confine(cmd, policy)
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Policy;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    const SYS_CREATE_RULESET: libc::c_long = 444;
    const SYS_ADD_RULE: libc::c_long = 445;
    const SYS_RESTRICT_SELF: libc::c_long = 446;
    const CREATE_RULESET_VERSION: u32 = 1;
    const RULE_PATH_BENEATH: u32 = 1;

    const EXECUTE: u64 = 1 << 0;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    /// REMOVE_DIR, REMOVE_FILE, MAKE_CHAR, MAKE_DIR, MAKE_REG, MAKE_SOCK, MAKE_FIFO, MAKE_BLOCK, MAKE_SYM
    const MAKE_AND_REMOVE: u64 = 0b1_1111_1111 << 4;
    const REFER: u64 = 1 << 13;
    const TRUNCATE: u64 = 1 << 14;
    const CONNECT_TCP: u64 = 1 << 1;
    const BIND_TCP: u64 = 1 << 0;

    #[repr(C)]
    struct RulesetAttr {
        handled_access_fs: u64,
        handled_access_net: u64,
    }

    #[repr(C, packed)]
    struct PathBeneath {
        allowed_access: u64,
        parent_fd: i32,
    }

    /// The version of Landlock the kernel has, 0 when it has none (the system call is not there, or the module is off).
    pub fn abi() -> i32 {
        // SAFETY: a system call with no pointer argument (`attr` is null, as the version query needs)
        let v = unsafe { libc::syscall(SYS_CREATE_RULESET, std::ptr::null::<RulesetAttr>(), 0usize, CREATE_RULESET_VERSION) };
        i32::try_from(v).unwrap_or(0).max(0)
    }

    /// What the ruleset takes away unless a rule gives it back, for this version of the kernel.
    fn handled_fs(abi: i32) -> u64 {
        let mut all = EXECUTE | WRITE_FILE | READ_FILE | READ_DIR | MAKE_AND_REMOVE;
        if abi >= 2 {
            all |= REFER;
        }
        if abi >= 3 {
            all |= TRUNCATE;
        }
        all
    }

    fn add_rule(ruleset: RawFd, path: &Path, access: u64) {
        let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return };
        // SAFETY: `name` is a NUL-terminated path; `O_PATH` opens the place itself, nothing is read from it
        let fd = unsafe { libc::open(name.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
        if fd < 0 {
            return;
        }
        // SAFETY: `open` returned a new descriptor that nothing else owns
        let file = unsafe { OwnedFd::from_raw_fd(fd) };
        let is_dir = std::fs::metadata(path).is_ok_and(|m| m.is_dir());
        // a file takes no right that is about folders
        let access = if is_dir { access } else { access & (EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE) };
        if access == 0 {
            return;
        }
        let rule = PathBeneath { allowed_access: access, parent_fd: file.as_raw_fd() };
        // SAFETY: `rule` is a valid `landlock_path_beneath_attr` for the call, and the file it names stays open until it returns
        unsafe { libc::syscall(SYS_ADD_RULE, ruleset, RULE_PATH_BENEATH, &rule as *const PathBeneath, 0u32) };
    }

    pub fn confine(cmd: &mut Command, policy: &Policy) -> bool {
        let abi = abi();
        if abi < 1 {
            return false;
        }
        let all = handled_fs(abi);
        // the network rule (a TCP connection or a listening port) is there from version 4 on
        let net = if abi >= 4 { CONNECT_TCP | BIND_TCP } else { 0 };
        let attr = RulesetAttr { handled_access_fs: all, handled_access_net: net };
        let size = if abi >= 4 { std::mem::size_of::<RulesetAttr>() } else { 8 };
        // SAFETY: `attr` is a valid `landlock_ruleset_attr` of `size` bytes (the first 8 for a kernel before version 4)
        let fd = unsafe { libc::syscall(SYS_CREATE_RULESET, &attr as *const RulesetAttr, size, 0u32) };
        let Ok(fd) = RawFd::try_from(fd) else { return false };
        if fd < 0 {
            return false;
        }
        // SAFETY: the system call returned a new file descriptor that nothing else owns
        let ruleset = unsafe { OwnedFd::from_raw_fd(fd) };
        for p in &policy.read {
            add_rule(ruleset.as_raw_fd(), p, EXECUTE | READ_FILE | READ_DIR);
        }
        for p in &policy.write {
            add_rule(ruleset.as_raw_fd(), p, all);
        }
        // SAFETY: only system calls run between the fork and the exec (no allocation, no lock); the descriptor is kept open by the closure
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 || libc::syscall(SYS_RESTRICT_SELF, ruleset.as_raw_fd(), 0u32) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        true
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::Policy;
    use std::process::Command;

    pub fn confine(_: &mut Command, policy: &Policy) -> bool {
        tracing::debug!(read = policy.read.len(), write = policy.write.len(), "this system has no sandbox for the programs of a compile");
        false
    }
}

/// Whether the kernel has Landlock (tests that need it skip with a printed note without).
#[cfg(all(test, target_os = "linux"))]
pub fn available() -> bool {
    imp::abi() >= 1
}

/// Whether the kernel can stop a TCP connection (Landlock version 4, Linux 6.7).
#[cfg(all(test, target_os = "linux"))]
pub fn can_stop_network() -> bool {
    imp::abi() >= 4
}
