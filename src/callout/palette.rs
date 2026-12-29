//! The colours of the callout types, derived from the palette of the theme (CFG-085).

use super::Kind;
use crate::theme::Palette;
use crate::themes::{contrast, lift_all, mix, TEXT_CONTRAST};
use eframe::egui::Color32;

/// The most of its colour the tint of a box has over the background of the window.
const SHARE: f32 = 0.12;
/// The contrast the bar has against the backgrounds (a part of the window, WCAG 2).
pub const BAR_CONTRAST: f32 = 3.0;

/// The three colours of a type in one theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    /// the bar at the left of the box and the icon
    pub bar: Color32,
    /// the background of the box
    pub tint: Color32,
    /// the title, on the tint
    pub title: Color32,
}

/// The hue of a type: a colour of the palette, or a mix of two.
fn hue(p: &Palette, kind: Kind) -> Color32 {
    match kind {
        Kind::Note | Kind::Info | Kind::Carousel => p.link,
        Kind::Abstract | Kind::Tip | Kind::Attendees | Kind::Group => p.syntax_operator,
        Kind::Todo => p.accent,
        Kind::Success => p.good,
        Kind::Question => p.warn,
        Kind::Warning => mix(p.warn, p.link_missing, 0.5),
        Kind::Failure => mix(p.link_missing, p.quote, 0.4),
        Kind::Danger => p.link_missing,
        Kind::Bug => mix(p.link_missing, p.syntax_keyword, 0.5),
        Kind::Example => p.syntax_keyword,
        Kind::Quote => p.quote,
        // the colour of the table's entry in the place of the palette's hue; the lift below makes it read (EDIT-162)
        Kind::Custom(i) => super::custom::hue(i).unwrap_or(p.link),
    }
}

/// The colours of `kind` in the theme `p`.
pub fn tokens(p: &Palette, kind: Kind) -> Tokens {
    tokens_of_hue(p, hue(p, kind))
}

/// The colours of a type of the hue `hue` in the theme `p`: the derivation of every type, also the
/// vault's own (EDIT-162), which is how a colour that does not read is adjusted until it does.
pub fn tokens_of_hue(p: &Palette, hue: Color32) -> Tokens {
    let toward = if p.dark { Color32::WHITE } else { Color32::BLACK };
    let bar = lift_all(hue, &[p.bg_primary, p.bg_secondary], toward, BAR_CONTRAST);
    // less of the bar's colour, in steps of a twentieth, until the text reads on the tint
    let tint = (0..=20).map(|k| mix(p.bg_primary, bar, SHARE * (1.0 - k as f32 / 20.0))).find(|t| contrast(p.text, *t) >= TEXT_CONTRAST).unwrap_or(p.bg_primary);
    let title = lift_all(bar, &[tint], toward, TEXT_CONTRAST);
    Tokens { bar, tint, title }
}

/// The palette the print colours are derived from: the built-in light theme, the same whatever the theme of the window is.
pub(crate) fn print_palette() -> &'static Palette {
    static P: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
    P.get_or_init(|| crate::themes::Themes::load(None).get("GitHub Light").map_or_else(Palette::shale, |t| t.palette))
}

/// The print palette of ADR-0044 (PDF-044, SITE-086, DOCX-021, TEX-068): the colours of `kind` on white paper, the same in every theme.
pub fn print(kind: Kind) -> Tokens {
    tokens(print_palette(), kind)
}

/// The colours of `kind` for the dark scheme of the site's stylesheet (SITE-086): derived from the theme Shale.
pub fn site_dark(kind: Kind) -> Tokens {
    tokens(&Palette::shale(), kind)
}

/// A colour as `#rrggbb`.
pub fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}
