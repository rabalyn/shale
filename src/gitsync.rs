//! Integrated git sync of a vault (ADR-0008, SYNC-001…SYNC-012).
//!
//! Runs the system `git` with argument lists (never a shell). One sync cycle commits every
//! change, fetches, fast-forwards or merges, turns conflicts into conflict copies (never
//! conflict markers, never a lost side) and pushes, never with force.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The remote Shale syncs with.
pub const REMOTE: &str = "origin";

/// Session state that may be lost (ADR-0005): on a conflict the local version wins, no copy.
pub const STATE_PATH: &str = ".shale/state.json";

/// How git is started.
#[derive(Clone, Debug)]
pub struct Git {
    pub program: PathBuf,
    /// Extra environment (tests use it for a hermetic git configuration).
    pub env: Vec<(OsString, OsString)>,
}

impl Default for Git {
    fn default() -> Self {
        Git { program: PathBuf::from("git"), env: vec![] }
    }
}

/// A git command with the right of its run to ask for a token (SEC-054): the right ends when this
/// is dropped, so keep it until the child has ended. It is used as the [`Command`] it holds.
pub(crate) struct GitCommand {
    cmd: Command,
    _lease: Option<askpass_channel::Lease>,
}

impl std::ops::Deref for GitCommand {
    type Target = Command;
    fn deref(&self) -> &Command {
        &self.cmd
    }
}

impl std::ops::DerefMut for GitCommand {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.cmd
    }
}

/// The result of a command that ran.
#[derive(Debug)]
pub(crate) struct Out {
    pub(crate) ok: bool,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: String,
}

impl Out {
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim().to_string()
    }
}

impl Git {
    /// `git -C <dir> args…` with stdin closed, no prompts and no inherited repository variables.
    pub(crate) fn command(&self, dir: &Path, args: &[&OsStr]) -> GitCommand {
        self.prepare(dir, args).0
    }

    /// [`Git::command`], and when the call is refused for a reason the person can act on (the repository's settings changed
    /// since it was trusted, or it names a program git would start), that reason in words (SEC-084, SEC-085).
    fn prepare(&self, dir: &Path, args: &[&OsStr]) -> (GitCommand, Option<String>) {
        // SEC-060: git, and whatever a repository's own configuration makes it start, runs inside a sandbox
        let mut c = crate::program::confined(&self.program, &confine::policy(self, dir, args));
        let vetted = match vet(dir, args) {
            Ok(v) => v,
            Err(denial) => {
                // SEC-029: nothing runs in a repository that is not trusted; git is pointed at a
                // folder that is none, and fails
                c.arg("--git-dir").arg(no_hooks_dir().join("not-a-repository")).args(["rev-parse", "--git-dir"]);
                let why = match denial {
                    Denial::Reason(why) => Some(why),
                    Denial::Untrusted => None,
                };
                return (GitCommand { cmd: self.finish_command(c), _lease: None }, why);
            }
        };
        c.args(hardening(args.first().is_some_and(|a| *a == "lfs") && args.get(1).is_some_and(|a| *a == "install"), &self.pins(&vetted)));
        c.arg("-C").arg(dir);
        // hidden git-lfs (tests): `git lfs …` becomes an unknown git command, which fails everywhere
        #[cfg(test)]
        if args.first().is_some_and(|a| *a == "lfs") && self.env.iter().any(|(k, _)| k == NO_LFS) {
            c.arg("lfs-is-hidden-by-the-test");
            return (GitCommand { cmd: self.finish_command(c), _lease: None }, None);
        }
        c.args(args);
        (self.leased(self.finish_command(c)), None)
    }

    /// The value of the variable `name` in the environment a run gets: this `Git`'s own, else the process's.
    fn env_value(&self, name: &str) -> Option<OsString> {
        self.env.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.clone()).or_else(|| std::env::var_os(name))
    }

    /// What the command line of a run pins (SEC-083): the ssh command, and the credential helpers of the person's own
    /// configuration, never those of the repository.
    fn pins(&self, vetted: &Vetted) -> Pins {
        let person = scan::person_settings(&|name| self.env_value(name));
        // `GIT_SSH` is below `core.sshCommand`: with no command named anywhere, a pin to plain ssh would hide it
        let ssh_command = vetted.ssh_command.clone().or_else(|| scan::last_value(&person, "core", "sshcommand")).or_else(|| self.env_value("GIT_SSH").is_none().then(|| "ssh".to_string()));
        Pins { ssh_command, helpers: scan::credential_helpers(&person) }
    }

    /// `c` as the run of a git that asks Shale for passwords gets it: with the nonce and the channel
    /// of this run in its environment, valid until the returned value is dropped (SEC-054). A
    /// `Git` without the helper (SYNC-054), or a process that cannot make a channel, gets none.
    fn leased(&self, mut c: Command) -> GitCommand {
        let asks = self.env.iter().any(|(k, v)| k == credentials::ASKPASS_ENV && v == "1");
        let lease = asks.then(askpass_channel::lease).and_then(Result::ok);
        if let Some(lease) = &lease {
            c.envs(lease.env());
            #[cfg(test)]
            lease.keyring_of(&self.env);
        }
        GitCommand { cmd: c, _lease: lease }
    }

    fn finish_command(&self, mut c: Command) -> Command {
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for v in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_COMMON_DIR", "GIT_NAMESPACE"] {
            c.env_remove(v);
        }
        c.env("TMPDIR", confine::temp_dir());
        c.env("GIT_TERMINAL_PROMPT", "0");
        c.env("GIT_MERGE_AUTOEDIT", "no");
        c.env("LC_ALL", "C");
        for (k, v) in &self.env {
            c.env(k, v);
        }
        // SEC-083: no empty or relative entry in `PATH`: it would mean the vault, where git runs
        if let Some(path) = self.env_value("PATH") {
            c.env("PATH", crate::program::clean_path(&path));
        }
        c
    }

    pub(crate) fn run(&self, dir: &Path, args: &[&OsStr]) -> Result<Out, String> {
        // a repository that Shale makes itself is one it trusts (SYNC-004, SYNC-076)
        let makes = args.first().is_some_and(|a| *a == "init") && !is_repo(dir);
        // a setting that Shale itself writes into the repository it trusts (the ssh key of the wizard, the LFS filter, the removal of
        // `core.worktree`) is Shale's, not a change that asks the person again (SEC-084)
        let rewrites = rewrites_config(args) && uses_repo(dir);
        let (mut cmd, denied) = self.prepare(dir, args);
        if let Some(why) = denied {
            return Err(why);
        }
        let o: Output = cmd.output().map_err(|e| format!("git could not be started ({}): {e}", self.program.display()))?;
        if (makes || rewrites) && o.status.success() {
            known::trust(dir).map_err(|e| e.to_string())?;
        }
        Ok(Out { ok: o.status.success(), stdout: o.stdout, stderr: hide_passwords(String::from_utf8_lossy(&o.stderr).trim()) })
    }

    /// Run and require success; the error is git's own message.
    pub(crate) fn ok(&self, dir: &Path, args: &[&OsStr]) -> Result<Out, String> {
        let o = self.run(dir, args)?;
        if o.ok {
            Ok(o)
        } else {
            let what = args.iter().take(3).map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
            Err(if o.stderr.is_empty() { format!("git {what} failed") } else { format!("git {what}: {}", o.stderr) })
        }
    }

    /// The installed git's version line, or None without git (SYNC-003).
    pub fn version(&self) -> Option<String> {
        let mut c = crate::program::confined(&self.program, &crate::sandbox::policies::git::probe(&self.program, None));
        c.arg("--version");
        let o = self.finish_command(c).output().ok()?;
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    }
}

