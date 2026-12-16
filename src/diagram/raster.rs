//! A page's SVG as a picture of pixels (EXT-393), for the exports that take only pictures (the built-in PDF, the LaTeX export): the text of [`super::page_svg`] drawn by `resvg` with the two fonts of
//! Shale (the sans and the mono one of the painter), so the picture does not depend on the fonts of the computer. It is read by `svg_safe` (no DTD, no file, no address, only `data:` pictures inside
//! it), and the size of the picture is bounded: at most [`MAX_SIDE`] pixels a side and [`MAX_PIXELS`] in all, the scale made smaller to fit. The same text gives the same pixels on every run: nothing
//! but the text, the two bundled fonts and the scale goes in.

use resvg::{tiny_skia, usvg};
use std::sync::{Arc, OnceLock};

/// The most pixels of a side.
const MAX_SIDE: f32 = 8192.0;

/// The most pixels of a picture (16 megapixels, 64 MiB of RGBA).
const MAX_PIXELS: f32 = 16.0 * 1024.0 * 1024.0;

/// The fonts of the picture: the sans one and the monospaced one of the painter, named as the SVG text names them (`sans-serif`, `monospace`).
fn fonts() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    Arc::clone(DB.get_or_init(|| {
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
    }))
}

/// The SVG text `svg` drawn at `scale` pixels for each unit (made smaller when the picture would be too large), or why it could not be.
pub fn render(svg: &str, scale: f32) -> Result<image::RgbaImage, String> {
    let options = crate::svg_safe::options(None, fonts());
    let tree = crate::svg_safe::parse(svg, &options)?;
    let (w, h) = (tree.size().width(), tree.size().height());
    if !(w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0) {
        return Err("the picture has no size".to_string());
    }
    let mut k = (if scale.is_finite() && scale > 0.0 { scale } else { 1.0 }).min(MAX_SIDE / w).min(MAX_SIDE / h);
    if w * h * k * k > MAX_PIXELS {
        k = (MAX_PIXELS / (w * h)).sqrt();
    }
    let (pw, ph) = (((w * k).floor() as u32).max(1), ((h * k).floor() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| "the picture has no size".to_string())?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h), &mut pixmap.as_mut());
    // tiny-skia holds premultiplied pixels; a picture holds straight ones
    let mut bytes = Vec::with_capacity(pixmap.data().len());
    for p in pixmap.pixels() {
        let c = p.demultiply();
        bytes.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    image::RgbaImage::from_raw(pw, ph, bytes).ok_or_else(|| "the picture has the wrong size".to_string())
}

/// The picture as the bytes of a PNG file.
pub fn png(image: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).map_err(|e| format!("the picture could not be written: {e}"))?;
    Ok(out.into_inner())
}
