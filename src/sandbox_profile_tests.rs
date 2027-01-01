//! The profile of the macOS sandbox (SEC-037): pure text built from a policy, tested on every system (only macOS runs it).

use crate::sandbox::notice::Notice;
use crate::sandbox::{sbpl, Policy, Support};
use std::path::Path;

// spec: SEC-037
#[test]
fn sec_037_the_macos_profile_denies_by_default_and_allows_reading_the_given_folders_and_writing_the_work_folder_only() {
    let policy = Policy { read: vec![Path::new("/tex").join("tree"), "/System".into()], write: vec![Path::new("/work").to_path_buf(), "/dev/null".into()], ..Policy::default() };
    let text = sbpl::profile(&policy).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(&lines[..2], ["(version 1)", "(deny default)"]);
    let read = lines.iter().rfind(|l| l.starts_with("(allow file-read*")).unwrap();
    for p in [&policy.read[0], &policy.read[1], &policy.write[0], &policy.write[1]] {
        assert!(read.contains(&format!("(subpath {})", sbpl::literal(p).unwrap())), "{p:?} is read in {read}");
    }
    let write = lines.iter().find(|l| l.starts_with("(allow file-write*")).unwrap();
    assert!(write.contains(&format!("(subpath {})", sbpl::literal(Path::new("/dev/null")).unwrap())) && !write.contains("tree") && !write.contains("System"), "{write}");
    assert!(!text.contains("network"), "no network rule at all: {text}");
    assert!(sbpl::profile(&Policy { network: true, ..policy.clone() }).unwrap().contains("(allow network*)"), "a policy with the network allows it");
    // nothing is writable when no folder is given
    assert!(!sbpl::profile(&Policy::default()).unwrap().contains("file-write"));
}

// spec: SEC-060
#[test]
fn sec_060_an_empty_or_relative_path_is_left_out_of_the_macos_profile_and_never_becomes_the_root() {
    let empty = std::path::PathBuf::new();
    let relative = Path::new("work").join("x");
    let policy =
        Policy { read: vec![empty.clone(), relative.clone(), "/System".into()], write: vec![empty.clone(), relative.clone()], unix_sockets: vec![empty.clone(), relative.clone()], listen_sockets: vec![empty, relative], ..Policy::default() };
    let text = sbpl::profile(&policy).expect("a profile is made");
    assert!(!text.contains("(subpath \"\")") && !text.contains("\"\"") && !text.contains("work"), "{text}");
    assert!(!text.contains("(subpath \"/\")"), "an empty path is not the root: {text}");
    assert!(text.contains("(subpath \"/System\")"), "the other paths stay: {text}");
    assert!(!text.contains("file-write") && !text.contains("unix-socket") && !text.contains("network"), "a write rule with no path would allow every file: {text}");
}

