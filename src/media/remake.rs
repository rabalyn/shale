//! The picture that a download saves (EXT-449 to EXT-452, ADR-0085 decision 14): from the bytes of the source and the
//! person's choice of size and location to the bytes to save. Pure functions over bytes: no network, no vault, no
//! window, no file. Everything read here is hostile input.
//!
//! Removing works by an allow-list: the file around the compressed picture is built anew ([`jpeg`], [`png`],
//! [`webp`]) from what is needed to draw it, the colour profile and a small new EXIF block ([`tags`]). Before bytes are
//! returned a second reader looks at them ([`check`]); when it can't vouch for them, nothing is returned.

mod check;
mod gif;
mod jpeg;
mod place;
mod png;
mod tags;
mod webp;

#[cfg(test)]
#[path = "remake_samples.rs"]
mod samples;
#[cfg(test)]
#[path = "remake_tests.rs"]
mod tests;

/// A JPEG that names a place in every block that can, for the tests of who calls [`remake`].
#[cfg(test)]
pub(crate) fn test_jpeg_with_a_place(size: (u32, u32)) -> Vec<u8> {
    samples::sample(Format::Jpeg, &samples::Spot::all(Format::Jpeg), None, false, size)
}

/// Whether the place of [`test_jpeg_with_a_place`] is still named.
#[cfg(test)]
pub(crate) fn test_names_a_place(bytes: &[u8]) -> bool {
    samples::holds(bytes, samples::SECRET)
}

use crate::limits::{MAX_IMAGE_PIXELS, MAX_PICTURE_METADATA_BYTES, MAX_REMADE_PICTURE_BYTES};
use image::metadata::Orientation;
use image::{DynamicImage, ImageEncoder};
use place::Place;

/// The quality of a picture that is encoded as JPEG again.
const JPEG_QUALITY: u8 = 90;

/// How large the saved picture is: as it is, or at most this many pixels on the long side (the setting `picture_size`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    Original,
    Px1024,
    #[default]
    Px2048,
    Px4096,
}

impl Size {
    pub const ALL: [Size; 4] = [Size::Original, Size::Px1024, Size::Px2048, Size::Px4096];

    /// The word the setting stores.
    pub fn word(self) -> &'static str {
        match self {
            Size::Original => "original",
            Size::Px1024 => "1024",
            Size::Px2048 => "2048",
            Size::Px4096 => "4096",
        }
    }

    pub fn from_word(word: &str) -> Option<Size> {
        Size::ALL.into_iter().find(|s| s.word() == word)
    }

    /// The most pixels of the long side; `None` for the original.
    pub fn long_side(self) -> Option<u32> {
        match self {
            Size::Original => None,
            Size::Px1024 => Some(1024),
            Size::Px2048 => Some(2048),
            Size::Px4096 => Some(4096),
        }
    }
}

/// Whether the saved picture says where it was taken (the setting `picture_location`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Location {
    Keep,
    #[default]
    Remove,
}

impl Location {
    pub const ALL: [Location; 2] = [Location::Keep, Location::Remove];

    /// The word the setting stores.
    pub fn word(self) -> &'static str {
        match self {
            Location::Keep => "keep",
            Location::Remove => "remove",
        }
    }

    pub fn from_word(word: &str) -> Option<Location> {
        Location::ALL.into_iter().find(|l| l.word() == word)
    }
}

/// The two choices of EXT-449. The default is 2048 pixels without the location.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub size: Size,
    pub location: Location,
}

/// What the bytes are: the file itself, or a picture that the server made of it (the variants `full` and `preview` of
/// EXT-433), which is never saved as it came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Original,
    ServerMade,
}

/// A kind of picture, told by the content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
    WebP,
    Gif,
    Heic,
    Avif,
    /// TIFF, which most RAW files are.
    Tiff,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            Format::Png => "png",
            Format::WebP => "webp",
            Format::Gif => "gif",
            Format::Heic => "heic",
            Format::Avif => "avif",
            Format::Tiff => "tif",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Format::Jpeg => "JPEG",
            Format::Png => "PNG",
            Format::WebP => "WebP",
            Format::Gif => "GIF",
            Format::Heic => "HEIC",
            Format::Avif => "AVIF",
            Format::Tiff => "TIFF or RAW",
        }
    }

    /// The kind of `bytes` by their first bytes; `None` for any other.
    pub fn of(bytes: &[u8]) -> Option<Format> {
        match bytes {
            [0xFF, 0xD8, 0xFF, ..] => Some(Format::Jpeg),
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some(Format::Png),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(Format::WebP),
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(Format::Gif),
            [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Some(Format::Tiff),
            _ => match (bytes.get(4..8)?, bytes.get(8..12)?) {
                (b"ftyp", b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"mif1" | b"msf1") => Some(Format::Heic),
                (b"ftyp", b"avif" | b"avis") => Some(Format::Avif),
                _ => None,
            },
        }
    }
}

