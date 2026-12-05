//! The one-time import of a DokuWiki (IMP-088 to IMP-098, #866, [xwiki-evaluation](../docs/xwiki-evaluation.md)): the `data/`
//! folder of a DokuWiki, as a tar or a folder, becomes a folder of notes in the vault, its media files go to the media folder
//! of the vault (VAULT-053), and a report note says what could not be converted. It is the first step of the way DokuWiki → Shale
//! → XWiki.
//!
//! - [`source`] reads the source as hostile input (bounded, no link, no path out of the folder).
//! - [`names`] makes note paths, page ids and the relative link targets of DokuWiki.
//! - [`syntax`] and [`inline`] convert the text of a page.
//! - This file plans the whole import in memory ([`plan`]) and writes it all at once ([`write`]): nothing is in the vault until
//!   everything was converted, and nothing already there is replaced.

pub mod inline;
pub mod names;
pub mod source;
pub mod syntax;

#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod inline_tests;
#[cfg(test)]
mod syntax_tests;

use crate::vault::rel_to_string;
use inline::{Cx, Finding, MediaLink};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// What the import found that the person should know about, for the report note and the command's output.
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

struct PlannedNote {
    /// from the vault root, `/` between the parts, with `.md`
    rel: String,
    text: String,
}

struct PlannedMedia {
    from: PathBuf,
    /// from the vault root
    rel: String,
}

/// An import that is ready to be written: everything converted, nothing written.
pub struct Plan {
    /// the import folder from the vault root
    pub folder: PathBuf,
    notes: Vec<PlannedNote>,
    media: Vec<PlannedMedia>,
    pub report: Report,
    /// kept so the unpacked archive lives until the media are copied
    _loaded: source::Loaded,
}

impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plan").field("folder", &self.folder).field("notes", &self.notes.len()).field("media", &self.media.len()).finish()
    }
}

impl Plan {
    /// The notes that will be made (their paths from the vault root).
    #[cfg(test)]
    pub fn note_paths(&self) -> Vec<&str> {
        self.notes.iter().map(|n| n.rel.as_str()).collect()
    }

    /// The media files that will be made (their paths from the vault root).
    #[cfg(test)]
    pub fn media_paths(&self) -> Vec<&str> {
        self.media.iter().map(|m| m.rel.as_str()).collect()
    }
}

