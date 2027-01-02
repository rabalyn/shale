//! Writing what an importer proposed (EXT-147, IMP-094, IMP-098): the host names every note and file, makes the text inert and the
//! references links, and writes it all at once or not at all.
//!
//! [`plan`] needs only the vault's path: it checks the new folder and every name the helper sent (the check is the host's, none of it
//! is trusted to the helper: ADDON-003, VAULT-026), names the media (the media folder as it is set, `-` for `:`, ` 2`, ` 3` on a clash,
//! never replaced), and builds the text of every note. It writes nothing; it reads a file of the vault only to prove a copy of a media file that is
//! linked instead of written (IMP-101). [`write`] puts the notes and files into a hidden folder
//! of the vault (`.shale/import-stage/`), renames the folder of the notes into place and then each media file, takes back what it put in
//! place when a step fails (only what nobody changed since, [`crate::media::take_back`]), and removes the staging folder in every case.

use super::inert::inert_text;
use super::refs::{resolve, MediaTarget, Targets};
use super::run::Collected;
use crate::fsutil::{portable_name, portable_problems, MADE_NAME_MAX};
use crate::media::dedup::Reuse;
use crate::media::take_back::{self, Put};
use crate::remote_text::plain_name;
use crate::vault::rel_to_string;
use shale_source_protocol::{ImporterSummary, Property, PropertyValue};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

struct PlannedNote {
    /// from the vault root, `/` between the parts, with `.md`
    rel: String,
    text: String,
}

struct PlannedMedia {
    from: PathBuf,
    /// what the importer said of the file, checked again on the bytes that are copied (EXT-482)
    size: u64,
    sha256: String,
    /// from the vault root
    rel: String,
}

/// An import that is ready to be written: every name chosen, nothing written.
pub struct Plan {
    /// the import folder from the vault root
    pub folder: PathBuf,
    notes: Vec<PlannedNote>,
    media: Vec<PlannedMedia>,
    /// what to tell the person, made one plain line each (EXT-116)
    pub summary: ImporterSummary,
}

impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plan").field("folder", &self.folder).field("notes", &self.notes.len()).field("media", &self.media.len()).finish()
    }
}

impl Plan {
    /// How many notes and media files will be made.
    pub fn counts(&self) -> (usize, usize) {
        (self.notes.len(), self.media.len())
    }

    /// The media files that will be made (their paths from the vault root).
    #[cfg(test)]
    pub fn media_paths(&self) -> Vec<&str> {
        self.media.iter().map(|m| m.rel.as_str()).collect()
    }
}

/// A value as a YAML double-quoted scalar on one line (EXT-096's scalar rule).
fn quoted(s: &str) -> String {
    format!("\"{}\"", plain_name(s).replace('\\', "\\\\").replace('"', "\\\""))
}

/// `YYYY-MM-DD` with digits only.
fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

/// The front matter of a note: one scalar or one block list for each property, in the order the helper sent them (EXT-146).
fn front_matter(properties: &[Property]) -> String {
    let mut lines = String::new();
    for p in properties {
        match &p.value {
            PropertyValue::Text(t) => lines.push_str(&format!("{}: {}\n", p.key, quoted(t))),
            PropertyValue::Date(d) if is_date(d) => lines.push_str(&format!("{}: {d}\n", p.key)),
            PropertyValue::Date(d) => lines.push_str(&format!("{}: {}\n", p.key, quoted(d))),
            PropertyValue::List(items) if !items.is_empty() => {
                lines.push_str(&format!("{}:", p.key));
                for i in items {
                    lines.push_str(&format!("\n  - {}", quoted(i)));
                }
                lines.push('\n');
            }
            PropertyValue::List(_) => {}
        }
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("---\n{lines}---\n\n")
    }
}

/// The path of a note as the helper named it, checked: below the import folder, with `.md`, every part a name that works on every system
/// and none hidden. Returns the path without `.md`.
fn note_path(path: &str) -> Result<&str, String> {
    let bare = path.strip_suffix(".md").ok_or_else(|| format!("the note {path:?} has no .md: refused"))?;
    for part in bare.split('/') {
        let problems = portable_problems(part, MADE_NAME_MAX);
        if part.is_empty() || part.starts_with('.') || part.trim() != part || !problems.is_empty() {
            return Err(format!("the note {path:?} has a name that does not work on every system ({}): refused", if problems.is_empty() { "empty or hidden".to_string() } else { problems.join("; ") }));
        }
    }
    Ok(bare)
}

