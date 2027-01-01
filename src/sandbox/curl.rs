//! The sandbox policies of the programs that fetch from the network and of the programs that unpack or install what
//! was fetched (SEC-060, SEC-B13): `curl` (the update check, the downloads, CalDAV and the link preview, the CTAN
//! and TeX Live mirrors), `tar` and the TeX Live installer. Pure functions: a caller names what its program is
//! asked to do and gets a [`Policy`], which is built and tested on every system and kept only where the system can
//! ([`crate::sandbox`]).
//!
//! A `curl` run reads the system (its libraries, and of `/etc` only the entries it uses, SEC-101: the certificates, not the
//! resolver, which the broker does for it) and **nothing of the person's
//! home**, so a `file://` address, a `--config` or a `.curlrc` cannot reach it; it writes only in the folder of its
//! output file (nowhere when the answer goes to standard output); it connects to the port of its address and to the port of the proxy the environment names; its environment
//! is cleaned of everything but the proxy, the certificate and the system variables.

use super::{Budget, Env, Policy, Target};
use crate::program::ProxyLink;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What the programs that read the system whole get besides what `curl` itself reads (SEC-101): the folders every confined program
/// gets ([`super::policies::system_read`], `/etc` among them) and the folder of the resolver that `/etc/resolv.conf` is a link into on
/// a system with `systemd-resolved`. Used by `tar` and the TeX tools (#1245); a `curl` run reads only the entries of `/etc` it uses
/// ([`curl_with`]).
pub fn system_read() -> Vec<PathBuf> {
    let mut read = super::policies::system_read();
    read.push(PathBuf::from("/run/systemd/resolve"));
    read
}

/// The sockets of the system that a name lookup may use: systemd-resolved's folder (`nss-resolve` talks varlink to it),
/// the socket of `nscd`, and on macOS the one of `mDNSResponder`. Only the ones that are there; the list is what a
/// policy with a network opts in with (SEC-B13 I-14): a unix socket of any other place stays out of reach.
pub fn resolver_sockets() -> Vec<PathBuf> {
    resolver_sockets_where(&|p| p.exists())
}

/// [`resolver_sockets`] with the test for "is there" given.
pub fn resolver_sockets_where(exists: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut all = vec!["/run/systemd/resolve", "/var/run/nscd/socket"];
    if cfg!(target_os = "macos") {
        all.push("/var/run/mDNSResponder");
    }
    all.into_iter().map(PathBuf::from).filter(|p| exists(p)).collect()
}

/// The variables that name a proxy; `curl` asks the environment for them (the lower case ones are the ones `curl`
/// reads for `http`; `HTTP_PROXY` is left out on purpose: a CGI server sets it from a request header).
pub const PROXY_VARS: [&str; 7] = ["https_proxy", "HTTPS_PROXY", "http_proxy", "all_proxy", "ALL_PROXY", "no_proxy", "NO_PROXY"];

/// The variables that name a certificate file or folder of the person's own; the files are read too.
pub const CA_VARS: [&str; 3] = ["SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE"];

/// The variables of Shale's environment that `curl` gets: the proxy, the certificate files and what Windows needs
/// to run a program at all. Nothing else: not `HOME` and not `CURL_HOME` (no `.curlrc`), not `SSLKEYLOGFILE`
/// (no key log), not a token that Shale's environment holds.
pub fn curl_env() -> Env {
    let system = ["SystemRoot", "windir", "SystemDrive", "TEMP", "TMP", "LANG", "LC_ALL"];
    Env::Clean(PROXY_VARS.iter().chain(CA_VARS.iter()).chain(system.iter()).map(OsString::from).collect())
}

