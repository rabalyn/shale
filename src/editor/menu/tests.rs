//! What the entries of the right-click menu do to a note (EDIT-321 to EDIT-326). The table of [`every_entry`] is walked at
//! every kind of place, so that no entry can cut a character, a line end or anything outside what it changes.
//! It covers the attendee list entries too (EDIT-467).

use super::*;
use crate::callout::Kind;
use crate::markdown::Align;
use unicode_segmentation::UnicodeSegmentation;

/// The commands that are entries of the menu: those of the lists shared with the toolbar (but the callouts, which are a list) and those the menu lists itself.
fn menu_commands() -> Vec<Cmd> {
    let shared = crate::note_entries::links().into_iter().chain(crate::note_entries::inserts()).filter_map(|item| match item.what {
        crate::note_entries::What::Cmd(Cmd::Callout(_)) => None,
        crate::note_entries::What::Cmd(cmd) => Some(cmd),
        // the note link is a list to search in; the command wraps the selection, as its key does
        crate::note_entries::What::LinkNote => Some(Cmd::WikiLink),
        _ => None,
    });
    shared.chain([&LISTS[..], &[Cmd::Quote], &STYLES, &ALIGNS].concat()).collect()
}

fn every_entry() -> Vec<Entry> {
    let mut cmds = menu_commands();
    cmds.extend((0..=6).map(Cmd::Heading));
    cmds.extend(Kind::BUILTIN.map(Cmd::Callout));
    cmds.extend([Cmd::HighlightColour(Some([255, 0, 0])), Cmd::HighlightColour(None), Cmd::FontColour(Some([0, 0, 255])), Cmd::FontColour(None)]);
    let mut all: Vec<Entry> = cmds.into_iter().map(Entry::Cmd).collect();
    all.extend(Marker::ALL.map(Entry::Marker));
    all.extend(Block::ALL.map(Entry::Block));
    all.extend([Entry::RowAbove, Entry::RowBelow, Entry::ColumnLeft, Entry::ColumnRight, Entry::AnotherItem, Entry::SubItem]);
    all.extend([Entry::QuoteLine, Entry::NestedCallout, Entry::HeadingSame, Entry::HeadingDeeper, Entry::Caption, Entry::MakeCarousel, Entry::MakeAttendees, Entry::AnotherSlide]);
    all
}

/// Notes with every kind of place: plain, empty and long lines, hidden markup, links, characters of several code points,
/// lists, quotes, a carousel, a list under an Attendees heading, a picture, code, a formula, front matter, a table, and a last line without its end.
const NOTES: [&str; 7] = [
    "# Überschrift\n\nÄpfel und Birnen 👨‍👩‍👧 sind **gut** für [[Welcome|die Welt]].\n\nletzte Zeile ohne Ende",
    "---\ntitle: x\n---\n## A\n- eins 🇩🇪\n  - zwei\n> quote\n> [!note] t\n> body\n",
    "![[a.png]]\n\n> [!carousel]\n> ![[a.png|A]]\n\n```\ncode\n```\n$a+b$ and $$c$$\n",
    "| a | b |\n|---|---|\n| ü | 👍🏽 |\n\ntext\n",
    "",
    "1. one\n\n",
    "## Attendees\n\n- [ ] [[Ada]]\n- [x] Ben\n\nafter\n",
];

fn places(text: &str) -> Vec<usize> {
    let mut all: Vec<usize> = text.grapheme_indices(true).map(|(i, _)| i).collect();
    all.push(text.len());
    all
}

/// The bytes that are the same at the start and at the end of both.
fn common(a: &str, b: &str) -> (usize, usize) {
    let start = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let end = a.bytes().rev().zip(b.bytes().rev()).take_while(|(x, y)| x == y).count();
    (start, end.min(a.len().min(b.len()) - start))
}

/// Every character of several code points of `text` is still whole in `new`, unless it is gone as a whole.
fn whole_characters(text: &str, new: &str) {
    for g in text.graphemes(true).filter(|g| g.chars().count() > 1 && *g != "\r\n") {
        assert_eq!(new.matches(g).count(), text.matches(g).count(), "{g:?} was split: {text:?} -> {new:?}");
    }
}

