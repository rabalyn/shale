//! The broker of one run (SEC-067, SEC-071, SEC-072): how the program announces itself, and that nothing runs with a network when the
//! broker cannot start.

use super::*;
#[cfg(target_os = "linux")]
use std::os::fd::{FromRawFd, OwnedFd};

// spec: SEC-072
#[cfg(unix)]
#[test]
fn sec_072_the_peer_line_written_between_the_fork_and_the_exec_is_the_one_of_the_protocol() {
    for pid in [1u32, 42, 4242, 4_194_304, u32::MAX] {
        let mut buf = [0u8; 24];
        let len = peer_line(pid, &mut buf);
        let mut expected = Vec::new();
        broker::write_peer(&mut expected, pid).unwrap();
        assert_eq!(&buf[..len], expected.as_slice(), "pid {pid}");
    }
}

/// The number the pipe of [`sec_072_the_process_id_reaches_the_broker_whatever_number_its_pipe_has`] is put on, in its own process.
#[cfg(target_os = "linux")]
const PIPE_AT: &str = "SHALE_TEST_BROKER_PIPE_AT";

// spec: SEC-072
#[cfg(target_os = "linux")]
#[test]
fn sec_072_the_process_id_reaches_the_broker_whatever_number_its_pipe_has() {
    if let Ok(at) = std::env::var(PIPE_AT) {
        return start_with_the_pipe_at(at.parse().unwrap());
    }
    // a process of its own for each number: the numbers below are not free to take in a process that runs other tests
    for at in [0, 1, 2, confine_exec::PAYLOAD_FD] {
        let said = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "program::brokered::tests::sec_072_the_process_id_reaches_the_broker_whatever_number_its_pipe_has", "--test-threads=1"])
            .env(PIPE_AT, at.to_string())
            .output()
            .unwrap();
        assert!(said.status.success(), "pipe at {at}: {}{}", String::from_utf8_lossy(&said.stdout), String::from_utf8_lossy(&said.stderr));
    }
}

/// A run whose broker pipe is at `at` when the run is made: the confined program starts and the pipe is told its process id.
#[cfg(target_os = "linux")]
fn start_with_the_pipe_at(at: RawFd) {
    let (mut read, write) = std::io::pipe().expect("a pipe");
    // SAFETY: descriptors of this process, which runs this test only; what was at `at` is put back below
    let (saved, moved) = unsafe { (libc::dup(at), libc::dup2(write.as_raw_fd(), at)) };
    assert_eq!(moved, at);
    drop(write);
    let dir = test_dir::TestDir::new("broker-pipe-at");
    let child = Command::new("cat").stdin(Stdio::null()).stdout(Stdio::null()).spawn().expect("a child that stands for the broker");
    // SAFETY: the descriptor just made at `at`, owned from here on
    let pipe = ChildStdin::from(unsafe { OwnedFd::from_raw_fd(at) });
    let run = Arc::new(Run::new(child, pipe, &dir, dir.join("socket")).expect("a run"));
    let policy = crate::sandbox::Policy { read: ["/usr", "/lib", "/lib64", "/bin"].map(PathBuf::from).to_vec(), ..Default::default() };
    let mut cmd = crate::program::confined("true", &policy);
    attach(&mut cmd, &run);
    // SAFETY: `F_GETFD` only asks whether the descriptor is open
    let held = unsafe { libc::fcntl(confine_exec::PAYLOAD_FD, libc::F_GETFD) };
    let started = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    // SAFETY: as above
    unsafe {
        if saved >= 0 {
            libc::dup2(saved, at);
            libc::close(saved);
        }
    }
    let mut child = started.unwrap_or_else(|e| panic!("the program starts: {e}"));
    let pid = child.id();
    child.wait().unwrap();
    drop((cmd, run));
    let mut said = String::new();
    read.read_to_string(&mut said).unwrap();
    assert_eq!(said, format!("peer {pid}\n"));
    assert!(held >= 0, "the number the policy is put on is taken while the program starts");
}

// spec: SEC-067, SEC-071
#[test]
fn sec_067_a_broker_that_cannot_start_is_an_error_with_a_reason_and_leaves_nothing_behind() {
    let missing = std::env::temp_dir().join("shale-no-such-broker-program-brokered");
    let link = Link::new("test", crate::grant::Grant::new().own("127.0.0.1", &[1]));
    let before = std::fs::read_dir(crate::fsutil::private_temp_root("shale-broker").unwrap()).map_or(0, Iterator::count);
    let e = start_with(&missing, &link).err().expect("no broker, no run");
    assert!(e.contains("connection broker"), "{e}");
    let after = std::fs::read_dir(crate::fsutil::private_temp_root("shale-broker").unwrap()).map_or(0, Iterator::count);
    assert!(after <= before, "the endpoint folder of the failed start is removed: {before} then {after}");
}

