//! The policies of curl and tar (SEC-060, SEC-B13): what they name, and, against the kernel and the real `curl`, that
//! the sandbox holds where the program's own checks are set aside. The tests with the kernel skip with a printed note
//! where there is no curl or no Landlock.

use super::*;

fn no_env(_: &str) -> Option<String> {
    None
}

fn fetch<'a>(url: &'a str, output_dir: Option<&'a Path>) -> Fetch<'a> {
    Fetch { url, output_dir, timeout: Duration::from_secs(30), max_bytes: None, read_also: &[] }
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
    // the system, and of `/etc` the certificate stores and not the folder (SEC-101)
    let etc = crate::sandbox::policies::etc::root(cfg!(target_os = "macos"));
    assert!(p.read.contains(&etc.join("ssl").join("certs")) && p.read.contains(&PathBuf::from("/usr")), "the system and its certificates: {:?}", p.read);
    assert!(!p.read.contains(&PathBuf::from("/etc")) && !p.read.contains(&PathBuf::from("/private/etc")), "never /etc whole: {:?}", p.read);
    assert!(p.read.iter().all(|r| !r.starts_with("/home") && !r.starts_with("/root") && !r.starts_with("/Users") && r != Path::new("/")), "no home: {:?}", p.read);
    assert_eq!(p.write, [PathBuf::from("/dev/null"), out.to_path_buf()], "its output folder and /dev/null");
    assert!(p.network && p.ports == [443], "https only: {:?}", p.ports);
    // an answer on standard output writes nowhere
    let p = curl_with(&fetch("https://dav.example.org/cal/", None), &no_env);
    assert_eq!(p.write, [PathBuf::from("/dev/null")]);
}

