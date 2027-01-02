//! What a push writes (XWIKI-001, XWIKI-002, XWIKI-023, EXT-142): worked out in memory from the plan the host handed over, so a dry run lists it and a
//! real run sends it without deciding anything more. **The add-on decides nothing about which notes go** (the host chose them, XWIKI-001, EXT-134);
//! it only names the pages, writes each note's tree as XWiki 2.1 and works out its attachments. It writes **only below the one space of the
//! settings** and only pages derived from entries of the plan (EXT-142): a link to a note that is not in the plan is its shown text, checked here
//! again from the plan's keys, not left to the host alone.

use crate::client::MAX_ATTACHMENT;
use crate::config::{Config, Home};
use crate::names::{self, attachment_name, PageRef};
use crate::writer::{self, Attachment, Resolver};
use shale_source_protocol::doc::{Block, Doc};
use shale_source_protocol::{EntryKind, SinkEntry};
use std::collections::{HashMap, HashSet};

/// The image extensions of the files a note may show (the host's list, `media::IMAGE_EXTS`).
const IMAGES: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];

/// Whether a file name is a picture.
fn is_image(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| IMAGES.contains(&ext.to_ascii_lowercase().as_str()))
}

/// A file attached to a page: a file of the plan, or the picture of a diagram the host drew.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attached {
    /// the name it has in the XWiki
    pub name: String,
    /// the plan key of the file; for a picture of a diagram the key of the note it belongs to
    pub key: String,
    /// the number of the diagram's block among the note's blocks of its language (EXT-134); none for a file
    pub block: Option<u32>,
    /// the hash that tells whether it changed: of the file's content, of a diagram's source and the renderer's name (XWIKI-071)
    pub hash: String,
    /// its size in bytes, for the limit of XWIKI-013
    pub size: u64,
    /// the SHA-256 of the bytes that are sent, for the check of the upload by its download (XWIKI-143)
    pub content_sha256: String,
}

/// What a page shows or may show and this push does not attach (XWIKI-194): nothing of it is deleted from the page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// the names, as [`attachment_name`] makes them, of the files of the note that are no attachment of the page
    pub names: Vec<String>,
    /// a diagram of the page has no picture here, so the numbers of the pictures cannot be told for sure
    pub diagrams: bool,
    /// the note goes as one block of its own Markdown, so nothing can be told of what it shows
    pub all: bool,
}

/// One page of the push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// the plan key of the note
    pub note: String,
    pub page: PageRef,
    pub title: String,
    pub content: String,
    pub attachments: Vec<Attached>,
    /// the hash of the plan entry as it is now: what the status calls `sent` after a push (EXT-138)
    pub entry_hash: String,
    /// what was written plainly or left out, already with the note it is in
    pub warnings: Vec<String>,
    /// XWIKI-194
    pub left: LeftOut,
}

/// The notes of one home folder of the plan (XWIKI-160): the home, its target and the keys of the notes in it.
pub struct Group {
    pub home: Home,
    pub notes: Vec<String>,
}

/// Where the notes of the plan land (XWIKI-053, XWIKI-160): the notes inside a home folder and outside every one, the page of each note inside (each below
/// **its own home's** target), and the notes by home.
pub struct Layout {
    /// the notes of every home, home by home in the order of the settings
    pub inside: Vec<String>,
    pub outside: Vec<String>,
    pub refs: HashMap<String, PageRef>,
    /// one group for each home of the settings, in their order
    pub groups: Vec<Group>,
    /// where a page's attachments are downloaded from, before `/bin/download/…` ([`Config::download_base`], XWIKI-146); none: no player for a video
    pub download_base: Option<String>,
}

