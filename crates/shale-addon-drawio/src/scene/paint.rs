//! From a style to paint (DIO-071): fill, gradient, stroke, dash and opacity. A colour of `default` is a role of the theme (a fill is `surface`,
//! a line `line`, text `text`), never a fixed colour. `shadow`, `glass`, `sketch` and `comic` are ignored.

use crate::geom::fin;
use crate::style::{Colour, Style};
use shale_source_protocol::{Color, GradientDirection, GradientPaint, Paint, Stroke, ThemeRole};

/// A faint dark layer (the side of a cube) and a faint light one (its top).
pub fn shade() -> Paint {
    Paint::Solid(Color::Rgba(0, 0, 0, 38))
}

pub fn light() -> Paint {
    Paint::Solid(Color::Rgba(255, 255, 255, 80))
}

/// The look of a cell: what its paths are painted with.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub fill: Option<Paint>,
    pub stroke: Option<Stroke>,
    /// The fill of the body of a swimlane (`swimlaneFillColor`).
    pub body: Option<Paint>,
    /// The line between title and body (`separatorColor`).
    pub separator: Option<Stroke>,
    /// `opacity` as 0 to 1 (of the item alone).
    pub opacity: f64,
}

/// The colour for a style colour: `None` for no colour, a role for `default`, with the alpha of `percent` for a colour that has a value.
pub fn colour(c: Colour, role: ThemeRole, percent: f64) -> Option<Color> {
    match c {
        Colour::None => None,
        Colour::Default => Some(Color::Role(role)),
        Colour::Rgb(r, g, b) => {
            let alpha = (percent.clamp(0.0, 100.0) * 255.0 / 100.0).round() as u8;
            Some(Color::Rgba(r, g, b, alpha))
        }
    }
}

/// The colour a key names: `default` (and a key that is missing) is the role; `none` is no colour.
fn key_colour(style: &Style, key: &str, role: ThemeRole, percent: f64) -> Option<Color> {
    let c = style.colour(key).unwrap_or(Colour::Default);
    colour(c, role, percent)
}

fn gradient_direction(style: &Style) -> GradientDirection {
    match style.get("gradientDirection").map(str::trim) {
        Some("north") => GradientDirection::Up,
        Some("east") => GradientDirection::Right,
        Some("west") => GradientDirection::Left,
        Some("radial") => GradientDirection::Radial,
        _ => GradientDirection::Down,
    }
}

/// The fill of a vertex: `fillColor`, with `gradientColor` and `gradientDirection` (south), at `fillOpacity` percent.
fn fill_of(style: &Style) -> Option<Paint> {
    let percent = style.number("fillOpacity", 0.0, 100.0).unwrap_or(100.0);
    let from = key_colour(style, "fillColor", ThemeRole::Surface, percent)?;
    let to = style.colour("gradientColor").and_then(|c| colour(c, ThemeRole::Surface, percent));
    match to {
        Some(to) => Some(Paint::Gradient(GradientPaint { color: from, to, direction: gradient_direction(style) })),
        None => Some(Paint::Solid(from)),
    }
}

/// The dash pattern of a style in points, empty when the line is solid: `dashPattern` (3 3 when missing) times the stroke width, unless `fixDash=1`.
pub fn dash_of(style: &Style, width: f64) -> Vec<f64> {
    if style.boolean("dashed") != Some(true) {
        return Vec::new();
    }
    let mut numbers: Vec<f64> =
        style.get("dashPattern").map(|p| p.split(|c: char| c.is_whitespace() || c == ',').filter_map(|t| t.parse::<f64>().ok()).filter(|v| v.is_finite()).take(16).map(|v| v.clamp(0.0, 10_000.0)).collect()).unwrap_or_default();
    if numbers.is_empty() || numbers.iter().all(|n| *n == 0.0) {
        numbers = vec![3.0, 3.0];
    }
    let factor = if style.boolean("fixDash") == Some(true) { 1.0 } else { width };
    numbers.into_iter().map(|n| fin(n * factor)).collect()
}

/// The line a key names: `strokeColor` (a role when `default`), `strokeWidth` (1), the dash and `strokeOpacity`; none when there is no colour or no width.
fn stroke_of(style: &Style, colour_key: &str) -> Option<Stroke> {
    let width = style.number("strokeWidth", 0.0, 1000.0).unwrap_or(1.0);
    let percent = style.number("strokeOpacity", 0.0, 100.0).unwrap_or(100.0);
    let paint = key_colour(style, colour_key, ThemeRole::Line, percent)?;
    if width <= 0.0 {
        return None;
    }
    Some(Stroke { paint: Paint::Solid(paint), width, dash: dash_of(style, width) })
}

/// The look of a vertex.
pub fn look_of(style: &Style) -> Look {
    let body = style.colour("swimlaneFillColor").and_then(|c| colour(c, ThemeRole::Surface, 100.0)).map(Paint::Solid);
    let separator = if style.get("separatorColor").is_some() { stroke_of(style, "separatorColor") } else { None };
    Look { fill: fill_of(style), stroke: stroke_of(style, "strokeColor"), body, separator, opacity: style.number("opacity", 0.0, 100.0).unwrap_or(100.0) / 100.0 }
}

/// The look of an edge: a line and no fill.
pub fn edge_look_of(style: &Style) -> Look {
    Look { fill: None, stroke: stroke_of(style, "strokeColor"), body: None, separator: None, opacity: style.number("opacity", 0.0, 100.0).unwrap_or(100.0) / 100.0 }
}

/// The paint of a text colour at `textOpacity` percent: none for the role `text`.
pub fn text_paint(c: Option<Colour>, percent: f64) -> Option<Paint> {
    match c? {
        Colour::Default => None,
        Colour::None => Some(Paint::Solid(Color::Rgba(0, 0, 0, 0))),
        Colour::Rgb(r, g, b) => colour(Colour::Rgb(r, g, b), ThemeRole::Text, percent).map(Paint::Solid),
    }
}

/// The background of a label (`labelBackgroundColor`): `default` is the surface; none when there is no colour.
pub fn label_background(style: &Style) -> Option<Paint> {
    let c = style.colour("labelBackgroundColor")?;
    colour(c, ThemeRole::Surface, 100.0).map(Paint::Solid)
}
