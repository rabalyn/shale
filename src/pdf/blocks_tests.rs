//! The blocks of a note keep what the exporters need of its text: the hard line breaks of a
//! paragraph and the title of a picture (PDF-048).

use super::{parse, Block, ParaLine};

fn para(lines: &[(&str, bool)]) -> Block {
    Block::Para(lines.iter().map(|(text, hard)| ParaLine { text: text.to_string(), hard: *hard }).collect())
}

// spec: PDF-048
#[test]
fn pdf_048_a_line_with_two_trailing_spaces_is_marked_hard_and_the_same_line_without_them_is_not() {
    let blocks = parse("same  \nsame\n\nsame  \nsame\\\nlast  \n");
    // the line before another line is marked, the last line of a paragraph never is, and a backslash stays text
    assert_eq!(blocks, [para(&[("same", true), ("same", false)]), para(&[("same", true), ("same\\", false), ("last", false)])]);
}

// spec: PDF-048
#[test]
fn pdf_048_a_picture_alone_on_its_line_keeps_its_title_and_two_pictures_of_one_file_keep_two() {
    let blocks = parse("![A](pic.png \"First\")\n\n![B](pic.png 'Second')\n\n![C](pic.png)\n\n![[pic.png]]\n");
    let titles: Vec<Option<&str>> = blocks
        .iter()
        .map(|b| match b {
            Block::Embed(link) => link.title.as_deref(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(titles, [Some("First"), Some("Second"), None, None]);
}

// spec: PDF-048
#[test]
fn pdf_048_a_hard_break_inside_a_callout_body_is_kept() {
    let blocks = parse("> [!note]\n> one  \n> two\n");
    assert!(blocks.contains(&para(&[("one", true), ("two", false)])), "{blocks:?}");
}
