//! The first connection to an SSH server (SYNC-085, SYNC-086): the scan, the fingerprints, the
//! `known_hosts` file, and the connection that asks first. The scanner is a pretend `ssh-keyscan`
//! that answers with the key of a pair made here (`ui_tests::FakeScan`); `ssh-keygen` is the real
//! one (it is part of OpenSSH, which the sync needs). The real ssh against a real server is the
//! Forgejo test of SYNC-086 (`forgejo_env_tests.rs`).

use super::hostkey::{self, Host};
use super::test_sync::Problem;
use super::ui_tests::FakeScan;
use super::{connect_asking, ui_git, Msg, Ssh};
use crate::git::{Git, TreeLock};
use crate::http_curl::tests::closed_port;
use std::path::Path;

fn git_with_scanner(dir: &Path) -> (Git, FakeScan) {
    let scan = FakeScan::new(dir);
    let mut git = ui_git(dir);
    scan.attach(&mut git);
    (git, scan)
}

// spec: SYNC-085
#[test]
fn sync_085_a_new_host_is_scanned_shown_by_fingerprint_and_written_only_after_the_yes() {
    let dir = test_dir::TestDir::new("hostkey-scan");
    let (git, scan) = git_with_scanner(&dir);
    let host = Host { name: "127.0.0.1".into(), port: Some(2222) };
    let known_hosts = hostkey::known_hosts_file(&dir.join("home"));
    assert_eq!(known_hosts, dir.join("home/.ssh/known_hosts"));
    assert!(!hostkey::is_known(&git, &known_hosts, &host), "no file knows nothing");
    // the scan: the arguments are a list, the keys carry the fingerprint ssh-keygen prints
    let keys = hostkey::scan(&git, &host).unwrap();
    assert_eq!(std::fs::read_to_string(&scan.args).unwrap().trim(), "-T 10 -p 2222 127.0.0.1");
    assert_eq!(keys.len(), 1, "comment lines are not keys");
    assert_eq!((keys[0].fingerprint.as_str(), keys[0].kind.as_str()), (scan.fingerprint.as_str(), "ED25519"));
    assert!(scan.fingerprint.starts_with("SHA256:"));
    assert_eq!(keys[0].line, scan.line("[127.0.0.1]:2222"));
    assert!(!known_hosts.exists(), "scanning writes nothing");
    // the yes: exactly the lines that were shown, in a private folder made for it
    hostkey::trust(&known_hosts, &keys).unwrap();
    assert_eq!(std::fs::read_to_string(&known_hosts).unwrap(), format!("{}\n", keys[0].line));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(known_hosts.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    }
    assert!(hostkey::is_known(&git, &known_hosts, &host), "the real ssh-keygen finds it");
    assert!(!hostkey::is_known(&git, &known_hosts, &Host { name: "127.0.0.1".into(), port: Some(2223) }), "another port is another host");
    assert!(!hostkey::is_known(&git, &known_hosts, &Host { name: "127.0.0.1".into(), port: None }), "and so is port 22");
    // again: nothing is repeated
    hostkey::trust(&known_hosts, &keys).unwrap();
    assert_eq!(std::fs::read_to_string(&known_hosts).unwrap().lines().count(), 1);
}

// spec: SYNC-085
#[test]
fn sync_085_trusting_keeps_the_other_lines_of_known_hosts_as_they_are() {
    let dir = test_dir::TestDir::new("hostkey-keep");
    let (git, scan) = git_with_scanner(&dir);
    let known_hosts = dir.join("home/.ssh/known_hosts");
    std::fs::create_dir_all(known_hosts.parent().unwrap()).unwrap();
    // an earlier entry without a final newline, as an editor may leave it
    std::fs::write(&known_hosts, "other.example ssh-ed25519 AAAAC3Nz-kept").unwrap();
    let host = Host { name: "git.example.org".into(), port: None };
    let keys = hostkey::scan(&git, &host).unwrap();
    assert_eq!(std::fs::read_to_string(&scan.args).unwrap().trim(), "-T 10 git.example.org", "no -p for the default port");
    hostkey::trust(&known_hosts, &keys).unwrap();
    assert_eq!(std::fs::read_to_string(&known_hosts).unwrap(), format!("other.example ssh-ed25519 AAAAC3Nz-kept\n{}\n", scan.line("git.example.org")));
    assert!(hostkey::is_known(&git, &known_hosts, &host));
}

