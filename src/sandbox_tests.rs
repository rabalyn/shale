//! The sandbox of the programs the TeX export starts (SEC-037), against the kernel: a program (this test program
//! again, told what to try by `SHALE_SANDBOX_TRY`) is started confined and says with its exit code what it could
//! do. The tests skip with a printed note on a kernel without Landlock.

use crate::sandbox::{abi, available, can_stop_network, support, Budget, Env, Policy};
use std::net::{TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Command;

const TRY: &str = "SHALE_SANDBOX_TRY";

/// The child: does what `SHALE_SANDBOX_TRY` says (`read:<file>`, `write:<file>`, `connect:<port>`, `bigwrite:<file>`, `env:<name>`, `abstract:<name>`, `unixsock:<path>`, `reach:<path>|<path>…` (ends with a bit for each socket it
/// connected to), `resolve:<name>`, `uid:<n>` (the user is `n`, not the unmapped 65534), `socketpair`, `uring`, `signal:<pid>`) and ends the
/// process with 0 when it worked and 1 when it did not. Without the variable it is a test that passes.
#[test]
fn sec_037_child_of_the_sandbox_tests() {
    let Ok(what) = std::env::var(TRY) else { return };
    let (kind, arg) = what.split_once(':').unwrap_or((&what, ""));
    if kind == "reach" {
        let bits = arg.split('|').enumerate().filter(|(_, p)| std::os::unix::net::UnixStream::connect(p).is_ok()).fold(0, |bits, (i, _)| bits | (1 << i));
        std::process::exit(bits);
    }
    let worked = match kind {
        "resolve" => std::net::ToSocketAddrs::to_socket_addrs(&(arg, 80)).is_ok_and(|mut a| a.next().is_some()),
        // SAFETY: `getuid` cannot fail
        "uid" => unsafe { libc::getuid() == arg.parse::<libc::uid_t>().unwrap() },
        "read" => std::fs::read(arg).is_ok(),
        "list" => std::fs::read_dir(arg).is_ok(),
        "write" => std::fs::write(arg, b"x").is_ok(),
        "udp" => UdpSocket::bind(("127.0.0.1", 0)).and_then(|s| s.send_to(b"x", ("127.0.0.1", arg.parse::<u16>().unwrap()))).is_ok(),
        "connect" => std::net::TcpStream::connect(("127.0.0.1", arg.parse::<u16>().unwrap())).is_ok(),
        "bigwrite" => std::fs::write(arg, vec![7u8; 1 << 20]).is_ok(),
        "env" => std::env::var_os(arg).is_some(),
        "nocore" => {
            // SAFETY: `getrlimit` fills the struct for a valid resource
            let mut rl = libc::rlimit { rlim_cur: 1, rlim_max: 1 };
            unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut rl) == 0 && rl.rlim_cur == 0 && rl.rlim_max == 0 }
        }
        "unixsock" => std::os::unix::net::UnixStream::connect(arg).is_ok(),
        "abstract" => {
            use std::os::linux::net::SocketAddrExt;
            std::os::unix::net::SocketAddr::from_abstract_name(arg).and_then(|a| std::os::unix::net::UnixStream::connect_addr(&a)).is_ok()
        }
        "socketpair" => std::os::unix::net::UnixStream::pair().is_ok(),
        // SAFETY: `ptrace(PTRACE_PEEKDATA)` on a process that is not ours to trace fails with `ESRCH` (or `EIO`); the filter's answer is `EPERM`
        "ptrace" => unsafe {
            *libc::__errno_location() = 0;
            libc::ptrace(libc::PTRACE_PEEKDATA, libc::getpid(), 0, 0);
            *libc::__errno_location() != libc::EPERM
        },
        // SAFETY: `process_vm_readv` of one byte of our own memory from our own pid: a system call that the filter refuses whoever the target is
        "vmread" => unsafe {
            let mut byte = 0u8;
            let local = libc::iovec { iov_base: std::ptr::from_mut(&mut byte).cast(), iov_len: 1 };
            let remote = libc::iovec { iov_base: std::ptr::from_ref(&byte).cast_mut().cast(), iov_len: 1 };
            libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) == 1
        },
        // SAFETY: `io_uring_setup` with 1 entry and a zeroed parameter block (120 bytes, more than the kernel's); a ring it makes is closed
        "uring" => unsafe {
            let mut params = [0u8; 120];
            let fd = libc::syscall(libc::SYS_io_uring_setup, 1u32, params.as_mut_ptr());
            if fd >= 0 {
                libc::close(fd as i32);
            }
            fd >= 0
        },
        // SAFETY: `kill` with signal 0 sends nothing, it only asks whether the process may be signalled
        "signal" => unsafe { libc::kill(arg.parse().unwrap(), 0) == 0 },
        _ => false,
    };
    std::process::exit(if worked { 0 } else { 1 });
}

/// Run the child confined by `policy` with `what`; whether it worked and whether the sandbox was there.
fn attempt(policy: &Policy, what: &str) -> (bool, bool) {
    let (status, confined) = attempt_status(policy, what);
    (status.success(), confined)
}

fn attempt_status(policy: &Policy, what: &str) -> (std::process::ExitStatus, bool) {
    attempt_status_with(policy, what, true)
}

/// [`attempt`] with only what the policy names of `/etc` (SEC-101): the test program itself and its libraries are added, not `/etc`
/// (its loader finds the libraries without `ld.so.cache`, and the entries a policy lists are the ones under test).
fn attempt_narrow(policy: &Policy, what: &str) -> bool {
    attempt_status_with(policy, what, false).0.success()
}