/// What the person is told about the location of the saved picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// The saved picture has no location.
    Removed,
    /// The saved picture says where it was taken.
    Kept,
    /// Location was to be kept, and the picture has none.
    NoneFound,
    /// The file is saved as it came and Shale can't read whether it has a location.
    Unknown,
}

/// The picture to save.
#[derive(Clone, Debug)]
pub struct Made {
    pub bytes: Vec<u8>,
    /// The extension that fits the content; `None` for a file of an unknown kind that is saved as it came.
    pub extension: Option<&'static str>,
    /// Width and height as shown (turned upright); `None` when a file saved as it came can't be measured.
    pub pixels: Option<(u32, u32)>,
    pub location: Told,
    /// A file saved as it came whose kind Shale reads but whose content it can't read to the end: it may be cut off (EXT-452).
    pub incomplete: bool,
}

/// Why nothing is saved. [`Display`](std::fmt::Display) gives the sentence to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Content of a kind Shale does not know.
    Unknown,
    /// A kind Shale can't open, or can't clean at its original size.
    CannotOpen(Format),
    Animated,
    TooLarge,
    Broken,
    /// Location was to be kept and Shale can't read the one that is there.
    CannotKeep,
    /// A choice that a picture of the server can't give.
    ServerPicture,
    /// The second reader could not vouch for the result.
    NotCertain,
}

impl Refusal {
    /// True when the picture that the server made can give `choice` although the original can't (EXT-452): the caller
    /// then fetches `full`, else `preview`, and asks again with [`Source::ServerMade`].
    pub fn server_picture_may_do(self, choice: Choice) -> bool {
        choice.size != Size::Original && choice.location == Location::Remove && !matches!(self, Refusal::ServerPicture)
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const ONLY: &str = "choose the original with the location kept, or a smaller size with the location removed.";
        match self {
            Refusal::Unknown => write!(f, "Shale does not know this kind of picture: {ONLY}"),
            Refusal::CannotOpen(format) => write!(f, "Shale can't remake a {} picture like this: {ONLY}", format.name()),
            Refusal::Animated => write!(f, "Shale can't remake an animated picture: {ONLY}"),
            Refusal::TooLarge => write!(f, "The picture is too large for Shale to remake: {ONLY}"),
            Refusal::Broken => write!(f, "Shale can't read this picture safely: {ONLY}"),
            Refusal::CannotKeep => f.write_str("Shale can't read the location of this picture: choose the original with the location kept, or remove the location."),
            Refusal::ServerPicture => f.write_str("Only a smaller size with the location removed can be saved from the picture that the server made."),
            Refusal::NotCertain => f.write_str("Shale could not make sure that the new picture is right, so nothing was saved."),
        }
    }
}

impl std::error::Error for Refusal {}

/// What a container says about its picture.
#[derive(Default)]
struct Meta {
    width: u32,
    height: u32,
    animated: bool,
    /// The EXIF blocks, each from its TIFF header.
    exif: Vec<Vec<u8>>,
    /// The XMP packets.
    xmp: Vec<Vec<u8>>,
    /// The colour profile.
    icc: Option<Vec<u8>>,
    /// Something that could hold a location is there and can't be read.
    unread: bool,
}

/// A colour profile as it may be written: cut to the size it states itself, so that nothing that was swallowed into its
/// container goes along. `None` when it is no profile.
fn colour_profile(mut data: Vec<u8>) -> Option<Vec<u8>> {
    let stated = u32::from_be_bytes(data.get(0..4)?.try_into().ok()?) as usize;
    if stated < 128 || stated > data.len() || stated > MAX_PICTURE_METADATA_BYTES || data.get(36..40)? != b"acsp" {
        return None;
    }
    data.truncate(stated);
    Some(data)
}

