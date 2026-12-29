//! A picture as a file the exporters can put into a document (LaTeX, Word): a PNG or JPEG as it is, any
//! other format (WebP, GIF, BMP) converted to PNG, because LuaLaTeX and older versions of Word cannot read
//! those. One conversion for the exports (#1123).

use std::path::Path;

/// A picture as a file LuaLaTeX can include: a PNG or JPEG as it is, any other format converted
/// to PNG. None when it cannot be read.
pub fn picture_file(abs: &Path) -> Option<(&'static str, Vec<u8>)> {
    let bytes = crate::fsutil::read(abs).ok()?;
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some(("png", bytes));
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(("jpg", bytes));
    }
    let img = crate::limits::decode_image(&bytes)?;
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(("png", png.into_inner()))
}

#[cfg(test)]
#[path = "picture_file_tests.rs"]
mod tests;
