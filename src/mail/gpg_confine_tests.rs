//! `gpg` and `gpgsm` run confined (SEC-060, SEC-043, SEC-053): the real programs against the kernel. Linux with
//! Landlock and GnuPG only (the file is built on Linux only); a test skips itself with a printed note where one is missing.

use super::testkit::*;
use super::*;
use crate::sandbox::policies;

fn landlock() -> bool {
    if !crate::sandbox::available() {
        eprintln!("skipping: this kernel has no Landlock");
    }
    crate::sandbox::available()
}

/// A run of `program` with `args` under `policy`, as the test says; the output and the exit code.
fn run_under(g: &Gnupg, program: &str, policy: &crate::sandbox::Policy, args: &[&std::ffi::OsStr]) -> std::process::Output {
    let dirs = g.dirs();
    let mut cmd = crate::program::confined(program, policy);
    cmd.env("GNUPGHOME", home_text(&dirs.home)).args(["--batch", "--no-tty"]).args(args);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    crate::program::spawn(&mut cmd).unwrap().wait_with_output().unwrap()
}

fn os(s: &str) -> &std::ffi::OsStr {
    std::ffi::OsStr::new(s)
}

/// The user ids of the namespace of a process (`uid_map`, which anyone may read, where `ns/net` of an agent is not: it
/// is not dumpable), which differ from Shale's where a confined program has a namespace of its own.
fn user_namespace(pid: impl std::fmt::Display) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/uid_map")).ok()
}

/// The process id of the agent of `home` (asked as the person would, with `gpg-connect-agent`).
fn agent_pid(home: &Path) -> Option<u32> {
    let out = std::process::Command::new("gpg-connect-agent").env("GNUPGHOME", home_text(home)).args(["--no-autostart", "getinfo pid", "/bye"]).stdin(Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().find_map(|l| l.strip_prefix("D ")).and_then(|p| p.trim().parse().ok())
}

// spec: SEC-060, SEC-043, SEC-062
#[test]
fn sec_060_a_confined_gpg_cannot_read_a_file_outside_its_home_and_the_control_run_can() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let (me, other) = (TestHome::new(), TestHome::new());
    let fpr = other.gen_pgp("Other", "other@example.org", "never", None);
    let outside = test_dir::TestDir::new("gpg-confine-read");
    let canary = outside.join("canary.asc");
    std::fs::write(&canary, other.export_pgp(&fpr)).unwrap();
    // the call as Shale makes it: the file is outside every folder of the policy, so gpg finds nothing to import
    let run = me.g.run(CryptoStandard::OpenPgp, &["--import", &canary.to_string_lossy()], b"", SHORT, &no_cancel()).unwrap();
    assert!(!run.has("IMPORT_OK"), "{run:?}");
    assert!(me.g.list_keys(CryptoStandard::OpenPgp, false, None, &no_cancel()).unwrap().is_empty(), "nothing was imported");
    // the control: the same policy with the folder of the file added reads it
    let dirs = me.g.dirs();
    let temp = TempDir::new().unwrap();
    let mut open = policies::gnupg_own(Path::new("gpg"), &dirs, &[], &temp.path);
    open.read.push(outside.to_path_buf());
    let out = run_under(&me.g, "gpg", &open, &[os("--import"), canary.as_os_str()]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("imported") || out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(me.g.list_keys(CryptoStandard::OpenPgp, false, None, &no_cancel()).unwrap().len(), 1, "the control run imported the key");
}

// spec: SEC-060, SEC-043
#[test]
fn sec_060_a_throw_away_home_cannot_be_pointed_at_the_persons_home_by_an_option() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let h = TestHome::new();
    let cert = h.gen_smime("Reader", "reader@example.org");
    let throw_away = h.g.offline_home(&no_cancel()).unwrap();
    let list = |g: &Gnupg, extra: &[&str]| {
        let mut args = vec!["--with-colons", "--list-keys"];
        args.splice(0..0, extra.iter().copied());
        String::from_utf8_lossy(&g.run(CryptoStandard::Smime, &args, b"", SHORT, &no_cancel()).unwrap().stdout).into_owned()
    };
    // a mail cannot add an option, but the policy must hold even if an option got through
    let home = h.dir.to_string_lossy().into_owned();
    assert!(list(&h.g, &[]).contains(&cert), "the person's own home has the certificate");
    assert!(list(&throw_away.g, &[]).contains(&cert), "the throw-away home has a copy of it");
    // with the person's home named, what the confined run reads is still only the throw-away home (and the home it is
    // told to use is unreadable), so it cannot list a certificate that the copy lacks
    std::fs::remove_file(throw_away.g.home.as_ref().unwrap().join("pubring.kbx")).unwrap();
    assert!(!list(&throw_away.g, &["--homedir", &home]).contains(&cert), "the person's home is out of reach");
    assert!(list(&h.g, &[]).contains(&cert), "and was not touched");
}

