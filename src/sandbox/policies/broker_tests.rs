//! The policies around the connection broker (SEC-067, SEC-071, SEC-072, SEC-075): what the broker's sandbox names, and that a
//! program that connects through it has no network and no resolver.

use super::*;
use crate::sandbox::curl::resolver_sockets_where;

fn paths(p: &[PathBuf]) -> Vec<&Path> {
    p.iter().map(PathBuf::as_path).collect()
}

// spec: SEC-067, SEC-072
#[test]
fn sec_072_the_broker_has_the_network_and_the_resolver_and_no_file_but_its_endpoint_folder() {
    let dir = test_dir::TestDir::new("broker-policy");
    // an absolute path outside the home folder on every system (a path without a drive is not absolute on Windows, #1250)
    let exe = Path::new(if cfg!(windows) { r"C:\Program Files\Shale\shale.exe" } else { "/opt/shale/bin/shale" });
    let p = policy(exe, &dir);
    assert!(p.network && p.ports.is_empty(), "the broker makes the connections, to any port the grant names");
    assert_eq!(p.write, [PathBuf::from("/dev/null"), dir.to_path_buf()], "it writes only in its endpoint folder");
    let install = exe.parent().unwrap().to_path_buf();
    assert!(p.read.contains(&PathBuf::from("/usr")) && p.read.contains(&install), "the system and its own program: {:?}", p.read);
    assert!(p.read.contains(&PathBuf::from("/run/systemd/resolve")), "it resolves");
    assert!(p.unix_sockets.contains(&dir.to_path_buf()), "it makes its socket there");
    // nothing of the person's: no home, no key folder, no data folder
    let home = crate::userdirs::home_dir();
    assert!(!p.read.iter().chain(&p.write).any(|r| home.as_ref().is_some_and(|h| r.starts_with(h) && r != exe)), "no home: {p:?}");
    // none of Shale's environment: no proxy, no token, no home
    match &p.env {
        Env::Clean(names) => assert!(names.iter().all(|n| !["HOME", "USERPROFILE", "PATH", "https_proxy", "HTTPS_PROXY", "http_proxy", "all_proxy"].contains(&n.to_string_lossy().as_ref())), "{names:?}"),
        Env::Inherit => panic!("the broker gets a clean environment"),
    }
}

// spec: SEC-071, SEC-075
#[test]
fn sec_075_a_program_through_the_broker_has_no_network_no_port_and_no_resolver_path() {
    let socket = Path::new("/run/shale-broker/1-0/s.sock");
    let resolver = resolver_sockets_where(&|_| true);
    let mut direct = crate::sandbox::curl::curl_with(&crate::sandbox::curl::Fetch { url: "https://example.org/", output_dir: None, timeout: std::time::Duration::from_secs(30), max_bytes: None, read_also: &[] }, &|_| None);
    direct.unix_sockets.extend(resolver.iter().cloned());
    direct.unix_sockets.push(PathBuf::from("/run/user/1000/askpass"));
    let p = through(&direct, socket);
    assert!(!p.network && p.ports.is_empty());
    assert_eq!(paths(&p.unix_sockets), [Path::new("/run/user/1000/askpass"), socket], "the sockets that were not the resolver's stay, and the endpoint is added");
    assert!(!p.read.contains(&PathBuf::from("/run/systemd/resolve")), "{:?}", p.read);
    assert!(resolver.iter().all(|r| !p.unix_sockets.contains(r) && !p.read.contains(r)), "no resolver socket, no nscd, no mDNSResponder: {p:?}");
    assert!(p.read.contains(&PathBuf::from("/usr")), "the files of the program are its own");
}

// spec: SEC-071, SEC-075
#[test]
fn sec_075_a_git_remote_through_the_broker_has_no_network_and_keeps_its_agent_and_askpass_sockets() {
    let dir = test_dir::TestDir::new("broker-git");
    let (vault, temp) = (dir.join("vault"), dir.join("tmp"));
    let agent = dir.join("agent.sock");
    let env = |name: &str| (name == "SSH_AUTH_SOCK").then(|| agent.clone().into_os_string());
    let run = crate::sandbox::policies::git::GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &temp, env: &env };
    let direct = crate::sandbox::policies::git::remote(&run, &crate::sandbox::policies::git::Remote::Ssh(None));
    assert!(direct.network, "the policy that Windows keeps");
    let socket = dir.join("b/s.sock");
    let p = through(&direct, &socket);
    assert!(!p.network && p.ports.is_empty(), "no network, no port: {p:?}");
    assert!(p.unix_sockets.contains(&agent) && p.unix_sockets.contains(&socket), "{:?}", p.unix_sockets);
    assert!(resolver_sockets_where(&|_| true).iter().all(|r| !p.unix_sockets.contains(r)), "no resolver socket: {:?}", p.unix_sockets);
}