/// Short way to build argument lists.
macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<std::ffi::OsStr>::as_ref(&$a)),*] };
}

/// The vault itself is a git repository (a repository in a parent folder does not count).
pub fn is_repo(vault: &Path) -> bool {
    vault.join(".git").exists()
}

/// The vault uses its own `.git`: it has one, and the person said to use it or Shale made it
/// (SYNC-076, SEC-029). A `.git` that is not trusted is left alone, as if there were none: the
/// history goes to the separate store (SYNC-030) and nothing syncs.
pub fn uses_repo(vault: &Path) -> bool {
    is_repo(vault) && known::is_trusted(vault)
}

/// A folder in Shale's data folder that is no repository, for the calls that need a folder to run in.
pub(crate) fn no_hooks_dir() -> &'static Path {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("no-hooks");
        let _ = std::fs::create_dir_all(&dir);
        dir
    })
}

/// What every git call gets as `core.hooksPath` (SEC-029): a path below a plain file, so it names no
/// folder, no hook is found there, and nothing (git-lfs writes its hooks into that folder when a
/// filter runs) can make one.
fn hooks_blocker() -> &'static Path {
    static FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    FILE.get_or_init(|| {
        let file = no_hooks_dir().join("not-a-folder");
        let _ = std::fs::write(&file, b"core.hooksPath of every git call of Shale points below this file\n");
        file.join("hooks")
    })
}

/// What a run pins on its command line besides the fixed settings (SEC-083).
struct Pins {
    /// `core.sshCommand`: the repository's own as the run checked it, else the person's, else plain `ssh`. None: leave it
    /// alone (`GIT_SSH` names the program and `core.sshCommand` would override it).
    ssh_command: Option<String>,
    /// The credential helpers of the person's own configuration, `(setting, value)`.
    helpers: Vec<(String, String)>,
}

/// Settings every git call gets on its command line, which beat those of a repository's own
/// `config` (SEC-029, SEC-083): no file system monitor, no hooks, no signing, no untracked cache, and no symbolic
/// links (one in the repository is checked out as a plain file holding its target, SEC-056); no pager and no editor;
/// the credential helpers of the person's own configuration and none of the repository's (an empty `credential.helper`
/// clears the list, the person's are then set again); the ssh command pinned; and only the protocols a remote of Shale can
/// use (https, http and git for this computer, ssh, a local folder), never `ext::` or `fd::`.
fn hardening(keep_hooks_folder: bool, pins: &Pins) -> Vec<OsString> {
    let mut hooks = OsString::from("core.hooksPath=");
    hooks.push(hooks_blocker());
    let mut out = vec![];
    let mut settings: Vec<OsString> = [
        "core.fsmonitor=false",
        "commit.gpgsign=false",
        "core.untrackedCache=false",
        "core.symlinks=false",
        "core.pager=cat",
        "core.editor=false",
        "sequence.editor=false",
        "protocol.allow=never",
        "protocol.https.allow=always",
        "protocol.http.allow=always",
        "protocol.git.allow=always",
        "protocol.ssh.allow=always",
        "protocol.file.allow=always",
        "protocol.ext.allow=never",
        "protocol.fd.allow=never",
        "credential.helper=",
    ]
    .iter()
    .map(|s| OsString::from(*s))
    .collect();
    for (name, value) in &pins.helpers {
        settings.push(format!("{name}={value}").into());
    }
    if let Some(ssh) = &pins.ssh_command {
        settings.push(format!("core.sshCommand={ssh}").into());
    }
    // `git lfs install` writes its hooks into the folder `core.hooksPath` names: for the person who uses git by hand, they belong in the repository's own
    if !keep_hooks_folder {
        settings.push(hooks);
    }
    for setting in settings {
        out.push(OsString::from("-c"));
        out.push(setting);
    }
    out
}

/// What the checks before a run found.
#[derive(Default)]
struct Vetted {
    /// The `core.sshCommand` of the repository as the run checked it.
    ssh_command: Option<String>,
}

/// Why a call is not started.
enum Denial {
    /// The repository is not trusted (SEC-029): the call fails like a call in a folder that is no repository.
    Untrusted,
    /// The repository was trusted, but it is not safe to run in now: the reason, for the person.
    Reason(String),
}

/// The checks before every call in a folder that has its own `.git` and does not name another git directory (the
/// separate history store does): the repository is trusted (SEC-029), its risky settings are the ones that were trusted
/// (SEC-084), and neither its settings nor its attributes name a program git would start (SEC-085). Reads only the small
/// files of the git directory.
fn vet(dir: &Path, args: &[&OsStr]) -> Result<Vetted, Denial> {
    let named = args.first().is_some_and(|a| a.to_string_lossy().starts_with("--git-dir"));
    if named || !is_repo(dir) {
        return Ok(Vetted::default());
    }
    let Some(git_dir) = known::git_dir(dir) else { return Err(Denial::Untrusted) };
    let settings = scan::settings(&git_dir);
    match known::standing(dir, &settings) {
        known::Standing::Untrusted => return Err(Denial::Untrusted),
        known::Standing::Changed => {
            return Err(Denial::Reason("The settings of this vault's git repository changed since you trusted it, so git was not started. Open the vault again or use Settings → Sync to look at it and decide again.".into()));
        }
        known::Standing::Trusted => {}
    }
    if let Some(why) = scan::blocked_by_settings(&settings).or_else(|| scan::blocked_by_attributes(&git_dir, dir)) {
        return Err(Denial::Reason(format!("Git was not started in this vault's repository: {why}.")));
    }
    Ok(Vetted { ssh_command: scan::last_value(&settings, "core", "sshcommand") })
}