/// The [`Layout`] of the notes of the plan: only the notes of a home folder go, each below its home's target, the others are said. A note is in
/// one home only (the homes do not overlap, [`crate::config::check_homes`]); a link goes to the page of any home, since `refs` holds them all.
pub fn layout(cfg: &Config, notes: &[String]) -> Layout {
    let mut rest: Vec<String> = notes.to_vec();
    let (mut inside, mut refs, mut groups) = (Vec::new(), HashMap::new(), Vec::new());
    for home in &cfg.homes {
        let (mine, other): (Vec<String>, Vec<String>) = rest.into_iter().partition(|k| names::is_inside(k, &home.home));
        rest = other;
        refs.extend(names::pages(&mine, &home.target, &home.home).0);
        inside.extend(mine.iter().cloned());
        groups.push(Group { home: home.clone(), notes: mine });
    }
    Layout { inside, outside: rest, refs, groups, download_base: cfg.download_base() }
}

/// The title of a page: the note's own, else its file name.
fn title_of(title: Option<String>, key: &str) -> String {
    title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
        let file = key.rsplit('/').next().unwrap_or(key);
        file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_string()
    })
}

/// The entries of the plan by what the writer asks for: the notes, the files and the pictures of diagrams.
pub struct Entries<'a> {
    pub files: HashMap<&'a str, &'a SinkEntry>,
    /// by the key of the note and the number of the block
    pub renders: HashMap<(&'a str, u32), &'a SinkEntry>,
    pub notes: HashMap<&'a str, &'a SinkEntry>,
}

impl<'a> Entries<'a> {
    pub fn of(entries: &'a [SinkEntry]) -> Entries<'a> {
        let mut e = Entries { files: HashMap::new(), renders: HashMap::new(), notes: HashMap::new() };
        for entry in entries {
            match entry.kind {
                EntryKind::Note => {
                    e.notes.insert(entry.key.as_str(), entry);
                }
                EntryKind::File => {
                    e.files.insert(entry.key.as_str(), entry);
                }
                EntryKind::Render => {
                    if let Some(block) = entry.block {
                        e.renders.insert((entry.key.as_str(), block), entry);
                    }
                }
                EntryKind::Other(_) => {}
            }
        }
        e
    }

    /// The keys of the notes, in the order of the plan.
    pub fn note_keys(entries: &[SinkEntry]) -> Vec<String> {
        entries.iter().filter(|e| e.kind == EntryKind::Note).map(|e| e.key.clone()).collect()
    }
}

/// Answers the writer from the plan: the pages of the notes inside the home folder, the files and the pictures of the plan, nothing else.
struct PlanResolver<'a> {
    from: &'a str,
    /// the page of the note `from`, for the download paths of its attachments (XWIKI-146)
    page: &'a PageRef,
    download_base: Option<&'a str>,
    refs: &'a HashMap<String, PageRef>,
    entries: &'a Entries<'a>,
    /// the name of each file the note shows (`Doc::files`), by key
    file_names: HashMap<&'a str, &'a str>,
    attachments: Vec<Attached>,
    /// the keys of the files that became an attachment
    given: HashSet<String>,
    /// a diagram was asked for and the plan has no picture of it
    unpictured: bool,
    warnings: Vec<String>,
}

impl PlanResolver<'_> {
    /// The name that is free on this page: the file's own, else with a short piece of its hash in front (two files of one name on one page).
    fn free_name(&self, wanted: String, key: &str, hash: &str) -> String {
        match self.attachments.iter().find(|a| a.name == wanted) {
            Some(other) if other.key != key => format!("{}-{wanted}", &hash[..hash.len().min(6)]),
            _ => wanted,
        }
    }
}

