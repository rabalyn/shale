//! The sandbox of the programs the TeX export starts (SEC-037), against the kernel: a program (this test program
//! again, told what to try by `SHALE_SANDBOX_TRY`) is started confined and says with its exit code what it could
//! do. The tests skip with a printed note on a kernel without Landlock.

use crate::sandbox::{abi, available, can_stop_network, support, Budget, Env, Policy};
use std::net::{TcpListener, UdpSocket};
use std::path::Path;
use std::process::Command;

const TRY: &str = "SHALE_SANDBOX_TRY";

/// The child: does what `SHALE_SANDBOX_TRY` says (`read:<file>`, `write:<file>`, `connect:<port>`, `bigwrite:<file>`, `env:<name>`, `abstract:<name>`, `unixsock:<path>`, `socketpair`, `uring`, `signal:<pid>`) and ends the
/// process with 0 when it worked and 1 when it did not. Without the variable it is a test that passes.
#[test]
fn sec_037_child_of_the_sandbox_tests() {
    let Ok(what) = std::env::var(TRY) else { return };
    let (kind, arg) = what.split_once(':').unwrap_or((&what, ""));
    let worked = match kind {
        "read" => std::fs::read(arg).is_ok(),
        "list" => std::fs::read_dir(arg).is_ok(),
        "write" => std::fs::write(arg, b"x").is_ok(),
        "udp" => UdpSocket::bind(("127.0.0.1", 0)).and_then(|s| s.send_to(b"x", ("127.0.0.1", arg.parse::<u16>().unwrap()))).is_ok(),
        "connect" => std::net::TcpStream::connect(("127.0.0.1", arg.parse::<u16>().unwrap())).is_ok(),
        "bigwrite" => std::fs::write(arg, vec![7u8; 1 << 20]).is_ok(),
        "env" => std::env::var_os(arg).is_some(),
        "unixsock" => std::os::unix::net::UnixStream::connect(arg).is_ok(),
        "abstract" => {
            use std::os::linux::net::SocketAddrExt;
            std::os::unix::net::SocketAddr::from_abstract_name(arg).and_then(|a| std::os::unix::net::UnixStream::connect_addr(&a)).is_ok()
        }
        "unixsock" => std::os::unix::net::UnixStream::connect(arg).is_ok(),
        "socketpair" => std::os::unix::net::UnixStream::pair().is_ok(),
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
    let exe = std::env::current_exe().unwrap();
    let mut policy = policy.clone();
    // the program itself, with the libraries it stands on
    policy.read.extend([exe.clone(), "/usr".into(), "/lib".into(), "/lib64".into(), "/etc".into(), "/proc/self".into()]);
    let mut cmd = crate::program::confined(&exe, &policy);
    cmd.args(["--exact", "sandbox_tests::sec_037_child_of_the_sandbox_tests", "--nocapture", "--test-threads=1"]).env(TRY, what);
    let confined = support().files;
    let status = cmd.output().unwrap().status;
    (status.success(), confined)
}

// spec: SEC-037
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
    let dir = test_dir::TestDir::new("sandbox-pathsock");
    let path = dir.join("s.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let what = format!("unixsock:{}", path.display());
    assert!(free(&what), "the socket can be reached without a sandbox");
    // Landlock does not govern connect() to a pathname socket (SEC-B13 I-14): the seccomp filter refuses the socket
    assert!(!attempt(&Policy::default(), &what).0, "a socket of a path outside the policy is not reached");
    // with the network allowed too: still no unix socket
    assert!(!attempt(&Policy { network: true, ..Policy::default() }, &what).0, "the network does not give a unix socket");
    // the control: a policy that opts in reaches it, so the refusal above is the filter's and not a broken probe
    assert!(attempt(&Policy { unix_sockets: true, ..Policy::default() }, &what).0, "a policy with unix_sockets reaches the socket");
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
    assert!(attempt(&Policy { unix_sockets: true, ..Policy::default() }, "uring").0, "a policy with unix_sockets is not filtered");
}