/// A call that writes the repository's own configuration (`git config …` that is no read, `git lfs install`).
fn rewrites_config(args: &[&OsStr]) -> bool {
    match args.first().map(|a| a.to_string_lossy()).as_deref() {
        Some("config") => !args.iter().any(|a| {
            let a = a.to_string_lossy();
            a.starts_with("--get") || a == "--list" || a == "-l"
        }),
        Some("lfs") => args.get(1).is_some_and(|a| *a == "install"),
        _ => false,
    }
}

/// The URL of `origin`, if there is one.
pub fn remote_url(git: &Git, vault: &Path) -> Option<String> {
    if !uses_repo(vault) {
        return None;
    }
    let o = git.run(vault, args!["remote", "get-url", REMOTE]).ok()?;
    o.ok.then(|| o.text()).filter(|u| !u.is_empty())
}

/// Replace the password of every `scheme://user:password@host` in a text with `***`, so an address
/// set outside Shale never shows its password in the settings or in an error message (SEC-010).
pub fn hide_passwords(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail.find(|c: char| matches!(c, '/' | '?' | '#' | '\\' | '\'' | '"') || c.is_whitespace()).unwrap_or(tail.len());
        let (authority, after) = tail.split_at(end);
        let web = head.to_ascii_lowercase().ends_with("http://") || head.to_ascii_lowercase().ends_with("https://");
        match authority.rsplit_once('@') {
            Some((userinfo, host)) if userinfo.contains(':') => {
                let user = userinfo.split(':').next().unwrap_or("");
                out.push_str(&format!("{user}:***@{host}"));
            }
            // a token as the user name (SEC-031)
            Some((userinfo, host)) if web && looks_like_token(userinfo) => out.push_str(&format!("***@{host}")),
            _ => out.push_str(authority),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A user name in a web address that is a secret token (`https://ghp_…@github.com/…`): the usual
/// prefixes of the big hosts, or a long run of letters and digits (SEC-031).
fn looks_like_token(user: &str) -> bool {
    let lower = user.to_ascii_lowercase();
    ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "gldt-", "glptt-"].iter().any(|p| lower.starts_with(p))
        || (user.len() >= 32 && user.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && user.chars().any(|c| c.is_ascii_digit()) && user.chars().any(|c| c.is_ascii_alphabetic()))
}

/// An absolute folder path as a remote: a Unix path, or on every system a Windows one (`C:\…`,
/// `C:/…`, `\\server\share\…`), so the check does not depend on the system Shale runs on.
pub fn is_folder_path(text: &str) -> bool {
    let b = text.as_bytes();
    Path::new(text).is_absolute() || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')) || text.starts_with("\\\\")
}

/// Check a remote URL typed by the user (SYNC-004). A folder path may have spaces (the folders of
/// Dropbox or OneDrive do), an address may not; git gets the text as one argument, never a shell.
pub fn check_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("The URL is empty".into());
    }
    if url.starts_with('-') {
        return Err("A URL can't start with '-'".into());
    }
    if url.chars().any(|c| c.is_control()) {
        return Err("A URL can't contain control characters".into());
    }
    let folder = is_folder_path(url) && !url.contains("::");
    if !folder && url.chars().any(|c| c.is_whitespace()) {
        return Err("An address can't contain spaces (a folder path can; write a space in file:// as %20)".into());
    }
    let lower = url.to_ascii_lowercase();
    if let Some((scheme, rest)) = lower.split_once("://") {
        if !["https", "http", "ssh", "git", "file"].contains(&scheme) {
            return Err("Use an https://, ssh:// or git@host:path URL, or an absolute folder path".into());
        }
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let (userinfo, host_port) = authority.rsplit_once('@').unwrap_or(("", authority));
        if userinfo.contains(':') {
            return Err("The address has a password in it. Remove it and use a git credential helper or an SSH key instead; a password in the address is stored in plain text.".into());
        }
        if (scheme == "https" || scheme == "http") && looks_like_token(userinfo) {
            return Err("The address has an access token in it. Remove it and keep the token in Shale's token field or a git credential helper; a token in the address is stored in plain text.".into());
        }
        if scheme == "http" || scheme == "git" {
            let host = if host_port.starts_with('[') { host_port.split_inclusive(']').next().unwrap_or("") } else { host_port.split(':').next().unwrap_or("") };
            if !["localhost", "127.0.0.1", "[::1]"].contains(&host) {
                return Err(format!("{scheme}:// sends your notes unencrypted. Use https:// or ssh:// instead (only this computer may use {scheme}://)."));
            }
        }
        return Ok(());
    }
    // remote helpers (`ext::sh -c …`, `fd::…`) can run programs
    if url.contains("::") {
        return Err("Remote helper URLs (like ext::) are not allowed".into());
    }
    if is_folder_path(url) {
        return Ok(());
    }
    // scp-like: [user@]host:path
    if let Some((host, path)) = url.split_once(':') {
        if !host.contains('@') && path.split('/').next().is_some_and(|first| first.contains('@')) {
            return Err("The address has a password in it. Remove it and use a git credential helper or an SSH key instead.".into());
        }
        let host_ok = !host.is_empty() && !host.contains('/') && host.chars().all(|c| c.is_ascii_alphanumeric() || "@.-_[]".contains(c));
        if host_ok && !path.is_empty() {
            return Ok(());
        }
    }
    Err("Use an https://, ssh:// or git@host:path URL, or an absolute folder path".into())
}

