//! The theme of a diagram (MERM-022): the Shale palette (CFG-061), light or dark, mapped onto the crate's public
//! [`Theme`], and the CSS colours of the crate's theme read back into [`Rgba`] for the paint list.

use super::paint::Rgba;
use mermaid_rs_renderer::Theme;
use serde::{Deserialize, Serialize};

/// The colours of the Shale theme that a diagram uses. Made in the app from `theme::palette()` and handed to the
/// layout helper in the request; tests make their own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Colors {
    /// the dark theme is on
    pub dark: bool,
    /// the page behind the diagram
    pub background: Rgba,
    /// the text of a node and an edge
    pub text: Rgba,
    /// the fill and the border of a node
    pub node_fill: Rgba,
    pub node_border: Rgba,
    /// the lines (edges, lifelines)
    pub line: Rgba,
    /// the fill and the border of a subgraph
    pub cluster_fill: Rgba,
    pub cluster_border: Rgba,
    /// a note
    pub note_fill: Rgba,
    pub note_border: Rgba,
    /// the box behind an edge's label
    pub label_bg: Rgba,
}

/// The slice colours of a pie chart: a Shale palette of twelve colours that tell apart in the light and the dark
/// theme (the crate's own are near white, MERM-022).
pub const PIE_LIGHT: [&str; 12] = ["#4e79a7", "#f28e2b", "#e15759", "#76b7b2", "#59a14f", "#edc948", "#b07aa1", "#ff9da7", "#9c755f", "#bab0ac", "#499894", "#d37295"];
pub const PIE_DARK: [&str; 12] = ["#6f9bc8", "#f5a54d", "#ee7b7d", "#8fcac5", "#7bc271", "#f1d56d", "#c79bc0", "#ffb9c0", "#b5917c", "#cfc7c3", "#6cb5b1", "#e68fb0"];

impl Colors {
    /// A light set (for tests and for a theme the app cannot name).
    pub fn light() -> Colors {
        Colors {
            dark: false,
            background: Rgba::opaque(0xff, 0xff, 0xff),
            text: Rgba::opaque(0x1f, 0x23, 0x28),
            node_fill: Rgba::opaque(0xee, 0xf1, 0xf8),
            node_border: Rgba::opaque(0x7b, 0x88, 0xa8),
            line: Rgba::opaque(0x4a, 0x55, 0x68),
            cluster_fill: Rgba::opaque(0xf7, 0xf7, 0xe8),
            cluster_border: Rgba::opaque(0xaa, 0xaa, 0x33),
            note_fill: Rgba::opaque(0xff, 0xf5, 0xad),
            note_border: Rgba::opaque(0xaa, 0xaa, 0x33),
            label_bg: Rgba([0xff, 0xff, 0xff, 0xe6]),
        }
    }

    /// A dark set.
    pub fn dark() -> Colors {
        Colors {
            dark: true,
            background: Rgba::opaque(0x1e, 0x1e, 0x1e),
            text: Rgba::opaque(0xdc, 0xdd, 0xde),
            node_fill: Rgba::opaque(0x2d, 0x33, 0x44),
            node_border: Rgba::opaque(0x8a, 0x99, 0xc0),
            line: Rgba::opaque(0xa0, 0xaa, 0xbe),
            cluster_fill: Rgba::opaque(0x2a, 0x2a, 0x22),
            cluster_border: Rgba::opaque(0x8a, 0x8a, 0x40),
            note_fill: Rgba::opaque(0x55, 0x4e, 0x1f),
            note_border: Rgba::opaque(0x8a, 0x8a, 0x40),
            label_bg: Rgba([0x1e, 0x1e, 0x1e, 0xe6]),
        }
    }

    /// The colours of the Shale theme that is on now (CFG-061).
    pub fn from_palette(p: &crate::theme::Palette) -> Colors {
        let c = |c: eframe::egui::Color32| Rgba([c.r(), c.g(), c.b(), c.a()]);
        let base = if p.dark { Colors::dark() } else { Colors::light() };
        Colors {
            dark: p.dark,
            background: c(p.bg_primary),
            text: c(p.text),
            node_fill: c(p.bg_secondary),
            node_border: c(p.accent),
            line: c(p.muted),
            cluster_fill: c(p.faint_bg),
            cluster_border: c(p.border),
            label_bg: Rgba([p.bg_primary.r(), p.bg_primary.g(), p.bg_primary.b(), 0xe6]),
            ..base
        }
    }
}

/// The crate's [`Theme`] for the colours of Shale's theme: the fonts and sizes of the crate's modern theme, every
/// colour from `colors` and the pie palette of Shale.
pub fn crate_theme(colors: &Colors) -> Theme {
    let mut t = Theme::modern();
    let hex = |c: Rgba| c.hex();
    t.background = hex(colors.background);
    t.primary_color = hex(colors.node_fill);
    t.primary_text_color = hex(colors.text);
    t.primary_border_color = hex(colors.node_border);
    t.text_color = hex(colors.text);
    t.line_color = hex(colors.line);
    t.secondary_color = hex(colors.cluster_fill);
    t.tertiary_color = hex(colors.note_fill);
    t.cluster_background = hex(colors.cluster_fill);
    t.cluster_border = hex(colors.cluster_border);
    t.edge_label_background = format!("rgba({},{},{},{:.2})", colors.label_bg.0[0], colors.label_bg.0[1], colors.label_bg.0[2], f32::from(colors.label_bg.0[3]) / 255.0);
    t.sequence_actor_fill = hex(colors.node_fill);
    t.sequence_actor_border = hex(colors.node_border);
    t.sequence_actor_line = hex(colors.line);
    t.sequence_note_fill = hex(colors.note_fill);
    t.sequence_note_border = hex(colors.note_border);
    t.sequence_activation_fill = hex(colors.cluster_fill);
    t.sequence_activation_border = hex(colors.line);
    set_pie(&mut t, if colors.dark { &PIE_DARK } else { &PIE_LIGHT }, colors);
    t
}

