//! Colours of a canvas: parsing the colour names and hex codes a diagram file holds, the dark
//! canvas variant of a colour, and opacity.

use eframe::egui::Color32;

/// A colour from `#rgb`, `#rrggbb`, `#rrggbbaa` or a few names; `None` for `transparent` or nothing.
pub fn parse_color(s: &str) -> Option<Color32> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("transparent") || s.is_empty() {
        return None;
    }
    if let Some(h) = s.strip_prefix('#') {
        let v = |i: usize, n: usize| h.get(i..i + n).and_then(|x| u8::from_str_radix(x, 16).ok());
        return match h.len() {
            3 => Some(Color32::from_rgb(v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17)),
            6 => Some(Color32::from_rgb(v(0, 2)?, v(2, 2)?, v(4, 2)?)),
            8 => Some(Color32::from_rgba_unmultiplied(v(0, 2)?, v(2, 2)?, v(4, 2)?, v(6, 2)?)),
            _ => None,
        };
    }
    Some(match s.to_ascii_lowercase().as_str() {
        "black" => Color32::BLACK,
        "white" => Color32::WHITE,
        "red" => Color32::RED,
        "green" => Color32::GREEN,
        "blue" => Color32::BLUE,
        "yellow" => Color32::YELLOW,
        _ => Color32::GRAY,
    })
}

/// Dark canvas: invert lightness but keep the hue (like a dark mode filter).
pub fn dark_variant(c: Color32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let target_l = 1.0 - l * 0.93;
    let shift = target_l - l;
    let f = |x: f32| ((x + shift).clamp(0.0, 1.0) * 255.0) as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), a)
}

/// `c` at `opacity` percent (0 to 100).
pub fn with_opacity(c: Color32, opacity: f64) -> Color32 {
    c.gamma_multiply((opacity / 100.0).clamp(0.0, 1.0) as f32)
}
