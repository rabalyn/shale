//! Finding a LuaLaTeX to use (TEX-001): one found through `PATH`, or the managed TeX Live that
//! Shale installs itself (`install.rs`, TEX-002). Detection runs programs (a probe document, `biber`,
//! `kpsewhich`), so it belongs in a background job and never in a frame.

use super::tool_policy::{self, Tool};
pub use crate::exe_paths::{exe_name, find_in_path, folder_bytes, path_with};
use crate::proc_run as proc;
use crate::program::Link;
use crate::sandbox::Policy;
use crate::work_dir::WorkDir;
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Where the managed install gets its packages from when the settings say nothing else:
/// CTAN's mirror redirector, the repository that always has the newest TeX Live.
pub const DEFAULT_REPOSITORY: &str = "https://mirror.ctan.org/systems/texlive/tlnet";

/// The oldest LaTeX kernel Shale uses (the `pdfmanagement` of tuda-ci needs 2022-06-01), as a date.
pub const MIN_KERNEL: &str = "2022-06-01";

/// A probe or a package search that takes longer than this is given up.
const PROBE_TIMEOUT: Duration = Duration::from_secs(120);

/// Which TeX Shale uses (CFG-044).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TexChoice {
    /// The managed TeX Live when it is installed, else the one in `PATH` when it is good enough.
    #[default]
    Auto,
    /// The `lualatex` of `PATH`.
    System,
    /// The managed TeX Live.
    Managed,
}

impl TexChoice {
    pub const ALL: [TexChoice; 3] = [TexChoice::Auto, TexChoice::System, TexChoice::Managed];

    pub fn label(self) -> &'static str {
        match self {
            TexChoice::Auto => "Automatic",
            TexChoice::System => "The TeX of this computer",
            TexChoice::Managed => "The TeX Live that Shale installs",
        }
    }
}

/// The settings of the LaTeX export (CFG-044).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct TexConfig {
    pub engine: TexChoice,
    /// The TeX Live repository the managed install downloads from.
    pub repository: String,
}

impl Default for TexConfig {
    fn default() -> Self {
        TexConfig { engine: TexChoice::Auto, repository: DEFAULT_REPOSITORY.to_string() }
    }
}

/// Which kind of TeX an engine is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    System,
    Managed,
}

/// A TeX that can run: where its programs are, and what was found out about it.
#[derive(Clone, Debug)]
pub struct Engine {
    pub kind: Kind,
    /// The folder with `lualatex` and `biber`; empty: look in `PATH`.
    pub bin_dir: PathBuf,
    /// The date of its LaTeX kernel, `2025-11-01`.
    pub kernel: String,
    /// The TeX Live packages (of `assets/tex/packages.txt`) whose files it lacks.
    pub missing: Vec<String>,
    /// The TeX trees the add-on's sandbox may read for this TeX ([`super::confine::tex_trees`]), asked of `kpsewhich` by the look for the TeX, so that making a compile runs no
    /// program (EXT-268).
    pub tex_trees: Vec<String>,
    /// Whether the compile runs the programs in the sandbox of the system where there is one (SEC-037). Off in
    /// a test build unless a test turns it on: the stand-ins of the tests keep their notes outside the work folder.
    #[cfg(test)]
    pub confine: bool,
    /// Tests: the programs run through this command (the TeX of the container, `tex-env.sh exec`).
    #[cfg(test)]
    pub wrapper: Vec<String>,
}

impl Engine {
    /// An engine that is not looked at yet.
    pub fn new(kind: Kind, bin_dir: PathBuf) -> Engine {
        Engine {
            kind,
            bin_dir,
            kernel: String::new(),
            missing: vec![],
            tex_trees: vec![],
            // a test engine runs stand-ins that keep their notes outside the work folder, so it is unconfined unless a test sets `confine` (see `start`)
            #[cfg(test)]
            confine: false,
            #[cfg(test)]
            wrapper: vec![],
        }
    }

