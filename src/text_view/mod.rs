//! Text files and source code in the vault (#1002): they open in a tab with line numbers and the colours of
//! their language, edited in place and saved as typed (#1320, EDIT-315) unless they are too big, UTF-16 or not shown as they are, `![[file.rs#L10-L40]]` embeds lines of them, and the exports draw an embed as a code block.
//!
//! * [`kind`]: which files are text, by name (VAULT-061), and the language of each.
//! * [`file`]: the content check, the size limit and the inert text (VAULT-062, EDIT-204, SEC-069).
//! * [`range`]: the line range of a link (LINK-026).
//! * [`embed`]: the lines an embed shows (EDIT-205); [`export`] writes them as a code block (PDF-046).
//! * [`edit`] is the buffer of a file that is edited and [`save`] writes it (EDIT-315).
//! * [`paint`] draws code with line numbers; [`ui`] is the tab (EDIT-202, EDIT-203).

pub mod cache;
pub mod edit;
pub mod embed;
pub mod export;
pub mod file;
pub mod kind;
pub mod note_bar;
pub mod paint;
pub mod range;
pub mod save;
pub mod ui;

#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;
