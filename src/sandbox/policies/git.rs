//! The policies of git on the vault's repositories (SEC-060, SEC-B13): the local operations (status, add, commit,
//! merge, log, gc, history restore, purge, the LFS filters), and the ones that talk to a remote (fetch, push,
//! ls-remote, clone, LFS download and upload, the push of a published site).
//!
//! A repository is data from outside (it arrives through a sync, a clone, a move-in): its `config` can name a filter, a
//! pager, a diff program or a `!` alias, and git runs them. Under these policies whatever git starts, starts inside
//! the same sandbox: it reads the system, git's own folders, the person's git configuration, and the repository, and
//! writes only in the repository, its private temporary folder and `/dev/null`. A local operation has no network. A
//! remote operation has the network, to the ports of the remote only where Shale can tell which they are.
//!
//! The environment is `Inherit` (the person's `GIT_SSH_COMMAND`, `SSH_AUTH_SOCK`, proxies and credential helpers work
//! through it; a clean list could not provably cover them). What the files and the network keep out is the point here,
//! not the variables.

use super::etc::Need;
use super::{add_etc, narrow_base, Env, Policy};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// What one run of git is: the program, the folder it works in and the environment it gets.
pub struct GitRun<'a> {
    pub program: &'a Path,
    /// the folder of `git -C`: the vault (or the folder of a publish); written
    pub dir: &'a Path,
    /// the folders of `--git-dir=` and `--work-tree=` (the separate history store); written
    pub git_dirs: &'a [PathBuf],
    /// the private temporary folder of the run (`TMPDIR`); written
    pub temp: &'a Path,
    /// the variable `name` of the environment the run gets
    pub env: &'a dyn Fn(&str) -> Option<OsString>,
}

/// Where a remote operation goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remote {
    /// a repository in a folder of this computer (a path or a `file://` address): its folder is read and written, no network
    Local(PathBuf),
    /// ssh, to this port (None: the default, 22, or what the person's `~/.ssh/config` says)
    Ssh(Option<u16>),
    /// http, https or git, to this port
    Web(u16),
    /// not known: the network is allowed, to any port
    Unknown,
}

impl Remote {
    /// What the address `url` is. A relative folder is taken from `dir`.
    pub fn of_url(url: &str, dir: &Path) -> Remote {
        let url = url.trim();
        let lower = url.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("file://").map(|_| &url["file://".len()..]) {
            let path = rest.strip_prefix('/').filter(|p| p.as_bytes().get(1) == Some(&b':')).unwrap_or(rest);
            return if rest.is_empty() || path.contains('%') { Remote::Unknown } else { Remote::Local(PathBuf::from(path)) };
        }
        if crate::git::is_folder_path(url) {
            return Remote::Local(PathBuf::from(url));
        }
        if let Some((scheme, rest)) = url.split_once("://") {
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
            let port = match host_port.rsplit_once(':') {
                Some((_, p)) if !p.ends_with(']') => p.parse::<u16>().ok(),
                _ => None,
            };
            return match scheme.to_ascii_lowercase().as_str() {
                "ssh" | "git+ssh" | "ssh+git" => Remote::Ssh(port),
                "https" => Remote::Web(port.unwrap_or(443)),
                "http" => Remote::Web(port.unwrap_or(80)),
                "git" => Remote::Web(port.unwrap_or(9418)),
                _ => Remote::Unknown,
            };
        }
        // `user@host:path`: a colon before any slash is the scp form of ssh
        match (url.find(':'), url.find('/')) {
            (Some(colon), slash) if colon > 0 && slash.is_none_or(|s| s > colon) => Remote::Ssh(None),
            _ if !url.is_empty() => Remote::Local(dir.join(url)),
            _ => Remote::Unknown,
        }
    }
}

/// The server a remote operation connects to (the grant of its connection broker, SEC-071): host, port, and whether it is ssh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub ssh: bool,
}