// spec: EDIT-322, EDIT-323
#[test]
fn edit_323_no_entry_splits_a_character_or_a_line_end_or_loses_text_at_any_place() {
    let mut done = std::collections::HashSet::new();
    for note in NOTES {
        for text in [note.to_string(), note.replace('\n', "\r\n")] {
            for at in places(&text) {
                for entry in every_entry() {
                    let Some((new, sel)) = apply(entry, &text, at..at) else { continue };
                    done.insert(format!("{entry:?}"));
                    assert!(new.is_char_boundary(sel.start) && new.is_char_boundary(sel.end) && sel.start <= sel.end, "{entry:?} at {at} of {text:?}: {sel:?}");
                    whole_characters(&text, &new);
                    if text.contains("\r\n") {
                        assert_eq!(new.matches('\r').count(), new.matches('\n').count(), "{entry:?} at {at}: {new:?}");
                        assert_eq!(new.matches("\r\n").count(), new.matches('\n').count(), "{entry:?} at {at}: {new:?}");
                    }
                    // nothing is taken away but what the commands that rewrite their lines take
                    let rewrites = matches!(entry, Entry::Cmd(Cmd::Heading(_) | Cmd::Bullet | Cmd::Numbered | Cmd::Task | Cmd::Quote | Cmd::Clear | Cmd::Align(_) | Cmd::HighlightColour(None) | Cmd::FontColour(None)))
                        || matches!(entry, Entry::RowAbove | Entry::RowBelow | Entry::ColumnLeft | Entry::ColumnRight);
                    if !rewrites {
                        let (start, end) = common(&text, &new);
                        let cut = text.len() - (start + end).min(text.len());
                        assert!(cut <= text.lines().map(str::len).max().unwrap_or(0) + 2, "{entry:?} at {at} of {text:?} -> {new:?}");
                        for word in text.split_whitespace() {
                            assert!(new.contains(word) || word.len() < 3 || entry_wraps(entry), "{entry:?} at {at} lost {word:?}: {new:?}");
                        }
                    }
                }
            }
        }
    }
    for entry in every_entry() {
        // colours and alignment that are taken off need them first
        let off_only = matches!(entry, Entry::Cmd(Cmd::HighlightColour(None) | Cmd::FontColour(None) | Cmd::Align(Align::Left)));
        assert!(off_only || done.contains(&format!("{entry:?}")), "{entry:?} was never on");
    }
    let (centred, sel) = apply(Entry::Cmd(Cmd::Align(Align::Center)), "a line\n", 2..2).unwrap();
    assert_eq!(apply(Entry::Cmd(Cmd::Align(Align::Left)), &centred, sel).unwrap().0, "a line\n");
}

/// An entry that puts its marks into a word, so that the word is no longer found as it was.
fn entry_wraps(entry: Entry) -> bool {
    matches!(
        entry,
        Entry::Cmd(
            Cmd::WikiLink
                | Cmd::WebLink
                | Cmd::Embed
                | Cmd::Bold
                | Cmd::Italic
                | Cmd::Strike
                | Cmd::Highlight
                | Cmd::Code
                | Cmd::HighlightColour(_)
                | Cmd::FontColour(_)
                | Cmd::Rule
                | Cmd::PageBreak
                | Cmd::Table
                | Cmd::Carousel
                | Cmd::Attendees
                | Cmd::Callout(_)
                | Cmd::CodeBlock
        ) | Entry::Marker(_)
            | Entry::Block(_)
            | Entry::Caption
            | Entry::MakeCarousel
            | Entry::MakeAttendees
    )
}

