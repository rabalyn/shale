//! The sandbox policies of the programs of TeX that are not a compile (SEC-060, SEC-B13): the probes of a TeX
//! (`lualatex` on a one-line document, `biber --version`, `kpsewhich`), `luaotfload-tool`, docstrip, and the
//! install of the managed TeX Live (`tar`, `install-tl`, `tlmgr`). The compile has its own (`confine.rs`, SEC-037).
//!
//! A probe or a font update reads the system and the TeX trees and writes only the folder it works in (and the
//! trees it keeps its cache in); it has no network. The installer and `tlmgr` read the system, write the tree they
//! install into and a private temporary folder, and have no network either (SEC-106): their downloads are a `curl`
//! that goes through the connection broker of the run ([`download_env`]). On Windows they keep a network of their
//! own ([`BROKERED`]). The unpacking of the installer's archive writes only the folder it is unpacked into.

use super::confine::KEEP_ENV;
use super::engine::Engine;
use crate::sandbox::curl;
use crate::sandbox::{Budget, Env, Policy};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Whether the TeX tools reach their mirror through the connection broker (SEC-106): everywhere but Windows. There they
/// are scripts that run at the low integrity level, which does not close the network, so they connect themselves.
pub const BROKERED: bool = cfg!(not(windows));

/// The variables of TeX Live that would take the download from `curl` of the two that [`download_env`] sets: the
/// first wins over them, and `TL_*` is the old name of each, which `tlmgr` renames.
const OTHER_DOWNLOADERS: [&str; 4] = ["TEXLIVE_DOWNLOADER", "TL_DOWNLOADER", "TL_DOWNLOAD_PROGRAM", "TL_DOWNLOAD_ARGS"];

/// What one run of a program of TeX needs besides reading the system and the trees of its TeX.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tool<'a> {
    /// the folders it writes in (the work folder, the cache or the tree it installs into); each is also read
    pub write: &'a [PathBuf],
    /// a private temporary folder (`TMPDIR`, `TEMP` and `TMP` are set to it, and it is written in)
    pub tmp: Option<&'a Path>,
    /// the address of the mirror it downloads from; none means no download and no network at all
    pub mirror: Option<&'a str>,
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

/// The variables a program of TeX gets: those of a compile and, where it downloads, the certificates of the person's
/// own (and, where it connects itself, the proxy).
fn tool_env(downloads: bool) -> Env {
    let mut names: Vec<OsString> = KEEP_ENV.iter().map(OsString::from).collect();
    names.push("TMPDIR".into());
    if downloads {
        names.extend(curl::CA_VARS.iter().chain(["windir", "SystemDrive"].iter()).map(OsString::from));
        if !BROKERED {
            names.extend(curl::PROXY_VARS.iter().map(OsString::from));
        }
    }
    Env::Clean(names)
}

/// The certificate files and folders that the environment names, which a `curl` that downloads for a tool reads.
fn own_certificates() -> impl Iterator<Item = PathBuf> {
    curl::CA_VARS.iter().filter_map(std::env::var_os).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// What a tool that downloads from `mirror` has of the network (SEC-106): nothing where the broker connects for it
/// (no port, no resolver; the broker's socket is added when the run starts), else the mirror's ports and the resolver.
fn own_network(mirror: Option<&str>) -> (bool, Vec<u16>, Vec<PathBuf>) {
    match mirror.filter(|_| !BROKERED) {
        Some(m) => (true, mirror_ports(m), curl::resolver_sockets()),
        None => (false, vec![], vec![]),
    }
}

/// The value of `TEXLIVE_DOWNLOAD_ARGS` for the broker's socket `endpoint` and the mirror `mirror` (SEC-106). TeX Live
/// splits it at spaces and runs a download into a pipe through a shell, so no word of it holds a space or a sign a
/// shell reads (the path of the socket is percent-encoded). `--disable` must be first: `curl` reads no `.curlrc`. A
/// redirect is followed (five at most): the grant of the broker is the boundary, so one that stays on the mirror's host
/// and port works and one to another server fails (exit 97); `--proto` limits redirects too. The output file or `-`
/// and the address follow.
pub fn download_args(endpoint: &Path, mirror: &str) -> String {
    // (without the empty word of `--noproxy`)
    let proxy = curl::proxy_args(endpoint).into_iter().take(2);
    let proto = if mirror.starts_with("http://") { "=http" } else { "=https" };
    let words = ["--proto", proto, "--location", "--max-redirs", "5", "--fail", "--silent", "--show-error", "--retry", "4", "--retry-delay", "4", "--connect-timeout", "30", "--user-agent", "texlive/curl", "--output"];
    let words = curl::REVOCATION.iter().chain(&words).map(|w| w.to_string());
    std::iter::once("--disable".to_string()).chain(proxy).chain(words).collect::<Vec<_>>().join(" ")
}

/// Tell the TeX Live tool `cmd` to download with `curl` through the broker's socket `endpoint` (SEC-106).
pub fn download_env(cmd: &mut Command, endpoint: &Path, mirror: &str) {
    for name in OTHER_DOWNLOADERS {
        cmd.env_remove(name);
    }
    cmd.env("TEXLIVE_DOWNLOAD_PROGRAM", "curl").env("TEXLIVE_DOWNLOAD_ARGS", download_args(endpoint, mirror));
}

/// The policy of one run of a program of `engine` (SEC-060): the system, the folder of the TeX Live the programs are
/// in (and its `texmf-local` next to it), the TeX trees and fonts of `home`, what `tool` writes, and what it needs to
/// download from its mirror.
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
    let downloads = tool.mirror.is_some();
    if downloads {
        read.extend(own_certificates());
    }
    let (network, ports, unix_sockets) = own_network(tool.mirror);
    let budget = Budget { cpu_secs: tool.timeout.map(|t| t.as_secs() + 15), ..Budget::default() };
    // a tool with a network of its own may resolve names over a unix socket (SEC-060); one without makes no socket
    Policy { read, write, network, ports, unix_sockets, budget, env: tool_env(downloads), desktop: false, ..Policy::default() }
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
/// tree `target` it installs into, its own folder (it keeps a log there) and the private folder `tmp`, and downloads
/// from the mirror only (SEC-106).
pub fn installer(installer: &Path, profile: &Path, target: &Path, tmp: &Path, mirror: &str, timeout: Duration) -> Policy {
    let mut read = if BROKERED { crate::sandbox::policies::system_read() } else { curl::system_read() };
    read.extend(own_certificates());
    read.push(installer.to_path_buf());
    read.push(profile.to_path_buf());
    let write = vec![target.to_path_buf(), installer.to_path_buf(), tmp.to_path_buf(), PathBuf::from("/dev/null")];
    let mut names = tool_env(true);
    if let Env::Clean(n) = &mut names {
        n.extend(["TERM", "HOME", "USER", "LOGNAME"].iter().map(OsString::from));
    }
    let (network, ports, unix_sockets) = own_network(Some(mirror));
    Policy { read, write, network, ports, unix_sockets, budget: Budget { cpu_secs: Some(timeout.as_secs() + 15), ..Budget::default() }, env: names, desktop: false, ..Policy::default() }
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
