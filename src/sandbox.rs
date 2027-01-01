//! Running a program with the files and the network it needs and nothing more (SEC-037, SEC-060). Every external
//! program Shale starts on outside data is started through [`crate::program::confined`] with a [`Policy`] (the
//! caller computes it; nothing here knows TeX). The TeX programs (`lualatex`, `biber`) run what a note or a template
//! carries (Lua in a `.bib`, in a template), so they are started in a sandbox that the kernel keeps: on Linux
//! **Landlock** (kernel 5.13 or newer, `landlock_*` system calls; the network rule needs 6.7, a port rule too, the
//! scope of abstract sockets and signals 6.12): the program reads only the folders it is given (the system's, the TeX
//! installation, the template folders) and writes only in its work folder, and it cannot open a TCP connection (or
//! only to the ports of the policy); it also gets a network namespace of its own where the system allows one, which
//! closes what Landlock leaves open (UDP). On macOS the program runs under `sandbox-exec` with a profile built from
//! the same policy. Where the system cannot confine (a kernel without Landlock, no `sandbox-exec`, no AppContainer),
//! [`support`] says so and the program runs as before; the person is told (SEC-037, SEC-061). On Windows Shale starts
//! itself again as a trampoline that starts the program in an AppContainer of Shale's own (reads, writes and the
//! network confined) or, for a program that cannot run in one, at the low integrity level (writes outside the
//! policy's folders are refused; reads and the network are not confined); see ADR-0055 "AppContainer (SEC-B14)".

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(any(windows, test))]
pub mod appcontainer;
#[cfg(target_os = "linux")]
pub mod confine_exec;
#[cfg(windows)]
pub mod container;
pub mod curl;
#[cfg(windows)]
mod dacl;
#[cfg(target_os = "linux")]
pub(crate) mod hide;
pub mod notice;
#[cfg(unix)]
mod overlay;
pub mod policies;
#[cfg(windows)]
mod run_copies;
#[cfg(target_os = "linux")]
mod seccomp;
#[cfg(any(windows, test))]
pub mod trampoline;
#[cfg(windows)]
pub mod windows;

/// What a confined program may do: where it may read and run programs, where it may write, whether and where it may
/// use the network, how much it may use up, and what it inherits from Shale's environment.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    /// folders (or files) it may read and run programs from; one that is not there is left out
    pub read: Vec<PathBuf>,
    /// folders it may read and write in, make and remove files in; or files it may read and write (`/dev/null`)
    pub write: Vec<PathBuf>,
    /// whether it may use the network; off (denied) by default
    pub network: bool,
    /// when the network is allowed: the TCP ports it may connect to (Landlock version 4 or newer, the macOS profile);
    /// empty means any port
    pub ports: Vec<u16>,
    /// the unix sockets it may connect to (SEC-060, SEC-B13 I-14): socket files, or folders that hold them. Empty (the
    /// default) means none: Landlock does not stop a connection to a socket with a path (the session's D-Bus, the
    /// agents), so on Linux a seccomp filter refuses `socket(AF_UNIX)` and `io_uring_setup`. A policy names a socket only
    /// for a program that talks to a daemon of the person; then the places that hold the desktop's sockets (`/run`,
    /// `/tmp`, the home) are hidden from it, and only what its policy names, and these sockets, are bound back (the
    /// `hide` module); where the system has no namespaces for that, [`support`] says so. A name that is not there is left out
    pub unix_sockets: Vec<PathBuf>,
    /// the socket of the run's connection broker (SEC-067, SEC-071), which `policies::broker::through` also puts in `unix_sockets`. Only
    /// the Windows AppContainer reads it: there the program gets the right to connect to this one socket file and runs in the
    /// container with no network capability, where any other socket keeps it at the low integrity level (#1250)
    pub broker_endpoint: Option<PathBuf>,
    /// the socket file of Shale's askpass channel for a git that may ask for a login (SEC-122); it is in `unix_sockets` too. As for the
    /// broker's endpoint, only the Windows AppContainer reads it
    pub askpass_endpoint: Option<PathBuf>,
    /// the unix sockets (or the folders below which) it may also make and listen on, besides connecting to them: the agent
    /// that GnuPG starts in the sandbox of one `gpg` run (a throw-away home, or a person's home that has no agent yet) binds
    /// its sockets there and accepts on them. Only the macOS profile needs it named (`network-bind`, `network-inbound`; Linux
    /// keeps the folders by Landlock and the seccomp filter lets the agent make its socket); empty for every other program
    #[cfg(any(target_os = "macos", test))]
    pub listen_sockets: Vec<PathBuf>,
    /// write folders that the program may write in but never remove or rename (EXT-482): a helper could else put a link in the
    /// place of its exchange folder. Only the macOS profile needs them named; on Linux Landlock gives no right in the folder above
    #[cfg(any(target_os = "macos", test))]
    pub pinned: Vec<PathBuf>,
    /// how much of the computer it may use up (Unix; no limit by default)
    pub budget: Budget,
    /// which of Shale's environment variables it gets
    pub env: Env,
    /// it uses the desktop (the screen recorder's ffmpeg captures it). Windows cannot give that to an AppContainer, so
    /// such a program stays at the low integrity level there (ADR-0055, SEC-B14); no other system has a use for it
    pub desktop: bool,
    /// where the network connection goes, from the address the request is pinned to and never from the URL text
    /// (SEC-060, SEC-B14): only the Windows AppContainer reads it, to choose between the capabilities `internetClient`
    /// and `privateNetworkClientServer` or the low integrity level; Linux and macOS ignore it (their confinement
    /// names ports, not networks)
    pub target: Target,
    /// read folders outside the temporary folder that Shale itself names for this one run (SEC-121): the object folder of the vault's
    /// repository, for the git of a transfer. The Windows AppContainer gets a read permission on such a folder until the run ends
    /// (`appcontainer::lent_refusal`); the other systems grant it through `read`, where it is too
    pub lent: Vec<PathBuf>,
    /// write folders (they are also in `write`) that Shale made for this program and that keep a permission of the Windows
    /// AppContainer's SID for good, instead of getting a label or a permission that comes off when the run ends (EXT-068):
    /// the data folder of an extension, `<data>/shale/addons/<id>`, exactly (`appcontainer::kept_refusal`). Only Windows
    /// reads it; Linux and macOS keep the folder through `write` like any other
    pub kept: Vec<PathBuf>,
    /// the macOS profile is the narrow one of an extension helper (EXT-079): `mach-lookup` only for the services of
    /// [`sbpl::HELPER_MACH_SERVICES`], and the network outbound only (with the resolver's socket [`sbpl::MDNS_SOCKET`]), never
    /// listening. Off for every other program, whose profile allows every Mach service as before.
    /// Only the macOS profile reads it
    #[cfg(any(target_os = "macos", test))]
    pub macos_helper: bool,
    /// the helper checks TLS certificates itself with the system's verifier (Security.framework, through `rustls-platform-verifier`): the
    /// narrow profile of [`Policy::macos_helper`] also names the trust services of [`sbpl::HELPER_TLS_MACH_SERVICES`] (EXT-079). Only the
    /// Matrix helper has it (its client does its own TLS through the broker, EXT-173); only the macOS profile reads it
    #[cfg(any(target_os = "macos", test))]
    pub macos_tls: bool,
}