/// The TCP port of an `http://` or `https://` address (`443` and `80` when it names none); `None` for another kind
/// of address or a port that is no number.
pub fn port_of(url: &str) -> Option<u16> {
    let (scheme, rest) = url.split_once("://")?;
    let default = match scheme.to_ascii_lowercase().as_str() {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let port = match host_port.strip_prefix('[') {
        Some(v6) => v6.split_once(']')?.1.strip_prefix(':'),
        None => host_port.rsplit_once(':').map(|(_, p)| p),
    };
    match port {
        None | Some("") => Some(default),
        Some(p) => p.parse().ok(),
    }
}

/// The port of one proxy setting (`http://proxy:3128`, `socks5h://proxy:1080`, `proxy:3128`, `proxy`): `curl` takes
/// 1080 when none is named. `None` for an empty value.
fn proxy_port(value: &str) -> Option<u16> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let rest = value.split_once("://").map_or(value, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("");
    let port = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once(']').and_then(|(_, r)| r.strip_prefix(':')),
        None => authority.rsplit_once(':').map(|(_, p)| p),
    };
    Some(port.and_then(|p| p.parse().ok()).unwrap_or(1080))
}

/// The host and port of one proxy setting (see [`proxy_port`]); the host without the brackets of an IPv6 address.
fn proxy_host_port(value: &str) -> Option<(String, u16)> {
    let port = proxy_port(value)?;
    let rest = value.trim().split_once("://").map_or(value.trim(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("");
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once(']').map(|(h, _)| h)?,
        None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
    };
    (!host.is_empty()).then(|| (host.to_string(), port))
}

/// Whether `host` is excluded from the proxy by the list of `no_proxy` (comma-separated names: `*` is every host, a name
/// matches itself and the names below it, with or without a leading dot or `*.`; case does not matter; a port in an
/// entry is ignored).
fn no_proxy_matches(list: &str, host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_lowercase();
    list.split([',', ' ']).map(|e| e.trim().trim_start_matches("*.").trim_start_matches('.').trim_end_matches('.').to_lowercase()).filter(|e| !e.is_empty()).any(|e| {
        let e = match e.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or("").to_string(),
            None if e.matches(':').count() == 1 => e.split(':').next().unwrap_or("").to_string(),
            None => e,
        };
        e == "*" || host == e || host.strip_suffix(e.as_str()).is_some_and(|rest| rest.ends_with('.'))
    })
}

/// The setting of the proxy that `curl` uses for a request to `host` (`https` says which scheme the request has): no proxy
/// variable is set for the scheme (`https_proxy`/`HTTPS_PROXY` for https, `http_proxy` for http, then `all_proxy`/`ALL_PROXY`), or
/// `no_proxy`/`NO_PROXY` names the host: none.
fn proxy_setting_for(env: &dyn Fn(&str) -> Option<String>, https: bool, host: &str) -> Option<String> {
    let names: &[&str] = if https { &["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"] } else { &["http_proxy", "all_proxy", "ALL_PROXY"] };
    let setting = names.iter().find_map(|n| env(n).filter(|v| proxy_port(v).is_some()))?;
    if ["no_proxy", "NO_PROXY"].iter().filter_map(|n| env(n)).any(|list| no_proxy_matches(&list, host)) {
        return None;
    }
    Some(setting)
}

/// The proxy that `curl` connects to for a request to `host` (`https` says which scheme the request has), as its host
/// and port, or `None` when it connects to the server itself (SEC-060, SEC-B14). The address that `curl` really connects to is the
/// proxy's, so that is the one to classify and pin.
pub fn proxy_for(env: &dyn Fn(&str) -> Option<String>, https: bool, host: &str) -> Option<(String, u16)> {
    proxy_host_port(&proxy_setting_for(env, https, host)?)
}

/// The proxy of a run as the broker gets it (ADR-0065 5.9): host, port, and the login of the proxy's address as the value of a
/// `Proxy-Authorization` header. The sandbox itself sees no proxy variable.
pub fn proxy_link(env: &dyn Fn(&str) -> Option<String>, https: bool, host: &str) -> Option<ProxyLink> {
    let setting = proxy_setting_for(env, https, host)?;
    let (host, port) = proxy_host_port(&setting)?;
    Some(ProxyLink { host, port, authorization: authorization_of(&setting) })
}

