//! The person palette (PPL-006): twelve named hues, each lifted per theme the way the callout hues are (CFG-085,
//! `callout::palette::tokens_of_hue`): towards white on a dark theme and towards black on a light one, in steps of a
//! twentieth, until it has the contrast it needs against the backgrounds it is drawn on.
//!
//! Two forms of a hue in a theme: the **text** form (a link, a name: 4.5:1, WCAG 2 AA, against the primary and
//! secondary background and the code background) and the **surface** form (a dot, a bar, a node, an underline: 3:1 against
//! the primary and the secondary background). The exports have fixed forms: the **paper** form (the text form against the
//! print palette of ADR-0044, which is also the site's light form) and the site's **dark** form (against Shale's own theme).

use crate::callout::palette::{hex, print_palette, BAR_CONTRAST};
use crate::theme::Palette;
use crate::themes::{lift_all, TEXT_CONTRAST};
use eframe::egui::Color32;

/// The names of the twelve hues, in the order of their indices (PPL-006).
pub const NAMES: [&str; 12] = ["red", "orange", "amber", "lime", "green", "teal", "cyan", "blue", "indigo", "violet", "magenta", "pink"];

/// The hues as they are before a theme lifts them, round the circle of the CIE LCH hue (about 33, 65, 94, 121, 144, 175, 216, 251, 289, 308, 328 and 355 degrees).
/// Their lightness (CIE L* 50 to 82) and chroma (C* 51 to 95) differ from hue to hue: a dark theme whose selection is bright lifts every text form close to white,
/// and only hues that start apart in lightness as well as in hue stay apart there (a test checks the distance in every built-in theme, PPL-006).
const BASE: [[u8; 3]; 12] = [[255, 64, 63], [255, 182, 94], [218, 190, 0], [101, 165, 0], [0, 158, 59], [0, 232, 177], [0, 239, 255], [0, 186, 255], [0, 112, 255], [145, 91, 255], [255, 114, 255], [255, 57, 162]];

/// The unlifted colour of the named hue `index` (0 to 11).
pub fn base(index: usize) -> [u8; 3] {
    BASE[index % BASE.len()]
}

fn color32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn toward(p: &Palette) -> Color32 {
    if p.dark {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// The text form of `base` in the theme `p`: 4.5:1 against the backgrounds that text is drawn on, selected text included (CFG-082).
pub fn text_in(p: &Palette, base: [u8; 3]) -> Color32 {
    lift_all(color32(base), &[p.bg_primary, p.bg_secondary, p.code_bg, p.selection_bg], toward(p), TEXT_CONTRAST)
}

/// The surface form of `base` in the theme `p`: 3:1 against the two backgrounds of the window.
pub fn surface_in(p: &Palette, base: [u8; 3]) -> Color32 {
    lift_all(color32(base), &[p.bg_primary, p.bg_secondary], toward(p), BAR_CONTRAST)
}

/// The paper form of `base`: the text form on white paper, the same in every theme (PDF, TeX, Typst, Word, XWiki, the site's light form).
pub fn paper(base: [u8; 3]) -> [u8; 3] {
    let c = text_in(print_palette(), base);
    [c.r(), c.g(), c.b()]
}

/// The form of `base` for the dark scheme of the site's stylesheet (SITE-086): the text form in Shale's own theme.
pub fn site_dark(base: [u8; 3]) -> [u8; 3] {
    let c = text_in(&Palette::shale(), base);
    [c.r(), c.g(), c.b()]
}

/// `c` as lowercase `#rrggbb`.
pub fn hex_of(c: [u8; 3]) -> String {
    hex(color32(c))
}
