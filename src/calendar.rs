//! Calendars: local `.ics` files and CalDAV servers (store, sync, iCalendar parsing, the month, week and day views and the event dialog).

pub(crate) mod dav;
#[cfg(test)]
mod dav_status_tests;
pub(crate) mod dialog;
pub(crate) mod drag;
#[cfg(test)]
mod env_tests;
pub(crate) mod ics;
#[cfg(test)]
mod ics_tests;
pub(crate) mod meeting;
#[cfg(test)]
mod meeting_tests;
mod passwords;
pub(crate) mod sidebar_pane;
pub(crate) mod store;
#[cfg(test)]
mod store_failure_tests;
pub(crate) mod ui;
