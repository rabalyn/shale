//! Texts for the person (#1230, ADR-0092, EXT-577 to EXT-582): an add-on sends a key of its own language files with values, a word of [`common`] or content from outside,
//! and Shale makes the sentence in the person's language. Sent only when both sides list the feature `texts` (EXT-578).
//!
//! ```
//! use shale_addon_sdk::texts::{common, content, key};
//! use shale_source_protocol::Text;
//!
//! let _added: Text = key("added").content("name", "Milk").count("lists", 2).into();
//! let _save: Text = common::SAVE.into();
//! let _name: Text = content("Groceries");
//! ```

use shale_source_protocol::{common_word, Text, TextValue, Unit};
use std::collections::BTreeMap;

/// A key with the values given so far; `into()` makes the [`Text`].
#[derive(Debug, Clone)]
pub struct TextBuilder {
    key: String,
    values: BTreeMap<String, TextValue>,
}

/// The message `name` of the add-on's own language files.
pub fn key(name: &str) -> TextBuilder {
    TextBuilder { key: name.to_string(), values: BTreeMap::new() }
}

/// Text that came from outside; it is never translated.
pub fn content(text: &str) -> Text {
    Text::Content(text.to_string())
}

impl TextBuilder {
    fn with(mut self, name: &str, value: TextValue) -> Self {
        self.values.insert(name.to_string(), value);
        self
    }

    /// A whole number, which picks the plural form.
    pub fn count(self, name: &str, n: u64) -> Self {
        self.with(name, TextValue::Count(n))
    }

    /// A decimal number with a point.
    pub fn number(self, name: &str, number: &str) -> Self {
        self.with(name, TextValue::Number(number.to_string()))
    }

    /// A decimal number with a point and a unit, or none.
    pub fn amount(self, name: &str, number: &str, unit: Option<Unit>) -> Self {
        self.with(name, TextValue::Amount { number: number.to_string(), unit })
    }

    /// A decimal number with a point and a currency of three letters.
    pub fn money(self, name: &str, number: &str, currency: &str) -> Self {
        self.with(name, TextValue::Money { number: number.to_string(), currency: currency.to_string() })
    }

    /// A date without a time, `YYYY-MM-DD`.
    pub fn day(self, name: &str, day: &str) -> Self {
        self.with(name, TextValue::Day(day.to_string()))
    }

    /// An RFC 3339 moment, shown in the time zone of the computer.
    pub fn time(self, name: &str, time: &str) -> Self {
        self.with(name, TextValue::Time(time.to_string()))
    }

    pub fn minutes(self, name: &str, minutes: u32) -> Self {
        self.with(name, TextValue::Minutes(minutes))
    }

    pub fn bytes(self, name: &str, bytes: u64) -> Self {
        self.with(name, TextValue::Bytes(bytes))
    }

    /// Text that came from outside.
    pub fn content(self, name: &str, text: &str) -> Self {
        self.with(name, TextValue::Content(text.to_string()))
    }

    /// A word that picks a branch of the message and is never shown.
    pub fn choice(self, name: &str, word: &str) -> Self {
        self.with(name, TextValue::Choice(word.to_string()))
    }
}

impl From<TextBuilder> for Text {
    fn from(b: TextBuilder) -> Text {
        Text::Key { key: b.key, values: b.values }
    }
}

/// The common words of the core (EXT-582), one constant for each, with its English and German text.
pub mod common {
    use super::{common_word, Text};

    /// A common word; `into()` makes the [`Text`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Common(&'static str);

