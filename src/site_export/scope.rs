//! What the site tells the expansion of embeds and query blocks about the notes it publishes (SITE-106, #1503): the final set of
//! `plan::build_with` (chosen, and not held back, refused or unreadable), the page titles, and the privacy test of a text file that is the one
//! a linked file passes (`publish_rules::files::privacy_refusal`).

use super::body::{self, Env};
use crate::markdown::export_scope::Judge;
use crate::publish_rules::files::privacy_refusal;
use std::path::Path;

/// The judge of the site: what its conversion reads.
pub struct Site<'a>(pub &'a Env<'a>);

impl Judge for Site<'_> {
    fn note(&self, rel: &Path) -> bool {
        self.0.layout.notes.contains_key(rel)
    }

    fn title(&self, rel: &Path) -> Option<String> {
        self.0.titles.get(rel).cloned()
    }

    fn text_file(&self, rel: &Path) -> bool {
        privacy_refusal(self.0.private_files, rel).is_none()
    }

    fn flatten(&self, from: &Path, text: &str) -> String {
        body::flatten_links(self.0, from, text)
    }
}
