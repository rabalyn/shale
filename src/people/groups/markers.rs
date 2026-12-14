//! The markers of a group block (PPL-043): plain Markdown with a word and the date of the change. A person's line is found by
//! the person's link whatever the marker, colour or language, so a line keeps only its latest state.

/// What happened to a person in a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Removed,
    Added,
    Changed,
}

/// The background of an added person (green).
pub const GREEN: &str = "#c6efce";
/// The background of a changed person (yellow).
pub const YELLOW: &str = "#ffeb9c";

/// The three words of the markers, in the language of the window (they are messages of `i18n/`; a thread without the window's language
/// gets them from here, so the words are taken on the window's thread and handed over).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    pub removed: String,
    pub added: String,
    pub changed: String,
}

impl Words {
    /// The words in this thread's language.
    pub fn current() -> Words {
        Words { removed: crate::i18n::tr("group-marker-removed"), added: crate::i18n::tr("group-marker-added"), changed: crate::i18n::tr("group-marker-changed") }
    }

    fn of(&self, mark: Mark) -> &str {
        match mark {
            Mark::Removed => &self.removed,
            Mark::Added => &self.added,
            Mark::Changed => &self.changed,
        }
    }
}

/// What follows `> - ` for a person marked `mark` on `date` (`2026-12-14`): `link` is the person's link as the line has it.
pub fn content(mark: Mark, link: &str, date: &str, words: &Words) -> String {
    let word = words.of(mark);
    match mark {
        Mark::Removed => format!("~~{link}~~ ({word} {date})"),
        Mark::Added => format!("<mark style=\"background: {GREEN};\">{link} ({word} {date})</mark>"),
        Mark::Changed => format!("<mark style=\"background: {YELLOW};\">{link} ({word} {date})</mark>"),
    }
}
