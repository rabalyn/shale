//! The formatting bar of the input box (CHAT-522, #847): seven buttons that put **Markdown** into the text and nothing
//! else. What a button writes is what the person could have typed, so it shows in the preview (CHAT-507) and the
//! converter (CHAT-503) is not touched: no HTML, and none of Shale's own syntax (callouts, `[[links]]`, math).
//!
//! The inline buttons and the line buttons are the editor's own text transforms (`format::apply`, EDIT-027) with the
//! Markdown commands only; the code block and the link are written here, because the box wants them a little
//! differently (the cursor goes after the opening fence for the language, the address of a link is selected).

use crate::format::{self, Cmd};
use crate::keys::Action;
use std::ops::Range;

/// A button of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Bold,
    Italic,
    Code,
    CodeBlock,
    Quote,
    List,
    Link,
}

/// The new text and the selection after the button (bytes).
pub type Out = (String, Range<usize>);

impl Button {
    pub const ALL: [Button; 7] = [Button::Bold, Button::Italic, Button::Code, Button::CodeBlock, Button::Quote, Button::List, Button::Link];

    /// What the button shows.
    pub fn label(self) -> &'static str {
        match self {
            Button::Bold => "B",
            Button::Italic => "I",
            Button::Code => "<>",
            Button::CodeBlock => "{ }",
            Button::Quote => "”",
            Button::List => "•",
            Button::Link => "Link",
        }
    }

    /// What the button is called (the start of its tooltip).
    pub fn name(self) -> &'static str {
        match self {
            Button::Bold => "Bold",
            Button::Italic => "Italic",
            Button::Code => "Code",
            Button::CodeBlock => "Code block",
            Button::Quote => "Quote",
            Button::List => "List",
            Button::Link => "Link",
        }
    }

    /// The name of its control for the UI tests.
    pub fn key(self) -> &'static str {
        match self {
            Button::Bold => "bar-bold",
            Button::Italic => "bar-italic",
            Button::Code => "bar-code",
            Button::CodeBlock => "bar-code-block",
            Button::Quote => "bar-quote",
            Button::List => "bar-list",
            Button::Link => "bar-link",
        }
    }

    /// The key action of the button, when it has one (KEY-055).
    pub fn action(self) -> Option<Action> {
        match self {
            Button::Bold => Some(Action::CHAT_BOLD),
            Button::Italic => Some(Action::CHAT_ITALIC),
            Button::Code => Some(Action::CHAT_CODE),
            Button::Link => Some(Action::CHAT_LINK),
            Button::CodeBlock | Button::Quote | Button::List => None,
        }
    }

    /// The button a key action presses.
    pub fn of_action(a: Action) -> Option<Button> {
        Button::ALL.into_iter().find(|b| b.action() == Some(a))
    }
}

/// Press `button` with the selection `sel` (bytes; a cursor is an empty range) of `text`. `None`: nothing to do.
pub fn apply(button: Button, text: &str, sel: Range<usize>) -> Option<Out> {
    let sel = sel.start.min(text.len())..sel.end.min(text.len());
    match button {
        Button::Bold => format::apply(Cmd::Bold, text, sel),
        Button::Italic => format::apply(Cmd::Italic, text, sel),
        Button::Code => format::apply(Cmd::Code, text, sel),
        Button::Quote => format::apply(Cmd::Quote, text, sel),
        // a second press on numbered lines takes the numbers off, on bulleted lines the bullets
        Button::List => format::apply(if format::is_on(Cmd::Numbered, text, sel.clone()) { Cmd::Numbered } else { Cmd::Bullet }, text, sel),
        Button::CodeBlock => code_block(text, sel),
        Button::Link => link(text, sel),
    }
}

/// A fence around the selection (or an empty one), the cursor after the opening fence for the language; a selection
/// that is a fenced block already loses its fences.
fn code_block(text: &str, sel: Range<usize>) -> Option<Out> {
    let selected = &text[sel.clone()];
    if let Some(inner) = selected.strip_prefix("```").and_then(|r| r.strip_suffix("```")).and_then(|r| r.split_once('\n')).map(|(_, body)| body.strip_suffix('\n').unwrap_or(body)) {
        let mut out = String::from(&text[..sel.start]);
        out.push_str(inner);
        let end = out.len();
        out.push_str(&text[sel.end..]);
        return Some((out, sel.start..end));
    }
    // a fence stands on lines of its own
    let lead = if text[..sel.start].is_empty() || text[..sel.start].ends_with('\n') { "" } else { "\n" };
    let trail = if text[sel.end..].is_empty() || text[sel.end..].starts_with('\n') { "" } else { "\n" };
    let mut out = String::from(&text[..sel.start]);
    out.push_str(lead);
    out.push_str("```");
    let cursor = out.len();
    out.push('\n');
    out.push_str(selected);
    out.push_str("\n```");
    out.push_str(trail);
    out.push_str(&text[sel.end..]);
    Some((out, cursor..cursor))
}

