//! What the book and export properties are and the values they take (EDIT-310, EDIT-314, #1295). The names are the ones the specs of the
//! book and the exports read (BOOK-002 to BOOK-004, BOOK-019, BOOK-020, TEX-033, PDF-032), kept in code once; the values come from the
//! types that read them, so a new style or part is listed with no second table.

use crate::bibliography::format::Style;

/// The properties of a book and of its exports: the folder note (`folder-note`, `order`, `export`), the title page (`title`,
/// `subtitle`, `author`, `date`, `logo`), the thesis (`thesis-part`, `bibliography`, `citation-style`, `language`, `float-numbering`,
/// `table-caption`, `figure-caption`) and the LaTeX template (`latex-template`).
pub(super) const BOOK_KEYS: &[&str] =
    &["order", "folder-note", "export", "thesis-part", "latex-template", "bibliography", "citation-style", "language", "float-numbering", "title", "subtitle", "author", "date", "logo", "table-caption", "figure-caption"];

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