/// Make the vault a repository if needed and point `origin` at `url` (SYNC-004).
pub fn connect(git: &Git, vault: &Path, url: &str) -> Result<(), String> {
    check_url(url)?;
    let url = url.trim();
    if !is_repo(vault) {
        git.ok(vault, args!["init", "--quiet"])?;
        // (`Git::run` trusts a repository it made, before anything else runs in it)
        // media files go to LFS from the first commit on (SYNC-017)
        lfs::prepare_new(git, vault, lfs::Routes::Vault)?;
    } else if !known::is_trusted(vault) {
        return Err("This folder's own git repository is not trusted yet. Answer the question about it first (Settings → Sync).".into());
    }
    let has_origin = git.run(vault, args!["remote", "get-url", REMOTE])?.ok;
    if has_origin {
        git.ok(vault, args!["remote", "set-url", REMOTE, url])?;
    } else {
        git.ok(vault, args!["remote", "add", REMOTE, url])?;
    }
    Ok(())
}

/// [`connect`], after the local-only history of the vault was moved into its new `.git`
/// (SYNC-072, SYNC-073). True: a history was moved. A failure of the move connects nothing and
/// leaves the vault without `.git` and the history where it was. Runs git for long: a job.
pub fn connect_moving(git: &Git, vault: &Path, url: &str, history_root: &Path, tree: &TreeLock) -> Result<bool, String> {
    check_url(url)?;
    let moved = movein::move_in(git, vault, history_root, tree, moveout::TREE_WAIT)?.is_some();
    if moved {
        // like a new repository: media go to LFS from the next commit on (SYNC-017)
        lfs::prepare_new(git, vault, lfs::Routes::Vault)?;
    }
    connect(git, vault, url)?;
    Ok(moved)
}

/// What a sync should write into commit messages and conflict copy names.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub commit_prefix: String,
    pub commit_suffix: String,
    /// This computer's name, for commit messages.
    pub host: String,
    /// Local time stamp for conflict copies, "YYYY-MM-DD HHMM".
    pub stamp: String,
    /// The holding window of the chat archive (CHAT-443): what it holds is not committed yet.
    pub holding: Option<holding::Holding>,
    /// The folders whose files may hold personal data (the folders of Shale's default ignore rules, SYNC-089): with a
    /// remote, a file in one of them that the person has not checked is not pushed (SYNC-092).
    pub private_folders: Vec<String>,
}

impl Options {
    /// The subject with the prefix and suffix, then the trailers (SYNC-006, SYNC-036).
    pub(crate) fn message(&self, body: &str, reason: history::Reason) -> String {
        format!("{}{body}{}\n\n{}", self.commit_prefix, self.commit_suffix, history::trailers(reason, &self.host, &[], None))
    }
}

/// What a sync did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Files in the local commit.
    pub committed: usize,
    /// Vault-relative files the sync changed in the working tree (merged in from the remote,
    /// conflict copies included).
    pub changed: Vec<PathBuf>,
    /// (file, conflict copy of the local version)
    pub conflicts: Vec<(PathBuf, PathBuf)>,
    /// There is a remote.
    pub remote: bool,
    /// The local branch is now on the remote.
    pub pushed: bool,
    /// Files that may hold personal data and wait for the person's check: the push did not happen (SYNC-092).
    pub blocked: Vec<guard::Finding>,
}

impl Report {
    /// One line for the user.
    pub fn summary(&self) -> String {
        let mut parts = vec![];
        if self.committed > 0 {
            parts.push(format!("{} file(s) committed", self.committed));
        }
        let incoming = self.changed.len() - self.conflicts.len();
        if incoming > 0 {
            parts.push(format!("{incoming} file(s) updated from the remote"));
        }
        if !self.conflicts.is_empty() {
            parts.push(format!("{} conflict copy/copies made", self.conflicts.len()));
        }
        if !self.remote {
            parts.push("no remote (local history only)".into());
        } else if !self.blocked.is_empty() {
            parts.push(guard::summary(&self.blocked));
        } else if self.pushed {
            parts.push("up to date with the remote".into());
        }
        if parts.is_empty() {
            "nothing to do".into()
        } else {
            parts.join(", ")
        }
    }
}

/// The lock on the vault's working tree. The sync holds it while git changes files; the window
/// holds it while it writes notes, so a save never lands inside a merge (SYNC-013). The guard
/// owns its handle, so a window function can keep it across `&mut self` calls.
#[derive(Clone, Default)]
pub struct TreeLock(Arc<(Mutex<bool>, Condvar)>);

/// Releases the lock when dropped, also when the holder panics.
pub struct TreeGuard(TreeLock);

impl TreeLock {
    fn state(&self) -> MutexGuard<'_, bool> {
        // the flag is only ever flipped, so a poisoned mutex still holds a true answer
        self.0 .0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The lock if it is free right now (the window never blocks on it).
    pub fn try_hold(&self) -> Option<TreeGuard> {
        let mut held = self.state();
        if *held {
            return None;
        }
        *held = true;
        Some(TreeGuard(self.clone()))
    }

