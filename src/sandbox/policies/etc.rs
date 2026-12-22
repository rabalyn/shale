//! What a confined `curl` or `git` reads of `/etc` (SEC-101, #1246). `/etc` holds the machine's secrets (`shadow`,
//! `ssl/private`, the host keys of `ssh`), so these programs get the entries they use and never the folder: the files
//! of the loader and the clock for every run, the certificate stores for TLS, `gitconfig` and `gitattributes` for git,
//! the system `ssh_config` and the account files for ssh, and for the one named exception, a git LFS transfer, the files of
//! the name lookup. The lists are plain data below one root (`/etc`, on macOS `/private/etc`), so the tests build the
//! layouts of Fedora, Debian, Arch, NixOS and macOS in a folder of their own.
//!
//! The lists are the same whether a file is there or not (a `read` entry that is not there is left out when the program
//! starts). What is looked for on the system is only where a link leads out of the listed places: a link inside a
//! certificate folder or `ssh_config.d` to a file that nothing of the policy covers adds that file (never its folder),
//! and so do the files that the `Include` chain of the system `ssh_config` names.

use std::path::{Path, PathBuf};

/// What a run needs of `/etc`, as the kinds of entries it gets besides the ones every run gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Need {
    /// the certificate stores and the settings of the TLS library
    pub tls: bool,
    /// `gitconfig` and `gitattributes`
    pub git: bool,
    /// the system `ssh_config`, the known hosts and the account files that ssh asks for
    pub ssh: bool,
    /// the files of the name lookup: only the LFS transfer of git, which looks up names itself (SEC-071)
    pub names: bool,
}

impl Need {
    /// Every run: a version query, a probe.
    pub const BASE: Need = Need { tls: false, git: false, ssh: false, names: false };
    /// A curl download.
    pub const CURL: Need = Need { tls: true, git: false, ssh: false, names: false };
    /// A git run on this computer (no network).
    pub const GIT: Need = Need { tls: false, git: true, ssh: false, names: false };
    /// git over http or https.
    pub const GIT_WEB: Need = Need { tls: true, git: true, ssh: false, names: false };
    /// git over ssh.
    pub const GIT_SSH: Need = Need { tls: false, git: true, ssh: true, names: false };
    /// git to an address that is not understood: either of the two.
    pub const GIT_ANY: Need = Need { tls: true, git: true, ssh: true, names: false };
    /// What a git LFS transfer gets besides what its remote gave it: the name lookup, and TLS also when the remote is ssh.
    pub const LFS: Need = Need { tls: true, git: false, ssh: false, names: true };
}

/// The entries of every run: the loader (`ld.so.cache`, and `ld.so.preload`, which a hardening preload is in and which would
/// be dropped silently when it is left out; musl's search path), the locale's alias file and the time zone (without it git
/// would write commits in UTC).
const LOADER: [&str; 6] = ["ld.so.cache", "ld.so.preload", "ld-musl-x86_64.path", "ld-musl-aarch64.path", "locale.alias", "localtime"];

/// TLS: the certificate stores of the distributions (Debian, Fedora, Arch, openSUSE, NixOS, macOS's `ssl/cert.pem`) and the
/// settings of OpenSSL, GnuTLS and the crypto policy. Never `ssl`, `pki` or `pki/tls` whole: `ssl/private` and
/// `pki/tls/private` hold keys.
const TLS: [&str; 13] =
    ["ssl/certs", "ssl/cert.pem", "ssl/ca-bundle.pem", "ssl/openssl.cnf", "pki/tls/certs", "pki/tls/cert.pem", "pki/tls/openssl.cnf", "pki/tls/openssl.d", "pki/ca-trust", "ca-certificates", "crypto-policies", "gnutls", "pkcs11"];

/// git: the system configuration and attributes.
const GIT: [&str; 2] = ["gitconfig", "gitattributes"];

/// ssh: the system client configuration (never `ssh` whole: it holds the host keys and `sshd_config`), the known hosts, the
/// crypto settings of macOS, the crypto policy and OpenSSL's settings, and the account files (so that an account that is
/// not in `passwd`, one of sssd for example, is still found: ssh ends with "No user exists for uid" otherwise).
const SSH: [&str; 13] = [
    "ssh/ssh_config",
    "ssh/ssh_config.d",
    "ssh/ssh_known_hosts",
    "ssh/ssh_known_hosts2",
    "ssh/crypto.conf",
    "ssh/crypto",
    "crypto-policies",
    "ssl/openssl.cnf",
    "pki/tls/openssl.cnf",
    "pki/tls/openssl.d",
    "passwd",
    "group",
    "nsswitch.conf",
];

