//! The personal-data check (SITE-090, ZAM-083): a scan of files for what looks like personal data,
//! run on this computer, offline, by plain rules. Publishing uses it before a site is pushed
//! (`site_export/publish.rs`); the push block of git sync uses the same function (#836).
//!
//! The entry points are [`scan_files_with`] (a list of files in memory) and [`scan_vault`] (files of a
//! vault on disk). What the person decided about a finding is remembered by [`Memory`] until the
//! file changes.

mod clean;
pub(crate) use clean::FILE as CLEAN_FILE;
mod detect;
mod known;
mod memory;
#[cfg(test)]
mod tests;

pub use known::{Known, KnownSource};
pub use memory::Memory;

use crate::markdown;
use crate::vault::{name_key, rel_to_string};
use std::collections::{HashMap, HashSet};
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
    /// the full name or the street address of a contact of the vault (SITE-100)
    KnownContact,
    /// a file that was not looked into to the end: too big, unreadable, or with too many findings (SITE-099)
    Unread,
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
            Kind::KnownContact => "name or address of a known contact",
            Kind::Unread => "file not checked to the end",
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
            Kind::KnownContact => "known",
            Kind::Unread => "unread",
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
    pub fn text(path: &str, mut text: String) -> ScanFile {
        // a byte order mark is no part of the text: the front matter is the first line, and the stamp is of the text that is looked at (#1479)
        crate::vault::strip_mark(&mut text);
        let stamp = crate::digest::fnv(&text);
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
    crate::digest::sha256(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Keys of a note's front matter that hold contact details.
const CONTACT_KEYS: [&str; 12] = ["email", "e-mail", "mail", "phone", "tel", "telephone", "mobile", "address", "birthday", "iban", "street", "city"];

/// The extensions of the files that are read as text.
const TEXT: [&str; 14] = ["md", "txt", "csv", "tsv", "vcf", "ics", "json", "html", "htm", "eml", "xml", "yaml", "yml", "org"];

/// The biggest file that is read as text.
const MAX_TEXT: u64 = crate::limits::MAX_PERSONAL_FILE_BYTES;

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

/// The pieces of a line the detectors look at, and whether a piece reaches the end of the line: a line of up to
/// [`crate::limits::MAX_PERSONAL_LINE_BYTES`] is one piece, a longer one is cut (at character boundaries) into pieces that overlap by
/// [`crate::limits::MAX_PERSONAL_PIECE_OVERLAP`], so that nothing that lies across a cut is missed and no single line takes long
/// (SITE-099, DEV-061).
fn pieces(line: &str) -> impl Iterator<Item = (&str, bool)> {
    let (max, overlap) = (crate::limits::MAX_PERSONAL_LINE_BYTES, crate::limits::MAX_PERSONAL_PIECE_OVERLAP);
    let mut start = 0;
    let mut done = line.is_empty();
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let mut end = (start + max).min(line.len());
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        let last = end == line.len();
        let piece = &line[start..end];
        if last {
            done = true;
        } else {
            let mut next = end - overlap;
            while !line.is_char_boundary(next) {
                next += 1;
            }
            start = next;
        }
        Some((piece, last))
    })
}

/// The text in Unicode normal form C: a name or a street written with a letter and a combining mark (usual in file names
/// from macOS) is the same as the one written with the single letter (SITE-100).
fn nfc(text: &str) -> std::borrow::Cow<'_, str> {
    use unicode_normalization::UnicodeNormalization;
    if text.is_ascii() {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned(text.nfc().collect())
    }
}

/// [`scan_files_with`] with no known contacts, for the tests: every check of the program knows the contacts (SITE-100).
#[cfg(test)]
pub fn scan_files(files: &[ScanFile], private_folders: &[String]) -> Vec<Finding> {
    scan_files_with(files, private_folders, &Known::default(), &mut |_| true).unwrap_or_default()
}

