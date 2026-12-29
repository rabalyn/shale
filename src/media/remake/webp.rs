//! WebP: the chunks inside the RIFF size, and a file built anew from the ones needed to draw it.

use super::{colour_profile, Meta};
use crate::limits::MAX_PICTURE_BLOCKS;

const ANIMATED: u8 = 0x02;
const HAS_EXIF: u8 = 0x08;
const HAS_ALPHA: u8 = 0x10;
const HAS_ICC: u8 = 0x20;

struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
}

/// The chunks within the size the file states; `None` when it is not whole. Bytes after that size are not looked at.
fn walk(bytes: &[u8]) -> Option<Vec<Chunk<'_>>> {
    if bytes.get(0..4)? != b"RIFF" || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let size = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    let mut rest = bytes.get(12..size.checked_add(8)?)?;
    let mut out = Vec::new();
    while !rest.is_empty() {
        let kind: [u8; 4] = rest.get(0..4)?.try_into().ok()?;
        let len = u32::from_le_bytes(rest.get(4..8)?.try_into().ok()?) as usize;
        let end = len.checked_add(8)?;
        out.push(Chunk { kind, data: rest.get(8..end)? });
        // an odd chunk has a padding byte, which the last one may miss
        rest = rest.get(end + (len & 1)..).unwrap_or_default();
        if out.len() > MAX_PICTURE_BLOCKS {
            return None;
        }
    }
    Some(out)
}

/// Width, height and whether the compressed picture says it has alpha.
fn measure(c: &Chunk<'_>) -> Option<(u32, u32, bool)> {
    let d = c.data;
    match &c.kind {
        b"VP8 " => {
            if d.get(3..6)? != [0x9D, 0x01, 0x2A] {
                return None;
            }
            let side = |at: usize| -> Option<u32> { Some(u32::from(u16::from_le_bytes([*d.get(at)?, *d.get(at + 1)?]) & 0x3FFF)) };
            Some((side(6)?, side(8)?, false))
        }
        b"VP8L" => {
            if *d.first()? != 0x2F {
                return None;
            }
            let bits = u32::from_le_bytes(d.get(1..5)?.try_into().ok()?);
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1, bits & (1 << 28) != 0))
        }
        _ => None,
    }
}

pub(super) fn inspect(bytes: &[u8]) -> Option<Meta> {
    let mut meta = Meta::default();
    for c in walk(bytes)? {
        match &c.kind {
            b"ANIM" | b"ANMF" => meta.animated = true,
            b"VP8X" => meta.animated |= c.data.first()? & ANIMATED != 0,
            b"EXIF" => meta.exif.push(c.data.strip_prefix(&b"Exif\0\0"[..]).unwrap_or(c.data).to_vec()),
            b"XMP " => meta.xmp.push(c.data.to_vec()),
            b"ICCP" => meta.icc = Some(colour_profile(c.data.to_vec())?),
            b"VP8 " | b"VP8L" => {
                let (width, height, _) = measure(&c)?;
                (meta.width, meta.height) = (width, height);
            }
            _ => {}
        }
    }
    Some(meta)
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) -> Option<()> {
    out.extend_from_slice(kind);
    out.extend_from_slice(&u32::try_from(data.len()).ok()?.to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    Some(())
}

/// The file with only what draws the picture, `icc` as its colour profile and `exif` as its EXIF. The compressed
/// data is copied byte for byte.
pub(super) fn rebuild(bytes: &[u8], exif: Option<&[u8]>, icc: Option<&[u8]>) -> Option<Vec<u8>> {
    let chunks = walk(bytes)?;
    let mut pictures = chunks.iter().filter(|c| matches!(&c.kind, b"VP8 " | b"VP8L"));
    let picture = pictures.next()?;
    if pictures.next().is_some() {
        return None;
    }
    let (width, height, lossless_alpha) = measure(picture)?;
    let alpha = chunks.iter().find(|c| &c.kind == b"ALPH" && &picture.kind == b"VP8 ");
    let mut body = b"WEBP".to_vec();
    if icc.is_some() || exif.is_some() || alpha.is_some() {
        let mut flags = 0;
        flags |= if icc.is_some() { HAS_ICC } else { 0 };
        flags |= if exif.is_some() { HAS_EXIF } else { 0 };
        flags |= if alpha.is_some() || lossless_alpha { HAS_ALPHA } else { 0 };
        let mut header = vec![flags, 0, 0, 0];
        header.extend_from_slice(&width.checked_sub(1)?.to_le_bytes()[..3]);
        header.extend_from_slice(&height.checked_sub(1)?.to_le_bytes()[..3]);
        push_chunk(&mut body, b"VP8X", &header)?;
    }
    if let Some(profile) = icc {
        push_chunk(&mut body, b"ICCP", profile)?;
    }
    if let Some(alpha) = alpha {
        push_chunk(&mut body, b"ALPH", alpha.data)?;
    }
    push_chunk(&mut body, &picture.kind, picture.data)?;
    if let Some(tiff) = exif {
        push_chunk(&mut body, b"EXIF", tiff)?;
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&u32::try_from(body.len()).ok()?.to_le_bytes());
    out.extend(body);
    Some(out)
}
