//! What a push writes (XWIKI-001, XWIKI-002, XWIKI-023): worked out in memory from the vault, so a dry run lists it and a real run sends it
//! without deciding anything more. Which notes go is the publishing rules (SITE-053 to SITE-057, `publish_rules::choice::choice_by`) with the
//! note property `xwiki:` that wins; the privacy rules of the site apply (SITE-003 to SITE-008: nothing of a note that is not chosen).

use super::address;
use super::names::{self, PageRef};
use super::writer::{self, Attachment, Resolver};
use crate::publish_rules::files;
use crate::vault::{rel_to_string, FileKind, Shown, Vault};
use crate::vault_state::{VaultSettings, XwikiSettings};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A file attached to a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attached {
    pub name: String,
    /// the file on this computer (empty for a picture that was made in memory, see `bytes`)
    pub file: PathBuf,
    pub hash: String,
    /// the bytes of a picture made during the run, a mermaid diagram (XWIKI-069): it has no file, the vault gets none
    pub bytes: Option<Vec<u8>>,
}

/// One page of the push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub note: PathBuf,
    pub page: PageRef,
    pub title: String,
    pub content: String,
    pub attachments: Vec<Attached>,
}

#[derive(Debug, Default)]
pub struct Plan {
    /// the target as a person reads it: `Main / Departments / Team X` (XWIKI-054)
    pub space: String,
    /// the names of the target: a space of the wiki and the nested pages below it
    pub target: Vec<String>,
    /// the home folder of the vault, vault-relative (empty: the top of the vault, XWIKI-053)
    pub home: PathBuf,
    /// in the order of the notes
    pub pages: Vec<Page>,
    /// notes the rules choose that are not in the home folder: they are not pushed (XWIKI-053)
    pub outside: Vec<PathBuf>,
    /// private notes that the rules would take but their kind is not ticked (SITE-056)
    pub held_back: usize,
    /// what was written plainly or left out, with the note it is in
    pub warnings: Vec<String>,
    /// the light hash of every page (see [`light_hash`]), by the note's vault path: what the status of the file list compares (XWIKI-097, XWIKI-098)
    pub light: HashMap<PathBuf, String>,
    /// notes whose pages were left out of this run by [`narrow`] (XWIKI-104): they are not orphans, and their status entries stay as they were
    pub kept: Vec<PathBuf>,
}

/// Narrow the plan to the page of `note` alone (XWIKI-104): the same plan, so the same checks and refusals; the other pages are named in
/// [`Plan::kept`]. A note that is no page of the plan (not chosen by the rules, or outside the home folder) is refused.
pub fn narrow(plan: &mut Plan, note: &Path) -> Result<(), String> {
    if !plan.pages.iter().any(|p| p.note == note) {
        return Err(format!("{} is not pushed: the rules of the XWiki export do not choose it, or it is outside the XWiki home folder", rel_to_string(note)));
    }
    let (mine, others): (Vec<Page>, Vec<Page>) = std::mem::take(&mut plan.pages).into_iter().partition(|p| p.note == note);
    plan.pages = mine;
    plan.kept = others.into_iter().map(|p| p.note).collect();
    Ok(())
}

/// The target of the vault: the names the settings hold, each checked like a page name (XWIKI-056), else the vault's name (XWIKI-054). A name
/// with a character XWiki would read as a reference is refused.
pub fn target_of(vault: &Vault, xw: &XwikiSettings) -> Result<Vec<String>, String> {
    if xw.space.iter().all(|p| p.trim().is_empty()) && xw.space.len() <= 1 {
        let name = crate::publish_rules::choice::vault_name(vault);
        let clean = names::page_name(&name);
        if clean != name {
            return Err(format!("the vault's name “{name}” holds a character that XWiki cannot take in a name (. : \\ / @ ^ % ? # and others): set the target in the settings, such as “{clean}”"));
        }
        return Ok(vec![name]);
    }
    address::check_parts(&xw.space)
}

/// The home folder of the settings as a vault-relative path (XWIKI-053): empty is the top of the vault; otherwise folder names below the vault,
/// no `..`, no hidden folder, no drive and no backslash.
pub fn home_of(xw: &XwikiSettings) -> Result<PathBuf, String> {
    let typed = xw.home.trim().trim_matches('/');
    let mut home = PathBuf::new();
    if typed.is_empty() {
        return Ok(home);
    }
    for part in typed.split('/') {
        if part.is_empty() || part.starts_with('.') || part.contains(['\\', ':']) || part.chars().any(char::is_control) {
            return Err("the XWiki home folder is no folder below the vault: use a path such as Work/Wiki, with / between the folders".into());
        }
        home.push(part);
    }
    Ok(home)
}

