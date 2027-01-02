//! The words of a search of a server (EXT-520): how the typed text is split, and whether texts hold words. The protocol sends the
//! text as typed; an add-on that searches word by word splits it here, so that every server's list reads it the same way.

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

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

/// Every piece of `text` in the order typed, split as [`words`] splits it, but without a limit and with doubles; true: it stood in
/// quotes. For a server that splits the text itself and needs to know what belongs together.
pub fn pieces(text: &str) -> Vec<(String, bool)> {
    let mut all = Vec::new();
    let mut rest = text.trim_start_matches(blank);
    while !rest.is_empty() {
        let (piece, after) = first_piece(rest);
        let piece = joined(piece);
        if !piece.is_empty() {
            all.push((piece, rest.starts_with('"')));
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

/// `text` as words are compared: without accents, in lower case, `ß` as `ss`. The whole text is lowered at once, because a
/// Greek sigma depends on where it stands.
fn folded(text: &str) -> String {
    text.nfd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase().replace('ß', "ss")
}

/// `how(text, word)` with both as they are compared. A word of accents alone would be empty then and be held by every text, so
/// it is compared ignoring case only.
fn compared(word: &str, text: &str, how: impl Fn(&str, &str) -> bool) -> bool {
    let wanted = folded(word);
    if wanted.is_empty() {
        how(&text.to_lowercase(), &word.to_lowercase())
    } else {
        how(&folded(text), &wanted)
    }
}

/// Whether `text` holds `word`, as a part of a word too, ignoring case and accents.
pub fn matches(word: &str, text: &str) -> bool {
    compared(word, text, |text, word| text.contains(word))
}

/// Whether `text` begins with `word`, compared as [`matches`] does.
pub fn begins(word: &str, text: &str) -> bool {
    compared(word, text, |text, word| text.starts_with(word))
}

/// Whether each of `words` is held by one of `texts`; true without a word.
pub fn holds_all<W: AsRef<str>, T: AsRef<str>>(words: &[W], texts: &[T]) -> bool {
    words.iter().all(|word| texts.iter().any(|text| matches(word.as_ref(), text.as_ref())))
}

/// Whether two file names are one name ignoring letter case and Unicode form (NFC, then lower case, as Shale compares the names of
/// files); accents count (XWIKI-193).
pub fn same_name(a: &str, b: &str) -> bool {
    let key = |name: &str| name.nfc().collect::<String>().to_lowercase();
    a == b || key(a) == key(b)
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
    fn ext_520_every_piece_is_given_with_its_quotes() {
        let piece = |word: &str, quoted| (word.to_string(), quoted);
        assert_eq!(pieces(" a \"b  c\" a 19\" \"\" \"d"), [piece("a", false), piece("b c", true), piece("a", false), piece("19\"", false), piece("d", true)]);
        assert_eq!(pieces(&"w ".repeat(9)).len(), 9);
        assert!(pieces(" \" ").is_empty());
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

    // spec: EXT-520
    #[test]
    fn ext_520_accents_and_the_sharp_s_make_no_difference() {
        // (ü as one character and as u with a combining mark)
        for accented in ["M\u{fc}ller", "Mu\u{308}ller"] {
            assert!(matches("muller", accented), "{accented:?}");
            assert!(matches(accented, "MULLER and son"), "{accented:?}");
            assert!(begins("mul", accented) && begins(accented, "muller"), "{accented:?}");
        }
        assert!(matches("strasse", "Haupt-Stra\u{df}e") && matches("Stra\u{df}e", "HAUPTSTRASSE"));
        // (the sigma at the end of a word is another letter than the one inside)
        assert!(matches("\u{39f}\u{394}\u{39f}\u{3a3}", "\u{3bf}\u{3b4}\u{3cc}\u{3c2}"));
        assert!(!begins("ller", "M\u{fc}ller"));
        assert!(!matches("o", "\u{f8}") && !matches("l", "\u{142}"), "these have no accent mark in Unicode");
    }

    // spec: EXT-520
    #[test]
    fn ext_520_a_word_of_accents_alone_is_not_held_by_every_text() {
        assert!(!matches("\u{301}", "abc"));
        assert!(!begins("\u{301}\u{308}", "abc"));
        assert!(matches("\u{301}", "e\u{301}"));
    }

    // spec: XWIKI-193
    #[test]
    fn xwiki_193_names_are_compared_ignoring_letter_case_and_unicode_form_but_not_accents() {
        assert!(same_name("pic.png", "pic.png") && same_name("", ""));
        assert!(same_name("pic.png", "Pic.PNG"));
        // (é as one character and as e with a combining mark)
        assert!(same_name("caf\u{e9}.png", "Cafe\u{301}.PNG"));
        assert!(same_name("Stra\u{df}e.pdf", "STRA\u{1e9e}E.PDF"));
        assert!(!same_name("Stra\u{df}e.pdf", "Strasse.pdf"));
        assert!(!same_name("pic.png", "pig.png") && !same_name("pic.png", "pic.png.bak") && !same_name("pic.png", ""));
        assert!(!same_name("resume.pdf", "r\u{e9}sum\u{e9}.pdf"));
    }
}
