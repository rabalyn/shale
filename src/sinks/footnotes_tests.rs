//! ADDON-045: a sink is told which footnotes of a note it is not sent (a definition nobody uses) or may not show (a footnote mark inside a footnote), with the footnote and
//! its line and never a word of it; the tree itself is the one `sink_doc::build` makes.

use super::footnotes::line_of;
use crate::sink_doc::{build, FileTarget, Targets};
use crate::sinks::choose::DocInputs;
use shale_source_protocol::doc::Doc;
use std::collections::HashSet;
use std::path::Path;

struct NoTargets;

impl Targets for NoTargets {
    fn page(&mut self, _: &str) -> Option<String> {
        None
    }

    fn file(&mut self, _: &str) -> Option<FileTarget> {
        None
    }

    fn drawn(&mut self, _: u32) -> bool {
        false
    }
}

/// The tree and the warnings that a push of `note` makes (`sink_doc::make_json`), and the tree that `build` makes of the same note.
fn push(note: &str) -> (Doc, Vec<String>, Doc) {
    let dir = test_dir::TestDir::new("sink-footnotes");
    std::fs::write(dir.join("A.md"), "x").unwrap();
    let vault = crate::vault::Vault::open(&dir).unwrap();
    let (notes, files, drawn): (HashSet<String>, HashSet<String>, HashSet<u32>) = Default::default();
    let inputs = DocInputs { notes: &notes, files: &files, held: &HashSet::new(), drawn: &drawn, page_keys: &[] };
    let (json, warnings) = crate::sink_doc::make_json(&vault, Path::new("A.md"), note, &inputs);
    let made = build(note, &[], &mut NoTargets).doc;
    (serde_json::from_slice(&json).unwrap(), warnings, made)
}

/// The warnings about footnotes of a push of `note`; the tree is the one `build` makes, and no word of a footnote or of a comment is in a warning.
fn told(note: &str) -> Vec<String> {
    let (doc, warnings, made) = push(note);
    assert_eq!(doc, made, "the tree is not changed by the notice: {note:?}");
    let all = warnings.join("\n");
    for secret in ["COMMENTWORDS", "FOOTWORDS", "MINEWORDS"] {
        assert!(!all.contains(secret), "{secret} is in the warnings {warnings:?}");
    }
    // (the count of those that are not named, "3 more footnotes …", is one of them)
    warnings.into_iter().filter(|w| w.starts_with("footnote ") || w.contains(" more footnotes ")).collect()
}

fn ids(note: &str) -> Vec<String> {
    push(note).0.footnotes.into_iter().map(|f| f.id).collect()
}

// spec: ADDON-045
#[test]
fn addon_045_a_definition_nobody_uses_is_named_with_its_line_and_is_not_in_the_tree() {
    let note = "# T\n\nText[^1]\n\n[^1]: used\n[^3]: nobody uses this FOOTWORDS\n";
    assert_eq!(told(note), ["footnote “3” (line 6) is not used and is not sent"]);
    assert_eq!(ids(note), ["1"]);
}

// spec: ADDON-045
#[test]
fn addon_045_a_footnote_mark_inside_a_used_footnote_names_the_inner_and_the_outer_footnote() {
    let note = "Text[^1]\n\n[^1]: outer FOOTWORDS has [^2] inside\n[^2]: inner\n";
    assert_eq!(told(note), ["footnote “2” is used inside footnote “1” (line 3): the page may not show it there"]);
    assert_eq!(ids(note), ["1", "2"]);
    // a mark that is twice in the outer footnote is told once
    let twice = "Text[^1]\n\n[^1]: has [^2] and [^2] again\n[^2]: inner\n";
    assert_eq!(told(twice).len(), 1);
    // a mark in an inline footnote of a definition is a mark inside the footnote too
    let inline = "Text[^1]\n\n[^1]: has ^[an inline one with [^2]]\n[^2]: inner\n";
    assert_eq!(told(inline), ["footnote “2” is used inside footnote “1” (line 3): the page may not show it there"]);
}

// spec: ADDON-045
#[test]
fn addon_045_the_line_is_the_line_of_the_note_after_a_version_of_the_person_and_a_comment_over_several_lines() {
    let note = "Text[^1]\n\n<!-- shale: mine -->\nMINEWORDS one\nmine two\n<!-- /shale: mine -->\n\n%% a comment COMMENTWORDS\nover lines %%\n\n[^1]: used [^2]\n[^2]: inner\n[^4]: unused\n";
    assert_eq!(told(note), ["footnote “4” (line 13) is not used and is not sent", "footnote “2” is used inside footnote “1” (line 11): the page may not show it there"]);
    // a byte order mark moves no line
    assert_eq!(told("\u{feff}Text[^1]\n\n[^1]: used\n[^2]: unused\n"), ["footnote “2” (line 4) is not used and is not sent"]);
}