    /// The folder of the TeX Live the programs are in: `bin/<platform>` is two levels below it. None for a folder that is
    /// not called like that (`/usr/bin`), so a TeX of the system is no tree that Shale writes in.
    pub fn root(&self) -> Option<PathBuf> {
        self.bin_dir.parent().filter(|p| p.file_name().is_some_and(|n| n == "bin")).and_then(Path::parent).map(Path::to_path_buf)
    }

    /// The command that runs one of the TeX programs (`kpsewhich`, `tlmgr`, `luaotfload-tool`) for a look at the TeX: no shell, the engine's folder first in `PATH` so that programs find each
    /// other, and in the sandbox of the system (SEC-060) that reads the system and the TeX trees, with the folders `tool` writes in.
    pub fn tool(&self, program: &str, tool: &Tool) -> Command {
        let c = self.start(program, &self.policy_of(tool));
        Self::in_folders(c, tool)
    }

    /// [`Engine::tool`] for a program that downloads from the mirror of `tool` (`tlmgr`): it has no network and downloads
    /// through the connection broker of this run, which reaches what `link` grants (SEC-106). An error when the broker
    /// does not start: nothing runs then. On Windows the program connects itself ([`tool_policy::BROKERED`]).
    pub fn downloading_tool(&self, program: &str, tool: &Tool, link: &Link) -> Result<Command, String> {
        #[cfg(test)]
        if !self.confine || !self.wrapper.is_empty() {
            return Ok(self.tool(program, tool));
        }
        let Some(mirror) = tool.mirror.filter(|_| tool_policy::BROKERED) else { return Ok(self.tool(program, tool)) };
        let mut c = through_broker(self.file_of(program).as_os_str(), &self.policy_of(tool), mirror, link)?;
        self.set_path(&mut c);
        Ok(Self::in_folders(c, tool))
    }

    fn policy_of(&self, tool: &Tool) -> Policy {
        tool_policy::engine_tool(self, tool, crate::userdirs::home_dir().as_deref())
    }

    /// The folders of a run: `TMPDIR` and the like are its private folder, and it works in that folder, or else in one it writes in. The
    /// folder Shale was started in may be one the sandbox does not let the program read (on macOS its shell then cannot say where it is).
    fn in_folders(mut c: Command, tool: &Tool) -> Command {
        if let Some(tmp) = tool.tmp {
            c.env("TMPDIR", tmp).env("TEMP", tmp).env("TMP", tmp);
        }
        // (a relative folder is in no policy, and a folder that is not there would keep the program from starting)
        if let Some(work) = tool.tmp.into_iter().chain(tool.write.iter().map(PathBuf::as_path)).find(|d| d.is_absolute() && d.is_dir()) {
            c.current_dir(work);
        }
        c
    }

    fn start(&self, program: &str, policy: &Policy) -> Command {
        #[cfg(test)]
        if let Some((first, rest)) = self.wrapper.split_first() {
            let mut c = Command::new(first);
            c.args(rest).arg(program);
            return c;
        }
        let file = self.file_of(program);
        // a test engine runs stand-ins that keep their notes outside the work folder, so it is not confined unless a test says so
        #[cfg(test)]
        let mut c = if self.confine { crate::program::confined(file, policy) } else { crate::program::unconfined(file, crate::program::Why::TestOnly) };
        #[cfg(not(test))]
        let mut c = crate::program::confined(file, policy);
        self.set_path(&mut c);
        c
    }

    fn file_of(&self, program: &str) -> PathBuf {
        if self.bin_dir.as_os_str().is_empty() {
            PathBuf::from(program)
        } else {
            self.bin_dir.join(program)
        }
    }

    /// SEC-083: no empty or relative entry in the `PATH` of a TeX run, whose folder is the document's.
    fn set_path(&self, c: &mut Command) {
        if self.bin_dir.as_os_str().is_empty() {
            c.env("PATH", crate::program::clean_path(&std::env::var_os("PATH").unwrap_or_default()));
        } else {
            c.env("PATH", path_with(&self.bin_dir));
        }
    }
}

