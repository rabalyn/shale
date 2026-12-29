//! The list of the placeholders (TPL-003, #1207): ONE table in code that the expander's tests, the user guide's table and the
//! editor's `{{` completion all read (EDIT-295), so the three cannot drift. A new placeholder is one more line of
//! [`PLACEHOLDERS`] (and its row in the guide's table, which `tpl_003_the_guides_table_equals_the_list` checks); a new date
//! letter is one more line of [`DATE_LETTERS`].
//!
//! The expander's parser (`expand::is_placeholder`) decides what a placeholder is; every `form` below, written with an example
//! for its argument, must be one (`edit_295_the_list_equals_the_expanders_table`).

use super::expand::{format_date, Stamp};
use crate::i18n::tr;

/// A placeholder of TPL-003 as the list shows it.
pub struct Placeholder {
    /// what the guide's first column and the list show, without the braces: `date:FORMAT`
    pub form: &'static str,
    /// what a pick writes after `{{`: the name, with the `:` when an argument follows (the cursor goes there)
    pub name: &'static str,
    /// the one-line description of the list (an i18n message)
    pub describe: fn() -> String,
}

impl Placeholder {
    /// Does an argument follow the name?
    pub fn has_argument(&self) -> bool {
        self.name.ends_with(':')
    }
}

/// Every placeholder, in the order of the list. Append the new ones at the end.
pub static PLACEHOLDERS: &[Placeholder] = &[
    Placeholder { form: "title", name: "title", describe: || tr("tpl-ph-title") },
    Placeholder { form: "date", name: "date", describe: || tr("tpl-ph-date") },
    Placeholder { form: "time", name: "time", describe: || tr("tpl-ph-time") },
    Placeholder { form: "date:FORMAT", name: "date:", describe: || tr("tpl-ph-date-format") },
    Placeholder { form: "cursor", name: "cursor", describe: || tr("tpl-ph-cursor") },
    Placeholder { form: "selection", name: "selection", describe: || tr("tpl-ph-selection") },
    Placeholder { form: "clipboard", name: "clipboard", describe: || tr("tpl-ph-clipboard") },
    Placeholder { form: "link", name: "link", describe: || tr("tpl-ph-link") },
    Placeholder { form: "prompt:Label", name: "prompt:", describe: || tr("tpl-ph-prompt") },
    Placeholder { form: "prompt:Label|a|b|c", name: "prompt:", describe: || tr("tpl-ph-prompt-choices") },
    Placeholder { form: "prompt:N", name: "prompt:", describe: || tr("tpl-ph-prompt-again") },
    Placeholder { form: "people:Label", name: "people:", describe: || tr("tpl-ph-people") },
    Placeholder { form: "people:N", name: "people:", describe: || tr("tpl-ph-people-again") },
    Placeholder { form: "event:title", name: "event:", describe: || tr("tpl-ph-event-title") },
    Placeholder { form: "event:start", name: "event:", describe: || tr("tpl-ph-event-start") },
    Placeholder { form: "event:start:FORMAT", name: "event:", describe: || tr("tpl-ph-event-start-format") },
    Placeholder { form: "event:end", name: "event:", describe: || tr("tpl-ph-event-end") },
    Placeholder { form: "event:end:FORMAT", name: "event:", describe: || tr("tpl-ph-event-end-format") },
    Placeholder { form: "event:date", name: "event:", describe: || tr("tpl-ph-event-date") },
    Placeholder { form: "event:time", name: "event:", describe: || tr("tpl-ph-event-time") },
    Placeholder { form: "event:location", name: "event:", describe: || tr("tpl-ph-event-location") },
    Placeholder { form: "event:organizer", name: "event:", describe: || tr("tpl-ph-event-organizer") },
    Placeholder { form: "event:attendees", name: "event:", describe: || tr("tpl-ph-event-attendees") },
    Placeholder { form: "event:description", name: "event:", describe: || tr("tpl-ph-event-description") },
    Placeholder { form: "event:url", name: "event:", describe: || tr("tpl-ph-event-url") },
    Placeholder { form: "event:calendar", name: "event:", describe: || tr("tpl-ph-event-calendar") },
    Placeholder { form: "week:start", name: "week:", describe: || tr("tpl-ph-week-start") },
    Placeholder { form: "week:end", name: "week:", describe: || tr("tpl-ph-week-end") },
    Placeholder { form: "week:start:FORMAT", name: "week:", describe: || tr("tpl-ph-week-start-format") },
    Placeholder { form: "week:end:FORMAT", name: "week:", describe: || tr("tpl-ph-week-end-format") },
    Placeholder { form: "event:details", name: "event:", describe: || tr("tpl-ph-event-details") },
    Placeholder { form: "event:join", name: "event:", describe: || tr("tpl-ph-event-join") },
    Placeholder { form: "event:categories", name: "event:", describe: || tr("tpl-ph-event-categories") },
    Placeholder { form: "event:status", name: "event:", describe: || tr("tpl-ph-event-status") },
    Placeholder { form: "event:repeats", name: "event:", describe: || tr("tpl-ph-event-repeats") },
];

/// A letter of a date format (`{{date:FORMAT}}`, TPL-003) as the list after `{{date:` shows it.
pub struct DateLetter {
    pub letter: &'static str,
    /// the one-line description (an i18n message)
    pub describe: fn() -> String,
}

/// Every letter `FORMAT` knows, in the order of the list. Append the new ones at the end.
pub static DATE_LETTERS: &[DateLetter] = &[
    DateLetter { letter: "YYYY", describe: || tr("tpl-letter-year4") },
    DateLetter { letter: "YY", describe: || tr("tpl-letter-year2") },
    DateLetter { letter: "MM", describe: || tr("tpl-letter-month") },
    DateLetter { letter: "DD", describe: || tr("tpl-letter-day") },
    DateLetter { letter: "HH", describe: || tr("tpl-letter-hour") },
    DateLetter { letter: "mm", describe: || tr("tpl-letter-minute") },
    DateLetter { letter: "ss", describe: || tr("tpl-letter-second") },
    DateLetter { letter: "GGGG", describe: || tr("tpl-letter-iso-year") },
    DateLetter { letter: "WW", describe: || tr("tpl-letter-iso-week") },
];

impl DateLetter {
    /// The letter written for `now`: the live example of the list.
    pub fn example(&self, now: &Stamp) -> String {
        format_date(self.letter, now)
    }
}
