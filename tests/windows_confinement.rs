//! The Windows trampoline against the real system (SEC-060, SEC-061, ADR-0055): `shale --confine-exec … -- <program>`
//! starts the program at the low integrity level, and `shale --confine-exec --appcontainer … -- <program>` in Shale's
//! AppContainer (SEC-B14), with the permissions the arguments name. The program is this test program again, told what
//! to try by `SHALE_CONFINE_TRY`. Only Windows runs the tests (GitHub's `main-check.yml`); on other systems the file has none.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TRY: &str = "SHALE_CONFINE_TRY";
/// A variable that names a file to the child, as the ones for a certificate file do.
const FILE: &str = "SHALE_CONFINE_FILE";

/// The child: does what `SHALE_CONFINE_TRY` says (`write:<file>`, `read:<file>`, `connect:<address>`, `sleep:<ms>`, `exit:<code>`, `say:<text>`, `args`, `files:<folder>`) and ends with 0 when it worked
/// and 1 when it did not. Without the variable it is a test that passes.
#[test]
fn child_of_the_windows_confinement_tests() {
    let Ok(what) = std::env::var(TRY) else { return };
    let (kind, arg) = what.split_once(':').unwrap_or((&what, ""));
    let worked = match kind {
        "write" => std::fs::write(arg, b"x").is_ok(),
        "read" => std::fs::read(arg).is_ok(),
        "connect" => arg.parse().is_ok_and(|a| std::net::TcpStream::connect_timeout(&a, std::time::Duration::from_secs(8)).is_ok()),
        "sleep" => {
            std::thread::sleep(std::time::Duration::from_millis(arg.parse().unwrap()));
            true
        }
        "exit" => std::process::exit(arg.parse().unwrap()),
        "say" => {
            println!("SAID[{arg}]");
            true
        }
        // tells in the folder which file its last argument and the variable name and what is in them, and waits there for the word to end
        "files" => {
            let named = [std::env::args_os().next_back().unwrap(), std::env::var_os(FILE).unwrap()];
            let told: String = named.iter().map(|f| format!("{}|{}\n", Path::new(f).display(), std::fs::read_to_string(f).unwrap_or_else(|e| e.to_string()))).collect();
            let folder = Path::new(arg);
            std::fs::write(folder.join("part"), told).unwrap();
            std::fs::rename(folder.join("part"), folder.join("told")).unwrap();
            wait_for(&folder.join("end"))
        }
        "args" => {
            for a in std::env::args().skip(1) {
                println!("ARG[{a}]");
            }
            true
        }
        _ => false,
    };
    std::process::exit(if worked { 0 } else { 1 });
}

