//! The sandbox policies of the programs that fetch from the network and of the programs that unpack or install what
//! was fetched (SEC-060, SEC-B13): `curl` (the update check, the downloads, CalDAV and the link preview, the CTAN
//! and TeX Live mirrors), `tar` and the TeX Live installer. Pure functions: a caller names what its program is
//! asked to do and gets a [`Policy`], which is built and tested on every system and kept only where the system can
//! ([`crate::sandbox`]).
//!
//! A `curl` run reads the system (its libraries, the certificates, the resolver) and **nothing of the person's
//! home**, so a `file://` address, a `--config` or a `.curlrc` cannot reach it; it writes only in the folder of its
//! output file (nowhere when the answer goes to standard output); it connects to the port of its address (and, when
//! it follows redirects, to the port of https) and to the port of the proxy the environment names; its environment
//! is cleaned of everything but the proxy, the certificate and the system variables.

use super::{Budget, Env, Policy, Target};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What `curl` reads of the system: the folders every confined program gets ([`super::policies::system_read`]: its
/// libraries and the certificate stores `/etc/ssl`, `/etc/pki`, `/etc/ca-certificates`, the keychains of macOS) and the
/// folder of the resolver that `/etc/resolv.conf` is a link into on a system with `systemd-resolved`.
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
const PROXY_VARS: [&str; 7] = ["https_proxy", "HTTPS_PROXY", "http_proxy", "all_proxy", "ALL_PROXY", "no_proxy", "NO_PROXY"];

/// The variables that name a certificate file or folder of the person's own; the files are read too.
const CA_VARS: [&str; 3] = ["SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE"];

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

/// The proxy that `curl` connects to for a request to `host` (`https` says which scheme the request has), as its host
/// and port, or `None` when it connects to the server itself (SEC-060, SEC-B14): no proxy variable is set for the
/// scheme (`https_proxy`/`HTTPS_PROXY` for https, `http_proxy` for http, then `all_proxy`/`ALL_PROXY`), or `no_proxy`/`NO_PROXY`
/// names the host. The address that `curl` really connects to is the proxy's, so that is the one to classify and pin.
pub fn proxy_for(env: &dyn Fn(&str) -> Option<String>, https: bool, host: &str) -> Option<(String, u16)> {
    let names: &[&str] = if https { &["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"] } else { &["http_proxy", "all_proxy", "ALL_PROXY"] };
    let setting = names.iter().find_map(|n| env(n).filter(|v| proxy_port(v).is_some()))?;
    if ["no_proxy", "NO_PROXY"].iter().filter_map(|n| env(n)).any(|list| no_proxy_matches(&list, host)) {
        return None;
    }
    proxy_host_port(&setting)
}

/// What one run of `curl` is asked to do.
#[derive(Clone, Copy, Debug)]
pub struct Fetch<'a> {
    /// the address `curl` is given (the one it connects to first)
    pub url: &'a str,
    /// `curl` follows redirects itself (`-L`): it may connect to the port of https as well (and of http when `url` is http)
    pub follows: bool,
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
    let mut read = system_read();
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
    // an http address is only accepted for this computer (a server of the person's own, a pretend one in a test): a redirect
    // of such a run may lead to another server of this computer on any port, so no port is named; an https run names its own
    let any_port = f.follows && f.url.starts_with("http://");
    if f.follows {
        ports.push(443);
    }
    // a proxy takes the connection in place of the server; `no_proxy` may send it to the server again, so both are open
    for name in ["https_proxy", "HTTPS_PROXY", "http_proxy", "all_proxy", "ALL_PROXY"] {
        ports.extend(env(name).as_deref().and_then(proxy_port));
    }
    ports.sort_unstable();
    ports.dedup();
    if any_port {
        ports.clear();
    }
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
