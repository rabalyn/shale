//! The actions behind the commands (CLI-012): one core per action that the CLI calls, with a typed
//! outcome and failure. An action reads its input from an [`Invocation`] and the world it runs in
//! from the [`Env`] (so a test hands it another one), says its progress through [`Ctx::say`], and
//! returns what it did; printing it and the exit code are the CLI's (`cli/mod.rs`).

mod capture;
mod export;
#[cfg(test)]
mod export_options_tests;
mod export_tex;
mod import;
pub mod mail;
pub mod remote;
pub(crate) mod sink;
mod status;
pub mod sync;
pub mod typst_template;
pub mod update;
mod vault;

use crate::busy::Cancel;
use crate::cli::exit::Exit;
use crate::cli::parse::{Global, Invocation};
use crate::cli::vault::{absolute, resolve, same_folder};
use crate::config::Config;
use crate::git::Git;
use crate::update::check::Source;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Makes the engine of one Typst export; a test makes its own.
pub type TypstEngine = dyn Fn() -> Result<crate::pdf::typst::compile::Slot, crate::extension::engine::run::EngineError> + Send + Sync;

/// Makes the LaTeX add-on of one `export pdf --engine latex`, or says why there is none; a test makes its own.
pub type LatexAddonMaker = dyn Fn() -> crate::pdf::tex::addon::Ready + Send + Sync;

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
    /// how this program was installed and where a download goes; none: found from the running program (CLI-033)
    pub installing: Option<update::Installing>,
    /// the mail store of this device and how an account connects (CLI-025)
    pub mail: mail::MailWorld,
    /// where the managed TeX Live is kept (`export pdf --engine latex`, CLI-037); none: only the TeX of `tex_path`
    pub tex_data: Option<PathBuf>,
    /// the `PATH` the system's `lualatex` is looked for in
    pub tex_path: Option<std::ffi::OsString>,
    /// the catalogue, the package folder and the registry of `typst-template install` (CLI-038); none: the real ones
    pub typst: Option<typst_template::World>,
    /// the engine that compiles `export pdf --engine typst` (EXT-221, EXT-227); none: the Typst add-on that is installed and switched on
    pub typst_engine: Option<std::sync::Arc<TypstEngine>>,
    /// the LaTeX add-on that compiles `export pdf --engine latex` (EXT-267, EXT-275); none: the one that is installed and switched on
    pub latex_addon: Option<std::sync::Arc<LatexAddonMaker>>,
    /// the installed add-ons and how their importers run (`import <importer> <source>`, EXT-144, CLI-039)
    pub importers: crate::importers::start::System,
}

impl Env {
    /// This device and this process: the settings file, the git of the settings, the real GitHub.
    pub fn real() -> Env {
        let mut config = crate::config::config_path().map(|p| Config::load_from(&p).0).unwrap_or_default();
        // an add-on that ships switched on is on here too, whether or not the window ran yet (EXT-144)
        crate::addons::defaults::apply_system(&mut config);
        let git = crate::site_export::cli::device_git(config.git.choice);
        Env::real_with(std::env::current_dir().unwrap_or_default(), config, git)
    }
}

impl Env {
    /// The world of a command that the running window runs (CLI-035): the settings and the git the window uses,
    /// the vault it has open, the mail store it has open, and the folder the command was typed in.
    pub fn of_window(cwd: PathBuf, config: Config, git: Git, data_dir: PathBuf, vault: Option<PathBuf>, mail_store: Option<std::sync::Arc<crate::mail::store::MailStore>>) -> Env {
        let mut env = Env::real_with(cwd, config, git);
        env.data_dir = data_dir;
        env.running_vault = vault;
        env.mail.store = mail_store;
        env
    }

