//! How big an embed is drawn (EDIT-052, MEDIA-012, PDF-005): one rule for the editor and the PDF
//! export, so a picture made smaller in the note, or the player of a sound, is as big in the PDF
//! in proportion to the text. The editor asks for a place `max_w` wide (its text column); the
//! export asks for the column the editor had (`ExportOptions::column`) and scales the result to
//! its own text width (`to_page`).

use eframe::egui::{Pos2, Rect, Vec2};

/// The text column the export assumes when no editor has shown the note (nothing recorded):
/// sizes are worked out for it and then scaled by the PDF's text width over it.
pub const DEFAULT_COLUMN: f32 = 720.0;
/// The tallest a picture or drawing is shown without a width in the link.
const PICTURE_MAX_H: f32 = 420.0;
/// The tallest the first page of an embedded PDF is shown.
const PDF_PAGE_MAX_H: f32 = 520.0;

/// `natural` scaled down (never up) to fit `max_w` × `max_h`.
pub fn fit(natural: Vec2, max_w: f32, max_h: f32) -> Vec2 {
    let k = (max_w / natural.x).min(max_h / natural.y).min(1.0);
    natural * k
}

/// A picture: the width its link asks for (up to the place), else fitted into the place and 420 points of height.
pub fn picture(natural: Vec2, asked: Option<f32>, max_w: f32) -> Vec2 {
    match asked {
        Some(a) => natural * (a.min(max_w) / natural.x),
        None => fit(natural, max_w, PICTURE_MAX_H),
    }
}

/// A picture whose link asks for a width and a height (`![[pic.png|300x200]]`): exactly that, as
/// Obsidian draws it, made smaller in proportion when it is wider than the place (EDIT-165).
/// With no height it is [`picture`].
pub fn picture_asked(natural: Vec2, width: Option<f32>, height: Option<f32>, max_w: f32) -> Vec2 {
    match (width, height) {
        (Some(w), Some(h)) => Vec2::new(w, h) * (max_w / w).min(1.0),
        _ => picture(natural, width, max_w),
    }
}

/// How high a sized picture may be and still stand inside its line, in lines (EDIT-191): a picture
/// that the link gives a size (`![[icon.png|18]]`) and that is no higher than this is an icon of
/// the text; a higher one is a picture that happens to stand beside text. 1.5, so that every
/// picture the web clipper sizes (32 px at most, CLIP-083) is drawn in the line.
pub const INLINE_MAX_LINES: f32 = 1.5;

/// The size of a picture that stands inside its line at the size of its link (EDIT-191): the
/// width the link asks for (`|18`, `|alt|18`, `|18x18`) and the height that follows from it or
/// that the link asks for, when it is no higher than [`INLINE_MAX_LINES`] of `line`; `None`
/// for a picture with no width in its link and for one that is higher. The caller has seen that
/// text stands around the embed on its line (`reader::embed_is_in_a_line`).
pub fn inline_size(natural: Vec2, width: Option<f32>, height: Option<f32>, line: f32) -> Option<Vec2> {
    let width = width?;
    if natural.x <= 0.0 || natural.y <= 0.0 {
        return None;
    }
    let size = picture_asked(natural, Some(width), height, f32::INFINITY);
    (size.y <= line * INLINE_MAX_LINES + 0.01).then_some(size)
}

/// The text size of the editor that the sizes in links are meant for (15 points, the default):
/// the exports draw `|18` as high in proportion to their text as the editor does at this size.
pub const EDITOR_TEXT: f32 = 15.0;

/// The size of an inline picture in an export (PDF-030, TEX-031) whose body text is `text`
/// points and whose line here is `line` points high: the size of the link scaled with the text
/// (`text` over [`EDITOR_TEXT`]), when it is small for this line (EDIT-191); `None` for a
/// picture that is no icon of the text. With `text` = [`EDITOR_TEXT`] and `line` = 1.5 times
/// that, the size is the editor's, in points of the editor.
pub fn inline_size_in_export(natural: Vec2, width: Option<f32>, height: Option<f32>, line: f32, text: f32) -> Option<Vec2> {
    let k = text / EDITOR_TEXT;
    inline_size(natural, width, height, line / k).map(|size| size * k)
}

