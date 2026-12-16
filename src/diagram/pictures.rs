//! Pictures of a diagram (EXT-374). The painter does not load anything: the caller says, for each picture, what became of it ([`PictureState`]), and a
//! picture that is not ready is a dashed box (a cross in it when it failed) in the place of the picture, as a remote picture is (EXT-361).
//! [`decode_picture`] turns the bytes of a picture file into an image for a texture, for the caller to load with `limits::load_texture`.
//!
//! **What is refused.** A file whose bytes are not the kind its media type names (a PNG that is an SVG, an SVG that is a JPEG); a raster picture that
//! `limits::decode_image` refuses (too many pixels, a format Shale does not decode); an SVG that is not UTF-8 text, is over the limit of `svg_safe`, has
//! a DTD, or **refers to anything outside itself**: an `href` or a `url(...)` that is not `#id` or a `data:` address, or an `@import`. The SVG is
//! drawn by `resvg` with no folder and no fonts (text in a picture is left out), at most [`SVG_SIDE_PX`] pixels on a side, and a raster one is
//! sampled down to [`RASTER_SIDE_PX`].

use super::colors::{faded, Look};
use super::index::rect_of;
use super::path::{corners, Spin};
use super::stroke::dashed_box;
use crate::diagram_canvas::View;
use eframe::egui::epaint::Vertex;
use eframe::egui::{Color32, ColorImage, Mesh, Pos2, Rect, Shape, TextureId};
use shale_source_protocol as proto;
use std::sync::Arc;

/// The longest side of the picture an SVG is drawn into, in pixels.
pub const SVG_SIDE_PX: f32 = 1024.0;

/// The longest side a raster picture keeps.
pub const RASTER_SIDE_PX: u32 = 2048;

/// What the caller made of a picture file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureState {
    /// The texture to draw.
    Ready(TextureId),
    /// Not read yet.
    Loading,
    /// Not readable, refused or missing.
    Failed,
}

/// How a picture is placed.
pub struct PictureEnv<'a> {
    pub view: View,
    pub look: &'a Look,
    /// The rotation of the item.
    pub spin: Spin,
    pub opacity: f64,
}

/// The shapes of a picture: a textured quad turned with the item, or the dashed box. `bounds` is the box of the item, the place of a picture with no
/// `rect` of its own.
pub fn picture_shapes(env: &PictureEnv, bounds: Rect, pic: &proto::Picture, state: PictureState, budget: &mut usize, out: &mut Vec<Shape>) {
    let rect = pic.rect.map_or(bounds, rect_of);
    let c = corners(rect, &env.spin).map(|p| env.view.to_screen(p));
    match state {
        PictureState::Ready(texture) => out.push(Shape::mesh(quad(texture, c, faded(Color32::WHITE, env.opacity)))),
        PictureState::Loading => dashed_box(c, faded(env.look.line, env.opacity), false, budget, out),
        PictureState::Failed => dashed_box(c, faded(env.look.line, env.opacity), true, budget, out),
    }
}

/// Two triangles with the whole texture on four corners, clockwise from the top left.
fn quad(texture: TextureId, c: [Pos2; 4], tint: Color32) -> Mesh {
    let uvs = [Pos2::new(0.0, 0.0), Pos2::new(1.0, 0.0), Pos2::new(1.0, 1.0), Pos2::new(0.0, 1.0)];
    let mut mesh = Mesh::with_texture(texture);
    mesh.vertices.extend(c.iter().zip(uvs).map(|(pos, uv)| Vertex { pos: *pos, uv, color: tint }));
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    mesh
}

/// The image in the file `bytes` of the kind `media`, or why not (see the top of the file).
pub fn decode_picture(bytes: &[u8], media: &proto::PictureMedia) -> Result<ColorImage, String> {
    if bytes.len() as u64 > proto::MAX_PICTURE_BYTES {
        return Err(format!("the picture is larger than {} MiB", proto::MAX_PICTURE_BYTES >> 20));
    }
    let format = match media {
        proto::PictureMedia::Svg => return decode_svg(bytes),
        proto::PictureMedia::Png => image::ImageFormat::Png,
        proto::PictureMedia::Jpeg => image::ImageFormat::Jpeg,
        proto::PictureMedia::Webp => image::ImageFormat::WebP,
        proto::PictureMedia::Gif => image::ImageFormat::Gif,
        proto::PictureMedia::Other(word) => return Err(format!("{word:?} is not a kind of picture that is read")),
    };
    if image::guess_format(bytes).ok() != Some(format) {
        return Err(format!("the file is not {}, as the diagram says", media.as_str()));
    }
    let img = crate::limits::decode_image(bytes).ok_or_else(|| "the picture could not be read, or it has too many pixels".to_string())?;
    let img = if img.width() > RASTER_SIDE_PX || img.height() > RASTER_SIDE_PX { img.thumbnail(RASTER_SIDE_PX, RASTER_SIDE_PX) } else { img };
    let rgba = img.to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

fn decode_svg(bytes: &[u8]) -> Result<ColorImage, String> {
    if bytes.len() > crate::svg_safe::MAX_SVG_BYTES {
        return Err("the SVG is too large".to_string());
    }
    if image::guess_format(bytes).is_ok() {
        return Err("the file is a raster picture, not an SVG, as the diagram says".to_string());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "the SVG is not UTF-8 text".to_string())?;
    if let Some(what) = external_reference(text) {
        return Err(format!("the SVG refers to {what}, which is outside the picture and is not read"));
    }
    let options = crate::svg_safe::options(None, Arc::new(resvg::usvg::fontdb::Database::new()));
    let tree = crate::svg_safe::parse(text, &options)?;
    let (w, h) = (tree.size().width(), tree.size().height());
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return Err("the SVG has no size".to_string());
    }
    let scale = SVG_SIDE_PX / w.max(h);
    let side = SVG_SIDE_PX as u32;
    let (pw, ph) = (((w * scale).round() as u32).clamp(1, side), ((h * scale).round() as u32).clamp(1, side));
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph).ok_or_else(|| "the SVG has no size".to_string())?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h), &mut pixmap.as_mut());
    Ok(ColorImage::from_rgba_premultiplied([pw as usize, ph as usize], pixmap.data()))
}

/// Whether an address stays inside the picture: a `#id` or a `data:` address (an empty one points nowhere).
fn is_local(address: &str) -> bool {
    let a = address.trim();
    a.is_empty() || a.starts_with('#') || a.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:"))
}

fn clip(address: &str) -> String {
    address.trim().chars().take(80).collect()
}

/// The first thing the SVG text refers to that is not inside it: the value of an `href` (also `xlink:href`) or a `url(...)` that is not local, or `@import`.
pub(super) fn external_reference(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("href") {
        let at = from + i + 4;
        from = at;
        let Some(rest) = text[at..].trim_start().strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let value = rest[1..].split(quote).next().unwrap_or("");
        if !is_local(value) {
            return Some(clip(value));
        }
    }
    from = 0;
    while let Some(i) = lower[from..].find("url(") {
        let at = from + i + 4;
        from = at;
        let value = text[at..].split(')').next().unwrap_or("").trim_matches(|c: char| c == '"' || c == '\'' || c == ' ');
        if !is_local(value) {
            return Some(clip(value));
        }
    }
    lower.contains("@import").then(|| "@import".to_string())
}