/// `program` in the sandbox of `policy` with no network of its own, downloading from `mirror` with the `curl` of
/// this computer through the broker of this run (SEC-106). Keep the command until the program has ended: the broker
/// ends with it. An error (the curl is too old, the broker does not start) means that nothing runs.
pub(super) fn through_broker(program: &OsStr, policy: &Policy, mirror: &str, link: &Link) -> Result<Command, String> {
    let exe = std::env::current_exe().map_err(|e| format!("the connection broker cannot be started: Shale's own program is not found ({e})"))?;
    through_broker_with(&exe, program, policy, mirror, link)
}

/// [`through_broker`] with the broker's program given (a test points at one that is not there).
pub(super) fn through_broker_with(broker: &Path, program: &OsStr, policy: &Policy, mirror: &str, link: &Link) -> Result<Command, String> {
    crate::sandbox::curl::installed_version_ok()?;
    let (mut c, endpoint) = crate::program::confined_net_with(broker, program, policy, link)?;
    tool_policy::download_env(&mut c, &endpoint, mirror);
    Ok(c)
}

/// What is looked for, to see whether a TeX has what the templates need: the TeX Live package
/// and one file it brings (`kpsewhich` finds it or not). Not every package of `packages.txt`:
/// the ones the templates and the fonts stand on.
pub const CHECKED: &[(&str, &str)] = &[
    ("koma-script", "scrartcl.cls"),
    ("pdfmanagement", "pdfmanagement-testphase.sty"),
    ("roboto", "Roboto-Regular.otf"),
    ("xcharter", "XCharter-Roman.otf"),
    ("fontspec", "fontspec.sty"),
    ("luaotfload", "luaotfload.sty"),
    ("unicode-math", "unicode-math.sty"),
    ("biblatex", "biblatex.sty"),
    // the thesis syntax of the TeX export (TEX-044, TEX-045): the styles of the dialog, captions and references
    ("biblatex-apa", "apa.bbx"),
    ("biblatex-ieee", "ieee.bbx"),
    ("caption", "caption.sty"),
    ("cleveref", "cleveref.sty"),
    ("csquotes", "csquotes.sty"),
    ("hyperref", "hyperref.sty"),
    ("microtype", "microtype.sty"),
    ("babel", "babel.sty"),
    ("xcolor", "xcolor.sty"),
    ("graphics", "graphicx.sty"),
    ("geometry", "geometry.sty"),
    ("tcolorbox", "tcolorbox.sty"),
    ("pgf", "tikz.sty"),
    ("beamer", "beamer.cls"),
    ("pdfx", "pdfx.sty"),
    // what the writer of the export adds to a document (TEX-008)
    ("ulem", "ulem.sty"),
    // the landscape pages of a board (BOARD-031): its table (`tools` brings longtable) and its paper (geometry, above)
    ("tools", "longtable.sty"),
    ("booktabs", "booktabs.sty"),
    ("amsmath", "amsmath.sty"),
    ("amsfonts", "amssymb.sty"),
    ("xltabular", "xltabular.sty"),
    // the abbreviations and the glossary of a thesis (TEX-050)
    ("glossaries-extra", "glossaries-extra.sty"),
];

/// The packages of `packages.txt` a document needs besides what every document has, by what it is:
/// a board stands on `geometry` for its landscape pages and on `longtable` (the TeX Live package `tools`)
/// for its columns of cards (BOARD-031). A managed TeX Live that was installed without one of them
/// lacks it, and then the compile would fail (TEX-052).
pub const BOARD_NEEDS: &[&str] = &["geometry", "tools"];

/// The package of the list that brings this file (`geometry.sty` is `geometry`, `scrartcl.cls` is
/// `koma-script`): one of [`CHECKED`], else a package that is called like the file. None for a file
/// that is no package of Shale's list.
pub fn package_of_file(file: &str) -> Option<&'static str> {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    if let Some((pkg, _)) = CHECKED.iter().find(|(_, f)| *f == name) {
        return Some(pkg);
    }
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    super::install::packages().into_iter().find(|p| *p == stem)
}