fn attempt_status_with(policy: &Policy, what: &str, with_etc: bool) -> (std::process::ExitStatus, bool) {
    let exe = std::env::current_exe().unwrap();
    let mut policy = policy.clone();
    // the program itself, with the libraries it stands on
    policy.read.extend([exe.clone(), "/usr".into(), "/lib".into(), "/lib64".into(), "/proc/self".into()]);
    policy.read.extend(with_etc.then(|| PathBuf::from("/etc")));
    let mut cmd = crate::program::confined(&exe, &policy);
    cmd.args(["--exact", "sandbox_tests::sec_037_child_of_the_sandbox_tests", "--nocapture", "--test-threads=1"]).env(TRY, what);
    let confined = support().files;
    (cmd.output().unwrap().status, confined)
}

/// Which of the unix sockets `paths` the confined child connects to (one run, one answer for each).
fn reached(policy: &Policy, paths: &[PathBuf]) -> Vec<bool> {
    assert!(paths.len() <= 8);
    let list = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("|");
    let (status, _) = attempt_status(policy, &format!("reach:{list}"));
    let code = status.code().unwrap_or_else(|| panic!("the child did not end by itself: {status:?}"));
    (0..paths.len()).map(|i| code & (1 << i) != 0).collect()
}

/// The same for no sandbox at all.
fn reached_free(paths: &[PathBuf]) -> Vec<bool> {
    let list = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("|");
    let exe = std::env::current_exe().unwrap();
    let code = Command::new(exe).args(["--exact", "sandbox_tests::sec_037_child_of_the_sandbox_tests", "--nocapture"]).env(TRY, format!("reach:{list}")).output().unwrap().status.code().unwrap();
    (0..paths.len()).map(|i| code & (1 << i) != 0).collect()
}

