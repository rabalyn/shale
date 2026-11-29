//! The sandbox of the programs the TeX export starts (SEC-037), against the kernel: a program (this test program
//! again, told what to try by `SHALE_SANDBOX_TRY`) is started confined and says with its exit code what it could
//! do. The tests skip with a printed note on a kernel without Landlock.

use crate::sandbox::{available, can_stop_network, confine, Policy};
use std::net::{TcpListener, UdpSocket};
use std::path::Path;
use std::process::Command;

const TRY: &str = "SHALE_SANDBOX_TRY";

/// The child: does what `SHALE_SANDBOX_TRY` says (`read:<file>`, `write:<file>`, `connect:<port>`) and ends the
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
        _ => false,
    };
    std::process::exit(if worked { 0 } else { 1 });
}

/// Run the child confined by `policy` with `what`; whether it worked and whether the sandbox was there.
fn attempt(policy: &Policy, what: &str) -> (bool, bool) {
    let exe = std::env::current_exe().unwrap();
    let mut cmd = Command::new(&exe);
    cmd.args(["--exact", "sandbox_tests::sec_037_child_of_the_sandbox_tests", "--nocapture", "--test-threads=1"]).env(TRY, what);
    let mut policy = policy.clone();
    // the program itself, with the libraries it stands on
    policy.read.extend([exe, "/usr".into(), "/lib".into(), "/lib64".into(), "/etc".into(), "/proc/self".into()]);
    let confined = confine(&mut cmd, &policy);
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
    let policy = Policy { read: vec![given.clone()], write: vec![work.clone()], network: false };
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
