//! The notes that the built-in Zammad (`src/zammad/`) wrote for the cases of `compare_tests`, as golden files (EXT-097, #1020: the notes of the add-on
//! are byte for byte those of the built-in Zammad). A case calls [`check`] once for each note it renders; the file is
//! `golden/<test name>-<n>.md`, `n` counting the calls of the test. The files were made from the renderer of `src/zammad/note.rs` and `people.rs` before they were deleted.

#![cfg(test)]

use std::cell::Cell;
use std::path::{Path, PathBuf};

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

/// The file of the next note of the running test.
fn next_file() -> PathBuf {
    let thread = std::thread::current();
    let name = thread.name().and_then(|n| n.rsplit("::").next()).filter(|n| *n != "main").expect("a golden file is named by the test, which runs in a thread of its own");
    let n = CALLS.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("addons").join("layout_note").join("golden").join(format!("{name}-{n:02}.md"))
}

/// Asserts that `got` has the bytes of the next golden file of the running test.
pub fn check(got: &str) {
    let path = next_file();
    let want = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("golden file {}: {e}", path.display()));
    assert_eq!(got, want, "the bytes of {} (the note of the built-in renderer)", path.display());
}
