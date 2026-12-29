//! The second look at a picture before it is saved (EXT-451). It shares nothing with the code that built the file: its
//! own walk over the container holds it to the allow-list, and `kamadak-exif` reads the EXIF.

use super::tags::{Entry, Value};
use exif::{Context, In, Reader, Tag};

/// The tags the new EXIF may have outside the GPS directory.
const ALLOWED: &[u16] = &[0x010F, 0x0110, 0x0112, 0x829A, 0x829D, 0x8822, 0x8827, 0x9003, 0x9004, 0x9011, 0x9201, 0x9202, 0x9204, 0x9207, 0x9209, 0x920A, 0x9291, 0xA402, 0xA403, 0xA405, 0xA432, 0xA433, 0xA434];

/// The coordinates a saved picture must have.
#[derive(PartialEq, Debug)]
pub(super) struct Coords {
    latitude_ref: Vec<u8>,
    latitude: Vec<(u32, u32)>,
    longitude_ref: Vec<u8>,
    longitude: Vec<(u32, u32)>,
}

impl Coords {
    /// What the second reader reads in the original's EXIF; where the place stood elsewhere (XMP), or it can't read the
    /// block, the fields that were to be written.
    pub(super) fn wanted(original: &[Vec<u8>], written: &[Entry]) -> Coords {
        let read = |block: &Vec<u8>| Reader::new().read_raw(block.clone()).ok().and_then(|e| Coords::of(&e)).filter(Coords::is_place);
        original.iter().find_map(read).unwrap_or_else(|| Coords::from_entries(written))
    }

    /// False for the 0/0 that stands where there was no fix.
    fn is_place(&self) -> bool {
        self.latitude.iter().chain(&self.longitude).all(|r| r.1 != 0)
    }

    fn from_entries(entries: &[Entry]) -> Coords {
        let find = |tag: u16| entries.iter().find(|e| e.tag == tag).map(|e| &e.value);
        let text = |tag| match find(tag) {
            Some(Value::Ascii(t)) => t.clone(),
            _ => Vec::new(),
        };
        let numbers = |tag| match find(tag) {
            Some(Value::Rational(r)) => r.clone(),
            _ => Vec::new(),
        };
        Coords { latitude_ref: text(1), latitude: numbers(2), longitude_ref: text(3), longitude: numbers(4) }
    }

    fn of(exif: &exif::Exif) -> Option<Coords> {
        let value = |tag: Tag| exif.get_field(tag, In::PRIMARY).map(|f| &f.value);
        let text = |tag: Tag| -> Option<Vec<u8>> {
            match value(tag) {
                Some(exif::Value::Ascii(t)) => t.first().cloned(),
                _ => None,
            }
        };
        let numbers = |tag: Tag| -> Option<Vec<(u32, u32)>> {
            match value(tag) {
                Some(exif::Value::Rational(r)) => Some(r.iter().map(|r| (r.num, r.denom)).collect()),
                _ => None,
            }
        };
        Some(Coords { latitude_ref: text(Tag::GPSLatitudeRef)?, latitude: numbers(Tag::GPSLatitude)?, longitude_ref: text(Tag::GPSLongitudeRef)?, longitude: numbers(Tag::GPSLongitude)? })
    }
}

/// Whether `out` holds only allowed blocks and, by the second reader, no location at all (`wanted` is `None`) or
/// exactly the wanted one.
pub(super) fn clean(out: &[u8], wanted: Option<&Coords>) -> bool {
    let has_exif = match out {
        [0xFF, 0xD8, ..] => jpeg(out),
        [0x89, b'P', ..] => png(out),
        [b'R', b'I', ..] => webp(out),
        _ => None,
    };
    let Some(has_exif) = has_exif else { return false };
    match Reader::new().read_from_container(&mut std::io::Cursor::new(out)) {
        Ok(read) => {
            let allowed = read.fields().all(|f| {
                let gps = wanted.is_some() && f.tag.context() == Context::Gps;
                f.ifd_num == In::PRIMARY && (gps || (f.tag.context() != Context::Gps && ALLOWED.contains(&f.tag.number())))
            });
            has_exif && allowed && wanted.is_none_or(|w| Coords::of(&read).as_ref() == Some(w))
        }
        Err(exif::Error::NotFound(_)) => !has_exif && wanted.is_none(),
        Err(_) => false,
    }
}

/// `Some(has EXIF)` when every segment is an allowed one and the file ends with the picture.
fn jpeg(out: &[u8]) -> Option<bool> {
    let mut at = 2;
    let mut exif = 0;
    loop {
        let &[0xFF, marker] = out.get(at..at + 2)? else { return None };
        if marker == 0xD9 {
            return (at + 2 == out.len() && exif <= 1).then_some(exif == 1);
        }
        let len = usize::from(u16::from_be_bytes(out.get(at + 2..at + 4)?.try_into().ok()?));
        let body = out.get(at + 4..at + 2 + len)?;
        let allowed = match marker {
            0xE0 => body.starts_with(b"JFIF\0") && body.len() == 14 && body.ends_with(&[0, 0]),
            0xE1 => {
                exif += 1;
                body.starts_with(b"Exif\0\0")
            }
            0xE2 => body.starts_with(b"ICC_PROFILE\0"),
            0xEE => body.starts_with(b"Adobe") && body.len() == 12,
            0xC0..=0xCF | 0xDA..=0xDD => true,
            _ => false,
        };
        if !allowed {
            return None;
        }
        at += 2 + len;
        if marker == 0xDA {
            // the compressed data ends before the next marker that is neither a stuffed byte, a restart nor a fill byte
            let data = out.get(at..)?;
            at += data.windows(2).position(|w| w[0] == 0xFF && !matches!(w[1], 0x00 | 0xD0..=0xD7 | 0xFF))?;
        }
    }
}

fn png(out: &[u8]) -> Option<bool> {
    const KINDS: [&[u8]; 15] = [b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"sBIT", b"cICP", b"mDCv", b"cLLi", b"pHYs", b"iCCP", b"eXIf"];
    let mut at = 8;
    let mut exif = 0;
    loop {
        let len = u32::from_be_bytes(out.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind = out.get(at + 4..at + 8)?;
        if !KINDS.contains(&kind) {
            return None;
        }
        exif += usize::from(kind == b"eXIf");
        at = at.checked_add(len)?.checked_add(12)?;
        if kind == b"IEND" {
            return (at == out.len() && exif <= 1).then_some(exif == 1);
        }
    }
}

fn webp(out: &[u8]) -> Option<bool> {
    const KINDS: [&[u8]; 6] = [b"VP8X", b"ICCP", b"ALPH", b"VP8 ", b"VP8L", b"EXIF"];
    let size = u32::from_le_bytes(out.get(4..8)?.try_into().ok()?) as usize;
    if size.checked_add(8)? != out.len() {
        return None;
    }
    let mut at = 12;
    let mut exif = 0;
    while at < out.len() {
        let kind = out.get(at..at + 4)?;
        let len = u32::from_le_bytes(out.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        if !KINDS.contains(&kind) {
            return None;
        }
        exif += usize::from(kind == b"EXIF");
        at = at.checked_add(8)?.checked_add(len)?.checked_add(len & 1)?;
    }
    (at == out.len() && exif <= 1).then_some(exif == 1)
}