// spec: SYNC-085
#[test]
fn sync_085_a_scan_of_a_host_that_is_not_there_says_so() {
    let dir = test_dir::TestDir::new("hostkey-none");
    let mut git = ui_git(&dir);
    // a scanner that finds nothing prints nothing and ends well, as the real one does for a closed port
    crate::test_exec::write_script(&dir.join("bin/ssh-keyscan"), "#!/bin/sh\necho '# nobody:22 no answer'\n");
    let rest = std::env::var_os("PATH").unwrap_or_default();
    git.env.push(("PATH".into(), std::env::join_paths(std::iter::once(dir.join("bin")).chain(std::env::split_paths(&rest))).unwrap()));
    let e = hostkey::scan(&git, &Host { name: "nobody".into(), port: Some(2222) }).unwrap_err();
    assert!(e.contains("could not read the SSH key of nobody (port 2222)") && e.contains("did not answer"), "{e}");
}

// spec: SYNC-085
#[test]
fn sync_085_connecting_asks_first_for_a_new_host_and_goes_on_after_the_yes() {
    let dir = test_dir::TestDir::new("hostkey-connect");
    let (git, scan) = git_with_scanner(&dir);
    let closed = closed_port();
    let port = closed.port;
    let url = format!("ssh://git@127.0.0.1:{port}/ada/notes.git");
    let (vault, history) = (dir.join("vault"), dir.join("history"));
    std::fs::create_dir_all(&vault).unwrap();
    let known_hosts = dir.join("home/.ssh/known_hosts");
    let cancel = crate::busy::Cancel::default();
    let tree = TreeLock::default();
    let ssh = Ssh { key: None, known_hosts: Some(&known_hosts), trusted: None };
    // a new host: the answer is the question, and nothing was set up or remembered
    let Ok(Msg::TrustHost(ask)) = connect_asking(&git, &vault, &url, ssh, &history, &tree, &cancel) else { panic!("a new host is asked about first") };
    assert_eq!((ask.url.as_str(), ask.host.name.as_str(), ask.host.port), (url.as_str(), "127.0.0.1", Some(port)));
    assert_eq!(ask.keys.len(), 1);
    assert!(!vault.join(".git").exists() && !known_hosts.exists());
    assert!(!history.exists(), "no history was moved or made");
    // the yes: the shown key is remembered and the connection goes on (no server listens, so it ends in words)
    let ssh = Ssh { key: None, known_hosts: Some(&known_hosts), trusted: Some(&ask.keys) };
    let Err(e) = connect_asking(&git, &vault, &url, ssh, &history, &tree, &cancel) else { panic!("nothing listens on that port") };
    assert_eq!(e, Problem::NoNetwork.words());
    assert_eq!(std::fs::read_to_string(&known_hosts).unwrap().trim(), scan.line(&format!("[127.0.0.1]:{port}")));
    assert!(vault.join(".git").exists(), "the repository was set up after the yes");
    // a known host is not scanned again
    let calls = scan.calls();
    let ssh = Ssh { key: None, known_hosts: Some(&known_hosts), trusted: None };
    assert!(connect_asking(&git, &vault, &url, ssh, &history, &tree, &cancel).is_err());
    assert_eq!(scan.calls(), calls);
    // an address that is not SSH is never asked about
    let calls = scan.calls();
    let _ = connect_asking(&git, &vault, "https://127.0.0.1:1/ada/notes.git", ssh, &history, &tree, &cancel);
    assert_eq!(scan.calls(), calls);
}

// ----- `known_hosts` that another program saves, that is not UTF-8, that cannot be read, that is a link (DATA-032, #1433) -----

fn a_key(host: &str) -> hostkey::HostKey {
    hostkey::HostKey { line: format!("{host} ssh-ed25519 AAAAC3Nz-{host}"), fingerprint: "SHA256:x".into(), kind: "ED25519".into() }
}

