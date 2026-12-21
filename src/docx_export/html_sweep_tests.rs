//! DOCX-028: every tag that the filter handles, in every position in which a note can hold it, keeps its words and adds none.
//! The tags are read from the filter's own sets (a tag that is added to them is swept at once); each position is one note with a case
//! for each tag, every case with words of its own (`wq012az`: the case, a letter) and a blank line between the cases, so that one case
//! cannot hide the loss of the next; the words that come out are compared by word. Needs the real pandoc, like its neighbours.

use super::html_tests::made;
use super::FILTER;

/// The names in the set `name` of the filter (`local NAME = set{'a', 'b'}`).
fn set_of(name: &str) -> Vec<String> {
    let open = format!("local {name} = set{{");
    let at = FILTER.find(&open).unwrap_or_else(|| panic!("the filter has no set {name}")) + open.len();
    let body = &FILTER[at..at + FILTER[at..].find('}').expect("the set ends")];
    let names: Vec<String> = body.split('\'').skip(1).step_by(2).map(str::to_string).collect();
    assert!(!names.is_empty(), "the set {name} of the filter is empty");
    names
}

/// The tags that the filter handles by name and not by a set.
const BY_NAME: [&str; 29] =
    ["br", "hr", "ul", "ol", "li", "table", "tr", "td", "th", "a", "pre", "code", "font", "small", "big", "kbd", "abbr", "cite", "q", "label", "textarea", "tt", "var", "samp", "col", "script", "style", "img", "source"];
/// Tags with no end tag.
const VOID: [&str; 6] = ["br", "hr", "img", "source", "embed", "col"];
/// Tags whose content is no text on purpose.
const DROPS: [&str; 2] = ["script", "style"];
/// Tags that, never closed, take the rest of the note with them in pandoc (a block of type 1): no case of that shape.
const SWALLOWS: [&str; 4] = ["pre", "script", "style", "textarea"];
/// What the filter adds on purpose, and for which tags: the bar between the cells of a row, the address of a frame or video as a link.
const BAR: &str = "|";
const BAR_TAGS: [&str; 10] = ["table", "tr", "td", "th", "thead", "tbody", "tfoot", "caption", "colgroup", "col"];
const ADDRESS: &str = "https://e.com/x";
const ADDRESS_TAGS: [&str; 7] = ["iframe", "video", "audio", "embed", "source", "img", "object"];
/// A `<details>` block with its tags alone on their lines (the position `multi`) is printed open with its title as a bold line, and
/// with no `<summary>` the title is the browsers' word (EDIT-188): that paragraph is written on purpose.
const DETAILS_TITLE: (&str, &str, &str) = ("multi", "details", crate::markdown::details::DEFAULT_SUMMARY);

/// The positions: a tag in a block with text below it, in a line, in a quote, in a list item, over several lines, in a cell, in a
/// heading, in a `div` in a quote, in a `div` in an item, in a numbered item over several lines, in two `div`, in a list item with a
/// paragraph, and never closed.
const POSITIONS: [&str; 13] = ["block", "line", "quote", "item", "multi", "cell", "heading", "quote_div", "item_div", "item_multi", "nested", "li_para", "unclosed"];

fn attrs(tag: &str) -> &'static str {
    match tag {
        "iframe" | "video" | "audio" | "embed" | "source" | "img" => " src=\"https://e.com/x\"",
        "object" => " data=\"https://e.com/x\"",
        "a" => " href=\"https://e.com/a\"",
        _ => "",
    }
}

/// The word `k` of the case `c`.
fn word(c: usize, k: char) -> String {
    format!("wq{c:03}{k}z")
}

/// The note text of the tag `tag` in `pos` for the case `c` and the letters of its words; None for a shape that does not exist.
fn case_text(pos: &str, tag: &str, c: usize) -> Option<(String, &'static str)> {
    let w = |k| word(c, k);
    let (open, close) = (format!("<{tag}{}>", attrs(tag)), format!("</{tag}>"));
    let void = VOID.contains(&tag);
    let inner = if void { format!("{} {open} {}", w('a'), w('b')) } else { format!("{open}{} {}{close}", w('a'), w('b')) };
    Some(match pos {
        "block" => (format!("{inner}\n{}", w('c')), "abc"),
        "line" => (format!("{} {inner} {}", w('d'), w('c')), "abcd"),
        "quote" => (format!("> {inner}\n> {}", w('c')), "abc"),
        "item" => (format!("- {inner}\n- {}", w('c')), "abc"),
        "multi" if void => (format!("{open}\n{}\n{}\n\n{}", w('a'), w('b'), w('c')), "abc"),
        "multi" => (format!("{open}\n{}\n{}\n{close}\n\n{}", w('a'), w('b'), w('c')), "abc"),
        "cell" => (format!("| {} | {} |\n| - | - |\n| {inner} | {} |", w('d'), w('e'), w('c')), "abcde"),
        "heading" => (format!("# {} {inner} {}", w('d'), w('c')), "abcd"),
        "quote_div" => (format!("> <div>\n> {inner}\n> </div>\n> {}", w('c')), "abc"),
        "item_div" => (format!("- <div>{inner}</div>\n- {}", w('c')), "abc"),
        "item_multi" => (format!("1. <div>\n   {inner}\n   </div>\n   {}\n\n2. {}", w('c'), w('d')), "abcd"),
        "nested" => (format!("<div><div>{inner}</div></div>\n{}", w('c')), "abc"),
        "li_para" => (format!("<ul><li><p>{inner}</p></li></ul>\n{}", w('c')), "abc"),
        "unclosed" if void || SWALLOWS.contains(&tag) => return None,
        "unclosed" => (format!("{open}{} {}", w('a'), w('b')), "ab"),
        _ => panic!("no position {pos}"),
    })
}

