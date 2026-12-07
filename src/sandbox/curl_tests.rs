//! The policies of curl and tar (SEC-060, SEC-B13): what they name, and, against the kernel and the real `curl`, that
//! the sandbox holds where the program's own checks are set aside. The tests with the kernel skip with a printed note
//! where there is no curl or no Landlock.

use super::*;

fn no_env(_: &str) -> Option<String> {
    None
}

fn fetch<'a>(url: &'a str, output_dir: Option<&'a Path>) -> Fetch<'a> {
    Fetch { url, follows: false, output_dir, timeout: Duration::from_secs(30), max_bytes: None, read_also: &[] }
}

// spec: SEC-060
#[test]
fn sec_060_the_port_of_an_address_is_its_own_or_the_one_of_its_scheme() {
    assert_eq!(port_of("https://example.org/a"), Some(443));
    assert_eq!(port_of("http://example.org/a?x=1:2"), Some(80));
    assert_eq!(port_of("https://example.org:8443/a"), Some(8443));
    assert_eq!(port_of("http://127.0.0.1:3000"), Some(3000));
    assert_eq!(port_of("https://user:pw@example.org:444/a"), Some(444), "a login in the address is not the port");
    assert_eq!(port_of("https://[::1]:8080/a"), Some(8080));
    assert_eq!(port_of("https://[::1]/a"), Some(443));
    assert_eq!(port_of("https://example.org:notaport/a"), None);
    assert_eq!(port_of("file:///etc/passwd"), None);
    assert_eq!(port_of("ftp://example.org/a"), None);
}

// spec: SEC-060
#[test]
fn sec_060_curl_reads_the_system_and_no_home_and_writes_only_its_output_folder() {
    let out = Path::new("/work/out");
    let p = curl_with(&fetch("https://dav.example.org/cal/", Some(out)), &no_env);
    assert!(p.read.contains(&PathBuf::from("/etc")) && p.read.contains(&PathBuf::from("/usr")), "the system and its certificates: {:?}", p.read);
    assert!(p.read.iter().all(|r| !r.starts_with("/home") && !r.starts_with("/root") && !r.starts_with("/Users") && r != Path::new("/")), "no home: {:?}", p.read);
    assert_eq!(p.write, [PathBuf::from("/dev/null"), out.to_path_buf()], "its output folder and /dev/null");
    assert!(p.network && p.ports == [443], "https only: {:?}", p.ports);
    // an answer on standard output writes nowhere
    let p = curl_with(&fetch("https://dav.example.org/cal/", None), &no_env);
    assert_eq!(p.write, [PathBuf::from("/dev/null")]);
}

// spec: SEC-060
#[test]
fn sec_060_curl_connects_to_the_port_of_its_address_and_of_a_proxy_and_of_https_after_a_redirect() {
    assert_eq!(curl_with(&fetch("http://127.0.0.1:3000/a", None), &no_env).ports, [3000]);
    let follow = Fetch { follows: true, ..fetch("https://mirror.example.org:8443/a", None) };
    assert_eq!(curl_with(&follow, &no_env).ports, [443, 8443], "a redirect leads to https");
    let follow_http = Fetch { follows: true, ..fetch("http://127.0.0.1:3000/a", None) };
    assert!(curl_with(&follow_http, &no_env).ports.is_empty(), "an http address is this computer's: a redirect may lead to any of its ports");
    let proxied = |name: &str| {
        let name = name.to_string();
        move |n: &str| (n == name).then(|| "http://user:pw@proxy.example.org:3128".to_string())
    };
    assert_eq!(curl_with(&fetch("https://example.org/", None), &proxied("https_proxy")).ports, [443, 3128]);
    assert_eq!(curl_with(&fetch("https://example.org/", None), &proxied("ALL_PROXY")).ports, [443, 3128]);
    let bare = |n: &str| (n == "https_proxy").then(|| "proxy.example.org".to_string());
    assert_eq!(curl_with(&fetch("https://example.org/", None), &bare).ports, [443, 1080], "curl's default proxy port");
    let socks = |n: &str| (n == "all_proxy").then(|| "socks5h://[::1]:9050".to_string());
    assert_eq!(curl_with(&fetch("https://example.org/", None), &socks).ports, [443, 9050]);
    let empty = |n: &str| (n == "https_proxy").then(String::new);
    assert_eq!(curl_with(&fetch("https://example.org/", None), &empty).ports, [443], "an empty proxy is none");
}