    /// Wait for the lock for at most `limit`.
    pub fn hold_for(&self, limit: Duration) -> Option<TreeGuard> {
        let end = Instant::now() + limit;
        let mut held = self.state();
        while *held {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            held = self.0 .1.wait_timeout(held, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        *held = true;
        Some(TreeGuard(self.clone()))
    }

    /// Wait as long as it takes (the sync job, which has no window to keep alive).
    pub fn hold(&self) -> TreeGuard {
        loop {
            if let Some(g) = self.hold_for(Duration::from_secs(3600)) {
                return g;
            }
        }
    }
}

impl Drop for TreeGuard {
    fn drop(&mut self) {
        *self.0.state() = false;
        self.0 .0 .1.notify_all();
    }
}

/// Run one sync cycle (ADR-0008 §4). `tree` is held while files in the vault are changed,
/// so the app cannot save a note meanwhile.
pub fn sync(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock) -> Result<Report, String> {
    let _flow = tracing::info_span!("flow.git_sync", peer = "sync").entered();
    if !is_repo(vault) {
        return Err("The vault is not a git repository".into());
    }
    if !known::is_trusted(vault) {
        return Err("The vault's git repository is not trusted: nothing was synced (Settings → Sync asks about it)".into());
    }
    let inspect = tracing::info_span!("flow.git_sync.inspect", peer = "git").entered();
    let mut branch = ensure_idle(git, vault)?;
    let ident = identity(git, vault)?;
    // a purge of the synced history that was interrupted is rolled back first (CHAT-448)
    purge::recover(&history::Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: None })?;
    drop(inspect);
    let mut report = Report::default();

    // 0. media in LFS: set up, or stop before a media file lands in the history (SYNC-019); a block of an older Shale gets the pictures and PDFs (SYNC-098)
    tracing::info_span!("flow.git_sync.lfs_guard", peer = "git").in_scope(|| lfs::guard(git, vault).and_then(|()| if lfs::in_use(vault) { lfs::refresh_block(vault) } else { Ok(()) }))?;

    // 1. commit everything (SYNC-006)
    let commit_local = tracing::info_span!("flow.git_sync.commit_local", peer = "git").entered();
    let held = opts.holding.as_ref().map(|h| holding::held(vault, h)).unwrap_or_default();
    let mut add: Vec<OsString> = ["add", "-A", "--", ".", ":(exclude,glob)**/.shale-tmp-*", ":(exclude).shale/undo", ":(exclude).shale/personal-data.json", ":(exclude).shale/media-hashes.json"].iter().map(OsString::from).collect();
    add.extend(held.iter().map(|p| literal_exclude(p)));
    let add: Vec<&OsStr> = add.iter().map(OsString::as_os_str).collect();
    git.ok(vault, &add)?;
    // SYNC-092: with a remote, a file that may hold personal data and was not checked is not committed
    let has_remote = git.run(vault, args!["remote", "get-url", REMOTE])?.ok;
    if has_remote {
        let held_back = guard::findings(git, vault, &opts.private_folders, &guard::staged(git, vault)?, false);
        guard::hold_back(git, vault, &held_back)?;
        report.blocked = held_back;
    }
    let staged = git.ok(vault, args!["diff", "--cached", "--name-only", "-z"])?;
    report.committed = staged.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).count();
    if report.committed > 0 {
        let msg = opts.message(&format!("Sync from {}: {} file(s)", opts.host, report.committed), history::Reason::Sync);
        commit(git, vault, &ident, &["commit", "--quiet", "-m", &msg])?;
    }
    drop(commit_local);

    // 2. with a remote: fetch, merge, push (SYNC-007), a few times if the remote moves on
    if !has_remote {
        return Ok(report);
    }
    report.remote = true;
    let before = rev(git, vault, &format!("refs/remotes/{REMOTE}/{branch}"))?;
    for attempt in 0..3 {
        tracing::info_span!("flow.git_sync.fetch", peer = "remote").in_scope(|| git.ok(vault, args!["fetch", "--quiet", "--no-tags", REMOTE]))?;
        if attempt == 0 {
            branch = align_branch(git, vault, &branch)?;
        }
        let remote_ref = format!("refs/remotes/{REMOTE}/{branch}");
        let remote_tip = rev(git, vault, &remote_ref)?;
        let push_base = remote_tip.clone();
        if let Some(theirs) = remote_tip.as_ref().filter(|t| rev(git, vault, "HEAD").ok().flatten().as_ref() != Some(*t)) {
            // another device rewrote the history to remove deleted chat messages (CHAT-449)
            let repo = history::Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: None };
            tracing::info_span!("flow.git_sync.adopt", peer = "git").in_scope(|| purge::adopt(&repo, opts, tree, before.as_deref(), theirs))?;
        }
        let local = rev(git, vault, "HEAD")?;
        if let Some(theirs) = remote_tip {
            if local.as_deref() != Some(theirs.as_str()) {
                commit_clashes(git, vault, opts, &ident, &held, local.as_deref(), &theirs)?;
                let local = rev(git, vault, "HEAD")?;
                tracing::info_span!("flow.git_sync.integrate", peer = "git").in_scope(|| integrate(git, vault, opts, &ident, Heads { local: local.as_deref(), theirs: &theirs }, tree, &mut report))?;
                // another machine may have set LFS up (SYNC-019)
                tracing::info_span!("flow.git_sync.lfs_guard", peer = "git").in_scope(|| lfs::guard(git, vault))?;
            }
        }
        if rev(git, vault, "HEAD")?.is_none() {
            // an empty repository and an empty remote: nothing to push yet
            return Ok(report);
        }
        // SYNC-092: what the push would send, checked for personal data; the files already committed are found here
        let unpushed = guard::unpushed(git, vault, push_base.as_deref())?;
        for f in guard::findings(git, vault, &opts.private_folders, &unpushed, true) {
            if !report.blocked.iter().any(|b| b.path == f.path) {
                report.blocked.push(f);
            }
        }
        if !report.blocked.is_empty() {
            return Ok(report);
        }
        // SYNC-021: the files first, so the pointers never reach the remote without them
        if lfs::in_use(vault) {
            tracing::info_span!("flow.git_sync.lfs_push", peer = "remote").in_scope(|| lfs::push(git, vault, &branch))?;
        }
        let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
        // SYNC-012: never forced
        let push = tracing::info_span!("flow.git_sync.push", peer = "remote").in_scope(|| git.run(vault, args!["push", "--quiet", "--set-upstream", REMOTE, spec]))?;
        if push.ok {
            report.pushed = true;
            return Ok(report);
        }
        let rejected = ["rejected", "fetch first", "non-fast-forward"].iter().any(|w| push.stderr.contains(w));
        if !rejected || attempt == 2 {
            return Err(format!("git push: {}", push.stderr));
        }
    }
    Ok(report)
}

/// A held file (CHAT-443) that the remote changed too is committed now: a merge never overwrites an uncommitted file,
/// and the file must not be lost or turned into a conflict copy later. Nothing else of the holding window ends.
fn commit_clashes(git: &Git, vault: &Path, opts: &Options, ident: &[String], held: &[PathBuf], local: Option<&str>, theirs: &str) -> Result<(), String> {
    if held.is_empty() {
        return Ok(());
    }
    let changed = match local {
        Some(l) => git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", l, theirs])?,
        None => git.ok(vault, args!["ls-tree", "-r", "--name-only", "-z", theirs])?,
    };
    let names: Vec<String> = changed.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect();
    let clash: Vec<&PathBuf> = held.iter().filter(|p| names.contains(&crate::vault::rel_to_string(p))).collect();
    if clash.is_empty() {
        return Ok(());
    }
    let mut add: Vec<OsString> = ["add", "-A", "--"].iter().map(OsString::from).collect();
    add.extend(clash.iter().map(|p| OsString::from(format!(":(literal){}", crate::vault::rel_to_string(p)))));
    let add: Vec<&OsStr> = add.iter().map(OsString::as_os_str).collect();
    git.ok(vault, &add)?;
    let msg = opts.message(&format!("Sync from {}: {} held file(s) the remote changed too", opts.host, clash.len()), history::Reason::Sync);
    commit(git, vault, ident, &["commit", "--quiet", "-m", &msg])?;
    Ok(())
}

