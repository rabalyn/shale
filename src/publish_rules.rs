//! The vault's publishing rules, in the core (EXT-072, EXT-073, #1044): which notes are private
//! and which are chosen (`rules`, SITE-053 to SITE-058), the files that may leave the vault
//! (`files`), what the rules choose of a vault (`choice`) and the lists a settings page edits
//! (`lists`). The site export and the XWiki export are add-ons and both apply these rules, so they
//! live here and neither add-on uses the other.

pub(crate) mod choice;
pub(crate) mod files;
pub(crate) mod lists;
pub(crate) mod rules;
pub(crate) mod svg_check;

/// What the memory of decisions about personal data calls the check that a publish runs
/// (`site_export::personal`) and that the chat archive's file handling asks for too.
pub const PERSONAL_SCOPE: &str = "publish";

#[cfg(test)]
mod writers_tests;
