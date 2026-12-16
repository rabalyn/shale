//! A footnote in a footnote (EDIT-318): the texts for LaTeX and Typst, and the definitions as pandoc reads them for Word.

use super::footnote_nest::*;

fn text_of(n: &Nested, label: &str) -> String {
    n.texts[label].trim().to_string()
}

// spec: EDIT-318
#[test]
fn edit_318_the_inner_footnote_is_written_into_the_outer_one_in_parentheses() {
    let n = nested_texts("a[^1]\n\n[^1]: x[^2] end\n\n[^2]: inner wörds\n");
    assert_eq!(text_of(&n, "1"), "x (inner wörds) end");
    assert_eq!(text_of(&n, "2"), "inner wörds");
    assert!(n.left.is_empty());
    // lines of a definition are joined as before, and CRLF does not matter
    let n = nested_texts("a[^1]\r\n\r\n[^1]: x\r\n  more [^2]\r\n\r\n[^2]: in\r\n");
    assert_eq!(text_of(&n, "1"), "x more (in)");
    // a label without a definition stays as characters, with no warning
    let n = nested_texts("[^1]: x [^9]\n");
    assert_eq!(text_of(&n, "1"), "x [^9]");
    assert!(n.left.is_empty());
}

// spec: EDIT-318
#[test]
fn edit_318_an_inner_footnote_is_written_once_and_a_circle_is_taken_out() {
    let n = nested_texts("[^1]: a[^2] b[^2]\n\n[^2]: in\n");
    assert_eq!(text_of(&n, "1"), "a (in) b");
    // a circle: the mark that leads back to a footnote that is being written is taken out, its words are there
    let n = nested_texts("[^1]: see [^2]\n\n[^2]: back [^1]\n");
    assert_eq!(text_of(&n, "1"), "see (back)");
    assert_eq!(text_of(&n, "2"), "back (see)");
    // one that names itself
    let n = nested_texts("[^1]: see [^1]\n");
    assert_eq!(text_of(&n, "1"), "see");
    assert!(n.left.is_empty());
}

// spec: EDIT-318
#[test]
fn edit_318_a_deep_chain_stops_at_the_depth_limit_and_says_which_mark_stayed() {
    let mut text = String::new();
    for i in 1..=20 {
        text.push_str(&format!("[^{i}]: level {i} [^{}]\n\n", i + 1));
    }
    text.push_str("[^21]: last\n");
    let n = nested_texts(&text);
    let one = &n.texts["1"];
    assert_eq!(one.matches('(').count(), MAX_DEPTH, "{one}");
    assert!(one.contains("[^18]"), "the mark beyond the limit is characters: {one}");
    let held: Vec<&Left> = n.left.iter().filter(|l| l.outer == "1").collect();
    assert_eq!(held, vec![&Left { outer: "1".into(), inner: "18".into(), why: Held::TooMuch }]);
    let said = warnings("Note.md", &n.left);
    assert!(said.iter().any(|w| w.contains("“Note.md”") && w.contains("“18”") && w.contains("“1”")), "{said:?}");
    assert!(said.iter().all(|w| !w.contains("level")), "never the words: {said:?}");
}

// spec: EDIT-318
#[test]
fn edit_318_a_wide_set_of_footnotes_takes_in_at_most_the_size_limit() {
    let wide = 2000;
    let marks: Vec<String> = (0..wide).map(|i| format!("[^k{i}]")).collect();
    let mut text = format!("[^w]: {}\n\n", marks.join(" "));
    for i in 0..wide {
        text.push_str(&format!("[^k{i}]: {}\n\n", "x".repeat(100)));
    }
    let n = nested_texts(&text);
    let taken = MAX_BYTES / 100;
    assert_eq!(n.left.iter().filter(|l| l.outer == "w").count(), wide - taken);
    assert_eq!(n.texts["w"].matches('(').count(), taken);
    assert!(n.texts["w"].len() < MAX_BYTES + marks.join(" ").len() + 3 * wide, "the output is bounded: {}", n.texts["w"].len());
}