/// Put a pie palette and the text colours of a pie chart into `t`.
pub fn set_pie(t: &mut Theme, palette: &[&str; 12], colors: &Colors) {
    for (slot, c) in t.pie_colors.iter_mut().zip(palette) {
        *slot = (*c).to_string();
    }
    t.pie_title_text_color = colors.text.hex();
    t.pie_legend_text_color = colors.text.hex();
    t.pie_section_text_color = if colors.dark { "#1e1e1e".to_string() } else { "#ffffff".to_string() };
    t.pie_stroke_color = colors.background.hex();
    t.pie_outer_stroke_color = colors.line.hex();
    t.pie_opacity = 1.0;
    t.pie_stroke_width = 1.5;
    t.pie_outer_stroke_width = 1.0;
}

/// A colour written as CSS: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `hsl()`, `hsla()` or a name.
/// `none` and `transparent` are fully transparent; what cannot be read is `None`.
pub fn css_color(text: &str) -> Option<Rgba> {
    let t = text.trim().to_ascii_lowercase();
    if let Some(hex) = t.strip_prefix('#') {
        return hex_color(hex);
    }
    if let Some(args) = function_args(&t, &["rgba", "rgb"]) {
        let v = numbers(args, 4)?;
        let channel = |x: &(f32, bool)| if x.1 { x.0 * 2.55 } else { x.0 };
        let a = v.get(3).map_or(1.0, |a| if a.1 { a.0 / 100.0 } else { a.0 });
        return Some(Rgba([channel(&v[0]).round().clamp(0.0, 255.0) as u8, channel(&v[1]).round().clamp(0.0, 255.0) as u8, channel(&v[2]).round().clamp(0.0, 255.0) as u8, (a * 255.0).round().clamp(0.0, 255.0) as u8]));
    }
    if let Some(args) = function_args(&t, &["hsla", "hsl"]) {
        let v = numbers(args, 4)?;
        let a = v.get(3).map_or(1.0, |a| if a.1 { a.0 / 100.0 } else { a.0 });
        let [r, g, b] = hsl_to_rgb(v[0].0, v[1].0 / 100.0, v[2].0 / 100.0);
        return Some(Rgba([r, g, b, (a * 255.0).round().clamp(0.0, 255.0) as u8]));
    }
    named_color(&t)
}

fn hex_color(hex: &str) -> Option<Rgba> {
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok().map(|d| d * 17);
    let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        3 => Some(Rgba([digit(0)?, digit(1)?, digit(2)?, 255])),
        4 => Some(Rgba([digit(0)?, digit(1)?, digit(2)?, digit(3)?])),
        6 => Some(Rgba([pair(0)?, pair(2)?, pair(4)?, 255])),
        8 => Some(Rgba([pair(0)?, pair(2)?, pair(4)?, pair(6)?])),
        _ => None,
    }
}

/// The text between the brackets of `name(...)`, for one of `names`.
fn function_args<'a>(t: &'a str, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|n| t.strip_prefix(n)?.trim_start().strip_prefix('(')?.strip_suffix(')'))
}

/// Up to `max` numbers separated by commas, spaces or `/`; the flag says the number had a `%`.
fn numbers(args: &str, max: usize) -> Option<Vec<(f32, bool)>> {
    let v: Vec<(f32, bool)> = args
        .split([',', ' ', '/'])
        .filter(|s| !s.is_empty())
        .map(|s| {
            let pct = s.ends_with('%');
            s.trim_end_matches('%').trim_end_matches("deg").parse::<f32>().ok().map(|n| (n, pct))
        })
        .collect::<Option<_>>()?;
    (v.len() >= 3 && v.len() <= max).then_some(v)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0) / 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let channel = |mut t: f32| {
        t = t.rem_euclid(1.0);
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    [channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0)]
}

fn named_color(name: &str) -> Option<Rgba> {
    let (r, g, b) = match name {
        "none" | "transparent" => return Some(Rgba::TRANSPARENT),
        "white" => (255, 255, 255),
        "black" => (0, 0, 0),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "lime" => (0, 255, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "orange" => (255, 165, 0),
        "purple" => (128, 0, 128),
        "gray" | "grey" => (128, 128, 128),
        "silver" => (192, 192, 192),
        "pink" => (255, 192, 203),
        "brown" => (165, 42, 42),
        "cyan" | "aqua" => (0, 255, 255),
        "magenta" | "fuchsia" => (255, 0, 255),
        "navy" => (0, 0, 128),
        "teal" => (0, 128, 128),
        "maroon" => (128, 0, 0),
        "olive" => (128, 128, 0),
        "gold" => (255, 215, 0),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "lightblue" => (173, 216, 230),
        "lightgreen" => (144, 238, 144),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "darkblue" => (0, 0, 139),
        "darkgreen" => (0, 100, 0),
        "darkred" => (139, 0, 0),
        _ => return None,
    };
    Some(Rgba::opaque(r, g, b))
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;