/// Read the DokuWiki at `source` and convert it for the folder `folder` of the vault at `vault_root`. Reads only; fails when
/// the source is refused or the folder is there already (an import never replaces anything).
pub fn plan(source: &Path, vault_root: &Path, folder: &Path) -> Result<Plan, String> {
    if folder.as_os_str().is_empty() {
        return Err("the import needs a folder of its own (name a new folder, not the vault itself)".into());
    }
    if vault_root.join(folder).exists() {
        return Err(format!("the folder “{}” is in the vault already: choose a folder that is not there, so that nothing is replaced", rel_to_string(folder)));
    }
    let loaded = source::load(source)?;
    let today = crate::time::civil_from_days(crate::time::today());
    let folder_rel = rel_to_string(folder);
    let root_name = folder.file_name().and_then(|n| n.to_str()).unwrap_or("DokuWiki").to_string();
    let ids: Vec<String> = loaded.pages.iter().map(|p| p.id.clone()).collect();
    let (paths, renamed) = names::note_paths(&ids, &loaded.names.start, &root_name);
    let pages: HashMap<String, String> = paths.iter().map(|(id, p)| (id.clone(), format!("{folder_rel}/{p}"))).collect();
    // the media files: where they go, and under which name
    let media_dir = crate::media::MediaFolder::load(vault_root).rel_dir(today);
    let media_rel = rel_to_string(&media_dir);
    let mut media_links: HashMap<String, MediaLink> = HashMap::new();
    let mut planned_media = Vec::new();
    let mut taken: std::collections::HashSet<String> = std::collections::HashSet::new();
    for m in &loaded.media {
        let base = names::file_name(&m.id.replace(':', "-"));
        let (stem, ext) = match base.rfind('.') {
            Some(dot) if dot > 0 => (base[..dot].to_string(), base[dot..].to_string()),
            _ => (base.clone(), String::new()),
        };
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name.to_lowercase()) || vault_root.join(&media_dir).join(&name).exists() {
            name = format!("{stem} {n}{ext}");
            n += 1;
        }
        taken.insert(name.to_lowercase());
        let rel = format!("{media_rel}/{name}");
        media_links.insert(m.id.clone(), MediaLink { path: rel.clone(), image: crate::media::is_image(Path::new(&name)) });
        planned_media.push(PlannedMedia { from: m.path.clone(), rel });
    }
    // the pages
    let mut report = Report { pages: loaded.pages.len(), media: planned_media.len(), notes: loaded.notes.clone(), plugins: loaded.plugins.clone(), renamed, ..Report::default() };
    let mut notes = Vec::new();
    for page in &loaded.pages {
        let cx = Cx { id: &page.id, names: &loaded.names, pages: &pages, media: &media_links, interwiki: &loaded.interwiki };
        let converted = syntax::convert(&page.text, &cx);
        for f in &converted.findings {
            let (map, what) = match f {
                Finding::Unknown(w) => (&mut report.unknown, w),
                Finding::Lossy(w) => (&mut report.lossy, w),
                Finding::Broken(w) => (&mut report.broken, w),
            };
            let on = map.entry(what.clone()).or_default();
            if !on.contains(&page.id) {
                on.push(page.id.clone());
            }
        }
        if names::is_start(&page.id, &loaded.names.start) {
            report.folder_notes += 1;
        }
        let rel = format!("{}.md", pages[&page.id]);
        notes.push(PlannedNote { rel, text: note_text(&page.id, loaded.changes.get(&page.id), &converted) });
    }
    // the report is a note of the folder too
    let report_rel = format!("{folder_rel}/DokuWiki import report.md");
    let report_text = report_note(&report, &pages, source);
    notes.push(PlannedNote { rel: report_rel, text: report_text });
    Ok(Plan { folder: folder.to_path_buf(), notes, media: planned_media, report, _loaded: loaded })
}