// spec: SEC-060
#[test]
fn sec_060_curl_connects_to_the_port_of_its_address_and_of_a_proxy() {
    assert_eq!(curl_with(&fetch("http://127.0.0.1:3000/a", None), &no_env).ports, [3000]);
    // every hop of a redirect is a run of its own (SEC-066): only the port of its address
    assert_eq!(curl_with(&fetch("https://mirror.example.org:8443/a", None), &no_env).ports, [8443]);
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
        // the policy of a download (`download.rs`): writes in the folder of its output file; the proxy and
        // certificate variables of this machine apply as they do in Shale
        let policy = curl(&Fetch { ..fetch("https://example.com/", Some(dir.path())) });
        assert_eq!(policy.unix_sockets, resolver_sockets(), "names may be resolved over a unix socket");
        let mut cmd = confined("curl", &policy);
        cmd.args(["-q", "-sS", "-f", "--proto", "=https", "-o"]).arg(dir.join("got")).arg("https://example.com/");
        let (worked, why) = run(cmd);
        assert!(worked, "https://example.com/ is fetched: {why}");
        assert!(std::fs::read_to_string(dir.join("got")).unwrap().contains("Example Domain"));
        // the same policy without the opt-in may or may not resolve the name, by how the system resolves (informative only)
        let mut blocked = confined("curl", &Policy { unix_sockets: vec![], ..policy.clone() });
        blocked.args(["-q", "-sS", "-f", "--proto", "=https", "-o"]).arg(dir.join("got2")).arg("https://example.com/");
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

// spec: SEC-071
#[test]
fn sec_071_curl_needs_libcurl_7_84_for_a_socks_proxy_on_a_unix_socket() {
    let line = |v: &str| format!("curl {v} (x86_64-pc-linux-gnu) libcurl/{v} OpenSSL/3.0.2 zlib/1.2.11\nRelease-Date: 2022-06-27\n");
    assert_eq!(version_of(&line("8.5.0")), Some([8, 5, 0]));
    assert_eq!(version_of("curl 7.84.0-DEV (x) libcurl/7.84.0-DEV OpenSSL"), Some([7, 84, 0]));
    assert_eq!(version_of("curl 8.4 (x)"), Some([8, 4, 0]), "no libcurl word: the first line");
    assert_eq!(version_of("not curl"), None);
    assert!(check_version_text(&line("7.84.0")).is_ok() && check_version_text(&line("8.24.0")).is_ok());
    let old = check_version_text(&line("7.83.1")).unwrap_err();
    assert!(old.contains("7.83.1") && old.contains("7.84.0") && old.contains("update curl"), "{old}");
    assert!(check_version_text("garbage").unwrap_err().contains("7.84.0"));
}

// spec: SEC-071
#[test]
fn sec_071_a_curl_version_that_cannot_be_read_is_told_with_the_exit_status_and_the_error_of_curl() {
    let e = check_version_run(&"exit status: 1", b"", b"Auto configuration failed\n  could not open openssl.cnf\n").unwrap_err();
    assert!(e.contains("7.84.0") && e.ends_with("(curl --version ended with exit status: 1 and said: Auto configuration failed could not open openssl.cnf)"), "{e}");
    let e = check_version_run(&"signal: 6", b"", b"").unwrap_err();
    assert!(e.ends_with("(curl --version ended with signal: 6 and wrote no error)"), "{e}");
    let long = check_version_run(&"exit status: 2", b"", "\u{e4}".repeat(5000).as_bytes()).unwrap_err();
    assert_eq!(long.matches('\u{e4}').count(), 1200, "the beginning only");
    let old = check_version_run(&"exit status: 0", b"curl 7.1.0 libcurl/7.1.0", b"noise").unwrap_err();
    assert!(old.contains("too old") && !old.contains("noise"), "{old}");
    assert_eq!(check_version_run(&"exit status: 0", b"curl 8.5.0 libcurl/8.5.0", b""), Ok(()));
}

// spec: SEC-071, SEC-075
#[test]
fn sec_071_curl_gets_the_proxy_of_the_broker_socket_and_never_a_resolved_address() {
    // Windows (#1250): the device path of the socket, with `\?` encoded, since curl decodes its URL
    let (socket, url) = if cfg!(windows) {
        (r"C:\Users\a\AppData\Local\Temp\shale-broker-a\1-0\s.sock", "socks5h://localhost/%5C%3F/C:/Users/a/AppData/Local/Temp/shale-broker-a/1-0/s.sock")
    } else {
        ("/run/shale-broker/1-0/s.sock", "socks5h://localhost/run/shale-broker/1-0/s.sock")
    };
    let args = proxy_args(Path::new(socket));
    assert_eq!(args[..4], ["--proxy", url, "--noproxy", ""], "socks5h: the broker resolves the name; an empty list: no_proxy cannot keep a host from it");
    assert!(!args.iter().any(|a| a.contains("resolve")), "{args:?}");
}

// spec: SEC-107
#[test]
fn sec_107_every_curl_of_the_broker_is_told_about_withdrawn_certificates_on_windows_only() {
    let want: &[&str] = if cfg!(windows) { &["--ssl-revoke-best-effort"] } else { &[] };
    assert_eq!(proxy_args(Path::new("s.sock"))[4..], *want);
    assert_eq!(crate::pdf::tex::tool_policy::download_args(Path::new("s.sock"), "https://example.org/").contains("--ssl-revoke-best-effort"), cfg!(windows));
}

// spec: SEC-071
#[cfg(unix)]
#[test]
fn sec_071_the_link_of_a_run_names_the_hop_and_the_proxy_of_the_system() {
    // a stranger's host is on the list as a stranger (public addresses only), a host on this computer or its network as the own server
    let stranger = link_for("https://mirror.example.org/a", "download", Target::Public);
    assert!(stranger.grant.permits("mirror.example.org", 443) && !stranger.grant.is_own("mirror.example.org", 443));
    assert!(!stranger.grant.permits("other.example.org", 443) && !stranger.grant.permits("mirror.example.org", 80), "that host and that port only");
    let local = link_for("http://127.0.0.1:3000/a", "curl", Target::Loopback);
    assert!(local.grant.is_own("127.0.0.1", 3000) && !local.grant.permits("127.0.0.1", 3001));
    assert_eq!(stranger.who, "download");
    // the proxy comes in the broker's spec, with the login of its address as a header value
    let env = |name: &str| (name == "https_proxy").then(|| "http://ada:p%40ss@proxy.lan:3128".to_string());
    let proxy = proxy_link(&env, true, "mirror.example.org").unwrap();
    assert_eq!((proxy.host.as_str(), proxy.port), ("proxy.lan", 3128));
    assert_eq!(proxy.authorization.as_deref(), Some("Basic YWRhOnBAc3M="), "ada:p@ss");
    assert_eq!(proxy_link(&|n: &str| (n == "https_proxy").then(|| "http://proxy.lan:3128".to_string()), true, "x.org").unwrap().authorization, None);
    assert_eq!(proxy_link(&no_env, true, "x.org"), None);
}

// spec: SEC-067, SEC-071, SEC-075
#[cfg(unix)]
#[test]
fn sec_075_a_curl_that_goes_through_the_broker_has_no_network_no_port_and_no_resolver() {
    let socket = Path::new("/run/shale-broker/1-0/s.sock");
    let direct = curl_with(&fetch("https://dav.example.org/cal/", None), &no_env);
    assert!(direct.network && direct.ports == [443], "the policy before the broker: the port of the address");
    let p = crate::sandbox::policies::broker::through(&direct, socket);
    assert!(!p.network && p.ports.is_empty(), "no network: {p:?}");
    assert_eq!(p.unix_sockets, [socket], "the endpoint is the one socket");
    let resolver = resolver_sockets_where(&|_| true);
    assert!(!p.unix_sockets.iter().any(|s| resolver.contains(s)) && !p.read.iter().any(|r| r == Path::new("/run/systemd/resolve")), "no resolver socket or folder: {p:?}");
}

// spec: SEC-067
#[cfg(unix)]
#[test]
fn sec_067_curl_does_not_run_when_the_broker_cannot_start() {
    let missing = std::env::temp_dir().join("shale-no-such-broker-program");
    let link = link_for("https://example.org/", "curl", Target::Public);
    let policy = curl_with(&fetch("https://example.org/", None), &no_env);
    let e = crate::program::confined_net_with(&missing, "curl", &policy, &link).unwrap_err();
    assert!(e.contains("connection broker"), "the error says what failed: {e}");
}

/// A pretend web server on this computer that answers every request with `hello` and counts the requests it was sent.
#[cfg(any(target_os = "linux", windows))]
fn pretend_server() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            if s.read(&mut buf).is_ok_and(|n| n > 0) {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nhello");
        }
    });
    (port, asked)
}

