//! The key of the trail as a code that a person types once per device (SYNC-216): 52 characters of
//! Crockford's base32 for the 256 bits and 4 check characters, in groups of 4.

use aws_lc_rs::digest;

/// The bytes of a key.
pub const KEY_BYTES: usize = 32;
/// The characters of the key itself (256 bits in 5 bits each, the last four bits are zero).
const DATA_CHARS: usize = 52;
const CHECK_CHARS: usize = 4;
const GROUP: usize = 4;
/// Crockford's base32: no I, L, O, U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Why a typed code is not a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeError {
    /// Not the length of a code.
    Length,
    /// A character that no code has.
    Character,
    /// The check characters do not fit: the code is mistyped.
    Mistyped,
}

/// The check characters: 20 bits of the SHA-256 of the key.
fn check(key: &[u8]) -> [u8; CHECK_CHARS] {
    let d = digest::digest(&digest::SHA256, key);
    let d = d.as_ref();
    let bits = u32::from(d[0]) << 12 | u32::from(d[1]) << 4 | u32::from(d[2]) >> 4;
    std::array::from_fn(|i| ALPHABET[(bits >> (15 - 5 * i) & 31) as usize])
}

/// The code of `key`, grouped with dashes. The text is a secret: it is shown, never logged.
pub fn show(key: &[u8; KEY_BYTES]) -> zeroize::Zeroizing<String> {
    let mut chars = zeroize::Zeroizing::new(Vec::with_capacity(DATA_CHARS + CHECK_CHARS));
    let (mut acc, mut n) = (0u32, 0u32);
    for &b in key {
        acc = acc << 8 | u32::from(b);
        n += 8;
        while n >= 5 {
            n -= 5;
            chars.push(ALPHABET[(acc >> n & 31) as usize]);
        }
    }
    // the last bit of the 256, followed by four zero bits
    chars.push(ALPHABET[(acc << (5 - n) & 31) as usize]);
    chars.extend_from_slice(&check(key));
    let mut out = zeroize::Zeroizing::new(String::with_capacity(chars.len() + chars.len() / GROUP));
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && i % GROUP == 0 {
            out.push('-');
        }
        out.push(char::from(*c));
    }
    out
}

/// The value of one typed character, with the look-alikes of Crockford.
fn value(c: char) -> Option<u32> {
    let c = match c.to_ascii_uppercase() {
        'I' | 'L' => '1',
        'O' => '0',
        c => c,
    };
    ALPHABET.iter().position(|a| char::from(*a) == c).map(|i| i as u32)
}

/// The key of a typed code. Case, spaces and dashes do not matter.
pub fn read(text: &str) -> Result<zeroize::Zeroizing<[u8; KEY_BYTES]>, CodeError> {
    let mut values = zeroize::Zeroizing::new(Vec::with_capacity(DATA_CHARS + CHECK_CHARS));
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        if values.len() == DATA_CHARS + CHECK_CHARS {
            return Err(CodeError::Length);
        }
        values.push(value(c).ok_or(CodeError::Character)?);
    }
    if values.len() != DATA_CHARS + CHECK_CHARS {
        return Err(CodeError::Length);
    }
    let mut key = zeroize::Zeroizing::new([0u8; KEY_BYTES]);
    let (mut acc, mut n, mut at) = (0u32, 0u32, 0usize);
    for &v in &values[..DATA_CHARS] {
        acc = (acc << 5 | v) & 0xfff;
        n += 5;
        if n >= 8 {
            n -= 8;
            key[at] = (acc >> n) as u8;
            at += 1;
        }
    }
    // the four bits after the key are zero
    let filler = acc & ((1 << n) - 1);
    let expected = check(&key[..]);
    let typed_fits = values[DATA_CHARS..].iter().zip(expected).all(|(v, e)| ALPHABET[*v as usize] == e);
    if filler != 0 || !typed_fits {
        return Err(CodeError::Mistyped);
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> [u8; KEY_BYTES] {
        std::array::from_fn(|i| (i as u8).wrapping_mul(37).wrapping_add(11))
    }

    // spec: SYNC-216
    #[test]
    fn sync_216_a_code_reads_back_whatever_its_case_and_dashes() {
        for k in [[0u8; KEY_BYTES], [0xff; KEY_BYTES], key()] {
            let code = show(&k);
            assert_eq!(code.split('-').count(), 14);
            assert!(code.split('-').all(|g| g.len() == 4));
            assert_eq!(*read(&code).unwrap(), k);
            let loose = code.to_lowercase().replace('-', " ").replace('1', "l").replace('0', "o");
            assert_eq!(*read(&loose).unwrap(), k);
            assert_eq!(*read(&code.replace('-', "")).unwrap(), k);
        }
    }

    // spec: SYNC-216
    #[test]
    fn sync_216_a_mistyped_character_is_said() {
        let code = show(&key()).replace('-', "");
        for at in 0..code.len() {
            let mut chars: Vec<u8> = code.bytes().collect();
            chars[at] = if chars[at] == b'2' { b'3' } else { b'2' };
            let typed = String::from_utf8(chars).unwrap();
            assert_eq!(read(&typed).err(), Some(CodeError::Mistyped), "position {at}");
        }
        assert_eq!(read(&code[1..]).err(), Some(CodeError::Length));
        assert_eq!(read(&format!("{code}2")).err(), Some(CodeError::Length));
        assert_eq!(read(&format!("U{}", &code[1..])).err(), Some(CodeError::Character));
        assert_eq!(read("").err(), Some(CodeError::Length));
    }
}
