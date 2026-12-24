//! How a link to an extension is made: a child process (EXT-001, EXT-022) or a source inside the binary (EXT-008).
//! Both give the host a reader and a writer of the same lines; the host does not know which it has.

use shale_source_protocol::Capabilities;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// The variables of Shale's environment that a helper gets, and no others: the language and the clock, and what
/// Windows needs to start any program. Not `PATH` (a helper starts no programs of its own: the host does, EXT-018 and
/// the `programs` capability) and nothing that could carry a token or a key of Shale's environment.
const KEEP_ENV: [&str; 7] = ["LANG", "LC_ALL", "LC_CTYPE", "TZ", "SystemRoot", "TEMP", "TMP"];

/// One connection to a started extension.
pub struct Link {
    /// What the extension writes (its stdout).
    pub reader: Box<dyn Read + Send>,
    /// What the extension reads (its stdin). Dropping it is the end of the stream for the extension.
    pub writer: Box<dyn Write + Send>,
    /// The child process, when there is one; the host stops and reaps it.
    pub process: Option<Child>,
}

/// Makes a [`Link`], again and again: the host calls it for each (re)start.
pub trait Launcher: Send {
    fn launch(&mut self) -> io::Result<Link>;
}

/// `<data>/shale/addons/<id>/`: the extension's own device-local store and its working folder (EXT-022).
pub fn work_dir(data_root: &Path, id: &str) -> PathBuf {
    data_root.join("shale").join("addons").join(id)
}

/// The data folder that `dir` is the work folder of add-on `id` in: the other way round of [`work_dir`].
pub fn data_root_of<'a>(dir: &'a Path, id: &str) -> Option<&'a Path> {
    dir.ancestors().nth(3).filter(|root| work_dir(root, id) == dir)
}

/// `<data>/shale/addon-host/<id>/`: the core's own files for an add-on (its index, spool and downloads), in a place that no helper
/// policy names (EXT-480).
pub fn host_dir(data_root: &Path, id: &str) -> PathBuf {
    data_root.join("shale").join("addon-host").join(id)
}

/// `<data>/shale/addon-run/<id>/`: the exchange place of a chat add-on, with `in` and `out` (EXT-481).
pub fn exchange_dir(data_root: &Path, id: &str) -> PathBuf {
    data_root.join("shale").join("addon-run").join(id)
}

/// The folders that the core used to keep in the add-on's own folder and that hold nothing but what it can fetch or make again.
const OLD_CACHES: [&str; 4] = ["spool", "addon-scratch", "import", "spool-command"];

/// Takes the core's files out of the add-on's folder (EXT-483): the index moves to the core's place, the caches there are
/// removed. Nothing else is touched, and nothing is moved or removed through a link. Safe to repeat.
pub fn retire_old_places(data_root: &Path, id: &str) {
    let plain_folder = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| !crate::fsutil::is_link(&m) && m.is_dir());
    let old = work_dir(data_root, id);
    if !plain_folder(&old) {
        return;
    }
    let index = old.join("index.json");
    if std::fs::symlink_metadata(&index).is_ok_and(|m| !crate::fsutil::is_link(&m) && m.is_file()) {
        let new = host_dir(data_root, id);
        let moved = std::fs::create_dir_all(&new).and_then(|()| crate::fsutil::rename_noreplace(&index, &new.join("index.json")));
        if let Err(e) = moved {
            tracing::warn!("the index of the add-on {id} stays where it was: {e}");
        }
    }
    for cache in OLD_CACHES.map(|name| old.join(name)) {
        if !crate::extension::services::spool::put_aside(&cache) && plain_folder(&cache) {
            crate::extension::services::spool::remove_on_thread(vec![cache]);
        }
    }
}

/// A helper executable `shale-source-<id>`, started with stdio pipes (EXT-001).
pub struct ProcessLauncher {
    id: String,
    exe: PathBuf,
    args: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
    data_root: PathBuf,
    caps: Capabilities,
    /// Folders the helper may also read, read-only (the input folder of an importer, EXT-146)
    reads: Vec<PathBuf>,
    /// Folders the helper may also read and write (the output folder of a sink run, EXT-136)
    writes: Vec<PathBuf>,
    address_space: Option<u64>,
    /// What the system can confine, when a test says (else [`crate::sandbox::support`]).
    #[cfg(test)]
    support: Option<crate::sandbox::Support>,
}

