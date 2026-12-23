//! JPEG: the segments of the first picture of a file, and a file built anew from the ones needed to draw it. What
//! follows the end of the picture (a second picture, the video of a motion photo) is never looked at.

use super::{colour_profile, Meta};
use crate::limits::{MAX_PICTURE_BLOCKS, MAX_PICTURE_METADATA_BYTES};

const EXIF: &[u8] = b"Exif\0\0";
const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const MORE_XMP: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const ICC: &[u8] = b"ICC_PROFILE\0";
/// Most bytes of a colour profile in one segment.
const ICC_PART: usize = 65_519;

struct Segment<'a> {
    marker: u8,
    /// The segment as it stands, from its `FF`.
    raw: &'a [u8],
    payload: &'a [u8],
    /// The compressed data after a start of scan.
    scan: &'a [u8],
}

/// The length of the compressed data at the start of `data`: up to the next marker that is not part of it.
fn scan_len(data: &[u8]) -> Option<usize> {
    let mut i = 0;
    while let Some(&byte) = data.get(i) {
        if byte != 0xFF {
            i += 1;
            continue;
        }
        match data.get(i + 1)? {
            0x00 | 0xD0..=0xD7 => i += 2,
            0xFF => i += 1,
            _ => return Some(i),
        }
    }
    None
}

/// The segments up to and with the end of the picture; `None` when the file is not whole.
fn walk(bytes: &[u8]) -> Option<Vec<Segment<'_>>> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut pos = 2;
    let mut out = Vec::new();
    loop {
        if *bytes.get(pos)? != 0xFF {
            return None;
        }
        while *bytes.get(pos + 1)? == 0xFF {
            pos += 1;
        }
        let marker = *bytes.get(pos + 1)?;
        if marker == 0xD9 {
            out.push(Segment { marker, raw: bytes.get(pos..pos + 2)?, payload: &[], scan: &[] });
            return Some(out);
        }
        if matches!(marker, 0x00 | 0x01 | 0xD0..=0xD8) || out.len() >= MAX_PICTURE_BLOCKS {
            return None;
        }
        let len = usize::from(u16::from_be_bytes([*bytes.get(pos + 2)?, *bytes.get(pos + 3)?]));
        let end = pos + 2 + len;
        let payload = bytes.get(pos + 4..end)?;
        let raw = bytes.get(pos..end)?;
        pos = end;
        let mut scan: &[u8] = &[];
        if marker == 0xDA {
            let rest = bytes.get(pos..)?;
            let n = scan_len(rest)?;
            scan = rest.get(..n)?;
            pos += n;
        }
        out.push(Segment { marker, raw, payload, scan });
    }
}

fn is_frame(marker: u8) -> bool {
    matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC)
}

pub(super) fn inspect(bytes: &[u8]) -> Option<Meta> {
    let segments = walk(bytes)?;
    let mut meta = Meta::default();
    let (mut profile, mut more) = (Vec::new(), Vec::new());
    for s in &segments {
        if is_frame(s.marker) {
            meta.height = u32::from(u16::from_be_bytes([*s.payload.get(1)?, *s.payload.get(2)?]));
            meta.width = u32::from(u16::from_be_bytes([*s.payload.get(3)?, *s.payload.get(4)?]));
        } else if s.marker == 0xE1 {
            if let Some(tiff) = s.payload.strip_prefix(EXIF) {
                meta.exif.push(tiff.to_vec());
            } else if let Some(packet) = s.payload.strip_prefix(XMP) {
                meta.xmp.push(packet.to_vec());
            } else if let Some(part) = s.payload.strip_prefix(MORE_XMP) {
                more.push(part);
            }
        } else if s.marker == 0xE2 {
            if let Some(&[number, count, ref data @ ..]) = s.payload.strip_prefix(ICC) {
                profile.push((number, count, data));
            }
        }
    }
    if !more.is_empty() {
        match extended_xmp(&more) {
            Some(packets) => meta.xmp.extend(packets),
            None => meta.unread = true,
        }
    }
    if !profile.is_empty() {
        meta.icc = Some(colour_profile(join_profile(profile)?)?);
    }
    Some(meta)
}

/// The parts of a colour profile in the order of their numbers, each once.
fn join_profile(mut parts: Vec<(u8, u8, &[u8])>) -> Option<Vec<u8>> {
    parts.sort_by_key(|p| p.0);
    let whole = parts.iter().enumerate().all(|(i, p)| usize::from(p.0) == i + 1 && usize::from(p.1) == parts.len());
    whole.then(|| parts.iter().flat_map(|p| p.2.iter().copied()).collect())
}