fn inspect(format: Format, bytes: &[u8]) -> Result<Meta, Refusal> {
    let meta = match format {
        Format::Jpeg => jpeg::inspect(bytes),
        Format::Png => png::inspect(bytes),
        Format::WebP => webp::inspect(bytes),
        Format::Gif => gif::inspect(bytes),
        Format::Heic | Format::Avif | Format::Tiff => return Err(Refusal::CannotOpen(format)),
    };
    meta.ok_or(Refusal::Broken)
}

/// Whether Shale can tell by reading them that `bytes` are a whole picture: a JPEG, PNG, WebP or GIF that goes on to its end (EXT-452).
/// What it can't read (HEIC, AVIF, RAW, anything else) is not known to be whole.
pub fn reads_to_its_end(bytes: &[u8]) -> bool {
    match Format::of(bytes) {
        Some(Format::Gif) => gif::ends(bytes),
        Some(format) => inspect(format, bytes).is_ok(),
        None => false,
    }
}

/// The bytes to save for `choice` (EXT-449 to EXT-452), or why nothing is saved.
pub fn remake(bytes: &[u8], source: Source, choice: Choice) -> Result<Made, Refusal> {
    let as_it_came = choice.size == Size::Original && choice.location == Location::Keep;
    match source {
        Source::Original if as_it_came => return Ok(unchanged(bytes)),
        Source::ServerMade if choice.size == Size::Original || choice.location == Location::Keep => return Err(Refusal::ServerPicture),
        _ => {}
    }
    if bytes.len() > MAX_REMADE_PICTURE_BYTES {
        return Err(Refusal::TooLarge);
    }
    let format = Format::of(bytes).ok_or(Refusal::Unknown)?;
    // a GIF can't be rebuilt from the allow-list, and its XMP is not read, so its location can't be carried
    if format == Format::Gif && choice.size == Size::Original {
        return Err(Refusal::CannotOpen(format));
    }
    if format == Format::Gif && choice.location == Location::Keep {
        return Err(Refusal::CannotKeep);
    }
    let meta = inspect(format, bytes)?;
    if meta.animated {
        return Err(Refusal::Animated);
    }
    match u64::from(meta.width) * u64::from(meta.height) {
        0 => Err(Refusal::Broken),
        n if n > MAX_IMAGE_PIXELS => Err(Refusal::TooLarge),
        _ => match choice.size.long_side() {
            None => strip(bytes, format, &meta),
            Some(side) => reduce(bytes, format, &meta, side, choice.location),
        },
    }
}

/// *Original, location kept*: the bytes as they came, with what can be told about them.
fn unchanged(bytes: &[u8]) -> Made {
    let format = Format::of(bytes);
    let read = format.filter(|_| bytes.len() <= MAX_REMADE_PICTURE_BYTES).map(|f| inspect(f, bytes));
    // (`Broken` is only said of a kind that is read: a HEIC, AVIF or TIFF is `CannotOpen`)
    // (the walk of a GIF's size stops at its second picture, so its end is looked for on its own)
    let incomplete = match format {
        Some(Format::Gif) => read.is_some() && !gif::ends(bytes),
        _ => matches!(read, Some(Err(Refusal::Broken))),
    };
    let meta = read.and_then(Result::ok);
    let location = match (&meta, format) {
        // the XMP of a GIF is not read
        (Some(meta), Some(f)) if f != Format::Gif => match place::find(meta) {
            Place::Found(_) => Told::Kept,
            Place::None => Told::NoneFound,
            Place::Unreadable => Told::Unknown,
        },
        _ => Told::Unknown,
    };
    let pixels = meta.map(|m| upright(m.width, m.height, tags::facts(&m.exif).orientation));
    Made { bytes: bytes.to_vec(), extension: format.map(Format::extension), pixels, location, incomplete }
}

fn upright(width: u32, height: u32, orientation: Option<u16>) -> (u32, u32) {
    match orientation {
        Some(5..=8) => (height, width),
        _ => (width, height),
    }
}

