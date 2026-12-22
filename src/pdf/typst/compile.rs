//! Compile Typst source to a PDF by an engine add-on (TYP-003, ADR-0053, ADR-0073, #1026): the export makes `main.typ` and what it reads, and hands them to the engine of its
//! options, which puts them into the read-only input folder of one compile (EXT-223) and has the Typst add-on turn them into one PDF in a sandbox, with a time limit it is ended at
//! (EXT-224, EXT-225). The writer, the pictures, the packages and the fonts are the export's (it chooses them, checks them and says what could not be read); the engine gets exactly
//! these and nothing else. A package of Typst Universe is never fetched by the add-on: the packages a template of the catalogue imports are given by the host (TYP-010).
//!
//! The engine is a trait of this module and its implementation is the shell's (`typst_engine`, which knows the add-ons): the export does not use another feature.

use super::fonts::FontFile;
use super::packages::{Entry, Store};
use crate::busy::Cancel;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What a compile gives back.
pub struct Compiled {
    pub pdf: Vec<u8>,
    pub pages: usize,
    pub warnings: Vec<String>,
}

/// Where the bytes of a file of the compile come from: the host writes them (`main.typ`, the bibliography, a diagram, a font Shale brings), or it is a file of the host that is
/// linked into the folder and not copied (a picture, a font of the person's, EXT-223).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Text(Vec<u8>),
    Host(PathBuf),
}

#[cfg(test)]
impl Item {
    /// The bytes of a file the host wrote (a test looks at what the writer made).
    pub(crate) fn text(&self) -> &[u8] {
        match self {
            Item::Text(bytes) => bytes,
            Item::Host(path) => panic!("{} is a file of the host", path.display()),
        }
    }
}

/// The files of one compile by their names in the folder (`/` between the parts), in the order of the names.
pub type Files = BTreeMap<String, Item>;

/// A package of Typst Universe that the document imports, installed in the host's folder of packages (TYP-010).
pub struct Package {
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
}

/// What the engine compiles: `main.typ`, the files next to it, the fonts below `fonts/`, the packages, and the day `datetime.today()` is.
pub struct Input<'a> {
    pub source: &'a str,
    pub files: &'a Files,
    pub fonts: &'a [FontFile],
    pub packages: Vec<Package>,
    /// the local date, `YYYY-MM-DD`: the other exports use the local day too
    pub today: String,
}

/// An engine that compiles one input to a PDF (EXT-221). It is used once: it owns what the compile needs and removes it when it is done. Its errors are the messages of the
/// compiler, or why the add-on could not do it; a cancel is the message of the export that was stopped (SEC-089).
pub trait Engine: Send {
    fn compile(self: Box<Self>, input: &Input<'_>, cancel: &Cancel) -> Result<Compiled, Vec<String>>;
}

/// An engine on its way to the worker that compiles: the options of an export are cloned and each engine compiles once, so the first to [`Slot::take`] it gets it. A reading that
/// is made again (DATA-040) asks for [`Slot::ready`] at the start of each try.
#[derive(Clone)]
pub struct Slot(Arc<Mutex<Held>>);

struct Held {
    engine: Option<Box<dyn Engine>>,
    /// how the engine of a further try is made; none: there is only the one
    again: Option<Make>,
}

type Make = Box<dyn FnMut() -> Result<Box<dyn Engine>, String> + Send>;

impl Slot {
    /// The one engine, for one compile (a benchmark or a test; the exports use [`Slot::renewed`]).
    #[cfg(any(test, feature = "bench"))]
    pub fn new(engine: impl Engine + 'static) -> Slot {
        Slot(Arc::new(Mutex::new(Held { engine: Some(Box::new(engine)), again: None })))
    }

    /// `first`, and `again` for the engine of each further try of the export.
    pub fn renewed<E: Engine + 'static>(first: E, mut again: impl FnMut() -> Result<E, String> + Send + 'static) -> Slot {
        let again: Make = Box::new(move || again().map(|e| Box::new(e) as Box<dyn Engine>));
        Slot(Arc::new(Mutex::new(Held { engine: Some(Box::new(first)), again: Some(again) })))
    }

    /// An engine for the next compile: a new one when the last was taken. `Err` says why none could be made.
    pub fn ready(&self) -> Result<(), String> {
        let mut held = self.held();
        if held.engine.is_none() {
            if let Some(make) = held.again.as_mut() {
                held.engine = Some(make()?);
            }
        }
        Ok(())
    }

    /// The engine, once; none when it was taken.
    pub fn take(&self) -> Option<Box<dyn Engine>> {
        self.held().engine.take()
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Slot")
    }
}

/// Everything one compile is made of.
pub struct Job<'a> {
    /// the file `main.typ`
    pub source: String,
    pub files: Files,
    /// the fonts the export chose (TYP-008), below `fonts/`
    pub fonts: &'a [FontFile],
    /// the template of the catalogue the document imports, with the folder its packages are installed in (TYP-010, TYP-011)
    pub packages: Option<(&'a Store, &'a Entry)>,
    pub cancel: Option<&'a Cancel>,
    /// the engine that compiles it (EXT-221)
    pub engine: Option<&'a Slot>,
}

/// What the export says when it has no engine to compile with (a window or a command that made none).
const NO_ENGINE: &str = "The Typst add-on is not ready: close this dialog and try again";

/// Compile the job to a PDF. The errors are the messages of the compiler, or why the add-on could not do it.
pub fn pdf(job: Job<'_>) -> Result<Compiled, Vec<String>> {
    let engine = job.engine.and_then(Slot::take).ok_or_else(|| vec![NO_ENGINE.to_string()])?;
    let packages = job.packages.map(|(store, entry)| entry.packages().map(|p| Package { name: p.name.clone(), version: p.version.clone(), dir: store.dir(p) }).collect()).unwrap_or_default();
    let (y, m, d) = crate::time::civil_from_days(crate::time::today());
    let input = Input { source: &job.source, files: &job.files, fonts: job.fonts, packages, today: format!("{y:04}-{m:02}-{d:02}") };
    engine.compile(&input, &job.cancel.cloned().unwrap_or_default())
}
