//! A picture of a frame with its findings outlined, to look at them: the tessellated shapes drawn in
//! memory, with the font atlas and without other images. Written only when `SHALE_LAYOUT_PICTURES`
//! names a folder.

use super::Finding;
use eframe::egui::epaint::{Primitive, Vertex};
use eframe::egui::{self, ColorImage, FullOutput, Pos2, Rect, TextureId};

/// Saves `<folder>/<name>.png` when the folder is asked for.
pub(super) fn save(ctx: &egui::Context, out: &FullOutput, screen: Rect, found: &[&Finding], name: &str) {
    let Some(folder) = std::env::var_os("SHALE_LAYOUT_PICTURES") else { return };
    let scale = out.pixels_per_point;
    let (wide, high) = ((screen.width() * scale).round() as u32, (screen.height() * scale).round() as u32);
    let mut picture = image::RgbaImage::from_pixel(wide, high, image::Rgba([0, 0, 0, 255]));
    let atlas = ctx.fonts(|f| f.image());
    for primitive in ctx.tessellate(out.shapes.clone(), scale) {
        let Primitive::Mesh(mesh) = primitive.primitive else { continue };
        let texture = (mesh.texture_id == TextureId::default()).then_some(&atlas);
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let corners = [0, 1, 2].map(|i| mesh.vertices[triangle[i] as usize]);
            fill(&mut picture, corners, primitive.clip_rect, scale, texture);
        }
    }
    for f in found {
        outline(&mut picture, f.at.expand(2.0), scale);
    }
    let file: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let folder = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&folder).expect("the folder of the pictures");
    picture.save(folder.join(format!("{file}.png"))).expect("the picture is saved");
}

/// Twice the signed area of the triangle `a b c`.
fn area(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn fill(picture: &mut image::RgbaImage, v: [Vertex; 3], clip: Rect, scale: f32, texture: Option<&ColorImage>) {
    let p = v.map(|v| Pos2::new(v.pos.x * scale, v.pos.y * scale));
    let whole = area(p[0], p[1], p[2]);
    if whole.abs() < 1e-6 {
        return;
    }
    let bounds = Rect::from_points(&p).intersect(Rect::from_min_max(clip.min * scale, clip.max * scale));
    let (right, bottom) = ((bounds.max.x.ceil().max(0.0) as u32).min(picture.width()), (bounds.max.y.ceil().max(0.0) as u32).min(picture.height()));
    for y in bounds.min.y.max(0.0) as u32..bottom {
        for x in bounds.min.x.max(0.0) as u32..right {
            let at = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
            let w = [area(p[1], p[2], at) / whole, area(p[2], p[0], at) / whole, area(p[0], p[1], at) / whole];
            if w.iter().all(|&w| w >= -1e-4) {
                blend(picture.get_pixel_mut(x, y), &v, w, texture);
            }
        }
    }
}

/// Puts the colour of a point of a triangle over the pixel; colours are premultiplied.
fn blend(pixel: &mut image::Rgba<u8>, v: &[Vertex; 3], w: [f32; 3], texture: Option<&ColorImage>) {
    let mix = |f: &dyn Fn(&Vertex) -> f32| w[0] * f(&v[0]) + w[1] * f(&v[1]) + w[2] * f(&v[2]);
    let texel = texture.map_or([255; 4], |t| {
        let x = (mix(&|v| v.uv.x) * t.size[0] as f32) as usize;
        let y = (mix(&|v| v.uv.y) * t.size[1] as f32) as usize;
        t.pixels[y.min(t.size[1] - 1) * t.size[0] + x.min(t.size[0] - 1)].to_array()
    });
    let colour: [f32; 4] = [0, 1, 2, 3].map(|i| mix(&|v| f32::from(v.color.to_array()[i])) * f32::from(texel[i]) / 255.0);
    for i in 0..3 {
        pixel.0[i] = (colour[i] + f32::from(pixel.0[i]) * (1.0 - colour[3] / 255.0)).clamp(0.0, 255.0) as u8;
    }
}

fn outline(picture: &mut image::RgbaImage, r: Rect, scale: f32) {
    let r = Rect::from_min_max(r.min * scale, r.max * scale);
    let (right, bottom) = (picture.width().saturating_sub(1), picture.height().saturating_sub(1));
    let (x0, x1) = ((r.min.x.max(0.0) as u32).min(right), (r.max.x.max(0.0) as u32).min(right));
    let (y0, y1) = ((r.min.y.max(0.0) as u32).min(bottom), (r.max.y.max(0.0) as u32).min(bottom));
    let red = image::Rgba([255, 0, 0, 255]);
    for x in x0..=x1 {
        picture.put_pixel(x, y0, red);
        picture.put_pixel(x, y1, red);
    }
    for y in y0..=y1 {
        picture.put_pixel(x0, y, red);
        picture.put_pixel(x1, y, red);
    }
}