// spec: SEC-060
#[test]
fn sec_060_a_confined_gpg_cannot_write_outside_its_home_and_the_private_folder() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let h = TestHome::new();
    let fpr = h.gen_pgp("Writer", "writer@example.org", "never", None);
    let outside = test_dir::TestDir::new("gpg-confine-write");
    let target = outside.join("dropped.asc");
    let run = h.g.run(CryptoStandard::OpenPgp, &["--armor", "--output", &target.to_string_lossy(), "--export", &fpr], b"", SHORT, &no_cancel()).unwrap();
    assert!(!target.exists() && run.code != 0, "gpg wrote outside its policy: {run:?}");
    // the control: the folder is writable in the policy, and the same call writes the file
    let dirs = h.g.dirs();
    let temp = TempDir::new().unwrap();
    let mut open = policies::gnupg_own(Path::new("gpg"), &dirs, &[], &temp.path);
    open.write.push(outside.to_path_buf());
    let out = run_under(&h.g, "gpg", &open, &[os("--armor"), os("--output"), target.as_os_str(), os("--export"), os(&fpr)]);
    assert!(out.status.success() && target.exists(), "{}", String::from_utf8_lossy(&out.stderr));
    // and what it may write, it does: the key list works, which writes the trust database and the lock files
    assert_eq!(h.g.list_keys(CryptoStandard::OpenPgp, true, None, &no_cancel()).unwrap().len(), 1);
}

// spec: SEC-060, SEC-043
#[test]
fn sec_060_a_confined_gpg_opens_no_connection_to_a_key_server() {
    if !have_gnupg() || !landlock() || !crate::sandbox::can_stop_network() {
        eprintln!("skipping: this system cannot stop the network of a program");
        return;
    }
    let h = TestHome::new();
    let throw_away = h.g.offline_home(&no_cancel()).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("hkp://127.0.0.1:{}", listener.local_addr().unwrap().port());
    for g in [&h.g, &throw_away.g] {
        let _ = g.run(CryptoStandard::OpenPgp, &["--keyserver", &url, "--recv-keys", "0123456789ABCDEF0123456789ABCDEF01234567"], b"", SHORT, &no_cancel());
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(listener.accept().is_err(), "a key server was asked");
}

// spec: SEC-060, MAIL-171
#[test]
fn sec_060_signing_and_decrypting_with_a_protected_key_work_through_an_agent_that_was_started_unconfined() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let h = TestHome::new();
    let fpr = h.gen_pgp_protected("Pat Protected", "pat@example.org", "correct horse");
    h.use_pinentry_stub();
    h.pinentry_says("correct horse");
    // no agent runs yet: the first call has to start one, and Shale starts it as the person would
    let _ = h.cmd("gpgconf").args(["--kill", "gpg-agent"]).status();
    assert!(agent_pid(&h.dir).is_none(), "no agent before the call");
    let data = b"signed and sealed\r\n";
    let signature = h.g.sign_detached(CryptoStandard::OpenPgp, &fpr, data, &no_cancel()).unwrap();
    assert!(String::from_utf8_lossy(&signature).contains("BEGIN PGP SIGNATURE"));
    let sealed = h.g.encrypt(CryptoStandard::OpenPgp, &[(fpr.clone(), false)], None, data, &no_cancel()).unwrap();
    let plain = h.g.decrypt(CryptoStandard::OpenPgp, &sealed, &no_cancel()).unwrap().unwrap();
    assert_eq!(plain.plain, data, "the agent asked its pinentry and the confined gpg got the key's answer");
    // the agent is the person's own process, not a child of the sandbox: it has Shale's network, so no namespace of its own
    let pid = agent_pid(&h.dir).expect("the agent runs");
    assert_eq!(user_namespace(pid), user_namespace("self"), "the agent was started outside the sandbox");
}