// spec: SEC-037, SEC-062
#[test]
fn sec_037_a_confined_program_reads_what_it_is_given_and_writes_in_its_work_folder_only() {
    if !available() {
        eprintln!("skipping: this kernel has no Landlock");
        return;
    }
    let dir = test_dir::TestDir::new("sandbox-files");
    let (given, work, other) = (dir.join("given"), dir.join("work"), dir.join("other"));
    for d in [&given, &work, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(given.join("a.txt"), "a").unwrap();
    std::fs::write(other.join("b.txt"), "b").unwrap();
    let policy = Policy { read: vec![given.clone()], write: vec![work.clone()], ..Policy::default() };
    let read = |p: &Path| attempt(&policy, &format!("read:{}", p.display()));
    let (ok, confined) = read(&given.join("a.txt"));
    assert!(confined, "the program was started in the sandbox");
    assert!(ok, "a file of a given folder is read");
    assert!(!read(&other.join("b.txt")).0, "a file of another folder is not read");
    assert!(!attempt(&policy, &format!("list:{}", other.display())).0, "another folder is not listed");
    assert!(attempt(&policy, &format!("write:{}", work.join("out.txt").display())).0, "the work folder is written");
    assert!(work.join("out.txt").exists());
    assert!(!attempt(&policy, &format!("write:{}", other.join("new.txt").display())).0, "no file is made elsewhere");
    assert!(!attempt(&policy, &format!("write:{}", given.join("a.txt").display())).0, "a given folder is not written");
    assert!(!attempt(&policy, &format!("write:{}", other.join("b.txt").display())).0, "no file is changed elsewhere");
    assert_eq!(std::fs::read_to_string(other.join("b.txt")).unwrap(), "b");
}

// spec: SEC-037
#[test]
fn sec_037_a_confined_program_opens_no_tcp_connection_and_one_that_is_not_confined_does() {
    if !can_stop_network() {
        eprintln!("skipping: this kernel cannot stop a network connection (Landlock 4, Linux 6.7)");
        return;
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    assert!(!attempt(&Policy::default(), &format!("connect:{port}")).0, "the connection is refused");
    // the same program without the sandbox gets through
    let exe = std::env::current_exe().unwrap();
    let free = Command::new(exe).args(["--exact", "sandbox_tests::sec_037_child_of_the_sandbox_tests", "--nocapture"]).env(TRY, format!("connect:{port}")).output().unwrap();
    assert!(free.status.success(), "{}", String::from_utf8_lossy(&free.stderr));
}

/// The same child without any sandbox: whether what it tries works at all.
fn free(what: &str) -> bool {
    let exe = std::env::current_exe().unwrap();
    Command::new(exe).args(["--exact", "sandbox_tests::sec_037_child_of_the_sandbox_tests", "--nocapture"]).env(TRY, what).output().unwrap().status.success()
}

// spec: SEC-060
#[test]
fn sec_060_with_ports_a_confined_program_connects_to_the_allowed_port_and_to_no_other() {
    if !can_stop_network() {
        eprintln!("skipping: this kernel cannot stop a network connection (Landlock 4, Linux 6.7)");
        return;
    }
    let (allowed, other) = (TcpListener::bind(("127.0.0.1", 0)).unwrap(), TcpListener::bind(("127.0.0.1", 0)).unwrap());
    let (a, b) = (allowed.local_addr().unwrap().port(), other.local_addr().unwrap().port());
    let policy = Policy { network: true, ports: vec![a], ..Policy::default() };
    assert!(attempt(&policy, &format!("connect:{a}")).0, "the allowed port is reached");
    assert!(!attempt(&policy, &format!("connect:{b}")).0, "another port is refused");
    // no ports named: any port
    let any = Policy { network: true, ..Policy::default() };
    assert!(attempt(&any, &format!("connect:{b}")).0, "a policy with the network and no ports allows every port");
}

// spec: SEC-060
#[test]
fn sec_060_the_file_size_budget_stops_a_big_write_and_leaves_a_small_one() {
    let dir = test_dir::TestDir::new("sandbox-budget");
    let policy = Policy { write: vec![dir.to_path_buf()], budget: Budget { file_size: Some(64 * 1024), ..Budget::default() }, ..Policy::default() };
    let big = dir.join("big.bin");
    assert!(!attempt(&policy, &format!("bigwrite:{}", big.display())).0, "a write over the limit does not finish");
    assert!(std::fs::metadata(&big).map_or(0, |m| m.len()) <= 64 * 1024, "no more than the limit is written");
    let small = dir.join("small.txt");
    assert!(attempt(&policy, &format!("write:{}", small.display())).0, "a small write is fine");
    // without a budget the same write is done
    let open = Policy { write: vec![dir.to_path_buf()], ..Policy::default() };
    assert!(attempt(&open, &format!("bigwrite:{}", dir.join("free.bin").display())).0);
}

// spec: SEC-060
#[test]
fn sec_060_a_clean_environment_has_only_the_named_variables() {
    let inherits = Policy::default();
    assert!(attempt(&inherits, "env:PATH").0 && attempt(&inherits, "env:HOME").0, "by default the program gets the environment of Shale");
    let clean = Policy { env: Env::Clean(vec!["HOME".into()]), ..Policy::default() };
    assert!(attempt(&clean, "env:HOME").0, "a named variable is copied");
    assert!(!attempt(&clean, "env:PATH").0, "another variable is dropped");
}

// spec: SEC-060
#[test]
fn sec_060_a_kernel_of_abi_6_keeps_a_confined_program_from_abstract_sockets_and_signals_outside() {
    if abi() < 6 {
        eprintln!("skipping: this kernel has no Landlock scopes (ABI 6, Linux 6.12)");
        return;
    }
    use std::os::linux::net::SocketAddrExt;
    let dir = test_dir::TestDir::new("sandbox-scope");
    let name = format!("shale-sec060-{}", dir.file_name().unwrap().to_string_lossy());
    let _listener = std::os::unix::net::UnixListener::bind_addr(&std::os::unix::net::SocketAddr::from_abstract_name(&name).unwrap()).unwrap();
    // the network is allowed, so there is no namespace of its own and the socket is in sight: the scope is what refuses it
    let policy = Policy { network: true, ..Policy::default() };
    assert!(free(&format!("abstract:{name}")), "the socket can be reached without a sandbox");
    assert!(!attempt(&policy, &format!("abstract:{name}")).0, "a socket of a process outside is not reached");
    // SAFETY: `getpid` takes no argument and cannot fail
    let me = unsafe { libc::getpid() };
    assert!(free(&format!("signal:{me}")));
    assert!(!attempt(&policy, &format!("signal:{me}")).0, "a process outside is not signalled");
}

// spec: SEC-061
#[test]
fn sec_061_support_names_what_the_kernel_does() {
    let s = support();
    assert_eq!(s.files, available());
    assert_eq!(s.how.contains("Landlock ABI"), available(), "{s:?}");
    assert_eq!(s.how.contains("scoped"), abi() >= 6, "the scope of ABI 6 is reported: {s:?}");
    if can_stop_network() {
        assert!(s.network, "{s:?}");
    }
    assert_eq!(s.missing.is_none(), s.files && s.network && abi() >= 4, "something is missing exactly when it is not all there: {s:?}");
    assert!(
        s.describe().starts_with(if s.missing.is_none() {
            "confined"
        } else if s.files || s.network {
            "partly"
        } else {
            "not confined"
        }),
        "{}",
        s.describe()
    );
}

// spec: SEC-037
#[test]
fn sec_037_a_confined_program_sends_no_udp_datagram_where_the_system_gives_it_a_network_of_its_own() {
    if !available() {
        eprintln!("skipping: this kernel has no Landlock");
        return;
    }
    // Landlock does not cover UDP: what stops it is the network namespace, which an ordinary user may make only where the system allows it
    if !Command::new("unshare").args(["-Urn", "true"]).status().is_ok_and(|s| s.success()) {
        eprintln!("skipping: this system gives an ordinary user no network namespace");
        return;
    }
    let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let port = socket.local_addr().unwrap().port();
    assert!(!attempt(&Policy::default(), &format!("udp:{port}")).0, "no datagram leaves the sandbox");
    // the same program without the sandbox can send one
    let exe = std::env::current_exe().unwrap();
    let free = Command::new(exe).args(["--exact", "sandbox_tests::sec_037_child_of_the_sandbox_tests", "--nocapture"]).env(TRY, format!("udp:{port}")).output().unwrap();
    assert!(free.status.success(), "{}", String::from_utf8_lossy(&free.stderr));
}

// spec: SEC-060
#[test]
fn sec_060_a_confined_program_cannot_connect_to_a_unix_socket_outside_its_policy() {
    if !available() {
        eprintln!("skipping: this kernel has no Landlock");
        return;
    }
    let dir = test_dir::TestDir::for_sockets("sandbox-pathsock");
    let path = dir.join("s.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let what = format!("unixsock:{}", path.display());
    assert!(free(&what), "the socket can be reached without a sandbox");
    // Landlock does not govern connect() to a pathname socket (SEC-B13 I-14): the seccomp filter refuses the socket
    assert!(!attempt(&Policy::default(), &what).0, "a socket of a path outside the policy is not reached");
    // with the network allowed too: still no unix socket
    assert!(!attempt(&Policy { network: true, ..Policy::default() }, &what).0, "the network does not give a unix socket");
    // the control: a policy that opts in reaches it, so the refusal above is the filter's and not a broken probe
    assert!(attempt(&Policy { unix_sockets: vec![path.clone()], ..Policy::default() }, &what).0, "a policy that names the socket reaches it");
    assert!(attempt(&Policy { unix_sockets: vec![dir.to_path_buf()], ..Policy::default() }, &what).0, "so does one that names its folder");
}

// spec: SEC-060
#[test]
fn sec_060_socketpair_still_works_and_io_uring_setup_is_refused() {
    if !available() {
        eprintln!("skipping: this kernel has no Landlock");
        return;
    }
    assert!(attempt(&Policy::default(), "socketpair").0, "a pair of connected sockets has no outside end");
    if !free("uring") {
        eprintln!("skipping the io_uring check: this kernel has no io_uring or it is switched off");
        return;
    }
    assert!(!attempt(&Policy::default(), "uring").0, "io_uring_setup is refused (an io_uring can make a socket)");
    assert!(attempt(&Policy { unix_sockets: vec!["/dev/null".into()], ..Policy::default() }, "uring").0, "a policy with an allowed socket is not filtered");
}

// spec: EXT-031
#[test]
fn ext_031_ptrace_and_reading_another_process_are_refused() {
    if !available() {
        eprintln!("skipping: this kernel has no Landlock");
        return;
    }
    // the control: without the filter the call works (a kernel or a Yama setting that refuses it anyway skips)
    if !free("vmread") {
        eprintln!("skipping: process_vm_readv does not work here at all");
        return;
    }
    assert!(free("ptrace"), "the control: without the filter ptrace is not answered with EPERM");
    assert!(!attempt(&Policy::default(), "vmread").0, "process_vm_readv is refused");
    assert!(!attempt(&Policy::default(), "ptrace").0, "ptrace is refused");
}

// ---------------------------------------------------------------- hidden roots (SEC-060, SEC-B13 I-14)

use crate::sandbox::hide::{hide_in_tests, hiding_works, HiddenInTests};
use std::os::unix::net::UnixListener;

/// Whether the hidden-root tests can run here: Landlock and the namespaces (else they say so and pass).
fn can_hide() -> bool {
    if !available() {
        eprintln!("skipping: this kernel has no Landlock");
        return false;
    }
    if !hiding_works() {
        eprintln!("skipping: this system gives an ordinary user no user and mount namespace (user namespaces are off)");
        return false;
    }
    true
}

/// A folder that is a hidden root of its own for the test, with stand-ins of the desktop's sockets in it (the session bus, the
/// system bus, docker, tmux, X11) and one socket that a policy may allow.
struct Desktop {
    dir: test_dir::TestDir,
    _guard: HiddenInTests,
    _listeners: Vec<UnixListener>,
    others: Vec<PathBuf>,
    allowed: PathBuf,
}

fn desktop(tag: &str) -> Desktop {
    let dir = test_dir::TestDir::new(tag);
    // the stand-in sockets have a path of their own length: below a long `TMPDIR` it would pass what a socket may have (104 bytes on
    // macOS, 108 on Linux), so the folder is then a short one below `/tmp`, as the channel of the askpass helper does (#1008)
    let dir = if dir.join("h/run/dbus/system_bus_socket").as_os_str().len() <= 100 { dir } else { test_dir::TestDir::new_in(Path::new("/tmp"), tag) };
    let root = dir.join("h");
    std::fs::create_dir_all(&root).unwrap();
    let guard = hide_in_tests(&root);
    let at = |p: &str| root.join(p);
    let others = [at("run/user/1/bus"), at("run/dbus/system_bus_socket"), at("run/docker.sock"), at("tmp/tmux-1/default"), at("tmp/.X11-unix/X0")];
    let allowed = at("run/allowed/agent.sock");
    let mut listeners = vec![];
    for p in others.iter().chain(std::iter::once(&allowed)) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        listeners.push(UnixListener::bind(p).unwrap());
    }
    Desktop { dir, _guard: guard, _listeners: listeners, others: others.to_vec(), allowed }
}

// spec: SEC-060
#[test]
fn sec_060_a_policy_with_an_allowlist_reaches_its_socket_and_none_of_the_desktops() {
    if !can_hide() {
        return;
    }
    let d = desktop("sandbox-hidden");
    let mut paths = d.others.clone();
    paths.push(d.allowed.clone());
    // the root of Shale's process is not a way round either: Landlock refuses a process outside its domain
    paths.push(PathBuf::from(format!("/proc/{}/root{}", std::process::id(), d.others[0].display())));
    let free = reached_free(&paths);
    assert!(free[..6].iter().all(|r| *r), "the stand-ins are listening and a program without the sandbox reaches each: {free:?}");
    let mut expected = vec![false; 5];
    expected.push(true);
    expected.push(false);
    let folder = d.allowed.parent().unwrap().to_path_buf();
    let policies = [
        ("curl-like: the network, any port", Policy { network: true, unix_sockets: vec![d.allowed.clone()], ..Policy::default() }),
        ("curl-like: a port", Policy { network: true, ports: vec![443], unix_sockets: vec![d.allowed.clone()], ..Policy::default() }),
        ("gpg-like: no network, the socket folder", Policy { unix_sockets: vec![folder.clone()], ..Policy::default() }),
        ("remote-like: two sockets, one of them not there", Policy { network: true, ports: vec![443], unix_sockets: vec![d.dir.join("not-there.sock"), d.allowed.clone()], ..Policy::default() }),
    ];
    for (name, policy) in policies {
        assert_eq!(reached(&policy, &paths), expected, "{name}: the allowed socket and no other");
    }
}

// spec: SEC-060, SEC-062
#[test]
fn sec_060_a_policy_with_an_allowlist_cannot_reach_the_real_buses_and_sockets_of_this_desktop() {
    if !can_hide() {
        return;
    }
    // the places a real desktop keeps them (SEC-B13 I-14); only those that are sockets here
    // SAFETY: `getuid` takes no argument and cannot fail
    let uid = unsafe { libc::getuid() };
    use std::os::unix::fs::FileTypeExt;
    let real: Vec<PathBuf> = [format!("/run/user/{uid}/bus"), "/run/dbus/system_bus_socket".into(), "/run/docker.sock".into(), "/run/podman/podman.sock".into(), "/tmp/.X11-unix/X0".into()]
        .into_iter()
        .map(PathBuf::from)
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_socket()))
        .collect();
    if real.is_empty() {
        eprintln!("skipping: this system has no session bus, system bus, docker, podman or X11 socket");
        return;
    }
    eprintln!("real sockets found: {real:?}");
    let d = desktop("sandbox-real-sockets");
    let free = reached_free(&real);
    for policy in [Policy { network: true, unix_sockets: vec![d.allowed.clone()], ..Policy::default() }, Policy { unix_sockets: vec![d.allowed.clone()], ..Policy::default() }] {
        let got = reached(&policy, &real);
        assert!(got.iter().all(|r| !r), "none of {real:?} is reached (a program without the sandbox reaches {free:?}): {got:?}");
    }
    // nor by a path that goes round through `/proc/<pid>/root`
    let round: Vec<PathBuf> = real.iter().map(|p| PathBuf::from(format!("/proc/{}/root{}", std::process::id(), p.display()))).collect();
    let got = reached(&Policy { network: true, unix_sockets: vec![d.allowed.clone()], ..Policy::default() }, &round);
    assert!(got.iter().all(|r| !r), "{round:?}: {got:?}");
}