/// `[text](https://)`: a selection becomes the text and the address part is selected; without a selection the cursor
/// goes between the brackets; a selected address becomes the address; a selected link loses its address again.
fn link(text: &str, sel: Range<usize>) -> Option<Out> {
    let selected = &text[sel.clone()];
    if selected.contains('\n') {
        return None;
    }
    let tail = &text[sel.end..];
    let (label, address) = match selected.strip_prefix('[').and_then(|r| r.strip_suffix(')')).and_then(|r| r.split_once("](")) {
        Some((label, _)) => {
            let mut out = String::from(&text[..sel.start]);
            out.push_str(label);
            let end = out.len();
            out.push_str(tail);
            return Some((out, sel.start..end));
        }
        None if selected.starts_with("https://") || selected.starts_with("http://") => ("", selected),
        None => (selected, "https://"),
    };
    let mut out = String::from(&text[..sel.start]);
    out.push('[');
    out.push_str(label);
    out.push_str("](");
    let from = out.len();
    out.push_str(address);
    let to = out.len();
    out.push(')');
    out.push_str(tail);
    // no selection or a selected address: the cursor is between the brackets; else the address is selected
    Some(if label.is_empty() { (out, sel.start + 1..sel.start + 1) } else { (out, from..to) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Press a button on `text` where « and » mark the selection (a `|` is a cursor): the text and selection after it,
    /// written the same way.
    fn press(button: Button, marked: &str) -> String {
        let (text, sel) = if let Some(c) = marked.find('|') {
            (marked.replacen('|', "", 1), c..c)
        } else {
            let (a, b) = (marked.find('«').unwrap(), marked.find('»').unwrap());
            (marked.replacen('«', "", 1).replacen('»', "", 1), a..b - '«'.len_utf8())
        };
        let (out, sel) = apply(button, &text, sel).unwrap();
        let mut shown = out;
        if sel.is_empty() {
            shown.insert(sel.start, '|');
        } else {
            shown.insert(sel.end, '»');
            shown.insert(sel.start, '«');
        }
        shown
    }

    // spec: CHAT-522
    #[test]
    fn chat_522_each_button_wraps_a_selection_unwraps_it_again_and_inserts_markers_without_one() {
        // a selection is wrapped, the selection stays on the words
        assert_eq!(press(Button::Bold, "say «hello» there"), "say **«hello»** there");
        assert_eq!(press(Button::Italic, "say «hello» there"), "say *«hello»* there");
        assert_eq!(press(Button::Code, "say «hello» there"), "say `«hello»` there");
        // a second press unwraps it
        assert_eq!(press(Button::Bold, "say **«hello»** there"), "say «hello» there");
        assert_eq!(press(Button::Italic, "say *«hello»* there"), "say «hello» there");
        assert_eq!(press(Button::Code, "say `«hello»` there"), "say «hello» there");
        // without a selection the markers go in and the cursor between them
        assert_eq!(press(Button::Bold, "say |"), "say **|**");
        assert_eq!(press(Button::Italic, "say |"), "say *|*");
        assert_eq!(press(Button::Code, "say |"), "say `|`");
        // the code block: a fence on lines of its own, the cursor after the opening fence for the language
        assert_eq!(press(Button::CodeBlock, "|"), "```|\n\n```");
        assert_eq!(press(Button::CodeBlock, "text |"), "text \n```|\n\n```");
        assert_eq!(press(Button::CodeBlock, "«let x = 1;»"), "```|\nlet x = 1;\n```");
        assert_eq!(press(Button::CodeBlock, "a\n«b»\nc"), "a\n```|\nb\n```\nc");
        // the link: a selection is the text and the address is selected; a selected address is the address
        assert_eq!(press(Button::Link, "see «this» now"), "see [this](«https://») now");
        assert_eq!(press(Button::Link, "see |"), "see [|](https://)");
        assert_eq!(press(Button::Link, "«https://example.org/a»"), "[|](https://example.org/a)");
        // a second press on a whole link gives its text back
        assert_eq!(press(Button::Link, "see «[this](https://)» now"), "see «this» now");
        // a link is one line
        assert_eq!(apply(Button::Link, "a\nb", 0..3), None);
        // a range past the end is the end
        assert_eq!(apply(Button::Bold, "ab", 5..9).map(|o| o.0), Some("ab****".to_string()));
        // the buttons, their words and their keys
        assert_eq!(Button::ALL.len(), 7);
        for b in Button::ALL {
            assert!(!b.label().is_empty() && !b.name().is_empty() && b.key().starts_with("bar-"), "{b:?}");
        }
        assert_eq!([Action::CHAT_BOLD, Action::CHAT_ITALIC, Action::CHAT_CODE, Action::CHAT_LINK].map(Button::of_action), [Some(Button::Bold), Some(Button::Italic), Some(Button::Code), Some(Button::Link)]);
        assert_eq!(Button::of_action(Action::Save), None);
        assert!(Button::Quote.action().is_none() && Button::List.action().is_none() && Button::CodeBlock.action().is_none());
    }

    // spec: CHAT-522
    #[test]
    fn chat_522_line_buttons_act_on_every_selected_line() {
        assert_eq!(press(Button::Quote, "«one\ntwo»\nthree"), "«> one\n> two»\nthree");
        assert_eq!(press(Button::List, "«one\ntwo»\nthree"), "«- one\n- two»\nthree");
        // a cursor acts on its own line
        assert_eq!(press(Button::Quote, "one\ntw|o\nthree"), "one\n> tw|o\nthree");
        assert_eq!(press(Button::List, "one\ntw|o"), "one\n- tw|o");
        // a second press takes the marker off again, from every line
        assert_eq!(press(Button::Quote, "«> one\n> two»"), "«one\ntwo»");
        assert_eq!(press(Button::List, "«- one\n- two»"), "«one\ntwo»");
        // numbered lines lose their numbers
        assert_eq!(press(Button::List, "«1. one\n2. two»"), "«one\ntwo»");
        // an empty box gets the marker
        assert_eq!(press(Button::List, "|"), "- |");
        assert_eq!(press(Button::Quote, "|"), "> |");
    }

    // spec: CHAT-522
    #[test]
    fn chat_522_the_bar_writes_no_html_and_no_shale_syntax() {
        use crate::chat::composer::markdown::convert;
        let inputs = ["", "word", "two words here", "line one\nline two", "a [[link]] and ==mark== and %%note%% and $x$", "<b>raw</b>", "> [!note] callout", "```\ncode\n```"];
        for button in Button::ALL {
            for text in inputs {
                for sel in [0..0, 0..text.len(), text.len()..text.len()] {
                    let (out, _) = apply(button, text, sel.clone()).unwrap_or((text.to_string(), sel));
                    // what the bar adds to the text is Markdown only: no sign of HTML or of Shale's syntax that was not there
                    for bad in ["<", "[[", "]]", "==", "%%", "$", "[!", "{{", "<!--"] {
                        assert!(out.matches(bad).count() <= text.matches(bad).count(), "{button:?} on {text:?} added {bad:?}: {out:?}");
                    }
                }
            }
        }
        // what it writes is what the converter makes of it: bold, italic, code, a quote, a list and a link
        let html = |s: &str| convert(s).and_then(|c| c.html).unwrap_or_default();
        assert_eq!(html("**x**"), "<p><strong>x</strong></p>");
        assert_eq!(html("*x*"), "<p><em>x</em></p>");
        assert_eq!(html("`x`"), "<p><code>x</code></p>");
        assert!(html("> x").contains("<blockquote>") && html("- x").contains("<ul>") && html("[t](https://a.b)").contains("<a href=\"https://a.b\">t</a>"));
        for (button, text) in [(Button::Bold, "x"), (Button::Italic, "x"), (Button::Code, "x"), (Button::Quote, "x"), (Button::List, "x"), (Button::Link, "x")] {
            let (out, _) = apply(button, text, 0..1).unwrap();
            assert!(convert(&out).is_some(), "{button:?}: {out:?}");
        }
    }
}
