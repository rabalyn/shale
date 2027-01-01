//! The core git service of Shale (ADR-0008, ADR-0056 decision b, EXT-070): running the system `git` with argument lists
//! (never a shell), confined, with the local repository around it: the file history, the ignore rules and the personal-data
//! guard, LFS, credentials, trust, install and detect, and the history purge. The remote sync cycle (commit, fetch, merge,
//! conflict copies, push) and the wizard are the git sync add-on's (`crate::gitsync`, EXT-071); the core never names it.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::sandbox::Policy;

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

impl GitCommand {
    /// Whether Shale's askpass gave this run a secret (SEC-122).
    fn answered(&self) -> bool {
        self._lease.as_ref().is_some_and(askpass_channel::Lease::answered)
    }

    /// The run was started as process `id`: only its own processes may ask for a login (SEC-122).
    fn belongs_to(&self, id: u32) {
        #[cfg(windows)]
        let job = self.cmd.get_envs().find(|(k, _)| *k == crate::program::BROKER_RUN_VAR).and_then(|(_, v)| Some(v?.to_str()?.to_string()));
        #[cfg(not(windows))]
        let job = None;
        if let Some(lease) = &self._lease {
            lease.belongs_to(id, job);
        }
    }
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

/// How a remote call reaches its server: the socket of its connection broker, and whether the server is spoken to over ssh.
struct Brokered {
    socket: PathBuf,
    ssh: bool,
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

/// Why a remote call over ssh does not run on Windows (SEC-067, #1257): Git's ssh is an msys program, which an AppContainer cannot start,
/// so it cannot reach the connection broker there.
pub const SSH_WINDOWS: &str = "git over ssh has no network on Windows yet: Git's ssh cannot run in Shale's sandbox there, so use an https address of the remote (#1257)";

impl Git {
    /// `git -C <dir> args…` with stdin closed, no prompts and no inherited repository variables.
    pub(crate) fn command(&self, dir: &Path, args: &[&OsStr]) -> GitCommand {
        self.prepare(dir, args).0
    }

    /// [`Git::command`], and when the call is refused for a reason the person can act on (the repository's settings changed
    /// since it was trusted, or it names a program git would start), that reason in words (SEC-084, SEC-085).
    fn prepare(&self, dir: &Path, args: &[&OsStr]) -> (GitCommand, Option<String>) {
        // SEC-060: git, and whatever a repository's own configuration makes it start, runs inside a sandbox; a call that needs the network
        // has none and goes through the connection broker of its run (SEC-071)
        let plan = confine::plan(self, dir, args);
        let offline = || crate::program::confined(&self.program, &Policy { network: false, ports: vec![], unix_sockets: vec![], ..plan.policy.clone() });
        // SEC-061: a start that the sandbox refuses is an error with its reason, so no caller takes it for git's own "no"
        if let Some(why) = crate::sandbox::refused_start(self.program.as_os_str(), &plan.policy) {
            return self.refused(offline(), Some(format!("git was not started: {why}")));
        }
        let vetted = match vet(dir, args) {
            Err(denial) => {
                // SEC-029: nothing runs in a repository that is not trusted; git is pointed at a
                // folder that is none, and fails
                let why = match denial {
                    Denial::Reason(why) => Some(why),
                    Denial::Untrusted => None,
                };
                return self.refused(offline(), why);
            }
            Ok(v) => v,
        };
        let (mut c, net) = match self.start(&plan) {
            Ok(started) => started,
            Err(why) => return self.refused(offline(), Some(why)),
        };
        let mut pins = self.pins(&vetted);
        let mut ssh_env = None;
        if let Some(net) = &net {
            match self.through(&mut c, net, &mut pins) {
                Ok(command) => ssh_env = command,
                Err(why) => return self.refused(c, Some(why)),
            }
        }
        c.args(hardening(args.first().is_some_and(|a| *a == "lfs") && args.get(1).is_some_and(|a| *a == "install"), &pins));
        // SYNC-142: git is told what the disk of the vault does with names that differ only in case, whatever the repository's own configuration says
        c.args(same_name::core_ignorecase(dir));
        c.arg("-C").arg(dir);
        // hidden git-lfs (tests): `git lfs …` becomes an unknown git command, which fails everywhere
        #[cfg(test)]
        if args.first().is_some_and(|a| *a == "lfs") && self.env.iter().any(|(k, _)| k == NO_LFS) {
            c.arg("lfs-is-hidden-by-the-test");
            return (GitCommand { cmd: self.finish_command(c), _lease: None }, None);
        }
        c.args(args);
        let mut run = self.leased(self.finish_command(c));
        // `GIT_SSH_COMMAND` of the person's environment beats `core.sshCommand`: the run's own, with the relay, beats it again
        if let Some(command) = ssh_env {
            run.cmd.env("GIT_SSH_COMMAND", command);
        }
        (run, None)
    }