/// Look at `files` for what looks like personal data (SITE-090) and for the names and addresses of the `known` contacts (SITE-100).
///
/// `private_folders` are the folders whose every file is personal data (the address books, the
/// ticket folder, [`crate::publish_rules::rules::private_folders`]); a file in one is a finding by its
/// place. A note of an imported kind (mail, event, post, chat, ticket, contact) is a finding of its
/// own, and so is every file that is not text in a folder of such notes (their attachments). The path of every
/// file, its folder and file names, is looked at like a line of text. Findings come in the order of the files,
/// and in the order of the lines in a file; a file has at most [`crate::limits::MAX_PERSONAL_FINDINGS_PER_FILE`], then it
/// is a finding that it was not checked to the end.
///
/// `progress` is told the number of the file about to be looked at and returns false to stop: the answer is then None.
pub fn scan_files_with(files: &[ScanFile], private_folders: &[String], known: &Known, progress: &mut dyn FnMut(usize) -> bool) -> Option<Vec<Finding>> {
    let imported = |f: &ScanFile| f.text.as_deref().and_then(crate::note_types::type_value).is_some_and(|t| crate::publish_rules::rules::PRIVATE_TYPES.contains(&t.as_str()));
    // the folders of imported notes: their other files are attachments
    let mut dirs: Vec<&str> = files.iter().filter(|f| is_note(&f.path) && imported(f)).map(|f| dir_of(&f.path)).filter(|d| !d.is_empty()).collect();
    // a ticket note of the Zammad sync is in `<folder>/<YYYY>/<MM>/` and its files are in `<folder>/data/…` (ZAM-050, ZAM-053):
    // the whole ticket folder holds attachments of personal data
    let zammad: Vec<&str> = files.iter().filter(|f| is_note(&f.path) && f.text.as_deref().and_then(crate::note_types::type_value).as_deref() == Some("zammad-ticket")).filter_map(|f| month_folder_root(dir_of(&f.path))).collect();
    dirs.extend(zammad);
    dirs.sort_unstable();
    dirs.dedup();
    let mut out = Vec::new();
    for (index, f) in files.iter().enumerate() {
        if !progress(index) {
            return None;
        }
        let mut mine = scan_file(f, private_folders, &dirs, known, imported(f));
        if mine.len() > crate::limits::MAX_PERSONAL_FINDINGS_PER_FILE {
            mine.truncate(crate::limits::MAX_PERSONAL_FINDINGS_PER_FILE);
            mine.push(unread(&f.path, f.stamp, "more findings follow; the rest of the file was not listed"));
        }
        out.extend(mine);
    }
    // the same thing twice on one line is one finding
    out.dedup();
    Some(out)
}

/// The "path" of a finding about the whole check and no file (the contact list was too long): it has no note to open or exclude.
pub const VAULT_WIDE: &str = "(address books)";

/// The id of the finding that contact notes cannot be read ([`list_findings`]).
pub const UNREAD_CONTACTS_ID: &str = "unread-contacts";

/// The findings about the list of known contacts itself, not about a file (SITE-100): every check that uses the list adds them, for every file it
/// looks at, whatever the file is. One when the list was cut at its limit, so the names and addresses of the rest were not looked for (id `unread`); one for
/// all the notes of the address books that cannot be read, so the names and addresses in them were not looked for (id [`UNREAD_CONTACTS_ID`], its stamp
/// changes with the set of the notes and their files, #1544). Empty when the list is whole.
pub fn list_findings(known: &Known) -> Vec<Finding> {
    let mut out = Vec::new();
    if known.truncated {
        out.push(Finding {
            path: VAULT_WIDE.into(),
            kind: Kind::Unread,
            line: 0,
            preview: "more contacts than the check can hold: the names and addresses of the rest were not looked for".into(),
            id: "unread".into(),
            stamp: crate::digest::fnv(known.print()),
        });
    }
    if !known.unread.is_empty() {
        out.push(Finding { path: VAULT_WIDE.into(), kind: Kind::Unread, line: 0, preview: unread_contacts_words(&known.unread), id: UNREAD_CONTACTS_ID.into(), stamp: known.unread_stamp });
    }
    out
}

/// "1 contact note cannot be read (People/Anna.md): its names and addresses were not looked for": at most three notes are named.
fn unread_contacts_words(paths: &[String]) -> String {
    let named = paths.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", ");
    match paths.len() {
        1 => format!("1 contact note cannot be read ({named}): its names and addresses were not looked for"),
        n if n <= 3 => format!("{n} contact notes cannot be read ({named}): their names and addresses were not looked for"),
        n => format!("{n} contact notes cannot be read ({named} and {} more): their names and addresses were not looked for", n - 3),
    }
}

/// The finding for a file that was not looked into to the end.
fn unread(path: &str, stamp: u64, why: &str) -> Finding {
    Finding { path: path.to_string(), kind: Kind::Unread, line: 0, preview: why.to_string(), id: "unread".into(), stamp }
}