// spec: SEC-060
#[test]
fn sec_060_an_abstract_socket_is_refused_to_a_program_that_may_use_a_unix_socket_by_the_scope_or_the_namespace() {
    if !can_hide() {
        return;
    }
    use std::os::linux::net::SocketAddrExt;
    let d = desktop("sandbox-abstract");
    let name = format!("shale-sec060-{}", d.dir.file_name().unwrap().to_string_lossy());
    let _listener = UnixListener::bind_addr(&std::os::unix::net::SocketAddr::from_abstract_name(&name).unwrap()).unwrap();
    let what = format!("abstract:{name}");
    assert!(free(&what), "the abstract socket is there for a program without the sandbox");
    // no network namespace for a program with the network: the scope of Landlock ABI 6 refuses it
    let networked = Policy { network: true, unix_sockets: vec![d.allowed.clone()], ..Policy::default() };
    if abi() >= 6 {
        assert!(!attempt(&networked, &what).0, "a networked policy with a socket: refused by the scope");
    } else {
        eprintln!("skipping the networked half: this kernel has no Landlock scopes (ABI 6, Linux 6.12)");
    }
    // without the network the program has a network namespace of its own, which has no abstract socket of ours, on any ABI
    let offline = Policy { unix_sockets: vec![d.allowed.clone()], ..Policy::default() };
    assert!(!attempt(&offline, &what).0, "an offline policy with a socket: refused by the namespace");
}

