//! A real Typst engine for the tests of the export (ADR-0073, #1026): the helper of the add-on (`shale_addon_typst`, a dev-dependency) served in process over the pipe transport,
//! behind a ticket as the window and the command line make one. The tests of the writer's output that compile it use this, so what they check is still what Typst makes of it.
#![cfg(test)]

use super::compile::{Compiled, Engine, Input, Slot};
use crate::busy::Cancel;
use crate::extension::engine::call::Ticket;
use crate::extension::engine::folder::InputFolder;
use crate::extension::launch::InProcessPipes;
use std::path::Path;

/// The engine of one compile: its folders are made below `data_root`, which the test owns.
pub(crate) fn slot(data_root: &Path) -> Slot {
    let folder = InputFolder::create(data_root).unwrap_or_else(|e| panic!("the folder of the compile: {e}"));
    let launcher = Box::new(InProcessPipes::new(|reader, writer| {
        if let Err(e) = shale_addon_typst::server::serve(reader, writer) {
            eprintln!("the Typst add-on ended: {e}");
        }
    }));
    // (the host refuses a helper that says hello with another id than the add-on it started: this one is the Typst add-on)
    let mut engine = crate::extension::engine::testkit::engine(60, 2000, 512 << 20);
    engine.addon = shale_addon_typst::ID.into();
    crate::typst_engine::slot_of(Ticket::new(engine, folder, launcher))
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