/// How much taller than a line `line` points high the row of a picture of `size` inside it is
/// (EDIT-191): none for a picture up to the line's height, else the difference, so that the
/// row holds the picture and the next row does not run into it.
pub fn inline_row_extra(size: Vec2, line: f32) -> f32 {
    (size.y - line).max(0.0).ceil()
}

/// Where a picture of `size` inside a line `line` points high is drawn: its left at `at.x`, its
/// bottom [`PICTURE_DROP`](crate::reader::PICTURE_DROP) of the line below the baseline `at.y`
/// (EDIT-114, EDIT-191), so it sits like a letter.
pub fn inline_rect(at: Pos2, line: f32, size: Vec2) -> Rect {
    Rect::from_min_size(Pos2::new(at.x, at.y + line * crate::reader::PICTURE_DROP - size.y), size)
}

/// A drawing, from the size of its bounds (with the margin) in the scene.
pub fn drawing(bounds: Vec2, max_w: f32) -> Vec2 {
    fit(bounds.max(Vec2::splat(40.0)), max_w, PICTURE_MAX_H)
}

/// A page of an embedded PDF, from its size as rendered for the editor.
pub fn pdf_page(natural: Vec2, max_w: f32) -> Vec2 {
    pdf_page_asked(natural, max_w, None)
}

/// [`pdf_page`] with the height the link asks for (`#height=400`) instead of the usual 520 points (PDF-045).
pub fn pdf_page_asked(natural: Vec2, max_w: f32, height: Option<f32>) -> Vec2 {
    fit(natural, max_w, height.unwrap_or(PDF_PAGE_MAX_H))
}

/// The card of a file that is not downloaded yet (SYNC-020).
pub fn not_downloaded(max_w: f32) -> Vec2 {
    Vec2::new(max_w.min(520.0), 28.0)
}