impl ProcessLauncher {
    /// `exe` is the helper's file (where it lives is the caller's business: next to Shale, or in the extension's
    /// folder); `data_root` is the data folder (`userdirs::data_dir()`, as `device_local` uses it). The id becomes a folder name, so only
    /// `a-z`, `0-9`, `-` and `_` are accepted.
    pub fn new(id: &str, exe: PathBuf, data_root: PathBuf) -> io::Result<ProcessLauncher> {
        let plain = !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if !plain {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{id:?} is not an add-on id (a-z, 0-9, - and _)")));
        }
        Ok(ProcessLauncher {
            id: id.to_string(),
            exe,
            args: Vec::new(),
            env: Vec::new(),
            data_root,
            caps: Capabilities::default(),
            reads: Vec::new(),
            writes: Vec::new(),
            address_space: None,
            #[cfg(test)]
            support: None,
        })
    }

    /// Arguments after the program name. Built for tests only until an add-on needs one (EXT-001).
    #[cfg(test)]
    pub fn args(mut self, args: impl IntoIterator<Item = impl Into<OsString>>) -> ProcessLauncher {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// A variable the helper gets besides the kept ones of [`KEEP_ENV`] (a setting that is its own, never a copy of
    /// Shale's environment). Built for tests only until an add-on needs one (EXT-001).
    #[cfg(test)]
    pub fn env(mut self, name: impl Into<OsString>, value: impl Into<OsString>) -> ProcessLauncher {
        self.env.push((name.into(), value.into()));
        self
    }

    /// What the manifest asks for (EXT-009); the network of the helper's sandbox is `capabilities.network`, off by default.
    pub fn capabilities(mut self, caps: Capabilities) -> ProcessLauncher {
        self.caps = caps;
        self
    }

    /// The memory the helper may map, in bytes; none set unless asked for (the helpers that read file formats).
    pub fn address_space(mut self, bytes: u64) -> ProcessLauncher {
        self.address_space = Some(bytes);
        self
    }

    /// A folder the helper may also read and not write (an importer's input folder, EXT-146): added to the read rules of the policy.
    pub fn reads(mut self, dir: PathBuf) -> ProcessLauncher {
        self.reads.push(dir);
        self
    }

    /// A folder the helper may also read and write (the output folder of a sink run, EXT-136).
    pub fn writes(mut self, dir: PathBuf) -> ProcessLauncher {
        self.writes.push(dir);
        self
    }

    /// The policy of the helper: the extension helper's (EXT-031) and the folders it may also read.
    pub(crate) fn policy(&self, dir: &Path) -> crate::sandbox::Policy {
        let mut policy = super::sandbox::policy(&self.exe, dir, &self.caps);
        policy.read.extend(self.reads.iter().map(|r| std::path::absolute(r).unwrap_or_else(|_| r.clone())));
        policy.write.extend(self.writes.iter().map(|w| std::path::absolute(w).unwrap_or_else(|_| w.clone())));
        policy.budget.address_space = self.address_space.or(policy.budget.address_space);
        policy
    }

    /// Pretend the system can confine only as much as `support` says (tests of the refusal).
    #[cfg(test)]
    pub fn with_support(mut self, support: crate::sandbox::Support) -> ProcessLauncher {
        self.support = Some(support);
        self
    }

    fn support(&self) -> crate::sandbox::Support {
        #[cfg(test)]
        if let Some(s) = &self.support {
            return s.clone();
        }
        crate::sandbox::support()
    }

    /// The command that starts the helper: its folder made if it is missing as the working directory (EXT-022), a
    /// cleaned environment (the kept variables and the added ones), stdio piped (the stderr is kept in `addon-logs/<id>/helper.log` by
    /// [`Launcher::launch`], EXT-286), all inside the sandbox of its policy (EXT-031). This is the one place the program is started. A
    /// system that cannot confine the helper gets an error of kind `Unsupported` (the host then refuses the extension
    /// and does not start it again), never a helper that runs as it is.
    ///
    /// The sandbox leaves the pieces alone that the helper needs: the pipes and the working directory are inherited
    /// across the Landlock rules, `sandbox-exec` and the Windows trampoline (which passes the standard handles, the
    /// working directory and its own environment on), and the environment set here reaches the helper.
    pub fn command(&self) -> io::Result<Command> {
        // the data folder of a test is its own, not the test process's: the decision here and the trampoline's check name it (`sandbox::windows::test_root`)
        #[cfg(all(test, windows))]
        let _root = crate::sandbox::windows::test_root::set(&self.data_root);
        let dir = work_dir(&self.data_root, &self.id);
        std::fs::create_dir_all(&dir)?;
        let policy = self.policy(&dir);
        if let Some(why) = super::sandbox::refusal(&self.support(), &policy, super::sandbox::start_refusal(&self.exe, &policy)) {
            return Err(io::Error::new(io::ErrorKind::Unsupported, why));
        }
        let mut cmd = crate::program::confined(&self.exe, &policy);
        // #1308, EXT-270: the helper leads a process group of its own, so that ending it ends what it started too (a TeX program of an engine): the host kills the group, not
        // only the pid ([`crate::proc_run::kill_tree`]). On Windows the helper's tree is ended by `taskkill /T`, and a confined helper also runs in the job object of the sandbox's
        // trampoline, which ends with it (`sandbox::container`); an add-on that runs in process there (#1046) has no process of its own to end.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        cmd.args(&self.args).env_clear().current_dir(dir);
        for name in KEEP_ENV {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        #[cfg(all(test, windows))]
        cmd.env(crate::sandbox::windows::test_root::VAR, &self.data_root);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        Ok(cmd)
    }
}

impl Launcher for ProcessLauncher {
    fn launch(&mut self) -> io::Result<Link> {
        let mut child = crate::program::spawn(&mut self.command()?)?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            crate::proc_run::kill_tree(&mut child);
            let _ = child.wait();
            return Err(io::Error::other("the helper has no stdio pipes"));
        };
        // EXT-286: the host reads the helper's stderr and writes the log (in `<data>/shale/addon-logs/<id>/`, a folder that no helper policy names, so the helper can place no link where the host writes), also when it is not a Matrix helper
        if let Some(stderr) = child.stderr.take() {
            super::helper_log::keep(stderr, &self.data_root, &self.id);
        }
        Ok(Link { reader: Box::new(stdout), writer: Box::new(stdin), process: Some(child) })
    }
}

// Windows runs the first add-ons in process (EXT-107, #1046); on Linux and macOS it is built for tests only.
#[cfg(any(test, windows))]
mod in_process {
    use super::{Launcher, Link};
    use shale_source_protocol::transport::{pipe, Endpoint, PipeEndpoint, PipeReader, PipeWriter};
    use std::io;
    use std::sync::Arc;