// spec: SEC-060, SEC-043, SEC-053
#[test]
fn sec_060_the_agent_of_a_throw_away_home_is_confined_and_the_one_of_the_persons_home_is_not() {
    if !have_gnupg() || !landlock() || !crate::sandbox::support().how.contains("network namespace") {
        eprintln!("skipping: a confined program has no network namespace of its own here");
        return;
    }
    let h = TestHome::new();
    h.gen_smime("Reader", "reader@example.org");
    let throw_away = h.g.offline_home(&no_cancel()).unwrap();
    // a confined gpgconf starts the agent of the throw-away home, as a confined gpgsm does when it needs one
    throw_away.g.run_gpgconf(&["--launch", "gpg-agent"], b"", SHORT, &no_cancel()).unwrap();
    let theirs = agent_pid(throw_away.g.home.as_ref().unwrap()).expect("the agent of the throw-away home runs");
    assert_ne!(user_namespace(theirs), user_namespace("self"), "it runs in the sandbox that started it");
    let _ = h.g.run(CryptoStandard::Smime, &["--with-colons", "--list-secret-keys"], b"", SHORT, &no_cancel()).unwrap();
    let mine = agent_pid(&h.dir).expect("the agent of the person's home runs");
    assert_eq!(user_namespace(mine), user_namespace("self"), "the person's agent is not confined");
}

// spec: SEC-060, SEC-053
#[test]
fn sec_060_gpgsm_with_a_keyboxd_home_lists_its_certificates_when_confined_and_the_sec_053_tests_run_confined() {
    if !have_gnupg() || !have_keyboxd() || !landlock() {
        return;
    }
    let h = TestHome::new();
    std::fs::write(h.dir.join("common.conf"), "use-keyboxd\n").unwrap();
    let fpr = h.gen_smime("Boxed", "boxed@example.org");
    let keys = h.g.list_keys(CryptoStandard::Smime, false, Some("boxed@example.org"), &no_cancel()).unwrap();
    assert_eq!(keys.first().map(|k| k.fingerprint.as_str()), Some(fpr.as_str()), "through the keyboxd of the home, confined");
}