/// The names of the media files: the media folder as it is set, the media id with `-` for `:`, ` 2`, ` 3` on a clash with another file of the
/// import or one that is there (VAULT-053, IMP-094).
fn name_media(c: &Collected, vault_root: &Path, reuse: &Reuse) -> (Vec<PlannedMedia>, HashMap<String, MediaTarget>) {
    let today = crate::time::civil_from_days(crate::time::today());
    let media_dir = crate::media::MediaFolder::load(vault_root).rel_dir(today);
    let media_rel = rel_to_string(&media_dir);
    let mut taken: HashSet<String> = HashSet::new();
    let (mut planned, mut targets) = (Vec::new(), HashMap::new());
    for f in &c.files {
        // a file the vault holds already is linked, not written again (IMP-099 to IMP-103): the link says the source's own name
        if let Some(existing) = crate::media::dedup::find(vault_root, &f.sha256, f.size, reuse) {
            let source_name = portable_name(f.media_id.rsplit(':').next().unwrap_or(&f.media_id), MADE_NAME_MAX);
            targets.insert(f.media_id.clone(), MediaTarget { path: rel_to_string(&existing), image: crate::media::is_image(&existing), name: source_name });
            continue;
        }
        let made = portable_name(&f.media_id.replace(':', "-"), MADE_NAME_MAX);
        let base = if made.is_empty() { "file".to_string() } else { made };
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
        targets.insert(f.media_id.clone(), MediaTarget { path: rel.clone(), image: crate::media::is_image(Path::new(&name)), name: name.clone() });
        planned.push(PlannedMedia { from: f.path.clone(), size: f.size, sha256: f.sha256.clone(), rel });
    }
    (planned, targets)
}

/// What the person is told, as plain one-line texts: the helper's words are untrusted like any other (EXT-116).
fn plain_summary(s: &ImporterSummary, notes: &[String]) -> ImporterSummary {
    let report = s.report.as_ref().filter(|r| notes.contains(r)).cloned();
    ImporterSummary { headline: plain_name(&s.headline), lines: s.lines.iter().map(|l| plain_name(l)).collect(), findings: s.findings, notes: s.notes.iter().map(|n| plain_name(n)).collect(), report }
}

/// Everything a run proposed as a plan for the new folder `folder` of the vault at `vault_root`: every check, every name, every text. Fails
/// when the folder is not new or a name is not one a platform can hold. Writes nothing. A media file whose bytes the vault holds already is
/// linked, not written again (IMP-102) only after the file of the vault was read and gave the hash (IMP-101): `reuse` says how it is looked for. The
/// command line and the importer's job read (`Reuse::Read`, neither is the window's thread); with `Reuse::Never` nothing of the vault is read.
pub fn plan(c: &Collected, vault_root: &Path, folder: &Path, reuse: &Reuse) -> Result<Plan, String> {
    if folder.as_os_str().is_empty() {
        return Err("the import needs a folder of its own (name a new folder, not the vault itself)".into());
    }
    if vault_root.join(folder).exists() {
        return Err(format!("the folder “{}” is in the vault already: choose a folder that is not there, so that nothing is replaced", rel_to_string(folder)));
    }
    let folder_rel = rel_to_string(folder);
    for part in folder_rel.split('/') {
        let problems = portable_problems(part, MADE_NAME_MAX);
        if !problems.is_empty() || part.starts_with('.') {
            return Err(format!("the folder name “{part}” does not work on every system ({}): choose another", if problems.is_empty() { "it is hidden".to_string() } else { problems.join("; ") }));
        }
    }
    // the names of the notes
    let mut paths: HashMap<String, String> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut rels = Vec::new();
    for n in &c.notes {
        let bare = note_path(&n.path)?;
        if !seen.insert(bare.to_lowercase()) {
            return Err(format!("the note {:?} is proposed twice (or twice with other capitals): refused", n.path));
        }
        paths.insert(bare.to_string(), format!("{folder_rel}/{bare}"));
        rels.push(format!("{folder_rel}/{}", n.path));
    }
    let (media, targets) = name_media(c, vault_root, reuse);
    let t = Targets { notes: &paths, media: &targets };
    let notes: Vec<PlannedNote> = c.notes.iter().zip(rels).map(|(n, rel)| PlannedNote { rel, text: format!("{}{}", front_matter(&n.properties), resolve(&inert_text(&n.text), &t)) }).collect();
    let summary = plain_summary(&c.summary, &c.notes.iter().map(|n| n.path.clone()).collect::<Vec<_>>());
    Ok(Plan { folder: folder.to_path_buf(), notes, media, summary })
}

/// Write the planned import into the vault at `vault_root`: the notes into the import folder, the media files into the media folder. It is
/// all or nothing: everything is first written into a hidden folder of the vault, then renamed into place; when a step fails, what was
/// already put in place is taken back; what another program changed or added there meanwhile stays and is named. A name that exists is never replaced. The caller holds the exclusive vault lock (CLI-013).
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

#[cfg(test)]
thread_local! {
    /// run once after everything is staged and before anything is put in place
    pub(super) static BEFORE_PLACE: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
}

fn stage_folder(vault_root: &Path) -> Result<PathBuf, String> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let base = vault_root.join(".shale").join("import-stage");
    // a link at `.shale` or in the media folders below leads out of the vault: nothing is made or placed behind it (SEC-047)
    crate::vault::write_path(vault_root, &base).map_err(|e| format!("{} could not be made ({e}); nothing was imported", base.display()))?;
    crate::fsutil::make_dirs_in(vault_root, &base).map_err(|e| format!("{} could not be made ({e})", base.display()))?;
    for _ in 0..1000 {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = base.join(format!("importer-{nanos}-{n}"));
        if std::fs::create_dir(&dir).is_ok() {
            return Ok(dir);
        }
    }
    Err("no free folder for the import".into())
}

