//! How well a note fits a kind of a template set (TEX-063, TEX-064, TEX-070, #707): a pure function
//! of the note's text and a kind, with no window in it. The export dialog marks its list of kinds
//! with it, and the catalogue test ground (`catalogue_env_tests.rs`) writes its matrix.

use super::sets::{KindManifest, Mapping, SetSettings};

/// Whether a front matter value is still a placeholder (TEX-090): text in angle brackets as a
/// starter writes it (`<Title>`, `<Titel der Arbeit>`), with no bracket inside. A person has not
/// filled it in; it counts as missing, though it is exported as it stands.
pub(super) fn is_placeholder(value: &str) -> bool {
    let t = value.trim();
    t.len() > 2 && t.starts_with('<') && t.ends_with('>') && !t[1..t.len() - 1].contains(['<', '>'])
}

/// What a note is to a kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fit {
    /// Its `latex-template` names this set and kind, and nothing it needs is missing.
    MadeFor,
    /// It names no template, every required field has a value and the headings suit the mapping.
    Fits,
    /// Its `latex-template` names another set or kind (`<set>/<kind>`); it can still be exported
    /// with this kind, since nothing it needs is missing.
    MadeForOther(String),
    /// What is missing: the keys of the fields, or the headings the mapping needs.
    Missing(String),
    /// The note has more words than a kind of one or a few pages holds (TEX-093): the words of the
    /// note and the words the kind holds.
    TooLong(usize, usize),
}

impl Fit {
    /// The mark before the kind's name in the dialog's list (TEX-064): a star for made for, a check
    /// for fits, a hollow circle for made for another kind, a warning for what is missing.
    pub(super) fn mark(&self) -> &'static str {
        match self {
            Fit::MadeFor => "\u{2605}",
            Fit::Fits => "\u{2713}",
            Fit::MadeForOther(_) => "\u{25cb}",
            Fit::Missing(_) | Fit::TooLong(..) => "\u{26a0}",
        }
    }

    /// What the mark says, for the hover text of the list (TEX-064).
    pub(super) fn hover(&self) -> String {
        match self {
            Fit::MadeFor => "The note was made for this kind".into(),
            Fit::Fits => "The note has what this kind needs".into(),
            Fit::MadeForOther(name) => format!("The note was made for {name}; it can still be exported with this kind"),
            Fit::Missing(what) => format!("The note is missing: {what}"),
            Fit::TooLong(..) => self.too_long().unwrap_or_default(),
        }
    }

    /// The sentence for a note that is too long for its kind (TEX-093), shown in the dialog.
    pub(super) fn too_long(&self) -> Option<String> {
        match self {
            Fit::TooLong(words, max) => Some(format!("The note has {words} words, too long for this kind, which holds about {max}: the rest is cut off or the export fails. Use a shorter note, or a kind of several pages.")),
            _ => None,
        }
    }

    /// The word of a cell of the fit matrix of the catalogue test ground (TEX-063).
    #[cfg(test)]
    pub(super) fn text(&self) -> String {
        match self {
            Fit::MadeFor => "made-for".into(),
            Fit::Fits => "fits".into(),
            Fit::MadeForOther(name) => format!("made for {name}"),
            Fit::Missing(what) => format!("missing: {what}"),
            Fit::TooLong(words, max) => format!("too long: {words} words, at most {max}"),
        }
    }
}

/// The words of a note's body: the front matter is not counted.
fn words(text: &str) -> usize {
    text.lines().skip(crate::markdown::front_matter_lines(text)).map(|l| l.split_whitespace().count()).sum()
}

/// The headings of a note's body (the front matter and fenced code are skipped): level and text.
fn headings(text: &str) -> Vec<(usize, String)> {
    let skip = crate::markdown::front_matter_lines(text);
    let mut fence: Option<crate::markdown::FenceMark> = None;
    let mut found = vec![];
    for line in text.lines().skip(skip) {
        let t = line.trim_start();
        if let Some(mark) = fence {
            if mark.closes(line) {
                fence = None;
            }
        } else if let Some(mark) = crate::markdown::FenceMark::open(line) {
            fence = Some(mark);
        } else {
            let hashes = t.chars().take_while(|&c| c == '#').count();
            if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
                found.push((hashes, t[hashes..].trim().to_string()));
            }
        }
    }
    found
}

/// The fit of the note `text` to the kind `kind_id` of the set `set_id`. A required field has a value
/// when the front matter gives one (a placeholder does not, TEX-090), the field has a default, or the
/// set's settings fill it (`author`, `department`). The headings must have the shape the mapping expects
/// (TEX-070): a book needs a `#` chapter besides a first `#` that only repeats the title, so a slides
/// note (a title `#` over `##` frames) is not a book.
#[cfg(test)]
pub(super) fn fit(text: &str, set_id: &str, kind_id: &str, kind: &KindManifest, settings: &SetSettings) -> Fit {
    fit_in_book(text, &[], set_id, kind_id, kind, settings)
}

/// [`fit`] for a chapter of a book exported on its own (BOOK-031): a property the chapter has no value for
/// is the book note's (`book_props`), as the dialog's fields start.
pub(super) fn fit_in_book(text: &str, book_props: &[(String, Vec<String>)], set_id: &str, kind_id: &str, kind: &KindManifest, settings: &SetSettings) -> Fit {
    let own = crate::markdown::front_matter_values(text);
    let has_value = |k: &str| own.iter().any(|(key, v)| key == k && v.iter().any(|x| !x.trim().is_empty()));
    let mut props = own.clone();
    props.extend(book_props.iter().filter(|(k, _)| !has_value(k)).cloned());
    let mut missing: Vec<String> = kind
        .fields
        .iter()
        .filter(|f| f.required && f.default.is_empty())
        .filter(|f| !props.iter().any(|(k, v)| *k == f.key.to_lowercase() && v.iter().any(|x| !x.trim().is_empty() && !is_placeholder(x))))
        .filter(|f| !(f.key == "author" && !settings.author.is_empty()) && !(f.key == "department" && !settings.department.is_empty()))
        .map(|f| f.key.clone())
        .collect();
    let headings = headings(text);
    let levels: Vec<usize> = headings.iter().map(|(l, _)| *l).collect();
    // the first heading, when it only says the title again, is no chapter: the writer leaves it out (PDF-008)
    let title = own.iter().find(|(k, _)| k == "title").and_then(|(_, v)| v.first()).map(|t| crate::markdown::heading_plain(t).to_lowercase());
    let title_heading = headings.first().is_some_and(|(l, h)| *l == 1 && title.as_deref() == Some(crate::markdown::heading_plain(h).to_lowercase().as_str()));
    let chapters = levels.iter().filter(|&&l| l == 1).count() - usize::from(title_heading);
    match kind.mapping {
        Mapping::Book if chapters == 0 => missing.push("# chapter headings".into()),
        Mapping::Beamer if !levels.contains(&2) && (levels.is_empty() || levels.iter().any(|&l| l != 1)) => missing.push("## frame headings".into()),
        _ => {}
    }
    if !missing.is_empty() {
        return Fit::Missing(missing.join(", "));
    }
    let words = words(text);
    if kind.max_words > 0 && words > kind.max_words {
        return Fit::TooLong(words, kind.max_words);
    }
    match super::dialog::note_choice(&props) {
        Some((s, k)) if s == set_id && k == kind_id => Fit::MadeFor,
        Some((s, k)) => Fit::MadeForOther(format!("{s}/{k}")),
        None => Fit::Fits,
    }
}