// spec: SEC-060
#[test]
fn sec_060_curl_gets_a_clean_environment_with_the_proxy_and_certificates_but_no_home_or_curlrc() {
    let Env::Clean(names) = curl_env() else { panic!("a clean environment") };
    let has = |n: &str| names.iter().any(|x| x == n);
    assert!(has("https_proxy") && has("no_proxy") && has("SSL_CERT_FILE") && has("SystemRoot"));
    for banned in ["HOME", "CURL_HOME", "XDG_CONFIG_HOME", "USERPROFILE", "SSLKEYLOGFILE", "HTTP_PROXY", "LD_PRELOAD", "SHALE_TOKEN"] {
        assert!(!has(banned), "{banned} is not passed on");
    }
    // the certificate files the person named are read
    let p = curl_with(&fetch("https://example.org/", None), &|n| (n == "SSL_CERT_FILE").then(|| "/opt/certs/own.pem".to_string()));
    assert!(p.read.contains(&PathBuf::from("/opt/certs/own.pem")));
}

// spec: SEC-060
#[test]
fn sec_060_the_budget_matches_the_timeout_and_the_size_limit_of_a_download() {
    let to = Path::new("/work/out");
    let p = curl_with(&Fetch { timeout: Duration::from_secs(120), max_bytes: Some(1000), ..fetch("https://example.org/", Some(to)) }, &no_env);
    assert_eq!(p.budget.cpu_secs, Some(135));
    assert_eq!(p.budget.file_size, Some(1000 + (1 << 20)));
    let to_stdout = curl_with(&Fetch { max_bytes: Some(1000), ..fetch("https://example.org/", None) }, &no_env);
    assert_eq!(to_stdout.budget.file_size, None, "an answer on a pipe has no file to limit");
}

// spec: SEC-060
#[test]
fn sec_060_tar_reads_its_archive_and_writes_only_where_it_unpacks_with_no_network() {
    let p = tar(Path::new("/work/a.tar.gz"), Path::new("/work/installer"), Duration::from_secs(60));
    assert!(p.read.contains(&PathBuf::from("/work/a.tar.gz")) && p.read.contains(&PathBuf::from("/usr")));
    assert_eq!(p.write, [PathBuf::from("/work/installer"), PathBuf::from("/dev/null")]);
    assert!(!p.network && p.ports.is_empty());
}

#[cfg(target_os = "linux")]
mod kernel {
    use super::*;
    use crate::program::{confined, unconfined, Why};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::process::Command;
    use test_dir::TestDir;

    // ---------------------------------------------------------------- against the kernel and the real curl

    /// Whether these tests can run here: the real `curl` and a kernel that keeps files and (for ports) TCP connections.
    fn can_run(ports: bool) -> bool {
        if unconfined("curl", Why::TestOnly).arg("--version").output().is_err() {
            eprintln!("skipping: curl is not installed");
            return false;
        }
        if !crate::sandbox::available() || (ports && crate::sandbox::abi() < 4) {
            eprintln!("skipping: this kernel has no Landlock{}", if ports { " with a rule for ports (Linux 6.7)" } else { "" });
            return false;
        }
        true
    }

