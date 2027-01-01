//! What the import found that the person should know about (IMP-097): the report note of the import folder, and the summary the
//! host prints (CLI-039). A link in the report is a reference to a note of the import (EXT-147), like every link of the add-on.

use crate::source::LeftOut;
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
    /// the pages, media files and links that are not taken: with any the import is not complete (IMP-112)
    pub left_out: Vec<LeftOut>,
    /// the plugins `conf/` names
    pub plugins: Vec<String>,
}

/// The path of the report note, below the import folder.
pub const REPORT_PATH: &str = "DokuWiki import report.md";

/// At most this many pages are named for one finding in the report note.
const NAMED: usize = 25;
/// The summary travels in one line of the protocol together with the first page of proposals (1 MiB, at most 1,000 lines and notes),
/// so it names only so much (IMP-109): the findings of each of the three kinds, the notes about the source, and the bytes of one line.
const SUMMARY_FINDINGS: usize = 60;
const SUMMARY_NOTES: usize = 100;
const SUMMARY_TEXT: usize = 300;
/// The most bytes of one thing named in the report note.
const REPORT_TEXT: usize = 2000;
/// The report note is a note of the vault, which the host takes up to 8 MiB: the lines of its lists stop here and say how many are left.
pub const REPORT_BYTES: usize = 4 << 20;
/// At most this many notes with another name than their page id are listed.
const RENAMED: usize = 200;

/// `text` as one line of about `max` bytes at most: what is cut off ends in `…`.
fn clipped(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if out.len() + c.len_utf8() > max {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}

/// `n what` with an `s` when it is not one.
fn counts(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl Report {
    /// How many things the report lists; all that was left out is one.
    pub fn findings(&self) -> usize {
        self.unknown.len() + self.lossy.len() + self.broken.len() + usize::from(!self.left_out.is_empty())
    }

    /// The counts; for an import that is not complete they say so, as the host shows this line first (IMP-112).
    fn headline(&self) -> String {
        let mut headline = format!("{} ({} of them folder notes) and {}", counts(self.pages, "page"), self.folder_notes, counts(self.media, "media file"));
        let total: usize = self.left_out.iter().map(|l| l.ids.len()).sum();
        if total > 0 {
            let mut of = Vec::new();
            for what in ["page", "media file", "link"] {
                let n: usize = self.left_out.iter().filter(|l| l.what == what).map(|l| l.ids.len()).sum();
                if n > 0 {
                    of.push(counts(n, what));
                }
            }
            let last = of.pop().unwrap_or_default();
            let of = if of.is_empty() { last } else { format!("{} and {last}", of.join(", ")) };
            headline.push_str(&format!("; NOT complete: {of} {} left out, listed in the report", if total == 1 { "was" } else { "were" }));
        }
        headline
    }

    /// What the host tells the person (CLI-039): the counts, a line for each of the things the report lists, the notes about the
    /// source. Bounded (IMP-109): of each kind the things on the most pages are named and a last line says how many more there are;
    /// `findings` stays the number of all of them.
    pub fn summary(&self) -> ImporterSummary {
        let mut lines = Vec::new();
        for (title, items) in [("kept as text", &self.unknown), ("no clean Markdown form", &self.lossy), ("not in the source", &self.broken)] {
            let mut by_pages: Vec<(&String, usize)> = items.iter().map(|(what, ids)| (what, ids.len())).collect();
            by_pages.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            for (what, pages) in by_pages.iter().take(SUMMARY_FINDINGS) {
                lines.push(clipped(&format!("{title}: {} ({})", clipped(what, SUMMARY_TEXT / 2), counts(*pages, "page")), SUMMARY_TEXT));
            }
            if by_pages.len() > SUMMARY_FINDINGS {
                lines.push(format!("{title}: and {} more, listed in the report", by_pages.len() - SUMMARY_FINDINGS));
            }
        }
        let mut notes: Vec<String> = self.notes.iter().take(SUMMARY_NOTES).map(|n| clipped(n, SUMMARY_TEXT)).collect();
        if self.notes.len() > SUMMARY_NOTES {
            notes.push(format!("and {} more notes about the source, listed in the report", self.notes.len() - SUMMARY_NOTES));
        }
        ImporterSummary { headline: self.headline(), lines, findings: self.findings() as u64, notes, report: Some(REPORT_PATH.to_string()) }
    }
}

/// The first section of a report of an import that is not complete (IMP-112): why, and every id that was left out, one a line, up to
/// [`REPORT_BYTES`].
fn left_out_section(t: &mut String, left_out: &[LeftOut]) {
    if left_out.is_empty() {
        return;
    }
    t.push_str("## This import is not complete\n\n");
    for l in left_out {
        t.push_str(&format!("Left out because {}: {}.\n\n", l.why, counts(l.ids.len(), l.what)));
        for (n, id) in l.ids.iter().enumerate() {
            if t.len() > REPORT_BYTES {
                t.push_str(&format!("- and {} more\n", l.ids.len() - n));
                break;
            }
            t.push_str(&format!("- `{}`\n", clipped(id, REPORT_TEXT).replace('`', "'")));
        }
        t.push('\n');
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
    left_out_section(&mut t, &r.left_out);
    let mut section = |title: &str, intro: &str, items: &BTreeMap<String, Vec<String>>| {
        if items.is_empty() {
            return;
        }
        t.push_str(&format!("## {title}\n\n{intro}\n\n"));
        for (n, (what, ids)) in items.iter().enumerate() {
            if t.len() > REPORT_BYTES {
                t.push_str(&format!("- and {} more, too many to list here\n", items.len() - n));
                break;
            }
            let shown: Vec<String> = ids.iter().take(NAMED).map(|i| link(i)).collect();
            let more = if ids.len() > NAMED { format!(" and {} more", ids.len() - NAMED) } else { String::new() };
            t.push_str(&format!("- {}: {}{more}\n", clipped(what, REPORT_TEXT), shown.join(", ")));
        }
        t.push('\n');
    };
    section("Markup that was kept as text", "Plugin markup that Shale does not know stays in the note as it was written, so nothing is lost.", &r.unknown);
    section("No clean Markdown form", "These were written as well as Markdown allows.", &r.lossy);
    section("Links and images to something that is not in the source", "The target is missing from the pages or media you handed over.", &r.broken);
    if !r.renamed.is_empty() {
        t.push_str("## Notes with another name than the page id\n\nThe name of a start page is its folder; a name that a file system forbids, or two that differ only in case, was changed.\n\n");
        for (id, path) in r.renamed.iter().take(RENAMED) {
            match pages.get(id) {
                Some(full) => t.push_str(&format!("- `{id}` → {{{{note:{full}}}}}\n")),
                None => t.push_str(&format!("- `{id}` → {path}\n")),
            }
        }
        if r.renamed.len() > RENAMED {
            t.push_str(&format!("- and {} more\n", r.renamed.len() - RENAMED));
        }
        t.push('\n');
    }
    if !r.plugins.is_empty() {
        t.push_str(&format!("## Plugins of the wiki\n\n`conf/` names these plugins: {}.\n\n", r.plugins.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ")));
    }
    if !r.notes.is_empty() {
        t.push_str("## About the source\n\n");
        for (i, n) in r.notes.iter().enumerate() {
            if t.len() > REPORT_BYTES + (1 << 20) {
                t.push_str(&format!("- and {} more\n", r.notes.len() - i));
                break;
            }
            t.push_str(&format!("- {n}\n"));
        }
        t.push('\n');
    }
    t
}