/// Copy the file of an importer into the stage, from a handle that follows no link, and check the size and SHA-256 of the copy: what
/// a helper (or what is left of it) changed since the run looked at it refuses the whole import, before anything is in place (EXT-482).
fn stage_media(m: &PlannedMedia, to: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{} could not be copied ({e}); nothing was imported", m.from.display());
    let file = crate::fsutil::open_plain_file(&m.from).map_err(failed)?;
    crate::fsutil::copy_new_plain_from(&mut file.take(m.size.saturating_add(1)), to).map_err(failed)?;
    let (sha256, size) = crate::media::dedup::hash_file(to).map_err(failed)?;
    if size != m.size || sha256 != m.sha256 {
        return Err(format!("{} is not what the importer said it was (size or SHA-256 differ): refused, nothing was imported", m.from.display()));
    }
    Ok(())
}

fn write_staged(plan: &Plan, vault_root: &Path, stage: &Path) -> Result<(), String> {
    let folder_rel = rel_to_string(&plan.folder);
    let notes_stage = stage.join("notes");
    crate::fsutil::make_dirs_in(vault_root, &notes_stage).map_err(|e| format!("{} could not be made ({e})", notes_stage.display()))?;
    for n in &plan.notes {
        let below = n.rel.strip_prefix(&format!("{folder_rel}/")).ok_or("a note outside the import folder")?;
        let to = notes_stage.join(Path::new(below));
        if let Some(parent) = to.parent() {
            crate::fsutil::make_dirs_in(vault_root, parent).map_err(|e| format!("{} could not be made ({e})", parent.display()))?;
        }
        // a note that holds a NUL is never written (#1487)
        crate::vault::check_note_text(&n.text).map_err(|e| format!("{} could not be written ({e})", to.display()))?;
        crate::fsutil::create_new(&to, n.text.as_bytes()).map_err(|e| format!("{} could not be written ({e})", to.display()))?;
    }
    let media_stage = stage.join("media");
    crate::fsutil::make_dirs_in(vault_root, &media_stage).map_err(|e| format!("{} could not be made ({e})", media_stage.display()))?;
    for (i, m) in plan.media.iter().enumerate() {
        stage_media(m, &media_stage.join(i.to_string()))?;
    }
    #[cfg(test)]
    if let Some(meanwhile) = BEFORE_PLACE.take() {
        meanwhile(vault_root);
    }
    // in place: the folder of the notes first, then each media file; a failure removes what was put in place
    let dest = vault_root.join(&plan.folder);
    // (looked at again right before the notes are put in place: the vault may have gone during the run, DATA-050)
    crate::vault::write_path(vault_root, &dest).map_err(|e| format!("the folder “{folder_rel}” could not be made ({e}); nothing was imported"))?;
    if let Some(parent) = dest.parent() {
        crate::fsutil::make_dirs_in(vault_root, parent).map_err(|e| format!("{} could not be made ({e})", parent.display()))?;
    }
    crate::fsutil::rename_noreplace(&notes_stage, &dest).map_err(|e| format!("the folder “{folder_rel}” could not be made ({e})"))?;
    let mut placed: Vec<Put> = Vec::new();
    for (i, m) in plan.media.iter().enumerate() {
        let to = vault_root.join(Path::new(&m.rel));
        let moved = crate::vault::write_path(vault_root, &to)
            .map(|_| ())
            .and_then(|()| to.parent().map_or(Ok(()), |d| crate::fsutil::make_dirs_in(vault_root, d)))
            .and_then(|()| crate::fsutil::rename_noreplace(&media_stage.join(i.to_string()), &to));
        match moved {
            Ok(()) => {
                // the file is listed in the index of the media, so the next import of these bytes links it (IMP-099)
                crate::media::dedup::record(vault_root, Path::new(&m.rel));
                placed.push(Put { path: to, size: m.size, sha256: m.sha256.clone() });
            }
            Err(e) => {
                let left = undo(plan, vault_root, placed);
                return Err(format!("{} could not be placed ({e}); {}", m.rel, take_back::words(&left, "nothing was imported")));
            }
        }
    }
    Ok(())
}

/// Take the notes of the plan and the media in `placed` out of the vault again: only what nobody changed since, and the folders of the
/// notes while they are empty (EXT-147). Returns what stays.
fn undo(plan: &Plan, vault_root: &Path, placed: Vec<Put>) -> Vec<String> {
    let dest = vault_root.join(&plan.folder);
    let mut files = placed;
    let mut folders = std::collections::BTreeSet::from([dest.clone()]);
    for n in &plan.notes {
        let path = vault_root.join(Path::new(&n.rel));
        folders.extend(path.ancestors().skip(1).take_while(|d| d.starts_with(&dest)).map(Path::to_path_buf));
        files.push(Put::of_bytes(path, n.text.as_bytes()));
    }
    take_back::take_back(vault_root, &files, &folders.into_iter().collect::<Vec<_>>())
}
