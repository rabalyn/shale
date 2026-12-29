//! The gate of the dialogs (DATA-036, #1519): a dialog that holds typed text, or input that is never written, is not replaced by another dialog without a word. The
//! one place that shows a dialog is `ShaleApp::open_modal` (and the few functions beside it) in `src/app/dialog_text.rs`; `modals()` in `src/panels.rs` takes the
//! dialog out for its frame and puts it back through the same file. This test reads the production code of `src/` and fails when any other file writes
//! `ShaleApp::modal` with a dialog, or takes or replaces it, so that a new dialog cannot skip the gate. Closing (`modal = None`) is free.
//!
//! What the scan reads: the production code (comments, strings and test code are gone, `tests/rs_scan/mod.rs`), a line at a time with its spaces taken out. What it cannot
//! see: a write through a helper in another file that is named in `ALLOWED` (they are the gate), a write split over two lines, and a `Modal` kept in another field.

mod rs_scan;

use rs_scan::{functions, production_sources, top_level_modules};
use std::path::PathBuf;

/// The files that may write `modal`: the gate, and `modals()`, which takes the dialog out of the field to draw it.
const ALLOWED: &[&str] = &["src/app/dialog_text.rs", "src/panels.rs"];

/// What no other file may write (spaces taken out).
const FORBIDDEN: &[&str] = &["modal=Some(", "modal.take()", "modal.take_if(", "modal.replace(", "modal.insert(", "modal.get_or_insert", "mem::take(&mutself.modal", "mem::replace(&mutself.modal", "mem::swap(&mutself.modal"];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

// spec: DATA-036
#[test]
fn data_036_only_the_gate_shows_a_dialog() {
    let mut found = Vec::new();
    for source in production_sources(&root(), "src") {
        if ALLOWED.contains(&source.rel.as_str()) {
            continue;
        }
        for (n, line) in source.code.lines().enumerate() {
            let squeezed: String = line.chars().filter(|c| !c.is_whitespace()).collect();
            if let Some(bad) = FORBIDDEN.iter().find(|p| squeezed.contains(**p)) {
                found.push(format!("{}:{}: `{bad}`", source.rel, n + 1));
            }
        }
    }
    assert!(found.is_empty(), "show a dialog with `ShaleApp::open_modal` (src/app/dialog_text.rs), which refuses while an open dialog holds text (#1519):\n{}", found.join("\n"));
}

// spec: DATA-036
#[test]
fn data_036_the_gate_files_are_where_the_list_says() {
    // a file that is gone, or renamed, would let the list pass for nothing
    for rel in ALLOWED {
        assert!(root().join(rel).is_file(), "{rel}");
    }
    let sources = production_sources(&root(), "src");
    let gate = sources.iter().find(|s| s.rel == "src/app/dialog_text.rs").expect("the gate is production code");
    let open = functions(&gate.code).into_iter().find(|f| f.name == "open_modal" && f.code_lines > 0).expect("the gate has a function `open_modal` with a body");
    assert!(open.signature.starts_with("(&mutself,next:Modal"), "`open_modal` (src/app/dialog_text.rs:{}) takes the app and the dialog: {}", open.line, open.signature);
    let modules = top_level_modules(&root());
    assert!(["app", "panels"].iter().all(|m| modules.iter().any(|x| x == m)), "the modules of the gate are part of a normal build");
}
