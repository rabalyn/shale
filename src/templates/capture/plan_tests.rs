//! The planning of a capture's text in a note (TPL-032 to TPL-034): every target and every missing case.

use super::{insert, Spot};

fn head(path: &[&str]) -> Spot {
    Spot::Heading { path: path.iter().map(|p| p.to_string()).collect(), prepend: false }
}

fn first(path: &[&str]) -> Spot {
    Spot::Heading { path: path.iter().map(|p| p.to_string()).collect(), prepend: true }
}

fn day(date: &str) -> Spot {
    Spot::Journal { heading: date.to_string() }
}

/// The result, and that only a block was inserted where `at` and `added` say, so the rest of the note is as it was.
fn plan(old: Option<&str>, spot: &Spot, text: &str) -> String {
    let p = insert(old, spot, text);
    let was = old.unwrap_or("");
    assert_eq!(format!("{}{}", &p.text[..p.at], &p.text[p.at + p.added..]), was, "nothing but one block was inserted");
    p.text
}

// spec: TPL-034
#[test]
fn tpl_034_a_missing_note_is_made_with_the_heading_path_and_the_text() {
    assert_eq!(plan(None, &head(&["Projects", "Inbox"]), "text"), "# Projects\n\n## Inbox\n\ntext\n");
    assert_eq!(plan(None, &head(&["Inbox"]), "text"), "# Inbox\n\ntext\n");
    assert_eq!(plan(Some(""), &head(&["Inbox"]), "text"), "# Inbox\n\ntext\n");
}

// spec: TPL-033
#[test]
fn tpl_033_a_missing_journal_note_is_made_with_the_date_heading() {
    assert_eq!(plan(None, &day("2026-12-10"), "did it"), "## 2026-12-10\n\ndid it\n");
}

// spec: TPL-032
#[test]
fn tpl_032_append_goes_to_the_end_of_the_section_after_a_blank_line_and_keeps_the_blank_lines_that_end_it() {
    let note = "# Notes\n\n## Inbox\nfirst\n\n## Done\nx\n";
    assert_eq!(plan(Some(note), &head(&["Inbox"]), "new"), "# Notes\n\n## Inbox\nfirst\n\nnew\n\n## Done\nx\n");
    // a heading right after the section gets its blank line
    assert_eq!(plan(Some("## Inbox\nfirst\n## Done\n"), &head(&["Inbox"]), "new"), "## Inbox\nfirst\n\nnew\n\n## Done\n");
    // an empty section
    assert_eq!(plan(Some("## Inbox\n\n## Done\n"), &head(&["Inbox"]), "new"), "## Inbox\n\nnew\n\n## Done\n");
    // the heading is the last line and has no line break
    assert_eq!(plan(Some("## Inbox"), &head(&["Inbox"]), "new"), "## Inbox\n\nnew\n");
    // the section ends at the end of the note, with and without a line break
    assert_eq!(plan(Some("## Inbox\nfirst"), &head(&["Inbox"]), "new"), "## Inbox\nfirst\n\nnew\n");
    assert_eq!(plan(Some("## Inbox\nfirst\n"), &head(&["Inbox"]), "new"), "## Inbox\nfirst\n\nnew\n");
}

// spec: TPL-032
#[test]
fn tpl_032_the_section_of_a_heading_holds_its_sub_headings_and_the_text_goes_to_its_end() {
    let note = "## Inbox\na\n### Sub\nb\n## Next\n";
    assert_eq!(plan(Some(note), &head(&["Inbox"]), "new"), "## Inbox\na\n### Sub\nb\n\nnew\n\n## Next\n");
}

// spec: TPL-032
#[test]
fn tpl_032_a_list_item_continues_a_list_and_other_text_gets_a_blank_line() {
    assert_eq!(plan(Some("## Todo\n- [ ] a\n- [ ] b\n"), &head(&["Todo"]), "- [ ] c"), "## Todo\n- [ ] a\n- [ ] b\n- [ ] c\n");
    assert_eq!(plan(Some("## Todo\n1. a\n2. b\n"), &head(&["Todo"]), "3. c"), "## Todo\n1. a\n2. b\n3. c\n");
    assert_eq!(plan(Some("## Todo\n- [ ] a\n"), &head(&["Todo"]), "A paragraph"), "## Todo\n- [ ] a\n\nA paragraph\n");
    assert_eq!(plan(Some("## Todo\nA paragraph\n"), &head(&["Todo"]), "- [ ] c"), "## Todo\nA paragraph\n\n- [ ] c\n");
}

