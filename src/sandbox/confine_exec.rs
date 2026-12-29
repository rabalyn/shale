//! The Linux counterpart of the Windows trampoline (SEC-060, SEC-B13, ADR-0055): a confined start runs `shale
//! --confine-exec -- <program> <arguments…>`, a fresh image of Shale, which makes the confinement itself and then
//! executes the program.
//!
//! Why not make the confinement in the forked child of Shale, as before: Shale is not dumpable (no core dump holds a
//! secret, SEC-019), the flag is inherited by a fork, and in a process that is not dumpable `/proc/self/{setgroups,
//! uid_map,gid_map}` belong to root, so the child could not write the id maps of its user namespace and the program ran as
//! the unmapped user 65534 (which cannot make the mount points of the hidden roots: no resolver, no name resolution).
//! Making the fork dumpable would hand a copy of the memory of Shale (its secrets) to every process of the same user for
//! as long as it is, so nothing of Shale's does: the fork only executes this image. A new program starts dumpable, holds
//! no secret (it runs before anything else of Shale: no vault, no keyring, no log, no window; `main` calls [`run`] first),
//! unshares, writes the maps, mounts the hidden roots, enforces Landlock and the filter of system calls, sets the
//! limits, and executes the program (which starts with its own dumpable flag again: `execve` resets it).
//!
//! The image is `/proc/self/exe`: the file Shale was started from, as the kernel holds it, so an update that replaces
//! that file cannot put another program in its place between the start of Shale and the confined start. The policy
//! goes in a sealed in-memory file (`memfd_create`, sealed against any change) that the child inherits as the
//! descriptor [`PAYLOAD_FD`]: no size limit as an argument or a variable has, nothing for `ps` to show, and the program
//! cannot reach it because the image reads it and closes it before it executes the program. A start that cannot be
//! confined (the id maps cannot be written, a rule is refused) ends with the exit status [`FAILED`] and a line on its
//! standard error that begins `shale: could not confine`, and the program does not run.

use super::{Budget, Policy};
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Seek};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};

/// The first argument of a confined start.
pub const FLAG: &str = "--confine-exec";
/// The second one of the probe: the image only tries the namespaces ([`super::hide::hiding_works`]).
const PROBE: &str = "--probe";
/// The descriptor that holds the policy in the image.
pub const PAYLOAD_FD: RawFd = 63;
/// The exit status of an image that could not confine the start.
pub const FAILED: i32 = 125;

/// The arguments of the image up to the program: `--confine-exec [--probe] --`.
pub fn prefix(probe: bool) -> Vec<OsString> {
    [Some(FLAG), probe.then_some(PROBE), Some("--")].into_iter().flatten().map(OsString::from).collect()
}

/// The program of Shale itself as the kernel holds it (see the module text), or the path it was started from where `/proc` is not there.
pub fn own_image() -> Option<PathBuf> {
    let held = PathBuf::from("/proc/self/exe");
    if held.exists() {
        Some(held)
    } else {
        std::env::current_exe().ok()
    }
}

/// `program` as a path: a bare name is searched in the `PATH` of this process, as `Command` does, because the image
/// that executes it has the environment of the program, which a policy may have cleaned.
pub fn resolve(program: &OsStr) -> PathBuf {
    if program.as_bytes().contains(&b'/') {
        return PathBuf::from(program);
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| PathBuf::from(program))
}

/// What the image is told about the policy: the paths as bytes, the limits, and the hidden roots when the policy gets a
/// mount namespace (found by the caller, which knows the test hook of the roots).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wire {
    read: Vec<Vec<u8>>,
    write: Vec<Vec<u8>>,
    unix_sockets: Vec<Vec<u8>>,
    network: bool,
    ports: Vec<u16>,
    cpu_secs: Option<u64>,
    file_size: Option<u64>,
    address_space: Option<u64>,
    hide: Option<Vec<Vec<u8>>>,
}

fn bytes(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    paths.iter().map(|p| p.as_os_str().as_bytes().to_vec()).collect()
}

fn paths(bytes: &[Vec<u8>]) -> Vec<PathBuf> {
    bytes.iter().map(|b| PathBuf::from(OsString::from_vec(b.clone()))).collect()
}

impl Wire {
    /// The policy `policy` with the hidden roots `hide`.
    pub fn of(policy: &Policy, hide: Option<&[PathBuf]>) -> Wire {
        Wire {
            read: bytes(&policy.read),
            write: bytes(&policy.write),
            unix_sockets: bytes(&policy.unix_sockets),
            network: policy.network,
            ports: policy.ports.clone(),
            cpu_secs: policy.budget.cpu_secs,
            file_size: policy.budget.file_size,
            address_space: policy.budget.address_space,
            hide: hide.map(bytes),
        }
    }

    /// The policy again (what the image confines itself to; its environment is the program's already).
    pub fn policy(&self) -> Policy {
        Policy {
            read: paths(&self.read),
            write: paths(&self.write),
            unix_sockets: paths(&self.unix_sockets),
            network: self.network,
            ports: self.ports.clone(),
            budget: Budget { cpu_secs: self.cpu_secs, file_size: self.file_size, address_space: self.address_space },
            ..Policy::default()
        }
    }

    /// The hidden roots, when the policy gets a mount namespace.
    pub fn hide(&self) -> Option<Vec<PathBuf>> {
        self.hide.as_deref().map(paths)
    }
}