    /// Send `c` through the endpoint of its broker; for ssh the ssh command with the relay, which goes into the pins and is given back.
    fn through(&self, c: &mut Command, net: &Brokered, pins: &mut Pins) -> Result<Option<String>, String> {
        if !net.ssh {
            crate::sandbox::policies::git::through_broker(c, &net.socket);
            return Ok(None);
        }
        let command = self.relay_command(pins, &net.socket)?;
        pins.ssh_command = Some(command.clone());
        Ok(Some(command))
    }

    /// `git args…` in the repository `repo` of a transfer (SEC-121), which Shale made a moment ago: it has nothing to vet.
    fn start_transfer(&self, repo: &Path, args: &[&OsStr], plan: &confine::Plan, mut pins: Pins, lease: Option<askpass_channel::Lease>) -> Result<GitCommand, String> {
        if let Some(why) = crate::sandbox::refused_start(self.program.as_os_str(), &plan.policy) {
            return Err(format!("git was not started: {why}"));
        }
        let (mut c, net) = self.start(plan)?;
        let ssh_env = net.as_ref().map_or(Ok(None), |net| self.through(&mut c, net, &mut pins))?;
        c.args(hardening(false, &pins));
        // by a relative path: git makes the folders of a new position from the first part of its path on, and the container of Windows may not
        // look at the folders above this one
        c.arg("--git-dir=.").args(args);
        c.current_dir(repo);
        let mut run = GitCommand { cmd: self.finish_command(c), _lease: None };
        if let Some(lease) = lease {
            run.cmd.envs(lease.env());
            run._lease = Some(lease);
        }
        if let Some(command) = ssh_env {
            run.cmd.env("GIT_SSH_COMMAND", command);
        }
        Ok(run)
    }

    /// `c` made to fail like a call in a folder that is no repository, with the reason (if any) for the person; no git command of it runs.
    fn refused(&self, mut c: Command, why: Option<String>) -> (GitCommand, Option<String>) {
        c.arg("--git-dir").arg(no_hooks_dir().join("not-a-repository")).args(["rev-parse", "--git-dir"]);
        (GitCommand { cmd: self.finish_command(c), _lease: None }, why)
    }

    /// The command of a call under `plan`: a call with no network as it is, a remote call without a network and with the endpoint of its
    /// connection broker (SEC-071, fail closed: a git too old to use it, an address that is not understood and a broker that does not
    /// start are errors with the reason and git does not run). `git lfs` never has a network: Shale moves LFS files itself (SEC-105). On
    /// Windows a remote call over ssh has no network: Git's ssh cannot run in the AppContainer (#1257), and the error says so (SEC-067).
    fn start(&self, plan: &confine::Plan) -> Result<(Command, Option<Brokered>), String> {
        self.start_as(&self.program, plan)
    }