/// Every regular file below `dir` with its bytes, by relative path (sockets and folders left out): what a run changed.
fn snapshot(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let t = e.file_type().unwrap();
            if t.is_dir() {
                walk(root, &e.path(), out);
            } else if t.is_file() {
                out.insert(e.path().strip_prefix(root).unwrap().to_path_buf(), std::fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

// spec: SEC-063, SEC-043
#[test]
fn sec_063_openpgp_verification_leaves_the_persons_home_untouched_and_keeps_the_verdicts_and_trust() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let (me, friend, stranger) = (TestHome::new(), TestHome::new(), TestHome::new());
    let mine = me.gen_pgp("Me", "me@example.org", "never", None);
    let theirs = friend.gen_pgp("Friend", "friend@example.org", "never", None);
    friend.share_pgp_with(&me, &theirs);
    let nobody = stranger.gen_pgp("Stranger", "stranger@example.org", "never", None);
    // the friend is trusted by the person (ownertrust ultimate in the person's own home)
    let mut set = me.cmd("gpg").args(["--batch", "--import-ownertrust"]).stdin(Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(&mut set.stdin.take().unwrap(), format!("{theirs}:6:\n").as_bytes()).unwrap();
    assert!(set.wait().unwrap().success());
    let data = b"Content-Type: text/plain\r\n\r\nhello\r\n";
    let (own_sig, friend_sig, stranger_sig) = (me.pgp_sign(&mine, data, None), friend.pgp_sign(&theirs, data, None), stranger.pgp_sign(&nobody, data, None));
    // a crafted clear-signed message: valid structure around hostile text
    let clear = b"-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n\nhello\n-----BEGIN PGP SIGNATURE-----\n\ngarbage\n-----END PGP SIGNATURE-----\n";
    let check = |g: &Gnupg| {
        let v = |sig: &[u8], d: &[u8]| g.verify_detached(CryptoStandard::OpenPgp, sig, d, &no_cancel()).unwrap();
        let out = (v(&own_sig, data), v(&friend_sig, data), v(&stranger_sig, data), v(&friend_sig, b"changed"));
        let _ = g.verify_inline(CryptoStandard::OpenPgp, clear, &no_cancel());
        let _ = g.extract_signed(CryptoStandard::OpenPgp, clear, &no_cancel());
        out
    };
    let _ = check(&me.g); // the first call may start the agent and make the trust database
    let before = snapshot(&me.dir);
    let (a, b, c, d) = check(&me.g);
    assert_eq!(snapshot(&me.dir), before, "verifying a message changed the person's GnuPG home");
    assert_eq!((a[0].state, a[0].trust), (SigState::Good, Trust::Ultimate), "{a:?}");
    assert_eq!((b[0].state, b[0].trust, b[0].fingerprint.as_str()), (SigState::Good, Trust::Ultimate, theirs.as_str()), "{b:?}");
    assert_eq!(c[0].state, SigState::UnknownKey, "{c:?}");
    assert_eq!(d[0].state, SigState::Bad, "{d:?}");
    // the same verdicts as a run in the person's own home gives
    let direct = |sig: &[u8]| {
        let dir = TempDir::new().unwrap();
        let sigf = dir.write("signature", sig).unwrap();
        let run = me.g.run_reading(CryptoStandard::OpenPgp, &["--verify", &sigf.to_string_lossy(), "-"], std::slice::from_ref(&sigf), data, SHORT, &no_cancel()).unwrap();
        signatures(&run.status)
    };
    for (sig, got) in [(&own_sig, &a), (&friend_sig, &b), (&stranger_sig, &c)] {
        let want = direct(sig);
        assert_eq!((want[0].state, want[0].trust, &want[0].fingerprint), (got[0].state, got[0].trust, &got[0].fingerprint));
    }
}

// spec: SEC-063
#[test]
fn sec_063_the_run_that_reads_a_message_does_not_name_the_persons_home() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let h = TestHome::new();
    h.gen_pgp("Me", "me@example.org", "never", None);
    let throw_away = h.g.openpgp_offline_home(&no_cancel()).unwrap();
    let dirs = throw_away.g.dirs();
    let temp = TempDir::new().unwrap();
    let policy = policies::gnupg_verify(Path::new("gpg"), &dirs, &[], &temp.path);
    assert!(!policy.write.iter().chain(&policy.read).any(|p| p.starts_with(&h.dir)), "the person's home is not named: {policy:?}");
    assert_ne!(dirs.home.as_path(), &*h.dir);
}

// spec: SEC-063
#[test]
fn sec_063_a_cancelled_openpgp_verification_ends_with_cancelled() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let h = TestHome::new();
    let cancel = AtomicBool::new(true);
    let r = h.g.verify_inline(CryptoStandard::OpenPgp, b"x", &cancel);
    assert_eq!(r.unwrap_err(), GpgError::Cancelled);
}

/// A one-off measurement, not part of the normal run: `SHALE_BENCH_KEYS=<file of exported public keys> cargo test
/// --release -- --ignored sec_063_bench`.
// spec: SEC-063
#[test]
#[ignore = "a one-off measurement: needs SHALE_BENCH_KEYS, a file of exported public keys"]
fn sec_063_bench_one_check_against_a_big_keyring() {
    let Some(path) = std::env::var_os("SHALE_BENCH_KEYS") else { return };
    let h = TestHome::new();
    let mut imp = h.cmd("gpg").args(["--batch", "--import"]).stdin(Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(&mut imp.stdin.take().unwrap(), &std::fs::read(path).unwrap()).unwrap();
    assert!(imp.wait().unwrap().success());
    for i in 0..4 {
        let t = std::time::Instant::now();
        let home = h.g.openpgp_offline_home(&no_cancel()).unwrap();
        let made = t.elapsed();
        let r = h.g.verify_inline(CryptoStandard::OpenPgp, b"x", &no_cancel());
        eprintln!("bench {i}: home made in {made:?}, whole inline check {:?} (err {})", t.elapsed(), r.is_err());
        drop(home);
    }
}

// spec: SEC-063
#[test]
fn sec_063_only_trust_model_and_trusted_key_lines_of_the_persons_gpg_conf_are_copied() {
    let conf = "# comment\nkeyserver hkp://example.org\nauto-key-retrieve\nno-auto-key-retrieve\nkeyring /etc/other.kbx\nhomedir /tmp/x\nload-extension foo\nexec-path /tmp\n\
                trust-model always\n  --trusted-key 0xAABBCCDD11223344  \ntrusted-key ZZZZ\ntrusted-key AABBCCDD11223344 extra\ntrust-model\ntrust-model tofu\ntrust-model pgp # trailing\n\
                trusted-key AABBCCDDAABBCCDDAABBCCDDAABBCCDDAABBCCDD\n";
    assert_eq!(trust_settings(conf), "trust-model always\ntrusted-key 0xAABBCCDD11223344\ntrusted-key AABBCCDDAABBCCDDAABBCCDDAABBCCDDAABBCCDD\n");
    assert_eq!(trust_settings(""), "");
}

// spec: SEC-063
#[test]
fn sec_063_a_gpg_conf_over_the_cap_copies_no_trust_settings_and_a_normal_one_still_does() {
    let dir = TempDir::new().unwrap();
    let key = "0123456789ABCDEF0123456789ABCDEF01234567";
    let normal = format!("keyserver evil\ntrust-model direct\ntrusted-key {key}\n");
    let conf = dir.path.join("gpg.conf");
    std::fs::write(&conf, &normal).unwrap();
    let got = read_gpg_conf(&conf).map(|c| trust_settings(&c));
    assert_eq!(got.as_deref(), Some(format!("trust-model direct\ntrusted-key {key}\n").as_str()));
    let big = format!("{normal}{}", "#".repeat(GPG_CONF_MAX as usize));
    std::fs::write(&conf, big).unwrap();
    assert_eq!(read_gpg_conf(&conf), None, "over the cap: no trust settings");
    std::fs::write(&conf, [0xff, 0xfe, b'\n']).unwrap();
    assert_eq!(read_gpg_conf(&conf), None, "not UTF-8");
    assert_eq!(read_gpg_conf(&dir.path.join("missing.conf")), None);
}

// spec: SEC-063
#[test]
fn sec_063_trust_settings_of_the_persons_gpg_conf_give_the_same_verdict_in_the_throw_away_home_and_nothing_else_goes_along() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let (me, friend) = (TestHome::new(), TestHome::new());
    me.gen_pgp("Me", "me@example.org", "never", None);
    let theirs = friend.gen_pgp("Friend", "friend@example.org", "never", None);
    friend.share_pgp_with(&me, &theirs);
    let data = b"hello\r\n";
    let sig = friend.pgp_sign(&theirs, data, None);
    let trust_of = |g: &Gnupg| g.verify_detached(CryptoStandard::OpenPgp, &sig, data, &no_cancel()).unwrap()[0].trust;
    let direct = |_: ()| {
        let dir = TempDir::new().unwrap();
        let sigf = dir.write("signature", &sig).unwrap();
        let run = me.g.run_reading(CryptoStandard::OpenPgp, &["--verify", &sigf.to_string_lossy(), "-"], std::slice::from_ref(&sigf), data, SHORT, &no_cancel()).unwrap();
        signatures(&run.status)[0].trust
    };
    let plain = trust_of(&me.g);
    assert_eq!(plain, direct(()));
    for conf in ["trust-model always\n".to_string(), format!("trusted-key {theirs}\n")] {
        // settings that must not travel are in the file too
        std::fs::write(me.dir.join("gpg.conf"), format!("{conf}keyserver hkp://127.0.0.1:9\nauto-key-retrieve\nkeyring /nonexistent/other.kbx\n")).unwrap();
        let want = direct(());
        assert_ne!(want, plain, "the setting makes a difference to the verdict: {conf}");
        assert_eq!(trust_of(&me.g), want, "same trust as the person's own gpg: {conf}");
        let home = me.g.openpgp_offline_home(&no_cancel()).unwrap();
        let text = std::fs::read_to_string(home.g.home.as_ref().unwrap().join("gpg.conf")).unwrap();
        assert_eq!(text, trust_settings(&conf), "only the trust line is copied");
        assert!(!text.contains("keyserver") && !text.contains("auto-key-retrieve") && !text.contains("keyring"));
    }
}

// spec: SEC-063
#[test]
fn sec_063_the_filled_home_is_kept_while_the_keys_are_unchanged_and_a_check_never_changes_it() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let (me, friend) = (TestHome::new(), TestHome::new());
    me.gen_pgp("Me", "me@example.org", "never", None);
    let theirs = friend.gen_pgp("Friend", "friend@example.org", "never", None);
    let data = b"hello\r\n";
    let sig = friend.pgp_sign(&theirs, data, None);
    let filled = |g: &Gnupg| g.cache.slot.lock().unwrap().as_ref().map(|c| c.home.dir_path().to_path_buf());
    assert_eq!(filled(&me.g), None);
    let state = |g: &Gnupg| me.g.verify_detached(CryptoStandard::OpenPgp, &sig, data, &no_cancel()).map(|v| (v[0].state, filled(g)));
    let (s1, p1) = state(&me.g).unwrap();
    assert_eq!(s1, SigState::UnknownKey);
    let p1 = p1.expect("a filled home is kept");
    let before = snapshot(&p1);
    // checks of every kind, with a hostile message among them, do not change the kept home, and it is reused
    let clear = b"-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n\nhello\n-----BEGIN PGP SIGNATURE-----\n\ngarbage\n-----END PGP SIGNATURE-----\n";
    let _ = me.g.verify_inline(CryptoStandard::OpenPgp, clear, &no_cancel());
    let (_, p2) = state(&me.g).unwrap();
    assert_eq!(p2.as_ref(), Some(&p1), "the filled home was reused");
    assert_eq!(snapshot(&p1), before, "a check changed the kept home");
    // a key that arrives in the person's home counts at once: the kept home is made again
    friend.share_pgp_with(&me, &theirs);
    let (s3, p3) = state(&me.g).unwrap();
    assert_eq!(s3, SigState::Good, "the new key is known");
    assert!(p3.is_some());
    assert!(!p1.exists() || p3.as_ref() != Some(&p1), "the old kept home was replaced");
    // so does a change of trust
    let mut set = me.cmd("gpg").args(["--batch", "--import-ownertrust"]).stdin(Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(&mut set.stdin.take().unwrap(), format!("{theirs}:6:\n").as_bytes()).unwrap();
    assert!(set.wait().unwrap().success());
    let v = me.g.verify_detached(CryptoStandard::OpenPgp, &sig, data, &no_cancel()).unwrap();
    assert_eq!(v[0].trust, Trust::Ultimate);
    // dropping the program's handle on the keys removes the kept home
    let kept = filled(&me.g).unwrap();
    me.g.forget_cached_home();
    assert!(!kept.exists() && filled(&me.g).is_none());
}

/// The sockets that `gpgconf --homedir home --list-dirs` names for the daemons of `home`.
fn daemon_sockets(home: &Path) -> Vec<PathBuf> {
    let out = std::process::Command::new("gpgconf").env("GNUPGHOME", home_text(home)).arg("--list-dirs").stdin(Stdio::null()).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.split_once(':')).filter(|(k, _)| k.ends_with("socket") || *k == "socketdir").map(|(_, v)| PathBuf::from(crate::mail::agent_cache::percent_decode(v))).collect()
}