    impl Common {
        pub fn id(self) -> &'static str {
            self.0
        }
    }

    impl From<Common> for Text {
        fn from(word: Common) -> Text {
            let en = common_word(word.0).map(|w| w.en).unwrap_or_default();
            Text::Common { common: word.0.to_string(), en: en.to_string() }
        }
    }

    macro_rules! common_words {
        ($($(#[$doc:meta])* $name:ident = $id:literal),+ $(,)?) => {
            $($(#[$doc])* pub const $name: Common = Common($id);)+
            /// Every common word of this version.
            pub const EVERY_WORD: &[Common] = &[$($name),+];
        };
    }

    common_words! {
        /// "Add", "Hinzufügen"
        ADD = "add",
        /// "All", "Alle"
        ALL = "all",
        /// "Back", "Zurück"
        BACK = "back",
        /// "Cancel", "Abbrechen"
        CANCEL = "cancel",
        /// "Clear", "Leeren"
        CLEAR = "clear",
        /// "Close", "Schließen"
        CLOSE = "close",
        /// "Copy", "Kopieren"
        COPY = "copy",
        /// "Delete", "Löschen"
        DELETE = "delete",
        /// "Details", "Details"
        DETAILS = "details",
        /// "Done", "Erledigt"
        DONE = "done",
        /// "Edit", "Bearbeiten"
        EDIT = "edit",
        /// "Error", "Fehler"
        ERROR = "error",
        /// "Loading", "Wird geladen"
        LOADING = "loading",
        /// "More", "Mehr"
        MORE = "more",
        /// "Name", "Name"
        NAME = "name",
        /// "New", "Neu"
        NEW = "new",
        /// "Next", "Weiter"
        NEXT = "next",
        /// "No", "Nein"
        NO = "no",
        /// "None", "Keine"
        NONE = "none",
        /// "Open", "Öffnen"
        OPEN = "open",
        /// "Open in the browser", "Im Browser öffnen"
        OPEN_IN_THE_BROWSER = "open-in-the-browser",
        /// "Refresh", "Aktualisieren"
        REFRESH = "refresh",
        /// "Remove", "Entfernen"
        REMOVE = "remove",
        /// "Save", "Speichern"
        SAVE = "save",
        /// "Search", "Suchen"
        SEARCH = "search",
        /// "Settings", "Einstellungen"
        SETTINGS = "settings",
        /// "Today", "Heute"
        TODAY = "today",
        /// "Try again", "Erneut versuchen"
        TRY_AGAIN = "try-again",
        /// "Undo", "Rückgängig"
        UNDO = "undo",
        /// "Unknown", "Unbekannt"
        UNKNOWN = "unknown",
        /// "Yes", "Ja"
        YES = "yes",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use shale_source_protocol::{check_text_of, COMMON_WORDS};

    // spec: EXT-580
    #[test]
    fn ext_580_the_builder_writes_each_value_with_its_sort() {
        let text: Text = key("sum").count("a", 2).number("b", "1.5").amount("c", "3", Some(Unit::Kg)).money("d", "4.20", "EUR").day("e", "2026-12-29").time("f", "2026-12-29T10:00:00Z").minutes("g", 5).content("h", "Anna").into();
        check_text_of("t", &text, 100).unwrap();
        let wire = serde_json::to_value(&text).unwrap();
        assert_eq!(wire["values"]["a"], json!({"count": 2}));
        assert_eq!(wire["values"]["c"], json!({"amount": {"number": "3", "unit": "kg"}}));
        let more: Text = key("more").bytes("size", 7).choice("kind", "list").into();
        assert_eq!(serde_json::to_value(more).unwrap(), json!({"key": "more", "values": {"kind": {"choice": "list"}, "size": {"bytes": 7}}}));
        assert_eq!(content("Ben"), Text::Content("Ben".into()));
    }

    // spec: EXT-582
    #[test]
    fn ext_582_there_is_a_documented_constant_for_each_common_word() {
        let ids: Vec<&str> = common::EVERY_WORD.iter().map(|w| w.id()).collect();
        assert_eq!(ids, COMMON_WORDS.iter().map(|w| w.id).collect::<Vec<_>>());
        let source = include_str!("texts.rs");
        for w in COMMON_WORDS {
            let doc = format!("/// \"{}\", \"{}\"", w.en, w.de);
            let at = source.find(&doc).unwrap_or_else(|| panic!("no documentation of {}", w.id));
            let next = source[at..].lines().nth(1).unwrap_or_default();
            assert!(next.ends_with(&format!("= \"{}\",", w.id)), "{next}");
        }
        assert_eq!(Text::from(common::SAVE), Text::Common { common: "save".into(), en: "Save".into() });
    }
}