    /// [`Git::start`] for `program`: git, or the ssh that asks a server for its LFS address.
    fn start_as(&self, program: &Path, plan: &confine::Plan) -> Result<(Command, Option<Brokered>), String> {
        if !plan.policy.network {
            return Ok((crate::program::confined(program, &plan.policy), None));
        }
        let server = plan.server.as_ref().ok_or("the address of the remote is not one Shale connects to (a folder, git:// or not understood), so git does not use the network")?;
        if server.ssh && cfg!(windows) {
            return Err(SSH_WINDOWS.to_string());
        }
        self.broker_version_ok()?;
        let mut link = crate::program::Link::new("git", crate::grant::Grant::new().own(&server.host, &[server.port]));
        link.proxy = crate::sandbox::curl::proxy_link(&|n| std::env::var(n).ok(), true, &server.host);
        // ssh runs Shale's own program as its `ProxyCommand` (`--relay`, SEC-076): the folder it is in is readable and executable
        let mut policy = plan.policy.clone();
        if server.ssh {
            policy.read.extend(std::env::current_exe().iter().flat_map(|exe| crate::sandbox::policies::install_dirs(exe)));
        }
        let (c, endpoint) = crate::program::confined_net(program, &policy, &link)?;
        Ok((c, Some(Brokered { socket: endpoint, ssh: server.ssh })))
    }

    /// Whether this git keeps the path of `http.proxy=socks5h://localhost/<socket>` (SEC-071): asked once per program.
    fn broker_version_ok(&self) -> Result<(), String> {
        static CHECKED: Mutex<Vec<(PathBuf, Result<(), String>)>> = Mutex::new(Vec::new());
        if let Some((_, known)) = CHECKED.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(p, _)| *p == self.program) {
            return known.clone();
        }
        let checked = self.version().ok_or_else(|| format!("git could not be run ({})", self.program.display())).and_then(|text| crate::sandbox::policies::git::check_version_text(&text));
        CHECKED.lock().unwrap_or_else(PoisonError::into_inner).push((self.program.clone(), checked.clone()));
        checked
    }

    /// The ssh command of a run through the broker at `socket` (SEC-076): the one git would use, with the relay as `ProxyCommand`.
    fn relay_command(&self, pins: &Pins, socket: &Path) -> Result<String, String> {
        let base = self.ssh_base(pins);
        let exe = std::env::current_exe().map_err(|e| format!("Shale's own program is not found, so ssh cannot reach the connection broker ({e})"))?;
        crate::sandbox::policies::git::relay_ssh_command(&base, &exe, socket).ok_or_else(|| "the path of Shale's program or of the broker's socket has a character that cannot be put into an ssh command line".to_string())
    }

    /// The ssh command git would use: `GIT_SSH_COMMAND`, `core.sshCommand`, `GIT_SSH`, else `ssh`.
    fn ssh_base(&self, pins: &Pins) -> String {
        self.env_value("GIT_SSH_COMMAND")
            .map(|c| c.to_string_lossy().into_owned())
            .or_else(|| pins.ssh_command.clone())
            .or_else(|| self.env_value("GIT_SSH").map(|p| format!("\"{}\"", p.to_string_lossy())))
            .unwrap_or_else(|| "ssh".to_string())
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

    /// Run like every git of Shale, for a command that a person can stop: a request to stop kills git between two looks.
    /// `None`: it was stopped.
    pub(crate) fn run_until(&self, dir: &Path, args: &[&OsStr], cancel: &crate::busy::Cancel) -> Result<Option<Out>, String> {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        // the command stays until the child has ended: it holds the right of this run to ask for a token (SEC-054)
        let (mut command, refused) = self.prepare(dir, args);
        if let Some(why) = refused {
            return Err(why);
        }
        let child = crate::program::spawn(&mut command).map_err(|e| format!("git could not be started ({}): {e}", self.program.display()))?;
        wait_until(child, cancel)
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
        let o: Output = crate::program::spawn(&mut cmd).and_then(std::process::Child::wait_with_output).map_err(|e| format!("git could not be started ({}): {e}", self.program.display()))?;
        if (makes || rewrites) && o.status.success() {
            known::trust(dir).map_err(|e| e.to_string())?;
        }
        if !o.status.success() {
            if let Some(why) = out_of_reach(dir, &String::from_utf8_lossy(&o.stderr)) {
                return Err(why);
            }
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
        let mut c = self.finish_command(c);
        crate::sandbox::policies::git::quiet_probe(&mut c);
        let o = c.output().ok()?;
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    }
}

/// The end of `child`, a git, which a request to stop kills between two looks. `None`: it was stopped.
fn wait_until(mut child: std::process::Child, cancel: &crate::busy::Cancel) -> Result<Option<Out>, String> {
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as _));
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if cancel.is_cancelled() => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = (out.join(), err.join());
                return Ok(None);
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(e) => return Err(format!("git could not be waited for: {e}")),
        }
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = hide_passwords(String::from_utf8_lossy(&err.join().unwrap_or_default()).trim());
    Ok(Some(Out { ok: status.success(), stdout, stderr }))
}