/// Start `cmd` as Shale starts a program (Windows tells the broker the started process there, #1250) and wait for its output.
#[cfg(any(target_os = "linux", windows))]
fn run_brokered(cmd: &mut std::process::Command) -> std::process::Output {
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    crate::program::spawn(cmd).unwrap().wait_with_output().unwrap()
}

// spec: SEC-071, SEC-072
#[cfg(any(target_os = "linux", windows))]
#[test]
fn sec_071_a_confined_curl_reaches_a_listed_host_through_the_broker_and_nothing_else() {
    if crate::program::unconfined("curl", crate::program::Why::TestOnly).arg("--version").output().is_err() || !crate::sandbox::available() {
        eprintln!("skipping: no curl or no sandbox here");
        return;
    }
    let ((listed, _), (other, other_asked)) = (pretend_server(), pretend_server());
    let ask = |port: u16, granted: u16| -> (bool, String) {
        let url = format!("http://127.0.0.1:{port}/a");
        let fetch = fetch(&url, None);
        let link = link_for(&format!("http://127.0.0.1:{granted}/a"), "test", Target::Loopback);
        let mut policy = curl(&fetch);
        policy.target = Target::Loopback;
        let (mut cmd, endpoint) = crate::program::confined_net("curl", &policy, &link).unwrap();
        cmd.args(["-q", "-sS", "-f"]).args(proxy_args(&endpoint)).arg(&url);
        let out = run_brokered(&mut cmd);
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    };
    assert_eq!(ask(listed, listed), (true, "hello".to_string()), "the listed host is reached through the broker");
    assert!(!ask(other, listed).0, "a host the grant does not list is refused by the broker");
    assert_eq!(other_asked.load(std::sync::atomic::Ordering::SeqCst), 0, "the host that is not listed never saw a request");
    // without the broker's proxy the same confined curl has no network at all
    let url = format!("http://127.0.0.1:{listed}/a");
    let link = link_for(&url, "test", Target::Loopback);
    let mut policy = curl(&fetch(&url, None));
    policy.target = Target::Loopback;
    let (mut cmd, _) = crate::program::confined_net("curl", &policy, &link).unwrap();
    cmd.args(["-q", "-sS", "-f", "--noproxy", "*"]).arg(&url);
    assert!(!run_brokered(&mut cmd).status.success(), "no connection of its own");
}