    fn real_with(cwd: PathBuf, config: Config, git: Git) -> Env {
        Env {
            cwd,
            config,
            git,
            base: crate::device_local::default_base(),
            data_dir: crate::instance::default_dir(),
            window: None,
            updates_off: crate::update::env_off(std::env::var(crate::update::ENV).ok().as_deref()),
            update_source: Source::github(),
            running_vault: None,
            installing: None,
            mail: mail::MailWorld::real(),
            tex_data: crate::userdirs::data_dir(),
            tex_path: std::env::var_os("PATH"),
            typst: None,
            typst_engine: None,
            latex_addon: None,
            importers: crate::importers::start::System::real(),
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
    /// set in the window: what it holds itself (CLI-035), so that its own locks are no "busy"
    pub window: Option<&'a remote::WindowHold>,
}

/// The vault lock, exclusive, held by a command (CLI-013). In the window it is the window's own lock converted, and goes
/// back to shared when this ends.
pub struct Exclusive {
    lock: crate::vault_lock::VaultLock,
    back_to_shared: bool,
    /// the vault, in the stored form of its path (`known_vaults::canonical`): the key of its lock on the files (SYNC-150)
    vault: PathBuf,
}

impl Exclusive {
    /// The lock on the vault's files in this process (SYNC-150, #1367): the one of the window when the command runs in the window, a free one in a process
    /// of its own. This lock of the processes does not hold it: a command that writes takes the guard around its writes with [`Exclusive::tree`], and one
    /// that takes it inside (the sync) is given the lock.
    pub fn tree_lock(&self) -> crate::git::TreeLock {
        crate::git::TreeLock::for_vault(&self.vault)
    }

    /// The guard of the files of the vault, waited for in steps while a job of the window has them (CLI-035), and given up when `cancel` is set.
    pub fn tree(&self, cancel: &Cancel) -> Result<crate::git::TreeGuard, Failure> {
        self.tree_lock().hold_in_steps(&cancel.flag()).ok_or_else(|| Failure::new(Exit::Interrupted, "interrupted while waiting for the files of the vault"))
    }
}

impl Drop for Exclusive {
    fn drop(&mut self) {
        if self.back_to_shared {
            // (a failure to take the shared lock back is not the command's)
            let _ = self.lock.convert(true);
        }
    }
}

impl Ctx<'_> {
    /// The data folder when this process is the command's own, none when it runs in the window (DATA-040).
    pub fn own_data_dir(&self) -> Option<std::path::PathBuf> {
        self.window.is_none().then(|| self.env.data_dir.clone())
    }

    /// [`crate::one_state::read`] for a command: what it reads of the vault at `root` to send or write elsewhere is one state of it (DATA-040).
    pub fn one_state<T>(&self, root: &std::path::Path, read: impl FnMut() -> Result<T, Failure>) -> Result<T, Failure> {
        let data_dir = self.own_data_dir();
        let side = data_dir.as_deref().map_or(crate::one_state::Side::Window, crate::one_state::Side::Command);
        let waiting = || (self.say)("Waiting for the files of the vault, which are busy");
        crate::one_state::read(root, side, &|| self.cancel.is_cancelled(), &waiting, read).map_err(|e| if self.cancel.is_cancelled() { Failure::new(Exit::Interrupted, e.message) } else { e })
    }

    /// The vault this command acts on (CLI-004); `source` is the path it reads, if it has one. It comes in the stored form of its
    /// path (`known_vaults::canonical`), as the window opens a vault: the lock on the vault's files is looked up and compared by it
    /// (SYNC-145). A path inside the vault that the command was given is brought to it with [`crate::cli::vault::rebased`].
    pub fn vault(&self, source: Option<&str>) -> Result<PathBuf, Failure> {
        let explicit = self.global.vault.as_deref();
        resolve(explicit, source.map(Path::new), &self.env.cwd, self.env.running_vault.as_deref()).map(|v| crate::known_vaults::canonical(&v)).map_err(|e| match e {
            crate::cli::vault::NoVault::NotAFolder(_) => Failure::failed(e.message()),
            crate::cli::vault::NoVault::None => Failure::usage(e.message()),
        })
    }

    /// The vault lock, exclusive (CLI-013): a window that has the vault open, or another command that changes it, holds it, and the
    /// command ends with exit 6, or with `--wait` waits for it.
    ///
    /// In the window (CLI-035) the vault that the window has open is not "busy" because of the window itself: its own
    /// lock is converted for the command, and given back as shared at the end.
    pub fn exclusive_lock(&self, vault: &Path) -> Result<Exclusive, Failure> {
        let lock_failed = |e: std::io::Error| Failure::failed(format!("the lock of the vault could not be taken: {e}"));
        let busy = || Failure::new(Exit::Busy, format!("{} is in use: a Shale window has it open or another command of it runs. Use --wait to wait for it.", vault.display()));
        if let Some((_, own)) = self.window.and_then(|w| w.vault.as_ref()).filter(|(root, _)| same_folder(root, vault)) {
            let mut said = false;
            loop {
                if own.convert(false).map_err(lock_failed)? {
                    return Ok(Exclusive { lock: own.handle().map_err(lock_failed)?, back_to_shared: true, vault: crate::known_vaults::canonical(vault) });
                }
                if !self.global.wait {
                    return Err(busy());
                }
                if self.cancel.is_cancelled() {
                    return Err(Failure::new(Exit::Interrupted, "interrupted while waiting for the vault"));
                }
                if !std::mem::replace(&mut said, true) {
                    (self.say)("the vault is in use; waiting for it");
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        let mut lock = crate::vault_lock::VaultLock::acquire(&self.env.data_dir, vault, false, None).map_err(lock_failed)?;
        if lock.is_none() {
            if !self.global.wait {
                return Err(busy());
            }
            (self.say)("the vault is in use; waiting for it");
            lock = crate::vault_lock::VaultLock::acquire_until_cancelled(&self.env.data_dir, vault, false, &self.cancel).map_err(lock_failed)?;
        }
        lock.map(|lock| Exclusive { lock, back_to_shared: false, vault: crate::known_vaults::canonical(vault) }).ok_or_else(|| Failure::new(Exit::Interrupted, "interrupted while waiting for the vault"))
    }

    /// `instance.lock` of the user (CLI-014), for a command that changes per-user state (`what`: the mail store, the program). A
    /// running Shale holds it: exit 6, or a wait with `--wait`. A command that runs in the window has it: the window holds it.
    pub fn instance_lock(&self, what: &str) -> Result<Option<crate::fsutil::FileLock>, Failure> {
        if self.window.is_some() {
            return Ok(None);
        }
        let lock_failed = |e: std::io::Error| Failure::failed(format!("the lock of Shale could not be taken: {e}"));
        loop {
            if let Some(lock) = crate::instance::acquire(&self.env.data_dir, std::time::Duration::ZERO).map_err(lock_failed)? {
                return Ok(Some(lock));
            }
            if !self.global.wait {
                return Err(Failure::new(Exit::Busy, format!("a Shale window is running: it holds {what}. Do it in the window, close it first, or use --wait to wait for it.")));
            }
            if self.cancel.is_cancelled() {
                return Err(Failure::new(Exit::Interrupted, "interrupted while waiting for Shale"));
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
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
        "export.docx" => export::docx(inv, ctx),
        "publish.site" => export::publish(inv, ctx),
        "vault.check" => vault::check(inv, ctx),
        "import.files" => import::files(inv, ctx),
        "export.addon" => sink::export(inv, ctx),
        "publish.addon" => sink::publish(inv, ctx),
        "push" => sink::push(inv, ctx),
        "import.addon" => import::addon(inv, ctx),
        "mail.fetch" => mail::fetch(inv, ctx),
        "completions" => completions(inv),
        "typst-template.install" => typst_template::install(inv, ctx),
        "update.check" => update::check(ctx),
        "update.install" => update::install(ctx),
        "sync.now" => crate::gitsync::action::now(ctx),
        "sync.drop-folder" => sync::drop_folder(inv, ctx),
        "sync.status" => sync::status(ctx),
        "status" => status::status(ctx),
        "capture" => capture::without_window(inv),
        other => Err(Failure::failed(format!("{other} has no action"))),
    }
}

/// `completions <shell>` (CLI-027): the completion script, made from the table, as the result on stdout.
fn completions(inv: &Invocation) -> Result<Outcome, Failure> {
    let shell = inv.arg(0).unwrap_or_default();
    let script = crate::cli::completions::script(shell).ok_or_else(|| Failure::usage(format!("completions: {shell:?} is not a shell with a script; the shells are {}", crate::cli::completions::SHELLS.join(", "))))?;
    Ok(Outcome::new(script.trim_end(), serde_json::json!({ "shell": shell, "script": script })))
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
        Env {
            cwd: cwd.to_path_buf(),
            config: Config::default(),
            git: Git::default(),
            base: cwd.join("device-local"),
            data_dir: cwd.join("data"),
            window: None,
            updates_off: false,
            update_source: Source::github(),
            running_vault: None,
            installing: None,
            mail: mail::MailWorld { root: cwd.join("mail"), factory: crate::mail::imap_sync::real_factory(), store: None },
            tex_data: None,
            tex_path: None,
            typst: None,
            typst_engine: None,
            latex_addon: None,
            importers: crate::importers::start::System::real(),
        }
    }

    /// A Shale window that runs what the command line sends it, as the real one does (CLI-035) but off any frame: the
    /// core of the action in a task of its own busy registry, in the world of the folder the command was typed in.
    pub struct FakeWindow {
        handover: std::sync::Arc<std::sync::Mutex<crate::instance::Handover>>,
        pub busy: crate::busy::Busy,
        vault: std::sync::Arc<std::sync::Mutex<Option<PathBuf>>>,
        ran: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl FakeWindow {
        pub fn start(data: &Path) -> FakeWindow {
            use std::sync::{atomic::Ordering, Arc, Mutex};
            let handover = Arc::new(Mutex::new(crate::instance::listen(data).unwrap()));
            let busy = crate::busy::Busy::default();
            handover.lock().unwrap().attach_busy(&busy);
            let (vault, ran, stop) = (Arc::new(Mutex::new(None::<PathBuf>)), Arc::new(Mutex::new(Vec::new())), Arc::new(std::sync::atomic::AtomicBool::new(false)));
            let thread = {
                let (handover, vault, ran, stop, busy) = (handover.clone(), vault.clone(), ran.clone(), stop.clone(), busy.clone());
                std::thread::spawn(move || {
                    let mut runs = remote::Runs::default();
                    while !stop.load(Ordering::SeqCst) {
                        let calls = handover.lock().unwrap().take_calls();
                        for call in calls {
                            ran.lock().unwrap().push(call.request.id.clone());
                            let mut world = env(&call.request.cwd);
                            world.running_vault = vault.lock().unwrap().clone();
                            world.updates_off = true;
                            runs.start(call, world, remote::WindowHold { vault: None }, &busy, || {});
                        }
                        runs.poll();
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                })
            };
            FakeWindow { handover, busy, vault, ran, stop, thread: Some(thread) }
        }

        /// The vault this window has open (what `shale/hello` says).
        pub fn set_vault(&self, vault: Option<&Path>) {
            self.handover.lock().unwrap().set_vault(vault);
            *self.vault.lock().unwrap() = vault.map(Path::to_path_buf);
        }

        /// The ids of the commands it was sent.
        pub fn ran(&self) -> Vec<String> {
            self.ran.lock().unwrap().clone()
        }
    }

    impl Drop for FakeWindow {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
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
