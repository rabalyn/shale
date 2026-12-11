//! XWIKI-138, XWIKI-139: the hover text of a mark and the tint behind the front matter come from the push status, with one source for the texts.

use super::marks::{Mark, Marks, Note};
use eframe::egui::Context;
use std::path::PathBuf;
use std::sync::Arc;

const ALL: [Mark; 5] = [Mark::Grey, Mark::New, Mark::Changed, Mark::Gone, Mark::Refused];

fn marks(source: &str, at: Option<i64>) -> Marks {
    let note = |mark| Note { mark, text: String::new(), url: None };
    let mut m = Marks { source: source.to_string(), at, ..Marks::default() };
    m.notes.insert(PathBuf::from("n.md"), note(Mark::New));
    m.notes.insert(PathBuf::from("m.md"), note(Mark::Changed));
    m.notes.insert(PathBuf::from("g.md"), note(Mark::Grey));
    m.notes.insert(PathBuf::from("bang.md"), note(Mark::Refused));
    m.folders.insert(PathBuf::from("dir"), Mark::Refused);
    m
}

// spec: XWIKI-138
#[test]
fn xwiki_138_every_state_has_its_own_short_line_and_the_source_is_named_only_where_the_wiki_is() {
    let lines: Vec<String> = ALL.iter().map(|m| m.words("XWiki")).collect();
    assert!(lines.iter().all(|l| !l.is_empty() && l.chars().count() < 90), "{lines:?}");
    let distinct: std::collections::HashSet<&String> = lines.iter().collect();
    assert_eq!(distinct.len(), ALL.len(), "no two states say the same");
    assert_eq!(Mark::New.words("XWiki"), "Only here, never pushed");
    assert_eq!(Mark::Changed.words("XWiki"), "Changed since the last push");
    assert_eq!(Mark::Grey.words("XWiki"), "Not chosen by the publishing rules");
    assert!(Mark::Gone.words("XWiki").starts_with("Gone here, still in the XWiki"));
    assert!(Mark::Refused.words("XWiki").contains("by someone else since your last push, so it is not pushed"));
    // another source: its name, and without a name "the wiki"; the generic model has no hard-coded product
    assert!(Mark::Refused.words("Confluence").contains("Confluence") && !Mark::Refused.words("Confluence").contains("XWiki"));
    assert!(Mark::Gone.words("").contains("the wiki"));
}

// spec: XWIKI-138
#[test]
fn xwiki_138_the_time_of_the_status_is_appended_for_the_remote_states_only() {
    let m = marks("XWiki", Some(crate::time::now()));
    let at = m.at_text().expect("a time");
    assert!(m.hint(Mark::Refused, "", false).ends_with(&format!("(as of {at})")));
    assert!(m.hint(Mark::Gone, "", false).ends_with(&format!("(as of {at})")));
    for local in [Mark::New, Mark::Changed, Mark::Grey] {
        assert!(!m.hint(local, "", false).contains("as of"), "{local:?} is known from this vault, with no run");
    }
    assert!(!marks("XWiki", None).hint(Mark::Gone, "", false).contains("as of"), "no run yet: no time");
    assert!(m.hint(Mark::Gone, "page 7", false).contains(": page 7"), "the source's own words stay");
}

// spec: XWIKI-138
#[test]
fn xwiki_138_a_folder_says_it_is_the_strongest_state_of_its_notes_and_an_unmarked_row_has_no_text() {
    let m = marks("XWiki", Some(crate::time::now()));
    let folder = m.folder_hint(&PathBuf::from("dir")).expect("a marked folder");
    assert!(folder.contains("strongest state of its notes") && folder.contains(&Mark::Refused.words("XWiki")), "{folder}");
    assert!(m.note_hint(&PathBuf::from("n.md")).is_some());
    assert_eq!(m.note_hint(&PathBuf::from("in-sync.md")), None);
    assert_eq!(m.folder_hint(&PathBuf::from("other")), None);
    assert!(m.ghost_hint("").starts_with("Gone here"));
}

// spec: XWIKI-139
#[test]
fn xwiki_139_the_front_matter_tint_is_the_row_tint_of_the_theme_and_none_for_clean_dimmed_or_unmarked_notes() {
    let ctx = Context::default();
    let p = crate::theme::palette();
    let marks = Arc::new(marks("XWiki", None));
    super::front::publish(&ctx, &marks);
    let tint = |n: &str| super::front::tint(&ctx, &PathBuf::from(n));
    assert_eq!(tint("n.md"), Some(p.good_bg));
    assert_eq!(tint("m.md"), Some(p.warn_bg));
    assert_eq!(tint("bang.md"), Some(p.bad_bg));
    assert_eq!(tint("g.md"), None, "dimmed has no tint");
    assert_eq!(tint("in-sync.md"), None);
    // no marks at all: the previous ones are taken away
    super::front::publish(&ctx, &Arc::new(Marks::default()));
    assert_eq!(tint("n.md"), None);
}