/// The policy of a git LFS transfer over https, the one run of curl and git that looks up names itself (SEC-071, SEC-101): the remote's policy
/// and the files of the name lookup.
fn lfs_policy(dir: &Path) -> Policy {
    use crate::sandbox::policies::git::{self, GitRun, Remote};
    let none = |_: &str| -> Option<std::ffi::OsString> { None };
    let (vault, tmp) = (dir.join("vault"), dir.join("tmp"));
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &tmp, env: &none };
    let mut policy = git::remote(&run, &Remote::Web(443));
    git::lfs_transfer(&mut policy, &run);
    policy
}

// spec: SEC-060, SEC-101
#[test]
fn sec_060_names_are_resolved_and_the_resolver_files_read_under_the_lfs_policy_with_the_roots_hidden_and_not_under_curls() {
    if !can_hide() {
        return;
    }
    use crate::sandbox::curl::{curl, Fetch};
    let fetch = Fetch { url: "https://example.org/", output_dir: None, timeout: std::time::Duration::from_secs(5), max_bytes: None, read_also: &[] };
    let d = desktop("sandbox-resolve");
    let policy = lfs_policy(&d.dir);
    if !free("resolve:localhost") {
        eprintln!("skipping the lookup: this system cannot resolve localhost at all");
    } else {
        assert!(attempt_narrow(&policy, "resolve:localhost"), "localhost is resolved under {:?}", policy.unix_sockets);
    }
    // the resolver's files are the LFS transfer's alone: curl and the other git runs have the broker, which resolves for them
    if std::fs::read("/etc/hosts").is_ok() {
        assert!(attempt_narrow(&policy, "read:/etc/hosts"), "the lookup's own files are read");
        assert!(!attempt_narrow(&curl(&fetch), "read:/etc/hosts"), "a curl run has no resolver file");
    }
    // /etc/resolv.conf is a link into /run/systemd/resolve on a system with systemd-resolved, and `/run` is a hidden root
    if std::fs::read("/etc/resolv.conf").is_ok() {
        assert!(attempt_narrow(&policy, "read:/etc/resolv.conf"), "the resolver's file is read ({:?})", std::fs::read_link("/etc/resolv.conf"));
        assert!(!attempt_narrow(&curl(&fetch), "read:/etc/resolv.conf"), "a curl run cannot read the resolver's file");
    }
    // and in the same run the desktop's sockets are not reached
    let got = reached(&policy, &d.others);
    assert!(got.iter().all(|r| !r), "{got:?}");
}

// spec: SEC-060, SEC-101
#[test]
fn sec_060_a_public_name_is_resolved_under_the_lfs_policy_with_the_roots_hidden() {
    if !can_hide() {
        eprintln!("SKIPPED: no Landlock, or no user and mount namespaces (see the line above)");
        return;
    }
    if !free("resolve:github.com") {
        eprintln!("SKIPPED: github.com does not resolve outside the sandbox either (no network)");
        return;
    }
    let d = desktop("sandbox-resolve-public");
    let policy = lfs_policy(&d.dir);
    assert!(attempt_narrow(&policy, "resolve:github.com"), "github.com is resolved under {:?}", policy.unix_sockets);
}

