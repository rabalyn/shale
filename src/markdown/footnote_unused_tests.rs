//! Footnote definitions that nothing uses (EDIT-319): found, and said in the exports that leave them out.

use super::export_embeds::expand;
use super::export_prep::{begin, check_footnotes, finish, quietly, take_footnote_notices};
use super::footnote_unused::*;
use crate::vault::Vault;
use std::path::Path;

fn labels(text: &str) -> Vec<(String, usize)> {
    unused(text).into_iter().map(|u| (u.label, u.line)).collect()
}

// spec: EDIT-319
#[test]
fn edit_319_a_definition_that_no_mark_reaches_is_unused_with_its_line_and_chains_count() {
    assert_eq!(labels("a[^1]\n\n[^1]: x\n\n[^9]: unused words\n"), [("9".to_string(), 4)]);
    // used only by an unused definition: unused too; used by a used one: used
    assert_eq!(labels("a[^1]\n\n[^1]: x[^2]\n\n[^2]: in\n\n[^7]: seven [^8]\n\n[^8]: eight\n"), [("7".to_string(), 6), ("8".to_string(), 8)]);
    // a circle that nothing outside reaches
    assert_eq!(labels("a\n\n[^1]: one [^2]\n\n[^2]: two [^1]\n").len(), 2);
    // CRLF and umlauts
    assert_eq!(labels("ä[^ö]\r\n\r\n[^ö]: x\r\n\r\n[^ü]: y\r\n"), [("ü".to_string(), 4)]);
    // none at all
    assert!(unused("plain text\n").is_empty() && unused("a[^1]\n\n[^1]: x\n").is_empty());
}

// spec: EDIT-319
#[test]
fn edit_319_a_mark_in_code_or_in_a_comment_does_not_count_and_one_in_an_inline_footnote_does() {
    assert_eq!(labels("`[^1]`\n\n```\n[^1]\n```\n\n<!-- [^1] -->\n\n%% [^1] %%\n\n[^1]: x\n").len(), 1);
    assert!(unused("claim^[see [^1]]\n\n[^1]: x\n").is_empty());
    // the first definition of a label counts, the others are unused
    assert_eq!(labels("a[^1]\n\n[^1]: first\n\n[^1]: second\n\n[^1]: third\n"), [("1".to_string(), 4), ("1".to_string(), 6)]);
    // a mark that is skipped (the website: inside an HTML block) does not count
    let text = "<div>\nx[^1]\n</div>\n\n[^1]: x\n";
    assert!(unused(text).is_empty());
    assert_eq!(unused_where(text, &|at| text[..at].matches('\n').count() == 1).len(), 1);
}

// spec: EDIT-319
#[test]
fn edit_319_a_wide_chain_of_definitions_is_read_once() {
    let n = 3000;
    let mut text = String::from("start[^0]\n\n");
    for i in 0..n {
        text.push_str(&format!("[^{i}]: link [^{}]\n\n", i + 1));
    }
    // the last mark has no definition: all of them are used through the chain
    assert!(unused(&text).is_empty());
    text.push_str("[^lone]: nobody\n");
    assert_eq!(unused(&text).len(), 1);
}

fn vault_with(tag: &str, notes: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(tag);
    for (n, t) in notes {
        std::fs::write(d.join(n), t).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

// spec: EDIT-319
#[test]
fn edit_319_the_notice_names_note_label_and_line_once_per_note_and_never_the_words() {
    let host = "a[^1]\n\n![[E]]\n\n![[E]]\n\n[^1]: used\n\n[^9]: SECRETWORDS\n";
    let e = "e\n\n[^5]: more SECRETWORDS\n";
    let (v, _d) = vault_with("fn-319-notice", &[("Host.md", host), ("E.md", e)]);
    begin();
    expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All);
    let said = take_footnote_notices();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said.contains(&"“Host.md”: footnote “9” (line 9) is not used and is left out".to_string()), "{said:?}");
    // the note that is embedded twice is said once
    assert!(said.contains(&"“E.md”: footnote “5” (line 3) is not used and is left out".to_string()), "{said:?}");
    assert!(said.iter().all(|w| !w.contains("SECRETWORDS") && !w.contains("shale-embed")), "{said:?}");
    assert!(take_footnote_notices().is_empty(), "taken once");
    // a quiet reading says nothing, and `begin` clears what an export left behind
    begin();
    quietly(|| expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All));
    assert!(take_footnote_notices().is_empty());
    expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All);
    begin();
    assert!(take_footnote_notices().is_empty(), "never reaches the next export");
    // the built-in PDF and the channel of the other notices never show it
    expand(&v, Path::new("Host.md"), host, crate::markdown::export_scope::Scope::All);
    let mut warnings = Vec::new();
    finish(&mut warnings).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
}

// spec: EDIT-319
#[test]
fn edit_319_the_line_is_left_out_when_the_person_s_versions_were_taken_out_and_the_stored_text_is_read() {
    check_footnotes("", "Empty.md");
    begin();
    let text = "# T\n\n<!-- shale: mine -->\nPRIVATE\n<!-- /shale: mine -->\n\n[^3]: nobody\n";
    check_footnotes(text, "Note.md");
    check_footnotes(text, "Note.md");
    let said = take_footnote_notices();
    assert_eq!(said, ["“Note.md”: footnote “3” is not used and is left out"]);
    // a definition that only a mark of a comment or of the person's version used is unused
    begin();
    check_footnotes("<!-- shale: mine -->\nx[^3]\n<!-- /shale: mine -->\n\n[^3]: y\n", "Mine.md");
    assert_eq!(take_footnote_notices().len(), 1);
    // a note with no definition says nothing
    check_footnotes("plain\n", "Plain.md");
    assert!(take_footnote_notices().is_empty());
}

// spec: EDIT-319
#[test]
fn edit_319_a_mark_in_a_comment_uses_nothing_and_a_definition_in_one_is_not_named() {
    begin();
    check_footnotes("a\n\n<!-- x[^3]\n[^4]: hidden -->\n%%[^3]%%\n\n[^3]: words\n", "Note.md");
    assert_eq!(take_footnote_notices(), ["“Note.md”: footnote “3” (line 7) is not used and is left out"]);
}