// spec: EDIT-318
#[test]
fn edit_318_word_writes_the_inner_footnote_into_the_definition_and_every_line_stays() {
    let text = "a[^1]\n\n[^1]: x[^2] end\n\n[^2]: inner wörds\n";
    let (out, said) = rewrite_for_pandoc(text, "Note.md");
    assert_eq!(out, "a[^1]\n\n[^1]: x (inner wörds) end\n\n[^2]: inner wörds\n");
    assert!(said.is_empty());
    // CRLF: the ends of the lines stay
    let (out, _) = rewrite_for_pandoc("a[^1]\r\n\r\n[^1]: x[^2]\r\n\r\n[^2]: in\r\n", "Note.md");
    assert_eq!(out, "a[^1]\r\n\r\n[^1]: x (in)\r\n\r\n[^2]: in\r\n");
    // a text without a mark is the text
    assert_eq!(rewrite_for_pandoc("plain\n", "N.md").0, "plain\n");
}

// spec: EDIT-318
#[test]
fn edit_318_word_reads_a_definition_as_pandoc_does_lazy_lines_and_indented_ones_after_a_blank_line() {
    let (out, _) = rewrite_for_pandoc("a[^1]\n\n[^1]: x\nlazy [^2]\n\n    more [^2] and [^3]\n\n[^2]: in\n\n[^3]: three\n", "N.md");
    // the first mark of [^2] is written, the second is taken out (its words are there), [^3] follows
    assert_eq!(out, "a[^1]\n\n[^1]: x\nlazy (in)\n\n    more  and (three)\n\n[^2]: in\n\n[^3]: three\n");
    // a line indented by 2 spaces after a blank line is not part of it (pandoc makes it a paragraph)
    let (out, _) = rewrite_for_pandoc("[^1]: x\n\n  not [^2]\n\n[^2]: in\n", "N.md");
    assert!(out.contains("\n  not [^2]\n"), "{out}");
    // a definition in a quote
    let (out, _) = rewrite_for_pandoc("> [^1]: x [^2]\n> more\n\n[^2]: in\n", "N.md");
    assert_eq!(out, "> [^1]: x (in)\n> more\n\n[^2]: in\n");
}

// spec: EDIT-318
#[test]
fn edit_318_word_escapes_a_mark_that_stays_and_warns_for_one_that_holds_a_block() {
    let (out, said) = rewrite_for_pandoc("[^1]: x [^9] and [^2]\n\n[^2]: > quoted words\n", "N.md");
    assert_eq!(out, "[^1]: x \\[^9] and \\[^2]\n\n[^2]: > quoted words\n");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("“N.md”") && said[0].contains("“2”") && said[0].contains("“1”") && !said[0].contains("quoted words"), "{said:?}");
}

// spec: EDIT-318
#[test]
fn edit_318_word_leaves_code_spans_and_fenced_code_alone() {
    let text = "[^1]: x `[^2]` y\n\n```\n[^3]: z [^2]\n```\n\n[^2]: in\n";
    let (out, _) = rewrite_for_pandoc(text, "N.md");
    assert_eq!(out, text);
}

// spec: EDIT-318
#[test]
fn edit_318_many_footnotes_that_use_one_long_footnote_stay_in_the_limit_of_the_text() {
    let long = MAX_BYTES - 100;
    let outer = MAX_TOTAL / long + 20;
    let mut text = format!("[^z]: {}\n\n", "x".repeat(long));
    for i in 0..outer {
        text.push_str(&format!("[^k{i}]: a[^z]\n\n"));
    }
    let n = nested_texts(&text);
    assert_eq!(n.left.len(), outer - MAX_TOTAL / long);
    assert!(n.texts.values().map(String::len).sum::<usize>() < MAX_TOTAL + long + 16 * outer);
    assert_eq!(nested_texts(&text), n, "the same text gives the same output");
    let (out, said) = rewrite_for_pandoc(&text, "N.md");
    assert!(out.len() < text.len() + MAX_TOTAL + 16 * outer && said.len() == outer - MAX_TOTAL / long);
}

// spec: EDIT-318
#[test]
fn edit_318_word_ends_a_definition_at_the_end_of_a_callout_and_at_a_comment_line_and_a_formula_stays() {
    let (out, said) = rewrite_for_pandoc("[^1]: x[^2] y[^3] $a[^2]$\n\n::: {.callout}\n[^2]: in\n:::\n\n[^3]: three\n<!-- list: x -->\n- item\n", "N.md");
    assert!(out.starts_with("[^1]: x (in) y (three) $a[^2]$\n"), "{out}");
    assert!(said.is_empty(), "{said:?}");
}
