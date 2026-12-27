//! Links to people in the LaTeX export (PPL-019, PPL-020): the link text in the paper form of the person's colour.

use super::sets::SetSettings;
use super::writer::{write, Request};
use super::writer_tests::{body_of, fields, kind, temp_vault, tuda_set};
use crate::pdf::export::ExportOptions;
use crate::people::colour::{Hue, Mode, State};
use std::path::Path;

/// The LaTeX of `note` (`Plan.md`) in a vault that has the people `people` (path, text); the colours of the vault are the ones asked.
fn tex_of(tag: &str, note: &str, people: &[(&str, &str)]) -> String {
    let mut files: Vec<(&str, &[u8])> = vec![("Plan.md", note.as_bytes())];
    files.extend(people.iter().map(|(p, t)| (*p, t.as_bytes())));
    let (v, _dir) = temp_vault(tag, &files);
    State::new().refresh(Some(&v), Mode::Auto, &[]);
    let set = tuda_set(SetSettings::default());
    let out = write(&Request { vault: &v, rel: Path::new("Plan.md"), text: note, opts: &ExportOptions::for_note(), set: &set, kind: kind(&set, "pub"), fields: &fields(&[("author", "Ada")]), fonts: None }).unwrap_or_else(|e| panic!("{e}"));
    body_of(&out.tex)
}

fn rgb(c: [u8; 3]) -> String {
    format!("{},{},{}", c[0], c[1], c[2])
}

// spec: PPL-019, PPL-020
#[test]
fn ppl_020_a_link_to_a_person_is_written_in_the_paper_colour_and_any_other_link_in_the_link_colour() {
    let blue = Hue::parse("blue").unwrap().paper();
    let b = tex_of("ppl020", "With [[Alice]], [[Alice|Al]], [[Bob]], [[Other]] and [[Missing]].\n", &[("Alice.md", "---\ntype: person\ncolour: blue\n---\nAlice\n"), ("Bob.md", "---\ntype: person\n---\nBob\n"), ("Other.md", "other\n")]);
    let want = |text: &str| format!("\\textcolor[RGB]{{{}}}{{{text}}}", rgb(blue));
    assert!(b.contains(&want("Alice")) && b.contains(&want("Al")), "{b}");
    assert_eq!(b.matches(&format!("\\textcolor[RGB]{{{}}}", rgb(blue))).count(), 2, "{b}");
    // a person with no colour, a note that is none and a missing one keep the colours of links
    assert!(b.contains("\\textcolor[RGB]{26,95,180}{Bob}") && b.contains("\\textcolor[RGB]{26,95,180}{Other}") && b.contains("\\textcolor[RGB]{192,28,40}{Missing}"), "{b}");
}

// spec: PPL-019
#[test]
fn ppl_019_a_colour_value_that_is_no_colour_writes_nothing_of_the_note() {
    let b = tex_of("ppl019", "See [[Eve]].\n", &[("Eve.md", "---\ntype: person\ncolour: \"red} \\\\input{/etc/passwd}\"\n---\nEve\n")]);
    assert!(b.contains("\\textcolor[RGB]{26,95,180}{Eve}") && !b.contains("passwd"), "{b}");
}

// spec: EDIT-469, EDIT-472
#[test]
fn edit_469_an_attendee_list_in_latex_has_its_count_and_no_name_struck_through() {
    let b = tex_of("att-tex", "> [!attendees]\n> - [x] Ada\n> - [ ] Ben\n\n- [x] done task\n", &[]);
    assert!(b.contains("1 of 2 present"), "{b}");
    assert!(b.contains("\\item[\\shalecalliconsuccess] Ada"), "{b}");
    assert!(b.contains("\\item[\\shaletask{}] {\\color{gray}Ben}"), "{b}");
    // only the task beside the box is a task
    assert_eq!(b.matches("\\shaletask{×}").count(), 1, "{b}");
}