/// SYNC-253: what to say when git, in its sandbox, could not read a file outside the vault that the vault's own `.git/config`
/// includes; None for any other failure.
fn include_out_of_reach(dir: &Path, stderr: &str) -> Option<String> {
    let refused: Vec<PathBuf> = stderr.lines().filter_map(|l| l.split_once("unable to access '")?.1.rsplit_once("':").map(|(file, _)| dir.join(file))).collect();
    let file = (!refused.is_empty() && uses_repo(dir)).then(|| known::included_outside(dir, &refused)).flatten()?;
    Some(format!("Shale cannot use this vault's git repository: its own .git/config includes {}, which lies outside the vault, and git runs in a sandbox that does not reach there. Put that include into your own git configuration, or the file into the vault.", file.display()))
}

/// SYNC-203: what to say when git, in its sandbox, does not find the repository of a trusted vault because `.git` leads out of
/// the vault, or a file that its settings include (SYNC-253); None for any other failure.
fn out_of_reach(dir: &Path, stderr: &str) -> Option<String> {
    if let Some(why) = include_out_of_reach(dir, stderr) {
        return Some(why);
    }
    let lost = ["gitfile does not point to a valid repository", "not a git repository"].iter().any(|w| stderr.contains(w));
    let folder = (lost && uses_repo(dir)).then(|| known::leads_outside(dir)).flatten()?;
    Some(format!("Shale cannot use this vault's git repository: its .git leads to {}, outside the vault (a linked worktree or a submodule), and git runs in a sandbox that does not reach there. Sync and history need a vault with its own .git folder, for example a clone of the repository.", folder.display()))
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
        // made once and kept: a file that is there already is as good (it only has to be a plain file), so nothing is rewritten at every start
        let _ = crate::fsutil::create_new(&file, b"core.hooksPath of every git call of Shale points below this file\n");
        file.join("hooks")
    })
}

/// What a run pins on its command line besides the fixed settings (SEC-083).
#[derive(Clone)]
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
            return Err(Denial::Reason("The settings of this vault's git repository changed since you trusted it, so git was not started. Open the vault again or use Settings → Add-ons → Sync to look at it and decide again.".into()));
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

/// A user name in a web address that is a secret token (`https://ghp_…@github.com/…`), or any word of a text (the forge composer, FRG-016): the usual
/// prefixes of the big hosts, or a long run of letters and digits (SEC-031).
pub fn looks_like_token(user: &str) -> bool {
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
    /// The texts that Shale's own reading of a note failed on (DATA-034): the purge of a rewrite taken in from another device does not write a note that holds one (CHAT-578).
    pub failed: crate::vault::FailedTexts,
}

impl Options {
    /// The subject with the prefix and suffix, then the trailers (SYNC-006, SYNC-036).
    pub(crate) fn message(&self, body: &str, reason: history::Reason) -> String {
        format!("{}{body}{}\n\n{}", self.commit_prefix, self.commit_suffix, history::trailers(reason, &self.host, &[], None))
    }
}

/// `:(exclude,literal)path`: the pathspec that leaves one file out of an add.
/// Whether git tracks something at or below `rel` (a vault-relative folder): `git ls-files -z -- :(literal)rel`. A failed call counts as tracked.
pub(crate) fn tracks_below(git: &Git, vault: &Path, rel: &Path) -> bool {
    let spec = names::literal(rel);
    match git.run(vault, &[OsStr::new("ls-files"), OsStr::new("-z"), OsStr::new("--"), spec.as_os_str()]) {
        Ok(o) => !o.ok || !o.stdout.is_empty(),
        Err(_) => true,
    }
}