impl Server {
    /// The server of the address `url` of a remote: `https://`, `http://` (git over http), `ssh://` and the scp form `user@host:path`. `None` for
    /// a folder, for `git://` (a proxy setting does not reach it) and for what is not understood.
    pub fn of_url(url: &str, dir: &Path) -> Option<Server> {
        let url = url.trim();
        if matches!(Remote::of_url(url, dir), Remote::Local(_) | Remote::Unknown) {
            return None;
        }
        let (ssh, default, authority) = match url.split_once("://") {
            Some((scheme, rest)) => {
                let (ssh, default) = match scheme.to_ascii_lowercase().as_str() {
                    "ssh" | "git+ssh" | "ssh+git" => (true, 22),
                    "https" => (false, 443),
                    "http" => (false, 80),
                    _ => return None,
                };
                (ssh, default, rest.split(['/', '?', '#']).next()?.to_string())
            }
            // `user@host:path`
            None => (true, 22, url.split(':').next()?.to_string()),
        };
        let host_port = authority.rsplit_once('@').map_or(authority.as_str(), |(_, h)| h);
        let (host, port) = match host_port.strip_prefix('[') {
            Some(v6) => {
                let (h, rest) = v6.split_once(']')?;
                (h.to_string(), rest.strip_prefix(':').map(str::parse).transpose().ok()?)
            }
            None if ssh && !url.contains("://") => (host_port.to_string(), None),
            None => match host_port.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), Some(p.parse().ok()?)),
                None => (host_port.to_string(), None),
            },
        };
        (!host.is_empty()).then(|| Server { host, port: port.unwrap_or(default), ssh })
    }
}

/// The oldest git that keeps the path of `http.proxy=socks5h://localhost/<socket>` for libcurl (SEC-071, ADR-0065 section 2): 2.47.0. The
/// release notes of git 2.47.0 say that the path of a SOCKS proxy on a unix socket had been dropped once proxy authentication went through
/// the credential helpers, and that 2.47.0 fixed it (https://git-scm.com/docs/RelNotes/2.47.0). An older git would connect to a proxy on
/// port 1080 of the sandbox, which has no network. Proven on 2.56.1.
pub const MIN_VERSION: [u32; 3] = [2, 47, 0];

/// The version in the output of `git --version` (`git version 2.56.1`, `git version 2.45.2.windows.1`).
pub fn version_of(text: &str) -> Option<[u32; 3]> {
    let rest = text.trim().strip_prefix("git version ")?;
    let numbers: Vec<u32> = rest.split_whitespace().next()?.split('.').map_while(|n| n.parse().ok()).collect();
    Some([*numbers.first()?, numbers.get(1).copied().unwrap_or(0), numbers.get(2).copied().unwrap_or(0)])
}

/// Whether the output of `git --version` is of a git that can use the broker, or the words that say what to do.
pub fn check_version_text(text: &str) -> Result<(), String> {
    let [a, b, c] = MIN_VERSION;
    match version_of(text) {
        Some(v) if v >= MIN_VERSION => Ok(()),
        Some([x, y, z]) => Err(format!("git {x}.{y}.{z} is too old to use Shale's connection broker, which needs git {a}.{b}.{c} or newer; the network is not used, update git")),
        None => Err(format!("the version of git could not be read; Shale needs git {a}.{b}.{c} or newer to reach a remote")),
    }
}

/// Whether `path` can stand between double quotes in a shell command line unchanged.
fn shell_plain(path: &Path) -> bool {
    path.to_str().is_some_and(|t| !t.chars().any(|c| c.is_control() || matches!(c, '"' | '\'' | '\\' | '$' | '`' | '%' | '!')))
}

/// The ssh command of a run that goes through the broker (SEC-076, ADR-0065 5.10): `base` (the ssh command that would have been used)
/// with `ProxyCommand` set to `<shale> --relay <socket> %h %p`, which runs inside the sandbox and talks only to the broker's socket, and
/// no `ProxyJump` of the person's configuration. ssh still checks the host key against the real name (`%h`). A socket path with anything
/// but plain characters is in double quotes (SEC-103), so that the shell ssh starts takes it as one word. `None` when `exe` or `socket`
/// cannot be written into a command line safely.
pub fn relay_ssh_command(base: &str, exe: &Path, socket: &Path) -> Option<String> {
    (shell_plain(exe) && shell_plain(socket)).then(|| format!("{base} -o ProxyJump=none -o 'ProxyCommand=\"{}\" --relay {} %h %p'", exe.display(), shell_word(socket)))
}

/// `path`, which is [`shell_plain`], as one word of a shell command line: bare when nothing in it means anything to a shell.
fn shell_word(path: &Path) -> String {
    let text = path.display().to_string();
    if text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')) {
        text
    } else {
        format!("\"{text}\"")
    }
}

