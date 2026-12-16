//! What the preview of the box shows (CHAT-507): the HTML that the message will carry, drawn by the code that draws
//! the `formatted_body` of a received message (CHAT-506), and **not** Shale's own rendering of a note. Text that
//! CHAT-505 rewrote and links that CHAT-504 made plain text show as they will be sent.

use super::markdown;
use super::private;

/// The longest text that is converted on every keystroke, in characters (CHAT-507); a longer one is converted
/// when it is sent.
pub const LONG: usize = 20_000;

/// What the preview of a text is.
#[derive(Debug, PartialEq, Eq)]
pub enum Preview {
    /// nothing to send: nothing to show
    Blank,
    /// "Preview off for long text"
    TooLong,
    /// the HTML of the message (a plain message is its text in paragraphs)
    Html(String),
    /// Shale cannot tell what is private (CHAT-570): nothing is sent, so nothing is shown (the line under the buttons says why)
    Doubt,
}

/// The preview of the text of a box, as it is at this moment.
pub fn preview(text: &str) -> Preview {
    if text.chars().count() > LONG {
        return Preview::TooLong;
    }
    if private::find(text).is_err() {
        return Preview::Doubt;
    }
    match markdown::convert(text) {
        Some(c) => Preview::Html(c.shown_html()),
        None => Preview::Blank,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-507, CHAT-570
    #[test]
    fn chat_507_the_preview_shows_no_comment_and_a_text_in_doubt_has_no_preview() {
        let html = |t: &str| match preview(t) {
            Preview::Html(h) => h,
            other => panic!("{t:?}: {other:?}"),
        };
        for text in ["a <!-- SECRET --> b", "a\n<!--\nSECRET\n-->\nb", "a %%SECRET%% b", "a\n<!-- shale-list SECRETless -->\nb", "a\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\nb"] {
            assert!(!html(text).contains("SECRET"), "{text:?}");
        }
        for text in ["50 %% x\n%%SECRET%%", "a <!-- SECRET", "<!%%x%%-- SECRET -->", "<!-- a <!-- b --> SECRET -->", "<!-- shale: mine -->\nSECRET"] {
            assert_eq!(preview(text), Preview::Doubt, "{text:?}");
        }
        // a text too long to be read on every key is not read for this either
        assert_eq!(preview(&format!("%% {}", "x".repeat(LONG))), Preview::TooLong);
    }

    // spec: CHAT-570, #1485
    #[test]
    fn chat_570_a_percent_comment_that_holds_an_opener_nothing_closes_has_no_preview() {
        for text in ["%% a <!-- b %% SECRET -->", "ok\n%% a\n<!-- b\n%% SECRET -->"] {
            assert_eq!(preview(text), Preview::Doubt, "{text:?}");
        }
        for text in ["%% a <!-- x --> b %% ok", "a --> b"] {
            assert!(matches!(preview(text), Preview::Html(_)), "{text:?}");
        }
    }

    // spec: CHAT-507
    #[test]
    fn chat_507_the_preview_is_the_converted_html_not_the_notes_own_rendering() {
        let html = |t: &str| match preview(t) {
            Preview::Html(h) => h,
            other => panic!("{t:?}: {other:?}"),
        };
        // what CHAT-505 rewrote shows as it will be sent: a callout is a quote, an embed is a name
        assert_eq!(html("> [!note] Title\n> text"), "<blockquote><p><strong>Note: Title</strong><br>text</p></blockquote>");
        assert_eq!(html("![[Private/Plan]]"), "<p>Plan</p>");
        assert_eq!(html("[[Private/Plan|the plan]] %%secret%%"), "<p>the plan</p>");
        // a link that is not allowed is text
        assert_eq!(html("[x](javascript:alert(1))"), "<p>x</p>");
        // it is the very HTML that is sent
        for text in ["**a** _b_", "- x\n- y", "| a | b |\n|---|---|\n| 1 | 2 |", "plain words", "```rust\nx\n```"] {
            assert_eq!(html(text), markdown::convert(text).unwrap().shown_html(), "{text}");
        }
        assert_eq!(preview(""), Preview::Blank);
        assert_eq!(preview(" \n "), Preview::Blank);
        assert_eq!(preview("%%x%%"), Preview::Blank);
        assert_eq!(preview("<!-- x -->"), Preview::Blank);
        // it follows the text, up to the limit; a longer text is not converted on every key
        assert_eq!(html("a"), "<p>a</p>");
        assert_eq!(html("ab"), "<p>ab</p>");
        assert!(matches!(preview(&"x".repeat(LONG)), Preview::Html(_)));
        assert_eq!(preview(&"x".repeat(LONG + 1)), Preview::TooLong);
        assert_eq!(preview(&"é".repeat(LONG + 1)), Preview::TooLong, "characters, not bytes");
        assert!(matches!(preview(&"é".repeat(LONG)), Preview::Html(_)));
    }
}
