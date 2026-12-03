//! Text files and source code in the vault (#1002): they open in a read-only tab with line numbers and the colours of
//! their language, `![[file.rs#L10-L40]]` embeds lines of them, and the exports draw an embed as a code block.
//!
//! * [`kind`]: which files are text, by name (VAULT-061), and the language of each.
//! * [`file`]: the content check, the size limit and the inert text (VAULT-062, EDIT-204, SEC-069).
//! * [`range`]: the line range of a link (LINK-026).
//! * [`embed`]: the lines an embed shows (EDIT-205); [`export`] writes them as a code block (PDF-046).
//! * [`paint`] draws code with line numbers; [`ui`] is the tab (EDIT-202, EDIT-203).

pub mod embed;
pub mod export;
pub mod file;
pub mod kind;
pub mod paint;
pub mod range;
pub mod ui;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod ui_tests;
