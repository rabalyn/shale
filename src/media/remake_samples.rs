//! The sample files of the tests of `media::remake`, built byte by byte with made-up coordinates. Every block that
//! names a place, or could, holds [`SECRET`] too, and a writer of its own makes the EXIF (big endian), so the samples
//! share no code with what they test.

use super::Format;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use std::io::Cursor;

pub(super) const SECRET: &[u8] = b"SECRETPLACE";
pub(super) const XMP_ID: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const MORE_XMP_ID: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
pub(super) const FORMATS: [Format; 3] = [Format::Jpeg, Format::Png, Format::WebP];

/// Where a sample says something about a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Exif,
    Xmp,
    ExtendedXmp,
    Iptc,
    Text,
    Thumbnail,
    MakerNote,
    Trailer,
}

impl Spot {
    pub(super) fn fits(self, format: Format) -> bool {
        match self {
            Spot::ExtendedXmp => format == Format::Jpeg,
            Spot::Iptc => format != Format::WebP,
            Spot::Text => format == Format::Png,
            _ => true,
        }
    }

    pub(super) fn all(format: Format) -> Vec<Spot> {
        use Spot::*;
        [Exif, Xmp, ExtendedXmp, Iptc, Text, Thumbnail, MakerNote, Trailer].into_iter().filter(|s| s.fits(format)).collect()
    }
}

/// A field of a test directory: tag, type, count and the value in big endian.
type Field = (u16, u16, u32, Vec<u8>);

fn text(tag: u16, value: &str) -> Field {
    let mut bytes = value.as_bytes().to_vec();
    bytes.push(0);
    (tag, 2, bytes.len() as u32, bytes)
}

fn short(tag: u16, value: u16) -> Field {
    (tag, 3, 1, value.to_be_bytes().to_vec())
}

fn long(tag: u16, value: u32) -> Field {
    (tag, 4, 1, value.to_be_bytes().to_vec())
}

fn rationals(tag: u16, values: &[(u32, u32)]) -> Field {
    (tag, 5, values.len() as u32, values.iter().flat_map(|(a, b)| [a.to_be_bytes(), b.to_be_bytes()]).flatten().collect())
}

fn blob(tag: u16, value: &[u8]) -> Field {
    (tag, 7, value.len() as u32, value.to_vec())
}

fn size_of(fields: &[Field]) -> usize {
    2 + 12 * fields.len() + 4 + fields.iter().map(|f| if f.3.len() > 4 { f.3.len() } else { 0 }).sum::<usize>()
}

fn directory(out: &mut Vec<u8>, fields: &[Field], next: u32) {
    out.extend((fields.len() as u16).to_be_bytes());
    let data_at = out.len() + 12 * fields.len() + 4;
    let mut long_values = Vec::new();
    for (tag, kind, count, value) in fields {
        out.extend(tag.to_be_bytes());
        out.extend(kind.to_be_bytes());
        out.extend(count.to_be_bytes());
        if value.len() <= 4 {
            let mut inline = value.clone();
            inline.resize(4, 0);
            out.extend(inline);
        } else {
            out.extend(((data_at + long_values.len()) as u32).to_be_bytes());
            long_values.extend_from_slice(value);
        }
    }
    out.extend(next.to_be_bytes());
    out.extend(long_values);
}

fn place_fields() -> Vec<Field> {
    vec![text(1, "N"), rationals(2, &[(12, 1), (34, 1), (5678, 100)]), text(3, "E"), rationals(4, &[(98, 1), (7, 1), (6543, 100)]), blob(0x1C, SECRET)]
}

/// An EXIF block from its TIFF header: camera and date always, and what `spots` and `turn` ask for.
pub(super) fn tiff(spots: &[Spot], turn: Option<u16>) -> Vec<u8> {
    let mut first = vec![text(0x010F, "TestCam"), text(0x0110, "Model One")];
    first.extend(turn.map(|t| short(0x0112, t)));
    let mut shot = vec![text(0x9003, "2026:01:02 03:04:05"), rationals(0x829A, &[(1, 125)])];
    if spots.contains(&Spot::MakerNote) {
        shot.push(blob(0x927C, SECRET));
    }
    let gps = if spots.contains(&Spot::Exif) { place_fields() } else { Vec::new() };
    let thumbnail = spots.contains(&Spot::Thumbnail);
    first.push(long(0x8769, 0));
    if !gps.is_empty() {
        first.push(long(0x8825, 0));
    }
    let shot_at = 8 + size_of(&first);
    let gps_at = shot_at + size_of(&shot);
    let second_at = gps_at + if gps.is_empty() { 0 } else { size_of(&gps) };
    for field in &mut first {
        match field.0 {
            0x8769 => *field = long(0x8769, shot_at as u32),
            0x8825 => *field = long(0x8825, gps_at as u32),
            _ => {}
        }
    }
    let mut out = b"MM\0*\0\0\0\x08".to_vec();
    directory(&mut out, &first, if thumbnail { second_at as u32 } else { 0 });
    directory(&mut out, &shot, 0);
    if !gps.is_empty() {
        directory(&mut out, &gps, 0);
    }
    if thumbnail {
        // a thumbnail with an EXIF block of its own
        let mut small = vec![0xFF, 0xD8];
        small.extend(segment(0xE1, &[b"Exif\0\0", SECRET]));
        small.extend([0xFF, 0xD9]);
        let at = second_at + 2 + 12 * 2 + 4;
        directory(&mut out, &[long(0x0201, at as u32), long(0x0202, small.len() as u32)], 0);
        out.extend(small);
    }
    out
}

