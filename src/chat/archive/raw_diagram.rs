//! What the raw file of a diagram says about a name (SEC-033, #1892): pure functions on its bytes. They know no format and no add-on, only the two ways a file hides a name in its text
//! (entities and percent signs) and the signs of a content that cannot be read here (packed text, a file that is no text). In doubt the answer is [`Seen::Unreadable`].

/// How often the entities of a file are taken off: a diagram within a picture's attribute has the entities of a label two or three deep.
const LAYERS: usize = 3;

/// This many characters of base64 in a row are packed content. The smallest packed page with one link has more than twice as many, and an id or a word has fewer.
const PACKED: usize = 60;

/// The most bytes before a packed run that are looked at for the start of a `data:` address.
const ADDRESS: usize = 100;

/// What a file says about a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Named,
    /// it is not named in what can be read, but not everything can
    Unreadable,
    No,
}

/// Does the diagram with these `bytes` name what `names` looks for in a text, as written or behind entities and percent signs?
pub fn look(bytes: Vec<u8>, names: &dyn Fn(&str) -> bool, raw_names: &dyn Fn(&[u8]) -> bool) -> Seen {
    if raw_names(&bytes) {
        return Seen::Named;
    }
    let Ok((mut text, _)) = crate::vault::decode_note(bytes) else { return Seen::Unreadable };
    let mut unreadable = false;
    for _ in 0..=LAYERS {
        if names(&text) || (text.contains('%') && names(&crate::media::percent_decode(&text))) {
            return Seen::Named;
        }
        unreadable |= is_packed(&text);
        let plain = crate::html_markdown::decode_entities(&text);
        if plain == text {
            break;
        }
        text = plain;
    }
    if unreadable {
        Seen::Unreadable
    } else {
        Seen::No
    }
}

/// Does the text hold packed content: a long run of base64 that is not the content of a `data:` address (a picture within the diagram)?
fn is_packed(text: &str) -> bool {
    let b = text.as_bytes();
    let packs = |c: &u8| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'=');
    let mut at = 0;
    while at < b.len() {
        let run = b[at..].iter().take_while(|c| packs(c)).count();
        if run >= PACKED && !ends_with_address(&b[at.saturating_sub(ADDRESS)..at]) {
            return true;
        }
        at += run + 1;
    }
    false
}

/// Do the bytes end with the start of a `data:` address, up to the comma before its content?
fn ends_with_address(before: &[u8]) -> bool {
    let Some(head) = before.strip_suffix(b",") else { return false };
    let Some(start) = head.windows(5).rposition(|w| w == b"data:") else { return false };
    head[start + 5..].iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'+' | b'-' | b'.' | b';' | b'='))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(text: &str) -> Seen {
        let raw = |b: &[u8]| crate::vault::bytes_may_hold(b, "a & b.png");
        look(text.as_bytes().to_vec(), &|t| t.contains("a & b.png"), &raw)
    }

    // spec: SEC-033
    // the break: LAYERS = 1; the percent signs not taken off
    #[test]
    fn sec_033_a_name_behind_entities_and_percent_signs_is_seen() {
        for text in ["a & b.png", "a &amp; b.png", "a &#38; b.png", "a%20%26%20b.png", "&lt;x link=&quot;a &amp;amp; b.png&quot;&gt;", "&lt;x v=&quot;&amp;lt;a href=a &amp;amp;amp; b.png&quot;", "a%20&amp;%20b.png"] {
            assert_eq!(seen(text), Seen::Named, "{text}");
        }
        assert_eq!(seen("<x link=\"other.png\"/>"), Seen::No);
    }

    // spec: SEC-033
    // the break: `is_packed` answers false; `ends_with_address` answers false
    #[test]
    fn sec_033_packed_content_is_doubt_and_a_picture_within_the_file_is_not() {
        let run = "7VZNj5sw".repeat(20);
        assert_eq!(seen(&format!("<diagram>{run}</diagram>")), Seen::Unreadable);
        assert_eq!(seen(&format!("content=\"&lt;diagram&gt;{run}&lt;/diagram&gt;\"")), Seen::Unreadable);
        for head in ["data:image/png,", "data:image/svg+xml;base64,"] {
            assert_eq!(seen(&format!("<x style=\"image={head}{run};\"/>")), Seen::No, "{head}");
            assert_eq!(seen(&format!("<x style=\"image={head}AAAA\"/><diagram>{run}</diagram>")), Seen::Unreadable, "{head}");
        }
        assert_eq!(look(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec(), &|_| false, &|_| false), Seen::Unreadable);
    }
}
