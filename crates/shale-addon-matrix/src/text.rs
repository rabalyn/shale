//! Small pure text helpers of the Matrix code that the core has too (the crate may not use the core, EXT-179): a name as one visible line, the block id
//! of an event for the archive's anchors (CHAT-438) and the size of a file in words.

/// A character that shows nothing or changes the direction of the text around it (Unicode "format" characters: zero-width, bidi marks and
/// overrides, the byte order mark, tags), which a name may use to look like something else (SEC-034).
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}' | '\u{08E2}' | '\u{180E}'
        | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}'
        | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

/// A name or a header value as one line: line breaks and other control characters become a blank, zero-width, bidi and other format characters are removed.
pub fn plain_name(s: &str) -> String {
    let cleaned: String = s.chars().filter(|c| !is_invisible(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The block id of an event, as the archive writes it at the end of a message (`m-` and 16 hex digits): the FNV-1a hash of the event id. Not the event
/// id itself, which holds characters that no block id may (`$`, `:`, `!`). The same function as the archive's `anchor`; the two must stay equal.
pub fn anchor(event_id: &str) -> String {
    let hash = event_id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    format!("m-{hash:016x}")
}

/// A size in words: "300 bytes", "1.5 KB", "2.0 MB".
pub fn size_words(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB {
        format!("{bytes} bytes")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{:.1} MB", b / (KB * KB))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-034
    #[test]
    fn sec_034_a_name_is_one_visible_line() {
        assert_eq!(plain_name("  Ada\u{202E}\u{200B} \n Lovelace\t"), "Ada Lovelace");
        assert_eq!(plain_name("a\u{0007}b"), "a b");
        assert_eq!(plain_name(""), "");
    }

    // spec: CHAT-438
    #[test]
    fn chat_438_the_block_id_of_an_event_is_the_archives_and_holds_no_event_id_character() {
        assert_eq!(anchor("").len(), 18);
        let id = anchor("$abc:matrix.example.org");
        assert!(id.starts_with("m-") && id[2..].bytes().all(|b| b.is_ascii_hexdigit()) && id.len() == 18, "{id}");
        assert_eq!(id, anchor("$abc:matrix.example.org"));
        assert_ne!(id, anchor("$abd:matrix.example.org"));
        // the value the core's `chat::archive::render::anchor` gives for the empty id: FNV-1a's offset basis
        assert_eq!(anchor(""), "m-cbf29ce484222325");
    }

    // spec: CHAT-525
    #[test]
    fn chat_525_a_size_is_said_in_bytes_kilobytes_or_megabytes() {
        assert_eq!(size_words(300), "300 bytes");
        assert_eq!(size_words(1536), "1.5 KB");
        assert_eq!(size_words(2 * 1024 * 1024), "2.0 MB");
    }
}
