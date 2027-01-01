//! The layer between the note and the text box (EDIT-242, EDIT-240, ADR-0035 step 3, #399): outside `src/editor/view.rs`
//! the note editor neither loads or stores the state of its text box (`TextEditState`: the selection in chars of the box's
//! text) nor reads the text of its galley (`galley.job.text`: the box's text, which is a slice of the note). A position that
//! crosses between the note and the box is converted in one place; code that reads the box directly would be right only as long
//! as the box shows the whole note.
//!
//! The scan reads the production code of `src/` (not test files, not `#[cfg(test)]` items, comments and strings blanked; the
//! scanner of `tests/rs_scan`). A file may use a word if it is on the list below with the reason: it works on another text box
//! (not the note editor) or on a galley that is not the note's. The list may only shrink: a file on it that no longer has the
//! word fails the test, so that the entry is deleted.

mod rs_scan;

use rs_scan::{functions, production_sources, top_level_modules};
use std::path::PathBuf;

/// Files that use a `TextEditState`, with the text box they use it for. None of them is the note editor.
const STATE: &[(&str, &str)] = &[
    ("src/chat/composer/ui.rs", "the message composer of the chat"),
    ("src/clickable.rs", "only asks whether the focused thing in an open list box is a text field (UX-004); never the note editor"),
    ("src/draw_editor/text.rs", "the text of a drawing being edited"),
    ("src/field_select.rs", "selects all the text of a one-line field: the palette, the search box, a lane rename, the find bar; never the note editor"),
    ("src/file_drag/ui.rs", "the body of a mail being composed"),
    ("src/formula_builder/dialog.rs", "the field of the formula builder"),
    ("src/mail/compose_ui.rs", "the fields of a mail being composed"),
    ("src/mail/view.rs", "the mail's own text fields"),
    ("src/search_form/complete.rs", "the completion of a search field"),
    ("src/secrets.rs", "the secret fields"),
    ("src/table_grid.rs", "the text box of a table cell being edited"),
    ("src/text_menu.rs", "keeps the selection of a dialog field while its right-click menu is open (NAV-081); never the note editor"),
];

/// Files that read `galley.job.text`, with the galley they read. None of them is the galley of the note editor.
const GALLEY_TEXT: &[(&str, &str)] = &[
    ("src/galley_index.rs", "indexes a galley: the layer builds it from the note's"),
    ("src/reader.rs", "the reading view's own galleys"),
    ("src/reader_find.rs", "the matches of the find bar in the reading view's galley"),
    ("src/table.rs", "the galleys of the cells of a table"),
    ("src/text_select.rs", "text to read (reading view, chat, mail) that can be selected: where its links and formulas start"),
    ("src/task_box.rs", "paints the boxes in any galley (the note's, a search hit's): the editor passes the view's galley"),
];

const LAYER: &str = "src/editor/view.rs";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The files of `src/` whose production code has `word`, sorted.
fn files_with(word: &str) -> Vec<String> {
    let mut found: Vec<String> = production_sources(&root(), "src").into_iter().filter(|s| s.code.contains(word)).map(|s| s.rel).collect();
    found.sort();
    found
}

fn check(word: &str, allowed: &[(&str, &str)]) {
    let found = files_with(word);
    let outside: Vec<&String> = found.iter().filter(|f| f.as_str() != LAYER && !allowed.iter().any(|(a, _)| a == f)).collect();
    assert!(
        outside.is_empty(),
        "`{word}` is used outside the layer between the note and the text box ({LAYER}) by {outside:?}: go through `View` or `Sel` (EDIT-242), or, for another text box than the note editor's, add the file to the list of tests/editor_layer.rs with the reason"
    );
    let stale: Vec<&str> = allowed.iter().map(|(a, _)| *a).filter(|a| !found.iter().any(|f| f == a)).collect();
    assert!(stale.is_empty(), "{stale:?} no longer use `{word}`: delete them from the list of tests/editor_layer.rs");
}

// spec: EDIT-242
#[test]
fn edit_242_the_state_and_the_text_of_the_text_box_are_read_only_in_the_layer() {
    check("TextEditState", STATE);
    check("galley.job.text", GALLEY_TEXT);
    assert!(files_with("TextEditState").iter().any(|f| f == LAYER) && files_with("galley.job.text").iter().any(|f| f == LAYER), "the layer is where the scan expects it");
}

// spec: EDIT-242
#[test]
fn edit_242_the_scan_sees_a_use_and_ignores_comments_strings_and_tests() {
    let code =
        rs_scan::clean("fn f(x: &T) {\n    // TextEditState in a comment\n    let s = \"galley.job.text\";\n    let t = x.galley.job.text.len();\n}\n#[cfg(test)]\nmod tests {\n    fn g(x: &T) { let _ = TextEditState::load(); }\n}\n");
    assert!(code.contains("galley.job.text"), "a use in code is seen");
    assert!(!code.contains("TextEditState"), "a comment and a test are not: {code}");
    assert_eq!(code.matches("galley.job.text").count(), 1, "a string is not: {code}");
    let found = functions(&code);
    assert_eq!(found.iter().map(|f| (f.name.as_str(), f.line, f.code_lines, f.signature.as_str())).collect::<Vec<_>>(), [("f", 1, 4, "(x:&T)")], "the function of the test code is not seen");
    assert!(top_level_modules(&root()).iter().any(|m| m == "editor"), "the tree is found");
}