// spec: SEC-060
#[test]
fn sec_060_a_program_that_starts_in_a_hidden_root_works_in_its_folder_again_and_reads_and_writes_what_its_policy_names() {
    if !can_hide() {
        return;
    }
    let d = desktop("sandbox-cwd");
    let (work, given, other) = (d.dir.join("h").join("work"), d.dir.join("h").join("given"), d.dir.join("h").join("other"));
    for p in [&work, &given, &other] {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(given.join("a.txt"), "a").unwrap();
    std::fs::write(other.join("b.txt"), "b").unwrap();
    let policy = Policy { read: vec![given.clone()], write: vec![work.clone()], unix_sockets: vec![d.allowed.clone()], ..Policy::default() };
    let read = |p: PathBuf| attempt(&policy, &format!("read:{}", p.display())).0;
    assert!(read(given.join("a.txt")), "a read folder is there");
    assert!(!read(other.join("b.txt")), "another folder of the hidden root is not");
    assert!(attempt(&policy, &format!("write:{}", work.join("out.txt").display())).0 && work.join("out.txt").exists(), "the write folder is written, in the real folder");
    // the working directory is the one the caller set, seen through the new tree
    let exe = std::env::current_exe().unwrap();
    let mut run = policy.clone();
    run.read.extend([exe.clone(), "/usr".into(), "/lib".into(), "/lib64".into(), "/etc".into(), "/proc/self".into()]);
    let mut cmd = crate::program::confined(&exe, &run);
    cmd.current_dir(&work).args(["--exact", "sandbox_tests::sec_037_child_of_the_sandbox_tests", "--nocapture", "--test-threads=1"]).env(TRY, "write:relative.txt");
    assert!(cmd.output().unwrap().status.success(), "a file with a relative name is made in the working directory");
    assert!(work.join("relative.txt").exists());
}

// spec: SEC-060
#[test]
fn sec_060_a_place_reached_through_a_link_below_a_hidden_root_works_under_the_name_it_was_given() {
    if !can_hide() {
        return;
    }
    let d = desktop("sandbox-link");
    let (home, outside) = (d.dir.join("h"), d.dir.join("outside"));
    std::fs::create_dir_all(home.join("target/work")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("f.txt"), "f").unwrap();
    // an absolute link to a folder of the same root, a relative one, a link to a link, and a link out of the root
    std::os::unix::fs::symlink(home.join("target"), home.join("abs")).unwrap();
    std::os::unix::fs::symlink("target", home.join("rel")).unwrap();
    std::os::unix::fs::symlink("rel", home.join("chain")).unwrap();
    std::os::unix::fs::symlink(&outside, home.join("out")).unwrap();
    for through in ["abs", "rel", "chain"] {
        let work = home.join(through).join("work");
        let policy = Policy { write: vec![work.clone()], unix_sockets: vec![d.allowed.clone()], ..Policy::default() };
        let file = work.join(format!("{through}.txt"));
        assert!(attempt(&policy, &format!("write:{}", file.display())).0, "{through}: the write folder is there under the name it was given");
        assert!(home.join("target/work").join(format!("{through}.txt")).exists(), "{through}: written in the real folder");
    }
    let policy = Policy { read: vec![home.join("out")], unix_sockets: vec![d.allowed.clone()], ..Policy::default() };
    assert!(attempt(&policy, &format!("read:{}", home.join("out/f.txt").display())).0, "a link that leads out of the root is there too");
}

// spec: SEC-060
#[test]
fn sec_060_the_policy_of_a_remote_operation_reaches_the_askpass_channel_and_the_agent_and_no_other_socket() {
    if !can_hide() {
        return;
    }
    use crate::sandbox::policies::git::{self, GitRun, Remote};
    let d = desktop("sandbox-remote-sockets");
    let _only = crate::git::askpass_channel_tests::GLOBAL_CHANNEL.lock().unwrap_or_else(|e| e.into_inner());
    let lease = crate::git::askpass_channel::lease().expect("this process can make the askpass channel");
    let channel = lease.env().into_iter().find(|(k, _)| k == crate::git::askpass_channel::CHANNEL_ENV).map(|(_, v)| PathBuf::from(v)).unwrap();
    let socket = std::fs::read_dir(&channel).unwrap().next().expect("the channel has its socket").unwrap().path();
    let (vault, tmp) = (d.dir.join("vault"), d.dir.join("tmp"));
    let agent = d.allowed.clone();
    let env = move |name: &str| -> Option<std::ffi::OsString> { (name == "SSH_AUTH_SOCK").then(|| agent.clone().into_os_string()) };
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &tmp, env: &env };
    let mut paths = vec![socket.clone(), d.allowed.clone()];
    paths.extend(d.others.iter().cloned());
    for remote in [Remote::Ssh(None), Remote::Web(443), Remote::Unknown] {
        let policy = git::remote(&run, &remote);
        let got = reached(&policy, &paths);
        assert_eq!(got, [true, true, false, false, false, false, false], "{remote:?}: the askpass socket and the agent, no other");
    }
    drop(lease);
}

// spec: SEC-061
#[test]
fn sec_061_the_support_text_says_when_the_desktops_sockets_are_reachable() {
    let all = support();
    if can_hide() {
        assert!(all.how.contains("the desktop's sockets hidden"), "{all:?}");
    } else if available() {
        assert!(all.missing.as_deref().is_some_and(|m| m.contains("unix sockets of the desktop are reachable: user namespaces are off")), "{all:?}");
        assert!(all.describe().starts_with("partly confined"), "{}", all.describe());
    }
}

// spec: SEC-060
#[test]
fn sec_060_ssh_still_reads_its_included_system_configuration_in_the_namespace_that_hides_the_desktop() {
    if !can_hide() {
        return;
    }
    let ssh = Path::new("/usr/bin/ssh");
    let included = std::fs::read_dir("/etc/ssh/ssh_config.d").is_ok_and(|mut d| d.next().is_some());
    if !ssh.is_file() || !included {
        eprintln!("skipping: no ssh, or nothing in /etc/ssh/ssh_config.d to check the owner of");
        return;
    }
    // every file of the real root is owned by nobody in a user namespace, and ssh refuses an included file that neither root nor the user owns
    let d = desktop("sandbox-ssh-config");
    let mut policy = Policy { unix_sockets: vec![d.allowed.clone()], ..Policy::default() };
    policy.read.extend(["/usr", "/lib", "/lib64", "/etc", "/proc"].map(PathBuf::from));
    policy.write.push("/dev/null".into());
    let out = crate::program::confined(ssh, &policy).args(["-G", "localhost"]).stdin(std::process::Stdio::null()).output().unwrap();
    assert!(out.status.success(), "ssh -G: {}", String::from_utf8_lossy(&out.stderr));
}