/// The command lines of the processes that name `home`.
fn processes_of(home: &Path) -> Vec<String> {
    let needle = home.to_string_lossy().into_owned();
    let mut found = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        if let Ok(cmd) = std::fs::read(e.path().join("cmdline")) {
            let text = String::from_utf8_lossy(&cmd).replace('\0', " ");
            if text.contains(&needle) {
                found.push(text);
            }
        }
    }
    found
}

fn assert_no_daemon_is_left(home: &Path, sockets: &[PathBuf]) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let left: Vec<_> = processes_of(home);
        let files: Vec<_> = sockets.iter().filter(|s| s.exists()).collect();
        if left.is_empty() && files.is_empty() {
            return;
        }
        assert!(Instant::now() < end, "daemons or sockets of a dropped home are left: {left:?} {files:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

// spec: SEC-063, SEC-043
#[test]
fn sec_063_dropping_a_throw_away_home_leaves_no_daemon_and_no_socket_of_it() {
    if !have_gnupg() || !landlock() {
        return;
    }
    let h = TestHome::new();
    let fpr = h.gen_pgp("Me", "me@example.org", "never", None);
    h.gen_smime("Reader", "reader@example.org");
    let sig = h.pgp_sign(&fpr, b"x", None);
    for pgp in [true, false] {
        let home = if pgp { h.g.openpgp_offline_home(&no_cancel()).unwrap() } else { h.g.offline_home(&no_cancel()).unwrap() };
        let path = home.g.home.clone().unwrap();
        if pgp {
            // a check starts the agent of the throw-away home, as a message does
            let _ = home.g.run(CryptoStandard::OpenPgp, &["--list-secret-keys"], b"", SHORT, &no_cancel());
        }
        for d in ["gpg-agent", "dirmngr", "keyboxd"] {
            let _ = home.g.run_gpgconf(&["--launch", d], b"", SHORT, &no_cancel());
        }
        let sockets = daemon_sockets(&path);
        assert!(!processes_of(&path).is_empty() || sockets.iter().any(|s| s.exists()), "the test started something (pgp: {pgp})");
        drop(home);
        assert_no_daemon_is_left(&path, &sockets);
        assert!(!path.exists(), "the home is gone");
    }
    let _ = sig;
}
