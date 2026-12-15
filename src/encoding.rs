//! Text encodings every part of Shale shares: base64 (standard and URL alphabet) and the percent and
//! form encoding of OAuth requests. Core service, EXT-040: mail, the clipper, update checks and the
//! sign-ins use them, and none of them belongs to a source.

use zeroize::Zeroizing;

/// Base64 decoder that skips line breaks and other stray characters and takes both alphabets
/// (standard and URL).
pub fn base64_decode(s: &[u8]) -> Vec<u8> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in s {
        if c == b'=' {
            break;
        }
        let Some(v) = val(c) else { continue };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

/// Base64 with the standard alphabet and padding.
pub fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Base64 with the URL alphabet and no padding (RFC 4648 §5), as PKCE wants it.
pub fn base64url(data: &[u8]) -> String {
    base64_encode(data).trim_end_matches('=').replace('+', "-").replace('/', "_")
}

/// Append `s` percent-encoded. No intermediate strings: `out` can be a wiped one.
fn pct_push(out: &mut String, s: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match (char::from(b[i + 1]).to_digit(16), char::from(b[i + 2]).to_digit(16)) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `a=b&c=d`, every part percent-encoded. The form can hold a client secret or a token, so it is
/// built in one buffer of the largest possible size (it never reallocates) that is wiped on drop.
pub fn form_body(params: &[(&str, &str)]) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(params.iter().map(|(k, v)| 3 * (k.len() + v.len()) + 2).sum()));
    for (i, (k, v)) in params.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        pct_push(&mut out, k);
        out.push('=');
        pct_push(&mut out, v);
    }
    out
}

/// The parts of a query or form (`a=b&c=d`), percent-decoded.
pub fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').map(|(k, v)| (pct_decode(k), pct_decode(v))).unwrap_or((pct_decode(p), String::new()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-040
    #[test]
    fn base64_goes_both_ways_in_both_alphabets() {
        assert_eq!(base64_decode(b"SGFsbG8g\r\nV2VsdA=="), b"Hallo Welt");
        assert_eq!(base64_encode(b"Hallo Welt"), "SGFsbG8gV2VsdA==");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        assert_eq!(base64url(&[0xfb, 0xff, 0xfe]), "-__-", "no padding, - and _");
        assert_eq!(base64_decode(b"-__-"), [0xfb, 0xff, 0xfe]);
    }

    // spec: EXT-040
    #[test]
    fn a_form_is_percent_encoded_and_read_back() {
        assert_eq!(form_body(&[("a b", "c&d=e"), ("x", "ü")]).as_str(), "a%20b=c%26d%3De&x=%C3%BC");
        assert_eq!(parse_query("a%20b=c%26d%3De&x=%C3%BC&flag&p=1+2"), vec![("a b".into(), "c&d=e".into()), ("x".into(), "ü".into()), ("flag".into(), String::new()), ("p".into(), "1 2".into())]);
    }
}
