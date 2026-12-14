//! The programs of the tests: a `Programs` that runs a script of steps instead of LuaLaTeX and biber, so that the run loop is tested with the logs
//! LuaLaTeX really wrote (`testdata/`) and with no TeX on the machine. `kpsewhich` answers nothing (the font cache is then not copied).

use shale_source_protocol::{Programs, Ran, RanEnding};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What one program does: it may write files into the folder it runs in.
pub type Step = Box<dyn Fn(&Path) -> io::Result<Ran> + Send + Sync>;

/// One call as the fake saw it.
#[derive(Debug, Clone)]
pub struct Call {
    pub program: String,
    pub args: Vec<String>,
    pub dir: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    pub limit: Duration,
}

impl Call {
    /// The value of an environment variable of the call.
    pub fn var(&self, name: &str) -> Option<String> {
        self.env.iter().find(|(k, _)| k == name).map(|(_, v)| v.to_string_lossy().into_owned())
    }
}

/// The fake; a clone is the same fake (the test and the starter of the server share it).
#[derive(Clone, Default)]
pub struct Fake(Arc<Inner>);

#[derive(Default)]
pub struct Inner {
    steps: Mutex<VecDeque<Step>>,
    /// done when the steps are used up
    otherwise: Option<Step>,
    calls: Mutex<Vec<Call>>,
}

impl Fake {
    /// The steps of the next calls of `lualatex` and `biber`, in order.
    pub fn scripted(steps: Vec<Step>) -> Fake {
        Fake(Arc::new(Inner { steps: Mutex::new(steps.into()), ..Inner::default() }))
    }

    /// Every call of `lualatex` and `biber` does `step`.
    pub fn always(step: Step) -> Fake {
        Fake(Arc::new(Inner { otherwise: Some(step), ..Inner::default() }))
    }

    pub fn calls(&self) -> Vec<Call> {
        self.0.calls.lock().unwrap().clone()
    }

    /// The names of the programs that were run, in order, without `kpsewhich`.
    pub fn programs(&self) -> Vec<String> {
        self.calls().into_iter().map(|c| c.program).filter(|p| p != "kpsewhich").collect()
    }
}

impl Programs for Fake {
    fn run(&self, program: &str, args: &[OsString], dir: &Path, env: &[(OsString, OsString)], limit: Duration, _cancel: &AtomicBool) -> io::Result<Ran> {
        self.0.calls.lock().unwrap().push(Call { program: program.to_string(), args: args.iter().map(|a| a.to_string_lossy().into_owned()).collect(), dir: dir.to_path_buf(), env: env.to_vec(), limit });
        if program == "kpsewhich" {
            return Ok(exited(0, ""));
        }
        let step = self.0.steps.lock().unwrap().pop_front();
        match (step, &self.0.otherwise) {
            (Some(step), _) => step(dir),
            (None, Some(step)) => step(dir),
            (None, None) => Err(io::Error::other("the script of the fake has no step left")),
        }
    }
}

pub fn exited(code: i32, tail: &str) -> Ran {
    Ran { ending: RanEnding::Exited(Some(code)), tail: tail.to_string() }
}

/// A run of LuaLaTeX that writes `main.log` with `log` and the other `files`, and exits with `code`.
pub fn lua(log: &'static str, files: &'static [(&'static str, &'static str)], code: i32) -> Step {
    Box::new(move |dir| {
        std::fs::write(dir.join("main.log"), log)?;
        for (name, text) in files {
            std::fs::write(dir.join(name), text)?;
        }
        Ok(exited(code, ""))
    })
}

/// A run of biber that says `tail` and exits with `code`.
pub fn biber(code: i32, tail: &'static str) -> Step {
    Box::new(move |_| Ok(exited(code, tail)))
}

/// The log of a good run of two pages.
pub const GOOD_LOG: &str = "This is LuaTeX, Version 1.18.0\nOutput written on main.pdf (2 pages, 20 bytes).\n";

/// A good run: the log and a PDF of 20 bytes.
pub fn good() -> Step {
    lua(GOOD_LOG, &[("main.pdf", "%PDF-1.5 fake pdf ....")], 0)
}