/// Extended XMP: parts of one or more packets, each with the id (32 bytes), the whole length and its offset. `None`
/// when a packet is not whole.
fn extended_xmp(parts: &[&[u8]]) -> Option<Vec<Vec<u8>>> {
    let mut read = Vec::new();
    for part in parts {
        let id = part.get(0..32)?;
        let whole = u32::from_be_bytes(part.get(32..36)?.try_into().ok()?) as usize;
        let at = u32::from_be_bytes(part.get(36..40)?.try_into().ok()?) as usize;
        read.push((id, at, whole, part.get(40..)?));
    }
    read.sort_by_key(|p| (p.0, p.1));
    let mut out = Vec::new();
    for group in read.chunk_by(|a, b| a.0 == b.0) {
        let mut packet = Vec::new();
        for (_, at, _, data) in group {
            if *at != packet.len() || packet.len() + data.len() > MAX_PICTURE_METADATA_BYTES {
                return None;
            }
            packet.extend_from_slice(data);
        }
        if group.iter().any(|p| p.2 != packet.len()) {
            return None;
        }
        out.push(packet);
    }
    Some(out)
}

/// Whether a table or header segment holds exactly what its own numbers say, so that nothing rides along in it.
fn is_exact(marker: u8, p: &[u8]) -> bool {
    let count = |at: usize| p.get(at).map_or(0, |&n| usize::from(n));
    match marker {
        0xC4 => {
            let mut i = 0;
            while i < p.len() {
                let Some(lengths) = p.get(i + 1..i + 17) else { return false };
                i += 17 + lengths.iter().map(|&n| usize::from(n)).sum::<usize>();
            }
            i == p.len()
        }
        0xDB => {
            let mut i = 0;
            while i < p.len() {
                match p[i] >> 4 {
                    precision @ 0..=1 => i += 1 + 64 * (usize::from(precision) + 1),
                    _ => return false,
                }
            }
            i == p.len()
        }
        0xC8 => false,
        0xCC => p.len().is_multiple_of(2),
        0xDA => p.len() == 4 + 2 * count(0),
        0xDC | 0xDD => p.len() == 2,
        m if is_frame(m) => p.len() == 6 + 3 * count(5),
        _ => false,
    }
}

fn push_segment(out: &mut Vec<u8>, marker: u8, parts: &[&[u8]]) -> Option<()> {
    let len = u16::try_from(2 + parts.iter().map(|p| p.len()).sum::<usize>()).ok()?;
    out.extend_from_slice(&[0xFF, marker]);
    out.extend_from_slice(&len.to_be_bytes());
    parts.iter().for_each(|p| out.extend_from_slice(p));
    Some(())
}

/// The file with only what draws the picture, `icc` as its colour profile and `exif` as its EXIF. The compressed
/// data is copied byte for byte.
pub(super) fn rebuild(bytes: &[u8], exif: Option<&[u8]>, icc: Option<&[u8]>) -> Option<Vec<u8>> {
    let segments = walk(bytes)?;
    let mut out = vec![0xFF, 0xD8];
    if let Some(jfif) = segments.iter().find(|s| s.marker == 0xE0 && s.payload.starts_with(b"JFIF\0")) {
        // version and density; the size of the thumbnail becomes 0 by 0
        push_segment(&mut out, 0xE0, &[jfif.payload.get(..12)?, &[0, 0]])?;
    }
    if let Some(tiff) = exif {
        push_segment(&mut out, 0xE1, &[EXIF, tiff])?;
    }
    if let Some(profile) = icc {
        let count = u8::try_from(profile.len().div_ceil(ICC_PART)).ok()?;
        for (number, part) in (1..=count).zip(profile.chunks(ICC_PART)) {
            push_segment(&mut out, 0xE2, &[ICC, &[number, count], part])?;
        }
    }
    let (mut frames, mut scans) = (0, 0);
    for s in &segments {
        match s.marker {
            0xEE if s.payload.starts_with(b"Adobe") => push_segment(&mut out, 0xEE, &[s.payload.get(..12)?])?,
            0xE0..=0xEF | 0xFE => {}
            0xD9 => out.extend_from_slice(s.raw),
            marker => {
                if !is_exact(marker, s.payload) {
                    return None;
                }
                frames += usize::from(is_frame(marker));
                scans += usize::from(marker == 0xDA);
                out.extend_from_slice(s.raw);
                out.extend_from_slice(s.scan);
            }
        }
    }
    (frames == 1 && scans > 0).then_some(out)
}
