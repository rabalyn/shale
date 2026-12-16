//! The lines a diagram adds to the link index (EXT-363, #1439): hostile texts and links are made flat, bounded and harmless.

use super::*;
use shale_source_protocol::{IndexedFile, IndexedPage};

/// The lines of a file as text.
fn text_of(file: &IndexedFile) -> String {
    index_text(file).text
}

fn file(pages: Vec<(&str, Vec<&str>, Vec<&str>)>) -> IndexedFile {
    let pages = pages
        .into_iter()
        .enumerate()
        .map(|(i, (name, texts, links))| IndexedPage { id: format!("p{i}"), name: name.to_string(), texts: texts.into_iter().map(str::to_string).collect(), links: links.into_iter().map(str::to_string).collect() })
        .collect();
    IndexedFile { file: "a.boxes".to_string(), pages, error: None }
}

// spec: EXT-363, EXT-402
#[test]
fn ext_363_a_text_and_a_link_make_a_line_with_the_name_of_the_page() {
    let text = text_of(&file(vec![("Plan", vec!["see [[Notes]] today", "plain"], vec!["Other note", "https://example.com/x", "data:page/p2,"]), ("Two", vec!["more"], vec![])]));
    assert_eq!(text, "(Plan) see [[Notes]] today\n(Plan) plain\n(Plan) [[Other note]]\n(Two) more");
    assert!(check_text(&text));
}

// spec: EXT-363, EXT-402
#[test]
fn ext_363_a_text_cannot_make_a_second_line_a_task_a_heading_or_a_link_through_the_page_name() {
    let hostile = file(vec![("- [ ] task\n[[Evil]]", vec!["- [ ] do it\n# heading\n---\ntags: #x", "\u{202e}rtl\u{0}\u{7}control\u{2028}next"], vec!["a]] [[b", "x|y", "ok"])]);
    let text = text_of(&hostile);
    for line in text.lines() {
        assert!(line.starts_with('('), "{line:?}");
        assert!(!line.contains('\u{202e}') && !line.contains('\u{0}') && !line.contains('\u{2028}'), "{line:?}");
    }
    assert!(!text.contains("[[Evil]]"), "{text:?}: the square brackets of a page name are round");
    assert_eq!(text.lines().count(), 3, "{text:?}: one line for each text that has any, one for the link that is none of the odd ones");
    assert!(text.lines().last().unwrap().ends_with("[[ok]]"));
    assert!(check_text(&text));
}

// spec: EXT-363, EXT-402
#[test]
fn ext_363_only_a_name_or_a_path_of_the_vault_is_a_link() {
    for good in ["Note", "Folder/Note.md", "../Up", "Re: plan", "a#Heading", "C:\\x"] {
        assert!(is_vault_link(good), "{good}");
    }
    for bad in ["", "https://x.y", "mailto:a@b.c", "data:page/id,", "javascript:alert(1)", "a]]b", "a|b", "[[a"] {
        assert!(!is_vault_link(bad), "{bad}");
    }
}

// spec: EXT-363, EXT-402
#[test]
fn ext_363_the_lines_their_length_and_their_size_are_bounded() {
    let many = file(vec![("P", (0..MAX_LINES * 2).map(|_| "x").collect(), vec![])]);
    assert_eq!(text_of(&many).lines().count(), 1, "the same text twice is one line");
    let owned: Vec<String> = (0..MAX_LINES * 2).map(|i| format!("text {i}")).collect();
    let texts: Vec<&str> = owned.iter().map(String::as_str).collect();
    assert_eq!(text_of(&file(vec![("P", texts, vec![])])).lines().count(), MAX_LINES);
    let long = "w".repeat(MAX_LINE_CHARS * 3);
    let text = text_of(&file(vec![("N".repeat(500).as_str(), vec![long.as_str()], vec![])]));
    assert!(text.chars().count() <= MAX_LINE_CHARS && text.starts_with("(NNNN"), "{}", text.len());
    let name = text.lines().next().unwrap().split(')').next().unwrap();
    assert_eq!(name.chars().count(), 1 + MAX_PAGE_CHARS);
    let bulky: Vec<String> = (0..MAX_LINES).map(|i| format!("{i} {}", "z".repeat(MAX_LINE_CHARS - 20))).collect();
    let texts: Vec<&str> = bulky.iter().map(String::as_str).collect();
    assert!(text_of(&file(vec![("P", texts, vec![])])).len() <= MAX_TEXT_BYTES);
}

// spec: EXT-363, EXT-402
#[test]
fn ext_363_a_text_that_was_not_made_here_is_refused() {
    assert!(check_text(""));
    let long = format!("(a) {}", "x".repeat(MAX_LINE_CHARS));
    let many = "(a) x\n".repeat(MAX_LINES + 1);
    for bad in ["no bracket", "(a) b\nsecond", "(a) b\n- [ ] task", "(a)\u{0} b", "(a)\tb", long.as_str(), many.as_str()] {
        assert!(!check_text(bad), "{:?}", bad.chars().take(30).collect::<String>());
    }
}

// spec: EXT-363, EXT-402
#[test]
fn ext_363_every_line_carries_the_id_of_its_page_also_when_two_pages_share_a_name() {
    let lines = index_text(&file(vec![("Same", vec!["first", "second"], vec!["Note"]), ("Same", vec!["third"], vec![])]));
    assert_eq!(lines.text.lines().count(), 4);
    assert_eq!(lines.pages, ["p0", "p0", "p0", "p1"], "the name in the line is the same, the id is not");
    assert!(check_lines(&lines));
    for bad in [
        PageLines { pages: vec!["p0".to_string()], ..lines.clone() },
        PageLines { pages: vec![String::new(); 4], ..lines.clone() },
        PageLines { pages: vec!["a\u{7}b".to_string(); 4], ..lines.clone() },
        PageLines { pages: vec!["x".repeat(257); 4], ..lines.clone() },
    ] {
        assert!(!check_lines(&bad), "{bad:?}");
    }
    assert!(check_lines(&PageLines::default()));
}

// spec: EXT-363, EXT-402
#[test]
fn ext_363_a_page_id_follows_the_rule_of_the_protocol_and_is_kept_as_it_is() {
    let longest = "i".repeat(256);
    for id in ["page 1", "zero\u{200b}width", longest.as_str()] {
        let mut f = file(vec![("P", vec!["text"], vec![])]);
        f.pages[0].id = id.to_string();
        let lines = index_text(&f);
        assert_eq!((lines.pages.clone(), check_lines(&lines)), (vec![id.to_string()], true), "{id:?}");
        assert!(!lines.text.contains(id) || id.len() < 3, "an id is no part of a line");
    }
    assert!(!check_lines(&PageLines { text: "(P) a".to_string(), pages: vec!["a\u{0}b".to_string()] }) && !check_lines(&PageLines { text: "(P) a".to_string(), pages: vec!["i".repeat(257)] }));
}
