//! Callouts (EDIT-158, ADR-0044): a quote whose first line is `> [!type] Title`, Obsidian's
//! syntax. This module is the head of such a line, which the carousel (EDIT-142) reads too, and
//! the list of types with their aliases; the model of a whole callout with its body and nesting
//! is [`model`], the colours of the types [`palette`] (CFG-085) and their icons [`icons`] (EDIT-161).
//!
//! The reading view draws a callout with [`view`] (EDIT-159); the editor (EDIT-160) folds with [`editor`] and
//! draws in `editor/callout_ui.rs`. The exports
//! (PDF-044, TEX-068, SITE-086, DOCX-021) come with the next phases of #730.

pub mod attendees;
#[cfg(test)]
mod attendees_tests;
pub mod custom;
#[cfg(test)]
mod custom_tests;
pub mod editor;
#[cfg(test)]
mod editor_tests;
pub mod export;
#[cfg(test)]
mod fold_tests;
pub mod icons;
pub mod model;
pub mod palette;
pub mod quote_enter;
#[cfg(test)]
mod quote_enter_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;
pub mod view;

/// The type of a callout. `Carousel` is the special one of EDIT-142, `Attendees` the one of EDIT-467; an unknown word is `Note`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Note,
    Abstract,
    Info,
    Todo,
    Tip,
    Success,
    Question,
    Warning,
    Failure,
    Danger,
    Bug,
    Example,
    Quote,
    Carousel,
    /// the attendee list ([`attendees`]): ticks say who is present
    Attendees,
    /// `[!group]`, the block of a contact group's people (PPL-042), drawn as the attendee list is; no type of the pickers, and a
    /// type `group` of the vault wins (EDIT-483)
    Group,
    /// a type of the vault's table (EDIT-162): the index in the list of `custom`
    Custom(u8),
}

/// The fold mark after the marker: `[!type]-` starts folded, `[!type]+` starts open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Closed,
    Open,
}

/// The words of every type, lower case: the name first, then the aliases (EDIT-158).
pub const WORDS: &[(Kind, &[&str])] = &[
    (Kind::Note, &["note"]),
    (Kind::Abstract, &["abstract", "summary", "tldr"]),
    (Kind::Info, &["info"]),
    (Kind::Todo, &["todo"]),
    (Kind::Tip, &["tip", "hint", "important"]),
    (Kind::Success, &["success", "check", "done"]),
    (Kind::Question, &["question", "help", "faq"]),
    (Kind::Warning, &["warning", "caution", "attention"]),
    (Kind::Failure, &["failure", "fail", "missing"]),
    (Kind::Danger, &["danger", "error"]),
    (Kind::Bug, &["bug"]),
    (Kind::Example, &["example"]),
    (Kind::Quote, &["quote", "cite"]),
    (Kind::Carousel, &["carousel"]),
    (Kind::Attendees, &[attendees::WORD]),
];

impl Kind {
    /// Whether `word` (lower case) is a word of a type Shale has of its own.
    fn built_in_word(word: &str) -> bool {
        WORDS.iter().flat_map(|(_, words)| words.iter()).chain(ARTICLE_WORDS.iter().map(|(_, w)| w)).any(|w| w.eq_ignore_ascii_case(word))
    }

    /// The type a word (the `info` of `[!Info]`) names, in any case; a built-in word first, then the vault's custom types (EDIT-162); an unknown word is `Note`.
    pub fn from_word(word: &str) -> Kind {
        WORDS.iter().find(|(_, words)| words.iter().any(|w| w.eq_ignore_ascii_case(word))).map_or_else(
            || attendees::is_word(word).then_some(Kind::Attendees).or_else(|| custom::from_word(word)).or_else(|| ARTICLE_WORDS.iter().find(|(_, w)| w.eq_ignore_ascii_case(word)).map(|(k, _)| *k)).unwrap_or(Kind::Note),
            |(k, _)| *k,
        )
    }
}

/// The words that come after the vault's custom types: that of a group block (EDIT-483) and the four kinds of a Zammad article (ZAM-134). The vault's custom types come first, so a vault can give
/// these words its own colour and icon (EDIT-162).
const ARTICLE_WORDS: &[(Kind, &str)] = &[(Kind::Group, "group"), (Kind::Info, "zammad-in"), (Kind::Success, "zammad-out"), (Kind::Warning, "zammad-internal"), (Kind::Quote, "zammad-system")];

/// The head of a callout from the text of a quote line after its `>` marks (`[!info]- A title`):
/// the type, the fold mark and the title (empty for none). `None` for a line that is no head: no
/// `[!`, a type word that is empty or holds a blank, or no `]`.
pub fn parse_head(content: &str) -> Option<(Kind, Option<Fold>, &str)> {
    let (word, rest) = content.strip_prefix("[!")?.split_once(']')?;
    if word.is_empty() || word.contains(char::is_whitespace) {
        return None;
    }
    let (fold, rest) = match rest.chars().next() {
        Some('-') => (Some(Fold::Closed), &rest[1..]),
        Some('+') => (Some(Fold::Open), &rest[1..]),
        _ => (None, rest),
    };
    Some((Kind::from_word(word), fold, rest.trim()))
}