// spec: TPL-032
#[test]
fn tpl_032_prepend_goes_directly_after_the_heading_line() {
    assert_eq!(plan(Some("## Inbox\nold\n"), &first(&["Inbox"]), "new"), "## Inbox\nnew\n\nold\n");
    assert_eq!(plan(Some("## Inbox\n\nold\n"), &first(&["Inbox"]), "new"), "## Inbox\nnew\n\nold\n");
    assert_eq!(plan(Some("## Todo\n- [ ] old\n"), &first(&["Todo"]), "- [ ] new"), "## Todo\n- [ ] new\n- [ ] old\n");
    assert_eq!(plan(Some("## Inbox"), &first(&["Inbox"]), "new"), "## Inbox\nnew\n");
    assert_eq!(plan(Some("# A\n\n## Inbox\n\n## Next\n"), &first(&["Inbox"]), "new"), "# A\n\n## Inbox\nnew\n\n## Next\n");
}

// spec: TPL-032
#[test]
fn tpl_032_a_heading_path_looks_each_part_up_in_the_section_of_the_one_before() {
    let note = "# P\n\n## Inbox\nx\n\n# Q\n\n## Inbox\ny\n";
    assert_eq!(plan(Some(note), &head(&["Q", "Inbox"]), "z"), "# P\n\n## Inbox\nx\n\n# Q\n\n## Inbox\ny\n\nz\n");
    assert_eq!(plan(Some(note), &head(&["P", "Inbox"]), "z"), "# P\n\n## Inbox\nx\n\nz\n\n# Q\n\n## Inbox\ny\n");
    // a single part is the first heading of that name
    assert_eq!(plan(Some(note), &head(&["Inbox"]), "z"), "# P\n\n## Inbox\nx\n\nz\n\n# Q\n\n## Inbox\ny\n");
}

// spec: TPL-032
#[test]
fn tpl_032_a_heading_is_found_whatever_its_case_or_closing_hashes() {
    assert_eq!(plan(Some("## inbox\nx\n"), &head(&["Inbox"]), "t"), "## inbox\nx\n\nt\n");
    assert_eq!(plan(Some("## Inbox ##\nx\n"), &head(&["Inbox"]), "t"), "## Inbox ##\nx\n\nt\n");
    assert_eq!(plan(Some("##   Inbox  \nx\n"), &head(&["Inbox"]), "t"), "##   Inbox  \nx\n\nt\n");
}

// spec: TPL-032
#[test]
fn tpl_032_a_comment_of_the_front_matter_and_a_line_in_a_code_block_are_no_headings() {
    assert_eq!(plan(Some("---\n# comment\ntitle: x\n---\nbody\n"), &head(&["comment"]), "t"), "---\n# comment\ntitle: x\n---\nbody\n\n# comment\n\nt\n");
    assert_eq!(plan(Some("```\n# Inbox\n```\n"), &head(&["Inbox"]), "t"), "```\n# Inbox\n```\n\n# Inbox\n\nt\n");
    assert_eq!(plan(Some("~~~\n# Inbox\n~~~\n"), &head(&["Inbox"]), "t"), "~~~\n# Inbox\n~~~\n\n# Inbox\n\nt\n");
    // a hash without a space, and a line that is indented too far, are no headings either
    assert_eq!(plan(Some("#Inbox\n    # Inbox\n"), &head(&["Inbox"]), "t"), "#Inbox\n    # Inbox\n\n# Inbox\n\nt\n");
}

// spec: TPL-034
#[test]
fn tpl_034_a_missing_heading_is_added_at_the_end_of_the_note_with_the_level_the_note_starts_at() {
    assert_eq!(plan(Some("# Title\n\nbody\n"), &head(&["Inbox"]), "t"), "# Title\n\nbody\n\n## Inbox\n\nt\n");
    assert_eq!(plan(Some("### Deep\nx\n"), &head(&["Inbox"]), "t"), "### Deep\nx\n\n### Inbox\n\nt\n");
    assert_eq!(plan(Some("plain\n"), &head(&["Inbox"]), "t"), "plain\n\n# Inbox\n\nt\n");
    assert_eq!(plan(Some("plain"), &head(&["A", "B"]), "t"), "plain\n\n# A\n\n## B\n\nt\n");
    assert_eq!(plan(Some("# Title\n\nbody\n\n\n"), &head(&["Inbox"]), "t"), "# Title\n\nbody\n\n## Inbox\n\nt\n\n\n");
    // a note that holds only a front matter
    assert_eq!(plan(Some("---\ntags: [a]\n---\n"), &head(&["Inbox"]), "t"), "---\ntags: [a]\n---\n\n# Inbox\n\nt\n");
}