// spec: SEC-060, SEC-062
#[test]
fn sec_060_a_confined_program_may_not_write_a_core_file_whatever_its_budget_says() {
    if !available() {
        return;
    }
    assert!(attempt(&Policy::default(), "nocore").0, "no budget: the core limit is 0 all the same");
    assert!(attempt(&Policy { budget: Budget { cpu_secs: Some(30), ..Budget::default() }, ..Policy::default() }, "nocore").0, "a budget of other limits: still 0");
}

// spec: SEC-060
#[test]
fn sec_060_a_confined_remote_operation_cannot_write_the_ssh_configuration_it_includes_nor_the_folder_of_its_copy() {
    if !can_hide() {
        return;
    }
    use crate::sandbox::policies::git::{self, GitRun, Remote};
    let included = std::fs::read_dir("/etc/ssh/ssh_config.d").is_ok_and(|mut d| d.next().is_some());
    if !included {
        eprintln!("skipping: nothing in /etc/ssh/ssh_config.d");
        return;
    }
    let d = desktop("sandbox-sshconf-ro");
    let (vault, tmp) = (d.dir.join("vault"), d.dir.join("tmp"));
    let none = |_: &str| -> Option<std::ffi::OsString> { None };
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &tmp, env: &none };
    let mut policy = git::remote(&run, &Remote::Ssh(None));
    let copies = crate::fsutil::private_temp_root("shale-sshconf").unwrap();
    assert!(!policy.write.iter().any(|w| copies.starts_with(w) || w.starts_with(&copies)), "no policy writes the folder of the copies: {:?}", policy.write);
    // the child is armed with the policy plus the write the test would need if the bind were not read only
    policy.write.push("/etc/ssh/ssh_config.d".into());
    let target = Path::new("/etc/ssh/ssh_config.d/99-planted.conf");
    assert!(!attempt(&policy, &format!("write:{}", target.display())).0 && !target.exists(), "the bound folder is read only");
}

// spec: SEC-060
#[test]
fn sec_060_ssh_reads_the_whole_system_configuration_chain_under_the_hiding_of_a_git_remote_policy() {
    if !can_hide() {
        return;
    }
    use crate::sandbox::policies::git::{self, GitRun, Remote};
    let ssh = Path::new("/usr/bin/ssh");
    if !ssh.is_file() || !Path::new("/etc/ssh/ssh_config").is_file() {
        eprintln!("skipping: no ssh or no system ssh_config");
        return;
    }
    let d = desktop("sandbox-ssh-chain");
    let (vault, tmp) = (d.dir.join("vault"), d.dir.join("tmp"));
    let none = |_: &str| -> Option<std::ffi::OsString> { None };
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &tmp, env: &none };
    // the policy of a push over ssh (it hides the roots, so the user namespace is there and every file of /etc is owned by nobody)
    let policy = git::remote(&run, &Remote::Ssh(None));
    let out = crate::program::confined(ssh, &policy).args(["-G", "localhost"]).env("HOME", &d.dir).stdin(std::process::Stdio::null()).output().unwrap();
    assert!(out.status.success(), "ssh -G with the real /etc/ssh: {}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("hostname localhost"), "{}", String::from_utf8_lossy(&out.stdout));
}

/// A regular file of `/etc` (not a link into a folder the policy reads) that anyone may read and that no policy of curl or git lists (SEC-101), if this system has one.
fn unlisted_etc_file() -> Option<PathBuf> {
    ["/etc/hostname", "/etc/fstab", "/etc/shells", "/etc/profile", "/etc/issue"].iter().map(PathBuf::from).find(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file()) && std::fs::read(p).is_ok())
}

// spec: SEC-101
#[test]
fn sec_101_the_curl_policy_cannot_open_an_unlisted_file_of_etc_and_opens_what_it_lists() {
    if !available() {
        eprintln!("skipping: this kernel has no Landlock");
        return;
    }
    use crate::sandbox::curl::{curl, Fetch};
    let fetch = Fetch { url: "https://example.org/", output_dir: None, timeout: std::time::Duration::from_secs(5), max_bytes: None, read_also: &[] };
    let policy = curl(&fetch);
    let Some(file) = unlisted_etc_file() else {
        eprintln!("skipping: no readable, unlisted file in /etc to try");
        return;
    };
    let read = |f: &Path| attempt_narrow(&policy, &format!("read:{}", f.display()));
    assert!(attempt(&Policy::default(), &format!("read:{}", file.display())).0, "with /etc whole the file opens (the test's own control)");
    assert!(!read(&file), "{} is not one of the entries of curl, so it does not open", file.display());
    // what the policy lists opens (the program started at all, and the certificates are there for curl)
    if Path::new("/etc/ld.so.cache").is_file() {
        assert!(read(Path::new("/etc/ld.so.cache")), "the loader's cache is read by every run");
    }
    let store = ["/etc/ssl/certs", "/etc/pki/tls/certs", "/etc/ssl/cert.pem", "/etc/pki/ca-trust"].iter().map(Path::new).find(|p| p.exists());
    match store {
        Some(store) if store.is_dir() => assert!(attempt_narrow(&policy, &format!("list:{}", store.display())), "the certificate folder {} is listed", store.display()),
        Some(store) => assert!(read(store), "the certificate file {} is read", store.display()),
        None => eprintln!("no certificate store in /etc on this system: only the half that refuses is checked"),
    }
}

