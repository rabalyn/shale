//! The personal-data check (SITE-090, ZAM-083): a scan of files for what looks like personal data,
//! run on this computer, offline, by plain rules. Publishing uses it before a site is pushed
//! (`site_export/publish.rs`); the push block of git sync uses the same function (#836).
//!
//! The entry points are [`scan_files`] (a list of files in memory) and [`scan_vault`] (files of a
//! vault on disk). What the person decided about a finding is remembered by [`Memory`] until the
//! file changes.

mod detect;
mod memory;
#[cfg(test)]
mod tests;

pub use memory::Memory;

use crate::markdown;
use crate::vault::{name_key, rel_to_string};
use std::path::Path;

/// What kind of personal data a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Email,
    Phone,
    Iban,
    Card,
    Address,
    /// the front matter of a note that looks like a contact (type `person`, or several contact keys)
    Contact,
    /// a note of an imported kind: mail, event, post, chat, ticket, person
    ImportedNote,
    /// a file in a folder of personal data or next to an imported note (an attachment)
    Attachment,
}

impl Kind {
    /// The words for the person.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Email => "e-mail address",
            Kind::Phone => "phone number",
            Kind::Iban => "IBAN",
            Kind::Card => "payment card number",
            Kind::Address => "postal address",
            Kind::Contact => "contact details in the front matter",
            Kind::ImportedNote => "imported mail, event, post, chat, ticket or contact",
            Kind::Attachment => "attachment of personal data",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Kind::Email => "email",
            Kind::Phone => "phone",
            Kind::Iban => "iban",
            Kind::Card => "card",
            Kind::Address => "address",
            Kind::Contact => "contact",
            Kind::ImportedNote => "imported",
            Kind::Attachment => "attachment",
        }
    }
}

/// A file to look at: its path in the vault (`/` separated) and its text; `None` for a file that is
/// not text (a picture, a PDF), which is only checked for where it lies. `stamp` tells when the file
/// is another one than before (the hash of the text, or the length of a file that is not text).
#[derive(Clone, Debug)]
pub struct ScanFile {
    pub path: String,
    pub text: Option<String>,
    pub stamp: u64,
}

impl ScanFile {
    pub fn text(path: &str, text: String) -> ScanFile {
        let stamp = crate::social::images::fnv(&text);
        ScanFile { path: path.to_string(), text: Some(text), stamp }
    }

    pub fn other(path: &str, len: u64) -> ScanFile {
        ScanFile { path: path.to_string(), text: None, stamp: len }
    }
}

/// One thing that looks like personal data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// the file, as in [`ScanFile::path`]
    pub path: String,
    pub kind: Kind,
    /// the line of the file (counted from 1); 0 for a finding about the whole file
    pub line: usize,
    /// the line (or a few words about the file) the finding was made on, shortened
    pub preview: String,
    /// what a decision about the finding is remembered by: the kind and the normalised text
    pub id: String,
    /// [`ScanFile::stamp`] of the file when it was scanned
    pub stamp: u64,
}

impl Finding {
    /// "e-mail address, line 3: …" for a list on the command line.
    pub fn words(&self) -> String {
        let at = if self.line > 0 { format!(", line {}", self.line) } else { String::new() };
        format!("{}: {}{at}: {}", self.path, self.kind.label(), self.preview)
    }
}

