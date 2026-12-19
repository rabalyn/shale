//! Links to people in the Word export (PPL-019, PPL-020): the link text in the `Shale colour RRGGBB` character style of the person's
//! colour. The text preparation is tested without pandoc; the file is checked when pandoc is installed (BUILD-018).

use super::package::Package;
use super::*;
use crate::import::docx;
use crate::people::colour::{Hue, Mode, State};
use std::sync::atomic::AtomicBool;

fn blue() -> String {
    Hue::parse("blue").unwrap().paper_hex()
}

// spec: PPL-019, PPL-020, DOCX-004
#[test]
fn ppl_020_a_link_to_a_person_is_wrapped_in_a_colour_span_for_the_filter_and_nothing_else_is() {
    let only_alice = |t: &str| (t == "Alice").then(blue);
    let span = |text: &str| format!("<span style=\"color:{}\">{text}</span>", blue());
    let note = "[[Alice]], [[Alice|Al]], [[Alice#Head|h]], [[Bob]], ![[Alice]], `[[Alice]]`, | [[Alice\\|x]] |\n```\n[[Alice]]\n```\n";
    let got = people_coloured(note, &only_alice);
    let want = format!("{}, {}, {}, [[Bob]], ![[Alice]], `[[Alice]]`, | {} |\n```\n[[Alice]]\n```\n", span("[[Alice]]"), span("[[Alice|Al]]"), span("[[Alice#Head|h]]"), span("[[Alice\\|x]]"));
    assert_eq!(got, want);
    assert_eq!(people_coloured(note, &|_| None), note, "no colour, no change");
}

// spec: PPL-019, PPL-020
#[test]
fn ppl_019_the_job_colours_a_person_with_a_colour_and_no_other_link_and_none_of_a_bad_value() {
    let dir = test_dir::TestDir::new("docx-person");
    std::fs::write(dir.join("Plan.md"), "Meet [[Alice]], [[Bob]], [[Eve]] and [[Other]].\n").unwrap();
    std::fs::write(dir.join("Alice.md"), "---\ntype: person\ncolour: blue\n---\nAlice\n").unwrap();
    std::fs::write(dir.join("Bob.md"), "---\ntype: person\n---\nBob\n").unwrap();
    std::fs::write(dir.join("Eve.md"), "---\ntype: person\ncolour: \"red\\\" onmouseover=x\"\n---\nEve\n").unwrap();
    std::fs::write(dir.join("Other.md"), "other\n").unwrap();
    let vault = Vault::open(&dir).unwrap();
    State::new().refresh(Some(&vault), Mode::Auto, &[]);
    let text = std::fs::read_to_string(dir.join("Plan.md")).unwrap();
    let job = Job::new(PathBuf::from("pandoc"), &vault, Path::new("Plan.md"), &text, None, false, true);
    assert_eq!(job.text, format!("Meet <span style=\"color:{}\">[[Alice]]</span>, [[Bob]], [[Eve]] and [[Other]].\n", blue()));
    assert!(!job.text.contains("onmouseover"));
}

// spec: PPL-020, DOCX-004, DOCX-009
#[test]
fn ppl_020_the_word_file_has_the_colour_style_on_the_link_text() {
    let Some(pandoc) = docx::locate("") else {
        eprintln!("skipping: pandoc is not installed here");
        return;
    };
    let dir = test_dir::TestDir::new("docx-person-pandoc");
    std::fs::write(dir.join("Plan.md"), "Meet [[Alice]] and [[Bob]].\n").unwrap();
    std::fs::write(dir.join("Alice.md"), "---\ntype: person\ncolour: blue\n---\nAlice\n").unwrap();
    std::fs::write(dir.join("Bob.md"), "---\ntype: person\n---\nBob\n").unwrap();
    let vault = Vault::open(&dir).unwrap();
    State::new().refresh(Some(&vault), Mode::Auto, &[]);
    let text = std::fs::read_to_string(dir.join("Plan.md")).unwrap();
    let job = Job::new(pandoc, &vault, Path::new("Plan.md"), &text, None, false, true);
    let bytes = export(&job, &AtomicBool::new(false)).unwrap();
    let package = Package::read(&bytes).unwrap();
    let document = package.text("word/document.xml").unwrap();
    let style = format!("<w:rStyle w:val=\"Shalecolour{}\"", blue().trim_start_matches('#').to_uppercase());
    assert_eq!(document.matches(&style).count(), 1, "only Alice has the style: {document}");
}