// spec: SEC-101
#[test]
fn sec_101_a_local_git_run_writes_the_local_time_zone_with_only_the_entries_of_its_policy() {
    use crate::sandbox::policies::git::{self, GitRun};
    if !available() {
        eprintln!("skipping: this kernel has no Landlock");
        return;
    }
    let Some(program) = crate::program::find_in("git", &crate::program::search_dirs(&[])) else {
        eprintln!("skipping: git is not installed");
        return;
    };
    let dir = test_dir::TestDir::new("etc-git-zone");
    let (vault, tmp) = (dir.join("vault"), dir.join("tmp"));
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::create_dir_all(&tmp).unwrap();
    let env = |name: &str| -> Option<std::ffi::OsString> { matches!(name, "GIT_CONFIG_SYSTEM" | "GIT_CONFIG_GLOBAL").then(|| "/dev/null".into()) };
    let policy = git::local(&GitRun { program: &program, dir: &vault, git_dirs: &[], temp: &tmp, env: &env });
    // the time zone that `git var` puts after the time of an identity: it comes from `/etc/localtime` (or `TZ`)
    let zone = |confined: bool| -> Option<String> {
        let mut cmd = if confined { crate::program::confined(&program, &policy) } else { crate::program::unconfined(&program, crate::program::Why::TestOnly) };
        cmd.args(["var", "GIT_COMMITTER_IDENT"]).current_dir(&vault).env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_SYSTEM", "/dev/null");
        let out = cmd.output().ok().filter(|o| o.status.success())?;
        String::from_utf8_lossy(&out.stdout).split_whitespace().last().map(str::to_string)
    };
    let (free_zone, kept) = (zone(false), zone(true));
    assert!(free_zone.is_some() && kept.is_some(), "git var ran: {free_zone:?} {kept:?}");
    assert_eq!(kept, free_zone, "a confined git writes the zone of this computer, not UTC");
}

const NODUMP: &str = "SHALE_SANDBOX_NODUMP";

/// The not-dumpable parent (SEC-060): makes itself non-dumpable like Shale does, then starts the confined child that
/// `SHALE_SANDBOX_NODUMP` names (`uid-hidden`: the curl policy, with the hidden roots; `uid-offline`: a policy without
/// network or sockets; `resolve:<name>`: a lookup under the curl policy) and ends with 0 when that child worked.
/// Without the variable it is a test that passes. It is a process of its own because `cargo test` runs the tests as
/// threads of one process, and the dumpable flag of that process must stay as it is.
#[test]
fn sec_060_child_of_the_not_dumpable_tests() {
    let Ok(mode) = std::env::var(NODUMP) else { return };
    // SAFETY: `prctl` with `PR_SET_DUMPABLE` takes plain integers; `getuid` cannot fail
    let uid = unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        libc::getuid()
    };
    use crate::sandbox::curl::{curl, Fetch};
    let fetch = Fetch { url: "https://example.org/", output_dir: None, timeout: std::time::Duration::from_secs(5), max_bytes: None, read_also: &[] };
    let worked = match mode.split_once(':') {
        Some(("resolve", name)) => attempt(&curl(&fetch), &format!("resolve:{name}")).0,
        _ if mode == "uid-hidden" => attempt(&curl(&fetch), &format!("uid:{uid}")).0,
        _ => attempt(&Policy::default(), &format!("uid:{uid}")).0,
    };
    // nothing of the start made this process dumpable: only the fresh image that confines the program is (it holds no secret)
    // SAFETY: `prctl` with `PR_GET_DUMPABLE` takes plain integers
    let dumpable = unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) };
    assert_eq!(dumpable, 0, "the not dumpable parent is still not dumpable after it started a confined program");
    std::process::exit(i32::from(!worked));
}

/// Whether the confined child of `mode` worked under a parent that is not dumpable.
fn not_dumpable(mode: &str) -> bool {
    let exe = std::env::current_exe().unwrap();
    Command::new(exe).args(["--exact", "sandbox_tests::sec_060_child_of_the_not_dumpable_tests", "--nocapture", "--test-threads=1"]).env(NODUMP, mode).output().unwrap().status.success()
}

// spec: SEC-060
#[test]
fn sec_060_a_confined_program_keeps_its_own_user_when_shale_is_not_dumpable() {
    if !can_hide() {
        return;
    }
    assert!(not_dumpable("uid-hidden"), "with the roots hidden the program runs as the real user, not as the unmapped 65534");
    if can_stop_network() {
        assert!(not_dumpable("uid-offline"), "in a network namespace of its own, too");
    }
}

// spec: SEC-060
#[test]
fn sec_060_names_are_resolved_under_the_curl_policy_when_shale_is_not_dumpable() {
    if !can_hide() {
        return;
    }
    if free("resolve:localhost") {
        assert!(not_dumpable("resolve:localhost"), "localhost is resolved: the resolver's files are there in the hidden /run");
    } else {
        eprintln!("skipping the lookup: this system cannot resolve localhost at all");
    }
    if !free("resolve:github.com") {
        eprintln!("SKIPPED: github.com does not resolve outside the sandbox either (no network)");
        return;
    }
    assert!(not_dumpable("resolve:github.com"), "a public name is resolved");
}

// spec: SEC-061
#[test]
fn sec_061_the_support_line_names_the_lfs_exception_on_every_system() {
    use crate::sandbox::{with_lfs_exception, Support, LFS_EXCEPTION};
    let whole = Support { files: true, network: true, how: "AppContainer".into(), missing: None };
    let line = with_lfs_exception(whole);
    assert_eq!((line.missing.as_deref(), line.how.as_str()), (None, "AppContainer; git LFS transfers keep their own network until #1244"));
    assert!(line.how.ends_with(LFS_EXCEPTION) && line.describe().starts_with("confined (AppContainer; git LFS"), "{}", line.describe());
    assert!(!crate::sandbox::support().describe().contains("broker is missing"), "no system says the broker is missing (Windows has it since #1250)");
}