/// The arguments of `-c http.proxy=…` that send git over http through the broker's socket (SEC-071).
pub fn proxy_setting(socket: &Path) -> String {
    format!("http.proxy=socks5h://localhost{}", crate::sandbox::curl::socket_url_path(socket, false))
}

/// Send `cmd`, a git over http, through the broker's socket ([`proxy_setting`]). On Windows git runs in the AppContainer then, which
/// may not read the folders above the one it works in: looking for a repository upwards, git asks each of them for its drive (to stop
/// at another file system) and ends with "failed to stat" (#1250). Told it may cross file systems it does not ask, and a folder it may
/// not read is one without a repository for it.
pub fn through_broker(cmd: &mut std::process::Command, socket: &Path) {
    cmd.arg("-c").arg(proxy_setting(socket));
    if cfg!(windows) {
        cmd.env("GIT_DISCOVERY_ACROSS_FILESYSTEM", "1");
    }
}

/// The folder a program lives in with its libraries and data: for `<root>/bin/git` (or `cmd`) the `<root>` of a
/// relocatable install (`libexec/git-core`, `share/git-core`), unless that is the top of the file system.
fn install_roots(program: &Path) -> Vec<PathBuf> {
    super::install_dirs(program).iter().filter(|d| d.file_name().is_some_and(|n| n == "bin" || n == "cmd")).filter_map(|d| d.parent()).filter(|r| r.components().count() > 2).map(Path::to_path_buf).collect()
}

fn home(env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    ["HOME", "USERPROFILE"].iter().find_map(|n| env(n)).map(PathBuf::from).filter(|h| h.is_absolute())
}

/// The folder of git's configuration in the person's home: `$XDG_CONFIG_HOME/git`, else `~/.config/git`.
fn xdg_git(env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let base = env("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| home(env).map(|h| h.join(".config")))?;
    Some(base.join("git"))
}

/// What a config file says that names another file: `path` of an `[include]`/`[includeIf]` (followed to a depth of
/// four), `excludesFile`, `attributesFile` and the certificate files of `http` (`sslCAInfo`, `sslCAPath`, `sslCert`, `sslKey`, also
/// `http.<url>.…`) only when `tls` says the run uses https (a local run, where a repository's filter can run, must not read the person's TLS key).
/// `~/` is the home, a relative `path` is relative to the file.
fn config_paths(file: &Path, home: Option<&Path>, depth: u8, tls: bool, out: &mut Vec<PathBuf>) {
    let Ok(text) = crate::fsutil::read_to_string(file) else { return };
    let (mut include, mut http) = (false, false);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            let section = line.to_ascii_lowercase();
            include = section.starts_with("[include");
            http = section.starts_with("[http");
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim().to_ascii_lowercase();
        let is_include = include && key == "path";
        // the certificate files of `[http]` and `[http "<url>"]` (SEC-101): of the person's and the system's configuration, never the repository's
        let is_tls_file = tls && http && matches!(key.as_str(), "sslcainfo" | "sslcapath" | "sslcert" | "sslkey");
        if !is_include && !is_tls_file && key != "excludesfile" && key != "attributesfile" {
            continue;
        }
        let value = value.trim().trim_matches('"');
        let path = match value.strip_prefix("~/") {
            Some(rest) => home.map(|h| h.join(rest)),
            None if Path::new(value).is_absolute() => Some(PathBuf::from(value)),
            None if is_include => file.parent().map(|d| d.join(value)),
            None => None,
        };
        let Some(path) = path else { continue };
        if !out.contains(&path) {
            out.push(path.clone());
            if is_include && depth < 4 {
                config_paths(&path, home, depth + 1, tls, out);
            }
        }
    }
}

/// The files of the person's own git configuration for a run with this environment, in the order git reads them: the system
/// file (unless `GIT_CONFIG_NOSYSTEM`), `$XDG_CONFIG_HOME/git/config` and `~/.gitconfig`, or only `GIT_CONFIG_GLOBAL`
/// when that is set (SEC-083). The repository's own file is not among them.
pub(crate) fn person_config_files(env: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut files = vec![];
    let no_system = env("GIT_CONFIG_NOSYSTEM").is_some_and(|v| !matches!(v.to_string_lossy().to_ascii_lowercase().as_str(), "" | "0" | "false" | "no" | "off"));
    if !no_system {
        files.push(env("GIT_CONFIG_SYSTEM").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| PathBuf::from("/etc/gitconfig")));
    }
    if let Some(global) = env("GIT_CONFIG_GLOBAL").map(PathBuf::from).filter(|p| p.is_absolute()) {
        files.push(global);
    } else {
        files.extend(xdg_git(env).map(|x| x.join("config")));
        files.extend(home(env).map(|h| h.join(".gitconfig")));
    }
    files
}

