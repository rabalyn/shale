//! A diagram as a PNG picture (MERM-013): the SVG file of the paint list ([`super::svg::write`]) drawn by `resvg` with the
//! two fonts of Shale (the sans and the mono one of the PDF writer), so the picture does not depend on the fonts of the
//! machine. The Word export embeds it; it is drawn at [`PNG_SCALE`] pixels for each diagram unit, so a picture that is
//! shown at the size of the diagram (a diagram unit is a CSS pixel, 1/96 inch) is sharp on a screen of twice the density.

use super::paint::PaintList;
use resvg::{tiny_skia, usvg};
use std::sync::Arc;

/// The version of the drawing of a diagram as a picture: **bump it whenever a diagram would look different** (the layout, the colours, the
/// fonts, [`PNG_SCALE`], the ground). The XWiki export hashes this and the diagram's text instead of the PNG bytes, because the bytes
/// depend on the fonts of the computer (MERM-013): the same note is then the same attachment on every computer, and a new Shale with a
/// changed drawing sends each diagram once more (MERM-025).
pub const RENDERER_VERSION: u32 = 1;

/// The hash that stands for the picture of the diagram `text` (XWIKI-071): of the renderer version and the source, never of the bytes.
pub fn source_hash(text: &str) -> String {
    crate::digest::sha256_hex(format!("mermaid-png v{RENDERER_VERSION}\n{text}").as_bytes())
}

/// The pixels of the picture for each unit of the diagram.
pub const PNG_SCALE: f32 = 2.0;

/// The most pixels of a side: a diagram within the limits of MERM-018 is far below it.
const MAX_SIDE: u32 = 8192;

/// The size of the picture of `list` in pixels.
pub fn size(list: &PaintList) -> (u32, u32) {
    ((list.width.max(1.0) * PNG_SCALE).ceil() as u32, (list.height.max(1.0) * PNG_SCALE).ceil() as u32)
}

/// The fonts the picture is drawn with: the sans one and the monospaced one of the PDF writer, named as the SVG file names them.
fn fonts() -> Arc<usvg::fontdb::Database> {
    let mut db = usvg::fontdb::Database::new();
    for (data, mono) in [(epaint_default_fonts::UBUNTU_LIGHT, false), (epaint_default_fonts::HACK_REGULAR, true)] {
        let before = db.len();
        db.load_font_data(data.to_vec());
        let family = db.faces().nth(before).and_then(|f| f.families.first().map(|(name, _)| name.clone()));
        if let Some(name) = family {
            if mono {
                db.set_monospace_family(name);
            } else {
                db.set_sans_serif_family(name);
            }
        }
    }
    Arc::new(db)
}

/// The options of the SVG reader: the fonts of Shale, and a picture reference (a file name, a data address) that resolves to
/// nothing, so no file of the computer is ever read for a diagram (SEC-059).
fn options() -> usvg::Options<'static> {
    let image_href_resolver = usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _| None), resolve_string: Box::new(|_, _| None) };
    usvg::Options { fontdb: fonts(), image_href_resolver, ..usvg::Options::default() }
}

/// The PNG of `list`, [`size`] pixels, on a transparent ground; or why it could not be made.
pub fn png(list: &PaintList) -> Result<Vec<u8>, String> {
    render(list, false)
}

/// The PNG of `list` on a white ground (the XWiki export, MERM-025: a wiki theme may be dark, and the light colours of the diagram
/// are meant for white). The same bytes for the same list on every run and computer: nothing but the list, the two bundled fonts and
/// the fixed scale goes in, and the PNG encoder writes no time or random id.
pub fn png_on_white(list: &PaintList) -> Result<Vec<u8>, String> {
    render(list, true)
}

fn render(list: &PaintList, white: bool) -> Result<Vec<u8>, String> {
    let (w, h) = size(list);
    if w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("the picture of the diagram would be {w} x {h} pixels, more than {MAX_SIDE}"));
    }
    let options = options();
    let tree = usvg::Tree::from_str(&super::svg::write(list), &options).map_err(|e| format!("the picture of the diagram could not be read: {e}"))?;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or_else(|| "the picture of the diagram has no size".to_string())?;
    if white {
        pixmap.fill(tiny_skia::Color::WHITE);
    }
    resvg::render(&tree, tiny_skia::Transform::from_scale(PNG_SCALE, PNG_SCALE), &mut pixmap.as_mut());
    // tiny-skia holds premultiplied pixels; a PNG holds straight ones
    let mut bytes = Vec::with_capacity(pixmap.data().len());
    for p in pixmap.pixels() {
        let c = p.demultiply();
        bytes.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    let image = image::RgbaImage::from_raw(w, h, bytes).ok_or_else(|| "the picture of the diagram has the wrong size".to_string())?;
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).map_err(|e| format!("the picture of the diagram could not be written: {e}"))?;
    Ok(out.into_inner())
}

#[cfg(test)]
#[path = "png_tests.rs"]
mod tests;