// spec: SEC-103
#[test]
fn sec_103_a_folder_of_any_name_is_usable_and_a_path_that_is_none_is_refused() {
    for good in ["/run/user/1000/shale-broker-1000/12-0/s.sock", "/home/Jane Doe/tmp ü/s.sock", "/tmp/a%20b?c#d/s.sock", "/tmp/o'Brien \"x\" $y/s.sock"] {
        assert!(usable_text(good, false), "{good}");
    }
    for bad in ["relative/s.sock", "", "/tmp/a\nb/s.sock", "/tmp/a\0b"] {
        assert!(!usable_text(bad, false), "{bad:?}");
    }
    let tail = r"\AppData\Local\Temp\shale-broker-user\12-0\e1\broker.sock";
    for name in ["someone", "RUNNER~1", "Jane Doe", "Jürgen", "o'Brien", "a&b%c", "x(1)#;=!,"] {
        assert!(usable_text(&format!(r"C:\Users\{name}{tail}"), true), "{name}");
    }
    for bad in [r"relative\s.sock", r"\\server\share\s.sock", r"\\?\C:\a\s.sock", "C:/a/s.sock", r"C:\", r"C:\a?b\s.sock", "C:\\a\"b\\s.sock", r"C:\a:b\s.sock", "C:\\a\rb"] {
        assert!(!usable_text(bad, true), "{bad:?}");
    }
}

// spec: SEC-103
#[test]
fn sec_103_an_endpoint_outside_its_folder_is_refused_with_the_path_in_the_reason() {
    let dir = std::env::temp_dir().join("Jane Doe ~1").join("run");
    assert_eq!(refuse_endpoint(&dir.join("e0").join("broker.sock"), &dir), None);
    for out in [std::env::temp_dir().join("broker.sock"), dir.clone(), dir.join("..").join("broker.sock"), dir.with_file_name("run2").join("broker.sock")] {
        let why = refuse_endpoint(&out, &dir).unwrap_or_default();
        assert!(why.contains("not inside its own folder") && why.contains(&out.display().to_string()), "{why}");
    }
}

/// A folder name with what a URL, a shell and a profile folder of Windows may hold. Windows forbids `" : * ?` in names.
///
/// Without `ü` on Linux: a curl built with libidn2 (8.5.0 of Ubuntu 24.04) converts the whole `localhost/<path>` like a host name and refuses that letter (#2062).
const ODD_NAME: &str = if cfg!(windows) {
    "ü o'B %41&;~1#(x)"
} else if cfg!(target_os = "linux") {
    "o'B %41&;~1#?:\"$"
} else {
    "ü o'B %41&;~1#?:\"$"
};