/// `:(exclude,literal)path`: the pathspec that leaves one file out of an add.
pub(crate) fn literal_exclude(rel: &Path) -> OsString {
    OsString::from(format!(":(exclude,literal){}", crate::vault::rel_to_string(rel)))
}

/// SYNC-005: never step into someone else's unfinished operation. The current branch's name.
fn ensure_idle(git: &Git, vault: &Path) -> Result<String, String> {
    for (marker, what) in [("MERGE_HEAD", "a merge"), ("rebase-merge", "a rebase"), ("rebase-apply", "a rebase"), ("CHERRY_PICK_HEAD", "a cherry-pick"), ("REVERT_HEAD", "a revert")] {
        let p = git.ok(vault, args!["rev-parse", "--git-path", marker])?.text();
        if vault.join(&p).exists() {
            return Err(format!("git is in the middle of {what}; finish or abort it in the vault first (sync paused)"));
        }
    }
    let head = git.run(vault, args!["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    if !head.ok {
        return Err("HEAD is detached; check out a branch in the vault first (sync paused)".into());
    }
    Ok(head.text())
}

/// `-c user.name=… -c user.email=…` when git has no identity configured.
pub(crate) fn identity(git: &Git, vault: &Path) -> Result<Vec<String>, String> {
    let name = git.run(vault, args!["config", "user.name"])?.text();
    let email = git.run(vault, args!["config", "user.email"])?.text();
    let mut out = vec![];
    if name.is_empty() {
        out.extend(["-c".into(), "user.name=Shale".into()]);
    }
    if email.is_empty() {
        out.extend(["-c".into(), "user.email=shale@localhost".into()]);
    }
    Ok(out)
}

/// The one commit of the move of the source folders into the addons folder (ADDON-023): every path of `paths` (the old places and the new
/// ones, vault-relative, data files included) that git tracks or may track is added and committed with the subject of the move, and nothing
/// else (other staged changes stay as they are). What the ignore rules keep out of git (the addons folder is one rule, ZAM-011) is not in it. Returns
/// the commit, None when the paths change nothing in git. The caller holds the tree lock; nothing is fetched or pushed.
pub fn commit_move(git: &Git, vault: &Path, opts: &Options, paths: &[PathBuf]) -> Result<Option<String>, String> {
    if !is_repo(vault) || !known::is_trusted(vault) {
        return Err("The vault is no trusted git repository".into());
    }
    ensure_idle(git, vault)?;
    let ident = identity(git, vault)?;
    let all_specs = |keep: &dyn Fn(&Path) -> bool| -> Vec<OsString> {
        paths.iter().filter(|p| !p.as_os_str().is_empty() && !p.starts_with(".shale") && keep(p)).map(|p| OsString::from(format!(":(literal){}", crate::vault::rel_to_string(p)))).collect()
    };
    // a path that is gone and that git never knew would make `git add` fail as a whole: only what is there or tracked is named
    let mut ls: Vec<OsString> = ["ls-files", "-z", "--"].iter().map(OsString::from).collect();
    ls.extend(all_specs(&|_| true));
    let ls: Vec<&OsStr> = ls.iter().map(OsString::as_os_str).collect();
    let tracked: Vec<String> = if ls.len() > 3 { git.ok(vault, &ls)?.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect() } else { vec![] };
    let specs = all_specs(&|p| vault.join(p).symlink_metadata().is_ok() || tracked.contains(&crate::vault::rel_to_string(p)));
    if specs.is_empty() {
        return Ok(None);
    }
    // an ignored path makes `git add` refuse that path; the others are added all the same
    let mut add: Vec<OsString> = ["add", "-A", "--ignore-errors", "--"].iter().map(OsString::from).collect();
    add.extend(specs.iter().cloned());
    let add: Vec<&OsStr> = add.iter().map(OsString::as_os_str).collect();
    git.run(vault, &add)?;
    let mut diff: Vec<OsString> = ["diff", "--cached", "--name-only", "-z", "--no-renames", "--"].iter().map(OsString::from).collect();
    diff.extend(specs.iter().cloned());
    let diff: Vec<&OsStr> = diff.iter().map(OsString::as_os_str).collect();
    let staged = git.ok(vault, &diff)?;
    let names: Vec<OsString> = staged.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| OsString::from(format!(":(literal){}", String::from_utf8_lossy(s)))).collect();
    if names.is_empty() {
        return Ok(None);
    }
    let msg = opts.message(crate::addons::migrate::COMMIT_SUBJECT, history::Reason::Move);
    let mut args: Vec<OsString> = ident.iter().map(OsString::from).collect();
    args.extend(["commit", "--quiet", "-m"].iter().map(OsString::from));
    args.push(OsString::from(msg));
    args.push(OsString::from("--"));
    args.extend(names);
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    git.ok(vault, &args)?;
    rev(git, vault, "HEAD")
}

fn commit(git: &Git, vault: &Path, ident: &[String], args: &[&str]) -> Result<Out, String> {
    let all: Vec<&OsStr> = ident.iter().map(OsStr::new).chain(args.iter().map(OsStr::new)).collect();
    git.ok(vault, &all)
}

/// The commit a ref points at, None if it does not exist (an unborn branch, a missing remote branch).
fn rev(git: &Git, vault: &Path, r: &str) -> Result<Option<String>, String> {
    let spec = format!("{r}^{{commit}}");
    let o = git.run(vault, args!["rev-parse", "--verify", "--quiet", spec])?;
    Ok(o.ok.then(|| o.text()))
}