/// The pathspecs of `git add -A --` for the whole vault without what belongs to one device only: the undo histories, what the
/// personal-data check remembers, the private part of the session state (SYNC-235) and the caches. These files hold paths of notes, people's names among them (SYNC-006, PPL-008).
/// (the `*` of the person colours: also a copy that the sweep makes of a save that a crash interrupted, `person-colours (conflict …).json`)
pub(crate) const WHOLE_VAULT: &[&str] = &[
    ".",
    ":(exclude).shale/undo",
    ":(exclude).shale/personal-data.json",
    ":(exclude).shale/personal-scan.json",
    ":(exclude).shale/media-hashes.json",
    ":(exclude).shale/person-colours*",
    ":(exclude).shale/groups-seen*",
    ":(exclude).shale/state-private*",
];

/// The pathspecs of `git add` that leave out the hidden names of `shale-fsio` (`shale_fsio::HIDDEN_GLOBS`, DATA-021).
pub(crate) fn temp_excludes() -> Vec<String> {
    shale_fsio::HIDDEN_GLOBS.iter().map(|g| format!(":(exclude,glob)**/{g}")).collect()
}

/// Before a commit takes the whole tree: a file or folder that an interrupted rename left under a hidden `.shale-case-*` name is given its
/// name back. Without that it would be left out of the commit like any hidden name and look deleted to the sync, which would pass the
/// deletion on to the other devices (DATA-021). A rename that may be running right now (the name is too young) stops the sync with an error;
/// the next cycle finds it settled. It gives names back, so it is a write in the vault: the caller holds the lock on the vault's files and says so with
/// `tree` (SYNC-146).
/// True when it renamed a file back or made a copy of one (PERF-086).
pub(crate) fn settle_hidden_names(tree: &TreeGuard, vault: &Path, tracked: &dyn Fn(&Path) -> bool) -> Result<bool, String> {
    tree.covers(vault).map_err(|e| e.to_string())?;
    let s = crate::vault::settle_hidden(tree, vault, std::time::SystemTime::now());
    let wrote = s.renames > 0 || !s.told.is_empty();
    crate::device_local::tell(s.told);
    // a folder that cannot be read (the `lost+found` of a disk that holds only the vault) hides nothing git knows; one with tracked files below it
    // may hold a note under a hidden name, and the sync stops. The check of git counts an error as tracked.
    for dir in &s.unreadable {
        let rel = dir.strip_prefix(vault).unwrap_or(dir);
        if rel.as_os_str().is_empty() || tracked(rel) {
            return Err(format!("The folder “{}” of the vault cannot be read and git tracks files in it; the sync stops, or it would see a note in it as deleted", dir.display()));
        }
        crate::device_local::tell_once(format!("The folder “{}” cannot be read. Git tracks nothing in it, so the sync goes on without it.", dir.display()));
    }
    if let Some(first) = s.stuck.first() {
        return Err(format!("“{}” is left under a hidden name or cannot be read and could not be given back ({} in all); the sync stops, or it would see a note as deleted", first.display(), s.stuck.len()));
    }
    if s.young {
        return Err("a file of the vault is being renamed or was left half renamed a moment ago; the sync waits for the next cycle".into());
    }
    Ok(wrote)
}

pub(crate) fn literal_exclude(rel: &Path) -> OsString {
    names::exclude_literal(rel)
}

/// The notes of a merge (or fast-forward) and of a rebase (or reset) of the sync that is going, in the git folder (SYNC-124, SYNC-200).
pub(crate) const MERGE_NOTE: &str = "shale-merge.json";
pub(crate) const REBASE_NOTE: &str = "shale-rebase.json";