/// Wait until `file` is there (the limit is a guard against a hang).
fn wait_for(file: &Path) -> bool {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !file.exists() {
        if std::time::Instant::now() > end {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    true
}

/// Run the child under the trampoline with the folders `write` and the extra arguments `extra`.
fn run(write: &[&Path], what: &str, extra: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_shale"));
    cmd.arg("--confine-exec");
    for w in write {
        cmd.arg("--write").arg(w);
    }
    cmd.arg("--").arg(std::env::current_exe().unwrap());
    cmd.args(["--exact", "child_of_the_windows_confinement_tests", "--nocapture", "--test-threads=1"]).args(extra).env(TRY, what);
    cmd.output().unwrap()
}

// spec: SEC-060
#[test]
fn sec_060_a_program_in_the_trampoline_writes_in_its_folder_and_not_in_another() {
    let dir = test_dir::TestDir::new("win-confine-write");
    let (work, other) = (dir.join("work"), dir.join("other"));
    for d in [&work, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    let inside = run(&[&work], &format!("write:{}", work.join("out.txt").display()), &[]);
    assert!(inside.status.success(), "{inside:?}");
    assert!(work.join("out.txt").exists(), "the file of the work folder is there");
    let outside = run(&[&work], &format!("write:{}", other.join("new.txt").display()), &[]);
    assert_eq!(outside.status.code(), Some(1), "{outside:?}");
    assert!(!other.join("new.txt").exists(), "nothing is written outside the policy");
    // a policy without a folder: no write at all (not in `work` either: the first run labelled it low for good, so a folder of its own that
    // no run has labelled is the one to try)
    let never = dir.join("never");
    std::fs::create_dir_all(&never).unwrap();
    assert_eq!(run(&[], &format!("write:{}", never.join("again.txt").display()), &[]).status.code(), Some(1));
}

// spec: SEC-060
#[test]
fn sec_060_a_policy_with_dev_null_in_its_write_list_still_confines_a_program_to_its_temporary_folder() {
    // the `--write` list of a policy from `policies::base` (`/dev/null` first) as an old trampoline start gets it;
    // that `sandbox::unconfined_reason` is None for such a policy is `sandbox/windows.rs`'s test (this file cannot call the crate)
    let dir = test_dir::TestDir::new("win-confine-devnull");
    let (work, other) = (dir.join("work"), dir.join("other"));
    for d in [&work, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    let null = Path::new("/dev/null");
    let inside = run(&[null, &work], &format!("write:{}", work.join("out.txt").display()), &[]);
    assert!(inside.status.success(), "{inside:?}");
    let outside = run(&[null, &work], &format!("write:{}", other.join("new.txt").display()), &[]);
    assert_eq!(outside.status.code(), Some(1), "{outside:?}");
}

// spec: SEC-060
#[test]
fn sec_060_the_trampoline_passes_the_exit_code_and_the_output_of_the_program_through() {
    assert_eq!(run(&[], "exit:7", &[]).status.code(), Some(7));
    let said = run(&[], "say:hello world", &[]);
    assert!(said.status.success() && String::from_utf8_lossy(&said.stdout).contains("SAID[hello world]"), "{said:?}");
    let missing = Command::new(env!("CARGO_BIN_EXE_shale")).args(["--confine-exec", "--", "no-such-program-for-shale.exe"]).output().unwrap();
    assert_eq!(missing.status.code(), Some(125), "a program that cannot start is the trampoline's failure: {missing:?}");
    let bad = Command::new(env!("CARGO_BIN_EXE_shale")).args(["--confine-exec", "--write"]).output().unwrap();
    assert_eq!(bad.status.code(), Some(125), "{bad:?}");
}

// spec: SEC-060
#[test]
fn sec_060_arguments_with_spaces_quotes_and_unicode_reach_the_program_as_they_were() {
    let awkward = ["two words", "say \"hi\"", "back\\slash\\", "ünï 日本", "a=b c"];
    let out = run(&[], "args", &awkward);
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    for a in awkward {
        assert!(text.contains(&format!("ARG[{a}]")), "{a:?} in {text}");
    }
}

// ---------------------------------------------------------------- the AppContainer (SEC-B14)

type Grants = Vec<(&'static str, PathBuf)>;

/// A folder of a test: the copy of this test program that runs in the container (in `install`, which gets a read
/// permission as a whole), a file the policy names (`input/in.txt`), a folder it writes in (`work`) and a file it does not name (`secret/s.txt`).
struct Place {
    dir: test_dir::TestDir,
    child: PathBuf,
}

impl Place {
    fn new(tag: &str) -> Place {
        let dir = test_dir::TestDir::new(tag);
        for d in ["install", "input", "work", "secret"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let child = dir.join("install").join("child.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &child).unwrap();
        std::fs::write(dir.join("input").join("in.txt"), b"in").unwrap();
        std::fs::write(dir.join("secret").join("s.txt"), b"secret").unwrap();
        Place { dir, child }
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    /// The usual permissions: the install folder read as a whole, `input/in.txt` read, `work` written.
    fn usual(&self) -> Grants {
        vec![("read-tree", self.at("install")), ("read", self.at("input").join("in.txt")), ("write-tree", self.at("work"))]
    }

    /// Start the copy of this program in the container with `grants` (and the network when `net`).
    fn command(&self, grants: &[(&str, PathBuf)], net: bool, what: &str, extra: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shale"));
        cmd.args(["--confine-exec", "--appcontainer"]);
        if net {
            cmd.arg("--net");
        }
        for (kind, path) in grants {
            cmd.arg("--grant").arg(kind).arg(path);
        }
        cmd.arg("--").arg(&self.child);
        cmd.args(["--exact", "child_of_the_windows_confinement_tests", "--nocapture", "--test-threads=1"]).args(extra).env(TRY, what);
        cmd
    }

    /// Like [`Place::run`] with the `privateNetworkClientServer` capability (`--private-net`) and not `internetClient`.
    fn run_private(&self, grants: &[(&str, PathBuf)], what: &str) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_shale"));
        cmd.args(["--confine-exec", "--appcontainer", "--private-net"]);
        for (kind, path) in grants {
            cmd.arg("--grant").arg(kind).arg(path);
        }
        cmd.arg("--").arg(&self.child);
        cmd.args(["--exact", "child_of_the_windows_confinement_tests", "--nocapture", "--test-threads=1"]).env(TRY, what);
        cmd.output().unwrap()
    }

    fn run(&self, grants: &[(&str, PathBuf)], net: bool, what: &str) -> Output {
        self.command(grants, net, what, &[]).output().unwrap()
    }

    /// The copy of this program outside the container, told `what` to try (the control of a check).
    fn plain(&self, what: &str) -> Output {
        Command::new(&self.child).args(["--exact", "child_of_the_windows_confinement_tests", "--nocapture", "--test-threads=1"]).env(TRY, what).output().unwrap()
    }
}

/// The listing of the permissions on a folder, from `icacls` (the folder itself, not what is in it), as it is.
fn listing(dir: &Path) -> String {
    let out = Command::new("icacls").arg(".").current_dir(dir).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The permissions on a folder for a test to compare before, during and after a run (the name that Windows gives the container's SID is
/// not known beforehand). Without the mark `(I)` of an entry that the parent passes on: when a run rewrites the list the system
/// spells the entries that the parent passes on as inherited ones, where a folder made by a test program may have had them as its
/// own, which is the same right (the protected list of a folder, which has no such entries, is checked on its own below).
fn permissions(dir: &Path) -> String {
    listing(dir).replace("(I)", "")
}

/// Take the privileges that let a process change the permissions of any file out of the token of this process for good (it must be
/// the only test of its process that needs them: a test that calls this runs as its own process under nextest). Returns the names
/// of the ones the token had.
fn remove_privileges_that_override_permissions() -> Vec<&'static str> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_SUCCESS, HANDLE, LUID};
    use windows_sys::Win32::Security::{AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_REMOVED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of the process is valid; the token is closed below
    assert!(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) } != 0, "the token of the test can be opened");
    let mut removed = vec![];
    for name in ["SeBackupPrivilege", "SeRestorePrivilege", "SeTakeOwnershipPrivilege"] {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut luid = LUID { LowPart: 0, HighPart: 0 };
        // SAFETY: `wide` is NUL-terminated; `luid` is a live local the call fills
        if unsafe { LookupPrivilegeValueW(std::ptr::null(), wide.as_ptr(), &mut luid) } == 0 {
            continue;
        }
        let state = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_REMOVED }] };
        // SAFETY: `state` is a live structure with one entry; the call succeeds with "not all assigned" (an error code) when the token has no such privilege
        let done = unsafe { AdjustTokenPrivileges(token, 0, &state, 0, std::ptr::null_mut(), std::ptr::null_mut()) } != 0 && unsafe { GetLastError() } == ERROR_SUCCESS;
        if done {
            removed.push(name);
        }
    }
    // SAFETY: opened above
    unsafe { CloseHandle(token) };
    removed
}

/// Wait until the listing of `dir` is not `before` any more (a run adds its permission a moment after it starts).
fn permissions_change(dir: &Path, before: &str) -> String {
    for _ in 0..150 {
        let now = permissions(dir);
        if now != before {
            return now;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    before.to_string()
}

// spec: SEC-060
#[test]
fn sec_060_a_program_in_the_container_reads_the_files_its_policy_names_and_no_others() {
    let place = Place::new("win-ac-read");
    let (input, secret) = (place.at("input").join("in.txt"), place.at("secret").join("s.txt"));
    let read = |file: &Path, grants: &[(&str, PathBuf)]| place.run(grants, false, &format!("read:{}", file.display())).status.code();
    // the control: outside the container the program reads the secret, so the test checks the container and not the file
    assert!(place.plain(&format!("read:{}", secret.display())).status.success());
    assert_eq!(read(&input, &place.usual()), Some(0), "a file the policy names is read");
    assert_eq!(read(&secret, &place.usual()), Some(1), "a file it does not name is not, though the person's own program can");
    assert_eq!(read(&input, &[("read-tree", place.at("install"))]), Some(1), "without the permission for the file it is not read either");
}

// spec: SEC-060
#[test]
fn sec_060_a_program_in_the_container_writes_only_in_its_write_folders() {
    let place = Place::new("win-ac-write");
    let write = |file: &Path| place.run(&place.usual(), false, &format!("write:{}", file.display())).status.code();
    let out = place.at("work").join("out.txt");
    assert_eq!(write(&out), Some(0));
    assert_eq!(std::fs::read(&out).unwrap(), b"x", "the file of the work folder is there, and the person can read it");
    for outside in [place.at("secret").join("new.txt"), place.at("install").join("new.txt"), place.at("input").join("in.txt"), place.at("input").join("new.txt")] {
        let before = std::fs::read(&outside).ok();
        assert_eq!(write(&outside), Some(1), "{}", outside.display());
        assert_eq!(std::fs::read(&outside).ok(), before, "nothing changed at {}", outside.display());
    }
}

// spec: SEC-060
#[test]
fn sec_060_a_program_in_the_container_opens_a_connection_only_when_the_policy_has_the_network() {
    let place = Place::new("win-ac-net");
    let target = "1.1.1.1:443";
    // the control: a program outside the container reaches the address; else this computer has no internet and there is nothing to check
    if !place.plain(&format!("connect:{target}")).status.success() {
        eprintln!("skipped: this computer cannot reach {target}");
        return;
    }
    assert_eq!(place.run(&place.usual(), false, &format!("connect:{target}")).status.code(), Some(1), "no capability, no connection");
    assert_eq!(place.run(&place.usual(), true, &format!("connect:{target}")).status.code(), Some(0), "with the network the connection is made");
}

/// This computer's address on the local network (a private IPv4 address), found by asking the system which address it
/// would use for a public destination (a UDP socket that sends nothing); `None` when there is none.
fn lan_address() -> Option<std::net::Ipv4Addr> {
    let probe = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    probe.connect("192.0.2.1:9").ok()?;
    match probe.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(a) if a.is_private() || a.is_link_local() => Some(a),
        _ => None,
    }
}

// spec: SEC-060
#[test]
fn sec_060_a_container_with_only_the_private_network_capability_is_refused_the_internet_and_the_loopback() {
    let place = Place::new("win-ac-private");
    // what this proves: `privateNetworkClientServer` is not `internetClient` (the capability of a CalDAV server on the local
    // network does not open the internet; the policy for a private target is the smaller one), and it does not open the
    // loopback either (so a loopback target needs the low integrity level, as `appcontainer::decide` says)
    let public = "1.1.1.1:443";
    if place.plain(&format!("connect:{public}")).status.success() {
        assert_eq!(place.run_private(&place.usual(), &format!("connect:{public}")).status.code(), Some(1), "the private capability alone does not reach the internet");
        assert_eq!(place.run(&place.usual(), true, &format!("connect:{public}")).status.code(), Some(0), "the control: internetClient does");
    } else {
        eprintln!("skipped (internet): this computer cannot reach {public}");
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let local = listener.local_addr().unwrap();
    assert!(place.plain(&format!("connect:{local}")).status.success(), "the control: outside the container the loopback listener answers");
    assert_eq!(place.run_private(&place.usual(), &format!("connect:{local}")).status.code(), Some(1), "no loopback exemption is made: the loopback stays closed to the container");
    assert_eq!(place.run(&place.usual(), true, &format!("connect:{local}")).status.code(), Some(1), "also with internetClient");
}

// spec: SEC-060
#[test]
fn sec_060_a_container_with_the_private_network_capability_and_the_address_of_this_computer_on_the_local_network() {
    let place = Place::new("win-ac-lan");
    let Some(lan) = lan_address() else {
        eprintln!("skipped: this computer has no private address of the local network");
        return;
    };
    let listener = std::net::TcpListener::bind((lan, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let what = format!("connect:{addr}");
    assert!(place.plain(&what).status.success(), "the control: outside the container the listener at {addr} answers");
    // without a capability nothing is reached
    assert_eq!(place.run(&place.usual(), false, &what).status.code(), Some(1), "no capability, no connection");
    // what this does not assert: Windows may treat a connection to this computer's own address as loopback traffic, which a
    // container cannot make with any capability, so a runner (one computer) cannot tell whether the permission reaches a
    // server of another computer; the outcome is printed for the log, and the owner's own LAN server is the real check
    let with = place.run_private(&place.usual(), &what).status.code();
    eprintln!("privateNetworkClientServer to this computer's own LAN address {addr}: exit {with:?} (0 = reached)");
}

// spec: SEC-060
#[test]
fn sec_060_exit_codes_arguments_and_output_pass_through_the_container() {
    let place = Place::new("win-ac-pass");
    assert_eq!(place.run(&place.usual(), false, "exit:7").status.code(), Some(7));
    let said = place.run(&place.usual(), false, "say:hello world");
    assert!(said.status.success() && String::from_utf8_lossy(&said.stdout).contains("SAID[hello world]"), "{said:?}");
    let awkward = ["two words", "say \"hi\"", "back\\slash\\", "ünï 日本", "a=b c", ""];
    let out = place.command(&place.usual(), false, "args", &awkward).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    for a in awkward {
        assert!(text.contains(&format!("ARG[{a}]")), "{a:?} in {text}");
    }
}

// spec: SEC-060
#[test]
fn sec_060_a_container_start_that_cannot_give_its_permissions_does_not_start_the_program() {
    let place = Place::new("win-ac-closed");
    let marker = place.at("work").join("started.txt");
    let what = format!("write:{}", marker.display());
    let mut missing = place.usual();
    missing.push(("read", place.at("no-such-file.txt")));
    assert_eq!(place.run(&missing, false, &what).status.code(), Some(125), "a permission on a path that is not there fails the start");
    assert_eq!(place.run(&[("read-tree", PathBuf::from("install"))], false, &what).status.code(), Some(125), "a relative path is refused");
    let profile = PathBuf::from(std::env::var_os("USERPROFILE").expect("USERPROFILE"));
    assert_eq!(place.run(&[("read-tree", profile)], false, &what).status.code(), Some(125), "the person's profile folder is refused");
    assert!(!marker.exists(), "the program never ran");
}

// spec: SEC-060
#[test]
fn sec_060_the_permission_added_for_a_run_is_gone_afterwards_also_when_the_run_was_killed() {
    let place = Place::new("win-ac-cleanup");
    let (work, install) = (place.at("work"), place.at("install"));
    let (work_before, install_before) = (permissions(&work), permissions(&install));
    // a run that ends: the permission is there during the run
    let mut run = place.command(&place.usual(), false, "sleep:30000", &[]).spawn().unwrap();
    let during = permissions_change(&work, &work_before);
    assert_ne!(during, work_before, "the container's SID has a permission on the work folder during the run (the control of the check)");
    assert_ne!(permissions(&install), install_before, "and on the install folder");
    // the trampoline is killed: its job ends the program, and the permission stays, as nobody was there to take it off
    run.kill().unwrap();
    run.wait().unwrap();
    // (a start of another test, which runs at the same time, may have cleaned up after the dead run already: both are right here, and
    // what the next start does is checked below either way)
    let after_kill = permissions(&work);
    assert!(after_kill == during || after_kill == work_before, "a killed run leaves its permission, or another run took it off already: {after_kill}");
    // the next run cleans up after it (and takes off its own when it ends)
    assert_eq!(place.run(&[("read-tree", place.at("install"))], false, "say:clean").status.code(), Some(0));
    assert_eq!(permissions(&work), work_before, "the permission of the dead run is taken off by the next one");
    assert_eq!(permissions(&install), install_before, "and the next run's own is gone after it");
    // a run that ends by itself takes its permission off
    assert_eq!(place.run(&place.usual(), false, "say:done").status.code(), Some(0));
    assert_eq!((permissions(&work), permissions(&install)), (work_before, install_before));
}

// spec: SEC-060
// proves: a folder that blocks what its parent passes on (a protected list of permissions) still does after a run took the
// container's permission off, and has no entry of the parent's then (the rewrite of the list does not turn the inheritance on)
#[test]
fn sec_060_a_folder_that_blocks_inherited_permissions_still_blocks_them_after_a_run() {
    let place = Place::new("win-ac-protected");
    let work = place.at("work");
    let name = match std::env::var("USERDOMAIN") {
        Ok(domain) => format!("{domain}\\{}", std::env::var("USERNAME").expect("USERNAME")),
        Err(_) => std::env::var("USERNAME").expect("USERNAME"),
    };
    let set = Command::new("icacls").arg(&work).args(["/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "/grant:r", &format!("{name}:(OI)(CI)F")]).output().unwrap();
    assert!(set.status.success(), "{set:?}");
    let before = listing(&work);
    assert!(!before.contains("(I)"), "the control: the folder takes nothing from its parent: {before}");
    assert_eq!(place.run(&place.usual(), false, "say:done").status.code(), Some(0));
    assert_eq!(listing(&work), before, "after the run the list is as it was, still without an entry of the parent's");
}

// spec: SEC-060
#[test]
fn sec_060_two_runs_that_share_a_folder_do_not_take_its_permission_off_for_each_other() {
    let place = Place::new("win-ac-shared");
    let install = place.at("install");
    let before = permissions(&install);
    let mut long = place.command(&place.usual(), false, "sleep:8000", &[]).spawn().unwrap();
    let during = permissions_change(&install, &before);
    assert_ne!(during, before, "the first run holds the permission");
    // the second run uses the same folder and ends first: the permission is still there for the first
    assert_eq!(place.run(&place.usual(), false, "say:short").status.code(), Some(0));
    assert_eq!(permissions(&install), during, "the permission stays while a run holds it");
    assert!(long.wait().unwrap().success());
    assert_eq!(permissions(&install), before, "and goes when the last run ends");
}

// spec: SEC-060
// proves: the trampoline itself still fails with 125, and starts nothing, for a file whose permissions it cannot change (the
// owner's WRITE_DAC cut off); the fall back to low integrity for such a file is decided by Shale before the trampoline is
// started (the unit test `sec_060_a_file_without_the_right_to_change_its_permissions_is_not_given_to_the_container` of `sandbox/windows.rs`)
#[test]
fn sec_060_a_grant_on_a_file_without_write_dac_fails_the_trampoline_start_without_running_the_program() {
    let place = Place::new("win-ac-no-wdac");
    let input = place.at("input").join("in.txt");
    // the owner may read the permissions and delete the file (the test folder is removed at the end: the deny cannot be taken off again),
    // and nobody may change them: the deny holds for an administrator's token too, whose backup and restore privileges are not enabled
    let icacls = |args: &[&str]| {
        let set = Command::new("icacls").arg(&input).args(args).output().unwrap();
        assert!(set.status.success(), "{set:?}");
    };
    // (in one call: after the first of two the owner could not make the second change)
    icacls(&["/inheritance:r", "/grant:r", "*S-1-3-4:(RC,D)", "/deny", "*S-1-1-0:(WDAC)"]);
    // and the privileges of this token are taken out (a shell of the msys runtime enables the backup and restore privileges, the children
    // inherit them enabled, and an open with backup intent then ignores the permissions); the trampoline this test starts inherits the
    // reduced token
    let removed = remove_privileges_that_override_permissions();
    eprintln!("privileges taken out of the token of this test: {removed:?}");
    let marker = place.at("work").join("started.txt");
    let what = format!("write:{}", marker.display());
    let mut grants = place.usual();
    grants[1] = ("read", input);
    assert_eq!(place.run(&grants, false, &what).status.code(), Some(125), "the permission cannot be added");
    assert!(!marker.exists(), "the program never ran");
}

// spec: SEC-120
#[test]
fn sec_120_a_small_file_that_the_arguments_or_a_variable_name_is_a_copy_and_the_file_itself_keeps_its_list_during_the_run() {
    let place = Place::new("win-ac-copies");
    let (input, certificate, work) = (place.at("input").join("in.txt"), place.at("secret").join("ca.pem"), place.at("work"));
    std::fs::write(&certificate, b"certificate").unwrap();
    let list = |file: &Path| {
        let out = Command::new("icacls").arg(file).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let before = (list(&input), list(&certificate));
    let mut grants = place.usual();
    grants.push(("read", certificate.clone()));
    let start = || {
        let mut run = place.command(&grants, false, &format!("files:{}", work.display()), &[&input.to_string_lossy()]).env(FILE, &certificate).spawn().unwrap();
        if !wait_for(&work.join("told")) {
            let _ = run.kill();
            panic!("the program did not tell its files");
        }
        let told = std::fs::read_to_string(work.join("told")).unwrap();
        std::fs::remove_file(work.join("told")).unwrap();
        let files: Vec<(PathBuf, String)> = told.lines().map(|l| l.split_once('|').unwrap()).map(|(p, text)| (PathBuf::from(p), text.to_string())).collect();
        (run, files)
    };
    let (mut run, files) = start();
    let during = (list(&input), list(&certificate));
    assert_eq!(files.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>(), ["in", "certificate"], "the program reads both");
    assert!(files[0].0 != input && files[1].0 != certificate, "it reads copies: {files:?}");
    assert_eq!((files[0].0.file_name(), files[1].0.file_name()), (input.file_name(), certificate.file_name()), "a copy has the name of the file");
    assert_eq!(during, before, "the lists of the files are as they were while the program runs");
    std::fs::write(work.join("end"), b"").unwrap();
    assert!(run.wait().unwrap().success());
    assert!(files.iter().all(|(copy, _)| !copy.exists()), "the copies go with the run");
    std::fs::remove_file(work.join("end")).unwrap();
    // a run that is killed leaves them for the next one, which removes them
    let (mut run, files) = start();
    run.kill().unwrap();
    run.wait().unwrap();
    assert_eq!(place.run(&[("read-tree", place.at("install"))], false, "say:clean").status.code(), Some(0));
    assert!(files.iter().all(|(copy, _)| !copy.exists()), "the next run removes the copies of a killed one");
    assert_eq!((list(&input), list(&certificate)), before);
}