fn xmp(with_place: bool) -> Vec<u8> {
    let place = if with_place { r#" exif:GPSLatitude="12,34.5N" exif:GPSLongitude="98,7.25E""# } else { "" };
    format!(r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:exif="http://ns.adobe.com/exif/1.0/" about="SECRETPLACE"{place}/></rdf:RDF></x:xmpmeta>"#)
        .into_bytes()
}

pub(super) fn segment(marker: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body: Vec<u8> = parts.concat();
    let mut out = vec![0xFF, marker];
    out.extend(((body.len() + 2) as u16).to_be_bytes());
    out.extend(body);
    out
}

pub(super) fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(data);
    let sum = crate::unpack::crc32(&out[4..]);
    out.extend(sum.to_be_bytes());
    out
}

pub(super) fn riff_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out.resize(out.len() + data.len() % 2, 0);
    out
}

pub(super) fn riff(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body = [b"WEBP".to_vec(), chunks.concat()].concat();
    [b"RIFF".to_vec(), (body.len() as u32).to_le_bytes().to_vec(), body].concat()
}

/// A colour profile as far as a header goes.
pub(super) fn profile() -> Vec<u8> {
    let mut out = vec![7; 132];
    out[..4].copy_from_slice(&132u32.to_be_bytes());
    out[16..20].copy_from_slice(b"RGB ");
    out[36..40].copy_from_slice(b"acsp");
    out
}

pub(super) fn encoded(img: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// The picture of a sample without any metadata.
pub(super) fn base(format: Format, width: u32, height: u32) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| Rgb([(x * 30) as u8, (y * 60) as u8, 90])));
    let format = match format {
        Format::Jpeg => ImageFormat::Jpeg,
        Format::Png => ImageFormat::Png,
        _ => ImageFormat::WebP,
    };
    encoded(&img, format)
}

fn jpeg(plain: &[u8], spots: &[Spot], exif: &[u8], icc: bool) -> Vec<u8> {
    let has = |s| spots.contains(&s);
    let mut add = segment(0xE1, &[b"Exif\0\0", exif]);
    if icc {
        add.extend(segment(0xE2, &[b"ICC_PROFILE\0", &[1, 1], &profile()]));
    }
    if has(Spot::Xmp) || has(Spot::ExtendedXmp) {
        add.extend(segment(0xE1, &[XMP_ID, &xmp(has(Spot::Xmp))]));
    }
    if has(Spot::ExtendedXmp) {
        let packet = xmp(true);
        let half = packet.len() / 2;
        for (at, part) in [(0, &packet[..half]), (half, &packet[half..])] {
            let numbers = [(packet.len() as u32).to_be_bytes(), (at as u32).to_be_bytes()].concat();
            add.extend(segment(0xE1, &[MORE_XMP_ID, &[b'A'; 32], &numbers, part]));
        }
    }
    if has(Spot::Iptc) {
        add.extend(segment(0xED, &[b"Photoshop 3.0\x008BIM\x04\x04", SECRET]));
    }
    add.extend(segment(0xFE, &[b"a comment"]));
    let mut out = [&plain[..2], &add, &plain[2..]].concat();
    if has(Spot::Trailer) {
        // a second picture and the video of a motion photo
        out.extend([&[0xFF, 0xD8][..], &segment(0xE1, &[b"Exif\0\0", SECRET]), &[0xFF, 0xD9], b"ftypmp42", SECRET].concat());
    }
    out
}