/// The home folder of a folder that the picker answered, as the vault-relative path the settings keep (XWIKI-053); a folder outside the vault is
/// refused. The vault's own folder is the top of the vault: empty.
pub fn home_from_pick(root: &Path, picked: &Path) -> Result<String, String> {
    let (root, picked) = (crate::known_vaults::canonical(root), crate::known_vaults::canonical(picked));
    picked.strip_prefix(&root).map(rel_to_string).map_err(|_| "that folder is not inside the vault".to_string())
}

/// Where the first chosen note of the home folder lands, as the line of the settings shows it (XWIKI-057): `Main / Team X / Infra / My note`.
/// With no such note a made-up one, `Infra/My note.md`, stands in.
pub fn example_of(target: &[String], home: &Path, chosen: &[PathBuf]) -> String {
    let note = chosen.iter().find(|r| r.starts_with(home)).cloned().unwrap_or_else(|| Path::new("Infra").join("My note.md"));
    let (refs, _) = names::pages(std::slice::from_ref(&note), target, home);
    refs.get(&note).map(|r| address::show(&r.0)).unwrap_or_default()
}

/// Where the chosen notes land (XWIKI-053): the target, the home folder, the notes inside and outside it and the page of each note inside.
/// The names only depend on which notes are chosen, so the status of the file list works from this and the notes' own texts.
pub struct Layout {
    pub target: Vec<String>,
    pub home: PathBuf,
    pub inside: Vec<PathBuf>,
    pub outside: Vec<PathBuf>,
    pub refs: HashMap<PathBuf, PageRef>,
}

/// The [`Layout`] of the notes `chosen` by the rules: only the notes of the home folder go, the others are said.
pub fn layout(vault: &Vault, xw: &XwikiSettings, chosen: &[PathBuf]) -> Result<Layout, String> {
    let target = target_of(vault, xw)?;
    let home = home_of(xw)?;
    let (inside, outside): (Vec<PathBuf>, Vec<PathBuf>) = chosen.iter().cloned().partition(|r| r.starts_with(&home));
    let (refs, _) = names::pages(&inside, &target, &home);
    Ok(Layout { target, home, inside, outside, refs })
}

/// The title of a page: the note's own, else its file name.
fn title_of(title: Option<String>, rel: &Path) -> String {
    title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
}

/// Work out the push of `vault`. Reads the vault, never writes it (SITE-059).
pub fn build(vault: &Vault, settings: &VaultSettings) -> Result<Plan, String> {
    let xw = &settings.xwiki;
    if !xw.enabled {
        return Err("the XWiki export is off for this vault (`xwiki.enabled` in .shale/settings.json)".into());
    }
    let choice = crate::publish_rules::choice::choice_by(vault, settings, &xw.rules, "xwiki");
    let Layout { target, home, inside, outside, refs } = layout(vault, xw, &choice.chosen)?;
    let mut plan = Plan { space: address::show(&target), target, home, outside, held_back: choice.held_back.len(), ..Plan::default() };
    for rel in &inside {
        let Some(page_ref) = refs.get(rel) else { continue };
        let text = &vault.notes[rel].text;
        let mut res = PlanResolver { vault, from: rel, refs: &refs, attachments: Vec::new(), warnings: Vec::new() };
        let out = writer::write(text, &mut res);
        let title = title_of(out.title, rel);
        plan.light.insert(rel.clone(), light_hash(text, rel, &vault.root, &mut VaultOracle { vault, refs: &refs }));
        let from = rel_to_string(rel);
        plan.warnings.extend(out.warnings.into_iter().chain(res.warnings).map(|w| format!("{from}: {w}")));
        plan.pages.push(Page { note: rel.clone(), page: page_ref.clone(), title, content: out.text, attachments: res.attachments });
    }
    Ok(plan)
}

struct PlanResolver<'a> {
    vault: &'a Vault,
    from: &'a Path,
    refs: &'a HashMap<PathBuf, PageRef>,
    attachments: Vec<Attached>,
    warnings: Vec<String>,
}

