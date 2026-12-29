// spec: FRG-012
//! The tests of the cleaning of hostile text (FRG-012, FRG-110).

use super::*;
use shale_source_protocol::{check_forge_body, check_forge_line, check_forge_time, check_forge_url, MAX_FORGE_BODY};

#[test]
fn frg_012_a_one_line_field_loses_control_bidi_and_zero_width_characters_and_is_cut() {
    let hostile = "Hostile: bidi \u{202E}exe.txt\u{202C} and zero\u{200B}width\u{FEFF}\u{2060} \u{2066}x\u{2069}\u{061C}\u{200E}\u{200F}\u{0007}\u{0085}\u{009F}\u{007F}\n\ttail";
    let clean = line(hostile, 512);
    assert_eq!(clean, "Hostile: bidi exe.txt and zerowidth xtail");
    assert!(check_forge_line("t", &clean, 512, false).is_ok());
    // every control character of the two ranges of the row, one by one
    for c in ('\u{0}'..='\u{1F}').chain('\u{7F}'..='\u{9F}') {
        assert_eq!(line(&format!("a{c}b"), 10), "ab", "{:?}", c);
    }
    for c in ('\u{202A}'..='\u{202E}').chain('\u{2066}'..='\u{2069}') {
        assert_eq!(line(&format!("a{c}b"), 10), "ab", "{:?}", c);
    }
    // cut to its length in characters, never in the middle of one; surrounding space goes
    assert_eq!(line(&"ä".repeat(600), 512).chars().count(), 512);
    assert_eq!(line("  padded \u{200B} ", 64), "padded");
    assert_eq!(line("\u{202E}\u{200B}", 64), "", "nothing is left of a field of hidden characters");
    assert!(check_forge_line("t", &line(&"x".repeat(5000), 512), 512, false).is_ok());
}

#[test]
fn frg_012_a_body_keeps_its_line_breaks_loses_other_control_characters_and_is_cut_with_a_flag() {
    let (text, cut) = body("Trojan \u{2066}source\u{2069} \u{202E} reversed \u{202C} text\u{0007}\r\n\tline two\u{0000}");
    assert_eq!(text, "Trojan \u{2066}source\u{2069} \u{202E} reversed \u{202C} text\r\n\tline two", "bidi characters are the host's remote_text, a BEL is not a body character");
    assert!(!cut && check_forge_body("b", &text, MAX_FORGE_BODY).is_ok());
    let (text, cut) = body(&"é".repeat(MAX_FORGE_BODY));
    assert!(cut && text.len() <= MAX_FORGE_BODY && check_forge_body("b", &text, MAX_FORGE_BODY).is_ok(), "cut at a character, flagged");
    let sixty_kb = "<script>alert(1)</script> ".repeat(2400);
    let (text, cut) = body(&sixty_kb);
    assert!(!cut && text == sixty_kb, "a 60 KB body passes whole");
}

#[test]
fn frg_012_addresses_colours_and_times_are_the_plain_shapes_or_empty() {
    assert_eq!(url(" https://github.com/o/n/issues/1 "), "https://github.com/o/n/issues/1");
    assert_eq!(url("http://localhost:3000/x"), "http://localhost:3000/x");
    for bad in ["javascript:alert(1)", "file:///etc/passwd", "https://a b/", "https://a/\u{202E}", "https://a/\n", "//x", ""] {
        assert_eq!(url(bad), "", "{bad:?}");
    }
    assert!(check_forge_url("u", &url("https://github.com/x")).is_ok());
    assert_eq!(colour("D73A4A"), "d73a4a");
    assert_eq!(colour("#d73a4a"), "d73a4a");
    for bad in ["red", "12345", "1234567", "zzzzzz", ""] {
        assert_eq!(colour(bad), "", "{bad:?}");
    }
    assert_eq!(time("2026-12-14T15:29:14Z"), "2026-12-14T15:29:14Z");
    for bad in ["yesterday", "2026-12-14", "2026-12-14 15:29:14Z", "2026-12-14T15:29:14Z\u{0007}", ""] {
        assert_eq!(time(bad), "", "{bad:?}");
        assert!(check_forge_time("t", &time(bad)).is_ok());
    }
}

// spec: FRG-230
#[test]
fn frg_230_a_commit_id_from_a_forge_is_hex_of_7_to_64_digits_or_nothing() {
    assert_eq!(sha("0123456789ABCDEF0123456789abcdef01234567"), "0123456789abcdef0123456789abcdef01234567");
    assert_eq!(sha(" abcdef0 "), "abcdef0");
    for bad in ["", "abc", "abcdef", "xyz12345", "abcdef0\n../..", "../../etc/passwd", &"a".repeat(65)] {
        assert_eq!(sha(bad), "", "{bad:?}");
    }
}