/// `wire` in a sealed in-memory file (close-on-exec: the child makes its copy at [`PAYLOAD_FD`]).
pub fn payload(wire: &Wire) -> std::io::Result<OwnedFd> {
    use std::io::Write;
    let text = serde_json::to_vec(wire).map_err(std::io::Error::other)?;
    // SAFETY: `memfd_create` is given a NUL-terminated name and flags
    let fd = unsafe { libc::memfd_create(c"shale-confine".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `memfd_create` returned a new descriptor that nothing else owns
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    let mut file = std::fs::File::from(owned.try_clone()?);
    file.write_all(&text)?;
    file.rewind()?;
    // SAFETY: `fcntl` with `F_ADD_SEALS` takes the descriptor and the seals
    let sealed = unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, libc::F_SEAL_SEAL | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE) };
    if sealed != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(owned)
}

/// `file` on the lowest free descriptor from [`PAYLOAD_FD`] on, so that this number is taken in Shale's own process while a confined
/// program starts: the start hook puts the policy there in the forked child, and whatever else had the number would be lost to it
/// (the pipe on which the standard library hears that the start failed is made after the hook is set).
pub fn hold_payload_number(file: OwnedFd) -> std::io::Result<OwnedFd> {
    if file.as_raw_fd() == PAYLOAD_FD {
        return Ok(file);
    }
    // SAFETY: `fcntl` takes an open descriptor and integers
    let fd = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD_CLOEXEC, PAYLOAD_FD) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the system call returned a new descriptor that nothing else owns
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Whether `args` (the arguments of the process without its name) ask for a confined start.
pub fn requested(args: &[OsString]) -> bool {
    args.first().is_some_and(|a| a == FLAG)
}

/// The image: does what the arguments say and returns the exit status when it did not execute a program. Called by
/// `main` before anything else of the app.
pub fn run(args: &[OsString]) -> i32 {
    if args.get(1).is_some_and(|a| a == PROBE) {
        return i32::from(!super::hide::namespaces_work(super::hide::write_maps));
    }
    let program = args.iter().position(|a| a == "--").and_then(|at| args.get(at + 1));
    let name = program.map_or_else(|| "a program".to_string(), |p| Path::new(p).display().to_string());
    match start(args) {
        Ok(never) => match never {},
        Err(why) => {
            eprintln!("shale: could not confine {name}: {why}");
            FAILED
        }
    }
}

fn start(args: &[OsString]) -> Result<std::convert::Infallible, String> {
    let at = args.iter().position(|a| a == "--").ok_or("no program was named")?;
    let (program, rest) = args[at + 1..].split_first().ok_or("no program was named")?;
    let wire = read_payload()?;
    let policy = wire.policy();
    super::imp::confine(&policy, wire.hide().as_deref()).map_err(|e| e.to_string())?;
    set_limits(&policy.budget).map_err(|e| format!("a limit was refused: {e}"))?;
    let mut cmd = crate::program::unconfined(program, crate::program::Why::InsideTrampoline);
    cmd.args(rest);
    let e = cmd.exec();
    Err(format!("the program could not be started: {e}"))
}

/// Whether `fd` is a file that nobody can change any more (sealed against writes and shrinking, as [`payload`] makes it): a
/// descriptor that is anything else was not put there by the caller of the image, and its content is not a policy to trust
/// (SEC-060).
fn ensure_sealed(fd: std::os::fd::RawFd) -> Result<(), String> {
    // SAFETY: `fcntl` with `F_GET_SEALS` takes the descriptor only; a descriptor that is not open gives -1
    let seals = unsafe { libc::fcntl(fd, libc::F_GET_SEALS) };
    let needed = libc::F_SEAL_WRITE | libc::F_SEAL_SHRINK;
    if seals < 0 || seals & needed != needed {
        return Err("the policy is not in a sealed file".into());
    }
    Ok(())
}

/// Read the policy from [`PAYLOAD_FD`] and close it, so the program never has it.
fn read_payload() -> Result<Wire, String> {
    ensure_sealed(PAYLOAD_FD)?;
    // SAFETY: the descriptor is the one the caller put there (a sealed in-memory file); nothing else in this image owns it
    let mut file = unsafe { std::fs::File::from_raw_fd(PAYLOAD_FD) };
    let mut text = vec![];
    file.rewind().and_then(|_| file.read_to_end(&mut text)).map_err(|e| format!("the policy cannot be read: {e}"))?;
    drop(file);
    serde_json::from_slice(&text).map_err(|e| format!("the policy cannot be understood: {e}"))
}

/// The limits of the budget, and no core file whatever the budget says: a program killed at its limit (or crashing on hostile
/// input) must not leave a dump of its memory (a key, a document) in the journal's coredump store.
fn set_limits(budget: &Budget) -> std::io::Result<()> {
    let all = [(libc::RLIMIT_CPU as libc::c_int, budget.cpu_secs), (libc::RLIMIT_FSIZE as libc::c_int, budget.file_size), (libc::RLIMIT_AS as libc::c_int, budget.address_space), (libc::RLIMIT_CORE as libc::c_int, Some(0))];
    for (resource, value) in all {
        let Some(value) = value else { continue };
        let rl = libc::rlimit { rlim_cur: value as libc::rlim_t, rlim_max: value as libc::rlim_t };
        // SAFETY: `setrlimit` is given a valid resource and a struct on the stack
        if unsafe { libc::setrlimit(resource as _, &rl) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// In a test build the test program is the image: it looks at its arguments before `main` of the test harness (the process has
/// one thread then, which `unshare` of a user namespace needs, and the harness prints nothing the program's output would show).
#[cfg(test)]
#[used]
#[link_section = ".init_array"]
static TEST_IMAGE: extern "C" fn() = test_image;

#[cfg(test)]
extern "C" fn test_image() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if requested(&args) {
        std::process::exit(run(&args));
    }
}

#[cfg(test)]
#[path = "confine_exec_tests.rs"]
mod tests;