// spec: EDIT-323
#[test]
fn edit_323_a_block_goes_to_the_clicked_place() {
    let rule = |text: &str, at: usize| apply(Entry::Cmd(Cmd::Rule), text, at..at).map(|o| o.0);
    assert_eq!(rule("one two", 3).as_deref(), Some("one\n\n---\n\n two"));
    assert_eq!(rule("one\n\ntwo\n", 4).as_deref(), Some("one\n\n---\n\ntwo\n"));
    assert_eq!(rule("one\ntwo\n", 4).as_deref(), Some("one\n\n---\n\ntwo\n"));
    assert_eq!(rule("one\ntwo\n", 3).as_deref(), Some("one\n\n---\n\ntwo\n"));
}

// spec: EDIT-323
#[test]
fn edit_323_what_is_inserted_never_cuts_a_link_apart() {
    let text = "see [[Welcome|the world]] now";
    let (new, _) = apply(Entry::Cmd(Cmd::WikiLink), text, 8..8).expect("on");
    assert!(new.contains("[[Welcome|the world]]"), "{new:?}");
}

// spec: EDIT-324
#[test]
fn edit_324_the_entries_on_top_fit_the_place() {
    let at = |text: &str, word: &str| context(text, text.find(word).expect("the word"));
    assert_eq!(at("| a | b |\n|---|---|\n| c | d |\n", "c"), [Entry::RowAbove, Entry::RowBelow, Entry::ColumnLeft, Entry::ColumnRight]);
    assert_eq!(at("- item\n", "item"), [Entry::AnotherItem, Entry::SubItem]);
    assert_eq!(at("> said\n", "said"), [Entry::QuoteLine, Entry::NestedCallout]);
    assert_eq!(at("> [!carousel]\n> ![[a.png]]\n", "a.png")[0], Entry::AnotherSlide);
    assert_eq!(at("## Title\n", "Title"), [Entry::HeadingSame, Entry::HeadingDeeper]);
    assert_eq!(at("![[a.png]]\n", "a.png"), [Entry::Caption, Entry::MakeCarousel]);
    assert!(at("```\ncode\n```\n", "code").is_empty());
}

// spec: EDIT-324
#[test]
fn edit_324_rows_and_columns_are_added_where_the_click_was() {
    let text = "| a | b |\n|---|---|\n| c | d |\n";
    let at = text.find('c').unwrap();
    let run = |e| apply(e, text, at..at).expect("on").0;
    assert!(run(Entry::RowAbove).lines().nth(2).is_some_and(|l| !l.contains('c')), "{}", run(Entry::RowAbove));
    assert!(run(Entry::RowBelow).lines().nth(3).is_some_and(|l| !l.contains('c')));
    let left = run(Entry::ColumnLeft);
    assert_eq!(table::cell_ranges(left.lines().nth(2).unwrap()).len(), 3, "{left}");
    assert!(left.lines().nth(2).unwrap().trim_start_matches('|').split('|').next().unwrap().trim().is_empty(), "{left}");
    // nothing goes above the header
    assert_eq!(apply(Entry::RowAbove, text, 2..2), None);
}

// spec: EDIT-325
#[test]
fn edit_325_the_level_of_the_section_and_of_the_line_are_known() {
    let text = "intro\n# A\n## B\ntext\n```\n# not one\n```\n";
    let at = |word: &str| heading_levels(text, text.find(word).unwrap());
    assert_eq!(at("intro"), (None, None));
    assert_eq!(at("B"), (Some(2), Some(2)));
    assert_eq!(at("text"), (None, Some(2)));
    assert_eq!(at("not one"), (None, Some(2)));
    use popup::{heading_mark, Mark};
    assert_eq!([0, 1, 2, 3, 4].map(|l| heading_mark(l, Some(2))), [None, Some(Mark::Higher), Some(Mark::Section), Some(Mark::Deeper), None]);
    assert_eq!(heading_mark(1, None), None);
}