fn png(plain: &[u8], spots: &[Spot], exif: &[u8], icc: bool) -> Vec<u8> {
    let has = |s| spots.contains(&s);
    let mut add = Vec::new();
    if icc {
        let mut data = b"SECRETPLACE\0\0".to_vec();
        data.extend(miniz_oxide::deflate::compress_to_vec_zlib(&profile(), 6));
        add.extend(chunk(b"iCCP", &data));
    }
    add.extend(chunk(b"eXIf", exif));
    if has(Spot::Xmp) {
        add.extend(chunk(b"iTXt", &[&b"XML:com.adobe.xmp\0\x01\0\0\0"[..], &miniz_oxide::deflate::compress_to_vec_zlib(&xmp(true), 6)].concat()));
    }
    if has(Spot::Iptc) {
        add.extend(chunk(b"tEXt", &[&b"Raw profile type iptc\0"[..], SECRET].concat()));
    }
    if has(Spot::Text) {
        add.extend(chunk(b"tEXt", &[&b"Location\0"[..], SECRET].concat()));
        add.extend(chunk(b"zTXt", &[&b"Comment\0\0"[..], &miniz_oxide::deflate::compress_to_vec_zlib(SECRET, 6)].concat()));
    }
    // the header chunk ends after the signature and 25 bytes
    let mut out = [&plain[..33], &add, &plain[33..]].concat();
    if has(Spot::Trailer) {
        out.extend(SECRET);
    }
    out
}

fn webp(plain: &[u8], spots: &[Spot], exif: &[u8], icc: bool, size: (u32, u32)) -> Vec<u8> {
    // (EXIF, and XMP and a profile only when they are there: a reader refuses a file whose header names a missing chunk)
    let flags = 0x08 | if spots.contains(&Spot::Xmp) { 0x04 } else { 0 } | if icc { 0x20 } else { 0 };
    let mut header = vec![flags, 0, 0, 0];
    header.extend(&(size.0 - 1).to_le_bytes()[..3]);
    header.extend(&(size.1 - 1).to_le_bytes()[..3]);
    let mut chunks = vec![riff_chunk(b"VP8X", &header)];
    if icc {
        chunks.push(riff_chunk(b"ICCP", &profile()));
    }
    chunks.push(plain[12..].to_vec());
    chunks.push(riff_chunk(b"EXIF", exif));
    if spots.contains(&Spot::Xmp) {
        chunks.push(riff_chunk(b"XMP ", &xmp(true)));
    }
    let mut out = riff(&chunks);
    if spots.contains(&Spot::Trailer) {
        out.extend(SECRET);
    }
    out
}

/// A picture of `width` by `height` that says what `spots` name, with the orientation `turn`, and a colour profile
/// when `icc`.
pub(super) fn sample(format: Format, spots: &[Spot], turn: Option<u16>, icc: bool, (width, height): (u32, u32)) -> Vec<u8> {
    let plain = base(format, width, height);
    let exif = tiff(spots, turn);
    match format {
        Format::Jpeg => jpeg(&plain, spots, &exif, icc),
        Format::Png => png(&plain, spots, &exif, icc),
        _ => webp(&plain, spots, &exif, icc, (width, height)),
    }
}

pub(super) fn holds(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|w| w == part)
}

/// The names of the top-level blocks of a result, by a walk of the tests' own.
pub(super) fn blocks(out: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    if out.starts_with(&[0xFF, 0xD8]) {
        let mut at = 2;
        while at + 4 <= out.len() && out[at + 1] != 0xDA {
            names.push(format!("{:02X}", out[at + 1]));
            at += 2 + usize::from(u16::from_be_bytes([out[at + 2], out[at + 3]]));
        }
    } else if out.starts_with(b"RIFF") {
        let mut at = 12;
        while at + 8 <= out.len() {
            names.push(String::from_utf8_lossy(&out[at..at + 4]).into_owned());
            let len = u32::from_le_bytes(out[at + 4..at + 8].try_into().unwrap()) as usize;
            at += 8 + len + len % 2;
        }
    } else {
        let mut at = 8;
        while at + 12 <= out.len() {
            names.push(String::from_utf8_lossy(&out[at + 4..at + 8]).into_owned());
            at += 12 + u32::from_be_bytes(out[at..at + 4].try_into().unwrap()) as usize;
        }
    }
    names
}

/// The blocks a result without a location may have.
pub(super) const ALLOWED_BLOCKS: &[&str] =
    &["E0", "E1", "E2", "EE", "C0", "C1", "C2", "C4", "DB", "DD", "IHDR", "PLTE", "IDAT", "IEND", "tRNS", "gAMA", "cHRM", "sRGB", "sBIT", "pHYs", "iCCP", "eXIf", "VP8X", "ICCP", "ALPH", "VP8 ", "VP8L", "EXIF"];
