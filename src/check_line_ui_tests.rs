//! Shale's check line in the editor's Markdown preview (EDIT-466): one short row with its label, the line in full where the cursor is, the text never changes.

use crate::own::line::{attach, Entry};
use crate::page_break_ui_tests::W;
use std::path::Path;

const LABEL: &str = "Shale's check line";

/// The rows of the laid-out note that have a visible glyph of the check line's `<`, and how many rows there are.
fn rows(w: &W) -> (bool, usize) {
    let (galley, _) = w.app.tabbar.tabs[w.app.tabbar.active].editor.last_layout().expect("laid out");
    (w.shows_html(), galley.rows.len())
}

fn labels(w: &mut W) -> usize {
    w.look().0.iter().filter(|(t, _)| t == LABEL).count()
}

// spec: EDIT-466
#[test]
fn edit_466_the_check_line_is_one_short_row_and_in_full_where_the_cursor_is() {
    let entries: Vec<Entry> = (0..30).map(|i| Entry::new(&format!("part{i}"), "0123456789abcdef")).collect();
    let note = attach("intro\n\nbody\n\nmore\n\nlast words\n", &entries);
    let mut w = W::new("checkline", &note);
    // without the preview the line is as written, over several rows
    let (shown, raw_rows) = rows(&w);
    assert!(shown && labels(&mut w) == 0, "raw editor");
    w.app.cfg.live_preview = true;
    w.hl.frames(&mut w.app, 3);
    let (shown, short_rows) = rows(&w);
    assert!(!shown && short_rows < raw_rows, "hidden and short: {short_rows} of {raw_rows}");
    assert_eq!(labels(&mut w), 1);
    w.cursor_in("shale: check");
    assert!(rows(&w).0, "in full with the cursor in it");
    assert_eq!(labels(&mut w), 0);
    w.cursor_in("intro");
    assert!(!rows(&w).0);
    assert_eq!(labels(&mut w), 1);
    assert_eq!(w.app.notes.get(Path::new("A.md")).unwrap().text, note, "display only");
}

// spec: EDIT-466
#[test]
fn edit_466_a_check_line_in_a_code_block_is_code() {
    let line = attach("x\n", &[Entry::new("a", "0123456789abcdef")]);
    let line = line.lines().find(|l| l.contains("shale: check")).unwrap();
    let mut w = W::new("checkline-code", &format!("intro\n\nbody\n\n```\n{line}\n```\n\nend\n"));
    w.app.cfg.live_preview = true;
    w.hl.frames(&mut w.app, 3);
    assert!(w.shows_html() && labels(&mut w) == 0);
}