/// The name lookup of a program that does it itself (the LFS transfer of git, SEC-071).
const NAMES: [&str; 6] = ["resolv.conf", "hosts", "nsswitch.conf", "host.conf", "gai.conf", "services"];

/// The certificate folders of [`TLS`]: a link inside one leads to a file that may lie outside the listed places.
const CERT_FOLDERS: [&str; 4] = ["ssl/certs", "pki/tls/certs", "pki/ca-trust", "ca-certificates"];

/// The folder of ssh's included files, looked at for links like the certificate folders.
const SSH_INCLUDE_FOLDER: &str = "ssh/ssh_config.d";

/// The places that hold the certificates of the system, below the root, looked at for the message of a missing store.
const STORES: [&str; 7] = ["ssl/certs", "ssl/cert.pem", "ssl/ca-bundle.pem", "pki/tls/certs", "pki/tls/cert.pem", "pki/ca-trust", "ca-certificates"];

/// The places outside `/etc` where a distribution keeps them (they are below the system folders every run reads), also looked at.
const STORES_OUTSIDE: [&str; 3] = ["/usr/share/ca-certificates", "/usr/share/ssl/certs", "/var/lib/ca-certificates"];

/// The variables that name a certificate file or folder: with one set, a store that is not found is the person's choice.
const STORE_VARS: [&str; 6] = ["SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE", "NIX_SSL_CERT_FILE", "GIT_SSL_CAINFO", "GIT_SSL_CAPATH"];

/// The most entries of the certificate folders and of `ssh_config.d` that are looked at for links (a bound: the folders of a
/// distribution hold a few hundred, in Debian one link for each certificate and its hash).
pub const MAX_SCANNED: usize = 4096;

/// How deep below a certificate folder the links are looked for (`pki/ca-trust/extracted/pem/directory-hash` is four).
const MAX_DEPTH: usize = 5;

/// The most files that a run gets added for links and includes.
const MAX_ADDED: usize = 256;

/// The biggest file that is added for a link: a bundle of certificates is a few hundred kilobytes.
const MAX_TARGET_SIZE: u64 = 4 << 20;

/// The folder of `/etc` of the system: `/private/etc` on macOS, where `/etc` is a link to it.
pub fn root(macos: bool) -> &'static Path {
    Path::new(if macos { "/private/etc" } else { "/etc" })
}

/// Whether `path` is `/etc` itself (or `/private/etc`): the one place that no policy of curl or git may read.
pub fn is_etc(path: &Path) -> bool {
    path == Path::new("/etc") || path == Path::new("/private/etc")
}