impl Resolver for PlanResolver<'_> {
    fn page(&mut self, key: &str) -> Option<String> {
        // a page is only ever one of a note of the plan inside the home folder (EXT-142, SITE-007)
        self.refs.get(key).map(PageRef::reference)
    }

    fn attachment(&mut self, key: &str) -> Option<Attachment> {
        let entry = *self.entries.files.get(key)?;
        let file_name = self.file_names.get(key).copied().unwrap_or(key);
        let name = self.free_name(attachment_name(file_name), key, &entry.sha256);
        if entry.size > MAX_ATTACHMENT {
            self.warnings.push(format!("{file_name} is not pushed: it is larger than {} MB", MAX_ATTACHMENT >> 20));
            return None;
        }
        if !self.attachments.iter().any(|a| a.name == name) {
            self.attachments.push(Attached { name: name.clone(), key: key.to_string(), block: None, hash: entry.sha256.clone(), size: entry.size, content_sha256: entry.sha256.clone() });
        }
        self.given.insert(key.to_string());
        Some(Attachment { image: is_image(&name), name })
    }

    fn download_path(&mut self, name: &str) -> Option<String> {
        Some(format!("{}{}", self.download_base?, self.page.download_path(name)))
    }

    fn render(&mut self, block: u32) -> Option<Attachment> {
        let Some(entry) = self.entries.renders.get(&(self.from, block)).copied() else {
            self.unpictured = true;
            return None;
        };
        let name = format!("mermaid-{block}.{}", entry.format.as_deref().unwrap_or("png"));
        if self.attachments.iter().any(|a| a.name == name) {
            self.warnings.push(format!("a file named {name} is already attached to the page"));
            return None;
        }
        // the hash is of the source and not of the bytes: those depend on the fonts of the computer (MERM-025, XWIKI-071)
        let hash = entry.source_sha256.clone().unwrap_or_else(|| entry.sha256.clone());
        self.attachments.push(Attached { name: name.clone(), key: self.from.to_string(), block: Some(block), hash, size: entry.size, content_sha256: entry.sha256.clone() });
        Some(Attachment { image: true, name })
    }
}

/// What `doc` shows or may show and `res` did not attach for its page of text `content` (XWIKI-194), with a warning for what nothing else says.
/// A file is asked of `doc.files`, so it does not matter why it is no attachment. A diagram that the host could not draw is a code block of its
/// language in the text, wherever the tree had it; a picture in the plan that the page does not show tells of one too (a diagram in a plain quote).
fn left_out(doc: &Doc, res: &mut PlanResolver, content: &str) -> LeftOut {
    let mut names = Vec::new();
    for file in doc.files.iter().filter(|f| !res.given.contains(&f.key)) {
        match res.entries.files.get(file.key.as_str()) {
            None => res.warnings.push(format!("{} is not pushed: Shale handed over no copy of it", file.name)),
            Some(e) if e.size > MAX_ATTACHMENT => {}
            Some(_) => res.warnings.push(format!("{} is not attached: the page as written has no place for it", file.name)),
        }
        names.push(attachment_name(&file.name));
    }
    let shown = |block: u32| res.attachments.iter().any(|a| a.block == Some(block));
    let unshown = res.entries.renders.keys().any(|(note, block)| *note == res.from && !shown(*block));
    if unshown {
        res.warnings.push("a picture of a diagram of the note has no place on the page as written".to_string());
    }
    let diagrams = res.unpictured || unshown || content.to_ascii_lowercase().contains("{{code language=\"mermaid\"");
    let all = doc.blocks.iter().any(|b| matches!(b, Block::Protected { .. } | Block::Unknown));
    LeftOut { names, diagrams, all }
}

/// The page of the note `key` with the tree `doc`: its text as XWiki 2.1, its title, its attachments and what was written plainly.
pub fn build_page(key: &str, entry: &SinkEntry, doc: &Doc, layout: &Layout, entries: &Entries) -> Option<Page> {
    let page = layout.refs.get(key)?;
    let mut res = PlanResolver {
        from: key,
        page,
        download_base: layout.download_base.as_deref(),
        refs: &layout.refs,
        entries,
        file_names: doc.files.iter().map(|f| (f.key.as_str(), f.name.as_str())).collect(),
        attachments: Vec::new(),
        given: HashSet::new(),
        unpictured: false,
        warnings: Vec::new(),
    };
    let out = writer::write(doc, &mut res);
    let left = left_out(doc, &mut res, &out.text);
    let title = title_of(out.title, key);
    let warnings = out.warnings.into_iter().chain(res.warnings).map(|w| format!("{key}: {w}")).collect();
    Some(Page { note: key.to_string(), page: page.clone(), title, content: out.text, attachments: res.attachments, entry_hash: entry.sha256.clone(), warnings, left })
}
