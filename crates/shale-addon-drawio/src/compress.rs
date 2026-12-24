//! Unpacking, bounded (DIO-004, DIO-012, DIO-013). A compressed page is `base64( deflateRaw( encodeURIComponent( xml ) ) )`; the way back is
//! base64, raw inflate, percent-decoding with the rules of `decodeURIComponent`. Everything that grows (the inflate, the percent-decoding)
//! is stopped at the bytes the [`Budget`] has left, while it grows and not afterwards, so a deflate bomb never gets to be large.

use crate::error::Error;
use base64::alphabet;
use base64::engine::general_purpose::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::Engine;
use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::{decompress_to_vec_with_limit, decompress_to_vec_zlib_with_limit, TINFLStatus};

/// Standard base64 that forgives what a hand-edited or pretty-printed file may do: missing padding and non-zero trailing bits.
const LENIENT: GeneralPurpose = GeneralPurpose::new(&alphabet::STANDARD, GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::Indifferent));

/// Why an unpacking step stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unpack {
    /// The output would pass the limit; `produced` bytes had been made when it was stopped (never more than the limit).
    TooBig { produced: usize },
    /// The input is not what it should be.
    Damaged,
}

/// The unpacked bytes all pages of one file may still make (DIO-012). One budget is shared by every page, by the text of a PNG and by
/// the `content` of an SVG, so many small pages cannot add up to more than the total.
#[derive(Clone, Debug)]
pub struct Budget {
    limit: usize,
    left: usize,
}

impl Budget {
    /// A budget of `limit` bytes.
    pub fn new(limit: usize) -> Budget {
        Budget { limit, left: limit }
    }

    /// The bytes still allowed.
    pub fn left(&self) -> usize {
        self.left
    }

    /// The error that says the budget is used up.
    pub fn exceeded(&self) -> Error {
        Error::UnpackedTooLarge { limit: self.limit }
    }

    /// Spends `n` bytes, or says that the budget is used up (nothing is spent then).
    pub fn take(&mut self, n: usize) -> Result<(), Error> {
        if n > self.left {
            return Err(self.exceeded());
        }
        self.left -= n;
        Ok(())
    }
}

/// Inflates `data` (raw deflate, or zlib with `zlib`) to at most `max` bytes.
pub fn inflate(data: &[u8], zlib: bool, max: usize) -> Result<Vec<u8>, Unpack> {
    let result = if zlib { decompress_to_vec_zlib_with_limit(data, max) } else { decompress_to_vec_with_limit(data, max) };
    match result {
        Ok(out) => Ok(out),
        Err(e) if e.status == TINFLStatus::HasMoreOutput => Err(Unpack::TooBig { produced: e.output.len().min(max) }),
        Err(_) => Err(Unpack::Damaged),
    }
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// `decodeURIComponent` on bytes: `%XX` becomes the byte, every other byte stays (`+` too), the result must be UTF-8, and a `%` that is not
/// followed by two hex digits is an error, as in a browser. The output is stopped at `max` bytes while it is made.
pub fn percent_decode(input: &[u8], max: usize) -> Result<String, Unpack> {
    let mut out: Vec<u8> = Vec::with_capacity(input.len().min(max));
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%' {
            let high = input.get(i + 1).copied().and_then(hex);
            let low = input.get(i + 2).copied().and_then(hex);
            match (high, low) {
                (Some(h), Some(l)) => out.push(h * 16 + l),
                _ => return Err(Unpack::Damaged),
            }
            i += 3;
        } else {
            out.push(input[i]);
            i += 1;
        }
        if out.len() > max {
            return Err(Unpack::TooBig { produced: max });
        }
    }
    String::from_utf8(out).map_err(|_| Unpack::Damaged)
}

/// Removes the control characters draw.io's `zapGremlins` removes: all below a space except tab, line feed and carriage return.
pub fn zap_gremlins(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}')).collect()
}

/// The XML of a compressed page (DIO-004): `text` is the text of the `<diagram>` element. The inflated bytes are charged to `budget`.
pub fn unpack_page(text: &str, budget: &mut Budget) -> Result<String, Error> {
    unpack_exact(text, budget).map(|xml| zap_gremlins(&xml))
}

/// The text of a compressed page for `xml`, as draw.io writes it: `base64( deflateRaw( encodeURIComponent( xml ) ) )`.
pub fn pack_page(xml: &str) -> String {
    let mut encoded = String::with_capacity(xml.len());
    for b in xml.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            encoded.push(char::from(b));
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    STANDARD.encode(compress_to_vec(encoded.as_bytes(), 6))
}

/// [`unpack_page`] without the removal of control characters: the XML exactly as it was packed.
pub fn unpack_exact(text: &str, budget: &mut Budget) -> Result<String, Error> {
    let compact: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let raw = LENIENT.decode(&compact).map_err(|_| Error::BadBase64)?;
    let max = budget.left();
    let bytes = match inflate(&raw, false, max) {
        Ok(bytes) => bytes,
        Err(Unpack::TooBig { .. }) => return Err(budget.exceeded()),
        // a writer that wrapped the data in a zlib header is read too
        Err(Unpack::Damaged) => match inflate(&raw, true, max) {
            Ok(bytes) => bytes,
            Err(Unpack::TooBig { .. }) => return Err(budget.exceeded()),
            Err(Unpack::Damaged) => return Err(Error::BadDeflate),
        },
    };
    budget.take(bytes.len())?;
    match percent_decode(&bytes, bytes.len()) {
        Ok(xml) => Ok(xml),
        Err(Unpack::TooBig { .. }) => Err(budget.exceeded()),
        Err(Unpack::Damaged) => Err(Error::BadPercent),
    }
}