/// The findings of one file (the walk of a file that is full of findings stops a little after the limit).
fn scan_file(f: &ScanFile, private_folders: &[String], dirs: &[&str], known: &Known, imported: bool) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |kind: Kind, line: usize, preview: String, id: String| out.push(Finding { path: f.path.clone(), kind, line, preview, id, stamp: f.stamp });
    // the folder and file names: an address or a known name in them is published with the file
    let mut seen_in_name = HashSet::new();
    for (piece, _) in pieces(&f.path) {
        let piece = nfc(piece);
        let mut hits = detect::line(&piece);
        hits.extend(known.find(&piece));
        for h in hits {
            if seen_in_name.insert((h.kind.key(), h.normal.clone())) {
                add(h.kind, 0, shorten(&piece, &h.text), format!("{}:{}", h.kind.key(), digest(&h.normal)));
            }
        }
    }
    let in_private = private_folders.iter().any(|d| below(&f.path, d));
    let Some(text) = f.text.as_deref() else {
        if in_private || dirs.iter().any(|d| below(&f.path, d)) {
            add(Kind::Attachment, 0, "a file next to imported notes or in a folder of personal data".into(), "attachment".into());
        }
        return out;
    };
    if is_note(&f.path) {
        if in_private || imported {
            add(Kind::ImportedNote, 0, crate::note_types::type_value(text).map_or_else(|| "a note in a folder of personal data".to_string(), |t| format!("type: {t}")), "imported".into());
        }
        if let Some((line, keys)) = contact(text) {
            add(Kind::Contact, line, keys, "contact".into());
        }
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut count = 0;
    for (i, l) in lines.iter().enumerate() {
        // a finding that lies in the overlap of two pieces of a long line comes twice and is listed once
        let mut seen = HashSet::new();
        for (piece, last) in pieces(l) {
            let piece = nfc(piece);
            let next = if last { nfc(lines.get(i + 1).copied().unwrap_or("")) } else { std::borrow::Cow::Borrowed("") };
            let mut hits = detect::line(&piece);
            hits.extend(detect::address_de(&piece, &next));
            hits.extend(known.find(&piece));
            for h in hits {
                if seen.insert((h.kind.key(), h.normal.clone())) {
                    add(h.kind, i + 1, shorten(&piece, &h.text), format!("{}:{}", h.kind.key(), digest(&h.normal)));
                    count += 1;
                }
            }
        }
        if count > crate::limits::MAX_PERSONAL_FINDINGS_PER_FILE {
            break;
        }
    }
    out
}

/// The text of a file for a check, the one reader of the personal-data check, the push guard and the chat's file check (#1487): a note
/// (`.md`) as the vault reads it, [`crate::vault::decode_note`] (UTF-8, or a single-byte set; UTF-16, damaged UTF-8 and NUL bytes are no text of a note);
/// another text file (up to 4 MB) as valid UTF-8 without NUL bytes, else by [`Charset::detect`] as UTF-16 or a single-byte set, never as a single-byte
/// set when it is damaged UTF-8. The reason when it cannot be read: such a file is "not looked into", never treated as checked and never as clean.
/// The mark of UTF-8 in a file that is no note stays in the text: [`ScanFile::text`] takes it off.
pub fn file_text(path: &str, bytes: &[u8]) -> Result<String, String> {
    use crate::encoding::Charset;
    if is_note(path) {
        return crate::vault::decode_note(bytes.to_vec()).map(|(text, _)| text);
    }
    if bytes.len() as u64 > MAX_TEXT {
        return Err("bigger than 4 MB".to_string());
    }
    let text = if let Ok(text) = std::str::from_utf8(bytes) {
        text.to_string()
    } else {
        match Charset::detect(bytes) {
            None => return Err("not text (NUL bytes or UTF-32)".to_string()),
            Some(set @ (Charset::Utf16Le | Charset::Utf16Be)) => {
                let le = set == Charset::Utf16Le;
                let mark: &[u8] = if le { &[0xff, 0xfe] } else { &[0xfe, 0xff] };
                let body = bytes.strip_prefix(mark).unwrap_or(bytes);
                Charset::decode_utf16(body, le).ok_or_else(|| "not valid UTF-16".to_string())?
            }
            Some(set) if set.is_single_byte() => match Charset::damaged_utf8(bytes) {
                Some(at) => return Err(format!("damaged UTF-8 (byte {at})")),
                None => set.decode_single(bytes),
            },
            Some(_) => return Err("not valid UTF-8".to_string()),
        }
    };
    if text.contains('\0') {
        return Err("not text (NUL bytes)".to_string());
    }
    Ok(text)
}

/// What tells a file that could not be read as text from another one of the same length: the start of the SHA-256 of its bytes. A decision "allowed"
/// about such a file (a finding of kind [`Kind::Unread`]) is bound to it and does not hold for a changed file (#1487).
pub fn bytes_stamp(bytes: &[u8]) -> u64 {
    let sum = crate::digest::sha256(bytes);
    sum.first_chunk::<8>().map_or(0, |b| u64::from_be_bytes(*b))
}