/// The entries below `root` that a run with `need` reads, without duplicates, in the order of their kind: the same
/// whether the files are there or not.
pub fn entries_in(root: &Path, need: Need) -> Vec<PathBuf> {
    let mut names: Vec<&str> = LOADER.to_vec();
    for (wanted, list) in [(need.git, &GIT[..]), (need.tls, &TLS[..]), (need.ssh, &SSH[..]), (need.names, &NAMES[..])] {
        if wanted {
            names.extend(list);
        }
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for name in names {
        let path = root.join(name);
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// [`entries_in`] for the `/etc` of Linux (`macos` false) or the `/private/etc` of macOS.
#[cfg(test)]
pub fn entries(need: Need, macos: bool) -> Vec<PathBuf> {
    entries_in(root(macos), need)
}

/// Whether `path` is `guard` or below one of the `guards`.
fn covered_by(guards: &[PathBuf], path: &Path) -> bool {
    guards.iter().any(|g| path.starts_with(g))
}

/// The `/etc` of one system, where the links of a policy are looked at and the message of a missing store is made.
pub struct Etc {
    root: PathBuf,
    /// the places outside the root that hold certificates (for the message)
    outside: Vec<PathBuf>,
    /// whether to look for links and includes (a test of the plain lists says no)
    scan: bool,
    /// who must own the files of the `Include` chain of the system `ssh_config`
    #[cfg(unix)]
    trust: super::super::overlay::Trust,
}

impl Etc {
    /// The `/etc` of this computer.
    pub fn system() -> Etc {
        Etc {
            root: root(cfg!(target_os = "macos")).to_path_buf(),
            outside: STORES_OUTSIDE.iter().map(PathBuf::from).collect(),
            scan: scanning(),
            #[cfg(unix)]
            trust: super::super::overlay::Trust::new(0),
        }
    }

    /// An `/etc` at `root` in a test's folder `base`, whose files `owner` owns.
    #[cfg(all(test, unix))]
    pub fn at(root: &Path, base: &Path, owner: u32) -> Etc {
        Etc { root: root.to_path_buf(), outside: Vec::new(), scan: true, trust: super::super::overlay::Trust::below(owner, base) }
    }

    /// Whether `path` is a secret that no link or include may lead to: below a folder called `private` of the root (`ssl/private`,
    /// `pki/tls/private`; the root as written and as the system resolves it, so `/private` of a macOS path is not one), a host key,
    /// `sshd_config`, `shadow` and the like.
    fn secret(&self, path: &Path) -> bool {
        let canonical = std::fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
        let below_private = |root: &Path| path.strip_prefix(root).is_ok_and(|rel| rel.components().any(|c| c.as_os_str() == "private"));
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        below_private(&self.root) || below_private(&canonical) || name.starts_with("ssh_host_") || name.starts_with("sshd_config") || matches!(name.as_str(), "shadow" | "gshadow" | "sudoers" | "master.passwd")
    }

    /// What a run with `need` reads of this `/etc`: the entries of [`entries_in`], then the files that links of the
    /// certificate folders and of `ssh_config.d` lead to, and the files of the system `ssh_config`'s `Include` chain, where
    /// none of `covered` (what the policy reads already) nor of the listed entries holds them.
    pub fn read(&self, need: Need, covered: &[PathBuf]) -> Vec<PathBuf> {
        let mut out = entries_in(&self.root, need);
        if self.scan && (need.tls || need.ssh) {
            let guards = guards_of(covered.iter().chain(&out));
            let more = self.leading_out(need, &guards);
            out.extend(more);
        }
        out
    }

    /// The files that a run with `need` opens through a link or an include and that the guards do not cover.
    fn leading_out(&self, need: Need, guards: &[PathBuf]) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = Vec::new();
        let mut budget = MAX_SCANNED;
        let mut folders: Vec<PathBuf> = Vec::new();
        if need.tls {
            folders.extend(CERT_FOLDERS.iter().map(|f| self.root.join(f)));
        }
        if need.ssh {
            folders.push(self.root.join(SSH_INCLUDE_FOLDER));
        }
        for folder in &folders {
            self.scan_folder(folder, 0, &mut budget, guards, &mut found);
        }
        if need.ssh {
            self.add_includes(guards, &mut found);
        }
        found
    }

    /// The links of `folder` (and of the folders below it) whose target file nothing covers, added to `found`.
    fn scan_folder(&self, folder: &Path, depth: usize, budget: &mut usize, guards: &[PathBuf], found: &mut Vec<PathBuf>) {
        let Ok(read) = std::fs::read_dir(folder) else { return };
        let mut paths: Vec<PathBuf> = read.filter_map(Result::ok).take(MAX_SCANNED).map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if *budget == 0 || found.len() >= MAX_ADDED {
                return;
            }
            *budget -= 1;
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
            if meta.is_dir() && depth < MAX_DEPTH {
                self.scan_folder(&path, depth + 1, budget, guards, found);
            } else if meta.file_type().is_symlink() {
                if let Some(real) = self.outside_target(&path, guards).filter(|r| !found.contains(r)) {
                    found.push(real);
                }
            }
        }
    }

    /// The real file that the link `path` leads to, when it is a file of a size a certificate or a setting has, nothing
    /// covers it, it is no secret (below a folder `private`, below `ssh`, a host key) and no folder.
    fn outside_target(&self, path: &Path, guards: &[PathBuf]) -> Option<PathBuf> {
        let real = std::fs::canonicalize(path).map(crate::fsutil::plain_path).ok()?;
        let meta = std::fs::metadata(&real).ok()?;
        let ssh = self.root.join("ssh");
        let real_ssh = std::fs::canonicalize(&ssh).unwrap_or_else(|_| ssh.clone());
        let refused = self.secret(path) || self.secret(&real) || real.starts_with(&ssh) || real.starts_with(&real_ssh);
        (meta.is_file() && meta.len() <= MAX_TARGET_SIZE && !covered_by(guards, &real) && !refused).then_some(real)
    }

    /// The files of the `Include` chain of the system `ssh_config` (only ones that root owns and nobody else may write,
    /// `overlay::ssh_includes`) that the guards do not cover: the path as `ssh` opens it (the overlay of the user namespace asks
    /// whether that path is readable, `hide.rs::config_overlays`) and, when it is a link, the real file it leads to (Landlock follows
    /// the link, so the rule is on the real file). Neither is added when it is a secret.
    fn add_includes(&self, guards: &[PathBuf], found: &mut Vec<PathBuf>) {
        for file in self.include_files() {
            let real = std::fs::canonicalize(&file).map(crate::fsutil::plain_path).unwrap_or_else(|_| file.clone());
            if self.secret(&file) || self.secret(&real) {
                continue;
            }
            for path in [file, real] {
                if !covered_by(guards, &path) && !found.contains(&path) && found.len() < MAX_ADDED {
                    found.push(path);
                }
            }
        }
    }

    #[cfg(unix)]
    fn include_files(&self) -> Vec<PathBuf> {
        super::super::overlay::ssh_includes(&self.root.join("ssh"), &self.trust)
    }

    #[cfg(not(unix))]
    fn include_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// The words for a failed certificate check when this system has none of the known certificate stores and nothing names
    /// one (`named`: a variable or a setting of git does): which places were looked at, and that `SSL_CERT_FILE` names another.
    /// `None` when a store is there or one is named: the failure is then the server's.
    pub fn certificate_hint(&self, named: bool) -> Option<String> {
        let places: Vec<PathBuf> = STORES.iter().map(|s| self.root.join(s)).chain(self.outside.iter().cloned()).collect();
        if named || places.iter().any(|p| p.exists()) {
            return None;
        }
        let list = places.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
        Some(format!(
            "Shale looked for the certificates of the system in {list} and found none. If your system keeps them somewhere else, name the file in the SSL_CERT_FILE variable (git also reads the setting http.sslCAInfo of your own git configuration)."
        ))
    }
}

/// The places as written and as the system resolves them: a target is covered when it lies below either.
fn guards_of<'a>(paths: impl Iterator<Item = &'a PathBuf>) -> Vec<PathBuf> {
    let mut guards: Vec<PathBuf> = Vec::new();
    for path in paths {
        guards.push(path.clone());
        if let Ok(real) = std::fs::canonicalize(path).map(crate::fsutil::plain_path) {
            if real != *path {
                guards.push(real);
            }
        }
    }
    guards
}

