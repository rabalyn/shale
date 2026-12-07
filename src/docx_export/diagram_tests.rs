//! A diagram in the Word file (MERM-013) and in a book (MERM-015, which the Word export has no book of: a diagram is the note's).
//! The ones that run the real pandoc skip with a printed note when it is not installed (BUILD-018).

use super::*;
use crate::docx_export::package::Package;
use crate::docx_export::{export, Job};
use crate::import::docx;
use crate::mermaid::export::{file_name_as, InProcess};
use crate::vault::Vault;
use std::path::Path;
use std::sync::atomic::AtomicBool;

const FLOW: &str = "flowchart LR\n    A[Write] --> B{Link it?}\n    B -->|yes| C[Done]\n";

/// The text of the note after [`embed`], the addresses it let through, its warnings and the work folder.
fn embed_in(text: &str) -> (String, Vec<String>, Vec<String>, WorkDir, test_dir::TestDir) {
    let dir = test_dir::TestDir::new("docx-diagram");
    let work = WorkDir::new_in(&dir).unwrap();
    let told = Arc::new(Mutex::new(Vec::new()));
    let mut outside = Vec::new();
    let out = embed(text, "Notes/Plan.md", &work, 6.0, &mut outside, &told);
    let told = told.lock().unwrap().clone();
    (out, outside, told, work, dir)
}

// spec: MERM-013
#[test]
fn merm_013_a_diagram_is_a_png_in_the_work_folder_and_an_image_of_it_as_wide_as_it_is_and_no_wider_than_the_text() {
    let _in_process = InProcess::on();
    let list = crate::mermaid::export::draw(FLOW).unwrap();
    let (out, outside, told, work, _dir) = embed_in(&format!("Before\n\n```mermaid\n{FLOW}```\n\nAfter\n"));
    assert!(out.starts_with("Before\n\n![](<file://") && out.ends_with("\n\nAfter\n"), "{out}");
    assert!(!out.contains("flowchart") && !out.contains("```"), "the code is not in the text: {out}");
    assert_eq!(outside.len(), 1, "the one address the filter may let through");
    assert!(out.contains(&format!("<{}>", outside[0])), "{out}");
    let width = (list.width / 96.0).min(6.0);
    assert!(out.contains(&format!("\"shale-width={width:.4}in\"")), "{out}");
    assert!(told.is_empty(), "{told:?}");
    // the file is the PNG of the diagram at two pixels for each unit
    let name = file_name_as(FLOW.trim_end(), "png");
    let (w, h) = image::image_dimensions(work.path().join(&name)).unwrap();
    assert_eq!((w, h), crate::mermaid::png::size(&list));
}

// spec: MERM-013
#[test]
fn merm_013_a_diagram_wider_than_the_text_is_made_as_wide_as_the_text() {
    let _in_process = InProcess::on();
    // The layout measures text with the fonts of the system, so the same diagram is 17 % wider on Debian bookworm (the CI image) than on
    // a development machine: 14 nodes were 3922 units on one and 4594 on the other, and past 4096 units (8192 pixels at 2 for each)
    // the picture is refused. Eight nodes are 2265 and 2645 units: wider than the text (576) and under the limit on both, with room.
    let wide: String = (0..8).map(|i| format!("    N{i}[a label of some length {i}] --> N{}\n", i + 1)).collect();
    let text = format!("```mermaid\nflowchart LR\n{wide}```\n");
    let list = crate::mermaid::export::draw(&text.replace("```mermaid\n", "").replace("```\n", "")).unwrap();
    assert!(list.width / 96.0 > 6.0 && list.width < 3000.0, "wide: {}", list.width);
    let (out, ..) = embed_in(&text);
    assert!(out.contains("\"shale-width=6.0000in\""), "{out}");
}

// spec: MERM-013, MERM-003
#[test]
fn merm_013_a_diagram_that_cannot_be_drawn_is_its_code_block_with_a_line_and_a_warning_that_names_the_note() {
    // not in process: a test is not Shale, so the layout fails with its line
    let (out, outside, told, ..) = embed_in("Before\n\n```mermaid\nflowchart LR\nA-->B\n```\n\nAfter\n");
    assert!(out.contains("```mermaid\nflowchart LR\nA-->B\n```\n\n_Not drawn as a diagram: "), "{out}");
    assert!(outside.is_empty() && !out.contains("!["), "no picture: {out}");
    assert!(out.contains("Before") && out.contains("After"));
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("Notes/Plan.md: a diagram is printed as its code: "), "{told:?}");
    // a block that is not mermaid is left alone
    let (out, _, told, ..) = embed_in("```rust\nlet a = 1;\n```\n");
    assert_eq!(out, "```rust\nlet a = 1;\n```\n");
    assert!(told.is_empty());
}

// spec: MERM-013
#[test]
fn merm_013_a_reason_is_text_and_never_markdown() {
    assert_eq!(plain("a *b* _c_ [d](e) <f> `g`"), "a \\*b\\* \\_c\\_ \\[d\\](e) \\<f\\> \\`g\\`");
}

// spec: MERM-013
#[test]
fn merm_013_the_word_file_has_the_picture_of_the_diagram_at_its_width() {
    let Some(pandoc) = docx::locate("") else {
        eprintln!("skipping: pandoc is not installed here");
        return;
    };
    let _in_process = InProcess::on();
    let dir = test_dir::TestDir::new("docx-diagram-pandoc");
    std::fs::write(dir.join("Plan.md"), format!("# Plan\n\n```mermaid\n{FLOW}```\n\nAfter the diagram.\n")).unwrap();
    let vault = Vault::open(&dir).unwrap();
    let text = std::fs::read_to_string(dir.join("Plan.md")).unwrap();
    let job = Job::new(pandoc, &vault, Path::new("Plan.md"), &text, None, false, true);
    let bytes = export(&job, &AtomicBool::new(false)).unwrap();
    let package = Package::read(&bytes).unwrap();
    assert!(package.names().any(|n| n.starts_with("word/media/") && n.ends_with(".png")), "{:?}", package.names().collect::<Vec<_>>());
    let list = crate::mermaid::export::draw(FLOW).unwrap();
    let emu = (list.width / 96.0 * 914_400.0) as i64;
    let xml = package.text("word/document.xml").unwrap();
    let cx: i64 = xml.split("<wp:extent cx=\"").nth(1).and_then(|r| r.split('"').next()).and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("no picture in {xml}"));
    assert!((cx - emu).abs() < 2000, "{cx} is not {emu}");
    assert!(xml.contains("After the diagram."));
    assert!(!xml.contains("flowchart"), "the code is not in the file");
    assert!(job.web_warnings.lock().unwrap().is_empty());
}
