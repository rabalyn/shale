//! The values of the front matter (EXT-096, ZAM-050): the one YAML that every add-on's notes are written in. These are
//! the scalar rule and the flow list of today's `zammad/note.rs`, moved here so that mail, Paperless-ngx and the Matrix
//! archive write the same text.

use shale_source_protocol::KeyValue;

/// Whether a value can be written as a plain YAML scalar.
fn plain_ok(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    if s.is_empty() || s != s.trim() || s.contains(['\n', '\r', '\t']) || s.contains(": ") || s.contains(" #") || s.ends_with(':') || s.contains(['[', ']', '{', '}', ',', '`', '"']) {
        return false;
    }
    if s.starts_with(['-', '?', ':', '#', '&', '*', '!', '|', '>', '\'', '%', '@', '`', '<']) {
        return false;
    }
    if matches!(low.as_str(), "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "y" | "n" | "~") {
        return false;
    }
    // a number is a number, not text (a ticket number is `Quoted` by its add-on)
    low.parse::<f64>().is_err()
}

/// A value of the front matter: plain when it can be, else in double quotes on one line.
pub fn scalar(s: &str) -> String {
    let one: String = s
        .chars()
        .map(|c| match c {
            // a NUL is shown, not blanked: a note that holds one is not read (#1487)
            '\0' => '\u{fffd}',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_string();
    if plain_ok(&one) {
        one
    } else {
        format!("\"{}\"", one.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// `[a, b, c]` with each entry a [`scalar`].
pub fn flow_list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|i| scalar(i)).collect::<Vec<_>>().join(", "))
}

/// A text that is always in double quotes (the ticket number): a quote inside it is dropped.
pub fn quoted(s: &str) -> String {
    format!("\"{}\"", crate::remote_text::replace_nul(&s.replace('"', "")))
}

/// The line text of a value, or `None` when it says nothing and the key is left out (ZAM-050: an empty text, `""`, an
/// empty list).
pub fn render(value: &KeyValue) -> Option<String> {
    let text = match value {
        KeyValue::Text(s) => scalar(s),
        KeyValue::Quoted(s) => quoted(s),
        KeyValue::Number(n) => n.to_string(),
        // (the bare `true` or `false`, ZAM-057)
        KeyValue::Bool(b) => b.to_string(),
        KeyValue::List(l) => flow_list(l),
        // (a link is made text or a wiki link before it comes here, `link::resolve`)
        KeyValue::Link(_) | KeyValue::Links(_) | KeyValue::Unknown => return None,
    };
    (!value.is_empty() && !text.is_empty() && text != "\"\"").then_some(text)
}

/// The text of a value as an identity compares it: the text itself, a number as written.
pub fn identity_text(value: &KeyValue) -> Option<String> {
    match value {
        KeyValue::Text(s) | KeyValue::Quoted(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        KeyValue::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-096, ZAM-050, EXT-095
    #[test]
    fn ext_096_values_are_plain_when_they_can_be_and_quoted_when_they_must_be() {
        assert_eq!(scalar("VPN bricht ab"), "VPN bricht ab");
        assert_eq!(scalar("Festplatte zu 95% voll"), "Festplatte zu 95% voll");
        assert_eq!(scalar("a: b"), "\"a: b\"");
        assert_eq!(scalar("yes"), "\"yes\"");
        assert_eq!(scalar("12345"), "\"12345\"");
        assert_eq!(scalar("[x]"), "\"[x]\"");
        assert_eq!(scalar("say \"hi\"\nnow"), "\"say \\\"hi\\\" now\"");
        assert_eq!(scalar("#tag"), "\"#tag\"");
        assert_eq!(scalar(""), "\"\"");
        assert_eq!(flow_list(&["a".into(), "b c".into(), "d: e".into()]), "[a, b c, \"d: e\"]");
    }

    // spec: EXT-096
    #[test]
    fn ext_096_a_value_that_says_nothing_is_left_out_and_the_others_are_rendered_by_their_type() {
        assert_eq!(render(&KeyValue::Text("x".into())).as_deref(), Some("x"));
        assert_eq!(render(&KeyValue::Quoted("2026\"0001".into())).as_deref(), Some("\"20260001\""));
        assert_eq!(render(&KeyValue::Number(7.into())).as_deref(), Some("7"));
        assert_eq!(render(&KeyValue::List(vec!["a".into()])).as_deref(), Some("[a]"));
        for empty in [KeyValue::Text(String::new()), KeyValue::Text("  ".into()), KeyValue::Quoted(String::new()), KeyValue::List(vec![]), KeyValue::Unknown] {
            assert_eq!(render(&empty), None, "{empty:?}");
        }
        assert_eq!(identity_text(&KeyValue::Number(4711.into())).as_deref(), Some("4711"));
        assert_eq!(identity_text(&KeyValue::Text(" Work ".into())).as_deref(), Some("Work"));
        assert_eq!(identity_text(&KeyValue::List(vec!["a".into()])), None);
    }
}