/// Whether [`scan_vault`] reads a file for what it says (a text file of up to 4 MB) and not only for the place it
/// lies in. A caller that must not send what it could not read (CHAT-526) asks this before it relies on the result.
pub fn reads_content(rel: &Path, len: u64) -> bool {
    is_text_name(rel) && len <= MAX_TEXT
}

/// Whether a file's extension says it is text, which the check reads (SITE-099): notes, tables, mail, calendars, markup.
pub fn is_text_name(rel: &Path) -> bool {
    let ext = rel.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    TEXT.contains(&ext.as_str())
}

/// [`scan_files_with`] for files of the vault at `root`: `rels` are the paths in the vault. A file with a text
/// extension (up to 4 MB) is read, any other file is looked at by its place and its name only (a picture or a PDF is not
/// looked into); a text file that is too big or cannot be read is a finding of its own (it was not checked). A file whose
/// text was found clean before and has not changed is not scanned again (SITE-099).
///
/// `progress(done, total)` is called as the work goes on and returns false to stop: the answer is then None.
///
/// `save` says whether the list of clean notes is written to the vault's `.shale` folder afterwards; a dry run does not
/// (SITE-101): it changes nothing of the vault.
pub fn scan_vault(root: &Path, rels: &[&Path], private_folders: &[String], known: &Known, save: bool, progress: &mut dyn FnMut(usize, usize) -> bool) -> Option<Vec<Finding>> {
    let rules = clean::rules_key(known.print(), private_folders);
    let mut clean = clean::Clean::load(root, &rules);
    let paths: Vec<String> = rels.iter().map(|r| rel_to_string(r)).collect();
    let total = paths.len() * 2;
    let mut files: Vec<ScanFile> = Vec::new();
    let mut hashes: Vec<(String, String)> = Vec::new();
    let mut unreadable: Vec<Finding> = Vec::new();
    for (i, (rel, path)) in rels.iter().zip(&paths).enumerate() {
        if !progress(i, total) {
            return None;
        }
        let full = root.join(rel);
        let len = match std::fs::metadata(&full) {
            Ok(m) => m.len(),
            // a file that is gone since the list was made is no file; one that cannot be looked at is not checked (#1487)
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                unreadable.push(unread(path, 0, "the file could not be looked at: not looked into"));
                files.push(ScanFile::other(path, 0));
                continue;
            }
        };
        if !is_text_name(rel) {
            files.push(ScanFile::other(path, len));
        } else if len > MAX_TEXT {
            unreadable.push(unread(path, len, "a text file bigger than 4 MB: not looked into"));
            files.push(ScanFile::other(path, len));
        } else {
            match crate::limits::read_capped(&full, MAX_TEXT) {
                Ok(bytes) => {
                    let hash = crate::digest::sha256_hex(&bytes);
                    if clean.is_clean(path, &hash) {
                        continue;
                    }
                    match file_text(path, &bytes) {
                        Ok(text) => {
                            files.push(ScanFile::text(path, text));
                            hashes.push((path.clone(), hash));
                        }
                        // not read as text: held as "not looked into", bound to these bytes, and never remembered as clean (#1487)
                        Err(why) => {
                            let stamp = bytes_stamp(&bytes);
                            unreadable.push(unread(path, stamp, &format!("the file cannot be read as text ({why}): not looked into")));
                            files.push(ScanFile::other(path, stamp));
                        }
                    }
                }
                Err(_) => {
                    unreadable.push(unread(path, len, "the file could not be read: not looked into"));
                    files.push(ScanFile::other(path, len));
                }
            }
        }
    }
    let n = paths.len();
    let count = files.len().max(1);
    let mut found = scan_files_with(&files, private_folders, known, &mut |j| progress(n + j * n / count, total))?;
    found.extend(unreadable);
    let with_findings: HashSet<&str> = found.iter().map(|f| f.path.as_str()).collect();
    for (path, hash) in &hashes {
        if !with_findings.contains(path.as_str()) {
            clean.set(path, hash);
        }
    }
    clean.keep_only(&paths.iter().cloned().collect());
    if save {
        clean.save(root);
    }
    // the contact list was cut at its limit, or notes of it cannot be read: the names were not looked for, and the person is told (SITE-100)
    found.extend(list_findings(known));
    // in the order of the files, and in the order of the file's own findings
    let order: HashMap<&str, usize> = paths.iter().enumerate().map(|(i, p)| (p.as_str(), i)).collect();
    found.sort_by_key(|f| order.get(f.path.as_str()).copied().unwrap_or(usize::MAX));
    Some(found)
}