/// What kind of address a connection of a policy with a network goes to (SEC-060, ADR-0055 "AppContainer (SEC-B14)").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    /// the public internet, or not known (the default): the `internetClient` capability
    #[default]
    Public,
    /// a server of the local network (RFC 1918, shared 100.64.0.0/10, link-local, unique local): `privateNetworkClientServer`
    Private,
    /// this computer (127.0.0.0/8, `::1`; `0.0.0.0` and `::` are refused, SEC-073): an AppContainer cannot connect to it without a loopback exemption that needs administrator rights
    Loopback,
}

/// The limits of one run, set with `setrlimit` before the program starts (Unix). `None` leaves a limit as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
    /// CPU seconds (`RLIMIT_CPU`); the program is killed when it uses more
    pub cpu_secs: Option<u64>,
    /// the biggest file it may write, in bytes (`RLIMIT_FSIZE`)
    pub file_size: Option<u64>,
    /// the memory it may map, in bytes (`RLIMIT_AS`; macOS does not enforce it)
    pub address_space: Option<u64>,
}

/// The environment a program starts with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Env {
    /// all of Shale's variables (what `Command` does)
    #[default]
    Inherit,
    /// none, but the named ones, copied from Shale's environment when it has them
    Clean(Vec<OsString>),
}

/// What this system can do for a [`Policy`] (SEC-061): shown to the person, with the reason when it cannot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Support {
    /// folders and files can be kept: a program reads and writes only what its policy names
    pub files: bool,
    /// the network can be refused
    pub network: bool,
    /// what does it, in a few words ("Landlock ABI 7, network namespace")
    pub how: String,
    /// what is lacking when it is not all there
    pub missing: Option<String>,
}

impl Support {
    /// One line for Settings → Help and the notice: "confined (…)", "partly confined (…)" or "not confined (…)".
    pub fn describe(&self) -> String {
        match (self.files, self.network, self.missing.as_deref()) {
            (true, true, None) => format!("confined ({})", self.how),
            (false, false, why) => format!("not confined ({})", why.unwrap_or("no reason given")),
            (_, _, why) => format!("partly confined ({}; {})", self.how, why.unwrap_or("no reason given")),
        }
    }
}

/// The files below `dir` that a run cannot read although its policy names `dir`: on Windows the ones that have a name outside `dir` too
/// (hard links), which get no permission because it would count for the other name as well. The other systems go by the path: none.
#[cfg(windows)]
pub fn unreadable_below(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    dacl::shared_outside(dir)
}

/// See the Windows one.
#[cfg(not(windows))]
pub fn unreadable_below(_: &Path) -> std::io::Result<Vec<PathBuf>> {
    Ok(vec![])
}

/// What this system can do (SEC-061). Looked at once per run of Shale.
pub fn support() -> Support {
    static SUPPORT: std::sync::OnceLock<Support> = std::sync::OnceLock::new();
    SUPPORT.get_or_init(|| with_tex_exception(imp::support(), cfg!(windows))).clone()
}

/// What the support line says on Windows (SEC-061, SEC-106): the programs there that keep a network of their own.
pub const TEX_EXCEPTION: &str = "on Windows the TeX installer's tools connect by themselves";

/// `support` with that exception named, when the system is Windows (`windows`).
pub fn with_tex_exception(mut support: Support, windows: bool) -> Support {
    if windows {
        support.how = format!("{}; {TEX_EXCEPTION}", support.how);
    }
    support
}

/// How a program is started: the program and its first arguments (on macOS `sandbox-exec -p <profile> <program>`,
/// elsewhere the program as it is), and whether that already is the confinement.
pub struct Launch {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub wrapped: bool,
}

/// What the notice says when `policy` could not be confined: on Windows the reason of the start, else what the system can do.
pub fn unconfined_reason(policy: &Policy) -> String {
    #[cfg(windows)]
    if let Some(why) = imp::unconfined_reason(policy) {
        return why;
    }
    #[cfg(not(windows))]
    let _ = policy;
    support().describe()
}

/// What is lacking where a program that may use unix sockets cannot get a mount namespace that hides the desktop's.
pub const HIDING_MISSING: &str = "unix sockets of the desktop are reachable: user namespaces are off";

/// Whether `policy` lets a program use unix sockets on a system that cannot hide the desktop's from it (SEC-B13 I-14): the
/// files and the network are still kept, the unix sockets of the person are not. [`crate::program::confined`] raises the notice for it.
pub fn sockets_reachable(policy: &Policy) -> bool {
    #[cfg(target_os = "linux")]
    return hide::hiding_of(policy) == hide::Hiding::Open;
    #[cfg(not(target_os = "linux"))]
    {
        let _ = policy;
        false
    }
}