/// The files of the person's git configuration and what they include, and the folders of git's own data.
fn config_reads(run: &GitRun, tls: bool) -> Vec<PathBuf> {
    let home = home(run.env);
    let mut files: Vec<PathBuf> = vec![];
    // `GIT_CONFIG_GLOBAL` replaces the person's file for git itself, but a program git starts (the helper of git-lfs) may not see the variable and read the file
    files.extend(run.env("GIT_CONFIG_GLOBAL").map(PathBuf::from).filter(|p| p.is_absolute()));
    files.extend(home.as_ref().map(|h| h.join(".gitconfig")));
    let system = run.env("GIT_CONFIG_SYSTEM").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| PathBuf::from("/etc/gitconfig"));
    files.push(system);
    let xdg = xdg_git(run.env);
    if let Some(x) = &xdg {
        files.push(x.join("config"));
    }
    let mut out = files.clone();
    for f in &files {
        config_paths(f, home.as_deref(), 0, tls, &mut out);
    }
    // the ignore, attributes and credential files of the folder of git in the person's configuration
    out.extend(xdg);
    out
}

/// The certificate files that the person's and the system's git configuration name (`http.sslCAInfo`, `sslCAPath`, `sslCert`, `sslKey`) and the
/// files they include: read only by the runs that use https (SEC-101), never by a local run, where a repository's filter could copy a key.
fn tls_files(run: &GitRun) -> Vec<PathBuf> {
    config_reads(run, true)
}

impl GitRun<'_> {
    fn env(&self, name: &str) -> Option<OsString> {
        (self.env)(name)
    }

    /// The temporary folder of the run: what `TMPDIR` says (a test's own), else the private one.
    fn temp_dir(&self) -> PathBuf {
        self.env("TMPDIR").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| self.temp.to_path_buf())
    }

    /// The programs the person's git may start through `PATH` (git-lfs, credential helpers, `git-remote-*`, `ssh`).
    fn path_dirs(&self) -> Vec<PathBuf> {
        self.env("PATH").map(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).collect()).unwrap_or_default()
    }

    /// The files named by variables that git runs or reads: the askpass helper (Shale itself), `GIT_SSH`, `SSH_ASKPASS`, the
    /// templates and the exec path of a relocated git, the certificate files and folders of the person's own certificate authority
    /// (`GIT_SSL_CAINFO`, `GIT_SSL_CAPATH`, `SSL_CERT_FILE`, `SSL_CERT_DIR`: without them an https server with the CA of a company or a
    /// test stack cannot be reached, #1034), the keys and the `known_hosts` file of `GIT_SSH_COMMAND`.
    fn variable_files(&self) -> Vec<PathBuf> {
        let mut out = vec![];
        for name in ["GIT_ASKPASS", "SSH_ASKPASS", "GIT_SSH", "GIT_EXEC_PATH", "GIT_TEMPLATE_DIR", "GIT_SSL_CAINFO", "GIT_SSL_CAPATH", "SSL_CERT_FILE", "SSL_CERT_DIR"] {
            out.extend(self.env(name).map(PathBuf::from).filter(|p| p.is_absolute()));
        }
        out
    }
}

/// The files that a `GIT_SSH_COMMAND` names: `-i <key>` and `-o UserKnownHostsFile=<file>`, quoted or not.
fn ssh_command_files(cmd: &str) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut words = cmd.split_whitespace().map(|w| w.trim_matches('\'').trim_matches('"'));
    // the program itself, when the command names it by its path (a wrapper of the person's)
    if let Some(program) = cmd.split_whitespace().next().map(|w| w.trim_matches('\'').trim_matches('"')).filter(|w| Path::new(w).is_absolute()) {
        out.push(PathBuf::from(program));
    }
    while let Some(w) = words.next() {
        let value = if w == "-i" || w == "-F" { words.next() } else { w.strip_prefix("UserKnownHostsFile=").or_else(|| w.strip_prefix("IdentityFile=")) };
        if let Some(v) = value.map(|v| v.trim_matches('\'').trim_matches('"')).filter(|v| Path::new(v).is_absolute()) {
            out.push(PathBuf::from(v));
        }
    }
    out
}

