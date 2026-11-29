//! Running a program with the files and the network it needs and nothing more (SEC-037). Meant for every external
//! program Shale starts on outside data (the caller computes the [`Policy`]; nothing here knows TeX). The TeX programs
//! (`lualatex`, `biber`) run what a note or a template carries (Lua in a `.bib`, in a template), so they are
//! started in a sandbox that the kernel keeps: on Linux **Landlock** (kernel 5.13 or newer, `landlock_*`
//! system calls; the network rule needs 6.7): the program reads only the folders it is given (the system's,
//! the TeX installation, the template folders) and writes only in its work folder, and it cannot open a TCP
//! connection; it also gets a network namespace of its own where the system allows one, which closes what
//! Landlock leaves open (UDP, abstract sockets). On macOS the program runs under `sandbox-exec` with a profile
//! built from the same policy. Where the system cannot confine (a kernel without Landlock, no `sandbox-exec`,
//! Windows), [`confine`] says so and the program runs as before; the caller tells the user (SEC-037).

use std::path::PathBuf;
use std::process::Command;

/// What a confined program may do: where it may read and run programs, and where it may write.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    /// folders (or files) it may read and run programs from; one that is not there is left out
    pub read: Vec<PathBuf>,
    /// folders it may read and write in, make and remove files in; or files it may read and write (`/dev/null`)
    pub write: Vec<PathBuf>,
    /// whether it may use the network; off (denied) by default
    pub network: bool,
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

    /// Write `text` into the file `path` (a NUL-terminated name) with system calls only.
    fn write_proc(path: &[u8], text: &[u8]) {
        // SAFETY: `path` ends with NUL; `text` is valid for its length; the descriptor is closed again
        unsafe {
            let fd = libc::open(path.as_ptr().cast(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd >= 0 {
                libc::write(fd, text.as_ptr().cast(), text.len());
                libc::close(fd);
            }
        }
    }

    /// Give the process a network of its own that has nothing in it: a new user namespace (which an ordinary user may
    /// make where the system allows it) with a new network namespace in it. Landlock stops TCP only (6.7 or newer),
    /// not UDP and not abstract unix sockets; in an empty network namespace the loopback is down and no interface
    /// exists, so nothing is reachable. A system that does not allow it leaves the process as it is (the other rules
    /// still apply). Only system calls: runs between the fork and the exec.
    fn private_network(uid_map: &[u8], gid_map: &[u8]) {
        // SAFETY: `unshare` takes flags only
        if unsafe { libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) } != 0 {
            return;
        }
        // the program keeps its own user and group (no root inside); the group map needs `setgroups` off first
        write_proc(b"/proc/self/setgroups\0", b"deny");
        write_proc(b"/proc/self/uid_map\0", uid_map);
        write_proc(b"/proc/self/gid_map\0", gid_map);
    }

    pub fn confine(cmd: &mut Command, policy: &Policy) -> bool {
        let abi = abi();
        if abi < 1 {
            return false;
        }
        let all = handled_fs(abi);
        // the network rule (a TCP connection or a listening port) is there from version 4 on
        let net = if abi >= 4 && !policy.network { CONNECT_TCP | BIND_TCP } else { 0 };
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
        // the maps that keep the user and group the same inside a new user namespace (built here: no allocation after the fork)
        let network = policy.network;
        let (uid, gid) = (unsafe { libc::getuid() }, unsafe { libc::getgid() });
        let (uid_map, gid_map) = (format!("{uid} {uid} 1\n").into_bytes(), format!("{gid} {gid} 1\n").into_bytes());
        // SAFETY: only system calls run between the fork and the exec (no allocation, no lock); the descriptor is kept open by the closure
        unsafe {
            cmd.pre_exec(move || {
                if !network {
                    private_network(&uid_map, &gid_map);
                }
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 || libc::syscall(SYS_RESTRICT_SELF, ruleset.as_raw_fd(), 0u32) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        true
    }
}

/// The profile of the macOS sandbox (`sandbox-exec -p`, SBPL), made from a policy. Pure text, so it is built and
/// tested on every system; only macOS runs it.
#[cfg(any(target_os = "macos", test))]
pub mod sbpl {
    use super::Policy;
    use std::path::Path;

    /// `path` as a string literal of the profile: in quotes, with `"` and `\` escaped. `None` for a path that cannot be
    /// written safely (a control character, a name that is not text).
    pub fn literal(path: &Path) -> Option<String> {
        let text = path.to_str()?;
        if text.chars().any(char::is_control) {
            return None;
        }
        Some(format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")))
    }

    /// The profile for `policy`: everything is denied except running programs, reading the policy's read folders and its
    /// write folders, writing in the write folders, and looking at files (their names and sizes,
    /// which finding a path needs). No network (not even a unix socket) unless the policy has it.
    pub fn profile(policy: &Policy) -> Option<String> {
        let subpaths = |paths: &mut dyn Iterator<Item = &Path>| -> Option<String> {
            let mut out = String::new();
            for p in paths {
                out.push_str(&format!(" (subpath {})", literal(p)?));
            }
            Some(out)
        };
        let readable = subpaths(&mut policy.read.iter().chain(&policy.write).map(|p| p.as_path()))?;
        let writable = subpaths(&mut policy.write.iter().map(|p| p.as_path()))?;
        let mut text = String::from("(version 1)\n(deny default)\n");
        text.push_str("(allow process-exec)\n(allow process-fork)\n(allow signal (target self))\n(allow sysctl-read)\n(allow mach-lookup)\n(allow file-read-metadata)\n");
        text.push_str(&format!("(allow file-read*{readable})\n"));
        if !policy.write.is_empty() {
            text.push_str(&format!("(allow file-write*{writable})\n"));
        }
        if policy.network {
            text.push_str("(allow network*)\n");
        }
        Some(text)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{sbpl, Policy};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

    /// The path as the sandbox sees it (it matches the real path, with links followed: `/var` is `/private/var`), and
    /// the path as given.
    fn both(p: &Path) -> Vec<PathBuf> {
        let mut v = vec![p.to_path_buf()];
        if let Ok(real) = std::fs::canonicalize(p) {
            if real != p {
                v.push(real);
            }
        }
        v
    }

    /// Run the program of `cmd` under `sandbox-exec` with a profile made from `policy`: the command becomes
    /// `sandbox-exec -p <profile> <program> <args>` with the same folder and environment.
    pub fn confine(cmd: &mut Command, policy: &Policy) -> bool {
        if !Path::new(SANDBOX_EXEC).is_file() {
            return false;
        }
        let real = Policy { read: policy.read.iter().flat_map(|p| both(p)).collect(), write: policy.write.iter().flat_map(|p| both(p)).collect(), network: policy.network };
        let Some(profile) = sbpl::profile(&real) else {
            tracing::debug!("a path of the policy cannot be written in the sandbox profile: the program runs unconfined");
            return false;
        };
        let mut wrapped = Command::new(SANDBOX_EXEC);
        wrapped.arg("-p").arg(profile).arg(cmd.get_program()).args(cmd.get_args());
        for (key, value) in cmd.get_envs() {
            match value {
                Some(v) => wrapped.env(key, v),
                None => wrapped.env_remove(key),
            };
        }
        if let Some(dir) = cmd.get_current_dir() {
            wrapped.current_dir(dir);
        }
        *cmd = wrapped;
        true
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod imp {
    use super::Policy;
    use std::process::Command;

    /// Windows: no sandbox yet (a restricted token with a low integrity level needs the work folder labelled and a
    /// start through `CreateProcessAsUser`, which `std::process::Command` cannot do; SEC-037 has the plan).
    pub fn confine(_: &mut Command, policy: &Policy) -> bool {
        tracing::debug!(read = policy.read.len(), write = policy.write.len(), network = policy.network, "this system has no sandbox for the programs of a compile");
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
