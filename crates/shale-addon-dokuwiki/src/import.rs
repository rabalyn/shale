//! The whole import in memory (IMP-088 to IMP-098, EXT-146): the folder the host handed over becomes **proposals**: a note for each
//! page and for the report, and a file for each media file (copied into the run's output folder, which the host takes from there).
//! Nothing is written to the vault and nothing here knows where the notes will be: the paths are below the import folder.

use crate::inline::{Cx, Finding};
use crate::report::{report_note, Report, REPORT_PATH};
use crate::source::{self, Changes, Limits};
use crate::syntax::{self, Converted};
use crate::{names, ID};
use sha2::{Digest, Sha256};
use shale_source_protocol::{BlobHandle, ImporterSummary, Property, PropertyValue, Proposal};
use shale_tzrule::civil_from_days;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::Path;

#[derive(Debug)]
/// What a run gives the host: every proposal in order (the notes by page id, the report last, the media after them) and what to say.
pub struct Proposals {
    pub entries: Vec<Proposal>,
    pub summary: ImporterSummary,
}

/// What a run asks of its caller: whether the person cancelled, and a place to say how far it is.
pub trait Run {
    fn cancelled(&self) -> bool;
    fn progress(&mut self, step: &str);
}

/// Read the DokuWiki in `input`, convert it for the import folder named `folder_name` and put the media files into `output`.
///
/// `left_out` are the links of an archive that the host did not make and that lay in what is read (EXT-145): the report says them.
pub fn convert(input: &Path, output: &Path, folder_name: &str, source_name: &str, left_out: &[String], run: &mut dyn Run) -> Result<Proposals, String> {
    convert_within(input, output, folder_name, source_name, left_out, run, Limits::DEFAULT)
}

/// [`convert`] with the limits of IMP-112 as a parameter.
pub(crate) fn convert_within(input: &Path, output: &Path, folder_name: &str, source_name: &str, left_out: &[String], run: &mut dyn Run, limits: Limits) -> Result<Proposals, String> {
    let mut loaded = source::load_within(input, limits)?;
    loaded.archive_links(left_out);
    let ids: Vec<String> = loaded.pages.iter().map(|p| p.id.clone()).collect();
    let (pages, renamed) = names::note_paths(&ids, &loaded.names.start, if folder_name.is_empty() { "DokuWiki" } else { folder_name });
    let media_ids: HashSet<String> = loaded.media.iter().map(|m| m.id.clone()).collect();
    let mut report = Report { pages: loaded.pages.len(), media: loaded.media.len(), notes: loaded.notes.clone(), plugins: loaded.plugins.clone(), renamed, left_out: std::mem::take(&mut loaded.left_out), ..Report::default() };
    let mut entries = Vec::new();
    run.progress(&format!("converting {} pages", loaded.pages.len()));
    // each source text is dropped when its note is made, so that a page is not held twice (IMP-112)
    for page in std::mem::take(&mut loaded.pages) {
        if run.cancelled() {
            return Err("cancelled".into());
        }
        let cx = Cx { id: &page.id, names: &loaded.names, pages: &pages, media: &media_ids, interwiki: &loaded.interwiki };
        let converted = syntax::convert(&page.text, &cx);
        note_findings(&mut report, &page.id, &converted);
        if names::is_start(&page.id, &loaded.names.start) {
            report.folder_notes += 1;
        }
        let path = format!("{}.md", pages[&page.id]);
        let (text, text_blob) = text_or_blob(converted.body.as_str(), output, entries.len())?;
        entries.push(Proposal::Note { name_hint: pages[&page.id].rsplit('/').next().unwrap_or("").to_string(), properties: properties(&page.id, loaded.changes.get(&page.id), &converted), text, text_blob, path });
    }
    // the report is a note of the folder too; a long one is a file of the output folder like every long note (IMP-109)
    let (text, text_blob) = text_or_blob(&report_note(&report, &pages, source_name), output, entries.len())?;
    entries.push(Proposal::Note {
        path: REPORT_PATH.to_string(),
        name_hint: REPORT_PATH.trim_end_matches(".md").to_string(),
        text,
        properties: vec![Property { key: "type".into(), value: PropertyValue::Text("import-report".into()) }],
        text_blob,
    });
    run.progress(&format!("copying {} media files", loaded.media.len()));
    let media_dir = output.join("media");
    std::fs::create_dir_all(&media_dir).map_err(|e| format!("{} could not be made ({e})", media_dir.display()))?;
    for (i, m) in loaded.media.iter().enumerate() {
        if run.cancelled() {
            return Err("cancelled".into());
        }
        let (size, sha256) = copy_hashed(&m.path, &media_dir.join(i.to_string()))?;
        entries.push(Proposal::File { media_id: m.id.clone(), blob: BlobHandle { path: format!("media/{i}"), size, sha256 } });
    }
    Ok(Proposals { entries, summary: report.summary() })
}