/// A hash of a text, as hex: a finding is known by this and never by the value, so that nothing that is
/// remembered about a finding (the decisions, SITE-093) holds an address, an IBAN or a number.
pub(crate) fn digest(text: &str) -> String {
    crate::mail::oauth::sha256(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Keys of a note's front matter that hold contact details.
const CONTACT_KEYS: [&str; 12] = ["email", "e-mail", "mail", "phone", "tel", "telephone", "mobile", "address", "birthday", "iban", "street", "city"];

/// The extensions of the files that are read as text.
const TEXT: [&str; 14] = ["md", "txt", "csv", "tsv", "vcf", "ics", "json", "html", "htm", "eml", "xml", "yaml", "yml", "org"];

/// The biggest file that is read as text.
const MAX_TEXT: u64 = 4 * 1024 * 1024;

fn shorten(line: &str, around: &str) -> String {
    let line = line.trim();
    if line.chars().count() <= 100 {
        return line.to_string();
    }
    let at = line.find(around).unwrap_or(0);
    let from = line[..at].char_indices().rev().nth(40).map_or(0, |(i, _)| i);
    let part: String = line[from..].chars().take(100).collect();
    format!("{}{part}{}", if from > 0 { "…" } else { "" }, if line[from..].chars().count() > 100 { "…" } else { "" })
}

/// The folder of a path, with `/` and without a trailing one; empty for the top.
fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

/// The folder above a `<YYYY>/<MM>` ending of `dir` (`Tickets/2026/11` gives `Tickets`); None for another folder or the top.
fn month_folder_root(dir: &str) -> Option<&str> {
    let (rest, month) = dir.rsplit_once('/')?;
    let (root, year) = rest.rsplit_once('/')?;
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    (digits(month, 2) && digits(year, 4) && !root.is_empty()).then_some(root)
}

/// Whether `path` is the folder `dir` or below it (compared as the vault does, SITE-053).
fn below(path: &str, dir: &str) -> bool {
    let parts = |s: &str| s.split('/').filter(|p| !p.is_empty() && *p != ".").map(name_key).collect::<Vec<_>>();
    let want = parts(dir);
    !want.is_empty() && parts(path).starts_with(&want)
}

fn is_note(path: &str) -> bool {
    path.to_lowercase().ends_with(".md")
}

/// Findings about the front matter of a note: a contact (type `person` or contact, or two keys that hold contact details).
fn contact(text: &str) -> Option<(usize, String)> {
    let values = markdown::front_matter_values(text);
    let named: Vec<&str> = values.iter().map(|(k, _)| k.as_str()).filter(|k| CONTACT_KEYS.contains(&k.to_lowercase().as_str())).collect();
    let typed = values.iter().any(|(k, v)| k == "type" && v.first().is_some_and(|t| matches!(t.trim().to_lowercase().as_str(), "person" | "contact")));
    (typed || named.len() >= 2).then(|| (1, if named.is_empty() { "type: person".to_string() } else { named.join(", ") }))
}

/// Look at `files` for what looks like personal data (SITE-090).
///
/// `private_folders` are the folders whose every file is personal data (the address books, the
/// ticket folder, [`crate::site_export::rules::private_folders`]); a file in one is a finding by its
/// place. A note of an imported kind (mail, event, post, chat, ticket, contact) is a finding of its
/// own, and so is every file that is not text in a folder of such notes (their attachments).
/// Findings come in the order of the files, and in the order of the lines in a file.
pub fn scan_files(files: &[ScanFile], private_folders: &[String]) -> Vec<Finding> {
    let imported = |f: &ScanFile| f.text.as_deref().and_then(crate::site_export::rules::note_type).is_some_and(|t| crate::site_export::rules::PRIVATE_TYPES.contains(&t.as_str()));
    // the folders of imported notes: their other files are attachments
    let mut dirs: Vec<&str> = files.iter().filter(|f| is_note(&f.path) && imported(f)).map(|f| dir_of(&f.path)).filter(|d| !d.is_empty()).collect();
    // a ticket note of the Zammad sync is in `<folder>/<YYYY>/<MM>/` and its files are in `<folder>/data/…` (ZAM-050, ZAM-053):
    // the whole ticket folder holds attachments of personal data
    let zammad: Vec<&str> = files.iter().filter(|f| is_note(&f.path) && f.text.as_deref().and_then(crate::site_export::rules::note_type).as_deref() == Some("zammad-ticket")).filter_map(|f| month_folder_root(dir_of(&f.path))).collect();
    dirs.extend(zammad);
    dirs.sort_unstable();
    dirs.dedup();
    let mut out = Vec::new();
    let mut add = |f: &ScanFile, kind: Kind, line: usize, preview: String, id: String| out.push(Finding { path: f.path.clone(), kind, line, preview, id, stamp: f.stamp });
    for f in files {
        let in_private = private_folders.iter().any(|d| below(&f.path, d));
        let Some(text) = f.text.as_deref() else {
            if in_private || dirs.iter().any(|d| below(&f.path, d)) {
                add(f, Kind::Attachment, 0, "a file next to imported notes or in a folder of personal data".into(), "attachment".into());
            }
            continue;
        };
        if is_note(&f.path) {
            if in_private || imported(f) {
                add(f, Kind::ImportedNote, 0, crate::site_export::rules::note_type(text).map_or_else(|| "a note in a folder of personal data".to_string(), |t| format!("type: {t}")), "imported".into());
            }
            if let Some((line, keys)) = contact(text) {
                add(f, Kind::Contact, line, keys, "contact".into());
            }
        }
        let lines: Vec<&str> = text.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let mut hits = detect::line(l);
            hits.extend(detect::address_de(l, lines.get(i + 1).copied().unwrap_or("")));
            for h in hits {
                add(f, h.kind, i + 1, shorten(l, &h.text), format!("{}:{}", h.kind.key(), digest(&h.normal)));
            }
        }
    }
    // the same thing twice on one line is one finding
    out.dedup();
    out
}

/// Whether [`scan_vault`] reads a file for what it says (a text file of up to 4 MB) and not only for the place it
/// lies in. A caller that must not send what it could not read (CHAT-526) asks this before it relies on the result.
pub fn reads_content(rel: &Path, len: u64) -> bool {
    let ext = rel.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    TEXT.contains(&ext.as_str()) && len <= MAX_TEXT
}

/// [`scan_files`] for files of the vault at `root`: `rels` are the paths in the vault. A file with
/// a text extension (up to 4 MB) is read, any other file is looked at by its place only; a file
/// that cannot be read is skipped.
pub fn scan_vault(root: &Path, rels: &[&Path], private_folders: &[String]) -> Vec<Finding> {
    let files: Vec<ScanFile> = rels
        .iter()
        .filter_map(|rel| {
            let path = rel_to_string(rel);
            let full = root.join(rel);
            let len = std::fs::metadata(&full).ok()?.len();
            if reads_content(rel, len) {
                Some(ScanFile::text(&path, crate::fsutil::read_to_string(&full).ok()?))
            } else {
                Some(ScanFile::other(&path, len))
            }
        })
        .collect();
    scan_files(&files, private_folders)
}