/// An editor size as it is in the PDF: in proportion to the text width (`page_w` over the
/// editor's text `column`), but never wider than the text or taller than `max_h`.
pub fn to_page(size: Vec2, column: f32, page_w: f32, max_h: f32) -> Vec2 {
    let scaled = size * (page_w / column);
    scaled * (page_w / scaled.x).min(max_h / scaled.y).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: PDF-005, EDIT-165, PDF-045
    #[test]
    fn sizes_follow_the_rule_of_the_editor() {
        let big = Vec2::new(1600.0, 800.0);
        assert_eq!(picture(big, None, 700.0), Vec2::new(700.0, 350.0), "fits the place");
        assert_eq!(picture(Vec2::new(100.0, 50.0), None, 700.0), Vec2::new(100.0, 50.0), "never bigger than itself");
        assert_eq!(picture(Vec2::new(500.0, 1000.0), None, 700.0), Vec2::new(210.0, 420.0), "and at most 420 high");
        assert_eq!(picture(big, Some(300.0), 700.0), Vec2::new(300.0, 150.0), "the width of the link");
        assert_eq!(picture(big, Some(900.0), 700.0).x, 700.0, "up to the place");
        assert_eq!(drawing(Vec2::new(10.0, 10.0), 700.0), Vec2::splat(40.0));
        assert_eq!(pdf_page(Vec2::new(450.0, 900.0), 700.0), Vec2::new(260.0, 520.0));
        assert_eq!(picture_asked(big, Some(300.0), Some(100.0), 700.0), Vec2::new(300.0, 100.0), "both, as asked");
        assert_eq!(picture_asked(big, Some(1400.0), Some(400.0), 700.0), Vec2::new(700.0, 200.0), "in proportion when wider than the place");
        assert_eq!(picture_asked(big, Some(300.0), None, 700.0), Vec2::new(300.0, 150.0));
        assert_eq!(pdf_page_asked(Vec2::new(450.0, 900.0), 700.0, Some(300.0)), Vec2::new(150.0, 300.0));
        assert_eq!(not_downloaded(900.0), Vec2::new(520.0, 28.0));
    }

    // spec: EDIT-191
    #[test]
    fn a_picture_with_a_small_size_stands_in_its_line_and_every_other_is_a_block() {
        let icon = Vec2::new(64.0, 64.0);
        let line = 24.0;
        assert_eq!(INLINE_MAX_LINES, 1.5, "a picture the clipper sizes (32 px at most, CLIP-083) is small at 15 pt text");
        assert_eq!(inline_size(icon, Some(18.0), None, line), Some(Vec2::splat(18.0)), "|18: the width, the height follows");
        assert_eq!(inline_size(icon, Some(18.0), Some(18.0), line), Some(Vec2::splat(18.0)), "|18x18");
        assert_eq!(inline_size(icon, Some(36.0), None, line), Some(Vec2::splat(36.0)), "1.5 lines high is still small");
        assert_eq!(inline_size(icon, Some(37.0), None, line), None, "higher than that is not");
        assert_eq!(inline_size(icon, None, None, line), None, "no size in the link: no icon");
        assert_eq!(inline_size(Vec2::new(100.0, 40.0), Some(100.0), None, line), None, "100 wide and 40 high is no icon");
        assert_eq!(inline_row_extra(Vec2::splat(18.0), line), 0.0, "an icon in the line's height needs no room");
        assert_eq!(inline_row_extra(Vec2::splat(32.0), line), 8.0, "a taller one makes its row as tall as itself");
        assert_eq!(inline_size(Vec2::new(100.0, 10.0), Some(100.0), None, line), Some(Vec2::new(100.0, 10.0)), "a wide, flat picture of a small height is");
        assert_eq!(inline_size(icon, Some(40.0), Some(20.0), line), Some(Vec2::new(40.0, 20.0)), "the height of the link counts");
        assert_eq!(inline_size(Vec2::ZERO, Some(10.0), None, line), None, "no picture, no size");
    }

    // spec: PDF-030, TEX-031, EDIT-191
    #[test]
    fn an_export_scales_the_size_of_the_link_with_its_text() {
        let icon = Vec2::new(64.0, 64.0);
        let editor_line = EDITOR_TEXT * 1.5;
        assert_eq!(inline_size_in_export(icon, Some(18.0), None, editor_line, EDITOR_TEXT), Some(Vec2::splat(18.0)), "the editor's own text: the size of the link");
        assert_eq!(inline_size_in_export(icon, Some(18.0), None, 16.0, 10.0), Some(Vec2::splat(12.0)), "10-point text: two thirds of it");
        assert_eq!(inline_size_in_export(icon, Some(36.0), None, 16.0, 10.0), Some(Vec2::splat(24.0)), "1.5 lines (24 points of a 16-point line) is still small");
        assert_eq!(inline_size_in_export(icon, Some(37.0), None, 16.0, 10.0), None, "higher is not");
        assert_eq!(inline_size_in_export(icon, None, None, 16.0, 10.0), None, "no size, no icon");
    }

    // spec: PDF-005
    #[test]
    fn the_page_gets_the_same_share_of_the_text_width() {
        // half of the column in the editor is half of the text in the PDF, on any page
        let half = Vec2::new(DEFAULT_COLUMN / 2.0, DEFAULT_COLUMN / 4.0);
        for page_w in [400.0, 483.0, 700.0] {
            let s = to_page(half, DEFAULT_COLUMN, page_w, 10_000.0);
            assert!((s.x / page_w - 0.5).abs() < 1e-4 && (s.y / s.x - 0.5).abs() < 1e-4, "{page_w}: {s:?}");
        }
        assert_eq!(to_page(Vec2::new(DEFAULT_COLUMN * 2.0, DEFAULT_COLUMN), DEFAULT_COLUMN, 400.0, 10_000.0), Vec2::new(400.0, 200.0), "never wider than the text");
        assert_eq!(to_page(Vec2::new(DEFAULT_COLUMN, DEFAULT_COLUMN), DEFAULT_COLUMN, 400.0, 100.0), Vec2::new(100.0, 100.0), "nor taller than the page area");
        // a column of 500 in the editor: 250 points are half of it
        assert_eq!(to_page(Vec2::new(250.0, 125.0), 500.0, 400.0, 10_000.0), Vec2::new(200.0, 100.0));
    }
}
