//! A page's SVG as a picture of pixels (EXT-393), for the exports that take only pictures (the built-in PDF, the LaTeX export): the text of [`super::page_svg`] drawn by `resvg` with the two fonts of
//! Shale (the sans and the mono one of the painter), so the picture does not depend on the fonts of the computer. It is read by `svg_safe` (no DTD, no file, no address, only `data:` pictures inside
//! it), and the size of the picture is bounded: at most [`MAX_SIDE`] pixels a side and [`MAX_PIXELS`] in all, the scale made smaller to fit. The same text gives the same pixels on every run: nothing
//! but the text, the two bundled fonts and the scale goes in.

use super::pictures::decode_picture;
use super::svg::{Layers, Part, RasterPart};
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

/// The size in pixels of a picture of `w` by `h` units at `scale` pixels for each unit, made smaller when it would be too large.
fn pixels_of(w: f32, h: f32, scale: f32) -> Result<(u32, u32), String> {
    if !(w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0) {
        return Err("the picture has no size".to_string());
    }
    let mut k = (if scale.is_finite() && scale > 0.0 { scale } else { 1.0 }).min(MAX_SIDE / w).min(MAX_SIDE / h);
    if w * h * k * k > MAX_PIXELS {
        k = (MAX_PIXELS / (w * h)).sqrt();
    }
    Ok((((w * k).floor() as u32).max(1), ((h * k).floor() as u32).max(1)))
}

/// The pixels of a pixmap as a picture (tiny-skia holds premultiplied pixels; a picture holds straight ones).
fn picture_of(pixmap: &tiny_skia::Pixmap) -> Result<image::RgbaImage, String> {
    let mut bytes = Vec::with_capacity(pixmap.data().len());
    for p in pixmap.pixels() {
        let c = p.demultiply();
        bytes.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    image::RgbaImage::from_raw(pixmap.width(), pixmap.height(), bytes).ok_or_else(|| "the picture has the wrong size".to_string())
}

/// The SVG text `svg` drawn at `scale` pixels for each unit (made smaller when the picture would be too large), or why it could not be. A PNG, JPEG, GIF or WebP picture inside the text is **not**
/// drawn (resvg is built without them): a page with such pictures goes through [`render_layers`].
pub fn render(svg: &str, scale: f32) -> Result<image::RgbaImage, String> {
    let options = crate::svg_safe::options(None, fonts());
    let tree = crate::svg_safe::parse(svg, &options)?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let (pw, ph) = pixels_of(w, h, scale)?;
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| "the picture has no size".to_string())?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h), &mut pixmap.as_mut());
    picture_of(&pixmap)
}

/// The parts of a page drawn one over the other, in their order, into one picture (EXT-393): the SVG parts by resvg, the pictures of pixels by tiny-skia from the images that `decode_picture`
/// makes of their checked bytes (stretched into their rectangle, turned with their item, at the opacity of the item).
pub fn render_layers(layers: &Layers, scale: f32) -> Result<image::RgbaImage, String> {
    let (w, h) = (layers.frame.width(), layers.frame.height());
    let (pw, ph) = pixels_of(w, h, scale)?;
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| "the picture has no size".to_string())?;
    let (kx, ky) = (pw as f32 / w, ph as f32 / h);
    let options = crate::svg_safe::options(None, fonts());
    for part in &layers.parts {
        match part {
            Part::Svg(doc) => {
                let tree = crate::svg_safe::parse(doc, &options)?;
                resvg::render(&tree, tiny_skia::Transform::from_scale(kx, ky), &mut pixmap.as_mut());
            }
            Part::Raster(r) => draw_raster(&mut pixmap, r, layers.frame.min, (kx, ky)),
        }
    }
    picture_of(&pixmap)
}

/// One picture of pixels into the pixmap. One that cannot be decoded again is left out (it passed the checks once, and the page is drawn without it).
fn draw_raster(pixmap: &mut tiny_skia::Pixmap, r: &RasterPart, origin: eframe::egui::Pos2, (kx, ky): (f32, f32)) {
    let Ok(img) = decode_picture(&r.bytes, &r.media) else { return };
    let [iw, ih] = img.size;
    let (rw, rh) = (r.rect.width(), r.rect.height());
    if iw == 0 || ih == 0 || !(rw.is_finite() && rh.is_finite() && rw > 0.0 && rh > 0.0) {
        return;
    }
    // (the pixels of an egui image are premultiplied, as tiny-skia's are)
    let data: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    let Some(size) = tiny_skia::IntSize::from_wh(iw as u32, ih as u32) else { return };
    let Some(src) = tiny_skia::Pixmap::from_vec(data, size) else { return };
    // the pixels of the image into its rectangle, turned about the centre of the item, the frame to the pixmap
    let mut t = tiny_skia::Transform::from_scale(kx, ky).pre_translate(-origin.x, -origin.y);
    if let Some((degrees, c)) = r.turn {
        t = t.pre_concat(tiny_skia::Transform::from_rotate_at(degrees, c.x, c.y));
    }
    t = t.pre_translate(r.rect.min.x, r.rect.min.y).pre_scale(rw / iw as f32, rh / ih as f32);
    let paint = tiny_skia::PixmapPaint { opacity: r.opacity.clamp(0.0, 1.0), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    pixmap.draw_pixmap(0, 0, src.as_ref(), &paint, t, None);
}

/// The picture as the bytes of a PNG file.
pub fn png(image: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).map_err(|e| format!("the picture could not be written: {e}"))?;
    Ok(out.into_inner())
}
