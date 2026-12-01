//! The sandbox policies of the programs of TeX that are not a compile (SEC-060, SEC-B13): the probes of a TeX
//! (`lualatex` on a one-line document, `biber --version`, `kpsewhich`), `luaotfload-tool`, docstrip, and the
//! install of the managed TeX Live (`tar`, `install-tl`, `tlmgr`). The compile has its own (`confine.rs`, SEC-037).
//!
//! A probe or a font update reads the system and the TeX trees and writes only the folder it works in (and the
//! trees it keeps its cache in); it has no network. The installer and `tlmgr` read the system, write the tree they
//! install into and a private temporary folder, and connect only to the port of the mirror (and of https); the
//! unpacking of the installer's archive writes only the folder it is unpacked into.

use super::confine::KEEP_ENV;
use super::engine::Engine;
use crate::sandbox::curl;
use crate::sandbox::{Budget, Env, Policy};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What one run of a program of TeX needs besides reading the system and the trees of its TeX.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tool<'a> {
    /// the folders it writes in (the work folder, the cache or the tree it installs into); each is also read
    pub write: &'a [PathBuf],
    /// a private temporary folder (`TMPDIR`, `TEMP` and `TMP` are set to it, and it is written in)
    pub tmp: Option<&'a Path>,
    /// the TCP ports it connects to (the mirror); none means no network at all
    pub ports: &'a [u16],
    /// the run is stopped after this long; the policy's CPU limit is a little more
    pub timeout: Option<Duration>,
}

/// The folders of the person's home that hold a TeX tree: their own `texmf`, the `.texlive<year>` of a TeX Live
/// they installed as themselves, and the fonts (`HOME_READ`). Only the ones that are there.
fn home_trees(home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = super::confine::HOME_READ.iter().map(|d| home.join(d)).collect();
    out.push(home.join("texmf"));
    out.push(home.join(".local").join("share").join("texmf"));
    if let Ok(entries) = std::fs::read_dir(home) {
        out.extend(entries.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".texlive")).map(|e| e.path()));
    }
    out
}

/// The variables a program of TeX gets: those of a compile and, where it has a network, the proxy and the certificates.
fn tool_env(network: bool) -> Env {
    let mut names: Vec<OsString> = KEEP_ENV.iter().map(OsString::from).collect();
    names.push("TMPDIR".into());
    if network {
        for n in ["https_proxy", "HTTPS_PROXY", "http_proxy", "all_proxy", "ALL_PROXY", "no_proxy", "NO_PROXY", "SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE", "windir", "SystemDrive"] {
            names.push(n.into());
        }
    }
    Env::Clean(names)
}

/// The policy of one run of a program of `engine` (SEC-060): the system, the folder of the TeX Live the programs are
/// in (and its `texmf-local` next to it), the TeX trees and fonts of `home`, and what `tool` writes and connects to.
pub fn engine_tool(engine: &Engine, tool: &Tool, home: Option<&Path>) -> Policy {
    let mut read = crate::sandbox::policies::system_read();
    if let Some(root) = engine.root() {
        // `texmf-local` of a TeX Live that the person installed is a folder next to the year's
        read.extend(root.parent().map(|p| p.join("texmf-local")));
        read.push(root);
    }
    if !engine.bin_dir.as_os_str().is_empty() {
        read.push(engine.bin_dir.clone());
    }
    if let Some(home) = home {
        read.extend(home_trees(home));
    }
    let mut write: Vec<PathBuf> = tool.write.iter().cloned().chain(tool.tmp.map(Path::to_path_buf)).collect();
    write.push(PathBuf::from("/dev/null"));
    let network = !tool.ports.is_empty();
    let budget = Budget { cpu_secs: tool.timeout.map(|t| t.as_secs() + 15), ..Budget::default() };
    // a tool with a network may resolve names over a unix socket (SEC-060); one without makes no socket
    Policy { read, write, network, ports: tool.ports.to_vec(), unix_sockets: if network { curl::resolver_sockets() } else { vec![] }, budget, env: tool_env(network), desktop: false, ..Policy::default() }
}

/// The ports a run connects to for the mirror at `url`: its own and the one of https (and of http when the mirror is
/// an http address). Where an address names no port that can be found, https and http only.
pub fn mirror_ports(url: &str) -> Vec<u16> {
    let own = curl::port_of(url);
    let mut ports: Vec<u16> = own.into_iter().collect();
    ports.push(443);
    if url.starts_with("http://") || own.is_none() {
        ports.push(80);
    }
    ports.sort_unstable();
    ports.dedup();
    ports
}

/// The policy of `tar` unpacking the installer's `archive` into `into` (SEC-060): see [`curl::tar`].
pub fn tar(archive: &Path, into: &Path, timeout: Duration) -> Policy {
    curl::tar(archive, into, timeout)
}

/// The policy of the installer (`perl install-tl`): it reads the system and its own folder `installer`, writes the
/// tree `target` it installs into, its own folder (it keeps a log there) and the private folder `tmp`, and connects
/// to the mirror only.
pub fn installer(installer: &Path, profile: &Path, target: &Path, tmp: &Path, mirror: &str, timeout: Duration) -> Policy {
    let mut read = curl::system_read();
    read.push(installer.to_path_buf());
    read.push(profile.to_path_buf());
    let write = vec![target.to_path_buf(), installer.to_path_buf(), tmp.to_path_buf(), PathBuf::from("/dev/null")];
    let mut names = tool_env(true);
    if let Env::Clean(n) = &mut names {
        n.extend(["TERM", "HOME", "USER", "LOGNAME"].iter().map(OsString::from));
    }
    // names may be resolved over a unix socket (nss-resolve, nscd; SEC-060)
    Policy { read, write, network: true, ports: mirror_ports(mirror), unix_sockets: curl::resolver_sockets(), budget: Budget { cpu_secs: Some(timeout.as_secs() + 15), ..Budget::default() }, env: names, desktop: false, ..Policy::default() }
}

/// The policy of a program that is only asked whether it works (`perl -e 1`): the system to read, nothing to write, no network.
pub fn probe(timeout: Duration) -> Policy {
    Policy {
        read: curl::system_read(),
        write: vec![PathBuf::from("/dev/null")],
        network: false,
        ports: vec![],
        unix_sockets: vec![],
        budget: Budget { cpu_secs: Some(timeout.as_secs() + 15), ..Budget::default() },
        env: curl::tar_env(),
        desktop: false,
        ..Policy::default()
    }
}
