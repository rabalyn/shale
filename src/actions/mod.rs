//! The actions behind the commands (CLI-012): one core per action that the CLI calls, with a typed
//! outcome and failure. An action reads its input from an [`Invocation`] and the world it runs in
//! from the [`Env`] (so a test hands it another one), says its progress through [`Ctx::say`], and
//! returns what it did; printing it and the exit code are the CLI's (`cli/mod.rs`).

mod export;
pub mod lock;
mod sync;
mod update;
mod vault;

use crate::busy::Cancel;
use crate::cli::exit::Exit;
use crate::cli::parse::{Global, Invocation};
use crate::cli::vault::{absolute, resolve};
use crate::config::Config;
use crate::gitsync::Git;
use crate::update::check::Source;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The world an action runs in.
pub struct Env {
    /// the folder the command was typed in: relative paths are read from it
    pub cwd: PathBuf,
    /// the global settings of this device
    pub config: Config,
    /// git as the window runs it (SYNC-024)
    pub git: Git,
    /// the device-local folder (DATA-xxx) that a publish keeps its repository in
    pub base: PathBuf,
    /// the data folder of the user (`instance.lock`, the socket, the vault locks)
    pub data_dir: PathBuf,
    /// how `--instance start` opens the window; none: this program (CLI-011)
    pub window: Option<crate::cli::instance::WindowStart>,
    /// `SHALE_UPDATES=off` is set (UPD-002)
    pub updates_off: bool,
    pub update_source: Source,
    /// the vault the running Shale has open (CLI-004): none until a command can ask it
    pub running_vault: Option<PathBuf>,
}

impl Env {
    /// This device and this process: the settings file, the git of the settings, the real GitHub.
    pub fn real() -> Env {
        let config = crate::config::config_path().map(|p| Config::load_from(&p).0).unwrap_or_default();
        let git = crate::site_export::cli::device_git(config.git.choice);
        Env {
            cwd: std::env::current_dir().unwrap_or_default(),
            config,
            git,
            base: crate::device_local::default_base(),
            data_dir: crate::instance::default_dir(),
            window: None,
            updates_off: crate::update::env_off(std::env::var(crate::update::ENV).ok().as_deref()),
            update_source: Source::github(),
            running_vault: None,
        }
    }
}

/// What an action may use while it runs.
pub struct Ctx<'a> {
    pub env: &'a Env,
    pub global: &'a Global,
    /// one line of progress (stderr, silenced by `-q`)
    pub say: &'a dyn Fn(&str),
    pub cancel: Cancel,
}

impl Ctx<'_> {
    /// The vault this command acts on (CLI-004); `source` is the path it reads, if it has one.
    pub fn vault(&self, source: Option<&str>) -> Result<PathBuf, Failure> {
        let explicit = self.global.vault.as_deref();
        resolve(explicit, source.map(Path::new), &self.env.cwd, self.env.running_vault.as_deref()).map_err(|e| match e {
            crate::cli::vault::NoVault::NotAFolder(_) => Failure::failed(e.message()),
            crate::cli::vault::NoVault::None => Failure::usage(e.message()),
        })
    }

    /// `path` as typed, made absolute from the folder of the command.
    pub fn path(&self, path: &str) -> PathBuf {
        absolute(Path::new(path), &self.env.cwd)
    }
}

/// What an action did: the text for stdout and the same as data for `--json` (CLI-007).
#[derive(Debug, Default)]
pub struct Outcome {
    /// the result as lines of text
    pub text: String,
    pub data: Value,
    pub warnings: Vec<String>,
    /// what failed when it was done in part
    pub failed: Vec<String>,
    /// `Done`, or `Partly` when something failed
    pub exit: Option<Exit>,
}

impl Outcome {
    pub fn new(text: impl Into<String>, data: Value) -> Outcome {
        Outcome { text: text.into(), data, ..Default::default() }
    }

    pub fn exit(&self) -> Exit {
        self.exit.unwrap_or(Exit::Done)
    }
}

/// Why an action did not do its job.
#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    pub exit: Exit,
    pub message: String,
}

impl Failure {
    pub fn new(exit: Exit, message: impl Into<String>) -> Failure {
        Failure { exit, message: message.into() }
    }

    pub fn failed(message: impl Into<String>) -> Failure {
        Failure::new(Exit::Failed, message)
    }

