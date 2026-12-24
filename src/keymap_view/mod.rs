//! The keymap view (KEY-055…KEY-059, rabalyn/shale#710): the keyboard drawn with the actions on each
//! key, for a system and a layer of modifiers, coloured by the kind of action. It shows the live
//! bindings of the user, the fixed keys of the program and the keys the system reserves.
//!
//! * `model` and `tables`: pure data (no egui widgets), unit-tested; the two tables are in one place
//!   so that the export reads them: `export` makes the web page `docs/keymap/index.html` from them
//!   (KEY-060, rabalyn/shale#712).
//! * `layout`: the rows of keys of an ANSI and an ISO keyboard and the block of the navigation keys.
//! * `layouts`: the tables of the keyboard layouts (US, UK, German, French, …) that say which sign a key
//!   types, so a shortcut is drawn on the key that types its letter (KEY-064, KEY-065, rabalyn/shale#896);
//!   `default_layout`: the layout the view starts with, from the system or the language (KEY-066), and the one the user
//!   has switched to (KEY-071).
//! * `chips`: what is written on a key below its legend (KEY-088);
//! * `ui`: the widget, used by the Keybindings tab of the Settings (List | Keyboard) and by the
//!   Keymap tab of the main area.

mod chips;
mod default_layout;
#[cfg(test)]
mod export;
mod host;
mod input_source;
mod layout;
mod layouts;
mod live_source;
pub mod model;
pub mod tables;
mod ui;

#[cfg(test)]
mod chips_tests;
#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod ui_tests;

pub use default_layout::{default_layout, Follower};
pub use layouts::Layout;
pub use ui::{show, State};