    /// A source that runs inside the binary on a thread of its own, over the in-process transport (EXT-008): the same
    /// lines as a helper's stdio, so the host code is the same. `run` is called for each (re)start with the source's end;
    /// when it returns, the source has "died".
    pub struct InProcessLauncher {
        run: Arc<dyn Fn(PipeEndpoint) + Send + Sync>,
    }

    impl InProcessLauncher {
        pub fn new(run: impl Fn(PipeEndpoint) + Send + Sync + 'static) -> InProcessLauncher {
            InProcessLauncher { run: Arc::new(run) }
        }
    }

    impl Launcher for InProcessLauncher {
        fn launch(&mut self) -> io::Result<Link> {
            let (host_writer, source_reader) = pipe();
            let (source_writer, host_reader) = pipe();
            let source_end = Endpoint::new(source_reader, source_writer);
            let run = Arc::clone(&self.run);
            std::thread::Builder::new().name("extension-in-process".into()).spawn(move || run(source_end))?;
            Ok(Link { reader: Box::new(host_reader), writer: Box::new(host_writer), process: None })
        }
    }

    /// Like [`InProcessLauncher`] for a helper that takes the two ends of its connection itself (`serve(reader, writer)`), as an
    /// importer's does: its reader is read on a thread of its own (EXT-146).
    pub struct InProcessPipes {
        run: Arc<dyn Fn(PipeReader, PipeWriter) + Send + Sync>,
    }

    impl InProcessPipes {
        pub fn new(run: impl Fn(PipeReader, PipeWriter) + Send + Sync + 'static) -> InProcessPipes {
            InProcessPipes { run: Arc::new(run) }
        }
    }

    impl Launcher for InProcessPipes {
        fn launch(&mut self) -> io::Result<Link> {
            let (host_writer, source_reader) = pipe();
            let (source_writer, host_reader) = pipe();
            let run = Arc::clone(&self.run);
            std::thread::Builder::new().name("extension-in-process".into()).spawn(move || run(source_reader, source_writer))?;
            Ok(Link { reader: Box::new(host_reader), writer: Box::new(host_writer), process: None })
        }
    }
}

#[cfg(any(test, windows))]
pub use in_process::{InProcessLauncher, InProcessPipes};

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