impl Resolver for PlanResolver<'_> {
    fn page(&mut self, target: &str) -> Option<String> {
        let rel = self.vault.resolve(target, Some(self.from))?;
        // a name that two notes share is no link one can be sure of (SITE-017)
        if self.vault.ambiguity(target, Some(self.from)).is_some() {
            return None;
        }
        self.refs.get(&rel).map(PageRef::reference)
    }

    fn attachment(&mut self, target: &str) -> Option<Attachment> {
        let Shown::Vault(rel) = self.vault.resolve_media(target, Some(self.from)) else { return None };
        if self.vault.file(&rel).map(|f| f.kind) != Some(FileKind::Other) || !files::file_allowed(&rel) {
            return None;
        }
        let abs = self.vault.abs(&rel);
        if let Some(why) = files::active_content(&abs) {
            self.warnings.push(format!("{target} is not pushed: {why}"));
            return None;
        }
        let bytes = match std::fs::metadata(&abs) {
            Ok(m) if m.len() > super::client::MAX_ATTACHMENT => {
                self.warnings.push(format!("{target} is not pushed: it is larger than {} MB", super::client::MAX_ATTACHMENT >> 20));
                return None;
            }
            _ => crate::fsutil::read(&abs).ok()?,
        };
        let hash = crate::digest::sha256_hex(&bytes);
        let mut name = names::attachment_name(&rel.file_name()?.to_string_lossy());
        // two files of one name on one page: the second one gets a short piece of its hash
        if let Some(other) = self.attachments.iter().find(|a| a.name == name) {
            if other.file == abs {
                return Some(Attachment { image: crate::media::is_image(&rel), name });
            }
            name = format!("{}-{}", &hash[..6], name);
        }
        if !self.attachments.iter().any(|a| a.name == name) {
            self.attachments.push(Attached { name: name.clone(), file: abs, hash, bytes: None });
        }
        Some(Attachment { image: crate::media::is_image(&rel), name })
    }

    // the drawing of mermaid diagrams (XWIKI-069 to XWIKI-072), kept apart from the rest of this file
    fn diagram(&mut self, n: usize, code: &str) -> Result<Attachment, String> {
        let bytes = diagram_png(code)?;
        let name = diagram_name(n);
        if self.attachments.iter().any(|a| a.name == name) {
            return Err(format!("a file named {name} is already attached to the page"));
        }
        // the hash is of the source and the renderer version, not of the bytes: those depend on the fonts of the computer (MERM-025)
        let hash = crate::mermaid::png::source_hash(code);
        self.attachments.push(Attached { name: name.clone(), file: PathBuf::new(), hash, bytes: Some(bytes) });
        Ok(Attachment { image: true, name })
    }
}

/// The name of the picture of the `n`-th diagram of a page: it depends on nothing but `n`, so a changed diagram replaces its file (XWIKI-071).
pub fn diagram_name(n: usize) -> String {
    format!("mermaid-{n}.png")
}

/// The picture of the diagram `code` made in memory, light colours on a white ground (MERM-025), or why it cannot be drawn (MERM-003).
/// The hash that tells whether the attachment changed is not of these bytes but of the source (`mermaid::png::source_hash`, XWIKI-071).
fn diagram_png(code: &str) -> Result<Vec<u8>, String> {
    #[cfg(test)]
    counts::DRAWN.with(|c| c.set(c.get() + 1));
    let list = crate::mermaid::export::draw(code)?;
    let bytes = crate::mermaid::png::png_on_white(&list)?;
    if bytes.len() as u64 > super::client::MAX_ATTACHMENT {
        return Err(format!("the picture is larger than {} MB", super::client::MAX_ATTACHMENT >> 20));
    }
    Ok(bytes)
}

// the light conversion of the status of the file list (XWIKI-097, XWIKI-098): the page of a note as far as its hash goes, with no file read and no
// diagram drawn. The push stores this hash as `sent` and the file list works it out again from the open vault, so the two agree by construction,
// also for a diagram that cannot be drawn or an SVG that carries script (the push leaves the first as code and the second out; the hash does not).