/// The date of seconds since 1970 as `YYYY-MM-DD`.
fn date_of(secs: i64) -> String {
    let (y, m, d) = crate::time::civil_from_days(secs.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// A note: the properties that say where it came from, then the converted text.
fn note_text(id: &str, changes: Option<&source::Changes>, page: &syntax::Converted) -> String {
    let mut front = format!("dokuwiki: {}\n", crate::import::yaml(id));
    if let Some(c) = changes {
        if let Some(t) = c.created {
            front.push_str(&format!("created: {}\n", date_of(t)));
        }
        if let Some(t) = c.modified {
            front.push_str(&format!("modified: {}\n", date_of(t)));
        }
        if let Some(a) = &c.author {
            front.push_str(&format!("author: {}\n", crate::import::yaml(a)));
        }
    }
    if !page.tags.is_empty() {
        front.push_str(&format!("tags:{}\n", crate::import::list(&page.tags)));
    }
    format!("---\n{front}---\n\n{}", page.body)
}

/// At most this many pages are named for one finding in the report note.
const NAMED: usize = 25;

fn report_note(r: &Report, pages: &HashMap<String, String>, source: &Path) -> String {
    let link = |id: &str| pages.get(id).map_or_else(|| format!("`{id}`"), |p| format!("[[{p}|{id}]]"));
    let mut t = String::new();
    t.push_str("---\ntype: import-report\n---\n\n# DokuWiki import report\n\n");
    t.push_str(&format!("Imported from `{}`: {} pages ({} of them folder notes), {} media files.\n\n", source.file_name().and_then(|n| n.to_str()).unwrap_or("the source"), r.pages, r.folder_notes, r.media));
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
                Some(full) => t.push_str(&format!("- `{id}` → [[{full}]]\n")),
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

/// Write the planned import into the vault at `vault_root`: the notes into the import folder, the media files into the media
/// folder. It is all or nothing: everything is first written into a hidden folder of the vault, then renamed into place; when a
/// step fails, what was already put in place is removed again. A name that exists is never replaced.
pub fn write(plan: &Plan, vault_root: &Path) -> Result<(), String> {
    let stage = stage_folder(vault_root)?;
    let result = write_staged(plan, vault_root, &stage);
    let _ = std::fs::remove_dir_all(&stage);
    if let Some(parent) = stage.parent() {
        // the hidden folder of the stages goes when no other import uses it
        let _ = std::fs::remove_dir(parent);
    }
    result
}

fn stage_folder(vault_root: &Path) -> Result<PathBuf, String> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let base = vault_root.join(".shale").join("import-stage");
    // a link at `.shale` or in the media folders below leads out of the vault: nothing is made or placed behind it (SEC-047)
    crate::vault::write_path(vault_root, &base).map_err(|e| format!("{} could not be made ({e})", base.display()))?;
    std::fs::create_dir_all(&base).map_err(|e| format!("{} could not be made ({e})", base.display()))?;
    for _ in 0..1000 {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = base.join(format!("dokuwiki-{nanos}-{n}"));
        if std::fs::create_dir(&dir).is_ok() {
            return Ok(dir);
        }
    }
    Err("no free folder for the import".into())
}

fn write_staged(plan: &Plan, vault_root: &Path, stage: &Path) -> Result<(), String> {
    let folder_rel = rel_to_string(&plan.folder);
    let notes_stage = stage.join("notes");
    for n in &plan.notes {
        let below = n.rel.strip_prefix(&format!("{folder_rel}/")).ok_or("a note outside the import folder")?;
        let to = notes_stage.join(Path::new(below));
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{} could not be made ({e})", parent.display()))?;
        }
        crate::fsutil::create_new(&to, n.text.as_bytes()).map_err(|e| format!("{} could not be written ({e})", to.display()))?;
    }
    let media_stage = stage.join("media");
    std::fs::create_dir_all(&media_stage).map_err(|e| format!("{} could not be made ({e})", media_stage.display()))?;
    for (i, m) in plan.media.iter().enumerate() {
        crate::fsutil::copy_new(&m.from, &media_stage.join(i.to_string())).map_err(|e| format!("{} could not be copied ({e})", m.from.display()))?;
    }
    // in place: the folder of the notes first, then each media file; a failure removes what was put in place
    let dest = vault_root.join(&plan.folder);
    crate::vault::write_path(vault_root, &dest).map_err(|e| format!("the folder “{folder_rel}” could not be made ({e})"))?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{} could not be made ({e})", parent.display()))?;
    }
    crate::fsutil::rename_noreplace(&notes_stage, &dest).map_err(|e| format!("the folder “{folder_rel}” could not be made ({e})"))?;
    let mut placed: Vec<PathBuf> = Vec::new();
    for (i, m) in plan.media.iter().enumerate() {
        let to = vault_root.join(Path::new(&m.rel));
        let moved = crate::vault::write_path(vault_root, &to).map(|_| ()).and_then(|()| to.parent().map_or(Ok(()), std::fs::create_dir_all)).and_then(|()| crate::fsutil::rename_noreplace(&media_stage.join(i.to_string()), &to));
        match moved {
            Ok(()) => placed.push(to),
            Err(e) => {
                for p in placed {
                    let _ = std::fs::remove_file(p);
                }
                let _ = std::fs::remove_dir_all(&dest);
                return Err(format!("{} could not be placed ({e}); nothing was imported", m.rel));
            }
        }
    }
    Ok(())
}
