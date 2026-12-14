//! The LaTeX add-on for the tests of the export (EXT-267, EXT-275, ADR-0078, #1239): the helper of the add-on (`shale_addon_latex`, a dev-dependency) served in process over the pipe
//! transport, behind a ticket as the window and the command line make one, as `pdf/typst/test_engine.rs` does for Typst. Its programs are those of the TeX the compile is for: the
//! fake `lualatex` of a test (a script in the engine's folder), or, for an engine with a wrapper, the container's TeX (`tests/tex-env/tex-env.sh exec`). The tests of the writer's
//! output that compile it use this, so what they check is still what LuaLaTeX makes of it.
#![cfg(test)]

use super::addon::{Addon, Builder, LatexAddon, Slot};
use super::confine::latex_options_with;
use super::engine::{Engine, Kind};
use crate::extension::engine::call::Ticket;
use crate::extension::engine::folder::InputFolder;
use crate::extension::launch::InProcessPipes;
use shale_addon_latex::runner::StdPrograms;
use shale_addon_latex::server::Starter;
use shale_source_protocol::{LatexOptions, Programs, Ran, RanEnding};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Programs that run through the wrapper command (`sh tex-env.sh exec <folder> --`) in front of the program's name.
struct Wrapped(Vec<String>);

impl Programs for Wrapped {
    fn run(&self, program: &str, args: &[OsString], dir: &Path, env: &[(OsString, OsString)], limit: Duration, cancel: &std::sync::atomic::AtomicBool) -> std::io::Result<Ran> {
        let mut cmd = std::process::Command::new(&self.0[0]);
        cmd.args(&self.0[1..]).arg(program).args(args).envs(env.iter().map(|(k, v)| (k, v))).current_dir(dir);
        let run = crate::proc_run::run(cmd, limit, Some(cancel), |_| {})?;
        let ending = match run.ending {
            crate::proc_run::Ending::Exited(code) => RanEnding::Exited(code),
            crate::proc_run::Ending::TimedOut => RanEnding::TimedOut,
            crate::proc_run::Ending::Cancelled => RanEnding::Cancelled,
        };
        Ok(Ran { ending, tail: run.tail_text() })
    }
}

/// One ticket of the real helper in process, for a run with the TeX `tex`. The folders of the run are made below `data_root`, which the container mounts for its env tests.
pub(crate) fn ticket(data_root: &Path, tex: &Engine) -> Ticket {
    let wrapper = tex.wrapper.clone();
    // (a wrapper starts the programs itself: the folder of the TeX programs is not looked at)
    let latex = if wrapper.is_empty() {
        latex_options_with(tex, &tex.tex_trees, std::env::var_os("PATH").as_deref()).unwrap_or_else(|e| panic!("the TeX of the test cannot be named: {e}"))
    } else {
        LatexOptions::new(&std::env::temp_dir().display().to_string())
    };
    let launcher = InProcessPipes::new(move |reader, writer| {
        let wrapper = wrapper.clone();
        let starter: Starter = Arc::new(move |opts: &LatexOptions| if wrapper.is_empty() { Box::new(StdPrograms::new(&opts.tex_bin)) as Box<dyn Programs> } else { Box::new(Wrapped(wrapper.clone())) as Box<dyn Programs> });
        let _ = shale_addon_latex::server::serve_with(reader, writer, starter);
    });
    let folder = InputFolder::create(data_root).and_then(InputFolder::with_scratch).unwrap_or_else(|e| panic!("the folder for the run could not be made ({e})"));
    // (the host refuses a helper that says hello with another id than the add-on it started: this one is the LaTeX add-on)
    let mut engine = crate::extension::engine::testkit::latex_engine(600, 2000, 512 << 20);
    engine.addon = shale_addon_latex::ID.into();
    Ticket::new(engine, folder, Box::new(launcher)).with_latex(latex)
}

/// The compiler of one compile with `tex`.
pub(crate) fn compiler(data_root: &Path, tex: &Engine) -> Slot {
    crate::latex_engine::compiler_of(ticket(data_root, tex), tex.clone())
}

/// The add-on of a test: every compiler and builder it makes is the real helper in process.
struct InProcess {
    root: PathBuf,
}

impl LatexAddon for InProcess {
    fn compiler(&self, tex: &Engine) -> Result<Slot, String> {
        Ok(compiler(&self.root, tex))
    }

    fn builder(&self, tex: Option<&Engine>) -> Result<Box<dyn Builder>, String> {
        let none = Engine::new(Kind::System, std::env::temp_dir());
        Ok(crate::latex_engine::builder_of(ticket(&self.root, tex.unwrap_or(&none))))
    }
}

/// The add-on of a test, whose runs are made below `data_root`.
pub(crate) fn addon(data_root: &Path) -> Addon {
    Arc::new(InProcess { root: data_root.to_path_buf() })
}
