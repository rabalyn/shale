//! The colours of the marks (XWIKI-100): taken from the theme's palette, so they follow the theme, light or dark. The tints are the palette's
//! own status surfaces, which `themes/contrast_tests.rs` checks in every theme (the text on `good_bg`, `warn_bg` and `bad_bg`), and the
//! letter is painted in the colour that is checked on that tint.

use super::marks::Mark;
use crate::theme::Palette;
use eframe::egui::Color32;

/// How a mark is drawn: the tint behind the row, the colour of the letter (also the colour of the name), and the letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// behind the row; none for grey, which is dimmed instead of tinted
    pub tint: Option<Color32>,
    /// the letter and the mark's own text colour
    pub ink: Color32,
    pub letter: &'static str,
    /// the name of the row is dimmed
    pub dim: bool,
}

/// The look of `mark` in `p`.
pub fn look(p: &Palette, mark: Mark) -> Look {
    match mark {
        Mark::Grey => Look { tint: None, ink: p.faint, letter: mark.letter(), dim: true },
        Mark::Outside => Look { tint: None, ink: p.faint, letter: mark.letter(), dim: true },
        Mark::New => Look { tint: Some(p.good_bg), ink: p.good, letter: mark.letter(), dim: false },
        Mark::Changed => Look { tint: Some(p.warn_bg), ink: p.warn, letter: mark.letter(), dim: false },
        Mark::Gone | Mark::Refused => Look { tint: Some(p.bad_bg), ink: p.link_missing, letter: mark.letter(), dim: false },
    }
}