/// A fresh repository connected to a remote whose branch has another name (`master` here,
/// `main` there): follow the remote's default branch instead of pushing a second branch.
fn align_branch(git: &Git, vault: &Path, branch: &str) -> Result<String, String> {
    if rev(git, vault, &format!("refs/remotes/{REMOTE}/{branch}"))?.is_some() {
        return Ok(branch.to_string());
    }
    let o = git.run(vault, args!["ls-remote", "--symref", REMOTE, "HEAD"])?;
    let theirs = o.text().lines().find_map(|l| l.strip_prefix("ref: refs/heads/").and_then(|r| r.split('\t').next()).map(str::to_string));
    let Some(theirs) = theirs.filter(|t| t != branch) else { return Ok(branch.to_string()) };
    if rev(git, vault, &format!("refs/remotes/{REMOTE}/{theirs}"))?.is_none() || rev(git, vault, &format!("refs/heads/{theirs}"))?.is_some() {
        return Ok(branch.to_string());
    }
    if rev(git, vault, "HEAD")?.is_none() {
        git.ok(vault, args!["symbolic-ref", "HEAD", format!("refs/heads/{theirs}")])?;
    } else {
        git.ok(vault, args!["branch", "-m", branch, &theirs])?;
    }
    Ok(theirs)
}

/// The two sides of an integration: our commit (None: no commits yet) and the remote's.
#[derive(Clone, Copy)]
struct Heads<'a> {
    local: Option<&'a str>,
    theirs: &'a str,
}

/// Bring the remote commit `theirs` into HEAD: fast-forward or merge, conflicts as copies.
fn integrate(git: &Git, vault: &Path, opts: &Options, ident: &[String], heads: Heads, tree: &TreeLock, report: &mut Report) -> Result<(), String> {
    let Heads { local, theirs } = heads;
    if let Some(l) = local {
        if git.run(vault, args!["merge-base", "--is-ancestor", theirs, l])?.ok {
            return Ok(()); // the remote is behind: just push
        }
    }
    let _tree = tree.hold();
    let fast = match local {
        None => true,
        Some(l) => git.run(vault, args!["merge-base", "--is-ancestor", l, theirs])?.ok,
    };
    if fast {
        tracing::info_span!("flow.git_sync.fast_forward", peer = "git").in_scope(|| git.ok(vault, args!["merge", "--ff-only", "--quiet", theirs]))?;
    } else {
        let msg = opts.message(&format!("Sync from {}: merge", opts.host), history::Reason::Merge);
        let all: Vec<&OsStr> = ident.iter().map(OsStr::new).chain(["merge", "--no-ff", "--no-edit", "--quiet", "--allow-unrelated-histories", "-m", msg.as_str(), theirs].into_iter().map(OsStr::new)).collect();
        let m = tracing::info_span!("flow.git_sync.merge", peer = "git").in_scope(|| git.run(vault, &all))?;
        if !m.ok {
            let in_merge = vault.join(git.ok(vault, args!["rev-parse", "--git-path", "MERGE_HEAD"])?.text()).exists();
            if !in_merge {
                // refused before touching anything (e.g. a changed file it would overwrite)
                return Err(format!("git merge: {}", m.stderr));
            }
            if let Err(e) = tracing::info_span!("flow.git_sync.resolve", peer = "git").in_scope(|| resolve(git, vault, opts, ident, report)) {
                let _ = git.run(vault, args!["merge", "--abort"]);
                return Err(format!("{e} (the merge was undone; local changes are in the last commit)"));
            }
        }
    }
    let new = rev(git, vault, "HEAD")?.ok_or("HEAD vanished after merging")?;
    let changed = match local {
        Some(l) => git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", l, &new])?,
        None => git.ok(vault, args!["ls-tree", "-r", "--name-only", "-z", &new])?,
    };
    report.changed = changed.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| PathBuf::from(String::from_utf8_lossy(s).into_owned())).collect();
    Ok(())
}

/// Resolve every conflicted path without markers (SYNC-008…SYNC-010) and commit the merge.
fn resolve(git: &Git, vault: &Path, opts: &Options, ident: &[String], report: &mut Report) -> Result<(), String> {
    // path → stage → (mode, blob)
    let mut unmerged: BTreeMap<String, BTreeMap<u8, (String, String)>> = BTreeMap::new();
    let ls = git.ok(vault, args!["ls-files", "--unmerged", "-z"])?;
    for entry in ls.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let entry = String::from_utf8_lossy(entry);
        let (meta, path) = entry.split_once('\t').ok_or("unexpected git ls-files output")?;
        let mut it = meta.split(' ');
        let (mode, blob, stage) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next().unwrap_or(""));
        let stage: u8 = stage.parse().map_err(|_| "unexpected git ls-files output")?;
        unmerged.entry(path.to_string()).or_default().insert(stage, (mode.to_string(), blob.to_string()));
    }
    if unmerged.is_empty() {
        return Err("git merge failed without conflicts".into());
    }
    let mut taken: Vec<PathBuf> = vec![];
    let mut add: Vec<String> = vec![];
    for (path, stages) in &unmerged {
        if stages.values().any(|(mode, _)| !mode.starts_with("100")) {
            return Err(format!("“{path}” is a link or submodule in conflict; resolve it with git"));
        }
        let blob = |s: u8| -> Result<Option<Vec<u8>>, String> {
            match stages.get(&s) {
                Some((_, b)) => Ok(Some(git.ok(vault, args!["cat-file", "blob", b])?.stdout)),
                None => Ok(None),
            }
        };
        let (ours, theirs) = (blob(2)?, blob(3)?);
        // a link in the way (also in a folder of the path) is never written through (SEC-047)
        let abs = crate::vault::write_path(vault, &vault.join(path)).map_err(|e| e.to_string())?;
        match (ours, theirs) {
            (Some(o), Some(t)) => {
                if path == STATE_PATH {
                    crate::fsutil::write_atomic_in(vault, &abs, &o).map_err(|e| e.to_string())?;
                } else {
                    // a pointer whose file this repository holds is written as the file, so a
                    // copy of an LFS file is playable and goes back into LFS (SYNC-022)
                    crate::fsutil::write_atomic_in(vault, &abs, &lfs::expand(git, vault, t.clone())).map_err(|e| e.to_string())?;
                    if o != t {
                        let copy = conflict_name(Path::new(path), &opts.stamp, |p| std::fs::symlink_metadata(vault.join(p)).is_ok() || taken.iter().any(|x| x == p));
                        let copy_abs = crate::vault::write_path(vault, &vault.join(&copy)).map_err(|e| e.to_string())?;
                        crate::fsutil::write_atomic_in(vault, &copy_abs, &lfs::expand(git, vault, o)).map_err(|e| e.to_string())?;
                        add.push(copy.to_string_lossy().into_owned());
                        report.conflicts.push((PathBuf::from(path), copy.clone()));
                        taken.push(copy);
                    }
                }
            }
            // one side deleted it, the other changed it: keep the changed version
            (Some(c), None) | (None, Some(c)) => crate::fsutil::write_atomic_in(vault, &abs, &c).map_err(|e| e.to_string())?,
            // both deleted (renamed apart): nothing to keep at this path
            (None, None) => {
                git.ok(vault, args!["rm", "--quiet", "--cached", "--ignore-unmatch", "--", format!(":(literal){path}")])?;
                continue;
            }
        }
        add.push(path.clone());
    }
    let specs: Vec<String> = add.iter().map(|p| format!(":(literal){p}")).collect();
    let mut a: Vec<&OsStr> = vec![OsStr::new("add"), OsStr::new("--")];
    a.extend(specs.iter().map(OsStr::new));
    git.ok(vault, &a)?;
    let n = report.conflicts.len();
    let msg = opts.message(&format!("Sync from {}: merge, {n} conflict copy/copies", opts.host), history::Reason::Merge);
    commit(git, vault, ident, &["commit", "--quiet", "-m", &msg])?;
    Ok(())
}