    pub fn usage(message: impl Into<String>) -> Failure {
        Failure::new(Exit::Usage, message)
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Failure {
        Failure::failed(message)
    }
}

/// Run the action the invocation names.
pub fn run(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    match inv.command.id {
        "export.site" => export::site(inv, ctx),
        "export.pdf" => export::pdf(inv, ctx),
        "publish.site" => export::publish(inv, ctx),
        "vault.check" => vault::check(ctx),
        "update.check" => update::check(ctx),
        "sync.now" => sync::now(ctx),
        "sync.status" => sync::status(ctx),
        other => Err(Failure::failed(format!("{other} has no action"))),
    }
}

/// The standard-error stream of a core that writes `shale: warning: …` and `shale: <step>` lines
/// (the export and publish cores): warnings are collected, steps go to `say` as they come.
pub(crate) struct LineSink<'a> {
    say: &'a dyn Fn(&str),
    pub warnings: Vec<String>,
    partial: Vec<u8>,
}

impl<'a> LineSink<'a> {
    pub fn new(say: &'a dyn Fn(&str)) -> LineSink<'a> {
        LineSink { say, warnings: Vec::new(), partial: Vec::new() }
    }

    fn line(&mut self, line: &str) {
        let Some(rest) = line.strip_prefix("shale: ") else { return (self.say)(line) };
        match rest.strip_prefix("warning: ") {
            Some(w) => self.warnings.push(w.to_string()),
            None => (self.say)(rest),
        }
    }
}

impl Write for LineSink<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.partial.extend_from_slice(buf);
        while let Some(end) = self.partial.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            self.line(String::from_utf8_lossy(&line[..end]).trim_end_matches('\r'));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    //! An [`Env`] for tests: a hermetic git, no real settings, and a folder to run in.

    use super::*;

    pub fn env(cwd: &Path) -> Env {
        Env { cwd: cwd.to_path_buf(), config: Config::default(), git: Git::default(), base: cwd.join("device-local"), data_dir: cwd.join("data"), window: None, updates_off: false, update_source: Source::github(), running_vault: None }
    }

    /// A git without the settings of this computer, branch `main` (as the git tests have it).
    pub fn hermetic_git() -> Git {
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let pairs = [
            ("GIT_CONFIG_GLOBAL", null),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_COUNT", "3"),
            ("GIT_CONFIG_KEY_0", "init.defaultBranch"),
            ("GIT_CONFIG_VALUE_0", "main"),
            ("GIT_CONFIG_KEY_1", "protocol.file.allow"),
            ("GIT_CONFIG_VALUE_1", "always"),
            ("GIT_CONFIG_KEY_2", "core.autocrlf"),
            ("GIT_CONFIG_VALUE_2", "false"),
        ];
        Git { program: "git".into(), env: pairs.iter().map(|(k, v)| (k.into(), v.into())).collect() }
    }

    /// Run git in `dir` for the setup of a test; panics when it fails.
    pub fn git(git: &Git, dir: &Path, args: &[&str]) -> String {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
        let out = git.run(dir, &args).unwrap();
        assert!(out.ok, "git {args:?}: {}", out.stderr);
        out.text()
    }

    /// Run `args` (after the program name) as the CLI does, in `env`: the exit code, stdout and stderr.
    pub fn cli(args: &[&str], env: Env) -> (i32, String, String) {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = crate::cli::run_in(&args, move || env, "0.9.0", &mut out, &mut err).expect("a command");
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CLI-012
    #[test]
    fn cli_012_a_sink_splits_lines_collects_warnings_and_passes_steps_on() {
        let seen = std::cell::RefCell::new(Vec::new());
        let say = |s: &str| seen.borrow_mut().push(s.to_string());
        let mut sink = LineSink::new(&say);
        sink.write_all(b"shale: step one\nshale: warning: odd\r\nshale: wa").unwrap();
        sink.write_all(b"rning: split\nplain\n").unwrap();
        assert_eq!(sink.warnings, ["odd", "split"]);
        drop(sink);
        assert_eq!(*seen.borrow(), ["step one", "plain"]);
    }

    // spec: CLI-012
    #[test]
    fn cli_012_an_outcome_is_done_unless_it_says_otherwise() {
        assert_eq!(Outcome::default().exit(), Exit::Done);
        assert_eq!(Outcome { exit: Some(Exit::Partly), ..Default::default() }.exit(), Exit::Partly);
        assert_eq!(Failure::from("x".to_string()), Failure::new(Exit::Failed, "x"));
        assert_eq!(Failure::usage("u").exit, Exit::Usage);
    }
}
