//! Calendars: local `.ics` files and the calendars of add-ons such as CalDAV (store and its backends, iCalendar parsing, the month, week and day views and the
//! event dialog). The CalDAV client is the add-on's (`crates/shale-addon-caldav`, EXT-197, EXT-199).

pub(crate) mod attendees;
#[cfg(test)]
mod attendees_tests;
pub(crate) mod dialog;
pub(crate) mod drag;
pub(crate) mod ics;
#[cfg(test)]
mod ics_tests;
pub(crate) mod join;
pub(crate) mod meeting;
#[cfg(test)]
mod meeting_tests;
mod passwords;
pub(crate) mod sidebar_pane;
pub(crate) mod store;
#[cfg(test)]
mod store_failure_tests;
pub(crate) mod ui;
