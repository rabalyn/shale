//! The broker of one run (SEC-067, SEC-071, SEC-072): how the program announces itself, and that nothing runs with a network when the
//! broker cannot start.

use super::*;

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

// spec: SEC-067
#[cfg(unix)]
#[test]
fn sec_067_a_socket_path_curl_cannot_take_is_refused() {
    assert!(is_plain(Path::new("/run/user/1000/shale-broker-1000/12-0/s.sock")));
    for bad in ["relative/s.sock", "/tmp/with space/s.sock", "/tmp/a%20b/s.sock", "/tmp/a?b/s.sock", "/tmp/ü/s.sock"] {
        assert!(!is_plain(Path::new(bad)), "{bad}");
    }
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
fn sec_067_a_windows_socket_path_curl_and_git_cannot_take_is_refused() {
    assert!(is_plain(Path::new(r"C:\Users\someone\AppData\Local\Temp\shale-broker-x\12-0\e1-ff\broker.sock")));
    for bad in [r"relative\s.sock", r"C:\with space\s.sock", r"C:\a%20b\s.sock", r"C:\a?b\s.sock", r"C:\ü\s.sock", r"\\server\share\s.sock", "C:/a/s.sock", r"C:\"] {
        assert!(!is_plain(Path::new(bad)), "{bad}");
    }
}

// spec: SEC-067
#[cfg(windows)]
#[test]
fn sec_067_on_windows_the_endpoint_goes_in_the_temp_folder_on_its_drive() {
    // the tests have a temp folder of their own, so the process's own `%TEMP%` follows it; outside the tests they are one folder
    assert_eq!(bases(), vec![crate::userdirs::temp_dir(), std::env::temp_dir()]);
    assert!(bases().iter().all(|b| b.is_absolute() && b.components().next().is_some_and(|c| matches!(c, std::path::Component::Prefix(_)))), "on a drive: {:?}", bases());
}