// spec: SEC-060
#[cfg(unix)]
#[test]
fn sec_060_a_program_that_is_not_there_is_found_absent_and_any_doubt_keeps_it_wrapped() {
    use crate::sandbox::program_is_absent;
    use std::ffi::OsStr;
    let dir = test_dir::TestDir::new("sbpl-absent");
    let (bin, other) = (dir.join("bin"), dir.join("other"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    // a file that is there, executable or not, and a folder of that name: never absent
    crate::test_exec::write_script(&bin.join("tool"), "#!/bin/sh\n");
    std::fs::write(bin.join("plain"), "text").unwrap();
    std::fs::create_dir(bin.join("folder")).unwrap();
    let path = std::env::join_paths([&other, &bin]).unwrap();
    let path = Some(path.as_os_str());
    for name in ["tool", "plain", "folder"] {
        assert!(!program_is_absent(OsStr::new(name), path), "{name} is in a folder of PATH");
        assert!(!program_is_absent(bin.join(name).as_os_str(), None), "{name} by its path");
    }
    // nothing there: a bare name in no folder of PATH nor of the default path, an absolute path to nothing
    assert!(program_is_absent(OsStr::new("shale-no-such-program-4f9a"), path));
    assert!(program_is_absent(OsStr::new("shale-no-such-program-4f9a"), None));
    assert!(program_is_absent(other.join("tool").as_os_str(), path));
    assert!(!program_is_absent(bin.join("tool").join("below").as_os_str(), None), "a path below a file is no plain 'not found': it stays wrapped");
    // the default path counts even when PATH does not name it
    assert!(!program_is_absent(OsStr::new("sh"), None), "sh is in /bin or /usr/bin");
    assert!(!program_is_absent(OsStr::new("sh"), Some(other.as_os_str())));
    // a doubt: a relative name with a slash, an empty name, an empty or relative PATH entry (the folder they mean is not known here)
    assert!(!program_is_absent(OsStr::new("./shale-no-such-program-4f9a"), path));
    assert!(!program_is_absent(OsStr::new("bin/shale-no-such-program-4f9a"), path));
    assert!(!program_is_absent(OsStr::new(""), path));
    for entry in ["", "relative"] {
        let path = format!("{}:{entry}", other.display());
        assert!(!program_is_absent(OsStr::new("shale-no-such-program-4f9a"), Some(OsStr::new(&path))), "PATH entry {entry:?}");
    }
}

// spec: SEC-060
#[test]
fn sec_060_the_macos_profile_allows_a_unix_socket_only_where_the_policy_names_it() {
    let dir = test_dir::TestDir::new("sbpl-sockets");
    let (file, folder) = (dir.join("agent.sock"), dir.join("sockets"));
    std::fs::write(&file, "").unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let text = |p: Policy| sbpl::profile(&p).unwrap();
    assert!(!text(Policy::default()).contains("unix-socket"), "blocked by default");
    let named = text(Policy { unix_sockets: vec![file.clone(), folder.clone()], ..Policy::default() });
    assert!(named.contains(&format!("(allow network-outbound (remote unix-socket (path-literal {})))\n", sbpl::literal(&file).unwrap())), "a socket file is a literal: {named}");
    assert!(named.contains(&format!("(allow network-outbound (remote unix-socket (subpath {})))\n", sbpl::literal(&folder).unwrap())), "a folder holds sockets: {named}");
    assert!(!named.contains("(allow network-outbound (remote unix-socket))"), "never the blanket rule: {named}");
    assert!(!named.contains("(allow network*)"), "only the unix sockets, not the network");
    // the whole network (no ports) covers the unix sockets of any path: they are taken out again, before the named ones are put back
    let all = text(Policy { network: true, unix_sockets: vec![file.clone()], ..Policy::default() });
    let (allow, deny, back) = (all.find("(allow network*)"), all.find("(deny network-outbound (remote unix-socket))"), all.find("(allow network-outbound (remote unix-socket (path-literal"));
    assert!(allow < deny && deny < back && back.is_some(), "network*, then the deny, then the named socket: {all}");
    assert!(!text(Policy { network: true, ..Policy::default() }).contains("remote unix-socket (path"), "no socket named, none allowed");
    // a socket (or the folder of sockets) that is not there yet is named too, as a subpath: it is what an agent is about to make
    let later = dir.join("not-yet").join("agent.sock");
    let not_yet = text(Policy { unix_sockets: vec![later.clone()], ..Policy::default() });
    assert!(not_yet.contains(&format!("(allow network-outbound (remote unix-socket (subpath {})))\n", sbpl::literal(&later).unwrap())), "{not_yet}");
    assert!(!not_yet.contains("network-bind") && !not_yet.contains("network-inbound"), "connecting is not listening: {not_yet}");
}

// spec: SEC-060
#[test]
fn sec_060_the_macos_profile_lets_a_program_listen_only_on_the_sockets_the_policy_names_for_it() {
    let dir = test_dir::TestDir::new("sbpl-listen");
    let folder = dir.join("gnupg");
    std::fs::create_dir_all(&folder).unwrap();
    let text = sbpl::profile(&Policy { unix_sockets: vec![folder.clone()], listen_sockets: vec![folder.clone()], ..Policy::default() }).unwrap();
    let path = sbpl::literal(&folder).unwrap();
    for op in ["network-bind", "network-inbound"] {
        assert!(text.contains(&format!("(allow {op} (local unix-socket (subpath {path})))\n")), "{op} for the socket folder: {text}");
    }
    assert!(text.contains(&format!("(allow network-outbound (remote unix-socket (subpath {path})))\n")), "and connect: {text}");
    assert!(!text.contains("(allow network*)") && !text.contains("(local ip") && !text.contains("(remote tcp"), "no TCP, no network: {text}");
    // a socket that is only connected to is not listened on, and the default listens nowhere
    let connect_only = sbpl::profile(&Policy { unix_sockets: vec![folder], ..Policy::default() }).unwrap();
    assert!(!connect_only.contains("network-bind") && !connect_only.contains("network-inbound"), "{connect_only}");
    assert!(!sbpl::profile(&Policy::default()).unwrap().contains("network"));
}

// spec: SEC-037, SEC-060
#[test]
fn sec_060_every_macos_profile_reads_the_root_folder_itself_and_nothing_below_it() {
    let any = [
        Policy::default(),
        Policy { network: true, ports: vec![443], ..Policy::default() },
        Policy { read: vec!["/usr".into()], write: vec!["/dev/null".into()], network: true, ..Policy::default() },
        mac_extension_policy(false, &[]),
        mac_extension_policy(true, &[443]),
    ];
    for policy in any {
        let text = sbpl::profile(&policy).unwrap();
        assert_eq!(text.matches("(allow file-read* (literal \"/\"))\n").count(), 1, "the root folder, once: {text}");
        assert!(!text.contains("(subpath \"/\")") && !text.contains("(regex") && !text.contains("(allow file-read*)"), "never the whole disk: {text}");
    }
}

// spec: SEC-060
#[cfg(unix)]
#[test]
fn sec_060_a_path_that_is_not_there_yet_is_named_as_the_kernel_will_see_it_below_a_link() {
    let dir = test_dir::TestDir::new("sbpl-real");
    let real = std::fs::canonicalize(&*dir).unwrap();
    std::fs::create_dir_all(real.join("target")).unwrap();
    std::os::unix::fs::symlink(real.join("target"), real.join("link")).unwrap();
    // as `/var/folders/x/T/work/out.pdf` is `/private/var/folders/x/T/work/out.pdf`: a link above a folder and a file that are not made yet
    let via = real.join("link").join("work").join("out.pdf");
    assert_eq!(sbpl::with_real(&via), vec![via.clone(), real.join("target").join("work").join("out.pdf")]);
    assert_eq!(sbpl::with_real(&real.join("link")), vec![real.join("link"), real.join("target")], "a path that is there is canonical, as before");
    assert_eq!(sbpl::with_real(&real.join("target")), vec![real.join("target")], "a canonical path is named once");
    let plain = real.join("target").join("not").join("there");
    assert_eq!(sbpl::with_real(&plain), vec![plain], "nothing to resolve: named once");
    assert_eq!(sbpl::with_real(Path::new("relative-and-not-there")), vec![Path::new("relative-and-not-there").to_path_buf()]);
}

// spec: SEC-060
#[test]
fn sec_060_the_macos_profile_allows_outgoing_connections_to_the_named_ports_only() {
    let with = |ports: Vec<u16>, network: bool| sbpl::profile(&Policy { network, ports, ..Policy::default() }).unwrap();
    let text = with(vec![443, 8080], true);
    assert!(text.contains("(allow network-outbound (remote tcp \"*:443\"))\n") && text.contains("(allow network-outbound (remote tcp \"*:8080\"))\n"), "{text}");
    assert!(!text.contains("(allow network*)"), "no blanket network rule when ports are named: {text}");
    assert!(!text.contains("unix-socket"), "named ports are TCP only: a unix socket needs the policy's unix_sockets (an agent, a credential helper, the askpass channel): {text}");
    let socket = sbpl::profile(&Policy { network: true, ports: vec![443], unix_sockets: vec!["/var/run/agent.sock".into()], ..Policy::default() }).unwrap();
    assert!(socket.contains("(remote unix-socket (subpath \"/var/run/agent.sock\")))\n") && socket.contains("\"*:443\"") && !socket.contains("(deny network"), "ports and a unix socket: {socket}");
    assert!(with(vec![], true).contains("(allow network*)"), "no ports: every connection");
    assert!(!with(vec![443], false).contains("network"), "ports without the network allow nothing");
}

// spec: SEC-061
#[test]
fn sec_061_what_the_system_can_do_is_said_in_one_line() {
    let all = Support { files: true, network: true, how: "Landlock ABI 7, network namespace".into(), missing: None };
    assert_eq!(all.describe(), "confined (Landlock ABI 7, network namespace)");
    let part = Support { files: true, network: false, how: "Landlock ABI 3".into(), missing: Some("the network is not stopped".into()) };
    assert_eq!(part.describe(), "partly confined (Landlock ABI 3; the network is not stopped)");
    let none = Support { files: false, network: false, how: "none".into(), missing: Some("this kernel has no Landlock".into()) };
    assert_eq!(none.describe(), "not confined (this kernel has no Landlock)");
}

// spec: SEC-061
#[test]
fn sec_061_the_first_unconfined_start_of_a_session_raises_one_notice_that_names_the_program() {
    let n = Notice::new();
    assert_eq!(n.take(), None, "nothing to say before a start");
    n.unconfined_start(std::ffi::OsStr::new("/usr/bin/lualatex"), "not confined (this kernel has no Landlock)");
    let text = n.take().expect("a notice");
    assert!(text.contains("lualatex") && !text.contains("/usr/bin") && text.contains("this kernel has no Landlock"), "{text}");
    assert_eq!(n.take(), None, "it is shown once");
    n.unconfined_start(std::ffi::OsStr::new("biber"), "again");
    assert_eq!(n.take(), None, "a second unconfined start says nothing more in the same session");
}

// spec: SEC-037
#[test]
fn sec_037_a_path_is_quoted_in_the_profile_and_one_with_a_control_character_is_refused() {
    let quoted = sbpl::literal(Path::new("a\"b\\c)(allow network*)")).unwrap();
    assert_eq!(quoted, "\"a\\\"b\\\\c)(allow network*)\"");
    // the quote stays closed: the text has no unescaped quote inside
    let inner = &quoted[1..quoted.len() - 1];
    assert!(!inner.replace("\\\\", "").replace("\\\"", "").contains('"'));
    for bad in ["a\nb", "a\0b", "a\rb", "\u{7f}"] {
        assert!(sbpl::literal(Path::new(bad)).is_none(), "{bad:?}");
        assert!(sbpl::profile(&Policy { read: vec![format!("/{bad}").into()], ..Policy::default() }).is_none());
        assert!(sbpl::profile(&Policy { write: vec![format!("/{bad}").into()], ..Policy::default() }).is_none());
    }
    assert_eq!(sbpl::literal(Path::new("Müller Ordner")).unwrap(), "\"Müller Ordner\"");
}

/// The policy of an extension helper `shale-source-mail` on a Mac: `extension_helper`'s own, with the system folders of macOS added
/// that it reads there (not `/Volumes`: see `ext_069_a_helper_does_not_read_the_volumes_folder_of_macos`), the helper's install
/// folder in the app bundle, and its data folder below the person's home.
fn mac_extension_policy(network: bool, ports: &[u16]) -> Policy {
    let exe = Path::new("/Applications/Shale.app/Contents/Resources/shale-source-mail");
    let data = Path::new("/Users/ann/Library/Application Support/shale/addons/mail");
    let mut p = crate::sandbox::policies::extension_helper(exe, data, network, ports);
    p.read.extend(["/System", "/Library", "/private/etc", "/Applications/Shale.app/Contents/Resources"].map(std::path::PathBuf::from));
    p
}

// spec: EXT-069
// the text is tested here; a program started under it is tested on a Mac by `macos_run::*` (SEC-B13)
#[test]
fn ext_069_the_macos_profile_of_a_helper_reads_the_system_its_install_folder_and_its_data_folder_and_writes_the_data_folder_only() {
    let policy = mac_extension_policy(false, &[]);
    let text = sbpl::profile(&policy).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(&lines[..2], ["(version 1)", "(deny default)"]);
    // the folder as the policy spells it (on another system than a Mac a path written like a Mac's gets what that system adds to it)
    let data = sbpl::literal(&policy.kept[0]).unwrap();
    let read = lines.iter().rfind(|l| l.starts_with("(allow file-read*")).unwrap();
    for want in ["/System", "/Library", "/usr", "/Applications/Shale.app/Contents/Resources"] {
        assert!(read.contains(&format!("(subpath \"{want}\")")), "{want} is read: {read}");
    }
    assert!(read.contains(&format!("(subpath {data})")), "the data folder is read: {read}");
    assert!(!read.contains("/Volumes"), "no other drives: {read}");
    assert!(!text.replace(&data, "").contains("/Users"), "the person's home appears only as the data folder: {text}");
    let write = lines.iter().find(|l| l.starts_with("(allow file-write*")).unwrap();
    assert!(write.contains(&format!("(subpath {data})")) && write.contains("(subpath \"/dev/null\")"), "{write}");
    assert!(!write.contains("/System") && !write.contains("/Applications") && !write.contains("/usr"), "only the data folder and /dev/null are written: {write}");
    assert!(!text.contains("network") && !text.contains("unix-socket"), "no network capability: no network rule at all: {text}");
}

// spec: EXT-069
#[test]
fn ext_069_the_macos_profile_of_a_helper_has_the_network_only_when_the_manifest_has_it_and_ports_when_it_names_them() {
    let any = sbpl::profile(&mac_extension_policy(true, &[])).unwrap();
    assert!(any.contains("(allow network-outbound (remote tcp \"*:*\"))\n"), "any port, outbound: {any}");
    assert!(!any.contains("network*") && !any.contains("network-bind") && !any.contains("network-inbound") && !any.contains("unix-socket"), "outbound only, never listening, no unix socket of the desktop: {any}");
    let named = sbpl::profile(&mac_extension_policy(true, &[443, 8443])).unwrap();
    assert!(named.contains("(allow network-outbound (remote tcp \"*:443\"))\n") && named.contains("(allow network-outbound (remote tcp \"*:8443\"))\n"), "{named}");
    assert!(!named.contains("network*") && !named.contains("(remote tcp \"*:*\")") && !named.contains("unix-socket"), "{named}");
    // ports without the network capability open nothing
    assert!(!sbpl::profile(&mac_extension_policy(false, &[443])).unwrap().contains("network"));
    // the other rules are the same with and without the network: the data folder is the only write folder
    let writes = |t: &str| t.lines().find(|l| l.starts_with("(allow file-write*")).map(str::to_string);
    assert_eq!(writes(&any), writes(&named));
}

// spec: EXT-079
// the text is tested here; a program started under it is tested on a Mac by `macos_run::*` (SEC-B13)
#[test]
fn ext_079_the_macos_profile_of_a_helper_looks_up_only_the_listed_mach_services() {
    use crate::sandbox::sbpl::{HELPER_MACH_SERVICES, MDNS_SOCKET};
    let rules = |t: &str| t.lines().filter(|l| l.contains("mach-lookup")).map(str::to_string).collect::<Vec<_>>();
    let none = sbpl::profile(&mac_extension_policy(false, &[])).unwrap();
    assert_eq!(rules(&none).len(), 1, "one rule: {none}");
    assert!(!none.contains("(allow mach-lookup)"), "never every service: {none}");
    for (name, why) in HELPER_MACH_SERVICES {
        assert!(none.contains(&format!("(global-name \"{name}\")")) && !why.is_empty(), "{name} is looked up, and its reason is written down");
    }
    assert!(!none.contains(MDNS_SOCKET), "the resolver's socket is for the network only");
    let net = sbpl::profile(&mac_extension_policy(true, &[443])).unwrap();
    assert_eq!(rules(&net), rules(&none), "the network adds no Mach service (a run resolves names through the resolver's socket alone): {net}");
    assert!(net.contains(&format!("(allow network-outbound (literal \"{MDNS_SOCKET}\"))")), "{net}");
    // the services of the framework side are not in it
    for never in ["SecurityServer", "cfprefsd", "trustd", "windowserver", "pasteboard", "coreservices", "configd", "dnssd"] {
        assert!(!net.to_lowercase().contains(&never.to_lowercase()), "{never}");
    }
    // every other program keeps the broad rules as before
    let other = sbpl::profile(&Policy { network: true, ..Policy::default() }).unwrap();
    assert!(other.contains("(allow mach-lookup)\n") && other.contains("(allow network*)"), "{other}");
}

// spec: EXT-079, EXT-178
// the text is tested here; the Matrix helper under it is tested on a Mac by `extension::shipped_helpers_tests::ext_079_the_tls_check_*` and `ext_178_*`
#[test]
fn ext_079_a_helper_that_checks_tls_itself_also_looks_up_the_listed_trust_services_and_no_other() {
    use crate::sandbox::sbpl::{HELPER_MACH_SERVICES, HELPER_TLS_MACH_SERVICES};
    let rules = |t: &str| t.lines().filter(|l| l.contains("mach-lookup")).map(str::to_string).collect::<Vec<_>>();
    let plain = sbpl::profile(&mac_extension_policy(false, &[])).unwrap();
    let tls = sbpl::profile(&Policy { macos_tls: true, ..mac_extension_policy(false, &[]) }).unwrap();
    assert_eq!(rules(&tls).len(), 1, "one rule: {tls}");
    assert!(!tls.contains("(allow mach-lookup)\n"), "never every service: {tls}");
    for (name, why) in HELPER_MACH_SERVICES.iter().chain(HELPER_TLS_MACH_SERVICES) {
        assert!(tls.contains(&format!("(global-name \"{name}\")")) && !why.is_empty(), "{name} is looked up, and its reason is written down");
    }
    for (name, _) in HELPER_TLS_MACH_SERVICES {
        assert!(!plain.contains(name), "a helper that does no TLS of its own has no trust service: {name}");
    }
    // the trust services only: the rest of the framework side stays out
    for never in ["SecurityServer", "cfprefsd", "windowserver", "pasteboard", "coreservices", "configd", "dnssd"] {
        assert!(!tls.to_lowercase().contains(&never.to_lowercase()), "{never}");
    }
    // everything else of the profile is the plain helper's
    let without = |t: &str| t.lines().filter(|l| !l.contains("mach-lookup")).map(str::to_string).collect::<Vec<_>>();
    assert_eq!(without(&tls), without(&plain));
}

/// Programs started under the real macOS profile (SEC-B13). On macOS every program died at its start (`deny(1) file-read-data /`, then
/// SIGABRT) until the profile read the root folder; these start real programs through the real launch path ([`crate::program::confined`])
/// with the policies Shale uses, so the next run on a Mac proves the profile and not only its text.
#[cfg(target_os = "macos")]
mod macos_run {
    use super::*;
    use crate::sandbox::curl::{curl, Fetch};
    use crate::sandbox::policies::{self, git::GitRun};
    use std::io::{Read, Write};
    use std::os::unix::process::ExitStatusExt;
    use std::path::PathBuf;
    use std::process::{Output, Stdio};
    use std::time::{Duration, Instant};

    /// Start `program` as Shale does and wait for it at most a minute. A program that the sandbox kills (a signal, not an exit code)
    /// fails the test with the signal and what it said, which is how the missing rule of the profile showed.
    fn start(program: &Path, policy: &Policy, args: &[&str], cwd: &Path) -> Output {
        assert!(crate::sandbox::launch(program.as_os_str(), policy).wrapped, "the program runs in the sandbox, never without it");
        let mut cmd = crate::program::confined(program, policy);
        cmd.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        policies::private_home(&mut cmd, cwd);
        let mut child = crate::program::spawn(&mut cmd).unwrap_or_else(|e| panic!("{} did not start: {e}", program.display()));
        let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let (out, err) = (std::thread::spawn(move || drain(&mut out)), std::thread::spawn(move || drain(&mut err)));
        let limit = Instant::now() + test_dir::HANG_GUARD;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() > limit {
                let _ = child.kill();
                panic!("{} did not end within the hang guard", program.display());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let output = Output { status, stdout: out.join().unwrap(), stderr: err.join().unwrap() };
        if let Some(signal) = output.status.signal() {
            panic!("{} {args:?} was killed by signal {signal}; it said: {}", program.display(), String::from_utf8_lossy(&output.stderr));
        }
        output
    }

    fn drain(from: &mut impl Read) -> Vec<u8> {
        let mut bytes = Vec::new();
        let _ = from.read_to_end(&mut bytes);
        bytes
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    /// The program is found where Shale looks for it.
    fn find(name: &str) -> Option<PathBuf> {
        let found = crate::program::find_in(name, &crate::program::search_dirs(&[]));
        if found.is_none() {
            eprintln!("skipping: {name} is not installed here");
        }
        found
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_program_starts_and_ends_under_the_macos_profile() {
        let dir = test_dir::TestDir::new("macos-true");
        let out = start(Path::new("/usr/bin/true"), &policies::pandoc_query(Path::new("/usr/bin/true")), &[], &dir);
        assert!(out.status.success(), "true: {:?} {}", out.status, text(&out.stderr));
        let out = start(Path::new("/usr/bin/false"), &policies::pandoc_query(Path::new("/usr/bin/false")), &[], &dir);
        assert_eq!(out.status.code(), Some(1), "false ends with its own code, so the profile does not hide what a program says");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_curl_runs_under_the_macos_profile_of_its_policy_and_reaches_a_server_on_this_computer() {
        let dir = test_dir::TestDir::new("macos-curl");
        let curl_program = Path::new("/usr/bin/curl");
        let fetch = |url: &'static str| Fetch { url, output_dir: None, timeout: Duration::from_secs(20), max_bytes: None, read_also: &[] };
        let out = start(curl_program, &curl(&fetch("https://example.org/")), &["--version"], &dir);
        assert!(out.status.success() && text(&out.stdout).starts_with("curl "), "curl --version: {:?} {}", out.status, text(&out.stderr));
        // a server on 127.0.0.1 that answers once; it ends at its limit, so a curl that never connects is a failure and not a hang
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let limit = Instant::now() + Duration::from_secs(30);
            while Instant::now() < limit {
                if let Ok((mut stream, _)) = listener.accept() {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let _ = stream.read(&mut [0u8; 2048]);
                    let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nhello");
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let url: &'static str = Box::leak(format!("http://127.0.0.1:{port}/a").into_boxed_str());
        let policy = curl(&fetch(url));
        let out = start(curl_program, &policy, &["-q", "-sS", "--max-time", "20", url], &dir);
        assert!(out.status.success() && out.stdout == b"hello", "curl to the server of this computer: {:?} {} {}", out.status, text(&out.stdout), text(&out.stderr));
        server.join().unwrap();
    }

    // spec: SEC-060
    #[test]
    fn sec_060_git_makes_and_reads_a_repository_under_the_macos_profile_of_its_policy() {
        let Some(git) = find("git") else { return };
        let dir = test_dir::TestDir::new("macos-git");
        let (vault, temp, home) = (dir.join("vault"), dir.join("tmp"), dir.join("home"));
        for d in [&vault, &temp, &home] {
            std::fs::create_dir_all(d).unwrap();
        }
        let env = |name: &str| -> Option<std::ffi::OsString> {
            match name {
                "HOME" => Some(home.clone().into_os_string()),
                "GIT_CONFIG_SYSTEM" => Some("/dev/null".into()),
                _ => None,
            }
        };
        let local = policies::git::local(&GitRun { program: &git, dir: &vault, git_dirs: &[], temp: &temp, env: &env });
        let out = start(&git, &local, &["init", "-q", "-b", "main"], &vault);
        assert!(out.status.success() && vault.join(".git").is_dir(), "git init: {:?} {}", out.status, text(&out.stderr));
        std::fs::write(vault.join("note.md"), "a note\n").unwrap();
        let out = start(&git, &local, &["status", "--porcelain"], &vault);
        assert!(out.status.success() && text(&out.stdout).contains("note.md"), "git status: {:?} {} {}", out.status, text(&out.stdout), text(&out.stderr));
        // the answer is on standard output, whatever the program says on standard error: Apple's own `/usr/bin/git` is a shim that
        // complains on standard error that it cannot write its cache in the per-user temporary folder, and still ends with 0
        let out = start(&git, &policies::git::probe(&git, None), &["--version"], &dir);
        assert!(out.status.success() && text(&out.stdout).starts_with("git version "), "git --version: {:?} {} {}", out.status, text(&out.stdout), text(&out.stderr));
    }

    // spec: SEC-060
    #[test]
    fn sec_060_git_version_works_with_a_gitconfig_the_probe_profile_does_not_name_and_from_inside_a_repository() {
        let Some(git) = find("git") else { return };
        // the home has a configuration (a link to one elsewhere, as a dotfiles folder has it, which names an include); the probe policy names neither
        let dir = test_dir::TestDir::new("macos-git-version");
        let (home, dotfiles) = (dir.join("home"), dir.join("dotfiles"));
        for d in [&home, &dotfiles] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(dotfiles.join("extra"), "[user]\n\tname = Someone\n").unwrap();
        std::fs::write(dotfiles.join("gitconfig"), "[include]\n\tpath = extra\n[core]\n\tpager = cat\n").unwrap();
        std::os::unix::fs::symlink(dotfiles.join("gitconfig"), home.join(".gitconfig")).unwrap();
        // the test process runs in the crate folder, which is a repository in a checkout: its `.git` is no folder the probe profile reads
        let git = crate::git::Git { program: git, env: vec![("HOME".into(), home.into_os_string())] };
        let version = git.version();
        assert!(version.as_deref().is_some_and(|v| v.starts_with("git version ")), "git --version: {version:?}");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_program_lists_the_root_folder_but_neither_the_home_folder_nor_a_file_outside_its_policy() {
        let ls = Path::new("/bin/ls");
        let dir = test_dir::TestDir::new("macos-outside");
        let out = start(ls, &policies::pandoc_query(ls), &["/"], &dir);
        assert!(out.status.success() && text(&out.stdout).lines().any(|l| l == "System"), "ls /: {:?} {} {}", out.status, text(&out.stdout), text(&out.stderr));
        let home = crate::userdirs::home_dir().expect("a home folder");
        let out = start(ls, &policies::pandoc_query(ls), &[&home.to_string_lossy()], &dir);
        assert!(!out.status.success() && text(&out.stdout).is_empty(), "the home folder is not listed: {} {}", text(&out.stdout), text(&out.stderr));
        // a file in the temporary folder (below the link `/var`, which the kernel sees as `/private/var`): read only when the policy names it
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, "SHALE-CANARY-9b1c").unwrap();
        let cat = Path::new("/bin/cat");
        let out = start(cat, &policies::pandoc_query(cat), &[&secret.to_string_lossy()], &dir);
        assert!(!out.status.success() && !text(&out.stdout).contains("CANARY"), "a file outside the policy is not read: {}", text(&out.stderr));
        let out = start(cat, &policies::media(cat, &secret, policies::MediaRun::Probe), &[&secret.to_string_lossy()], &dir);
        assert!(out.status.success() && text(&out.stdout).contains("SHALE-CANARY-9b1c"), "a file the policy names is read: {} {}", text(&out.stdout), text(&out.stderr));
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_folder_that_is_not_there_yet_can_be_made_and_written_when_the_policy_names_it() {
        let sh = Path::new("/bin/sh");
        let dir = test_dir::TestDir::new("macos-new-folder");
        // `dir` is below `/var/folders`, a link; the profile also names the real path, though nothing is there when it is made. Only the
        // folder the policy names is made: `mkdir -p` of a folder two levels down would make its parent too, which the policy does not name
        let work = dir.join("work");
        let mut policy = policies::pandoc_query(sh);
        policy.write.push(work.clone());
        // the program starts in the root folder, which every policy reads (the folder of `dir` is not in it, and a shell complains of a working folder it cannot read)
        let out = start(sh, &policy, &["-c", "mkdir -p \"$1\" && echo made > \"$1/out.txt\"", "sh", &work.to_string_lossy()], Path::new("/"));
        assert!(out.status.success() && std::fs::read_to_string(work.join("out.txt")).unwrap() == "made\n", "{:?} {}", out.status, text(&out.stderr));
        let out = start(sh, &policy, &["-c", "echo no > \"$1\"", "sh", &dir.join("beside.txt").to_string_lossy()], Path::new("/"));
        assert!(!out.status.success() && !dir.join("beside.txt").exists(), "a file beside it is not written");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_program_listens_on_a_unix_socket_only_where_the_policy_names_it() {
        let perl = Path::new("/usr/bin/perl");
        let dir = test_dir::TestDir::new("macos-listen");
        let (sockets, elsewhere) = (dir.join("gnupg"), dir.join("elsewhere"));
        for d in [&sockets, &elsewhere] {
            std::fs::create_dir_all(d).unwrap();
        }
        // the socket is not there when the profile is made; the program binds it, connects to it and takes the connection
        let script = "use IO::Socket::UNIX; my $p = shift; my $l = IO::Socket::UNIX->new(Local => $p, Listen => 1) or die \"bind: $!\"; \
                      my $c = IO::Socket::UNIX->new(Peer => $p) or die \"connect: $!\"; my $s = $l->accept or die \"accept: $!\"; \
                      print $c \"ping\\n\"; $c->flush; print scalar <$s>;";
        let mut policy = policies::gnupg_query(perl);
        policy.unix_sockets = vec![sockets.clone()];
        policy.write.push(sockets.clone());
        policy.listen_sockets = vec![sockets.clone()];
        let out = start(perl, &policy, &["-e", script, &sockets.join("S.agent").to_string_lossy()], &dir);
        assert!(out.status.success() && text(&out.stdout) == "ping\n", "bind, connect and accept in the named folder: {:?} {} {}", out.status, text(&out.stdout), text(&out.stderr));
        let out = start(perl, &policy, &["-e", script, &elsewhere.join("S.agent").to_string_lossy()], &dir);
        assert!(!out.status.success(), "no socket is made in a folder the policy does not name: {}", text(&out.stdout));
        let out = start(perl, &Policy { listen_sockets: vec![], ..policy }, &["-e", script, &sockets.join("S.other").to_string_lossy()], &dir);
        assert!(!out.status.success(), "naming a socket to connect to is not naming it to listen on: {}", text(&out.stdout));
    }

    // spec: SEC-060
    #[test]
    fn sec_060_pandoc_and_ffmpeg_start_under_the_macos_profile() {
        let dir = test_dir::TestDir::new("macos-media");
        if let Some(pandoc) = find("pandoc") {
            let out = start(&pandoc, &policies::pandoc_query(&pandoc), &["--version"], &dir);
            assert!(out.status.success() && text(&out.stdout).starts_with("pandoc"), "pandoc --version: {:?} {}", out.status, text(&out.stderr));
        }
        if let Some(ffmpeg) = find("ffmpeg") {
            let out = start(&ffmpeg, &policies::pandoc_query(&ffmpeg), &["-version"], &dir);
            assert!(out.status.success() && text(&out.stdout).starts_with("ffmpeg"), "ffmpeg -version: {:?} {}", out.status, text(&out.stderr));
        }
    }
}

// spec: EXT-482
#[test]
fn ext_482_a_pinned_folder_is_written_in_and_never_removed_or_renamed() {
    let out = Path::new("/data").join("shale").join("addon-run").join("matrix").join("out");
    let text = sbpl::profile(&Policy { write: vec![out.clone()], pinned: vec![out], ..Policy::default() }).unwrap();
    let (allow, deny) = (text.find("(allow file-write*").expect("written"), text.find("(deny file-write-unlink (literal ").expect("pinned"));
    assert!(allow < deny, "the last rule that matches wins: {text}");
}

/// A policy with `path` in one of its lists, by the number of the list.
#[cfg(unix)]
fn with_path(list: usize, path: std::path::PathBuf) -> Policy {
    let mut policy = Policy { read: vec!["/System".into()], write: vec!["/dev/null".into()], ..Policy::default() };
    [&mut policy.read, &mut policy.write, &mut policy.pinned, &mut policy.unix_sockets, &mut policy.listen_sockets][list].push(path);
    policy
}

// spec: SEC-061
#[cfg(unix)]
#[test]
fn sec_061_a_start_whose_profile_cannot_be_written_is_one_that_the_sandbox_denies_and_never_a_plain_one() {
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::OsStringExt;
    let dir = test_dir::TestDir::new("sbpl-refused");
    let odd = dir.join("line\nbreak");
    std::fs::create_dir(&odd).unwrap();
    let link = dir.join("plain-name");
    std::os::unix::fs::symlink(&odd, &link).unwrap();
    let not_text = std::path::PathBuf::from(OsString::from_vec(b"/work/\xff".to_vec()));
    // in every list of the policy, through a link to such a folder, and a name that is not text
    let cases = (0..5).map(|list| with_path(list, odd.clone())).chain([with_path(0, link), with_path(1, not_text), with_path(1, "/work/bell\u{7}".into())]);
    for policy in cases {
        let (launch, why) = sbpl::start(OsStr::new("/usr/bin/git"), &policy);
        assert!(launch.wrapped, "{policy:?}");
        assert_eq!(launch.program, OsStr::new(sbpl::SANDBOX_EXEC));
        assert_eq!(launch.args, ["-p", sbpl::DENY_ALL, "/usr/bin/git"].map(OsString::from));
        let why = why.expect("a reason");
        assert!(why.contains("name of the folder") && why.contains("Rename the folder"), "{why}");
        assert!(!why.chars().any(char::is_control), "{why:?}");
    }
    assert_eq!(sbpl::DENY_ALL, "(version 1)\n(deny default)\n");
    // a program whose own name cannot be written is not named to `sandbox-exec`
    let (launch, _) = sbpl::start(odd.join("tool").as_os_str(), &with_path(0, odd.clone()));
    assert_eq!(launch.args.last().unwrap(), OsStr::new("/var/empty/not-started"));
    // every other start gets its profile
    let policy = with_path(0, dir.join("plain"));
    let (launch, why) = sbpl::start(OsStr::new("git"), &policy);
    assert!(launch.wrapped && why.is_none());
    assert!(launch.args[1].to_str().unwrap().contains("(allow process-exec)"), "{:?}", launch.args);
}

// spec: SEC-061
#[test]
fn sec_061_a_refused_start_raises_its_own_notice_once_without_a_control_character() {
    let notice = Notice::new();
    notice.unconfined_start("tar".as_ref(), "why not");
    assert!(notice.take().is_some());
    notice.refused_start("/opt/odd\n/to\rol".as_ref(), "the words of the reason");
    let text = notice.take().expect("an earlier notice does not hide it");
    assert_eq!(text, "to\u{fffd}ol was not started: the words of the reason");
    notice.refused_start("other".as_ref(), "again");
    assert_eq!(notice.take(), None, "once a run");
}

// spec: SEC-061
#[cfg(target_os = "macos")]
#[test]
fn sec_061_a_program_whose_folder_the_profile_cannot_name_does_not_run() {
    let dir = test_dir::TestDir::new("sbpl-not-run");
    let odd = dir.join("line\nbreak");
    std::fs::create_dir(&odd).unwrap();
    let made = odd.join("made");
    let status = crate::program::confined("/usr/bin/touch", &Policy { write: vec![odd], ..Policy::default() }).arg(&made).status().expect("sandbox-exec starts");
    assert!(!status.success() && !made.exists(), "{status:?}");
}
