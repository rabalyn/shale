//! The values the book and export properties take (EDIT-314, #1295, BOOK-002 to BOOK-004, BOOK-019, BOOK-020, TEX-033, PDF-032): they
//! come from the types that read them, so a new style or part is listed with no second table.

use crate::bibliography::format::Style;

/// The values of `language` that Shale reads as a language of its own (`thesis::Lang`).
pub(super) const LANGUAGES: &[&str] = &["en", "de"];
/// The values of `float-numbering` (BOOK-020).
pub(super) const FLOAT_NUMBERING: &[&str] = &["chapter", "continuous"];
/// The values of `table-caption` and `figure-caption` (TEX-045).
pub(super) const CAPTION_AT: &[&str] = &["above", "below"];
/// The values of `export` and `folder-note` (BOOK-001, BOOK-002).
pub(super) const FLAG: &[&str] = &["true", "false"];

/// The values a property takes from a fixed list; none for a property whose value is free (or comes from the vault).
pub(super) fn fixed_values(key: &str) -> Option<Vec<String>> {
    let words: Vec<&str> = match key {
        "citation-style" => Style::ALL.iter().map(|s| s.name()).collect(),
        "thesis-part" => crate::markdown::labels::Part::NAMES.to_vec(),
        "language" => LANGUAGES.to_vec(),
        "float-numbering" => FLOAT_NUMBERING.to_vec(),
        "table-caption" | "figure-caption" => CAPTION_AT.to_vec(),
        "export" | "folder-note" => FLAG.to_vec(),
        _ => return None,
    };
    Some(words.into_iter().map(str::to_string).collect())
}