// spec: EDIT-326
#[test]
fn edit_326_an_entry_that_would_break_what_it_is_in_is_off_with_its_reason() {
    let why = |text: &str, word: &str, e: Entry| {
        let at = text.find(word).expect("the word") + 1;
        off(e, text, at..at)
    };
    assert_eq!(why("---\ntitle: x\n---\n", "title", Entry::Cmd(Cmd::Bold)), Some(Why::FrontMatter));
    assert_eq!(why("```\ncode\n```\n", "code", Entry::Cmd(Cmd::Bold)), Some(Why::CodeBlock));
    assert_eq!(why("$a+b$\n", "a+b", Entry::Cmd(Cmd::Bold)), Some(Why::Formula));
    assert_eq!(why("| a |\n|---|\n| cell |\n", "cell", Entry::Cmd(Cmd::Rule)), Some(Why::TableCell));
    assert_eq!(why("| a |\n|---|\n| cell |\n", "cell", Entry::Cmd(Cmd::Bold)), None);
    // where a press with the toolbar's button is off, so is the entry
    for cmd in menu_commands() {
        let off_in_cell = why("| a |\n|---|\n| cell |\n", "cell", Entry::Cmd(cmd)) == Some(Why::TableCell);
        assert_eq!(off_in_cell, !crate::format_bar::enabled_in(cmd, true), "{cmd:?}");
    }
}

// spec: EDIT-322, EDIT-331
#[test]
fn edit_322_every_button_of_the_toolbar_with_a_key_is_in_the_menu() {
    let menu = menu_commands();
    for (_, cmd) in crate::note_entries::BUTTON_KEYS {
        assert!(menu.contains(&cmd), "{cmd:?}");
        assert!(!crate::note_entries::of(cmd).name.starts_with("menu-"), "{cmd:?}");
    }
}

// spec: EDIT-323
#[test]
fn edit_323_a_block_goes_behind_a_quote_callout_or_list_item_and_no_word_leaves_it() {
    let rule = |text: &str, word: &str| apply(Entry::Cmd(Cmd::Rule), text, text.find(word).unwrap()..text.find(word).unwrap()).expect("on").0;
    assert_eq!(rule("> one two\n> three\n\nafter", "two"), "> one two\n> three\n\n---\n\nafter");
    assert_eq!(rule("> [!note] t\n> body words\nlazy\n", "words"), "> [!note] t\n> body words\nlazy\n\n---\n");
    assert_eq!(rule("- one two\n  more\n\n  still\n- next\n", "two"), "- one two\n  more\n\n  still\n\n---\n\n- next\n");
    assert_eq!(rule("- a\n  b c\n- d\n", "c"), "- a\n  b c\n\n---\n\n- d\n");
    assert_eq!(rule("1. a b\n\ntext\n", "b"), "1. a b\n\n---\n\ntext\n");
    assert_eq!(rule("> a b\r\n> c\r\n", "b"), "> a b\r\n> c\r\n\r\n---\r\n");
    // at the start of the first line it goes in front
    assert_eq!(rule("> one\n> two\n", "one"), "---\n\n> one\n> two\n");
    for text in ["> q w e\n> r t\n", "> [!tip]\n> q w\n> - e r\n", "- q w\n  e r\n"] {
        for at in places(text) {
            for entry in [Entry::Cmd(Cmd::Rule), Entry::Cmd(Cmd::Table), Entry::Cmd(Cmd::CodeBlock), Entry::Cmd(Cmd::PageBreak)] {
                let Some((new, _)) = apply(entry, text, at..at) else { continue };
                for line in text.lines() {
                    assert!(new.lines().any(|l| l == line), "{entry:?} at {at} of {text:?} broke {line:?}: {new:?}");
                }
            }
        }
    }
}

// spec: LINK-085, EDIT-324
#[test]
fn link_085_the_caption_entry_in_a_table_row_writes_escaped_bars() {
    let row = |cell: &str| format!("| a |\n|---|\n| {cell} |\n");
    for (before, after) in [("![[a.png]]", "![[a.png\\|]]"), ("![[a.png\\|300]]", "![[a.png\\|\\|300]]")] {
        let text = row(before);
        let out = apply(Entry::Caption, &text, text.find("a.png").unwrap()..text.find("a.png").unwrap()).unwrap();
        assert_eq!(out.0, row(after));
        // the cursor stands where the words go, between the bars
        assert!(out.0[..out.1.start].ends_with("a.png\\|"), "{:?}", &out.0[..out.1.start]);
    }
}
