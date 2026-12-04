//! The text of a PDF for the `expect-pdf` and `absent-pdf` steps of a `--keys` script (DEV-116, #965): the page streams of the
//! PDFs of the built-in export (PDF-001) are deflated, so a plain text search of the file cannot see the words on the pages.
//! This reads them back: every stream of the file that inflates (or that is a plain content stream) is scanned for the text
//! operators `Tj`, `TJ`, `'` and `"`, and their strings, written in the byte encoding of the built-in export (WinAnsi), are
//! the text of the page. It is a check for tests, not a PDF reader: fonts with their own glyph numbers (the Typst engine, which
//! writes `Identity-H` strings) and text drawn as outlines (the hand-drawn font, characters outside WinAnsi) give no text.

/// The text of the pages of a PDF: the text of every page stream in file order, one line for each baseline (the runs of one
/// line follow each other without a separator, as the writer splits a line when the style changes), lines separated by `\n`.
/// A file without a text it can read gives an empty string.
pub fn page_text(pdf: &[u8]) -> String {
    let mut out = String::new();
    let mut at = 0;
    while let Some(found) = find(pdf, b"stream", at) {
        let after = found + b"stream".len();
        // `endstream` also holds "stream"; a keyword is followed by a line break, and the data starts after it
        let is_keyword = found == 0 || pdf[found - 1] != b'd';
        let mut from = after;
        if pdf.get(from) == Some(&b'\r') {
            from += 1;
        }
        if !is_keyword || pdf.get(from) != Some(&b'\n') {
            at = after;
            continue;
        }
        from += 1;
        let Some(end) = find(pdf, b"endstream", from) else { break };
        let data = &pdf[from..end];
        let trimmed = data.strip_suffix(b"\r\n").or_else(|| data.strip_suffix(b"\n")).unwrap_or(data);
        let content = miniz_oxide::inflate::decompress_to_vec_zlib(data).or_else(|_| miniz_oxide::inflate::decompress_to_vec_zlib(trimmed)).unwrap_or_else(|_| data.to_vec());
        let text = content_text(&content);
        if !text.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&text);
        }
        at = end + b"endstream".len();
    }
    out
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

/// The text shown by one content stream: the strings in front of a text-showing operator, a new line whenever the baseline (the
/// last number of `Tm`) changes or a `Td`, `TD`, `T*`, `'` or `"` moves it.
fn content_text(content: &[u8]) -> String {
    let mut out = String::new();
    let mut pending = String::new();
    let mut numbers: Vec<f64> = Vec::new();
    let mut baseline: Option<f64> = None;
    let mut new_line = false;
    let mut i = 0;
    while i < content.len() {
        let c = content[i];
        match c {
            b'(' => {
                let (bytes, next) = literal(content, i + 1);
                pending.extend(bytes.into_iter().map(win_ansi_char));
                i = next;
            }
            b'<' if content.get(i + 1) == Some(&b'<') => i += 2,
            b'<' => {
                let end = content[i + 1..].iter().position(|b| *b == b'>').map_or(content.len(), |p| i + 1 + p);
                let digits: Vec<u8> = content[i + 1..end].iter().filter_map(|b| (*b as char).to_digit(16).and_then(|d| u8::try_from(d).ok())).collect();
                pending.extend(digits.chunks(2).map(|p| win_ansi_char(p[0] * 16 + p.get(1).copied().unwrap_or(0))));
                i = end + 1;
            }
            b'%' => i = content[i..].iter().position(|b| *b == b'\n').map_or(content.len(), |p| i + p),
            c if c.is_ascii_whitespace() || matches!(c, b'[' | b']' | b'>' | b'{' | b'}') => i += 1,
            _ => {
                // a name (`/F1`), a number or an operator: up to the next delimiter
                let start = i;
                i += 1;
                while i < content.len() && !content[i].is_ascii_whitespace() && !b"/[]()<>%{}".contains(&content[i]) {
                    i += 1;
                }
                let word = String::from_utf8_lossy(&content[start..i]);
                if let Ok(n) = word.parse::<f64>() {
                    numbers.push(n);
                    continue;
                }
                if c == b'/' {
                    continue;
                }
                match word.as_ref() {
                    "Tm" => {
                        if let Some(y) = numbers.get(5).copied() {
                            new_line |= baseline.is_some_and(|b| (b - y).abs() > 0.01);
                            baseline = Some(y);
                        }
                    }
                    "Td" | "TD" | "T*" => new_line = true,
                    "Tj" | "TJ" | "'" | "\"" => {
                        new_line |= matches!(word.as_ref(), "'" | "\"");
                        if !pending.is_empty() {
                            if new_line && !out.is_empty() {
                                out.push('\n');
                            }
                            new_line = false;
                            out.push_str(&pending);
                        }
                    }
                    _ => {}
                }
                pending.clear();
                numbers.clear();
            }
        }
    }
    out
}