/// Why the start of `program` under `policy` is refused, in words for the person, or `None` (SEC-061). Only macOS refuses a start: where
/// its sandbox is there and the profile cannot be written, [`launch`] gives a start that the sandbox denies.
pub fn refused_start(program: &OsStr, policy: &Policy) -> Option<String> {
    #[cfg(target_os = "macos")]
    return imp::refused_start(program, policy);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (program, policy);
        None
    }
}

/// How `program` is started under `policy`. [`crate::program::confined`] makes the command from it.
pub fn launch(program: &OsStr, policy: &Policy) -> Launch {
    imp::launch(program, policy)
}

/// Set up `cmd` (made from [`launch`]) for `policy`: the rules the kernel keeps from the program's first instruction
/// on (the program cannot take them off again), the limits of the budget and the environment. Returns whether the
/// program is confined to its files: `false` where this system cannot (the program then runs as it is, and
/// [`crate::program::confined`] raises the notice of SEC-061).
pub fn arm(cmd: &mut Command, policy: &Policy, wrapped: bool) -> bool {
    debug_assert!(policy.kept.iter().all(|k| policy.write.contains(k)), "a kept folder is a write folder too");
    if let Env::Clean(keep) = &policy.env {
        cmd.env_clear();
        for name in keep {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        // what Windows needs of any program to start (sockets and DLL lookups fail without the system folder), whatever the policy keeps
        #[cfg(windows)]
        for name in ["SystemRoot", "windir"] {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
    }
    // on Linux the image that executes the program sets them right before (its own address space is not to be limited)
    #[cfg(all(unix, not(target_os = "linux")))]
    limit(cmd, &policy.budget);
    #[cfg(target_os = "linux")]
    if !wrapped {
        limit(cmd, &policy.budget);
    }
    imp::arm(cmd, policy, wrapped)
}

/// The limits of `budget`, set between the fork and the exec (system calls only; the values are made before).
#[cfg(unix)]
fn limit(cmd: &mut Command, budget: &Budget) {
    use std::os::unix::process::CommandExt;
    // no core file, whatever the budget says: a program killed at its limit (or crashing on hostile input) must not leave a dump of
    // its memory (a key, a document) in the journal's coredump store. `PR_SET_DUMPABLE` would not add to it: `execve` resets it,
    // and clearing it before the user namespace's id maps are written would make that write fail.
    let all = [(libc::RLIMIT_CPU as libc::c_int, budget.cpu_secs), (libc::RLIMIT_FSIZE as libc::c_int, budget.file_size), (libc::RLIMIT_AS as libc::c_int, budget.address_space), (libc::RLIMIT_CORE as libc::c_int, Some(0))];
    let limits: Vec<(libc::c_int, u64)> = all.into_iter().filter_map(|(r, v)| v.map(|v| (r, v))).collect();
    // SAFETY: only `setrlimit` runs between the fork and the exec (no allocation, no lock); `limits` is moved into the closure
    unsafe {
        cmd.pre_exec(move || {
            for &(resource, value) in &limits {
                let rl = libc::rlimit { rlim_cur: value as libc::rlim_t, rlim_max: value as libc::rlim_t };
                // macOS has no working `RLIMIT_AS`: the limit that cannot be set is left
                if libc::setrlimit(resource as _, &rl) != 0 && !(cfg!(target_os = "macos") && resource == libc::RLIMIT_AS as libc::c_int) {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{Launch, Policy, Support};
    use std::ffi::OsStr;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    const SYS_CREATE_RULESET: libc::c_long = 444;
    const SYS_ADD_RULE: libc::c_long = 445;
    const SYS_RESTRICT_SELF: libc::c_long = 446;
    const CREATE_RULESET_VERSION: u32 = 1;
    const RULE_PATH_BENEATH: u32 = 1;
    const RULE_NET_PORT: u32 = 2;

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
    /// no connection to an abstract unix socket of a process outside the sandbox, no signal to one (version 6)
    const SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1 << 0;
    const SCOPE_SIGNAL: u64 = 1 << 1;

    #[repr(C)]
    struct RulesetAttr {
        handled_access_fs: u64,
        handled_access_net: u64,
        scoped: u64,
    }

    #[repr(C, packed)]
    struct PathBeneath {
        allowed_access: u64,
        parent_fd: i32,
    }

    #[repr(C)]
    struct NetPort {
        allowed_access: u64,
        port: u64,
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

    fn add_port(ruleset: RawFd, port: u16) {
        let rule = NetPort { allowed_access: CONNECT_TCP, port: u64::from(port) };
        // SAFETY: `rule` is a valid `landlock_net_port_attr` for the call
        unsafe { libc::syscall(SYS_ADD_RULE, ruleset, RULE_NET_PORT, &rule as *const NetPort, 0u32) };
    }

    /// Give the process a network of its own that has nothing in it: a new user namespace (which an ordinary user may
    /// make where the system allows it) with a new network namespace in it. Landlock stops TCP only (6.7 or newer),
    /// not UDP; in an empty network namespace the loopback is down and no interface
    /// exists, so nothing is reachable. A system that does not allow it leaves the process as it is (the other rules
    /// still apply). A namespace whose id maps cannot be written is an error, not a program that runs as an unmapped user
    /// (SEC-060). Runs in the image that executes the program (`confine_exec`).
    fn private_network(uid_map: &[u8], gid_map: &[u8]) -> std::io::Result<()> {
        // SAFETY: `unshare` takes flags only
        if unsafe { libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) } != 0 {
            return Ok(());
        }
        // the program keeps its own user and group (no root inside)
        if super::hide::write_maps(uid_map, gid_map) {
            Ok(())
        } else {
            Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the id maps of the user namespace cannot be written"))
        }
    }

    /// Whether an ordinary user may make a network namespace here: tried once in a child that does nothing else.
    fn network_namespace_works() -> bool {
        // SAFETY: the child only calls `unshare` and `_exit` (both safe after a fork in a program with threads); the parent waits for it
        unsafe {
            let pid = libc::fork();
            if pid < 0 {
                return false;
            }
            if pid == 0 {
                libc::_exit(i32::from(libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) != 0));
            }
            let mut status = 0;
            libc::waitpid(pid, &mut status, 0) == pid && libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0
        }
    }

    pub fn support() -> Support {
        let abi = abi();
        if abi < 1 {
            return Support { files: false, network: false, how: "none".into(), missing: Some("this kernel has no Landlock (Linux 5.13 or newer has it)".into()) };
        }
        support_of(abi, network_namespace_works(), super::hide::hiding_works(), super::seccomp::filter().is_some())
    }

    /// What the system can do, from what was found out about it (pure, so the texts are tested without the kernel).
    pub fn support_of(abi: i32, namespace: bool, hiding: bool, seccomp: bool) -> Support {
        let mut how = format!("Landlock ABI {abi}");
        if namespace {
            how.push_str(", network namespace");
        }
        if abi >= 6 {
            how.push_str(", abstract sockets and signals scoped");
        }
        if seccomp {
            how.push_str(", unix sockets refused");
        }
        if hiding {
            how.push_str(", the desktop's sockets hidden");
        }
        let network = abi >= 4 || namespace;
        let mut missing: Vec<&str> = vec![];
        if !network {
            missing.push("the network is not stopped: it needs Linux 6.7 (Landlock ABI 4) or a network namespace for an ordinary user");
        } else if abi < 4 {
            missing.push("a network connection is stopped by a namespace only, and a port cannot be allowed alone (Linux 6.7, Landlock ABI 4)");
        }
        if !hiding {
            missing.push(super::HIDING_MISSING);
        }
        Support { files: true, network, how, missing: (!missing.is_empty()).then(|| missing.join("; ")) }
    }

    /// How the program is started: by Shale itself again (SEC-060, [`super::confine_exec`]). The forked child of Shale only
    /// executes a fresh image of Shale, which holds no secret and is dumpable like any new program, so it can write the id
    /// maps of its user namespace (a process that is not dumpable cannot: `/proc/self/uid_map` belongs to root then, and the
    /// program would run as the unmapped user). That image makes the namespaces, the hidden roots, Landlock and the
    /// filter, and executes the program. A kernel without Landlock starts the program as it is.
    pub fn launch(program: &OsStr, _: &Policy) -> Launch {
        let plain = || Launch { program: program.to_os_string(), args: vec![], wrapped: false };
        if abi() < 1 {
            return plain();
        }
        let Some(exe) = super::confine_exec::own_image() else {
            tracing::debug!("the program of Shale itself cannot be found: the program runs unconfined");
            return plain();
        };
        let mut args = super::confine_exec::prefix(false);
        args.push(super::confine_exec::resolve(program).into_os_string());
        Launch { program: exe.into_os_string(), args, wrapped: true }
    }

    /// Give the image the policy: a sealed in-memory file, which the child inherits as a descriptor of a fixed number (the
    /// program that is started later cannot reach it: the image reads it and closes it before anything else).
    pub fn arm(cmd: &mut Command, policy: &Policy, wrapped: bool) -> bool {
        if !wrapped {
            return false;
        }
        let hide = (super::hide::hiding_of(policy) == super::hide::Hiding::Hidden).then(super::hide::hidden_roots);
        let wire = super::confine_exec::Wire::of(policy, hide.as_deref());
        let file = super::confine_exec::payload(&wire).and_then(super::confine_exec::hold_payload_number);
        // a program that cannot be executed (no such file, no right to) is refused by the start itself, with the error of the
        // system, as it was when the program was started directly: the image would only report it as a failed confinement
        let program = cmd.get_args().skip_while(|a| *a != "--").nth(1).and_then(|p| std::ffi::CString::new(p.as_bytes()).ok());
        // SAFETY: only `access`, `dup2`, `fcntl` and `close` run between the fork and the exec (no allocation, no lock); the descriptor and the name are moved into the closure
        unsafe {
            cmd.pre_exec(move || {
                if let Some(program) = &program {
                    if libc::access(program.as_ptr(), libc::X_OK) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                let fd = match &file {
                    Ok(fd) => fd.as_raw_fd(),
                    Err(e) => return Err(std::io::Error::from_raw_os_error(e.raw_os_error().unwrap_or(libc::EIO))),
                };
                let target = super::confine_exec::PAYLOAD_FD;
                // `dup2` clears the close-on-exec flag of the new descriptor; onto itself it does nothing, so the flag is cleared by hand
                let ok = if fd == target { libc::fcntl(fd, libc::F_SETFD, 0) == 0 } else { libc::dup2(fd, target) == target };
                if ok {
                    Ok(())
                } else {
                    Err(std::io::Error::last_os_error())
                }
            });
        }
        true
    }

    /// The confinement of the process that is about to execute the program, in the order of SEC-060: Landlock's ruleset
    /// is made first (its rules are tied to inodes, so they hold in the namespace too), then the namespaces with their id
    /// maps and the hidden roots, then the rules are enforced, and last the filter of system calls. An error means the
    /// program must not run. `hide` is the list of hidden roots when the policy gets a mount namespace.
    pub fn confine(policy: &Policy, hide: Option<&[PathBuf]>) -> std::io::Result<()> {
        let abi = abi();
        if abi < 1 {
            return Err(std::io::Error::from_raw_os_error(libc::ENOSYS));
        }
        let all = handled_fs(abi);
        // the network rule (a TCP connection or a listening port) is there from version 4 on; with ports, only those may be connected to
        let ports = policy.network && !policy.ports.is_empty();
        let net = if abi >= 4 && (!policy.network || ports) { CONNECT_TCP | BIND_TCP } else { 0 };
        let scoped = if abi >= 6 { SCOPE_ABSTRACT_UNIX_SOCKET | SCOPE_SIGNAL } else { 0 };
        let attr = RulesetAttr { handled_access_fs: all, handled_access_net: net, scoped };
        let size = match abi {
            ..=3 => 8,
            4..=5 => 16,
            _ => std::mem::size_of::<RulesetAttr>(),
        };
        // SAFETY: `attr` is a valid `landlock_ruleset_attr` of `size` bytes (the first 8 for a kernel before version 4, 16 before 6)
        let fd = unsafe { libc::syscall(SYS_CREATE_RULESET, &attr as *const RulesetAttr, size, 0u32) };
        let fd = RawFd::try_from(fd).map_err(|_| std::io::Error::last_os_error())?;
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: the system call returned a new file descriptor that nothing else owns
        let ruleset = unsafe { OwnedFd::from_raw_fd(fd) };
        for p in &policy.read {
            add_rule(ruleset.as_raw_fd(), p, EXECUTE | READ_FILE | READ_DIR);
        }
        for p in &policy.write {
            add_rule(ruleset.as_raw_fd(), p, all);
        }
        if net != 0 && ports {
            for &port in &policy.ports {
                add_port(ruleset.as_raw_fd(), port);
            }
        }
        // the maps that keep the user and group the same inside a new user namespace
        let network = policy.network;
        let (uid_map, gid_map) = super::hide::id_maps();
        // the filter that refuses unix sockets; a policy with sockets has none
        let filter = if policy.unix_sockets.is_empty() { super::seccomp::filter() } else { None };
        if filter.is_none() && policy.unix_sockets.is_empty() {
            tracing::debug!("no seccomp rules for this architecture: a confined program may make unix sockets");
        }
        // a program that may use some unix socket gets the places that hold the others hidden (a mount namespace of its own)
        match hide.map(|roots| super::hide::Plan::build(policy, roots)) {
            Some(plan) => {
                // one namespace of each kind: the user's (no root inside), the mounts', and the network's when it is refused
                let flags = libc::CLONE_NEWUSER | libc::CLONE_NEWNS | if network { 0 } else { libc::CLONE_NEWNET };
                // SAFETY: `unshare` takes flags only
                if unsafe { libc::unshare(flags) } != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if !super::hide::write_maps(&uid_map, &gid_map) {
                    return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the id maps of the user namespace cannot be written"));
                }
                plan.apply()?;
            }
            None if !network => private_network(&uid_map, &gid_map)?,
            None => {}
        }
        // SAFETY: `prctl` and the Landlock call take plain values and a descriptor that is open
        if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 || libc::syscall(SYS_RESTRICT_SELF, ruleset.as_raw_fd(), 0u32) != 0 } {
            return Err(std::io::Error::last_os_error());
        }
        // last: after this only the allowed system calls work (Landlock and the namespace are in place)
        match &filter {
            Some(f) => super::seccomp::install(f),
            None => Ok(()),
        }
    }
}

/// The profile of the macOS sandbox (`sandbox-exec -p`, SBPL), made from a policy. Pure text, so it is built and
/// tested on every system; only macOS runs it.
#[cfg(any(target_os = "macos", test))]
pub mod sbpl {
    #[cfg(any(target_os = "macos", all(test, unix)))]
    use super::Launch;
    use super::Policy;
    #[cfg(any(target_os = "macos", all(test, unix)))]
    use std::ffi::OsStr;
    use std::path::Path;
    #[cfg(any(target_os = "macos", all(test, unix)))]
    use std::path::PathBuf;

    /// The sandbox program of macOS.
    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

    /// The profile of a refused start: it denies everything, so `sandbox-exec` cannot even execute the program.
    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub const DENY_ALL: &str = "(version 1)\n(deny default)\n";

    /// The Mach services an extension helper may look up (EXT-079), each with why. A helper is a Rust program that uses only
    /// `std`, stdio pipes and files in its data folder, and so needs what the system library itself asks for; it uses no framework
    /// (no keychain, no preferences, no UI), so none of their services is here. Checked by running the six shipped helpers and the
    /// probe of EXT-031 under the profile on macOS 27.2 arm64 (`extension::shipped_helpers_tests`, `host_tests::ext_031_*`): these
    /// three are the only services they look up (the kernel logs `deny(1) mach-lookup <name>` for a missing one), and none of them
    /// is needed for the helper to work; they are allowed so that what the system library does at their call does not fail.
    pub const HELPER_MACH_SERVICES: &[(&str, &str)] = &[
        ("com.apple.system.opendirectoryd.libinfo", "libinfo answers `getpwuid_r` and the like (`std::env::home_dir` of a helper, which has no `HOME`); the Matrix helper looks it up at start-up"),
        ("com.apple.system.notification_center", "libnotify, which the system library registers with for its own cache invalidation; name resolution looks it up"),
        ("com.apple.logd", "the unified log, which the system library writes to (name resolution looks it up)"),
    ];

    /// The Mach services a helper that checks TLS certificates with the system's verifier may look up besides [`HELPER_MACH_SERVICES`]
    /// ([`super::Policy::macos_tls`], EXT-079), each with why. Found by running the Matrix helper under its profile on macOS 27.2 arm64 with a
    /// TLS connection to a public homeserver (`shipped_helpers_tests::ext_178_*`): without one of them the kernel logs `deny(1) mach-lookup
    /// <name>` and the certificate check fails, so the connection is refused.
    pub const HELPER_TLS_MACH_SERVICES: &[(&str, &str)] =
        &[("com.apple.trustd.agent", "the per-user trust daemon, which `SecTrustEvaluateWithError` asks to build and check the certificate chain (the system's roots and the person's trust settings)")];

    /// The unix socket of the system resolver (mDNSResponder): `getaddrinfo` (`std::net`) asks it for the addresses of a host, and
    /// without it no name resolves (checked on macOS 27.2 arm64: `deny(1) network-outbound /private/var/run/mDNSResponder`, then
    /// "nodename nor servname provided"). A helper with the network may connect to it (EXT-079) and to no other unix socket; no Mach
    /// service is needed for resolution (`com.apple.SystemConfiguration.configd` and `com.apple.dnssd.service` were in the written
    /// list and are not looked up by a run).
    pub const MDNS_SOCKET: &str = "/private/var/run/mDNSResponder";

    /// The `mach-lookup` rule for `services`.
    fn mach_rule(services: &[(&str, &str)]) -> String {
        let names: String = services.iter().map(|(name, _)| format!(" (global-name \"{name}\")")).collect();
        format!("(allow mach-lookup{names})\n")
    }

    /// `path` as a string literal of the profile: in quotes, with `"` and `\` escaped. `None` for a path that cannot be
    /// written safely (a control character, a name that is not text).
    pub fn literal(path: &Path) -> Option<String> {
        let text = path.to_str()?;
        if text.chars().any(char::is_control) {
            return None;
        }
        Some(format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")))
    }

    /// How the profile names a unix socket of the policy: an existing socket (or other file) is a `path-literal`, itself only;
    /// a folder, and a path that is not there yet (the folder an agent is about to make its sockets in, or a socket it is about to
    /// bind), is a `subpath`, which for a file names only that file and for a folder what is below it. So a socket that does not
    /// exist when the profile is made is still named, and no other socket is.
    fn socket_filter(socket: &Path) -> &'static str {
        if socket.exists() && !socket.is_dir() {
            "path-literal"
        } else {
            "subpath"
        }
    }

    /// `path` and the path the kernel matches it as: the profile is matched against the real path, with links followed (`/var` is
    /// `/private/var`, `/tmp` is `/private/tmp`), so both are named. A path that is not there yet (a file the program is about to
    /// make, a socket folder) is resolved by its nearest folder that is there: the folder is canonical and the names below it follow
    /// as they are, so `/var/folders/x/new/out.pdf` is also `/private/var/folders/x/new/out.pdf`.
    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub fn with_real(path: &Path) -> Vec<std::path::PathBuf> {
        let mut paths = vec![path.to_path_buf()];
        if let Some(real) = real_of(path).filter(|r| r != path) {
            paths.push(real);
        }
        paths
    }

    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn real_of(path: &Path) -> Option<std::path::PathBuf> {
        if let Ok(real) = std::fs::canonicalize(path) {
            return Some(real);
        }
        let mut tail = Vec::new();
        let mut folder = path;
        loop {
            tail.push(folder.file_name()?);
            folder = folder.parent().filter(|f| !f.as_os_str().is_empty())?;
            if let Ok(real) = std::fs::canonicalize(folder) {
                return Some(tail.iter().rev().fold(real, |p, name| p.join(name)));
            }
        }
    }

    /// Whether `path` is a place the profile can name: an absolute one. An empty path (a folder that a program did not say, such as
    /// `GnupgDirs::home` when gpgconf names none) makes `sandbox-exec` refuse the whole profile ("empty subpath pattern", exit 65), and
    /// a relative one means a folder that depends on where the program runs (the launch has already added the real absolute path of one
    /// that is there). Such a path is left out and grants nothing; it never becomes `/`.
    fn names_a_place(path: &Path) -> bool {
        path.has_root()
    }

    /// The profile for `policy`: everything is denied except running programs, reading the policy's read folders and its
    /// write folders, writing in the write folders, and looking at files (their names and sizes,
    /// which finding a path needs). No network unless the policy has it; with ports, only outgoing TCP connections to
    /// those. A unix socket only where the policy's `unix_sockets` names it (a socket file, or a folder below which any
    /// socket): never the blanket rule, and a policy with the whole network gets the unix sockets taken out of it again.
    pub fn profile(policy: &Policy) -> Option<String> {
        let subpaths = |paths: &mut dyn Iterator<Item = &Path>| -> Option<String> {
            let mut out = String::new();
            for p in paths.filter(|p| names_a_place(p)) {
                out.push_str(&format!(" (subpath {})", literal(p)?));
            }
            Some(out)
        };
        let readable = subpaths(&mut policy.read.iter().chain(&policy.write).map(|p| p.as_path()))?;
        let writable = subpaths(&mut policy.write.iter().map(|p| p.as_path()))?;
        let mut text = String::from("(version 1)\n(deny default)\n");
        text.push_str("(allow process-exec)\n(allow process-fork)\n(allow signal (target self))\n(allow sysctl-read)\n");
        if policy.macos_helper && policy.macos_tls {
            let services: Vec<(&str, &str)> = HELPER_MACH_SERVICES.iter().chain(HELPER_TLS_MACH_SERVICES).copied().collect();
            text.push_str(&mach_rule(&services));
        } else if policy.macos_helper {
            text.push_str(&mach_rule(HELPER_MACH_SERVICES));
        } else {
            text.push_str("(allow mach-lookup)\n");
        }
        text.push_str("(allow file-read-metadata)\n");
        // every program reads the root folder as it starts (dyld and libSystem open "/" to find the volume's roots); without it the
        // kernel logs `deny file-read-data /` and the program is killed (SIGABRT) before `main` (SEC-B13). The one folder, never
        // below it: `literal` lists the names in "/" (Applications, Users, ...) and shows nothing inside them. `file-read*` is the form
        // that was tried on a Mac and works (the kernel logs only the first denial, so `file-read-data` alone may not be enough)
        text.push_str("(allow file-read* (literal \"/\"))\n");
        // never `(allow file-read*)` without a filter: that allows every file (a policy that reads nothing has no such rule)
        if !readable.is_empty() {
            text.push_str(&format!("(allow file-read*{readable})\n"));
        }
        // never `(allow file-write*)` without a filter, which a policy whose only write paths were left out (empty, relative) would make
        if !writable.is_empty() {
            text.push_str(&format!("(allow file-write*{writable})\n"));
        }
        // after the rule above, so that it wins
        for folder in policy.pinned.iter().filter(|p| names_a_place(p)) {
            text.push_str(&format!("(deny file-write-unlink (literal {}))\n", literal(folder)?));
        }
        if policy.macos_helper && policy.network {
            // outbound only (EXT-079): a helper connects to a host, it never listens; no UDP, as the resolver is reached through its unix socket (checked on a Mac: a bind or a UDP send is refused, a name still resolves)
            if policy.ports.is_empty() {
                text.push_str("(allow network-outbound (remote tcp \"*:*\"))\n");
            }
            for port in &policy.ports {
                text.push_str(&format!("(allow network-outbound (remote tcp \"*:{port}\"))\n"));
            }
            text.push_str(&format!("(allow network-outbound (literal {}))\n", literal(Path::new(MDNS_SOCKET))?));
        } else if policy.network && policy.ports.is_empty() {
            text.push_str("(allow network*)\n");
        } else if policy.network {
            for port in &policy.ports {
                text.push_str(&format!("(allow network-outbound (remote tcp \"*:{port}\"))\n"));
            }
        }
        if policy.network && policy.ports.is_empty() && !policy.macos_helper {
            // `network*` also covers a unix socket of any path (the desktop's bus, the agents): it is taken out, and the named ones put back below
            text.push_str("(deny network-outbound (remote unix-socket))\n");
        }
        for socket in policy.unix_sockets.iter().filter(|s| names_a_place(s)) {
            text.push_str(&format!("(allow network-outbound (remote unix-socket ({} {})))\n", socket_filter(socket), literal(socket)?));
        }
        for socket in policy.listen_sockets.iter().filter(|s| names_a_place(s)) {
            // the agent makes the socket (`bind`) and takes the connections to it (`accept`): two operations, the same paths
            let (filter, path) = (socket_filter(socket), literal(socket)?);
            text.push_str(&format!("(allow network-bind (local unix-socket ({filter} {path})))\n(allow network-inbound (local unix-socket ({filter} {path})))\n"));
        }
        Some(text)
    }

    /// `policy` with the real path of each of its paths named too ([`with_real`]).
    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn named_too(policy: &Policy) -> Policy {
        let both = |paths: &[PathBuf]| -> Vec<PathBuf> { paths.iter().flat_map(|p| with_real(p)).collect() };
        Policy { read: both(&policy.read), write: both(&policy.write), unix_sockets: both(&policy.unix_sockets), listen_sockets: both(&policy.listen_sockets), pinned: both(&policy.pinned), ..policy.clone() }
    }

    /// How `program` is started under `policy` where the sandbox is there (SEC-061): `sandbox-exec -p <profile> <program>`, and, when the
    /// profile cannot be written, the same with [`DENY_ALL`] and the reason: never a start without the sandbox.
    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub fn start(program: &OsStr, policy: &Policy) -> (Launch, Option<String>) {
        let real = named_too(policy);
        let (profile, program, why) = match profile(&real) {
            Some(profile) => (profile, program.to_os_string(), None),
            None => {
                // (the program's name goes into the message of `sandbox-exec`: one that cannot be written is not named)
                let program = if literal(Path::new(program)).is_some() { program.to_os_string() } else { "/var/empty/not-started".into() };
                (DENY_ALL.to_string(), program, Some(unnameable(&real)))
            }
        };
        (Launch { program: SANDBOX_EXEC.into(), args: vec!["-p".into(), profile.into(), program], wrapped: true }, why)
    }

    /// The words about the first folder of `policy` whose name the profile cannot take, with its odd characters replaced.
    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn unnameable(policy: &Policy) -> String {
        let all = [&policy.read, &policy.write, &policy.pinned, &policy.unix_sockets, &policy.listen_sockets];
        let found = all.into_iter().flatten().find(|p| literal(p).is_none());
        let shown = found.map_or_else(String::new, |p| format!(" “{}”", super::notice::shown(p.as_os_str())));
        format!("the sandbox profile of macOS cannot take the name of the folder{shown} (it has a control character, such as a line break, or is not text). Rename the folder.")
    }
}

/// Whether `program` is certainly not there, as `execvp` (which `sandbox-exec` calls) looks for it. Only "nothing is there"
/// answers `true`; anything else, and any doubt, is `false` and the program stays wrapped, so a program that exists is never
/// started unconfined because this lookup was narrower than `execvp`'s:
/// - a name with a `/` is that file; a relative one depends on the working directory the caller gives the start, which is not
///   known here: wrapped;
/// - a bare name is searched in every folder of `path_var` (Shale's `PATH`), of the default path `execvp` falls back to when the
///   child has no `PATH` (`/usr/bin:/bin`) and of the usual folders a window program's `PATH` lacks; an empty or relative entry
///   of `path_var` means a working directory that is not known here: wrapped;
/// - a file that is there (an executable or not, a folder), or a lookup that fails for another reason than "not found" (no right to
///   look, a part of the path that is no folder): wrapped.
#[cfg(any(target_os = "macos", all(test, unix)))]
pub fn program_is_absent(program: &OsStr, path_var: Option<&OsStr>) -> bool {
    use std::path::Path;
    let nothing = |p: &Path| matches!(std::fs::metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    if program.is_empty() {
        return false;
    }
    if program.as_encoded_bytes().contains(&b'/') {
        let path = Path::new(program);
        return path.is_absolute() && nothing(path);
    }
    let mut dirs: Vec<PathBuf> = path_var.map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    dirs.extend(["/usr/bin", "/bin", "/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
    dirs.iter().all(|dir| dir.is_absolute() && nothing(&dir.join(program)))
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{sbpl, Launch, Policy, Support};
    use std::ffi::OsStr;
    use std::path::Path;
    use std::process::Command;

    use sbpl::SANDBOX_EXEC;

    pub fn support() -> Support {
        if Path::new(SANDBOX_EXEC).is_file() {
            Support { files: true, network: true, how: "sandbox-exec profile".into(), missing: None }
        } else {
            Support { files: false, network: false, how: "none".into(), missing: Some(format!("{SANDBOX_EXEC} is missing")) }
        }
    }

    /// Run the program under `sandbox-exec` with a profile made from `policy`: `sandbox-exec -p <profile> <program>`,
    /// the arguments the caller adds come after. A profile that cannot be written denies everything (SEC-061).
    pub fn launch(program: &OsStr, policy: &Policy) -> Launch {
        let plain = Launch { program: program.to_os_string(), args: vec![], wrapped: false };
        if !Path::new(SANDBOX_EXEC).is_file() {
            return plain;
        }
        // a program that is not there is told by the start itself ("not found", as without a sandbox), not by `sandbox-exec`
        // ("execvp() of ... failed"); nothing runs, as nothing is there (a doubt keeps it wrapped)
        if super::program_is_absent(program, std::env::var_os("PATH").as_deref()) {
            tracing::debug!("the program was not found: the start reports it");
            // a bare name is started as a file that is never there: the start would search it again, in a `PATH` that the caller may
            // set later, and must not find a program there that then runs unconfined
            let program = if Path::new(program).is_absolute() { program.to_os_string() } else { Path::new("/var/empty").join(program).into_os_string() };
            return Launch { program, ..plain };
        }
        sbpl::start(program, policy).0
    }

    /// The reason of a refused start: the sandbox is there, the program may be too, and the profile cannot be written.
    pub fn refused_start(program: &OsStr, policy: &Policy) -> Option<String> {
        if !Path::new(SANDBOX_EXEC).is_file() || super::program_is_absent(program, std::env::var_os("PATH").as_deref()) {
            return None;
        }
        sbpl::start(program, policy).1
    }

    pub fn arm(_: &mut Command, _: &Policy, wrapped: bool) -> bool {
        wrapped
    }
}

#[cfg(windows)]
mod imp {
    use super::appcontainer::{self, Mode};
    use super::{container, trampoline, windows, Launch, Policy, Support};
    use std::ffi::OsStr;
    use std::process::Command;

    /// Windows (ADR-0055, SEC-B14): the program is started by Shale itself again (`--confine-exec`, the trampoline of
    /// `sandbox/windows.rs`). In Shale's AppContainer (reads, writes and the network confined) where the policy allows it, else at
    /// the low integrity level (writes only); `sandbox::appcontainer` decides, and says why when it is not the container.
    pub fn support() -> Support {
        appcontainer::support_of(container::profile_status().as_ref().map(|_| ()).map_err(String::as_str))
    }

    /// Why no confinement is used for `policy`, when it is not: the label (or permission) for a write folder stays on that
    /// folder, so only a temporary folder may get it, or a kept folder that is an extension's own (EXT-068).
    pub fn unconfined_reason(policy: &Policy) -> Option<String> {
        let kept = appcontainer::kept_of(policy);
        let write: Vec<_> = appcontainer::meaningful(&policy.write).into_iter().filter(|w| !kept.contains(w)).collect();
        appcontainer::write_reason(&write, &std::env::temp_dir()).or_else(|| kept.iter().find_map(|k| appcontainer::kept_refusal(k, windows::data_root().as_deref())))
    }

    /// `<this program> --confine-exec … -- <program>`; the arguments the caller adds come after the program.
    pub fn launch(program: &OsStr, policy: &Policy) -> Launch {
        let plain = || Launch { program: program.to_os_string(), args: vec![], wrapped: false };
        let Ok(exe) = std::env::current_exe() else {
            tracing::debug!("the path of Shale's own program is unknown: the program runs unconfined");
            return plain();
        };
        let (mode, file) = windows::mode_of(program, policy);
        // a program that is not there is told by the start itself ("not found", as without a sandbox), not as the exit code of a trampoline
        // that could not start it; nothing runs: the search is the one the trampoline would make
        if file.is_none() {
            tracing::debug!("the program was not found: the start reports it");
            return plain();
        }
        let (mut args, program) = match mode {
            Mode::Unconfined { why } => {
                tracing::debug!(why, "the program runs unconfined");
                return plain();
            }
            Mode::JobOnly { why } => {
                tracing::debug!(why, "the program runs in a job object alone");
                (trampoline::encode_job_only(policy), file.map_or_else(|| program.to_os_string(), std::path::PathBuf::into_os_string))
            }
            Mode::LowIntegrity { why } => {
                tracing::debug!(why, "the program runs at the low integrity level, not in the AppContainer");
                (trampoline::encode(policy), program.to_os_string())
            }
            // the container starts the program as a file: the trampoline's environment is the program's, so it cannot search a PATH of its own
            // the real file of a link (winget's `Links` folder holds symbolic links): the permission for the install folder is given on the
            // folder of the real file (`appcontainer::decide`), and the container is given nothing of the folder with the link
            Mode::AppContainer { grants, .. } => {
                let real = file.map(|f| f.canonicalize().map_or(f, crate::fsutil::plain_path));
                (trampoline::encode_appcontainer(policy, &grants), real.map_or_else(|| program.to_os_string(), std::path::PathBuf::into_os_string))
            }
        };
        args.push(program);
        Launch { program: exe.into_os_string(), args, wrapped: true }
    }

    pub fn arm(_: &mut Command, policy: &Policy, wrapped: bool) -> bool {
        if !policy.ports.is_empty() {
            tracing::debug!(ports = policy.ports.len(), "Windows cannot name the ports of a connection: the policy's ports are not kept");
        }
        wrapped
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    use super::{Launch, Policy, Support};
    use std::ffi::OsStr;
    use std::process::Command;

    /// No sandbox on this system.
    pub fn support() -> Support {
        Support { files: false, network: false, how: "none".into(), missing: Some("this system has no sandbox for programs".into()) }
    }

    pub fn launch(program: &OsStr, _: &Policy) -> Launch {
        Launch { program: program.to_os_string(), args: vec![], wrapped: false }
    }

    pub fn arm(_: &mut Command, policy: &Policy, _: bool) -> bool {
        tracing::debug!(read = policy.read.len(), write = policy.write.len(), network = policy.network, ports = policy.ports.len(), budget = ?policy.budget, "this system has no sandbox for programs");
        false
    }
}

/// The version of Landlock the kernel has (tests that need a feature skip with a printed note without).
#[cfg(all(test, target_os = "linux"))]
pub fn abi() -> i32 {
    imp::abi()
}

/// Whether the kernel has Landlock.
#[cfg(all(test, target_os = "linux"))]
pub fn available() -> bool {
    imp::abi() >= 1
}

/// Whether there is a sandbox: on Windows the AppContainer is always there (#1250).
#[cfg(all(test, windows))]
pub fn available() -> bool {
    true
}

/// Whether the kernel can stop a TCP connection (Landlock version 4, Linux 6.7).
#[cfg(all(test, target_os = "linux"))]
pub fn can_stop_network() -> bool {
    imp::abi() >= 4
}
