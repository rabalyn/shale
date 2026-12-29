//! Pictures (DIO-078): only `image=data:...` is a picture. It is decoded within a budget, checked against the bytes' own signature, given a plain
//! safe name and shared by equal pictures. Any other address (`http`, `https`, `file`, a relative path) is **never fetched** or opened: the cell
//! is shown as a placeholder (EXT-361). Nothing here reads a file or a connection.

use crate::model::Rect;
use crate::style::{data_uri, Style};
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::Engine;
use shale_source_protocol::PictureMedia;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// The bytes all pictures of a page may have together (EXT-360 allows 64 MiB for a file; the host adds the pages up).
pub const PICTURE_BUDGET: usize = 64 << 20;

const LENIENT: GeneralPurpose = GeneralPurpose::new(&alphabet::STANDARD, GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::Indifferent));

/// A picture file for the output folder of the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureBlob {
    /// A plain file name (`picture-1.png`).
    pub name: String,
    pub media: PictureMedia,
    pub bytes: Vec<u8>,
}

/// What a cell's `image` is.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// The style has no `image`.
    Nothing,
    /// A picture: the blob's name, its size in bytes, its media type and its size in pixels when the header says it.
    Picture { name: String, bytes: u64, media: PictureMedia, pixels: Option<(f64, f64)> },
    /// An address that is not a data URI: never fetched.
    Remote,
    /// A data URI that is no usable picture (a media type this add-on does not know, bytes that are not that kind, too large).
    Refused,
}

/// The pictures of one page.
pub struct Pictures {
    blobs: Vec<PictureBlob>,
    by_hash: HashMap<u64, Vec<usize>>,
    used: usize,
    budget: usize,
    /// How many cells name an address that is not a data URI.
    pub remote: usize,
    /// How many cells have a data URI that was refused.
    pub refused: usize,
}

fn media_of(mime: &str) -> Option<(PictureMedia, &'static str)> {
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/png" => Some((PictureMedia::Png, "png")),
        "image/jpeg" | "image/jpg" => Some((PictureMedia::Jpeg, "jpg")),
        "image/gif" => Some((PictureMedia::Gif, "gif")),
        "image/webp" => Some((PictureMedia::Webp, "webp")),
        "image/svg+xml" | "image/svg" => Some((PictureMedia::Svg, "svg")),
        _ => None,
    }
}

/// Whether the bytes start as a picture of this kind does.
fn has_signature(media: &PictureMedia, bytes: &[u8]) -> bool {
    match media {
        PictureMedia::Png => bytes.starts_with(&[0x89, b'P', b'N', b'G']),
        PictureMedia::Jpeg => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        PictureMedia::Gif => bytes.starts_with(b"GIF8"),
        PictureMedia::Webp => bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP",
        PictureMedia::Svg => {
            let head = &bytes[..bytes.len().min(1024)];
            head.windows(4).any(|w| w == b"<svg")
        }
        PictureMedia::Other(_) => false,
    }
}

fn be16(b: &[u8], at: usize) -> Option<f64> {
    Some(f64::from(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?])))
}

/// The size in pixels a PNG, GIF or JPEG header gives; none for the others.
fn pixel_size(media: &PictureMedia, b: &[u8]) -> Option<(f64, f64)> {
    let size = match media {
        PictureMedia::Png if b.len() >= 24 && &b[12..16] == b"IHDR" => {
            let word = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
            Some((f64::from(word(16)), f64::from(word(20))))
        }
        PictureMedia::Gif if b.len() >= 10 => Some((f64::from(u16::from_le_bytes([b[6], b[7]])), f64::from(u16::from_le_bytes([b[8], b[9]])))),
        PictureMedia::Jpeg => jpeg_size(b),
        _ => None,
    };
    size.filter(|(w, h)| *w > 0.0 && *h > 0.0)
}

fn jpeg_size(b: &[u8]) -> Option<(f64, f64)> {
    let mut i = 2usize;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = b[i + 1];
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return Some((be16(b, i + 7)?, be16(b, i + 5)?));
        }
        if marker == 0xFF || marker == 0x00 || (0xD0..=0xD9).contains(&marker) {
            i += if marker == 0xFF { 1 } else { 2 };
            continue;
        }
        i += 2 + be16(b, i + 2)? as usize;
    }
    None
}