/// *Original, location removed*: the compressed picture as it is, in a file built anew.
fn strip(bytes: &[u8], format: Format, meta: &Meta) -> Result<Made, Refusal> {
    let facts = tags::facts(&meta.exif);
    let exif = tags::write(&facts.picture(true), &facts.shot, &[]);
    let icc = meta.icc.as_deref();
    let out = match format {
        Format::Jpeg => jpeg::rebuild(bytes, exif.as_deref(), icc),
        Format::Png => png::rebuild(bytes, exif.as_deref(), icc),
        Format::WebP => webp::rebuild(bytes, exif.as_deref(), icc),
        _ => return Err(Refusal::CannotOpen(format)),
    };
    let out = out.ok_or(Refusal::Broken)?;
    if !check::clean(&out, None) {
        return Err(Refusal::NotCertain);
    }
    let pixels = Some(upright(meta.width, meta.height, facts.orientation));
    Ok(Made { bytes: out, extension: Some(format.extension()), pixels, location: Told::Removed, incomplete: false })
}

/// *Reduced*: decoded, turned upright, scaled (never enlarged) and encoded anew.
fn reduce(bytes: &[u8], format: Format, meta: &Meta, side: u32, location: Location) -> Result<Made, Refusal> {
    let place = match location {
        Location::Remove => Place::None,
        Location::Keep => place::find(meta),
    };
    let gps = match place {
        Place::Found(gps) => gps,
        Place::None => Vec::new(),
        Place::Unreadable => return Err(Refusal::CannotKeep),
    };
    let facts = tags::facts(&meta.exif);
    let img = decode_upright(bytes, facts.orientation, side)?;
    let exif = tags::write(&facts.picture(false), &facts.shot, &gps);
    let (out, made_as) = encode(&img, format, exif.as_deref(), meta.icc.as_deref())?;
    let wanted = (!gps.is_empty()).then(|| check::Coords::wanted(&meta.exif, &gps));
    if !check::clean(&out, wanted.as_ref()) {
        return Err(Refusal::NotCertain);
    }
    let told = match (location, gps.is_empty()) {
        (Location::Remove, _) => Told::Removed,
        (Location::Keep, false) => Told::Kept,
        (Location::Keep, true) => Told::NoneFound,
    };
    Ok(Made { bytes: out, extension: Some(made_as.extension()), pixels: Some((img.width(), img.height())), location: told, incomplete: false })
}

fn decode_upright(bytes: &[u8], orientation: Option<u16>, side: u32) -> Result<DynamicImage, Refusal> {
    let mut img = crate::limits::decode_image(bytes).ok_or(Refusal::Broken)?;
    if let Some(turn) = orientation.and_then(|o| u8::try_from(o).ok()).and_then(Orientation::from_exif) {
        img.apply_orientation(turn);
    }
    if img.width().max(img.height()) > side {
        img = img.resize(side, side, image::imageops::FilterType::Lanczos3);
    }
    Ok(img)
}

/// Encode anew: PNG for a PNG, a GIF and whatever is see-through, else JPEG (WebP can only be written without loss,
/// which would make a photo several times as large). The container is then built from the same allow-list.
fn encode(img: &DynamicImage, source: Format, exif: Option<&[u8]>, icc: Option<&[u8]>) -> Result<(Vec<u8>, Format), Refusal> {
    let see_through = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < u8::MAX);
    let gray = !img.color().has_color();
    // a profile of another colour space (CMYK, decoded as RGB) would give wrong colours
    let space: &[u8] = if gray { b"GRAY" } else { b"RGB " };
    let icc = icc.filter(|p| p.get(16..20) == Some(space));
    let mut out = Vec::new();
    let made = if see_through || matches!(source, Format::Png | Format::Gif) {
        let encoder = image::codecs::png::PngEncoder::new(&mut out);
        encoder.write_image(img.as_bytes(), img.width(), img.height(), img.color().into()).map_err(|_| Refusal::Broken)?;
        png::rebuild(&out, exif, icc).map(|b| (b, Format::Png))
    } else {
        let flat = if gray { DynamicImage::ImageLuma8(img.to_luma8()) } else { DynamicImage::ImageRgb8(img.to_rgb8()) };
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY);
        encoder.write_image(flat.as_bytes(), flat.width(), flat.height(), flat.color().into()).map_err(|_| Refusal::Broken)?;
        jpeg::rebuild(&out, exif, icc).map(|b| (b, Format::Jpeg))
    };
    made.ok_or(Refusal::Broken)
}