/// `Basic …` for the user name and password in a proxy address (`http://user:password@proxy:3128`, percent-decoded), if it has them.
fn authorization_of(setting: &str) -> Option<String> {
    let rest = setting.trim().split_once("://").map_or(setting.trim(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next()?;
    let (login, _) = authority.rsplit_once('@')?;
    let bytes = login.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    Some(format!("Basic {}", crate::encoding::base64_encode(&out)))
}

/// What one run of `curl` is asked to do.
#[derive(Clone, Copy, Debug)]
pub struct Fetch<'a> {
    /// the address `curl` is given (the one it connects to first)
    pub url: &'a str,
    /// the folder of the output file (`-o`); `None` when the answer goes to standard output
    pub output_dir: Option<&'a Path>,
    /// the whole run is stopped after this long (`--max-time`, or the timeout of the caller)
    pub timeout: Duration,
    /// the biggest file `curl` may write (`--max-filesize` plus a little), when it writes one
    pub max_bytes: Option<u64>,
    /// files that are read as well (a test's certificate authority)
    pub read_also: &'a [&'a Path],
}

/// The policy of one `curl` run (SEC-060), with the proxy and the certificate files taken from `env`.
pub fn curl_with(f: &Fetch, env: &dyn Fn(&str) -> Option<String>) -> Policy {
    // the system folders and, of `/etc`, the entries of a download only (SEC-101): the loader's and the clock's files and the certificate stores
    let mut read = super::policies::system_read_without_etc();
    super::policies::add_etc(&mut read, super::policies::etc::Need::CURL);
    read.extend(f.read_also.iter().map(|p| p.to_path_buf()));
    // the person's own certificate files are read; they are named by the environment
    for name in CA_VARS {
        if let Some(v) = env(name).filter(|v| !v.is_empty()) {
            read.push(PathBuf::from(v));
        }
    }
    let mut write = vec![PathBuf::from("/dev/null")];
    write.extend(f.output_dir.map(|d| if d.as_os_str().is_empty() { PathBuf::from(".") } else { d.to_path_buf() }));
    let mut ports: Vec<u16> = port_of(f.url).into_iter().collect();
    // a proxy takes the connection in place of the server; `no_proxy` may send it to the server again, so both are open
    for name in ["https_proxy", "HTTPS_PROXY", "http_proxy", "all_proxy", "ALL_PROXY"] {
        ports.extend(env(name).as_deref().and_then(proxy_port));
    }
    ports.sort_unstable();
    ports.dedup();
    let budget = Budget { cpu_secs: Some(f.timeout.as_secs() + 15), file_size: f.max_bytes.filter(|_| f.output_dir.is_some()).map(|b| b + (1 << 20)), address_space: None };
    // names may be resolved over a unix socket (nss-resolve, nscd; SEC-060): curl falls back to UDP only where it can read the resolver's files
    // a server of this computer (a mirror of the person's own, a pretend one in a test): the first address is the loopback, which a Windows
    // container cannot connect to, so the run is at the low integrity level. Only what the address says counts: a redirect of a public
    // address to this computer gains nothing (the container refuses it)
    let target = if crate::http_curl::Origin::parse(f.url).is_ok_and(|o| o.is_local()) { Target::Loopback } else { Target::Public };
    Policy { read, write, network: true, ports, unix_sockets: resolver_sockets(), budget, env: curl_env(), desktop: false, target, ..Policy::default() }
}

/// [`curl_with`] for the environment of this run of Shale.
pub fn curl(f: &Fetch) -> Policy {
    curl_with(f, &|name| std::env::var(name).ok())
}

/// The oldest curl that takes `--proxy socks5h://localhost/<socket path>` (SOCKS over a unix socket, curl 7.84.0, 2022-06): an
/// older one would read the path as part of a host name and the program must not connect then (SEC-071, ADR-0065 section 2).
pub const MIN_VERSION: [u32; 3] = [7, 84, 0];