/// What detection found out (TEX-001).
#[derive(Clone, Debug)]
pub struct Detection {
    /// The `lualatex` of `PATH`, or why it is not usable.
    pub system: Result<Engine, String>,
    /// The managed TeX Live, or why it is not usable (usually: not installed).
    pub managed: Result<Engine, String>,
    /// The bytes the managed TeX Live takes on disk.
    pub managed_bytes: Option<u64>,
}

impl Detection {
    /// The engine the export uses, or why there is none.
    pub fn selected(&self, choice: TexChoice) -> Result<&Engine, String> {
        let managed = || self.managed.as_ref().map_err(|e| format!("the managed TeX Live: {e}"));
        let system = || self.system.as_ref().map_err(|e| format!("the TeX of this computer: {e}"));
        match choice {
            TexChoice::Managed => managed(),
            TexChoice::System => system(),
            TexChoice::Auto => match (&self.managed, &self.system) {
                (Ok(m), _) => Ok(m),
                (_, Ok(s)) if s.missing.is_empty() => Ok(s),
                _ => Err(format!("{}; {}", self.managed.as_ref().err().map_or_else(|| "?".to_string(), |e| format!("the managed TeX Live: {e}")), self.system_reason())),
            },
        }
    }

    /// Why the TeX of this computer is not (fully) usable, in a line; empty when it is.
    pub fn system_reason(&self) -> String {
        match &self.system {
            Err(e) => format!("the TeX of this computer: {e}"),
            Ok(s) if !s.missing.is_empty() => format!("the TeX of this computer misses {}; use the managed one", s.missing.join(", ")),
            Ok(_) => String::new(),
        }
    }
}

/// Look for a TeX: the managed one under `data` (the user's data folder) and the one in
/// `path_var`, which is `PATH`. Runs programs; call it from a job.
pub fn detect(data: Option<&Path>, path_var: Option<&OsStr>) -> Detection {
    let managed_root = data.map(managed_root);
    let managed = match managed_root.as_deref() {
        None => Err("there is no data folder to keep it in".to_string()),
        Some(root) => match managed_bin_dir(root) {
            None => Err("not installed".to_string()),
            Some(bin) => probe(Engine::new(Kind::Managed, bin)),
        },
    };
    let system = match find_in_path("lualatex", path_var) {
        None => Err("no lualatex in PATH".to_string()),
        Some(dir) => probe(Engine::new(Kind::System, dir)),
    };
    let managed_bytes = managed.as_ref().ok().and(managed_root.as_deref()).map(folder_bytes);
    Detection { system, managed, managed_bytes }
}

/// Where the managed TeX Live lives below the user's data folder (`<data>/shale/texlive`).
pub fn managed_root(data: &Path) -> PathBuf {
    data.join("shale").join("texlive")
}

/// Where it is installed to first (`<data>/shale/texlive.partial`), and renamed from on success.
pub fn partial_root(data: &Path) -> PathBuf {
    data.join("shale").join("texlive.partial")
}

/// The folder with the programs of a TeX Live tree: the `bin/<platform>` that has a `lualatex`.
pub fn managed_bin_dir(root: &Path) -> Option<PathBuf> {
    bin_dir_with(root, &exe_name("lualatex"))
}

/// The `bin/<platform>` folder of a TeX Live tree that has this file (right after `install-tl`
/// it has `tlmgr` but no `lualatex` yet).
pub fn bin_dir_with(root: &Path, file: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root.join("bin")).ok()?.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.is_dir()).collect();
    dirs.sort();
    dirs.into_iter().find(|d| d.join(file).is_file())
}

/// The kernel date in the output of the probe (`SHALE-KERNEL 2025-11-01`), normalised to `YYYY-MM-DD`.
pub fn parse_kernel(output: &str) -> Option<String> {
    let rest = output.lines().find_map(|l| l.split_once("SHALE-KERNEL ").map(|(_, r)| r.trim().to_string()))?;
    let date: String = rest.split_whitespace().next()?.replace('/', "-");
    let ok = date.len() == 10 && date.char_indices().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() });
    ok.then_some(date)
}

