//! PNG: the chunks up to the end of the picture, and a file built anew from the ones needed to draw it.

use super::{colour_profile, Meta};
use crate::limits::{MAX_PICTURE_BLOCKS, MAX_PICTURE_METADATA_BYTES};
use crate::unpack::crc32;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
    /// Length, kind, data and checksum as they stand.
    raw: &'a [u8],
}

/// The chunks up to and with `IEND`; `None` when the file is not whole.
fn walk(bytes: &[u8]) -> Option<Vec<Chunk<'_>>> {
    let mut rest = bytes.strip_prefix(SIGNATURE)?;
    let mut out = Vec::new();
    loop {
        let len = u32::from_be_bytes(rest.get(0..4)?.try_into().ok()?) as usize;
        let kind: [u8; 4] = rest.get(4..8)?.try_into().ok()?;
        let end = len.checked_add(12)?;
        let raw = rest.get(..end)?;
        out.push(Chunk { kind, data: raw.get(8..8 + len)?, raw });
        rest = rest.get(end..)?;
        if &kind == b"IEND" {
            return Some(out);
        }
        if out.len() >= MAX_PICTURE_BLOCKS {
            return None;
        }
    }
}

fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, MAX_PICTURE_METADATA_BYTES).ok()
}

/// Splits at the first zero byte.
fn until_zero(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = data.iter().position(|&b| b == 0)?;
    Some((data.get(..at)?, data.get(at + 1..)?))
}

pub(super) fn inspect(bytes: &[u8]) -> Option<Meta> {
    let chunks = walk(bytes)?;
    let header = chunks.first().filter(|c| &c.kind == b"IHDR" && c.data.len() == 13)?;
    let mut meta = Meta { width: u32::from_be_bytes(header.data.get(0..4)?.try_into().ok()?), height: u32::from_be_bytes(header.data.get(4..8)?.try_into().ok()?), ..Meta::default() };
    // all compressed texts of the file share one budget
    let mut budget = MAX_PICTURE_METADATA_BYTES;
    for c in &chunks {
        match &c.kind {
            b"acTL" => meta.animated = true,
            b"eXIf" => meta.exif.push(c.data.to_vec()),
            b"iCCP" => {
                let (_, packed) = until_zero(c.data)?;
                meta.icc = Some(colour_profile(inflate(packed.get(1..)?)?)?);
            }
            b"tEXt" | b"zTXt" | b"iTXt" => match text(&c.kind, c.data, &mut budget) {
                Some(Text::Xmp(packet)) => meta.xmp.push(packet),
                Some(Text::Other) => {}
                None => meta.unread = true,
            },
            _ => {}
        }
    }
    Some(meta)
}

enum Text {
    Xmp(Vec<u8>),
    Other,
}

/// What a text chunk is; `None` when it could hold a location that is not read (the hex profiles of ImageMagick, a
/// broken XMP chunk).
fn text(kind: &[u8; 4], data: &[u8], budget: &mut usize) -> Option<Text> {
    let (keyword, rest) = until_zero(data)?;
    if keyword.starts_with(b"Raw profile type") {
        return None;
    }
    if keyword != b"XML:com.adobe.xmp" {
        return Some(Text::Other);
    }
    let packet = match kind {
        b"tEXt" => rest.to_vec(),
        b"zTXt" => inflate(rest.get(1..)?)?,
        _ => {
            let (&packed, rest) = rest.split_first()?;
            let (_, rest) = until_zero(rest.get(1..)?)?;
            let (_, value) = until_zero(rest)?;
            if packed == 0 {
                value.to_vec()
            } else {
                inflate(value)?
            }
        }
    };
    *budget = budget.checked_sub(packet.len())?;
    Some(Text::Xmp(packet))
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) -> Option<()> {
    out.extend_from_slice(&u32::try_from(data.len()).ok()?.to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let sum = crc32(out.get(start..)?);
    out.extend_from_slice(&sum.to_be_bytes());
    Some(())
}

/// Whether a kept chunk has a length its kind allows, and its checksum fits, so that nothing was swallowed into it.
fn is_sound(c: &Chunk<'_>) -> bool {
    let n = c.data.len();
    let length = match &c.kind {
        b"IHDR" => n == 13,
        b"PLTE" => n <= 768 && n.is_multiple_of(3),
        b"IDAT" => true,
        b"IEND" => n == 0,
        b"tRNS" => n <= 256,
        b"gAMA" => n == 4,
        b"cHRM" => n == 32,
        b"sRGB" => n == 1,
        b"sBIT" => n <= 4,
        b"cICP" => n == 4,
        b"mDCv" => n == 24,
        b"cLLi" => n == 8,
        b"pHYs" => n == 9,
        _ => false,
    };
    let sum = c.raw.len().checked_sub(4).and_then(|at| Some((c.raw.get(4..at)?, c.raw.get(at..)?)));
    length && sum.is_some_and(|(body, sum)| sum == crc32(body).to_be_bytes())
}

/// Chunks that are not needed to draw the picture, or that are written anew.
fn is_left_out(kind: &[u8; 4]) -> bool {
    // a lower-case first letter marks a chunk a reader may skip
    kind[0].is_ascii_lowercase() && !matches!(kind, b"tRNS" | b"gAMA" | b"cHRM" | b"sRGB" | b"sBIT" | b"cICP" | b"mDCv" | b"cLLi" | b"pHYs")
}

/// The file with only what draws the picture, `icc` as its colour profile and `exif` as its EXIF. The compressed
/// data is copied byte for byte.
pub(super) fn rebuild(bytes: &[u8], exif: Option<&[u8]>, icc: Option<&[u8]>) -> Option<Vec<u8>> {
    let chunks = walk(bytes)?;
    let mut out = SIGNATURE.to_vec();
    let (mut headers, mut pictures) = (0, 0);
    for (i, c) in chunks.iter().enumerate() {
        if is_left_out(&c.kind) {
            continue;
        }
        if !is_sound(c) || (i == 0) != (&c.kind == b"IHDR") {
            return None;
        }
        if &c.kind == b"IDAT" {
            if let (0, Some(tiff)) = (pictures, exif) {
                push_chunk(&mut out, b"eXIf", tiff)?;
            }
            pictures += 1;
        }
        out.extend_from_slice(c.raw);
        if &c.kind == b"IHDR" {
            headers += 1;
            if let Some(profile) = icc {
                // the name of a profile is free text: a fixed one is written
                let mut data = b"ICC profile\0\0".to_vec();
                data.extend(miniz_oxide::deflate::compress_to_vec_zlib(profile, 6));
                push_chunk(&mut out, b"iCCP", &data)?;
            }
        }
    }
    (headers == 1 && pictures > 0).then_some(out)
}