/// SYNC-005: never step into someone else's unfinished operation. The current branch's name.
pub(crate) fn ensure_idle(git: &Git, vault: &Path) -> Result<String, String> {
    for (marker, what) in [("MERGE_HEAD", "a merge"), ("rebase-merge", "a rebase"), ("rebase-apply", "a rebase"), ("CHERRY_PICK_HEAD", "a cherry-pick"), ("REVERT_HEAD", "a revert")] {
        let p = git.ok(vault, args!["rev-parse", "--git-path", marker])?.text();
        if vault.join(&p).exists() {
            return Err(format!("git is in the middle of {what}; finish or abort it in the vault first (sync paused)"));
        }
    }
    // SYNC-124: a lock file of git that no program holds any more (it is old) stops every commit: said with its reason, never deleted
    let lock = vault.join(git.ok(vault, args!["rev-parse", "--git-path", "index.lock"])?.text());
    if let Ok(age) = std::fs::metadata(&lock).and_then(|m| m.modified()).map(|t| t.elapsed().unwrap_or_default()) {
        if age > Duration::from_secs(600) {
            return Err(format!("git's lock file {} is left over from a git program that ended; if no git program runs, delete it (sync paused)", lock.display()));
        }
    }
    // SYNC-200: a pull, a rebase or a reset of the sync that did not finish is put right first: until then a file may be missing that a commit would record as deleted
    for note in [MERGE_NOTE, REBASE_NOTE] {
        if vault.join(git.ok(vault, args!["rev-parse", "--git-path", note])?.text()).exists() {
            return Err("a pull of the sync did not finish; the next sync puts the files right first, nothing is committed until then (sync paused)".into());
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
pub fn commit_move(tree: &TreeGuard, git: &Git, vault: &Path, opts: &Options, paths: &[PathBuf]) -> Result<Option<String>, String> {
    if !is_repo(vault) || !known::is_trusted(vault) {
        return Err("The vault is no trusted git repository".into());
    }
    ensure_idle(git, vault)?;
    let ident = identity(git, vault)?;
    settle_hidden_names(tree, vault, &|rel| tracks_below(git, vault, rel))?;
    // SYNC-143: the names of a pair that this disk takes as one are never committed (the one file would be committed under both)
    let pair_names = same_name::head_pair_names(git, vault)?;
    let all_specs = |keep: &dyn Fn(&Path) -> bool| -> Vec<OsString> {
        paths.iter().filter(|p| !p.as_os_str().is_empty() && !p.starts_with(".shale") && !p.components().any(|c| shale_fsio::is_hidden_name(&c.as_os_str().to_string_lossy())) && keep(p)).map(|p| names::literal(p)).collect()
    };
    // a path that is gone and that git never knew would make `git add` fail as a whole: only what is there or tracked is named
    let mut ls: Vec<OsString> = ["ls-files", "-z", "--"].iter().map(OsString::from).collect();
    ls.extend(all_specs(&|_| true));
    let ls: Vec<&OsStr> = ls.iter().map(OsString::as_os_str).collect();
    // (the names git lists are bytes and stay paths, #1475: a file whose name is not UTF-8 is added and committed under exactly its name)
    let tracked: Vec<PathBuf> = if ls.len() > 3 { names::paths(&git.ok(vault, &ls)?.stdout)? } else { vec![] };
    let specs = all_specs(&|p| vault.join(p).symlink_metadata().is_ok() || tracked.iter().any(|t| t == p));
    if specs.is_empty() {
        return Ok(None);
    }
    staged::keep(tree, git, vault, &[&specs])?;
    // an ignored path makes `git add` refuse that path; the others are added all the same
    let mut add: Vec<OsString> = ["add", "-A", "--ignore-errors", "--"].iter().map(OsString::from).collect();
    add.extend(specs.iter().cloned());
    let add: Vec<&OsStr> = add.iter().map(OsString::as_os_str).collect();
    git.run(vault, &add)?;
    let mut diff: Vec<OsString> = ["diff", "--cached", "--name-only", "-z", "--no-renames", "--"].iter().map(OsString::from).collect();
    diff.extend(specs.iter().cloned());
    let diff: Vec<&OsStr> = diff.iter().map(OsString::as_os_str).collect();
    let staged = git.ok(vault, &diff)?;
    let mut staged: Vec<PathBuf> = names::paths(&staged.stdout)?.into_iter().filter(|p| !pair_names.contains(p)).collect();
    // SYNC-245: what the personal-data check holds back stays out of this commit too and goes to the store of held-back files, which comes first
    let repo = history::Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: None };
    if history::held::applies(&repo) {
        // (single files only: a folder that moved would name everything below it that the vault's ignore rules keep out, the add-ons for one, ZAM-011)
        let private = history::held::ignored(&repo, &mut all_specs(&|p| vault.join(p).is_file()))?;
        let (kept, _) = history::held::separate(&repo, opts, &history::Request::new(history::Reason::Move, paths.to_vec()), private, &mut staged)?;
        if let Some(history::Outcome::Busy(why)) = kept.outcome {
            return Err(why);
        }
    }
    let staged_specs: Vec<OsString> = staged.iter().map(|p| names::literal(p)).collect();
    if staged_specs.is_empty() {
        return Ok(None);
    }
    let msg = opts.message(crate::addons::migrate::COMMIT_SUBJECT, history::Reason::Move);
    let mut args: Vec<OsString> = ident.iter().map(OsString::from).collect();
    args.extend(["commit", "--quiet", "-m"].iter().map(OsString::from));
    args.push(OsString::from(msg));
    args.push(OsString::from("--"));
    args.extend(staged_specs);
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    git.ok(vault, &args)?;
    rev(git, vault, "HEAD")
}

pub(crate) fn commit(git: &Git, vault: &Path, ident: &[String], args: &[&str]) -> Result<Out, String> {
    let all: Vec<&OsStr> = ident.iter().map(OsStr::new).chain(args.iter().map(OsStr::new)).collect();
    git.ok(vault, &all)
}

/// The commit a ref points at, None if it does not exist (an unborn branch, a missing remote branch).
pub(crate) fn rev(git: &Git, vault: &Path, r: &str) -> Result<Option<String>, String> {
    let spec = format!("{r}^{{commit}}");
    let o = git.run(vault, args!["rev-parse", "--verify", "--quiet", spec])?;
    Ok(o.ok.then(|| o.text()))
}

/// The endings of two parts: what follows the last dot alone does not say what such a file is, so a number or a cut goes before both (EXT-517).
const DOUBLE_ENDINGS: [&[u8]; 2] = [b".excalidraw.md", b".drawio.xml"];

/// How long the ending of two parts is that `name` ends with, the case ignored.
pub(crate) fn double_ending(name: &[u8]) -> Option<usize> {
    DOUBLE_ENDINGS.iter().find(|e| name.len() >= e.len() && name[name.len() - e.len()..].eq_ignore_ascii_case(e)).map(|e| e.len())
}

/// `dir/Name (conflict 2026-11-14 1530).md`; `.excalidraw.md` and `.drawio.xml` stay whole; a taken name gets
/// a number (`… 1530 2).md`).
pub fn conflict_name(path: &Path, stamp: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    numbered_name(path, &format!("conflict {stamp}"), taken)
}

/// `dir/Name (label).md`, then `Name (label 2).md` while the name is taken. The name is read as text, so a name that is not UTF-8 shows U+FFFD in the copy
/// (the conflict copies of SYNC-140 keep exactly that, [`conflict_name`] is its one caller). [`numbered_name_exact`] keeps the bytes: the copies of a restore (SYNC-144) and
/// of the trash (`Vault::trash_bytes`, SYNC-148) use it.
pub(crate) fn numbered_name(path: &Path, label: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    numbered(path, label, taken, false)
}

/// [`numbered_name`] that keeps the bytes of the name: a copy of `caf\xe9.md` is `caf\xe9 (label).md`, never a name with U+FFFD that the original did not
/// have (a restored note, #1484, SYNC-144). The folder is the path's own in both.
pub(crate) fn numbered_name_exact(path: &Path, label: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    numbered(path, label, taken, true)
}

fn numbered(path: &Path, label: &str, taken: impl Fn(&Path) -> bool, exact: bool) -> PathBuf {
    let name: Vec<u8> = match path.file_name() {
        Some(n) if exact => names::raw_bytes(Path::new(n)),
        Some(n) => n.to_string_lossy().into_owned().into_bytes(),
        None => vec![],
    };
    let (stem, ext) = if let Some(n) = double_ending(&name) {
        name.split_at(name.len() - n)
    } else {
        match name.iter().rposition(|b| *b == b'.') {
            Some(i) if i > 0 => name.split_at(i),
            _ => name.split_at(name.len()),
        }
    };
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut n = 1;
    loop {
        let num = if n == 1 { String::new() } else { format!(" {n}") };
        let mut bytes = stem.to_vec();
        bytes.extend(format!(" ({label}{num})").bytes());
        bytes.extend_from_slice(ext);
        let p = dir.join(names::os_string(bytes));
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
mod askpass_socket;
mod confine;
pub mod credentials;
pub mod detect;
pub mod drives;
pub mod exclude;
pub mod guard;
pub mod held_moves;
pub mod history;
pub mod holding;
pub mod host;
pub mod ignore;
pub mod incoming;
pub mod install;
pub mod install_ui;
pub(crate) mod interrupted;
pub mod known;
pub mod lfs;
pub(crate) mod login;
pub mod managed;
pub mod names;
pub mod own_server;
pub(crate) mod partial;
pub mod purge;
pub mod same_name;
pub mod scan;
pub(crate) mod seen;
pub mod sources;
pub mod staged;
pub mod status;
pub mod taken_in;
pub mod trail_file;
pub(crate) mod transfer;
mod tree_lock;
#[cfg(test)]
pub(crate) use tree_lock::Reading;
pub use tree_lock::{TreeGuard, TreeLock};

/// Marks a `Git` whose `git lfs …` calls fail (see `hide_lfs`).
#[cfg(test)]
const NO_LFS: &str = "SHALE_TEST_NO_GIT_LFS";

/// Tests: make `git` wait. Its program becomes a script that waits until the returned gate file
/// exists and then runs the real program, so a job that calls git runs (and is listed as a task)
/// as long as the test wants; the test creates the file to let it go on. A gate that is never
/// made fails the call after some minutes, so that no test hangs.
#[cfg(all(test, unix))]
pub(crate) fn hold_git(git: &mut Git, dir: &Path) -> PathBuf {
    let gate = dir.join("git-gate");
    let script = dir.join("gated-git");
    let wait = format!("n=0\nwhile [ ! -e '{}' ]; do\n  n=$((n+1)); [ $n -gt 6000 ] && {{ echo 'the gate was not opened' >&2; exit 1; }}\n  sleep 0.02\ndone", gate.display());
    crate::test_exec::write_script(&script, &format!("#!/bin/sh\n{wait}\nexec '{}' \"$@\"\n", git.program.display()));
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

/// Takes [`hide_lfs`] back, for a test that needs the real git-lfs (its `PATH` entry is overridden by any later one):
/// only the tests against a real Forgejo, which run on Linux only.
#[cfg(all(test, target_os = "linux"))]
pub fn show_lfs(git: &mut Git) {
    git.env.retain(|(k, _)| k != NO_LFS);
}

// the fake programs are shell scripts: these run on Unix
#[cfg(test)]
pub(crate) mod askpass_channel_tests;
#[cfg(test)]
mod credentials_tests;
#[cfg(test)]
mod detect_tests;
#[cfg(test)]
pub(crate) mod http_server_tests;
#[cfg(test)]
pub(crate) mod ignore_tests;
#[cfg(all(test, unix))]
mod incoming_race_tests;
#[cfg(test)]
mod incoming_tests;
#[cfg(all(test, unix))]
mod install_tests;
#[cfg(all(test, unix))]
mod install_ui_tests;
#[cfg(test)]
mod known_tests;
#[cfg(test)]
mod managed_tests;
#[cfg(all(test, target_os = "linux"))]
mod non_utf8_tests;
#[cfg(test)]
mod outside_temp_tests;
#[cfg(all(test, unix))]
mod rewrite_race_tests;
#[cfg(test)]
mod same_name_tests;
#[cfg(test)]
mod scan_tests;
#[cfg(test)]
mod seen_tests;
#[cfg(test)]
mod sources_tests;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tree_lock_tests;
#[cfg(all(test, unix))]
pub(crate) mod trust_tests;