/// The packages of [`CHECKED`] whose file is not in the list of paths `kpsewhich` printed.
pub fn missing_packages(kpsewhich_output: &str) -> Vec<String> {
    let found: Vec<&str> = kpsewhich_output.lines().filter_map(|l| l.trim().rsplit(['/', '\\']).next()).collect();
    CHECKED.iter().filter(|(_, file)| !found.contains(file)).map(|(pkg, _)| pkg.to_string()).collect()
}

/// Point the font cache of a LuaTeX run (luaotfload stops with "no writeable cache path" without one it can write in)
/// at `var`, a folder the run's sandbox may write in (SEC-060): a private cache, the TeX as it is is left alone.
pub fn private_font_cache(cmd: &mut Command, var: &Path) {
    cmd.env("TEXMFVAR", var).env("TEXMFCACHE", var);
}

/// Look at a TeX: its kernel date (a probe document), `biber`, and the packages the templates
/// need. `Err` says in words why it cannot be used; missing packages are not an error here.
pub fn probe(mut engine: Engine) -> Result<Engine, String> {
    // the kernel: a one-line document in a folder of its own
    let work = WorkDir::new().map_err(|e| format!("no temporary folder ({e})"))?;
    // it writes its log in the work folder, and so does its font cache (a private one: the probe leaves the TeX as it is)
    // biber is a packed program that unpacks itself into its temporary folder: a private one in the work folder
    let tmp = work.path().join("tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| format!("no temporary folder ({e})"))?;
    let here = [work.path().to_path_buf()];
    let mut cmd = engine.tool("lualatex", &Tool { write: &here, tmp: Some(&tmp), ..Tool::default() });
    cmd.args(["-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape", r"\typeout{SHALE-KERNEL \fmtversion}\stop"]).current_dir(work.path());
    private_font_cache(&mut cmd, &work.path().join("var"));
    let run = proc::run(cmd, PROBE_TIMEOUT, None, |_| {}).map_err(|e| format!("lualatex could not be started ({e})"))?;
    let kernel = parse_kernel(&run.tail_text()).ok_or_else(|| format!("lualatex did not tell its LaTeX kernel ({})", run.tail.last().map_or("no output", String::as_str)))?;
    if kernel.as_str() < MIN_KERNEL {
        return Err(format!("its LaTeX kernel is from {kernel}, Shale needs {MIN_KERNEL} or newer"));
    }
    engine.kernel = kernel;
    // biber next to it
    let mut biber = engine.tool("biber", &Tool { write: &here, tmp: Some(&tmp), ..Tool::default() });
    biber.arg("--version").current_dir(work.path());
    match proc::run(biber, PROBE_TIMEOUT, None, |_| {}) {
        Ok(r) if r.success() => {}
        _ => return Err("biber was not found next to lualatex".to_string()),
    }
    // the packages
    engine.missing = missing_in(&engine, work.path())?;
    // where the add-on's helper may read the TeX trees: asked here, in the job, and not when a compile is made
    engine.tex_trees = super::confine::tex_trees(&engine, work.path());
    Ok(engine)
}

/// The packages of [`CHECKED`] that this engine lacks: `kpsewhich` run in `dir` looks for their files.
pub fn missing_in(engine: &Engine, dir: &Path) -> Result<Vec<String>, String> {
    let mut kpse = engine.tool("kpsewhich", &Tool { write: &[dir.to_path_buf()], ..Tool::default() });
    kpse.args(CHECKED.iter().map(|(_, file)| file)).current_dir(dir);
    let run = proc::run(kpse, PROBE_TIMEOUT, None, |_| {}).map_err(|e| format!("kpsewhich could not be started ({e})"))?;
    Ok(missing_packages(&run.tail_text()))
}