    /// A web server on 127.0.0.1 that answers every request with `hello`; its port.
    fn serve() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nhello");
            }
        });
        port
    }

    fn run(mut cmd: Command) -> (bool, String) {
        let out = cmd.output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
    }

    // spec: SEC-060, SEC-062
    #[test]
    fn sec_060_a_confined_curl_cannot_read_a_file_of_the_person_even_when_curl_itself_would() {
        if !can_run(false) {
            return;
        }
        let dir = TestDir::new("curl-canary");
        let canary = dir.join("canary.txt");
        std::fs::write(&canary, "secret").unwrap();
        let url = format!("file://{}", canary.display());
        // curl is told to accept `file://` (its own `--proto` refusal is set aside): the sandbox is what stops it
        let args = ["-q", "-sS", "--proto", "=file", "-o", "/dev/null", "-w", "%{size_download}"];
        let mut free = unconfined("curl", Why::TestOnly);
        free.args(args).arg(&url);
        let (worked, why) = run(free);
        assert!(worked, "without the sandbox curl reads the canary: {why}");
        let policy = curl_with(&fetch("https://example.org/", None), &no_env);
        let mut sandboxed = confined("curl", &policy);
        sandboxed.args(args).arg(&url);
        let (worked, _) = run(sandboxed);
        assert!(!worked, "the canary of the person is out of reach of the sandbox");
    }

    // spec: SEC-060
    #[test]
    #[ignore = "needs the internet: run by hand with --run-ignored only"]
    fn sec_060_a_confined_curl_resolves_a_name_and_fetches_over_https_under_the_download_policy() {
        if !can_run(true) {
            return;
        }
        let dir = TestDir::new("curl-internet");
        // the policy of a download (`download.rs`): follows redirects, writes in the folder of its output file; the proxy and
        // certificate variables of this machine apply as they do in Shale
        let policy = curl(&Fetch { follows: true, ..fetch("https://example.com/", Some(dir.path())) });
        assert_eq!(policy.unix_sockets, resolver_sockets(), "names may be resolved over a unix socket");
        let mut cmd = confined("curl", &policy);
        cmd.args(["-q", "-sS", "-f", "-L", "--proto", "=https", "-o"]).arg(dir.join("got")).arg("https://example.com/");
        let (worked, why) = run(cmd);
        assert!(worked, "https://example.com/ is fetched: {why}");
        assert!(std::fs::read_to_string(dir.join("got")).unwrap().contains("Example Domain"));
        // the same policy without the opt-in may or may not resolve the name, by how the system resolves (informative only)
        let mut blocked = confined("curl", &Policy { unix_sockets: vec![], ..policy.clone() });
        blocked.args(["-q", "-sS", "-f", "-L", "--proto", "=https", "-o"]).arg(dir.join("got2")).arg("https://example.com/");
        eprintln!("without unix_sockets: {:?}", run(blocked));
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_confined_curl_writes_in_its_output_folder_and_nowhere_else() {
        if !can_run(true) {
            return;
        }
        let dir = TestDir::new("curl-write");
        let (out, other) = (dir.join("out"), dir.join("other"));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let port = serve();
        let url = format!("http://127.0.0.1:{port}/a");
        let policy = curl_with(&fetch(&url, Some(&out)), &no_env);
        let mut ok = confined("curl", &policy);
        ok.args(["-q", "-sS", "--proto", "=http", "-o"]).arg(out.join("got")).arg(&url);
        let (worked, why) = run(ok);
        assert!(worked, "the output folder is writable: {why}");
        assert_eq!(std::fs::read_to_string(out.join("got")).unwrap(), "hello");
        let mut outside = confined("curl", &policy);
        outside.args(["-q", "-sS", "--proto", "=http", "-o"]).arg(other.join("escape")).arg(&url);
        let (worked, _) = run(outside);
        assert!(!worked && !other.join("escape").exists(), "a folder that is not its own cannot be written");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_confined_curl_connects_to_the_port_of_its_address_and_to_no_other() {
        if !can_run(true) {
            return;
        }
        let (allowed, refused) = (serve(), serve());
        let url = |p: u16| format!("http://127.0.0.1:{p}/a");
        let policy = curl_with(&fetch(&url(allowed), None), &no_env);
        let mut ok = confined("curl", &policy);
        ok.args(["-q", "-sS", "--proto", "=http", "-o", "/dev/null"]).arg(url(allowed));
        let (worked, why) = run(ok);
        assert!(worked, "the allowed port answers: {why}");
        let mut other = confined("curl", &policy);
        other.args(["-q", "-sS", "--proto", "=http", "-o", "/dev/null", "--connect-timeout", "5"]).arg(url(refused));
        let (worked, _) = run(other);
        assert!(!worked, "a local server on another port is refused although it is there");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_the_default_target_of_a_curl_policy_is_public() {
        assert_eq!(curl_with(&fetch("https://example.org/", None), &no_env).target, Target::Public, "the default target of a curl policy");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_the_address_of_a_server_of_this_computer_gives_the_loopback_target_and_no_other_does() {
        for url in ["http://127.0.0.1:8080/x", "http://localhost:3000/", "http://[::1]:9/", "https://mirror.localhost/"] {
            assert_eq!(curl_with(&fetch(url, None), &no_env).target, Target::Loopback, "{url}");
        }
        for url in ["https://example.org/", "http://93.184.216.34/", "http://192.168.1.20/", "https://localhost.example.org/", "https://example.org/127.0.0.1"] {
            assert_eq!(curl_with(&fetch(url, None), &no_env).target, Target::Public, "{url}");
        }
    }

    // spec: SEC-060
    #[test]
    fn sec_060_the_proxy_curl_connects_to_is_chosen_by_scheme_and_no_proxy() {
        let env = |set: &'static [(&'static str, &'static str)]| move |n: &str| set.iter().find(|(k, _)| *k == n).map(|(_, v)| v.to_string());
        let some = |h: &str, p: u16| Some((h.to_string(), p));
        assert_eq!(proxy_for(&no_env, true, "nas.lan"), None, "no proxy set");
        assert_eq!(proxy_for(&env(&[("https_proxy", "http://proxy.corp:3128")]), true, "nas.lan"), some("proxy.corp", 3128));
        assert_eq!(proxy_for(&env(&[("HTTPS_PROXY", "http://user:pw@10.0.0.2:8080/")]), true, "x.org"), some("10.0.0.2", 8080), "user info and path are not the host");
        assert_eq!(proxy_for(&env(&[("https_proxy", "http://proxy:3128")]), false, "nas.lan"), None, "an https proxy is not used for http");
        assert_eq!(proxy_for(&env(&[("http_proxy", "http://proxy:3128")]), false, "nas.lan"), some("proxy", 3128));
        assert_eq!(proxy_for(&env(&[("HTTP_PROXY", "http://proxy:3128")]), false, "nas.lan"), None, "HTTP_PROXY is not read (CGI)");
        assert_eq!(proxy_for(&env(&[("ALL_PROXY", "socks5h://[fd00::5]")]), true, "x.org"), some("fd00::5", 1080), "all_proxy for both, the default port of curl, a bracketed address");
        assert_eq!(proxy_for(&env(&[("all_proxy", "http://p:1"), ("https_proxy", "http://q:2")]), true, "x.org"), some("q", 2), "the scheme's own variable first");
        assert_eq!(proxy_for(&env(&[("https_proxy", "")]), true, "x.org"), None, "an empty value names no proxy");
        // no_proxy: the host itself, the domain below, a leading dot or star, any case, a port, `*`
        for list in ["nas.lan", "NAS.LAN", ".lan", "*.lan", "other,nas.lan", "other, nas.lan:5232", "*"] {
            let set: &'static [(&str, &str)] = Box::leak(vec![("https_proxy", "http://proxy:3128"), ("NO_PROXY", Box::leak(list.to_string().into_boxed_str()))].into_boxed_slice());
            assert_eq!(proxy_for(&env(set), true, "nas.lan"), None, "{list}");
        }
        for list in ["as.lan", "lan.example", "nas.lan.example.com", ""] {
            let set: &'static [(&str, &str)] = Box::leak(vec![("https_proxy", "http://proxy:3128"), ("no_proxy", Box::leak(list.to_string().into_boxed_str()))].into_boxed_slice());
            assert_eq!(proxy_for(&env(set), true, "nas.lan"), some("proxy", 3128), "{list}");
        }
    }
}