/// `dir/Name (conflict 2026-11-14 1530).md`; `.excalidraw.md` stays whole; a taken name gets
/// a number (`… 1530 2).md`).
pub fn conflict_name(path: &Path, stamp: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    numbered_name(path, &format!("conflict {stamp}"), taken)
}

/// `dir/Name (label).md`, then `Name (label 2).md` while the name is taken.
pub(crate) fn numbered_name(path: &Path, label: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (stem, ext) = if name.to_ascii_lowercase().ends_with(".excalidraw.md") {
        let i = name.len() - ".excalidraw.md".len();
        (name[..i].to_string(), name[i..].to_string())
    } else {
        match name.rfind('.') {
            Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
            _ => (name.clone(), String::new()),
        }
    };
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut n = 1;
    loop {
        let num = if n == 1 { String::new() } else { format!(" {n}") };
        let p = dir.join(format!("{stem} ({label}{num}){ext}"));
        if !taken(&p) {
            return p;
        }
        n += 1;
    }
}

/// "YYYY-MM-DD HHMM" in local time, for conflict copies.
pub fn stamp_now() -> String {
    let (days, sod) = crate::time::utc_to_local(crate::time::now());
    let (y, m, d) = crate::time::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}{:02}", sod / 3600, sod % 3600 / 60)
}

/// This computer's name, for commit messages.
pub fn host_name() -> String {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        // SAFETY: the buffer is valid for its length; gethostname writes at most that much.
        if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0 {
            let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
            let h = String::from_utf8_lossy(&buf[..end]).trim().to_string();
            if !h.is_empty() {
                return h;
            }
        }
    }
    // Windows keeps the computer's name in the environment of every program
    #[cfg(windows)]
    if let Ok(h) = std::env::var("COMPUTERNAME") {
        let h = h.trim().to_string();
        if !h.is_empty() {
            return h;
        }
    }
    "this computer".into()
}

pub mod askpass_channel;
mod confine;
pub mod credentials;
pub mod detect;
pub mod guard;
pub mod history;
pub mod holding;
pub mod ignore;
pub mod install;
pub mod install_ui;
pub mod known;
pub mod lfs;
pub mod managed;
pub mod movein;
pub mod moveout;
pub mod purge;
pub mod scan;
pub mod sources;
pub mod status;
pub mod wizard;

/// Marks a `Git` whose `git lfs …` calls fail (see `hide_lfs`).
#[cfg(test)]
const NO_LFS: &str = "SHALE_TEST_NO_GIT_LFS";

/// Tests: make `git` wait. Its program becomes a script that waits until the returned gate file
/// exists and then runs the real program, so a job that calls git runs (and is listed as a task)
/// as long as the test wants; the test creates the file to let it go on.
#[cfg(all(test, unix))]
pub(crate) fn hold_git(git: &mut Git, dir: &Path) -> PathBuf {
    let gate = dir.join("git-gate");
    let script = dir.join("gated-git");
    crate::test_exec::write_script(&script, &format!("#!/bin/sh\nwhile [ ! -e '{}' ]; do sleep 0.02; done\nexec '{}' \"$@\"\n", gate.display(), git.program.display()));
    git.program = script;
    gate
}

/// Makes a test's git find no git-lfs, also on a computer that has one: `git lfs …` calls fail
/// (on Windows, Git for Windows ships git-lfs in its own folder, which no PATH entry can shadow),
/// and a `git-lfs` that fails comes first on the PATH for the filters git starts itself. (An alias
/// cannot hide it: git runs an installed `git-lfs` program and ignores an alias of the same name.)
#[cfg(test)]
pub fn hide_lfs(git: &mut Git) {
    git.env.push((NO_LFS.into(), "1".into()));
    static PATH: std::sync::OnceLock<OsString> = std::sync::OnceLock::new();
    let path = PATH.get_or_init(|| {
        // a process-wide static: the folder must outlive any guard, and goes when the process ends
        let dir = test_dir::TestDir::for_process("no-git-lfs");
        let stub = dir.join("git-lfs");
        crate::test_exec::write_script(&stub, "#!/bin/sh\nexit 1\n");
        let rest = std::env::var_os("PATH").unwrap_or_default();
        std::env::join_paths(std::iter::once(dir).chain(std::env::split_paths(&rest))).unwrap()
    });
    git.env.push(("PATH".into(), path.clone()));
}

// the fake programs are shell scripts: these run on Unix
#[cfg(test)]
pub(crate) mod askpass_channel_tests;
#[cfg(test)]
mod credentials_tests;
#[cfg(test)]
mod decisions_tests;
#[cfg(test)]
mod detect_tests;
#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod holding_tests;
#[cfg(test)]
mod ignore_tests;
#[cfg(all(test, unix))]
mod install_tests;
#[cfg(all(test, unix))]
mod install_ui_tests;
#[cfg(test)]
mod known_tests;
#[cfg(test)]
mod managed_tests;
#[cfg(test)]
mod movein_tests;
#[cfg(test)]
mod moveout_tests;
#[cfg(test)]
mod purge_tests;
#[cfg(test)]
mod scan_tests;
#[cfg(test)]
mod sources_tests;
#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
mod trust_tests;