/// What the light conversion asks of the vault: two answers that a note's links need. The vault answers them for the push and for the window;
/// a table of earlier answers does for the worker that converts off the UI thread (`status::Table`).
pub trait Oracle {
    /// The reference of the page of the note a link names, or none (not chosen, not found, or a name that several notes share).
    fn page(&mut self, target: &str, from: &Path) -> Option<String>;
    /// The vault path of the file (no note) that an embed or a link names and that a push may attach, or none.
    fn file(&mut self, target: &str, from: &Path) -> Option<PathBuf>;
}

/// The answers of the open vault, for the notes the layout `refs` holds.
pub struct VaultOracle<'a> {
    pub vault: &'a Vault,
    pub refs: &'a HashMap<PathBuf, PageRef>,
}

impl Oracle for VaultOracle<'_> {
    fn page(&mut self, target: &str, from: &Path) -> Option<String> {
        let rel = self.vault.resolve(target, Some(from))?;
        // a name that two notes share is no link one can be sure of (SITE-017)
        if self.vault.ambiguity(target, Some(from)).is_some() {
            return None;
        }
        self.refs.get(&rel).map(PageRef::reference)
    }

    fn file(&mut self, target: &str, from: &Path) -> Option<PathBuf> {
        let Shown::Vault(rel) = self.vault.resolve_media(target, Some(from)) else { return None };
        (self.vault.file(&rel).map(|f| f.kind) == Some(FileKind::Other) && files::file_allowed(&rel)).then_some(rel)
    }
}

struct LightResolver<'a, O: Oracle> {
    oracle: &'a mut O,
    from: &'a Path,
    root: &'a Path,
    /// the names of the pictures and files of the page so far, with the file each is
    names: Vec<(String, PathBuf)>,
}

impl<O: Oracle> Resolver for LightResolver<'_, O> {
    fn page(&mut self, target: &str) -> Option<String> {
        self.oracle.page(target, self.from)
    }

    fn attachment(&mut self, target: &str) -> Option<Attachment> {
        let rel = self.oracle.file(target, self.from)?;
        let abs = self.root.join(&rel);
        if std::fs::metadata(&abs).is_ok_and(|m| m.len() > super::client::MAX_ATTACHMENT) {
            return None;
        }
        let mut name = names::attachment_name(&rel.file_name()?.to_string_lossy());
        // two files of one name on one page: the second one gets a short piece of its hash (the one case that reads a file)
        if let Some((_, other)) = self.names.iter().find(|(n, _)| *n == name) {
            if *other == abs {
                return Some(Attachment { image: crate::media::is_image(&rel), name });
            }
            let hash = crate::digest::sha256_hex(&read_attachment(&abs)?);
            name = format!("{}-{}", &hash[..6], name);
        }
        if !self.names.iter().any(|(n, _)| *n == name) {
            self.names.push((name.clone(), abs));
        }
        Some(Attachment { image: crate::media::is_image(&rel), name })
    }

    fn diagram(&mut self, n: usize, _code: &str) -> Result<Attachment, String> {
        let name = diagram_name(n);
        if self.names.iter().any(|(m, _)| *m == name) {
            return Err(format!("a file named {name} is already attached to the page"));
        }
        self.names.push((name.clone(), PathBuf::new()));
        Ok(Attachment { image: true, name })
    }
}

/// The hash that the status compares (XWIKI-097): of the title and the text of the page of the note `rel` with the text `text`, converted with the
/// light resolver, which reads no attachment and draws no diagram. `root` is the vault's folder.
pub fn light_hash<O: Oracle>(text: &str, rel: &Path, root: &Path, oracle: &mut O) -> String {
    #[cfg(test)]
    counts::CONVERTED.with(|c| c.set(c.get() + 1));
    let mut res = LightResolver { oracle, from: rel, root, names: Vec::new() };
    let out = writer::write(text, &mut res);
    super::publish::text_hash(&title_of(out.title, rel), &out.text)
}

/// The bytes of a file of the vault that a page shows, for the one case where the light conversion needs a hash.
fn read_attachment(abs: &Path) -> Option<Vec<u8>> {
    #[cfg(test)]
    counts::READ.with(|c| c.set(c.get() + 1));
    crate::fsutil::read(abs).ok()
}

/// Tests only: how many notes were converted, attachments read by the light conversion and diagrams drawn, on this thread.
#[cfg(test)]
pub(crate) mod counts {
    thread_local! {
        pub(crate) static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub(crate) static DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub(crate) static CONVERTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
}
