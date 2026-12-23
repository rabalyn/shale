//! The text of a `.drawio.png` (DIO-005). draw.io puts the file in a text chunk with the keyword `mxfile`, percent-encoded. This module walks
//! the chunks of the PNG with checked lengths and checks the CRC of every chunk it passes; it decodes no image. Compressed text chunks
//! are inflated within the [`Budget`].

use crate::compress::{inflate, percent_decode, Budget, Unpack};
use crate::error::Error;

/// The eight bytes every PNG starts with.
pub const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The keyword of the text chunk that holds the file.
const KEYWORD: &[u8] = b"mxfile";

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = crc_table();

/// The CRC-32 of the PNG standard (the one of zip and gzip).
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c = CRC_TABLE[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

fn be32(bytes: &[u8]) -> Option<u32> {
    let four: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
    Some(u32::from_be_bytes(four))
}

/// The text of the `mxfile` chunk of a PNG, decoded. A chunk that is longer than the rest of the file, a CRC that does not match and a file
/// that ends inside a chunk are errors; a PNG with no such chunk is [`Error::NotDrawio`].
pub fn mxfile_text(bytes: &[u8], budget: &mut Budget) -> Result<String, Error> {
    if !bytes.starts_with(&SIGNATURE) {
        return Err(Error::BadPng("it does not start with the PNG signature"));
    }
    let mut pos = SIGNATURE.len();
    loop {
        let rest = bytes.get(pos..).unwrap_or(&[]);
        if rest.len() < 12 {
            return Err(Error::BadPng("the file ends inside a chunk"));
        }
        let len = be32(rest).unwrap_or(0) as usize;
        let total = len.checked_add(12).ok_or(Error::BadPng("a chunk is longer than the file"))?;
        if total > rest.len() {
            return Err(Error::BadPng("a chunk is longer than the file"));
        }
        let kind = &rest[4..8];
        let data = &rest[8..8 + len];
        let stored = be32(&rest[8 + len..]).unwrap_or(0);
        if crc32(&rest[4..8 + len]) != stored {
            return Err(Error::BadPng("a chunk has a wrong checksum"));
        }
        if kind == b"IEND" {
            return Err(Error::NotDrawio);
        }
        if matches!(kind, b"tEXt" | b"zTXt" | b"iTXt") {
            if let Some(text) = text_chunk(kind, data, budget)? {
                return Ok(text);
            }
        }
        pos += total;
    }
}

/// The part of `bytes` before the first NUL, and the part after it.
fn split_nul(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = bytes.iter().position(|&b| b == 0)?;
    Some((&bytes[..at], &bytes[at + 1..]))
}

/// The text of a text chunk when its keyword is `mxfile`; `None` for another keyword or a chunk that is not built as the standard says.
fn text_chunk(kind: &[u8], data: &[u8], budget: &mut Budget) -> Result<Option<String>, Error> {
    let Some((keyword, rest)) = split_nul(data) else { return Ok(None) };
    if keyword != KEYWORD {
        return Ok(None);
    }
    let payload: Vec<u8> = match kind {
        b"tEXt" => rest.to_vec(),
        b"zTXt" => match rest.split_first() {
            // the compression method is 0, zlib
            Some((&0, body)) => inflated(body, budget)?,
            _ => return Ok(None),
        },
        _ => {
            // iTXt: compression flag, compression method, language tag, translated keyword, text
            let (Some(&flag), Some(after)) = (rest.first(), rest.get(2..)) else { return Ok(None) };
            let Some((_, after)) = split_nul(after) else { return Ok(None) };
            let Some((_, text)) = split_nul(after) else { return Ok(None) };
            if flag == 1 {
                inflated(text, budget)?
            } else {
                text.to_vec()
            }
        }
    };
    let text = match percent_decode(&payload, budget.left()) {
        Ok(text) => text,
        Err(Unpack::TooBig { .. }) => return Err(budget.exceeded()),
        // text that was not percent-encoded at all is taken as it is, when it is UTF-8
        Err(Unpack::Damaged) => String::from_utf8(payload).map_err(|_| Error::BadPercent)?,
    };
    budget.take(text.len())?;
    Ok(Some(text))
}

fn inflated(body: &[u8], budget: &Budget) -> Result<Vec<u8>, Error> {
    match inflate(body, true, budget.left()) {
        Ok(bytes) => Ok(bytes),
        Err(Unpack::TooBig { .. }) => Err(budget.exceeded()),
        Err(Unpack::Damaged) => Err(Error::BadDeflate),
    }
}