/// The words of a case that must come out: all, but the content of `script` and `style`.
fn expected(tag: &str, c: usize, letters: &str) -> Vec<String> {
    letters.chars().filter(|k| !(DROPS.contains(&tag) && matches!(k, 'a' | 'b'))).map(|k| word(c, k)).collect()
}

/// The words of a case that stand in `s`, as (case, letter), also where something is written against them.
fn words_in(s: &str) -> Vec<(usize, char)> {
    s.match_indices("wq")
        .filter_map(|(i, _)| {
            let w = s.get(i + 2..i + 7).filter(|w| w.is_char_boundary(3))?;
            let (digits, rest) = w.split_at(3);
            (digits.bytes().all(|b| b.is_ascii_digit()) && matches!(rest.as_bytes(), [b'a'..=b'e', b'z'])).then(|| (digits.parse().unwrap(), rest.chars().next().unwrap()))
        })
        .collect()
}

/// A word of a case exactly: `wq012az`.
fn is_word(tok: &str) -> bool {
    tok.len() == 7 && words_in(tok).len() == 1 && tok.starts_with("wq")
}

/// What is wrong with the paragraphs of the Word file of the note of `pos`: the words of the `cases` that are missing and the text that
/// is there and was not put in, each with the tag and the position.
fn problems(pos: &str, cases: &[(String, Vec<String>)], paragraphs: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for para in paragraphs {
        if (pos, para.as_str()) == (DETAILS_TITLE.0, DETAILS_TITLE.2) && cases.iter().any(|c| c.0 == DETAILS_TITLE.1) {
            continue;
        }
        let ids: Vec<usize> = words_in(para).into_iter().map(|(c, _)| c).collect();
        let tags: Vec<&str> = ids.iter().filter_map(|c| cases.get(*c)).map(|c| c.0.as_str()).collect();
        let text = if tags.iter().any(|t| ADDRESS_TAGS.contains(t)) { para.replace(ADDRESS, "") } else { para.clone() };
        for tok in text.split_whitespace() {
            if is_word(tok) {
                seen.insert(tok.to_string());
                let c: usize = tok[2..5].parse().unwrap();
                if c != 999 && !cases.get(c).is_some_and(|case| case.1.iter().any(|w| w == tok)) {
                    out.push(format!("{pos}: {}: extra word {tok}", cases.get(c).map_or("?", |c| c.0.as_str())));
                }
            } else if tok == BAR && tags.iter().any(|t| BAR_TAGS.contains(t)) || tok == "intro" {
                // what the filter writes on purpose
            } else {
                out.push(format!("{pos}: extra text {tok:?} next to {tags:?}"));
            }
        }
    }
    for (tag, words) in cases {
        out.extend(words.iter().filter(|w| !seen.contains(*w)).map(|w| format!("{pos}: {tag}: missing {w}")));
    }
    out
}

// spec: DOCX-028
#[test]
fn docx_028_every_tag_in_every_position_keeps_its_words_and_adds_none() {
    let mut tags: Vec<String> = ["BLOCK", "KEEP", "MEDIA"].iter().flat_map(|n| set_of(n)).chain(BY_NAME.iter().map(|t| t.to_string())).collect();
    tags.sort();
    tags.dedup();
    let mut failures: Vec<String> = Vec::new();
    for pos in POSITIONS {
        let mut cases: Vec<(String, Vec<String>)> = Vec::new();
        let mut text = format!("intro {}\n\n", word(999, 'a'));
        for tag in &tags {
            let Some((note, letters)) = case_text(pos, tag, cases.len()) else { continue };
            cases.push((tag.clone(), expected(tag, cases.len(), letters)));
            text.push_str(&note);
            text.push_str("\n\n");
        }
        let Some(m) = made(&format!("docx028-sweep-{pos}"), &text) else { return };
        failures.extend(problems(pos, &cases, &m.paragraphs));
    }
    assert!(failures.is_empty(), "{} problems:\n{}", failures.len(), failures.join("\n"));
}
