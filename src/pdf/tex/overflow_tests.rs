//! Text past the edge of the page (TEX-107, #783).

use super::overflow::{glyphs_outside_the_page, outside, text_outside_the_page};

/// A PDF of one page of 200 × 100 points that writes each text at its place (PDF coordinates, `y` up).
pub(super) fn pdf_with_text(texts: &[(&str, f64, f64)]) -> Vec<u8> {
    let content: String = texts.iter().map(|(t, x, y)| format!("BT /F1 12 Tf 1 0 0 1 {x} {y} Tm ({t}) Tj ET\n")).collect();
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    let xref = pdf.len();
    pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for o in offsets {
        pdf.push_str(&format!("{o:010} 00000 n \n"));
    }
    pdf.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
    pdf.into_bytes()
}

// spec: TEX-107
#[test]
fn tex_107_a_point_is_outside_the_page_past_the_tolerance_on_any_side() {
    assert!(!outside(0.0, 0.0, 200.0, 100.0), "the corner");
    assert!(!outside(200.0, 100.0, 200.0, 100.0), "the opposite corner");
    assert!(!outside(-1.0, 101.0, 200.0, 100.0), "within the tolerance");
    assert!(outside(50.0, 150.0, 200.0, 100.0), "below the page");
    assert!(outside(50.0, -30.0, 200.0, 100.0), "above the page");
    assert!(outside(-30.0, 50.0, 200.0, 100.0), "left of the page");
    assert!(outside(230.0, 50.0, 200.0, 100.0), "right of the page");
}

// spec: TEX-107
#[test]
fn tex_107_glyphs_below_the_page_of_a_real_pdf_are_counted_and_those_on_it_are_not() {
    // PDF y is counted up: 50 is on the page, -300 is far below it
    let on = pdf_with_text(&[("on the page", 10.0, 50.0), ("near the edge", 10.0, 12.0)]);
    assert_eq!(glyphs_outside_the_page(&on), Some(0));
    let over = pdf_with_text(&[("on the page", 10.0, 50.0), ("below", 10.0, -300.0), ("right", 500.0, 50.0)]);
    assert_eq!(glyphs_outside_the_page(&over), Some("below".len() + "right".len()));
    // a lone glyph below the page (the page number of a scientific poster) is not the note's text
    let page_number = pdf_with_text(&[("on the page", 10.0, 50.0), ("1", 10.0, -125.0)]);
    assert_eq!(glyphs_outside_the_page(&page_number), Some(0));
    assert_eq!(glyphs_outside_the_page(b"not a pdf"), None);
    assert_eq!(glyphs_outside_the_page(&super::sets::placeholder_logo_pdf()), Some(0), "a page without text");
}

// spec: TEX-107, TEX-094
#[test]
fn tex_107_text_outside_the_page_gets_the_too_long_warning_only_for_a_kind_with_a_page_limit() {
    let said = text_outside_the_page(Some(120), 1).unwrap();
    assert!(said.contains("120 characters") && said.contains("too long for this kind"), "{said}");
    assert_eq!(text_outside_the_page(Some(0), 1), None, "nothing outside");
    assert_eq!(text_outside_the_page(Some(120), 0), None, "a kind without a limit");
    assert_eq!(text_outside_the_page(None, 1), None, "a PDF that cannot be read says nothing");
}