/// Who may open the null device, as the text of its descriptor (SDDL): git ends when its sandbox may not (`AC` is every AppContainer, #1575).
#[cfg(windows)]
fn null_device_access() -> String {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
    use windows_sys::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
    let what = DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
    let device = std::fs::File::open("NUL").unwrap();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let null = std::ptr::null_mut;
    // SAFETY: `device` is an open handle; the output is a live local, freed below
    let code = unsafe { GetSecurityInfo(device.as_raw_handle().cast(), SE_FILE_OBJECT, what, null(), null(), std::ptr::null_mut(), std::ptr::null_mut(), &mut descriptor) };
    if code != ERROR_SUCCESS {
        return format!("not read: {}", std::io::Error::from_raw_os_error(code as i32));
    }
    let (mut text, mut len) = (std::ptr::null_mut(), 0u32);
    // SAFETY: a valid descriptor from the call above; the text is freed below, after `len` units of it were copied
    unsafe {
        let said = if ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, SDDL_REVISION_1, what, &mut text, &mut len) == 0 {
            format!("not read: {}", std::io::Error::last_os_error())
        } else {
            let said = String::from_utf16_lossy(std::slice::from_raw_parts(text, len as usize)).trim_end_matches('\0').to_string();
            LocalFree(text.cast());
            said
        };
        LocalFree(descriptor.cast());
        said
    }
}

// spec: SEC-071
#[cfg(windows)]
#[test]
fn sec_071_the_access_to_the_null_device_can_be_told() {
    assert!(null_device_access().starts_with("D:"), "{}", null_device_access());
}