/// The version in the output of `curl --version`: the `libcurl/X.Y.Z` that it names, else the `curl X.Y.Z` of its first line.
pub fn version_of(text: &str) -> Option<[u32; 3]> {
    let after = |key: &str| text.find(key).map(|at| &text[at + key.len()..]);
    let rest = after("libcurl/").or_else(|| text.starts_with("curl ").then(|| &text[5..]))?;
    let numbers: Vec<u32> = rest.split(|c: char| !(c.is_ascii_digit() || c == '.')).next()?.split('.').map_while(|n| n.parse().ok()).collect();
    Some([*numbers.first()?, numbers.get(1).copied().unwrap_or(0), numbers.get(2).copied().unwrap_or(0)])
}

/// Whether the output of `curl --version` is of a curl that can use the broker, or the words that say what to do.
pub fn check_version_text(text: &str) -> Result<(), String> {
    let [a, b, c] = MIN_VERSION;
    match version_of(text) {
        Some(v) if v >= MIN_VERSION => Ok(()),
        Some([x, y, z]) => Err(format!("curl {x}.{y}.{z} is too old: Shale reaches the network through its connection broker, which needs curl {a}.{b}.{c} or newer; update curl")),
        None => Err("the version of curl could not be read; Shale needs curl 7.84.0 or newer".into()),
    }
}

/// How many characters of curl's error output a message keeps: enough for the whole path of a file the TLS library could not open,
/// which LibreSSL of macOS names after some 250 characters of its own build folder.
const SAID: usize = 1200;

/// [`check_version_text`] of one run of `curl --version` that ended with `status`. A version that cannot be read is told with that
/// status and the beginning of what curl wrote as its error, on one line.
pub fn check_version_run(status: &dyn std::fmt::Display, stdout: &[u8], stderr: &[u8]) -> Result<(), String> {
    let text = String::from_utf8_lossy(stdout);
    check_version_text(&text).map_err(|e| {
        if version_of(&text).is_some() {
            return e;
        }
        let said: String = String::from_utf8_lossy(stderr).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(SAID).collect();
        let said = if said.is_empty() { "wrote no error".to_string() } else { format!("said: {said}") };
        format!("{e} (curl --version ended with {status} and {said})")
    })
}

/// The policy of `curl --version` (SEC-101): [`super::policies::narrow_version_query`], and on macOS the settings file of the system's
/// TLS library. Apple's curl is built with LibreSSL, which reads it before it does anything and ends with "Auto configuration
/// failed" when it may not. That one file, read only; no certificate store and no folder.
pub fn version_policy(macos: bool) -> Policy {
    let mut p = super::policies::narrow_version_query(Path::new("curl"));
    if macos {
        p.read.push(super::policies::etc::root(true).join("ssl/openssl.cnf"));
    }
    p
}

/// [`check_version_run`] for the curl of this computer, asked once per run of Shale (confined, no network).
pub(crate) fn installed_version_ok() -> Result<(), String> {
    installed_version().map(|_| ())
}

/// The version of the curl of this computer when it can use the broker, else why not; asked once per run of Shale.
fn installed_version() -> Result<[u32; 3], String> {
    static ASKED: std::sync::OnceLock<Result<[u32; 3], String>> = std::sync::OnceLock::new();
    ASKED
        .get_or_init(|| {
            let mut cmd = crate::program::confined("curl", &version_policy(cfg!(target_os = "macos")));
            let out = cmd.args(["--max-redirs", "0", "--version"]).output().map_err(|e| format!("could not run curl ({e}) — is curl installed?"))?;
            check_version_run(&out.status, &out.stdout, &out.stderr)?;
            version_of(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| "the version of curl could not be read".to_string())
        })
        .clone()
}

/// The oldest curl with `--out-null` (2025-09).
const OUT_NULL_VERSION: [u32; 3] = [8, 16, 0];