/// The local operations: the system, git's install folders (and its `PATH`), the person's git configuration, the
/// repository (the vault with its `.git`, or the separate store); writes the vault, the store, the private temporary
/// folder and `/dev/null`; no network.
pub fn local(run: &GitRun) -> Policy {
    let mut p = narrow_base(run.program, Need::GIT);
    p.read.extend(install_roots(run.program));
    p.read.extend(run.path_dirs());
    p.read.extend(config_reads(run, false));
    p.read.extend(run.variable_files());
    p.write.push(run.dir.to_path_buf());
    p.write.extend(run.git_dirs.iter().cloned());
    p.write.push(run.temp_dir());
    p.env = Env::Inherit;
    p
}

/// Whether git or ssh can be sent anywhere else than the remote's own port: a proxy, a command that connects, or a
/// `Port`, `ProxyCommand`, `ProxyJump`, `Include` or `Match` of `~/.ssh/config` (which can set them per host, and
/// Shale does not work that out).
fn goes_elsewhere(run: &GitRun) -> bool {
    const PROXIES: [&str; 8] = ["http_proxy", "https_proxy", "all_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "GIT_PROXY_COMMAND", "GIT_SSH"];
    if PROXIES.iter().any(|n| run.env(n).is_some_and(|v| !v.is_empty())) {
        return true;
    }
    if let Some(cmd) = run.env("GIT_SSH_COMMAND") {
        let cmd = cmd.to_string_lossy().to_ascii_lowercase();
        if cmd.split_whitespace().any(|w| w == "-p" || w == "-j" || w.starts_with("port=") || w.contains("proxy")) {
            return true;
        }
    }
    // `proxy`, `sshCommand` and `insteadOf` in a config the person has (they can rewrite an address to another host or port)
    config_names(run, &["proxy", "sshcommand", "insteadof"]) || home(run.env).is_some_and(|h| ssh_config_redirects(&h.join(".ssh").join("config")))
}

/// Whether a file of the person's git configuration, or one it includes, has one of `words` (in lower case) anywhere.
fn config_names(run: &GitRun, words: &[&str]) -> bool {
    config_reads(run, false).iter().any(|f| file_names(f, words))
}

fn file_names(file: &Path, words: &[&str]) -> bool {
    file.is_file() && {
        let text = crate::fsutil::read_to_string(file).unwrap_or_default().to_ascii_lowercase();
        words.iter().any(|w| text.contains(w))
    }
}

/// Whether git may use another address than the one the remote has in the configuration: an `insteadOf` or `pushInsteadOf` of the
/// person's files, of the repository's own `config` (or a file it includes, which is not followed here) or of the `GIT_CONFIG_KEY_<n>` variables.
/// It can turn an https address into one of ssh.
fn may_rewrite_addresses(run: &GitRun) -> bool {
    let own = [run.dir.join(".git")];
    let repositories = if run.git_dirs.is_empty() { &own[..] } else { run.git_dirs };
    let variables = run.env("GIT_CONFIG_COUNT").and_then(|n| n.to_str()?.parse::<usize>().ok()).unwrap_or(0).min(MAX_CONFIG_VARIABLES);
    config_names(run, &["insteadof"])
        || repositories.iter().any(|d| file_names(&d.join("config"), &["insteadof", "[include"]))
        || (0..variables).any(|n| run.env(&format!("GIT_CONFIG_KEY_{n}")).is_some_and(|k| k.to_string_lossy().to_ascii_lowercase().contains("insteadof")))
}

/// The most `GIT_CONFIG_KEY_<n>` variables that are looked at.
const MAX_CONFIG_VARIABLES: usize = 1000;

/// Does an ssh config file set a port or a proxy, or include or select other settings?
fn ssh_config_redirects(file: &Path) -> bool {
    let text = crate::fsutil::read_to_string(file).unwrap_or_default();
    text.lines().filter_map(|l| l.split_whitespace().next()).any(|w| matches!(w.to_ascii_lowercase().as_str(), "port" | "proxycommand" | "proxyjump" | "include" | "match"))
}

/// The folder of a remote in a folder of this computer that git may read and write, or why not. The address comes from the
/// repository's `config` (`remote.<name>.url`), which a hostile repository sets to `/` or to the home: the folder must exist, be a
/// repository (a bare one with `HEAD` and `objects`, or a work tree with `.git`) after links are resolved, and must neither
/// contain nor lie inside the vault, the history store, the home, `~/.ssh`, `~/.gnupg` or the folders of Shale's own settings and data.
/// What is granted is the repository's own folder: a bare repository's folder, or a work tree's git directory (`<folder>/.git`, or
/// where a `.git` file's `gitdir:` line leads), which has to pass the same refusals; the files of the work tree stay closed.
fn remote_folder(run: &GitRun, path: &Path) -> Result<PathBuf, String> {
    let absolute = if path.is_absolute() { path.to_path_buf() } else { run.dir.join(path) };
    let folder = std::fs::canonicalize(&absolute).map(crate::fsutil::plain_path).map_err(|e| format!("it cannot be opened ({e})"))?;
    refuse_places(run, &folder)?;
    if folder.join("HEAD").is_file() && folder.join("objects").is_dir() {
        return Ok(folder);
    }
    let dot_git = folder.join(".git");
    if !dot_git.exists() {
        return Err("it is not a repository".into());
    }
    let gitdir = if dot_git.is_file() { gitdir_of_file(&dot_git, &folder)? } else { dot_git };
    let gitdir = std::fs::canonicalize(&gitdir).map(crate::fsutil::plain_path).map_err(|e| format!("its git directory cannot be opened ({e})"))?;
    refuse_places(run, &gitdir).map_err(|why| format!("its git directory {} is not granted: {why}", gitdir.display()))?;
    if !gitdir.join("HEAD").is_file() {
        return Err("its git directory has no HEAD".into());
    }
    Ok(gitdir)
}

/// The place that the `gitdir: <path>` line of a `.git` file leads to (a relative path is relative to the work tree).
fn gitdir_of_file(file: &Path, work_tree: &Path) -> Result<PathBuf, String> {
    let text = crate::fsutil::read_to_string(file).map_err(|e| format!("its .git file cannot be read ({e})"))?;
    let target = text.lines().find_map(|l| l.strip_prefix("gitdir:")).map(str::trim).filter(|t| !t.is_empty()).ok_or("its .git file has no gitdir line")?;
    let target = Path::new(target);
    Ok(if target.is_absolute() { target.to_path_buf() } else { work_tree.join(target) })
}

/// Why git may not be given `folder` (resolved): it is the top of the file system, holds or lies inside one of the places
/// that are the person's or Shale's (the vault, the history store, the home, `~/.ssh`, `~/.gnupg`, Shale's settings and data).
fn refuse_places(run: &GitRun, folder: &Path) -> Result<(), String> {
    if folder.parent().is_none() {
        return Err("it is the top of the file system".into());
    }
    let real = |p: PathBuf| std::fs::canonicalize(&p).map(crate::fsutil::plain_path).unwrap_or(p);
    let home = home(run.env).map(real);
    let own = |base: Option<PathBuf>| base.map(|b| real(b.join("shale")));
    // what the folder must not hold or be: the places that are the person's, or Shale's
    let holds: Vec<PathBuf> = [Some(real(run.dir.to_path_buf())), home.clone(), home.as_ref().map(|h| h.join(".ssh")), home.as_ref().map(|h| h.join(".gnupg")), own(crate::userdirs::config_dir()), own(crate::userdirs::data_dir())]
        .into_iter()
        .flatten()
        .chain(run.git_dirs.iter().cloned().map(real))
        .collect();
    if let Some(h) = holds.iter().find(|h| h.starts_with(folder)) {
        return Err(format!("it is or contains {}", h.display()));
    }
    // and what must not hold it: the vault, the history store, and the same places
    let inside: Vec<&PathBuf> = holds.iter().filter(|h| home.as_ref() != Some(*h)).collect();
    if let Some(h) = inside.iter().find(|h| folder.starts_with(h)) {
        return Err(format!("it is inside {}", h.display()));
    }
    Ok(())
}

/// The operations that talk to `remote`: [`local`], and for ssh the person's `~/.ssh` (config, keys, `known_hosts`, which
/// may be appended to) and the agent's socket; the network to the remote's port (ssh 22, or the port of the address), and
/// 443 and 80 for the web remotes, or to any port
/// where a proxy or a per-host setting may send it elsewhere ([`goes_elsewhere`]); the person's credential files
/// (`~/.git-credentials`, the `credentials` file of git's folder), which a helper may read and write. A remote in a
/// folder of this computer is read and written and has no network.
pub fn remote(run: &GitRun, remote: &Remote) -> Policy {
    let mut p = local(run);
    let ports = |list: &[u16]| if goes_elsewhere(run) { vec![] } else { list.to_vec() };
    let need = match remote {
        Remote::Local(path) => {
            // the address is the repository's own `config`: hostile input, so a folder is granted only when it is a repository that is safe to write
            match remote_folder(run, path) {
                Ok(folder) => {
                    p.read.push(folder.clone());
                    p.write.push(folder);
                }
                Err(why) => tracing::warn!(remote = %path.display(), "the remote folder {} is not a git repository Shale may write to: {why}", path.display()),
            }
            return p;
        }
        Remote::Ssh(port) => {
            p.network = true;
            p.ports = ports(&[port.unwrap_or(22), 443, 80]);
            Need::GIT_SSH
        }
        Remote::Web(port) => {
            p.network = true;
            p.ports = ports(&[*port, 443, 80]);
            p.read.extend(tls_files(run));
            Need::GIT_WEB
        }
        Remote::Unknown => {
            p.network = true;
            p.read.extend(tls_files(run));
            Need::GIT_ANY
        }
    };
    // of `/etc` the entries of this kind of remote only (SEC-101): the certificate stores for https, the system `ssh_config` and the account files for ssh
    add_etc(&mut p.read, need);
    // opt in to unix sockets (SEC-060): ssh talks to the person's ssh-agent, and the credential helpers to Shale's askpass channel, over sockets;
    // these two only (SEC-B13 I-14), the rest of the desktop's sockets is hidden from the run
    p.unix_sockets = remote_sockets(run);
    p.ports.sort_unstable();
    p.ports.dedup();
    // a remote whose address is not understood keeps what ssh needs
    let ssh_may_run = !matches!(remote, Remote::Web(_)) || may_rewrite_addresses(run);
    if ssh_may_run {
        // the whole folder, not a list of its files (SEC-083): what ssh reads there is named by `~/.ssh/config` (`Include` with
        // patterns, `IdentityFile` and `CertificateFile` with `%` tokens, `ControlPath`), by the `core.sshCommand` that the
        // wizard stores in the repository for the key it made, and by the default key names; a list that misses one makes a
        // sync fail to sign in with no sign of why. What bounds the exposure is that the only programs a run starts
        // are now git, ssh and git-lfs: no credential helper, ssh command or remote program named by the repository
        // (SEC-029, SEC-084, SEC-085).
        // An https or http remote starts no ssh, so its run gets none of it, unless a rewrite of addresses may make it one of ssh.
        add_ssh(&mut p, run);
    }
    let [own, xdg] = credential_files(run.env);
    if let Some(file) = own {
        p.write.push(file.clone());
        p.read.push(file);
    }
    if cfg!(target_os = "macos") {
        p.read.extend(home(run.env).map(|h| h.join("Library").join("Keychains")));
    }
    p.write.extend(xdg);
    p
}

/// The default files of git's `store` credential helper: `~/.git-credentials`, and `credentials` in the folder of git's configuration.
pub(crate) fn credential_files(env: &dyn Fn(&str) -> Option<OsString>) -> [Option<PathBuf>; 2] {
    [home(env).map(|h| h.join(".git-credentials")), xdg_git(env).map(|x| x.join("credentials"))]
}

/// The git of a transfer (SEC-121): it works in Shale's own repository of this run (`run.dir`) and its temporary folder, reads the object
/// folder `objects` of the vault's repository and the certificate files `tls` that the settings of the run name, and nothing else of the
/// vault or of the person's git: no configuration, no credential file, no folder of `PATH`. Over ssh it also gets what ssh needs. The
/// folders of `run.git_dirs` (the vault) are only places that a remote in a folder may not be in.
pub fn transfer(run: &GitRun, remote: &Remote, objects: &Path, tls: &[PathBuf], askpass: Option<PathBuf>) -> Policy {
    let mut p = narrow_base(run.program, Need::GIT);
    p.read.extend(install_roots(run.program));
    p.read.extend(run.variable_files());
    p.read.push(objects.to_path_buf());
    p.lent.push(objects.to_path_buf());
    p.write.push(run.dir.to_path_buf());
    p.write.push(run.temp_dir());
    p.env = Env::Inherit;
    let need = match remote {
        Remote::Local(path) => {
            // git starts its other half for the remote through the shell
            p.read.extend(run.path_dirs());
            match remote_folder(run, path) {
                Ok(folder) => {
                    p.read.push(folder.clone());
                    p.write.push(folder);
                }
                Err(why) => tracing::warn!(remote = %path.display(), "the remote folder {} is not a git repository Shale may write to: {why}", path.display()),
            }
            return p;
        }
        Remote::Ssh(_) => Need::GIT_SSH,
        Remote::Web(_) => Need::GIT_WEB,
        Remote::Unknown => Need::GIT_ANY,
    };
    p.network = true;
    add_etc(&mut p.read, need);
    if matches!(remote, Remote::Ssh(_)) {
        p.read.extend(run.path_dirs());
        add_ssh(&mut p, run);
        p.unix_sockets.extend(agent_socket(run));
    } else {
        p.read.extend(tls.iter().cloned());
    }
    // only a git that may ask Shale for a login gets the way to it
    p.unix_sockets.extend(askpass.clone());
    p.askpass_endpoint = askpass;
    p
}

/// What ssh reads of the person's: `~/.ssh` (its `known_hosts` may be appended to) and the files that `GIT_SSH_COMMAND` names.
fn add_ssh(p: &mut Policy, run: &GitRun) {
    if let Some(home) = home(run.env) {
        let ssh = home.join(".ssh");
        p.write.push(ssh.join("known_hosts"));
        p.read.push(ssh);
    }
    if let Some(cmd) = run.env("GIT_SSH_COMMAND") {
        p.read.extend(ssh_command_files(&cmd.to_string_lossy()));
    }
}

/// The socket of the person's ssh-agent.
fn agent_socket(run: &GitRun) -> Option<PathBuf> {
    run.env("SSH_AUTH_SOCK").map(PathBuf::from).filter(|p| p.is_absolute())
}

/// The unix sockets a remote operation needs: the folder of Shale's askpass channel (the helper that is Shale itself asks the
/// Shale that started git for the token there), the socket that `SSH_AUTH_SOCK` names (the person's ssh-agent) and the
/// sockets of the name lookup (it has the network).
fn remote_sockets(run: &GitRun) -> Vec<PathBuf> {
    let askpass = crate::git::askpass_channel::root().ok();
    askpass.into_iter().chain(agent_socket(run)).chain(crate::sandbox::curl::resolver_sockets()).collect()
}

/// A run of git that only asks about itself (`git --version`, `git-lfs version` of a freshly installed copy in `root`):
/// the system and the program's own folders, nothing written, no network.
pub fn probe(program: &Path, root: Option<&Path>) -> Policy {
    let mut p = narrow_base(program, Need::BASE);
    p.read.extend(root.map(Path::to_path_buf));
    p.read.extend(install_roots(program));
    p.env = Env::Inherit;
    p
}

/// Make `cmd`, a run under [`probe`], ask nothing of the person's files: no configuration (global, system and the settings
/// that arrive through the environment) and a working directory that every policy reads. Set after the caller's own variables,
/// so nothing overrides them. Without it git looks at the folder it runs in (a repository whose `.git` the profile lets it see
/// but not read) and at the person's `~/.gitconfig`, which the probe policy does not name, and `git --version` ends with 128
/// ("unable to access '~/.gitconfig': Operation not permitted", macOS, SEC-060).
pub fn quiet_probe(cmd: &mut std::process::Command) {
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    cmd.env("GIT_CONFIG_GLOBAL", null).env("GIT_CONFIG_SYSTEM", null).env("GIT_CONFIG_NOSYSTEM", "1");
    for name in ["GIT_CONFIG_COUNT", "GIT_CONFIG_PARAMETERS"] {
        cmd.env_remove(name);
    }
    #[cfg(unix)]
    cmd.current_dir("/");
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