// spec: TPL-034
#[test]
fn tpl_034_a_path_that_is_there_in_part_adds_the_rest_below_the_last_part_that_is_there() {
    let note = "# Projects\n\n## Alpha\na\n\n# Other\no\n";
    assert_eq!(plan(Some(note), &head(&["Projects", "Inbox"]), "t"), "# Projects\n\n## Alpha\na\n\n## Inbox\n\nt\n\n# Other\no\n");
    assert_eq!(plan(Some(note), &head(&["Projects", "Inbox", "Today"]), "t"), "# Projects\n\n## Alpha\na\n\n## Inbox\n\n### Today\n\nt\n\n# Other\no\n");
    // the parent has no content yet
    assert_eq!(plan(Some("# Projects\n\n# Other\n"), &head(&["Projects", "Inbox"]), "t"), "# Projects\n\n## Inbox\n\nt\n\n# Other\n");
    // prepend does not matter for a heading that is not there
    assert_eq!(plan(Some("x\n"), &first(&["A"]), "t"), "x\n\n# A\n\nt\n");
}

// spec: TPL-034
#[test]
fn tpl_034_a_new_heading_is_never_deeper_than_level_six() {
    let note = "##### Five\nx\n";
    assert_eq!(plan(Some(note), &head(&["Five", "A", "B"]), "t"), "##### Five\nx\n\n###### A\n\n###### B\n\nt\n");
}

// spec: TPL-033
#[test]
fn tpl_033_todays_entry_is_found_and_appended_to_and_a_missing_one_is_added_at_the_end() {
    let note = "# Journal\n\n## 2026-12-09\na\n\n## 2026-12-10\nb\n";
    assert_eq!(plan(Some(note), &day("2026-12-10"), "t"), "# Journal\n\n## 2026-12-09\na\n\n## 2026-12-10\nb\n\nt\n");
    // an entry that is not the last one: the text stays in it
    assert_eq!(plan(Some(note), &day("2026-12-09"), "t"), "# Journal\n\n## 2026-12-09\na\n\nt\n\n## 2026-12-10\nb\n");
    assert_eq!(plan(Some("# Journal\n\n## 2026-12-09\na\n"), &day("2026-12-10"), "t"), "# Journal\n\n## 2026-12-09\na\n\n## 2026-12-10\n\nt\n");
    // level 2, but as deep as the headings of the note when they start deeper
    assert_eq!(plan(Some("# Journal\n"), &day("2026-12-10"), "t"), "# Journal\n\n## 2026-12-10\n\nt\n");
    assert_eq!(plan(Some("plain\n"), &day("2026-12-10"), "t"), "plain\n\n## 2026-12-10\n\nt\n");
    assert_eq!(plan(Some("### 2026-12-09\na\n"), &day("2026-12-10"), "t"), "### 2026-12-09\na\n\n### 2026-12-10\n\nt\n");
    // an entry written as another level is the same entry
    assert_eq!(plan(Some("### 2026-12-10\nb\n"), &day("2026-12-10"), "t"), "### 2026-12-10\nb\n\nt\n");
}

// spec: TPL-034
#[test]
fn tpl_034_the_text_is_cleaned_of_blank_lines_around_it_and_keeps_its_own_lines_and_indent() {
    assert_eq!(plan(Some("## A\nx\n"), &head(&["A"]), "\n\n  one\ntwo\n\n\n"), "## A\nx\n\n  one\ntwo\n");
    // a block of two paragraphs
    assert_eq!(plan(Some("## A\n"), &head(&["A"]), "p1\n\np2"), "## A\n\np1\n\np2\n");
}

// spec: TPL-034
#[test]
fn tpl_034_a_note_with_windows_line_breaks_keeps_them() {
    assert_eq!(plan(Some("## Inbox\r\nx\r\n"), &head(&["Inbox"]), "a\nb"), "## Inbox\r\nx\r\n\r\na\r\nb\r\n");
    assert_eq!(plan(Some("x\r\n"), &head(&["Inbox"]), "t"), "x\r\n\r\n# Inbox\r\n\r\nt\r\n");
}

// spec: TPL-034
#[test]
fn tpl_034_an_empty_text_changes_nothing_and_says_where_and_how_much_was_added_otherwise() {
    let p = insert(Some("## A\nx\n"), &head(&["A"]), " \n\n");
    assert_eq!((p.text.as_str(), p.at, p.added), ("## A\nx\n", 0, 0));
    let p = insert(Some("## A\nx\n"), &head(&["A"]), "new");
    assert_eq!((&p.text[p.at..p.at + p.added], p.at), ("\nnew\n", 7));
    let p = insert(None, &day("d"), "t");
    assert_eq!((p.at, p.added), (0, p.text.len()));
}