/// Run `cmd`, a program told to use the proxy socket that `listener` holds, and give the first byte it sends: `None` when the program
/// ended without ever connecting.
fn first_byte_at(listener: &crate::broker::UnixListener, mut cmd: Command) -> Option<u8> {
    listener.set_nonblocking(true).unwrap();
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    loop {
        // the program waits for the answer to its greeting, so one that connected is still running
        if let Ok((mut stream, _)) = listener.accept() {
            stream.set_nonblocking(false).unwrap();
            let mut first = [0u8; 1];
            stream.read_exact(&mut first).unwrap();
            drop(stream);
            child.wait().unwrap();
            return Some(first[0]);
        }
        if child.try_wait().unwrap().is_some() {
            return listener.accept().ok().map(|_| 0);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

// spec: SEC-103, SEC-071
#[test]
fn sec_103_curl_and_git_reach_a_socket_in_a_folder_of_any_name() {
    let root = test_dir::TestDir::for_sockets("brk-odd");
    let folder = root.join(ODD_NAME);
    std::fs::create_dir(&folder).unwrap();
    let socket = folder.join("s.sock");
    assert!(is_usable(&socket), "{}", socket.display());
    let listener = crate::broker::UnixListener::bind(&socket).unwrap_or_else(|e| panic!("no socket at {}: {e}", socket.display()));

    let mut curl = Command::new("curl");
    curl.arg("-q").args(crate::sandbox::curl::proxy_args(&socket)).arg("http://example.invalid/");
    assert_eq!(first_byte_at(&listener, curl), Some(5), "curl speaks SOCKS5 to {}", socket.display());

    let mut git = Command::new("git");
    crate::sandbox::policies::git::through_broker(&mut git, &socket);
    git.args(["ls-remote", "https://example.invalid/x.git"]).current_dir(&*root).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", root.join("no-config")).env("GIT_TERMINAL_PROMPT", "0");
    assert_eq!(first_byte_at(&listener, git), Some(5), "git speaks SOCKS5 to {}", socket.display());
}

// spec: SEC-067
#[cfg(unix)]
#[test]
fn sec_067_a_long_temp_folder_leaves_the_endpoint_for_a_short_one_and_the_socket_path_fits() {
    // a temp folder as long as macOS's `/var/folders/…/T/` or a test's own (#1248): the endpoint goes to the next base
    let dir = test_dir::TestDir::new("broker-long-tmp");
    let long = dir.join("a-temp-folder-that-is-far-too-long-for-the-path-of-a-unix-socket-0123456789abcdef");
    std::fs::create_dir_all(&long).unwrap();
    let made = make_dir_in(&[long.clone(), PathBuf::from("/tmp")]).unwrap();
    assert!(!made.starts_with(&long), "the long folder is passed over: {}", made.display());
    assert!(made.as_os_str().len() <= crate::broker::max_dir_bytes(), "{}", made.display());
    std::fs::remove_dir(&made).unwrap();
    // only a long one: an error that says so, and nothing is made
    let err = make_dir_in(std::slice::from_ref(&long)).unwrap_err();
    assert!(err.contains("too long for a socket path"), "{err}");
    assert!(std::fs::read_dir(long.join(format!("shale-broker-{}", unsafe { libc::geteuid() }))).unwrap().next().is_none());
}

// spec: SEC-067
#[cfg(unix)]
#[test]
fn sec_067_the_last_place_for_the_endpoint_is_the_short_tmp_whatever_the_temp_folder_is() {
    let bases = bases();
    assert_eq!(bases.last().map(PathBuf::as_path), Some(Path::new("/tmp")));
    assert!(bases.contains(&crate::userdirs::temp_dir()));
}

// spec: SEC-067
#[cfg(windows)]
#[test]
fn sec_067_on_windows_the_endpoint_goes_in_the_temp_folder_on_its_drive() {
    // the tests have a temp folder of their own, so the process's own `%TEMP%` follows it; outside the tests they are one folder
    assert_eq!(bases(), vec![crate::userdirs::temp_dir(), std::env::temp_dir()]);
    assert!(bases().iter().all(|b| b.is_absolute() && b.components().next().is_some_and(|c| matches!(c, std::path::Component::Prefix(_)))), "on a drive: {:?}", bases());
}

// spec: SEC-104
#[test]
fn sec_104_a_leftover_folder_with_this_process_number_is_passed_over_and_left_as_it_is() {
    let dir = test_dir::TestDir::new("broker-leftover");
    let pid = std::process::id();
    for n in 0..3 {
        let old = dir.join(format!("{pid}-{n}"));
        crate::fsutil::create_private_dir_new(&old).unwrap();
        crate::fsutil::create_new(&old.join("kept"), b"leftover").unwrap();
    }
    let next = AtomicU64::new(0);
    let made = create_numbered(&dir, &next, usize::MAX).unwrap();
    assert_eq!(made, Numbered::Made(dir.join(format!("{pid}-3"))));
    assert_eq!(std::fs::read_dir(dir.join(format!("{pid}-3"))).unwrap().count(), 0, "a new folder");
    for n in 0..3 {
        assert_eq!(crate::fsutil::read(dir.join(format!("{pid}-{n}")).join("kept")).unwrap(), b"leftover", "{n} is untouched");
    }
}

// spec: SEC-104
#[test]
fn sec_104_when_every_name_is_taken_the_error_says_so_and_nothing_is_touched() {
    let dir = test_dir::TestDir::new("broker-all-taken");
    let pid = std::process::id();
    for n in 0..u64::from(MAX_NAMES) {
        crate::fsutil::create_private_dir_new(&dir.join(format!("{pid}-{n}"))).unwrap();
    }
    let err = create_numbered(&dir, &AtomicU64::new(0), usize::MAX).unwrap_err();
    assert!(err.contains("names in") && err.contains("are taken"), "{err}");
    assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), MAX_NAMES as usize, "nothing was made or removed");
}
