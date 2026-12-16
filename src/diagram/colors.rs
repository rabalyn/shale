//! The colours of a display list (EXT-347, EXT-369): `#rrggbb` and `#rrggbbaa` stay as the file says, in dark mode too, and the
//! three theme roles `text`, `line` and `surface` are what the [`Look`] of the caller says. The painter reads no global: the
//! screen passes [`Look::from_palette`] (or [`Look::dark`] and [`Look::light`]), a print or an export passes [`Look::paper`].

use crate::theme::Palette;
use eframe::egui::{Color32, Pos2, Rect};
use shale_source_protocol as proto;

/// What the theme roles mean now, and the colour of the ground a page without its own background is painted on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The role `text`.
    pub text: Color32,
    /// The role `line`.
    pub line: Color32,
    /// The role `surface` on an item (a card).
    pub surface: Color32,
    /// The role `surface` on the page itself, and what a page with no `background` is painted with.
    pub page: Color32,
}

impl Look {
    /// The dark screen: light text and lines, a card a little lighter than the dark ground.
    pub fn dark() -> Look {
        Look { text: Color32::from_rgb(218, 218, 218), line: Color32::from_rgb(218, 218, 218), surface: Color32::from_rgb(38, 38, 38), page: crate::diagram_canvas::canvas_background(true) }
    }

    /// The light screen: dark text and lines on white.
    pub fn light() -> Look {
        Look { text: Color32::from_rgb(30, 30, 30), line: Color32::from_rgb(30, 30, 30), surface: Color32::WHITE, page: crate::diagram_canvas::canvas_background(false) }
    }

    /// Print and export: black text and lines on white, whatever the theme of the window.
    pub fn paper() -> Look {
        Look { text: Color32::BLACK, line: Color32::BLACK, surface: Color32::WHITE, page: Color32::WHITE }
    }

    /// The look of the window `palette` belongs to.
    pub fn from_palette(palette: &Palette) -> Look {
        Look { text: palette.text, line: palette.text, surface: palette.bg_secondary, page: crate::diagram_canvas::canvas_background(palette.dark) }
    }

    /// The colour of a role; `ground` is true for the page itself, where `surface` is the colour of the ground. A role this version does
    /// not know (a validated page has none) is the text colour.
    fn role(&self, role: &proto::ThemeRole, ground: bool) -> Color32 {
        match role {
            proto::ThemeRole::Text => self.text,
            proto::ThemeRole::Line => self.line,
            proto::ThemeRole::Surface if ground => self.page,
            proto::ThemeRole::Surface => self.surface,
            proto::ThemeRole::Other(_) => self.text,
        }
    }
}

/// The colour `c` is now (no opacity of the item yet).
pub fn color32(c: &proto::Color, look: &Look, ground: bool) -> Color32 {
    match c {
        proto::Color::Rgba(r, g, b, a) => Color32::from_rgba_unmultiplied(*r, *g, *b, *a),
        proto::Color::Role(role) => look.role(role, ground),
    }
}

/// `c` at the opacity of an item (0 to 1, anything else counts as 1).
pub fn faded(c: Color32, opacity: f64) -> Color32 {
    if opacity.is_finite() && opacity < 1.0 {
        c.gamma_multiply(opacity.clamp(0.0, 1.0) as f32)
    } else {
        c
    }
}

/// The way a linear gradient runs; the first colour is at the start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// The first colour at the top.
    Down,
    /// The first colour at the bottom.
    Up,
    /// The first colour at the left.
    Right,
    /// The first colour at the right.
    Left,
}

/// A paint with its colours looked up and the opacity multiplied in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resolved {
    Solid(Color32),
    /// A linear gradient across a box (the bounds of the item).
    Linear {
        from: Color32,
        to: Color32,
        dir: Dir,
    },
    /// From `from` in the middle of the box to `to` at the middle of its edges and beyond.
    Radial {
        from: Color32,
        to: Color32,
    },
}

/// The paint with the colours of `look` and `opacity` multiplied in. A gradient direction this version does not know is the first colour alone.
pub fn resolve(paint: &proto::Paint, look: &Look, opacity: f64, ground: bool) -> Resolved {
    let k = |c: &proto::Color| faded(color32(c, look, ground), opacity);
    let g = match paint {
        proto::Paint::Solid(c) => return Resolved::Solid(k(c)),
        proto::Paint::Gradient(g) => g,
    };
    let (from, to) = (k(&g.color), k(&g.to));
    match &g.direction {
        proto::GradientDirection::Down => Resolved::Linear { from, to, dir: Dir::Down },
        proto::GradientDirection::Up => Resolved::Linear { from, to, dir: Dir::Up },
        proto::GradientDirection::Right => Resolved::Linear { from, to, dir: Dir::Right },
        proto::GradientDirection::Left => Resolved::Linear { from, to, dir: Dir::Left },
        proto::GradientDirection::Radial => Resolved::Radial { from, to },
        proto::GradientDirection::Other(_) => Resolved::Solid(from),
    }
}

impl Resolved {
    /// One colour for what cannot show a gradient (a line, a text, a seam): the colour of a solid paint, the middle of a gradient.
    pub fn flat(&self) -> Color32 {
        match *self {
            Resolved::Solid(c) => c,
            Resolved::Linear { from, to, .. } | Resolved::Radial { from, to } => from.lerp_to_gamma(to, 0.5),
        }
    }

    /// Whether nothing of it shows.
    pub fn is_clear(&self) -> bool {
        match *self {
            Resolved::Solid(c) => c.a() == 0,
            Resolved::Linear { from, to, .. } | Resolved::Radial { from, to } => from.a() == 0 && to.a() == 0,
        }
    }

    /// Whether the colour is radial (the fill is then cut into a grid, because only the corners of a triangle have a colour).
    pub fn is_radial(&self) -> bool {
        matches!(self, Resolved::Radial { .. })
    }

    /// The colour at `p`, for a gradient across `b` (a box with no width or height has its first colour). A linear gradient is affine, so
    /// the colours at the corners of a triangle give the exact colour inside; a radial one is approximated by the caller's grid.
    pub fn color_at(&self, p: Pos2, b: Rect) -> Color32 {
        match *self {
            Resolved::Solid(c) => c,
            Resolved::Linear { from, to, dir } => {
                let (size, at) = match dir {
                    Dir::Down => (b.height(), p.y - b.min.y),
                    Dir::Up => (b.height(), b.max.y - p.y),
                    Dir::Right => (b.width(), p.x - b.min.x),
                    Dir::Left => (b.width(), b.max.x - p.x),
                };
                from.lerp_to_gamma(to, unit(at, size))
            }
            Resolved::Radial { from, to } => {
                let (hw, hh) = (b.width() / 2.0, b.height() / 2.0);
                let c = b.center();
                let dx = if hw > 1e-6 { (p.x - c.x) / hw } else { 0.0 };
                let dy = if hh > 1e-6 { (p.y - c.y) / hh } else { 0.0 };
                from.lerp_to_gamma(to, (dx * dx + dy * dy).sqrt().clamp(0.0, 1.0))
            }
        }
    }
}

/// `at / size` between 0 and 1; 0 when the size is too small to divide by.
fn unit(at: f32, size: f32) -> f32 {
    if size > 1e-6 && at.is_finite() {
        (at / size).clamp(0.0, 1.0)
    } else {
        0.0
    }
}
