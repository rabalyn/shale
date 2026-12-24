//! The words of a search of a server (EXT-520): how the typed text is split, and whether texts hold words. The protocol sends the
//! text as typed; an add-on that searches word by word splits it here, so that every server's list reads it the same way.

/// The most pieces of one text: what follows the fourth word is one last piece.
pub const MAX_WORDS: usize = 5;

fn blank(c: char) -> bool {
    c.is_whitespace() || c.is_control()
}

/// The words of `piece` with one blank between them.
fn joined(piece: &str) -> String {
    piece.split(blank).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The first piece of `rest` (which begins with no blank) and what follows it. A `"` at its start opens a piece that reaches to the
/// next `"`, or to the end of the text; elsewhere it is a character like any other (`19"`).
fn first_piece(rest: &str) -> (&str, &str) {
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => rest.find(blank).map_or((rest, ""), |at| rest.split_at(at)),
    }
}

/// The words of a typed text: split at blanks, `"two words"` is one piece without its marks, at most [`MAX_WORDS`] pieces; empty
/// pieces and pieces that are there already (ignoring case) are left out.
pub fn words(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut rest = text.trim_start_matches(blank);
    while !rest.is_empty() {
        let (piece, after) = if all.len() + 1 < MAX_WORDS {
            let (piece, after) = first_piece(rest);
            (joined(piece), after)
        } else {
            (joined(&rest.replace('"', " ")), "")
        };
        let lower = piece.to_lowercase();
        if !piece.is_empty() && !seen.contains(&lower) {
            seen.push(lower);
            all.push(piece);
        }
        rest = after.trim_start_matches(blank);
    }
    all
}

/// For a server that is asked word by word: the places (in `words`) of the words that are asked, those of two characters or more, the
/// longest first, at most `most`; without one, the first word. All words are still compared.
pub fn longest(words: &[String], most: usize) -> Vec<usize> {
    let length = |i: &usize| words[*i].chars().count();
    let mut long: Vec<usize> = (0..words.len()).filter(|i| length(i) >= 2).collect();
    // (stable: words of one length stay in the order typed)
    long.sort_by_key(|i| std::cmp::Reverse(length(i)));
    long.truncate(most);
    if long.is_empty() && !words.is_empty() {
        long.push(0);
    }
    long
}

/// Whether `text` holds `word`, as a part of a word too, ignoring case.
pub fn matches(word: &str, text: &str) -> bool {
    text.to_lowercase().contains(&word.to_lowercase())
}

/// Whether each of `words` is held by one of `texts`; true without a word.
pub fn holds_all<W: AsRef<str>, T: AsRef<str>>(words: &[W], texts: &[T]) -> bool {
    words.iter().all(|word| texts.iter().any(|text| matches(word.as_ref(), text.as_ref())))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-520
    #[test]
    fn ext_520_a_text_is_split_at_blanks_and_quoted_words_stay_together() {
        for (text, expected) in [
            ("", &[][..]),
            ("  core ", &["core"]),
            ("A1 224", &["A1", "224"]),
            ("\"floor 1\" room", &["floor 1", "room"]),
            ("room \"floor  1", &["room", "floor 1"]),
            ("\"a b\"c", &["a b", "c"]),
            ("19\" rack", &["19\"", "rack"]),
            ("Rack rack RACK \"rack\" hall", &["Rack", "hall"]),
            ("a b c d e", &["a", "b", "c", "d", "e"]),
            ("a b c d e \"f g\"  h", &["a", "b", "c", "d", "e f g h"]),
            ("a a b c d e f", &["a", "b", "c", "d", "e f"]),
        ] {
            assert_eq!(words(text), expected, "{text:?}");
        }
    }

    // spec: EXT-520
    #[test]
    fn ext_520_a_bar_splits_no_word() {
        assert_eq!(words("A1|22"), ["A1|22"]);
        assert_eq!(words("site-a A1|22"), ["site-a", "A1|22"]);
    }

    // spec: EXT-520
    #[test]
    fn ext_520_hostile_texts_give_few_clean_words() {
        assert!(words("\"\" \" \"  \"").is_empty());
        assert!(words("\"").is_empty());
        assert_eq!(words("a\u{0}b\tc\n\"d\u{7}e\""), ["a", "b", "c", "d e"]);
        let long = "word ".repeat(10_000);
        assert_eq!(words(&long), ["word"]);
        let many: String = (0..10_000).map(|n| format!("w{n} ")).collect();
        let split = words(&many);
        assert_eq!(split.len(), MAX_WORDS);
        assert!(split[4].starts_with("w4 w5 ") && split[4].ends_with(" w9999"));
        assert_eq!(words(&"ü".repeat(10_000)).len(), 1);
    }

    // spec: EXT-520
    #[test]
    fn ext_520_the_longest_words_are_the_ones_to_ask() {
        let of = |text: &str, most| longest(&words(text), most);
        assert_eq!(of("aa cccc x bb ddd", 3), [1, 4, 0]);
        assert_eq!(of("x yz", 3), [1]);
        assert_eq!(of("b a", 3), [0]);
        assert!(of("", 3).is_empty());
    }

    // spec: EXT-520
    #[test]
    fn ext_520_words_are_held_ignoring_case_as_parts_of_words() {
        assert!(matches("ÜBER", "die überfahrt"));
        assert!(!matches("x", "abc"));
        assert!(holds_all(&["a1", "22"], &["Site A1", "room 224"]));
        assert!(!holds_all(&["a1", "22"], &["Site A1", "room"]));
        // (a word never spans two texts)
        assert!(!holds_all(&["a b"], &["a", "b"]));
        assert!(holds_all::<&str, &str>(&[], &[]));
    }
}
