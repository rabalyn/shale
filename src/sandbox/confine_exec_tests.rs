//! The image that confines a program on Linux (SEC-060): the encoding of the policy, the sealed file it travels in, and the
//! rule that nothing of Shale's makes itself dumpable. The real thing against the kernel is in `sandbox_tests.rs`.

use super::*;
use crate::sandbox::Env;

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

// spec: SEC-060
#[test]
fn sec_060_the_policy_travels_to_the_image_whole_and_paths_that_are_not_text_survive() {
    let odd = PathBuf::from(OsString::from_vec(b"/tmp/odd\xff\xfename".to_vec()));
    let policy = Policy {
        read: vec![p("/usr"), odd.clone()],
        write: vec![p("/work")],
        network: true,
        ports: vec![443, 8080],
        unix_sockets: vec![p("/run/user/1/gnupg/S.gpg-agent")],
        budget: Budget { cpu_secs: Some(5), file_size: Some(1 << 20), address_space: None },
        env: Env::Clean(vec!["PATH".into()]),
        ..Policy::default()
    };
    let roots = [p("/run"), p("/tmp")];
    let wire = Wire::of(&policy, Some(&roots));
    let text = serde_json::to_vec(&wire).unwrap();
    let back: Wire = serde_json::from_slice(&text).unwrap();
    assert_eq!(back, wire);
    let got = back.policy();
    assert_eq!((got.read, got.write, got.unix_sockets), (policy.read, policy.write, policy.unix_sockets));
    assert_eq!((got.network, got.ports, got.budget), (true, vec![443, 8080], policy.budget));
    assert_eq!(back.hide(), Some(roots.to_vec()));
    assert_eq!(Wire::of(&Policy::default(), None).hide(), None, "a policy without a mount namespace has no roots");
}

// spec: SEC-060
#[test]
fn sec_060_a_confined_start_is_the_flag_then_the_program_and_the_probe_has_no_program() {
    assert_eq!(prefix(false), ["--confine-exec", "--"].map(OsString::from));
    assert_eq!(prefix(true), ["--confine-exec", "--probe", "--"].map(OsString::from));
    assert!(requested(&prefix(false)) && !requested(&[OsString::from("mcp")]) && !requested(&[]));
    assert_eq!(resolve(OsStr::new("/bin/sh")), p("/bin/sh"), "a path stays as it is");
    assert!(resolve(OsStr::new("sh")).is_absolute() || std::env::var_os("PATH").is_none(), "a bare name is found in PATH");
    assert_eq!(resolve(OsStr::new("no-such-program-shale")), p("no-such-program-shale"), "a name that is not found is left for the start to refuse");
}

// spec: SEC-060
#[test]
fn sec_060_the_policy_file_is_sealed_and_read_from_its_start() {
    use std::io::Write;
    let wire = Wire::of(&Policy { read: vec![p("/usr")], ..Policy::default() }, None);
    let fd = payload(&wire).unwrap();
    let mut file = std::fs::File::from(fd);
    assert!(file.write_all(b"x").is_err(), "no seal lets the policy be changed");
    let mut text = vec![];
    file.read_to_end(&mut text).unwrap();
    assert_eq!(serde_json::from_slice::<Wire>(&text).unwrap(), wire, "it is read from its start");
    // SAFETY: `fcntl` with `F_GET_SEALS` takes the descriptor only
    let seals = unsafe { libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&file), libc::F_GET_SEALS) };
    assert_eq!(seals, libc::F_SEAL_SEAL | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE);
}

// spec: SEC-060
#[test]
fn sec_060_only_a_sealed_file_is_taken_as_the_policy() {
    use std::os::fd::AsRawFd;
    let wire = Wire::of(&Policy::default(), None);
    let sealed = payload(&wire).unwrap();
    assert!(ensure_sealed(sealed.as_raw_fd()).is_ok());
    // a memfd that can still be written, and a plain file, are refused
    // SAFETY: `memfd_create` is given a NUL-terminated name and flags
    let raw = unsafe { libc::memfd_create(c"shale-test".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
    assert!(raw >= 0);
    // SAFETY: `memfd_create` returned a new descriptor that nothing else owns
    let open = unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) };
    assert!(ensure_sealed(open.as_raw_fd()).is_err(), "an unsealed memfd");
    let dir = test_dir::TestDir::new("confine-seal");
    let file = std::fs::File::create(dir.join("policy.json")).unwrap();
    assert!(ensure_sealed(file.as_raw_fd()).is_err(), "a plain file has no seals");
    assert!(ensure_sealed(-1).is_err(), "a descriptor that is not open");
}

/// Every `.rs` file below `dir`.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

// spec: SEC-060
#[test]
fn sec_060_no_code_of_shale_makes_a_process_dumpable() {
    // a forked child of Shale holds a copy of its memory (the secrets): while it is dumpable, a process of the same user could
    // read it, so only a fresh image (which holds nothing) may be dumpable, and it is by default; nothing sets the flag to 1
    let mut files = vec![];
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    assert!(files.len() > 100, "the scan found the sources");
    let pattern = ["PR_SET_DUMPABLE", ", ", "1"].concat();
    let offenders: Vec<_> = files.iter().filter(|f| std::fs::read_to_string(f).is_ok_and(|text| text.contains(&pattern))).collect();
    assert!(offenders.is_empty(), "these set a process dumpable: {offenders:?}");
    // the one place that sets the flag at all makes the process undumpable
    let secret = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/secret.rs")).unwrap();
    assert!(secret.contains("PR_SET_DUMPABLE"), "the hardening of the process is still there");
}