#[cfg(not(test))]
fn scanning() -> bool {
    true
}

#[cfg(test)]
std::thread_local! {
    static NO_SCAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn scanning() -> bool {
    !NO_SCAN.with(std::cell::Cell::get)
}

/// While the guard lives, the `/etc` of this system is not looked at for links (a test of the plain lists, which must not
/// depend on the machine it runs on).
#[cfg(test)]
#[must_use = "the links are not looked at only while the guard lives"]
pub struct WithoutScan;

#[cfg(test)]
impl Drop for WithoutScan {
    fn drop(&mut self) {
        NO_SCAN.with(|c| c.set(false));
    }
}

/// See [`WithoutScan`].
#[cfg(test)]
pub fn without_scan() -> WithoutScan {
    NO_SCAN.with(|c| c.set(true));
    WithoutScan
}

/// Whether the text of a git configuration file names a certificate file or folder (`http.sslCAInfo`, `http.sslCAPath`, also
/// `http.<url>.…`).
pub fn config_names_store(text: &str) -> bool {
    let mut http = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            http = line.to_ascii_lowercase().starts_with("[http");
        } else if let Some((key, value)) = line.split_once('=') {
            if http && matches!(key.trim().to_ascii_lowercase().as_str(), "sslcainfo" | "sslcapath") && !value.trim().trim_matches('"').is_empty() {
                return true;
            }
        }
    }
    false
}

/// Whether a certificate store is named by a variable (`env`) or by one of the `configs`, the texts of git's configuration files
/// of the person and the system (never the repository's).
pub fn store_named(env: &dyn Fn(&str) -> Option<String>, configs: &[String]) -> bool {
    STORE_VARS.iter().any(|v| env(v).is_some_and(|value| !value.is_empty())) || configs.iter().any(|c| config_names_store(c))
}

/// The hint for a failed certificate check of curl (exit 60 or 77) or git on this computer: see [`Etc::certificate_hint`].
/// One function for the messages of both. `None` on Windows, whose programs use the system's own verifier.
pub fn certificate_hint() -> Option<String> {
    if cfg!(windows) {
        return None;
    }
    let env = |name: &str| std::env::var(name).ok();
    let configs: Vec<String> = super::git::person_config_files(&|name| std::env::var_os(name)).iter().filter_map(|f| crate::fsutil::read_to_string(f).ok()).collect();
    Etc::system().certificate_hint(store_named(&env, &configs))
}

/// `text`, the words of a failed curl run, with the hint of SEC-101 after them when the run ended with the exit code 60 (the certificate
/// check failed) or 77 (the file with the certificates could not be read) and [`certificate_hint`] has one: the one function the messages of
/// `http_curl`, `download` and the CTAN mirrors use. The code stays where `curl: (60)` of the text says it is.
pub fn with_store_hint(code: i32, text: String) -> String {
    match matches!(code, 60 | 77).then(certificate_hint).flatten() {
        Some(hint) => format!("{}. {hint}", text.trim_end().trim_end_matches('.')),
        None => text,
    }
}

#[cfg(test)]
#[path = "etc_tests.rs"]
mod tests;