/// Where the answers of a run of curl go that nobody reads (SYNC-250). Keep it until curl ended.
pub enum Discard {
    /// `--out-null`, which opens nothing: on every system whose curl has it
    OutNull,
    /// the null device, which every program of a Unix system may open
    Device,
    /// files in a folder of this run alone, removed with it: an older curl of Windows, where a confined program may not open the null device on
    /// every system (seen on Server 2025, #1575), and curl would end the transfer with an error although the server has done it
    Folder(crate::work_dir::WorkDir),
}

impl Discard {
    /// The way that the curl of this computer can take.
    pub fn new() -> Result<Discard, String> {
        Discard::for_version(cfg!(windows), installed_version().ok())
    }

    /// [`Self::new`] for a curl of `version`.
    pub fn for_version(windows: bool, version: Option<[u32; 3]>) -> Result<Discard, String> {
        match version {
            Some(v) if v >= OUT_NULL_VERSION => Ok(Discard::OutNull),
            _ if windows => crate::work_dir::WorkDir::new().map(Discard::Folder).map_err(|e| format!("no temporary folder could be made ({e})")),
            _ => Ok(Discard::Device),
        }
    }

    /// The arguments of transfer `n` of the run: each has a file of its own, as they run side by side.
    pub fn args(&self, n: usize) -> Vec<OsString> {
        match self {
            Discard::OutNull => vec!["--out-null".into()],
            Discard::Device => vec!["-o".into(), "/dev/null".into()],
            Discard::Folder(dir) => vec!["-o".into(), dir.path().join(format!("answer-{n}")).into()],
        }
    }

    /// The folder that curl must be let write in.
    pub fn folder(&self) -> Option<&Path> {
        match self {
            Discard::Folder(dir) => Some(dir.path()),
            _ => None,
        }
    }
}

/// What curl exit code `code` means when curl went through the broker (SEC-071). A connection the broker did not make is curl's
/// exit 97 with the SOCKS reply code in `stderr` (`cannot complete SOCKS5 connection to … (5)`); it is read back to the exit code
/// curl gave before the broker: refused (5) and not connected (3) are 7, the name not found (4) is 6, no answer in time (6) is
/// 28. Not allowed by the rules (2), any other code and any other exit code stay as they are, so what the person is told
/// ([`crate::http_curl`]) and which mirror is tried next (`pdf::tex`) read the same as without a broker.
pub fn unbrokered_exit(code: i32, stderr: &str) -> i32 {
    if code != 97 {
        return code;
    }
    let reply = stderr.lines().filter(|l| l.contains("SOCKS5")).find_map(|l| {
        let tail = &l[l.rfind('(')? + 1..];
        tail[..tail.find(')')?].parse::<u8>().ok()
    });
    match reply {
        Some(3 | 5) => 7,
        Some(4) => 6,
        Some(6) => 28,
        _ => code,
    }
}

/// A confined `curl` for one request (SEC-067, SEC-071): the program has no network and no resolver and is given the socket of the
/// broker (the caller adds [`proxy_args`]; the broker resolves the name, checks it against the hop's link and connects; on Windows
/// too, #1250). `who` is named in the connection log;
/// `target` is the kind of address the core found for this hop. Keep the command until curl has ended.
pub fn confined_curl(f: &Fetch, target: Target, who: &str, budget: u64) -> Result<(std::process::Command, PathBuf), String> {
    installed_version_ok()?;
    let mut policy = curl(f);
    policy.target = target;
    let mut link = link_for(f.url, who, target);
    link.budget = budget;
    crate::program::confined_net("curl", &policy, &link)
}

/// The arguments that point curl at the broker's socket (SEC-071): `--proxy socks5h://localhost/<socket>` (the broker resolves the
/// name) and an empty `--noproxy`, so no `no_proxy` of an environment keeps a host from it; and [`REVOCATION`]. Added after `-q`, which must be first.
pub fn proxy_args(socket: &Path) -> Vec<String> {
    let proxy = ["--proxy".into(), format!("socks5h://localhost{}", socket_url_path(socket, true)), "--noproxy".into(), String::new()];
    proxy.into_iter().chain(REVOCATION.iter().map(|a| a.to_string())).collect()
}

