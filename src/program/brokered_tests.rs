//! The broker of one run (SEC-067, SEC-071, SEC-072): how the program announces itself, and that nothing runs with a network when the
//! broker cannot start.

use super::*;

// spec: SEC-072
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
#[test]
fn sec_067_a_socket_path_curl_cannot_take_is_refused() {
    assert!(is_plain(Path::new("/run/user/1000/shale-broker-1000/12-0/s.sock")));
    for bad in ["relative/s.sock", "/tmp/with space/s.sock", "/tmp/a%20b/s.sock", "/tmp/a?b/s.sock", "/tmp/ü/s.sock"] {
        assert!(!is_plain(Path::new(bad)), "{bad}");
    }
}
