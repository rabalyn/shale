//! The profile of the macOS sandbox (SEC-037): pure text built from a policy, tested on every system (only macOS runs it).

use crate::sandbox::notice::Notice;
use crate::sandbox::{sbpl, Policy, Support};
use std::path::Path;

// spec: SEC-037
#[test]
fn sec_037_the_macos_profile_denies_by_default_and_allows_reading_the_given_folders_and_writing_the_work_folder_only() {
    let policy = Policy { read: vec![Path::new("tex").join("tree"), "/System".into()], write: vec![Path::new("work").to_path_buf(), "/dev/null".into()], ..Policy::default() };
    let text = sbpl::profile(&policy).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(&lines[..2], ["(version 1)", "(deny default)"]);
    let read = lines.iter().find(|l| l.starts_with("(allow file-read*")).unwrap();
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
    assert!(socket.contains("(remote unix-socket (path-literal \"/var/run/agent.sock\")))\n") && socket.contains("\"*:443\"") && !socket.contains("(deny network"), "ports and a unix socket: {socket}");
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
        assert!(sbpl::profile(&Policy { read: vec![bad.into()], ..Policy::default() }).is_none());
        assert!(sbpl::profile(&Policy { write: vec![bad.into()], ..Policy::default() }).is_none());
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
// reviewed by reading and tested as text here; `sandbox-exec` itself was never run on a Mac for this
#[test]
fn ext_069_the_macos_profile_of_a_helper_reads_the_system_its_install_folder_and_its_data_folder_and_writes_the_data_folder_only() {
    let text = sbpl::profile(&mac_extension_policy(false, &[])).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(&lines[..2], ["(version 1)", "(deny default)"]);
    let data = sbpl::literal(Path::new("/Users/ann/Library/Application Support/shale/addons/mail")).unwrap();
    let read = lines.iter().find(|l| l.starts_with("(allow file-read*")).unwrap();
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
// reviewed by reading and tested as text here; `sandbox-exec` itself was never run on a Mac for this
#[test]
fn ext_079_the_macos_profile_of_a_helper_looks_up_only_the_listed_mach_services() {
    use crate::sandbox::sbpl::{HELPER_MACH_SERVICES, HELPER_NETWORK_MACH_SERVICES, MDNS_SOCKET};
    let rules = |t: &str| t.lines().filter(|l| l.contains("mach-lookup")).map(str::to_string).collect::<Vec<_>>();
    let none = sbpl::profile(&mac_extension_policy(false, &[])).unwrap();
    assert_eq!(rules(&none).len(), 1, "one rule: {none}");
    assert!(!none.contains("(allow mach-lookup)"), "never every service: {none}");
    for (name, why) in HELPER_MACH_SERVICES {
        assert!(none.contains(&format!("(global-name \"{name}\")")) && !why.is_empty(), "{name} is looked up, and its reason is written down");
    }
    for (name, why) in HELPER_NETWORK_MACH_SERVICES {
        assert!(!none.contains(name), "{name} is for a helper with the network only");
        assert!(!why.is_empty());
    }
    assert!(!none.contains(MDNS_SOCKET), "the resolver's socket is for the network only");
    let net = sbpl::profile(&mac_extension_policy(true, &[443])).unwrap();
    assert_eq!(rules(&net).len(), 1, "{net}");
    for (name, _) in HELPER_MACH_SERVICES.iter().chain(HELPER_NETWORK_MACH_SERVICES) {
        assert!(net.contains(&format!("(global-name \"{name}\")")), "{name}");
    }
    assert!(net.contains(&format!("(allow network-outbound (literal \"{MDNS_SOCKET}\"))")), "{net}");
    // the services of the framework side are not in it
    for never in ["SecurityServer", "cfprefsd", "trustd", "windowserver", "pasteboard", "coreservices"] {
        assert!(!net.to_lowercase().contains(&never.to_lowercase()), "{never}");
    }
    // every other program keeps the broad rules as before
    let other = sbpl::profile(&Policy { network: true, ..Policy::default() }).unwrap();
    assert!(other.contains("(allow mach-lookup)\n") && other.contains("(allow network*)"), "{other}");
}