/// A literal string from just after its `(`: the bytes and where the scan goes on. Balanced parentheses stay in, a backslash
/// escapes (`\n \r \t \b \f \( \) \\`, up to three octal digits, a line break after it is a continuation).
fn literal(content: &[u8], mut i: usize) -> (Vec<u8>, usize) {
    let mut bytes = Vec::new();
    let mut depth = 1;
    while i < content.len() {
        let c = content[i];
        i += 1;
        match c {
            b'(' => {
                depth += 1;
                bytes.push(c);
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                bytes.push(c);
            }
            b'\\' => {
                let Some(&e) = content.get(i) else { break };
                i += 1;
                match e {
                    b'n' => bytes.push(b'\n'),
                    b'r' => bytes.push(b'\r'),
                    b't' => bytes.push(b'\t'),
                    b'b' => bytes.push(8),
                    b'f' => bytes.push(12),
                    b'0'..=b'7' => {
                        let mut v = u32::from(e - b'0');
                        for _ in 0..2 {
                            match content.get(i) {
                                Some(d @ b'0'..=b'7') => {
                                    v = v * 8 + u32::from(d - b'0');
                                    i += 1;
                                }
                                _ => break,
                            }
                        }
                        bytes.push((v & 0xff) as u8);
                    }
                    b'\r' => {
                        if content.get(i) == Some(&b'\n') {
                            i += 1;
                        }
                    }
                    b'\n' => {}
                    other => bytes.push(other),
                }
            }
            _ => bytes.push(c),
        }
    }
    (bytes, i)
}

/// The character of a WinAnsi byte; a byte the encoding leaves undefined (or a control byte) is U+FFFD.
fn win_ansi_char(b: u8) -> char {
    crate::pdf::write::char_of_win_ansi(b).unwrap_or('\u{fffd}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(content: &str, deflated: bool) -> Vec<u8> {
        let data = if deflated { miniz_oxide::deflate::compress_to_vec_zlib(content.as_bytes(), 6) } else { content.as_bytes().to_vec() };
        let mut pdf = b"%PDF-1.5\n1 0 obj\n<< /Length 1 >>\nstream\n".to_vec();
        pdf.extend(data);
        pdf.extend(b"\nendstream\nendobj\n");
        pdf
    }

    // spec: DEV-116
    #[test]
    fn dev_116_the_text_of_a_deflated_page_stream_is_read_back() {
        let pdf = stream("q BT /F1 11.00 Tf 0 Tr 1 0 0 1 72.00 700.00 Tm <48656c6c6f20776f726c64> Tj ET Q", true);
        assert_eq!(page_text(&pdf), "Hello world");
        assert_eq!(page_text(&stream("BT 1 0 0 1 0 0 Tm (plain stream) Tj ET", false)), "plain stream");
    }

    // spec: DEV-116
    #[test]
    fn dev_116_runs_of_one_baseline_join_and_a_new_baseline_is_a_new_line() {
        let ops = "BT 1 0 0 1 72 700 Tm <48656c6c6f20> Tj ET BT 1 0 0 1 100 700 Tm <626f6c64> Tj ET BT 1 0 0 1 72 680 Tm <6e657874> Tj ET";
        assert_eq!(page_text(&stream(ops, true)), "Hello bold\nnext");
        assert_eq!(page_text(&stream("BT (a) Tj 0 -12 Td (b) Tj ET", true)), "a\nb");
    }

    // spec: DEV-116
    #[test]
    fn dev_116_literal_strings_hex_strings_and_arrays_use_the_win_ansi_bytes() {
        // an escaped parenthesis, a nested pair and an octal escape for the a-umlaut
        assert_eq!(page_text(&stream(r"BT (a\(b\) (c) \344) Tj ET", true)), "a(b) (c) \u{e4}");
        assert_eq!(page_text(&stream("BT <80> Tj ET", true)), "\u{20ac}");
        assert_eq!(page_text(&stream("BT [(He) -20 (llo)] TJ ET", true)), "Hello");
        // an odd number of hex digits ends with 0, white space inside a hex string is skipped
        assert_eq!(page_text(&stream("BT <4 1 4> Tj ET", true)), "A@");
    }

    // spec: DEV-116
    #[test]
    fn dev_116_strings_that_are_no_shown_text_are_not_text() {
        // a string for another operator, a name, a comment and a dictionary string
        let ops = "BT /Span << /ActualText (hidden) >> BDC (not shown) gs % (comment) Tj\n(shown) Tj ET";
        assert_eq!(page_text(&stream(ops, true)), "shown");
    }

    // spec: DEV-116
    #[test]
    fn dev_116_several_streams_and_a_file_without_text_are_handled() {
        let mut pdf = stream("BT (one) Tj ET", true);
        pdf.extend(stream("BT (two) Tj ET", false));
        // a stream that is no content (an image, a font) adds nothing, and the word in a string is no stream
        pdf.extend(b"3 0 obj\n<< /Note (stream) >>\nstream\r\n\x00\x01\x02\xff\nendstream\n");
        assert_eq!(page_text(&pdf), "one\ntwo");
        assert_eq!(page_text(b"%PDF-1.5\n%%EOF\n"), "");
        assert_eq!(page_text(b""), "");
        // an unfinished stream ends the scan without a panic
        assert_eq!(page_text(b"stream\nBT (x) Tj ET"), "");
    }

    // spec: DEV-116
    #[test]
    fn dev_116_a_pdf_of_the_built_in_writer_gives_its_words() {
        use crate::pdf::write::{Doc, FontKind, Rgba, TextStyle};
        let mut doc = Doc::new("Test");
        let p = doc.add_page(300.0, 200.0);
        doc.page(p).text(TextStyle::plain(FontKind::Sans, 12.0, Rgba::BLACK), 10.0, 50.0, "Hello Gr\u{fc}\u{df}e (1)");
        let text = page_text(&doc.finish());
        assert!(text.contains("Hello Gr\u{fc}\u{df}e (1)"), "{text:?}");
    }
}
