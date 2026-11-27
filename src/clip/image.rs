//! The images of a clip (CLIP-040, CLIP-043 to CLIP-046, CLIP-048): their bytes come as base64, are cut by size,
//! decoded under limits and written again as PNG, so a bomb, a polyglot or an SVG never becomes a file of the
//! vault and the page's own bytes are never kept.

use super::Image;
use image::{ImageFormat, ImageReader, Limits};
use std::io::Cursor;

/// The size caps, before base64 (CLIP-043).
pub const MAX_IMAGE: usize = 10 * 1024 * 1024;
pub const MAX_CLIP: usize = 40 * 1024 * 1024;
/// The limits of the decoder (CLIP-044): width, height, pixels, and the memory it may ask for.
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = 64_000_000;
const MAX_ALLOC: u64 = 256 * 1024 * 1024;

/// An image as it is written into the vault: `<sha256>.png` (CLIP-046).
#[derive(Debug, PartialEq, Eq)]
pub struct Stored {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Why an image stays a link (CLIP-043, CLIP-045, CLIP-048).
#[derive(Debug, PartialEq, Eq)]
pub enum Skip {
    TooLarge,
    /// The clip's images together are over the cap.
    ClipFull,
    /// Not a format the decoder reads, SVG among them.
    Format,
    /// Decoding failed or a limit was hit (a bomb, a truncated file).
    Broken,
}

/// Decode `image` and encode it again. `used` is what the earlier images of the clip took of [`MAX_CLIP`].
pub fn reencode(image: &Image, used: &mut usize) -> Result<Stored, Skip> {
    // the base64 text is a third longer than its bytes: refuse before decoding what is too long
    if image.data.len() > MAX_IMAGE / 3 * 4 + 8 {
        return Err(Skip::TooLarge);
    }
    let raw = crate::mail::base64_decode(image.data.as_bytes());
    if raw.len() > MAX_IMAGE {
        return Err(Skip::TooLarge);
    }
    if *used + raw.len() > MAX_CLIP {
        return Err(Skip::ClipFull);
    }
    *used += raw.len();
    let mut reader = ImageReader::new(Cursor::new(&raw)).with_guessed_format().map_err(|_| Skip::Format)?;
    match reader.format() {
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif | ImageFormat::Bmp) => {}
        _ => return Err(Skip::Format),
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|_| Skip::Broken)?;
    if u64::from(decoded.width()) * u64::from(decoded.height()) > MAX_PIXELS {
        return Err(Skip::Broken);
    }
    let mut bytes = Vec::new();
    decoded.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png).map_err(|_| Skip::Broken)?;
    let name = format!("{}.png", crate::mail::oauth::sha256(&bytes).iter().map(|b| format!("{b:02x}")).collect::<String>());
    Ok(Stored { name, bytes })
}