// spec: ADDON-045
#[test]
fn addon_045_a_mark_only_in_a_comment_uses_nothing_and_neither_words_are_in_the_warning() {
    let note = "Text %%see[^9] COMMENTWORDS%% more\n\n[^9]: FOOTWORDS not used\n";
    assert_eq!(told(note), ["footnote “9” (line 3) is not used and is not sent"]);
    assert!(ids(note).is_empty());
}

// spec: ADDON-045
#[test]
fn addon_045_a_definition_in_a_comment_or_in_a_version_is_never_named() {
    let note = "Text\n\n%%\n[^5]: in a comment COMMENTWORDS\n%%\n\n<!-- shale: mine -->\n[^6]: in a version MINEWORDS\n<!-- /shale: mine -->\n";
    assert!(told(note).is_empty());
}

// spec: ADDON-045
#[test]
fn addon_045_a_footnote_that_names_itself_loses_no_word_and_gets_no_warning() {
    let note = "Text[^1]\n\n[^1]: loops back to [^1] itself\n";
    assert!(told(note).is_empty());
    assert_eq!(ids(note), ["1"]);
}

// spec: ADDON-045
#[test]
fn addon_045_marks_in_code_and_formulas_are_none() {
    let note = "Text[^1] and [^2]\n\n[^1]: has `[^2]` and $a[^2]$ here\n\n[^2]: inner\n\n```\n[^7]: in a fence\n```\n";
    assert!(told(note).is_empty());
}

// spec: ADDON-045
#[test]
fn addon_045_a_note_without_footnotes_or_with_only_used_ones_says_nothing() {
    assert!(told("# T\n\ntext\n").is_empty());
    assert!(told("Text[^1] and [^2]\n\n[^1]: one\n[^2]: two\n").is_empty());
}

// spec: ADDON-045
#[test]
fn addon_045_of_a_repeated_label_the_first_definition_counts_and_the_others_are_unused() {
    let note = "A[^1]\n\n[^1]: first\n[^1]: second FOOTWORDS\n";
    assert_eq!(told(note), ["footnote “1” (line 4) is not used and is not sent"]);
}

// spec: ADDON-045
#[test]
fn addon_045_no_line_is_named_when_the_texts_do_not_agree_on_the_definitions_of_a_label() {
    use crate::markdown::find_footnotes;
    let stored = find_footnotes("[^1]: a\n[^1]: b\n[^2]: c\n").defs;
    let gated = find_footnotes("[^1]: b\n[^2]: c\n").defs;
    assert_eq!(line_of(&stored, &gated, 0), None, "two definitions of the label there, one here");
    assert_eq!(line_of(&stored, &gated, 1), Some(3));
    assert_eq!(line_of(&stored, &stored, 1), Some(2), "the second of a label is the second");
}

// spec: ADDON-045
#[test]
fn addon_045_many_footnotes_are_named_first_and_then_counted() {
    let mut unused = String::from("Text\n\n");
    for n in 1..=8 {
        unused.push_str(&format!("[^u{n}]: x\n"));
    }
    let said = told(&unused);
    assert_eq!(said.len(), 6, "{said:?}");
    assert_eq!(said[0], "footnote “u1” (line 3) is not used and is not sent");
    assert_eq!(said[5], "3 more footnotes are not used and are not sent");
    let mut nested = String::from("Text[^1]\n\n[^1]:");
    let labels = ["a", "b", "c", "d", "e", "f", "g"];
    for l in labels {
        nested.push_str(&format!(" [^{l}]"));
    }
    nested.push('\n');
    for l in labels {
        nested.push_str(&format!("[^{l}]: x\n"));
    }
    let said = told(&nested);
    assert_eq!(said.len(), 6, "{said:?}");
    assert_eq!(said[5], "2 more footnotes are used inside other footnotes: the page may not show them there");
}

// spec: ADDON-045
#[test]
fn addon_045_a_note_sent_in_the_protected_form_says_nothing_of_footnotes() {
    let note = format!("{}deep\n\nText[^1]\n\n[^1]: a [^2]\n[^2]: x\n[^4]: unused\n", "> ".repeat(40));
    let (_, warnings, _) = push(&note);
    assert!(warnings.iter().any(|w| w.contains("not valid")), "{warnings:?}");
    assert!(!warnings.iter().any(|w| w.starts_with("footnote ")), "{warnings:?}");
}