/// What curl is told about withdrawn certificates (SEC-107). On Windows the system looks the list of withdrawn certificates up over a connection of its
/// own, which a program without a network cannot make, and curl refuses a server when it cannot find out. With this it refuses only a certificate
/// that is known as withdrawn. git of Windows does the same unasked, and elsewhere curl looks up no list at all.
pub const REVOCATION: &[&str] = if cfg!(windows) { &["--ssl-revoke-best-effort"] } else { &[] };

/// The path of the broker's socket in a proxy address `socks5h://localhost<path>` (SEC-103): percent-encoded, so that a folder of
/// any name (a space, `~`, `ü`, `%`, `#`, `?`) arrives as it is; curl and git decode it. On Windows curl and git hand Windows the
/// URL's path with its leading `/`, which a `C:\…` path cannot have and a path without its drive reads against the program's current
/// drive, so the socket is named by its device path `\\?\C:\…` written `/\?/C:/…`, which Windows reads the same from any drive
/// (ADR-0065 amendment "Windows proven"). curl decodes all of its URL, so it gets `\?` as `%5C%3F` (`url`). git decodes what follows
/// the first `:` only, so it gets `\?` and the drive as they are.
pub fn socket_url_path(socket: &Path, url: bool) -> String {
    url_path_of(&socket.display().to_string(), url, cfg!(windows))
}

/// [`socket_url_path`] for the text of a path of Windows or of Unix.
fn url_path_of(socket: &str, url: bool, windows: bool) -> String {
    if !windows {
        return crate::encoding::percent_path(socket);
    }
    let text = socket.replace('\\', "/");
    let (drive, rest) = text.split_at_checked(2).unwrap_or((&text, ""));
    format!("/{}/{drive}{}", if url { "%5C%3F" } else { r"\?" }, crate::encoding::percent_path(rest))
}

/// The link of one curl run to `url` (SEC-071): exactly that host and port, as the account's own server where the address is on this
/// computer or its network (`target`, the class the core found; only an own server may be there, SEC-060) and as a stranger's, the
/// public internet only, otherwise; the system's proxy for it; `who` in the connection log.
pub fn link_for(url: &str, who: &str, target: Target) -> crate::program::Link {
    let Ok(origin) = crate::http_curl::Origin::parse(url) else { return crate::program::Link::new(who, crate::grant::Grant::new()) };
    let grant = if target == Target::Public { crate::grant::Grant::new().extra(&origin.host, &[origin.port]) } else { crate::grant::Grant::new().own(&origin.host, &[origin.port]) };
    let mut link = crate::program::Link::new(who, grant);
    link.proxy = proxy_link(&|n| std::env::var(n).ok(), origin.scheme == "https", &origin.host);
    link
}

/// The variables of Shale's environment that `tar` gets.
pub fn tar_env() -> Env {
    Env::Clean(["PATH", "LANG", "LC_ALL", "SystemRoot", "windir", "TEMP", "TMP"].iter().map(OsString::from).collect())
}

/// The policy of `tar` unpacking `archive` into the folder `into` (SEC-060): it reads the system and the archive,
/// writes only below `into` and has no network, so a member with an absolute name or a `..` in it cannot write
/// anywhere else. The program of the system is the one that is started; where it cannot be confined the archive is
/// still from a mirror and only the member names are checked by `tar` itself.
pub fn tar(archive: &Path, into: &Path, timeout: Duration) -> Policy {
    let mut read = system_read();
    read.push(archive.to_path_buf());
    Policy {
        read,
        write: vec![into.to_path_buf(), PathBuf::from("/dev/null")],
        network: false,
        ports: vec![],
        unix_sockets: vec![],
        budget: Budget { cpu_secs: Some(timeout.as_secs() + 15), file_size: None, address_space: None },
        env: tar_env(),
        desktop: false,
        target: Target::Public,
        ..Policy::default()
    }
}

#[cfg(test)]
#[path = "curl_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[path = "curl_revocation_tests.rs"]
mod revocation_tests;