/// The bytes of a base64 payload, or none when it is not base64 or would be more than `max` bytes. The size is checked before decoding.
fn decode_base64(payload: &str, max: usize) -> Option<Vec<u8>> {
    let clean: Vec<u8> = payload.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() / 4 * 3 > max.saturating_add(3) {
        return None;
    }
    let out = LENIENT.decode(&clean).ok()?;
    (out.len() <= max).then_some(out)
}

/// The bytes of a percent-encoded payload, stopped as soon as they would be more than `max`.
fn decode_percent(payload: &str, max: usize) -> Option<Vec<u8>> {
    let b = payload.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let hex = |c: u8| (c as char).to_digit(16);
    while i < b.len() {
        if out.len() >= max {
            return None;
        }
        let pair = if b[i] == b'%' { b.get(i + 1).copied().and_then(hex).zip(b.get(i + 2).copied().and_then(hex)) } else { None };
        if let Some((hi, lo)) = pair {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(out)
}

impl Pictures {
    /// An empty set with `budget` bytes.
    pub fn new(budget: usize) -> Pictures {
        Pictures { blobs: Vec::new(), by_hash: HashMap::new(), used: 0, budget, remote: 0, refused: 0 }
    }

    /// The picture the style names (DIO-078).
    pub fn resolve(&mut self, style: &Style) -> Found {
        let Some(value) = style.get("image").map(str::trim).filter(|v| !v.is_empty()) else { return Found::Nothing };
        let Some(uri) = data_uri(value) else {
            self.remote += 1;
            return Found::Remote;
        };
        let left = self.budget - self.used;
        let decoded = media_of(uri.mime).and_then(|(media, ext)| {
            let bytes = if uri.base64 { decode_base64(uri.payload, left) } else { decode_percent(uri.payload, left) }?;
            has_signature(&media, &bytes).then_some((media, ext, bytes))
        });
        let Some((media, ext, bytes)) = decoded else {
            self.refused += 1;
            return Found::Refused;
        };
        let pixels = pixel_size(&media, &bytes);
        let len = bytes.len() as u64;
        let name = self.store(media.clone(), ext, bytes);
        Found::Picture { name, bytes: len, media, pixels }
    }

    /// Keeps the bytes, or finds the equal picture that is kept already; the name of the blob.
    fn store(&mut self, media: PictureMedia, ext: &str, bytes: Vec<u8>) -> String {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        media.as_str().hash(&mut hasher);
        let key = hasher.finish();
        if let Some(found) = self.by_hash.get(&key).and_then(|list| list.iter().find(|&&i| self.blobs[i].media == media && self.blobs[i].bytes == bytes)) {
            return self.blobs[*found].name.clone();
        }
        self.used += bytes.len();
        let name = format!("picture-{}.{ext}", self.blobs.len() + 1);
        self.by_hash.entry(key).or_default().push(self.blobs.len());
        self.blobs.push(PictureBlob { name: name.clone(), media, bytes });
        name
    }

    /// The pictures kept, in the order they were first seen.
    pub fn into_blobs(self) -> Vec<PictureBlob> {
        self.blobs
    }
}

/// The part of `bounds` a picture of `pixels` fills when its aspect is kept (`imageAspect`, 1 when missing) and it sits in the middle; the whole
/// of `bounds` when the aspect is not kept or the size is not known.
pub fn fit(bounds: &Rect, pixels: Option<(f64, f64)>, keep_aspect: bool) -> Rect {
    let Some((pw, ph)) = pixels.filter(|_| keep_aspect && bounds.width > 0.0 && bounds.height > 0.0) else { return *bounds };
    let scale = (bounds.width / pw).min(bounds.height / ph);
    let (w, h) = (pw * scale, ph * scale);
    Rect { x: bounds.x + (bounds.width - w) / 2.0, y: bounds.y + (bounds.height - h) / 2.0, width: w, height: h }
}
