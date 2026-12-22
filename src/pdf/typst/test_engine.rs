//! A real Typst engine for the tests of the export (ADR-0073, #1026): the helper of the add-on (`shale_addon_typst`, a dev-dependency) served in process over the pipe transport,
//! behind a ticket as the window and the command line make one. The tests of the writer's output that compile it use this, so what they check is still what Typst makes of it.
#![cfg(test)]

use super::compile::{Compiled, Engine, Input, Slot};
use crate::busy::Cancel;
use crate::extension::engine::call::Ticket;
use crate::extension::engine::folder::InputFolder;
use crate::extension::launch::InProcessPipes;
use crate::typst_engine::AddonEngine;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The engine of one export, with a new one for each further try: its folders are made below `data_root`, which the test owns.
pub(crate) fn slot(data_root: &Path) -> Slot {
    let root = data_root.to_path_buf();
    Slot::renewed(engine(&root), move || Ok(engine(&root)))
}

fn engine(data_root: &Path) -> AddonEngine {
    let folder = InputFolder::create(data_root).unwrap_or_else(|e| panic!("the folder of the compile: {e}"));
    let launcher = Box::new(InProcessPipes::new(|reader, writer| {
        if let Err(e) = shale_addon_typst::server::serve(reader, writer) {
            eprintln!("the Typst add-on ended: {e}");
        }
    }));
    // (the host refuses a helper that says hello with another id than the add-on it started: this one is the Typst add-on)
    let mut engine = crate::extension::engine::testkit::engine(60, 2000, 512 << 20);
    engine.addon = shale_addon_typst::ID.into();
    crate::typst_engine::engine_of(Ticket::new(engine, folder, launcher))
}

/// What one compile was given (the text of `main.typ`) and the PDF it made.
pub(crate) type Runs = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// [`slot`], with every compile noted.
pub(crate) fn recorded(data_root: &Path) -> (Slot, Runs) {
    struct Recorded(AddonEngine, Runs);
    impl Engine for Recorded {
        fn compile(self: Box<Self>, input: &Input<'_>, cancel: &Cancel) -> Result<Compiled, Vec<String>> {
            let Recorded(engine, runs) = *self;
            let done = Box::new(engine).compile(input, cancel)?;
            runs.lock().unwrap().push((input.source.to_string(), done.pdf.clone()));
            Ok(done)
        }
    }
    let runs = Runs::default();
    let (root, noted) = (data_root.to_path_buf(), runs.clone());
    let slot = Slot::renewed(Recorded(engine(&root), runs.clone()), move || Ok(Recorded(engine(&root), noted.clone())));
    (slot, runs)
}

/// An engine that owns its data folder, removed when the compile is over or the engine is dropped: for a test that makes the options of an export in one expression.
pub(crate) fn fresh() -> Slot {
    struct Owned {
        _dir: test_dir::TestDir,
        inner: Box<dyn Engine>,
    }
    impl Engine for Owned {
        fn compile(self: Box<Self>, input: &Input<'_>, cancel: &Cancel) -> Result<Compiled, Vec<String>> {
            let Owned { _dir, inner } = *self;
            inner.compile(input, cancel)
        }
    }
    let dir = test_dir::TestDir::new("typst-engine");
    let inner = slot(dir.path()).take().unwrap_or_else(|| panic!("a new slot has its engine"));
    Slot::new(Owned { _dir: dir, inner })
}