// spec: DATA-032, SYNC-085
#[test]
fn data_032_known_hosts_that_another_program_saves_meanwhile_keeps_its_lines_and_gets_the_key() {
    use crate::vault::race_tests::{hidden_in, saves, their_moments};
    for plain in [false, true] {
        let dir = test_dir::TestDir::new(&format!("hostkey-race-{plain}"));
        let ssh = dir.join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        if !plain && !shale_fsio::exchange_supported(&ssh) {
            continue;
        }
        let known_hosts = ssh.join("known_hosts");
        std::fs::write(&known_hosts, "old ssh-ed25519 AAAA-old\n").unwrap();
        // the break: in `trust` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic_follow(known_hosts, &text)` (answer `Written`, the unchecked write): their line is gone
        let armed = their_moments(&known_hosts, &[saves("old ssh-ed25519 AAAA-old\ntheirs ssh-ed25519 AAAA-theirs\n")], plain, 0);
        hostkey::trust(&known_hosts, &[a_key("mine")]).unwrap();
        drop(armed);
        assert_eq!(std::fs::read_to_string(&known_hosts).unwrap(), "old ssh-ed25519 AAAA-old\ntheirs ssh-ed25519 AAAA-theirs\nmine ssh-ed25519 AAAAC3Nz-mine\n", "plain {plain}");
        assert!(hidden_in(&ssh).is_empty(), "no hidden file, plain {plain}");
    }
}

// spec: DATA-032, SYNC-085
#[test]
fn data_032_known_hosts_that_is_saved_at_every_try_is_left_as_it_was_saved_and_the_error_says_nothing_was_written() {
    use crate::vault::race_tests::{saves, their_moments, Theirs};
    let dir = test_dir::TestDir::new("hostkey-race-tries");
    let ssh = dir.join(".ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    if !shale_fsio::exchange_supported(&ssh) {
        return;
    }
    let known_hosts = ssh.join("known_hosts");
    std::fs::write(&known_hosts, "a ssh-ed25519 AAAA-a\n").unwrap();
    let theirs: Vec<Theirs> = (0..crate::vault::NOTE_TRIES).map(|i| saves(&format!("saved {i}\n"))).collect();
    // the break: in `trust` read `for _ in 0..1` or end the function with `Ok(())` after the loop (no error, and the tries are not the constant)
    let armed = their_moments(&known_hosts, &theirs, false, 0);
    let e = hostkey::trust(&known_hosts, &[a_key("mine")]).unwrap_err();
    drop(armed);
    assert!(e.contains("Nothing was written"), "{e}");
    assert_eq!(std::fs::read_to_string(&known_hosts).unwrap(), format!("saved {}\n", crate::vault::NOTE_TRIES - 1));
}

// spec: DATA-032, SYNC-085
#[test]
fn data_032_known_hosts_that_is_not_utf8_keeps_every_byte_and_one_that_cannot_be_read_is_not_replaced() {
    let dir = test_dir::TestDir::new("hostkey-bytes");
    let known_hosts = dir.join("known_hosts");
    let old: &[u8] = b"caf\xe9 ssh-ed25519 AAAA-latin1\n";
    std::fs::write(&known_hosts, old).unwrap();
    // the break: in `trust` read with `crate::fsutil::read_to_string(&target).unwrap_or_default()` (the file counts as empty and is replaced by the new key only)
    hostkey::trust(&known_hosts, &[a_key("mine")]).unwrap();
    assert_eq!(std::fs::read(&known_hosts).unwrap(), [old, b"mine ssh-ed25519 AAAAC3Nz-mine\n"].concat());
    // a path that is a folder cannot be read: an error, nothing is written into or beside it
    let unreadable = dir.join("folder");
    std::fs::create_dir(&unreadable).unwrap();
    // the break: in `trust` answer every read error with `None` (as a missing file): the replace of a folder then fails later or, for another kind of error, writes
    let e = hostkey::trust(&unreadable, &[a_key("mine")]).unwrap_err();
    assert!(e.contains("could not read"), "{e}");
    assert!(std::fs::read_dir(&unreadable).unwrap().next().is_none());
}

// spec: DATA-032, SYNC-085
#[cfg(unix)]
#[test]
fn data_032_known_hosts_that_is_a_link_is_followed_and_its_mode_stays() {
    use std::os::unix::fs::PermissionsExt;
    let dir = test_dir::TestDir::new("hostkey-link");
    let real = dir.join("dotfiles/known_hosts");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, "old ssh-ed25519 AAAA-old\n").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
    let link = dir.join("known_hosts");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    // the break: in `trust` do not resolve the link (`let target = known_hosts.to_path_buf()`): the replace refuses the link, or replaces it by a plain file
    hostkey::trust(&link, &[a_key("mine")]).unwrap();
    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link stays a link");
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "old ssh-ed25519 AAAA-old\nmine ssh-ed25519 AAAAC3Nz-mine\n");
    assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o640);
}
