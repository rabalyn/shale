//! What the site tells the expansion of embeds and query blocks about the notes it publishes (SITE-106, #1503): the final set of
//! `plan::build_with` (chosen, and not held back, refused or unreadable), the page titles, and the privacy test of a text file that is the one
//! a linked file passes (`publish_rules::files::privacy_refusal`).

use super::body::{self, Env};
use crate::markdown::export_scope::Judge;
use crate::markdown::html_raw;
use crate::markdown::html_url::{self, Kind};
use crate::publish_rules::files::privacy_refusal;
use std::collections::BTreeSet;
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

    fn address_lines(&self, text: &str) -> BTreeSet<usize> {
        let raw = html_raw::analyse(text, &[]);
        let tags = raw.texts.iter().filter(|t| t.joined.contains('\n')).flat_map(|t| t.places(0..t.joined.len()));
        let definitions = raw.definitions.iter().filter(|(_, address)| html_url::kind(address) != Kind::Plain).map(|(range, _)| range.clone());
        let line = |at: usize| text[..at].matches('\n').count();
        // (the line break at the end of a place belongs to its line)
        tags.chain(definitions).flat_map(|r| line(r.start)..=line(r.end.saturating_sub(1).max(r.start))).collect()
    }
}