/// The longest text that travels in a message: a longer one is a file of the output folder (a line of the protocol is at most 1 MiB).
pub const MAX_INLINE_TEXT: usize = 256 * 1024;

/// `text` itself, or when it is long an empty text and the file of the output folder that holds it.
fn text_or_blob(text: &str, output: &Path, n: usize) -> Result<(String, Option<BlobHandle>), String> {
    if text.len() <= MAX_INLINE_TEXT {
        return Ok((text.to_string(), None));
    }
    let dir = output.join("notes");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{} could not be made ({e})", dir.display()))?;
    let file = dir.join(n.to_string());
    // (whole or not at all, by the file crate that the program uses too, #1366)
    shale_fsio::write_atomic(&file, text.as_bytes()).map_err(|e| format!("{} could not be written ({e})", file.display()))?;
    let hex: String = Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    Ok((String::new(), Some(BlobHandle { path: format!("notes/{n}"), size: text.len() as u64, sha256: hex })))
}

/// Copy `from` to the new file `to` and say its size and SHA-256 (64 lowercase hex digits). The file appears whole or not at all and never over a file that
/// is there; it is not synced to disk (the output folder is the run's own: the host takes it whole or the run is made again, #1366).
fn copy_hashed(from: &Path, to: &Path) -> Result<(u64, String), String> {
    let mut reader = shale_fsio::open_read(from).map_err(|e| format!("{} cannot be read ({e})", from.display()))?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    shale_fsio::create_new_scratch_with(to, |writer| {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let n = reader.read(&mut buffer).map_err(|e| std::io::Error::new(e.kind(), format!("{} cannot be read ({e})", from.display())))?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
            writer.write_all(&buffer[..n])?;
            size += n as u64;
        }
        Ok(())
    })
    .map_err(|e| format!("{} could not be made ({e})", to.display()))?;
    let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((size, hex))
}

/// What the converter found on a page, for the report: each thing once, with the pages it is on.
fn note_findings(report: &mut Report, id: &str, converted: &Converted) {
    for f in &converted.findings {
        let (map, what) = match f {
            Finding::Unknown(w) => (&mut report.unknown, w),
            Finding::Lossy(w) => (&mut report.lossy, w),
            Finding::Broken(w) => (&mut report.broken, w),
        };
        let on = map.entry(what.clone()).or_default();
        if !on.iter().any(|p| p == id) {
            on.push(id.to_string());
        }
    }
}

/// The date of seconds since 1970 as `YYYY-MM-DD`.
fn date_of(secs: i64) -> String {
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// The properties of a note that say where it came from (IMP-095): the page id, then from `data/meta` when it is there the dates and
/// the author, then the tags.
fn properties(id: &str, changes: Option<&Changes>, page: &Converted) -> Vec<Property> {
    let mut out = vec![Property { key: ID.into(), value: PropertyValue::Text(id.to_string()) }];
    if let Some(c) = changes {
        if let Some(t) = c.created {
            out.push(Property { key: "created".into(), value: PropertyValue::Date(date_of(t)) });
        }
        if let Some(t) = c.modified {
            out.push(Property { key: "modified".into(), value: PropertyValue::Date(date_of(t)) });
        }
        if let Some(a) = &c.author {
            out.push(Property { key: "author".into(), value: PropertyValue::Text(a.clone()) });
        }
    }
    if !page.tags.is_empty() {
        out.push(Property { key: "tags".into(), value: PropertyValue::List(page.tags.clone()) });
    }
    out
}

/// The pages, for the paths of a test: the id of each page and the path of its note.
#[cfg(test)]
pub fn note_paths_of(entries: &[Proposal]) -> std::collections::HashMap<String, String> {
    entries
        .iter()
        .filter_map(|e| match e {
            Proposal::Note { path, properties, .. } => properties.iter().find(|p| p.key == ID).and_then(|p| if let PropertyValue::Text(id) = &p.value { Some((id.clone(), path.clone())) } else { None }),
            Proposal::File { .. } => None,
        })
        .collect()
}
