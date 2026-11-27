//! How well a note fits a kind of a template set (TEX-063, #707): a pure function of the note's text
//! and a kind, with no window in it, so the export dialog can use it for the list of kinds. Today the
//! catalogue test ground (`catalogue_env_tests.rs`) is its only caller, and so the module is built
//! for tests only (a function nothing calls would be dead code).

use super::sets::{KindManifest, Mapping, SetSettings};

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
}

impl Fit {
    /// The word of a cell of the fit matrix and of the dialog's list.
    pub(super) fn text(&self) -> String {
        match self {
            Fit::MadeFor => "made-for".into(),
            Fit::Fits => "fits".into(),
            Fit::MadeForOther(name) => format!("made for {name}"),
            Fit::Missing(what) => format!("missing: {what}"),
        }
    }
}

/// The levels of the headings of a note's body (the front matter and fenced code are skipped).
fn heading_levels(text: &str) -> Vec<usize> {
    let skip = crate::markdown::front_matter_lines(text);
    let mut fence: Option<crate::markdown::FenceMark> = None;
    let mut levels = vec![];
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
                levels.push(hashes);
            }
        }
    }
    levels
}

/// The fit of the note `text` to the kind `kind_id` of the set `set_id`. A required field has a value
/// when the front matter gives one (a placeholder counts), the field has a default, or the set's
/// settings fill it (`author`, `department`).
pub(super) fn fit(text: &str, set_id: &str, kind_id: &str, kind: &KindManifest, settings: &SetSettings) -> Fit {
    let props = crate::markdown::front_matter_values(text);
    let mut missing: Vec<String> = kind
        .fields
        .iter()
        .filter(|f| f.required && f.default.is_empty())
        .filter(|f| !props.iter().any(|(k, v)| *k == f.key.to_lowercase() && v.iter().any(|x| !x.trim().is_empty())))
        .filter(|f| !(f.key == "author" && !settings.author.is_empty()) && !(f.key == "department" && !settings.department.is_empty()))
        .map(|f| f.key.clone())
        .collect();
    let levels = heading_levels(text);
    match kind.mapping {
        Mapping::Book if !levels.contains(&1) => missing.push("# chapter headings".into()),
        Mapping::Beamer if !levels.contains(&2) && (levels.is_empty() || levels.iter().any(|&l| l != 1)) => missing.push("## frame headings".into()),
        _ => {}
    }
    if !missing.is_empty() {
        return Fit::Missing(missing.join(", "));
    }
    match super::dialog::note_choice(&props) {
        Some((s, k)) if s == set_id && k == kind_id => Fit::MadeFor,
        Some((s, k)) => Fit::MadeForOther(format!("{s}/{k}")),
        None => Fit::Fits,
    }
}
