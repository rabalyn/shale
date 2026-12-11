//! What the import found that the person should know about (IMP-097): the report note of the import folder, and the summary the
//! host prints (CLI-039). A link in the report is a reference to a note of the import (EXT-147), like every link of the add-on.

use shale_source_protocol::ImporterSummary;
use std::collections::{BTreeMap, HashMap};

/// What the import found, for the report note and the command's output.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub pages: usize,
    pub folder_notes: usize,
    pub media: usize,
    /// markup kept as text: what, and the pages it is on
    pub unknown: BTreeMap<String, Vec<String>>,
    /// what has no clean Markdown form
    pub lossy: BTreeMap<String, Vec<String>>,
    /// links and images to something that is not in the source: what, and the pages
    pub broken: BTreeMap<String, Vec<String>>,
    /// page ids whose note has another name than the id: (id, note path)
    pub renamed: Vec<(String, String)>,
    /// notes about the source itself (a file left out, the settings that were read)
    pub notes: Vec<String>,
    /// the plugins `conf/` names
    pub plugins: Vec<String>,
}

/// The path of the report note, below the import folder.
pub const REPORT_PATH: &str = "DokuWiki import report.md";

/// At most this many pages are named for one finding in the report note.
const NAMED: usize = 25;

/// `n what` with an `s` when it is not one.
fn counts(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl Report {
    /// How many things the report lists.
    pub fn findings(&self) -> usize {
        self.unknown.len() + self.lossy.len() + self.broken.len()
    }

    /// What the host tells the person (CLI-039): the counts, one line for each thing the report lists, the notes about the source.
    pub fn summary(&self) -> ImporterSummary {
        let mut lines = Vec::new();
        for (title, items) in [("kept as text", &self.unknown), ("no clean Markdown form", &self.lossy), ("not in the source", &self.broken)] {
            for (what, ids) in items {
                lines.push(format!("{title}: {what} ({})", counts(ids.len(), "page")));
            }
        }
        ImporterSummary {
            headline: format!("{} ({} of them folder notes) and {}", counts(self.pages, "page"), self.folder_notes, counts(self.media, "media file")),
            lines,
            findings: self.findings() as u64,
            notes: self.notes.clone(),
            report: Some(REPORT_PATH.to_string()),
        }
    }
}

/// The report as the text of a note. `pages` maps a page id to the path of its note below the import folder (no `.md`); `source` is the
/// name of what the person chose.
pub fn report_note(r: &Report, pages: &HashMap<String, String>, source: &str) -> String {
    let link = |id: &str| pages.get(id).map_or_else(|| format!("`{id}`"), |p| format!("{{{{note:{p}|{id}}}}}"));
    let mut t = String::new();
    t.push_str("# DokuWiki import report\n\n");
    let from = if source.is_empty() { "the source".to_string() } else { source.replace('`', "'") };
    t.push_str(&format!("Imported from `{from}`: {} ({} of them folder notes), {}.\n\n", counts(r.pages, "page"), r.folder_notes, counts(r.media, "media file")));
    let mut section = |title: &str, intro: &str, items: &BTreeMap<String, Vec<String>>| {
        if items.is_empty() {
            return;
        }
        t.push_str(&format!("## {title}\n\n{intro}\n\n"));
        for (what, ids) in items {
            let shown: Vec<String> = ids.iter().take(NAMED).map(|i| link(i)).collect();
            let more = if ids.len() > NAMED { format!(" and {} more", ids.len() - NAMED) } else { String::new() };
            t.push_str(&format!("- {what}: {}{more}\n", shown.join(", ")));
        }
        t.push('\n');
    };
    section("Markup that was kept as text", "Plugin markup that Shale does not know stays in the note as it was written, so nothing is lost.", &r.unknown);
    section("No clean Markdown form", "These were written as well as Markdown allows.", &r.lossy);
    section("Links and images to something that is not in the source", "The target is missing from the pages or media you handed over.", &r.broken);
    if !r.renamed.is_empty() {
        t.push_str("## Notes with another name than the page id\n\nThe name of a start page is its folder; a name that a file system forbids, or two that differ only in case, was changed.\n\n");
        for (id, path) in r.renamed.iter().take(200) {
            match pages.get(id) {
                Some(full) => t.push_str(&format!("- `{id}` → {{{{note:{full}}}}}\n")),
                None => t.push_str(&format!("- `{id}` → {path}\n")),
            }
        }
        t.push('\n');
    }
    if !r.plugins.is_empty() {
        t.push_str(&format!("## Plugins of the wiki\n\n`conf/` names these plugins: {}.\n\n", r.plugins.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ")));
    }
    if !r.notes.is_empty() {
        t.push_str("## About the source\n\n");
        for n in &r.notes {
            t.push_str(&format!("- {n}\n"));
        }
        t.push('\n');
    }
    t
}