// spec: SEC-071, SEC-072
#[cfg(windows)]
#[test]
fn sec_071_a_confined_git_reaches_a_listed_host_through_the_broker_and_nothing_else() {
    if crate::program::unconfined("git", crate::program::Why::TestOnly).arg("--version").output().is_err() || !crate::sandbox::available() {
        eprintln!("skipping: no git or no sandbox here");
        return;
    }
    let ((listed, listed_asked), (other, other_asked)) = (pretend_server(), pretend_server());
    let home = test_dir::TestDir::new("broker-git-home");
    let ask = |port: u16, granted: u16| -> String {
        let url = format!("http://127.0.0.1:{port}/a.git");
        let link = crate::program::Link::new("test", crate::grant::Grant::new().own("127.0.0.1", &[granted]));
        let policy = Policy { write: vec![home.to_path_buf()], network: true, ports: vec![granted], target: Target::Loopback, ..Policy::default() };
        let (mut cmd, endpoint) = crate::program::confined_net("git", &policy, &link).unwrap();
        cmd.env("HOME", home.as_os_str()).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_TERMINAL_PROMPT", "0");
        crate::sandbox::policies::git::through_broker(&mut cmd, &endpoint);
        cmd.args(["ls-remote", &url]);
        let out = run_brokered(&mut cmd);
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    // the pretend server is no git server: the request arriving is what counts
    let said = ask(listed, listed);
    assert!(listed_asked.load(std::sync::atomic::Ordering::SeqCst) >= 1, "the listed host is reached through the broker: {said}\nthe null device: {}", null_device_access());
    let said = ask(other, listed);
    assert_eq!(other_asked.load(std::sync::atomic::Ordering::SeqCst), 0, "a host the grant does not list is refused by the broker: {said}");
}

// spec: SEC-071
#[test]
fn sec_071_a_connection_the_broker_did_not_make_is_read_back_to_the_exit_code_of_a_direct_connection() {
    let said = |reply: u8| format!("curl: (97) cannot complete SOCKS5 connection to 127.0.0.1. ({reply})\n");
    assert_eq!(unbrokered_exit(97, &said(5)), 7, "refused is a failure to connect");
    assert_eq!(unbrokered_exit(97, &said(3)), 7, "a connection that could not be made is a failure to connect");
    assert_eq!(unbrokered_exit(97, &said(4)), 6, "a name that was not found");
    assert_eq!(unbrokered_exit(97, &said(6)), 28, "no answer in time");
    assert_eq!(unbrokered_exit(97, &said(2)), 97, "not allowed by the rules stays what it is");
    assert_eq!(unbrokered_exit(97, "curl: (97) something else"), 97, "no reply code to read");
    assert_eq!(unbrokered_exit(56, &said(5)), 56, "only exit 97 is read");
    assert_eq!(unbrokered_exit(7, ""), 7);
}

// spec: SEC-103
#[test]
fn sec_103_the_socket_path_is_percent_encoded_and_decodes_to_itself() {
    let tail = r"\AppData\Local\Temp\shale-broker-user\12-0\e1\broker.sock";
    let encoded = "AppData/Local/Temp/shale-broker-user/12-0/e1/broker.sock";
    for (name, as_url) in [("RUNNER~1", "RUNNER~1"), ("Jane Doe", "Jane%20Doe"), ("Jürgen", "J%C3%BCrgen"), ("o'Brien \"x\"", "o%27Brien%20%22x%22"), ("100%", "100%25"), ("a&b#c?d", "a%26b%23c%3Fd"), ("x:y", "x%3Ay")] {
        let socket = format!(r"C:\Users\{name}{tail}");
        // curl: `\?` encoded too. git: it and the drive as they are, what follows the drive's `:` encoded
        assert_eq!(url_path_of(&socket, true, true), format!("/%5C%3F/C:/Users/{as_url}/{encoded}"), "{name}");
        assert_eq!(url_path_of(&socket, false, true), format!(r"/\?/C:/Users/{as_url}/{encoded}"), "{name}");
        for url in [true, false] {
            assert_eq!(url_path_of(&format!("/home/{name}/s.sock"), url, false), format!("/home/{as_url}/s.sock"), "{name}");
        }
    }
}

// spec: SYNC-250, SEC-105
#[test]
fn sync_250_the_answer_to_an_upload_is_thrown_away_without_the_null_device_where_curl_can() {
    for windows in [true, false] {
        let new = Discard::for_version(windows, Some([8, 16, 0])).unwrap();
        assert_eq!((new.args(0), new.folder()), (vec!["--out-null".into()], None));
    }
    for version in [Some([8, 15, 9]), None] {
        assert_eq!(Discard::for_version(false, version).unwrap().args(3), ["-o", "/dev/null"]);
        let old = Discard::for_version(true, version).unwrap();
        let folder = old.folder().expect("a folder of the run's own").to_path_buf();
        assert_eq!(old.args(3), [OsString::from("-o"), folder.join("answer-3").into()]);
        assert_ne!(old.args(3), old.args(4), "transfers that run side by side do not share a file");
        std::fs::write(folder.join("answer-3"), "an answer").unwrap();
        drop(old);
        assert!(!folder.exists(), "removed with the run");
    }
}
