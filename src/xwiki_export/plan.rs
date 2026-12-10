//! What a push writes (XWIKI-001, XWIKI-002, XWIKI-023): worked out in memory from the vault, so a dry run lists it and a real run sends it
//! without deciding anything more. Which notes go is the publishing rules (SITE-053 to SITE-057, `publish_rules::choice::choice_by`) with the
//! note property `xwiki:` that wins; the privacy rules of the site apply (SITE-003 to SITE-008: nothing of a note that is not chosen).

use super::names::{self, PageRef};
use super::writer::{self, Attachment, Resolver};
use crate::publish_rules::files;
use crate::vault::{rel_to_string, FileKind, Shown, Vault};
use crate::vault_state::VaultSettings;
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
    /// the vault's space
    pub space: String,
    /// in the order of the notes
    pub pages: Vec<Page>,
    /// private notes that the rules would take but their kind is not ticked (SITE-056)
    pub held_back: usize,
    /// what was written plainly or left out, with the note it is in
    pub warnings: Vec<String>,
}

/// The space of the vault: the one the settings name, else the vault's name; a name with a character XWiki would read as a reference is refused.
pub fn space_of(vault: &Vault, settings: &VaultSettings) -> Result<String, String> {
    let typed = settings.xwiki.space.trim();
    let space = if typed.is_empty() { crate::publish_rules::choice::vault_name(vault) } else { typed.to_string() };
    let clean = names::page_name(&space);
    if clean != space {
        return Err(format!("the space “{space}” holds a character that XWiki cannot take in a name (. : \\ / @ ^ % ? # and others): use “{clean}” or another name"));
    }
    Ok(space)
}

/// Work out the push of `vault`. Reads the vault, never writes it (SITE-059).
pub fn build(vault: &Vault, settings: &VaultSettings) -> Result<Plan, String> {
    let xw = &settings.xwiki;
    if !xw.enabled {
        return Err("the XWiki export is off for this vault (`xwiki.enabled` in .shale/settings.json)".into());
    }
    let space = space_of(vault, settings)?;
    let choice = crate::publish_rules::choice::choice_by(vault, settings, &xw.rules, "xwiki");
    let (refs, _) = names::pages(&choice.chosen, &space);
    let mut plan = Plan { space, held_back: choice.held_back.len(), ..Plan::default() };
    for rel in &choice.chosen {
        let Some(page_ref) = refs.get(rel) else { continue };
        let text = &vault.notes[rel].text;
        let mut res = PlanResolver { vault, from: rel, refs: &refs, attachments: Vec::new(), warnings: Vec::new() };
        let out = writer::write(text, &mut res);
        let title = out.title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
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
        let hash = crate::digest::sha256_hex(&bytes);
        self.attachments.push(Attached { name: name.clone(), file: PathBuf::new(), hash, bytes: Some(bytes) });
        Ok(Attachment { image: true, name })
    }
}

/// The name of the picture of the `n`-th diagram of a page: it depends on nothing but `n`, so a changed diagram replaces its file (XWIKI-071).
pub fn diagram_name(n: usize) -> String {
    format!("mermaid-{n}.png")
}

/// The picture of the diagram `code` made in memory, light colours on a white ground (MERM-025), or why it cannot be drawn (MERM-003).
/// The same text gives the same bytes, so their hash tells whether the attachment changed (XWIKI-006, XWIKI-071).
fn diagram_png(code: &str) -> Result<Vec<u8>, String> {
    let list = crate::mermaid::export::draw(code)?;
    let bytes = crate::mermaid::png::png_on_white(&list)?;
    if bytes.len() as u64 > super::client::MAX_ATTACHMENT {
        return Err(format!("the picture is larger than {} MB", super::client::MAX_ATTACHMENT >> 20));
    }
    Ok(bytes)
}
