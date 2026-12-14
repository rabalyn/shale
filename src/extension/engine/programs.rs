//! The confined starter of the TeX programs for a `latex` engine that runs **in the process of Shale** (EXT-271, #1239). On Windows the add-ons run in process until the
//! sandbox is verified there (EXT-107, #1046), so a plain start of `lualatex` by the add-on would run outside every sandbox, where today the host confines LuaLaTeX there
//! (the AppContainer) through [`crate::program::confined`]. This is the [`Programs`] the in-process launcher hands the add-on: each program is started through
//! `confined` with the policy of the host's own confined LuaLaTeX (`pdf::tex::confine`): the system, the TeX program folder and the TeX trees read-only, the folder of the run the
//! only place written, no network, a clean environment (what the caller names is all the program gets), and ended with everything it started at the limit.
//!
//! Built where the in-process launcher (`extension/app/launchers.rs`) hands it to the LaTeX add-on, on Windows (EXT-279), and for the tests on Unix. On Linux and macOS the add-on is a helper program and the TeX programs it starts run inside its sandbox
//! (EXT-269; on macOS the Seatbelt profile of the helper, which a child inherits).

use crate::pdf::tex::confine::engine_read;
use crate::sandbox::{Env, Policy};
use shale_source_protocol::{LatexOptions, Programs, Ran, RanEnding};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Starts the programs of one TeX Live inside the sandbox of the host.
pub struct ConfinedPrograms {
    /// The folder of the TeX programs (`tex_bin` of the compile's options).
    bin_dir: PathBuf,
    /// What they may read besides the system: the TeX program folder, the TeX trees and the fonts of the user.
    read: Vec<PathBuf>,
}

impl ConfinedPrograms {
    /// The starter for the TeX that `latex` names, with the read set of EXT-269.
    pub fn new(latex: &LatexOptions) -> ConfinedPrograms {
        ConfinedPrograms { bin_dir: PathBuf::from(&latex.tex_bin), read: engine_read(latex) }
    }

    /// The policy of one run in `dir`: the system and the TeX read set, `dir` and the null device written, no network, nothing of Shale's environment.
    pub(super) fn policy(&self, dir: &Path) -> Policy {
        let mut read = crate::sandbox::policies::system_read();
        read.extend(self.read.iter().cloned());
        let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        Policy { read, write: vec![dir, PathBuf::from("/dev/null")], env: Env::Clean(Vec::new()), ..Policy::default() }
    }
}

/// A program name that stays in the TeX program folder: one plain part, no separator, no drive, no `..`.
fn plain_program(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':']) && !name.chars().any(char::is_control)
}

impl Programs for ConfinedPrograms {
    fn run(&self, program: &str, args: &[OsString], dir: &Path, env: &[(OsString, OsString)], limit: Duration, cancel: &AtomicBool) -> io::Result<Ran> {
        if !plain_program(program) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{program:?} is not the name of a program of the TeX folder")));
        }
        let mut cmd = crate::program::confined(self.bin_dir.join(program), &self.policy(dir));
        cmd.args(args).env_clear().envs(env.iter().map(|(k, v)| (k, v))).current_dir(dir);
        let run = crate::proc_run::run(cmd, limit, Some(cancel), |_| {})?;
        let ending = match run.ending {
            crate::proc_run::Ending::Exited(code) => RanEnding::Exited(code),
            crate::proc_run::Ending::TimedOut => RanEnding::TimedOut,
            crate::proc_run::Ending::Cancelled => RanEnding::Cancelled,
        };
        Ok(Ran { ending, tail: run.tail_text() })
    }
}
