//! What a feature says about a property of a note it reads (EDIT-485): its name, a short description, what its value is and
//! the kinds of note it belongs to. Each feature declares its own `PROPERTIES` next to the code that reads them; the shell
//! puts them together (`app::property_table`) and hands them to the lists of completions, which know no feature (ADR-0090).
//! `tests/property_keys.rs` fails when a property is read and not declared.

/// What the value of a property is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// any text: the values other notes have are offered
    Text,
    /// one person of the address books
    Person,
    /// a list of persons of the address books
    People,
    /// a note
    Note,
    /// a date
    Date,
    /// `true` or `false`
    Flag,
}

/// A text of the interface, asked for when it is shown: a call with a literal key, which the key lint reads (LANG-002).
pub type Text = fn() -> String;

/// One property.
#[derive(Clone, Copy, Debug)]
pub struct Property {
    pub key: &'static str,
    /// its short description
    pub about: Text,
    pub holds: Holds,
    /// the kinds of note it belongs to: the `type:` values, `book` for a note of a book
    pub fits: &'static [&'static str],
    /// the words the readers know for it, each with its meaning where one is to be said
    pub words: &'static [(&'static str, Option<Text>)],
    /// contact details: a value is offered only in a note that holds it already
    pub private: bool,
    /// another spelling of a property that is listed: it is known, never offered
    pub hidden: bool,
}

impl Property {
    pub const fn new(key: &'static str, about: Text) -> Property {
        Property { key, about, holds: Holds::Text, fits: &[], words: &[], private: false, hidden: false }
    }

    pub const fn holds(mut self, holds: Holds) -> Property {
        self.holds = holds;
        self
    }

    pub const fn fits(mut self, fits: &'static [&'static str]) -> Property {
        self.fits = fits;
        self
    }

    pub const fn words(mut self, words: &'static [(&'static str, Option<Text>)]) -> Property {
        self.words = words;
        self
    }

    pub const fn private(mut self) -> Property {
        self.private = true;
        self
    }

    pub const fn hidden(mut self) -> Property {
        self.hidden = true;
        self
    }
}
