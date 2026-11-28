//! Quote levels (ZAM-020, ZAM-021; ADR-0054): a `>` line is at the level of its quote marks (`>` is
//! level 1, `> >` and `>>` are level 2), and every level has its own bar: a colour of the theme that
//! reads on the background, and a width. Pure functions; the reading view (`reader.rs`) and the
//! editor's preview (`editor/quote_ui.rs`) draw with them, `fold.rs` finds the blocks of a level.

use crate::callout::palette::BAR_CONTRAST;
use crate::theme::Palette;
use crate::themes::lift_all;
use eframe::egui::Color32;

/// After this many levels the colours (and widths) repeat.
pub const CYCLE: usize = 6;

/// How many levels are drawn with a bar: a deeper quote has the bars of its first levels, so the text is not pushed off the page.
pub const MAX_DRAWN: usize = 2 * CYCLE;

/// The width of the bar of `level` (from 1): thick and thin by turns, so the levels also differ for
/// a reader who does not tell the colours apart.
pub fn bar_width(level: usize) -> f32 {
    const WIDTHS: [f32; CYCLE] = [3.0, 1.5, 3.0, 1.5, 3.0, 1.5];
    WIDTHS[(level.max(1) - 1) % CYCLE]
}

/// The colour of the bar of `level` (from 1) in the theme `p`: six hues of the palette, in an order that keeps
/// neighbouring levels apart in every built-in theme (ZAM-021), each moved
/// towards the text colour until it reads on both backgrounds of the window.
pub fn bar_colour(p: &Palette, level: usize) -> Color32 {
    let hues = [p.accent, p.warn, p.link, p.syntax_number, p.syntax_keyword, p.syntax_operator];
    let toward = if p.dark { Color32::WHITE } else { Color32::BLACK };
    lift_all(hues[(level.max(1) - 1) % CYCLE], &[p.bg_primary, p.bg_secondary], toward, BAR_CONTRAST)
}

/// The level of a quote line and the byte where its text starts: blanks are allowed between the
/// marks, and the last mark takes one blank with it. A line without a mark is level 0.
pub fn split_marks(line: &str) -> (usize, usize) {
    let mut at = line.len() - line.trim_start().len();
    let mut level = 0;
    while line[at..].starts_with('>') {
        level += 1;
        at += 1;
        let blanks = line[at..].len() - line[at..].trim_start_matches([' ', '\t']).len();
        if line[at + blanks..].starts_with('>') {
            at += blanks;
        } else {
            at += usize::from(blanks > 0);
            break;
        }
    }
    (level, at)
}

/// The level of every line of `lines`: 0 for no quote. A line with marks and no text (`> >`) is at the
/// level of its marks, as in CommonMark: a `>` between two lines of the second level ends the inner quote.
pub fn levels(lines: &[&str]) -> Vec<usize> {
    lines.iter().map(|l| split_marks(l).0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::{contrast, Themes};

    // spec: ZAM-020
    #[test]
    fn zam_020_the_level_is_the_number_of_quote_marks_with_or_without_blanks() {
        assert_eq!(split_marks("> a"), (1, 2));
        assert_eq!(split_marks(">a"), (1, 1));
        assert_eq!(split_marks("> > a"), (2, 4));
        assert_eq!(split_marks(">> a"), (2, 3));
        assert_eq!(split_marks("  > >  > a"), (3, 9));
        assert_eq!(split_marks(">"), (1, 1));
        assert_eq!(split_marks("a > b"), (0, 0));
        assert_eq!(split_marks(""), (0, 0));
    }

    // spec: ZAM-020
    #[test]
    fn zam_020_the_colours_and_widths_repeat_after_six_levels() {
        let p = crate::theme::palette();
        for l in 1..=CYCLE {
            assert_eq!(bar_colour(&p, l), bar_colour(&p, l + CYCLE));
            assert_eq!(bar_width(l), bar_width(l + CYCLE));
        }
        assert_ne!(bar_width(1), bar_width(2), "the width differs from level to level too");
    }

    fn distance(a: Color32, b: Color32) -> f32 {
        let d = |x: u8, y: u8| (f32::from(x) - f32::from(y)).powi(2);
        (d(a.r(), b.r()) + d(a.g(), b.g()) + d(a.b(), b.b())).sqrt()
    }

    /// The problems of the level colours in one theme: one that does not read on a background, or one
    /// too close to the next level (the last of a cycle to the first of the next as well).
    fn problems(p: &Palette) -> Vec<String> {
        let mut bad = Vec::new();
        for l in 1..=CYCLE {
            let c = bar_colour(p, l);
            for (name, bg) in [("bg_primary", p.bg_primary), ("bg_secondary", p.bg_secondary)] {
                if contrast(c, bg) < BAR_CONTRAST {
                    bad.push(format!("level {l} on {name}: {:.2} < {BAR_CONTRAST}", contrast(c, bg)));
                }
            }
            let next = bar_colour(p, l + 1);
            if distance(c, next) < MIN_DISTANCE {
                bad.push(format!("level {l} and {}: distance {:.0} < {MIN_DISTANCE}", l + 1, distance(c, next)));
            }
        }
        bad
    }

    /// How far (in RGB) two neighbouring levels are at least.
    const MIN_DISTANCE: f32 = 50.0;

    // spec: ZAM-021
    #[test]
    fn zam_021_every_level_colour_reads_in_every_builtin_theme_light_and_dark_and_differs_from_its_neighbour() {
        let themes = Themes::load(None).list;
        assert!(themes.len() >= 9);
        assert!(themes.iter().any(|t| t.palette.dark) && themes.iter().any(|t| !t.palette.dark), "light and dark themes");
        let all: Vec<String> = themes.iter().flat_map(|t| problems(&t.palette).into_iter().map(|f| format!("{}: {f}", t.name)).collect::<Vec<_>>()).collect();
        assert!(all.is_empty(), "{}", all.join("\n"));
    }

    // spec: ZAM-021
    #[test]
    fn zam_021_the_check_finds_a_level_that_is_too_close_to_the_background_or_to_its_neighbour() {
        let mut p = crate::theme::Palette::shale();
        p.warn = p.accent;
        assert!(problems(&p).iter().any(|f| f.contains("level 1 and 2")), "the same hue twice");
    }
}
