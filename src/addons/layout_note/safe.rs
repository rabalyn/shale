//! The one place where the text an add-on proposes is made inert (EXT-116, SEC-041, SEC-042): add-ons are untrusted, so the host and not the
//! crate applies `remote_text` to everything a proposal puts into a note, and keeps the bytes of today's `zammad/note.rs`. The bodies are made
//! inert by the converter (`html_markdown::document`), the lines of a section's block by [`section`](super::section) (`harmless`), the values of
//! the front matter by the scalar rule ([`scalar`](super::scalar)); this file is for the single lines: the title, the text of a heading, the name
//! of a file that was not downloaded and the label of a link.

use crate::remote_text::{neutralise, plain_name};
use shale_source_protocol::validate::check_key;

/// The title (the `# ` line): controls to blanks, trimmed, then made inert, as `note.rs` writes it.
pub fn title(text: &str) -> String {
    neutralise(text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim())
}

/// The text of a section's heading after its number: one line, no invisible or direction character, then made inert (the author of an article).
pub fn heading(text: &str) -> String {
    neutralise(&plain_name(text))
}

/// The name of a file that was not downloaded, as the line of the file shows it (`too_big`).
pub fn file_name(name: &str) -> String {
    neutralise(&plain_name(name))
}

/// A label as text: one line, no invisible or direction character (a link that found no note, a person Zammad does not know).
pub fn label(text: &str) -> String {
    plain_name(text)
}

/// A label inside `[[<path>|<label>]]`: [`label`], and `[`, `]` and `|` become blanks, so it cannot end the link or start another.
pub fn link_label(text: &str) -> String {
    plain_name(&plain_name(text).chars().map(|c| if matches!(c, '[' | ']' | '|') { ' ' } else { c }).collect::<String>())
}

/// A key name that is safe to write into the front matter: a plain key, so a line break or a colon cannot make a second key (EXT-096).
pub fn key_name(key: &str) -> Result<(), String> {
    check_key("layout.keys", key).map_err(|e| format!("layout: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-116
    #[test]
    fn ext_116_a_text_for_a_heading_a_title_a_file_name_a_label_or_a_body_is_made_inert_and_one_line() {
        assert_eq!(title("  Printer [[Secret]]\r\nbroken\u{7} "), "Printer \\[[Secret]]  broken");
        assert_eq!(title("<b>x</b>"), "\\<b>x\\</b>", "raw html is escaped");
        assert_eq!(heading("Ada\r\nBcc: x\u{202E}\u{200B}  <Lovelace> ![[a]], 2026-11-02"), "Ada Bcc: x \\<Lovelace> !\\[[a]], 2026-11-02");
        assert_eq!(file_name("big [[x]]\n.iso file:///etc"), "big \\[[x]] .iso file\\:///etc");
        assert_eq!(label("  Julia\u{200B}\nAgent "), "Julia Agent");
        assert_eq!(label("a [[b]]"), "a [[b]]", "as text a label is only one line, the scalar rule quotes it");
        assert_eq!(link_label("Julia | [Agent] ]]"), "Julia Agent", "no bracket or bar in a link, and no blank run is left");
        assert_eq!(link_label("a|b"), "a b");
        for f in [title, heading, file_name, label, link_label] {
            assert!(!f("a\nb\rc\u{2028}d").contains(['\n', '\r']));
        }
    }

    // spec: EXT-116
    #[test]
    fn ext_116_a_key_name_that_breaks_the_front_matter_is_refused_and_a_value_stays_one_scalar() {
        for ok in ["title", "zammad-id", "a_b.c"] {
            assert!(key_name(ok).is_ok(), "{ok}");
        }
        for bad in ["a: b", "a\nb: c", "", "a b", "a/b", ".x"] {
            assert!(key_name(bad).is_err(), "{bad:?}");
        }
        // a value with a line break is one quoted scalar on one line, a list entry too
        assert_eq!(crate::addons::layout_note::scalar::scalar("one\ntwo: x\n---"), "\"one two: x ---\"");
        assert_eq!(crate::addons::layout_note::scalar::flow_list(&["a\nb".into(), "c, d".into()]), "[a b, \"c, d\"]");
    }
}
