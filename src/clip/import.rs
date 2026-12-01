//! The import of the spool (CLIP-009, CLIP-010, CLIP-012, CLIP-036, CLIP-046, CLIP-047, CLIP-048): every spool file
//! is checked again, turned into a note and its images in the clip target, and deleted only after they are
//! written. A file that is not a clip is quarantined and never retried; a clip that cannot land (the vault or
//! folder is gone) stays in the spool. Nothing here opens a socket (CLIP-039).

use super::convert::{escape, to_markdown};
use super::image::{reencode, Skip};
use super::{check_spool_file, Action, Clip, Message, SetTarget};
use crate::calendar::time as t;
use crate::import::{front, safe_title, yaml};
use crate::media::MEDIA_DIR;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// The folder of the files that were refused (CLIP-010).
pub const QUARANTINE: &str = "quarantine";

/// A picture drawn at most this wide and this high (CSS pixels) is small: an icon in a line of text, not a figure
/// (CLIP-083). It is written with its size, `![[path|18x18]]` (EDIT-052, EDIT-165).
const SMALL_WIDTH: u32 = 64;
const SMALL_HEIGHT: u32 = 32;

/// The files a clip made, vault-relative.
#[derive(Debug, PartialEq, Eq)]
pub struct Written {
    /// The vault folder the files are in.
    pub root: PathBuf,
    pub note: PathBuf,
    pub images: Vec<PathBuf>,
}

/// Why a clip did not land in the clip target (CLIP-012). It stays in the spool.
#[derive(Debug, PartialEq, Eq)]
pub enum Cannot {
    /// The clip vault's folder is missing (VAULT-038).
    NoVault,
    /// The clip folder is not a folder name the vault rules take (VAULT-018), or cannot be made.
    Folder(String),
    Io(String),
}

impl std::fmt::Display for Cannot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Cannot::NoVault => write!(f, "the clip vault's folder is missing"),
            Cannot::Folder(why) => write!(f, "the clip folder can't be used: {why}"),
            Cannot::Io(why) => write!(f, "{why}"),
        }
    }
}

impl From<io::Error> for Cannot {
    fn from(e: io::Error) -> Self {
        Cannot::Io(e.to_string())
    }
}

/// The `![[…]]` text of a picture's alt as its caption (the alias of the link), without what would end the link.
fn caption(alt: &str) -> String {
    let words: String = alt.chars().map(|c| if matches!(c, '[' | ']' | '|' | '#' | '^' | '\n' | '\r' | '\t') { ' ' } else { c }).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    // a number after the bar is a width, not words
    if words.parse::<f32>().is_ok() {
        String::new()
    } else {
        words
    }
}

/// What a picture that stays a link is written as (CLIP-047): its alt and its address, when the address is one.
fn image_link(src: &str, alt: &str) -> String {
    let alt = escape(alt.split_whitespace().collect::<Vec<_>>().join(" ").as_str());
    let text = if alt.is_empty() { "image".to_string() } else { alt };
    match crate::social::markup::md_url(src) {
        Some(url) => format!("[{text}]({url})"),
        None => text,
    }
}

/// Write the note and the images of `clip` below `root` (CLIP-012, CLIP-046). The images are written first and
/// the note last, so a note that exists has all of its images. `now` is the capture time, seconds since 1970.
pub fn write_clip(root: &Path, folder: &str, clip: &Clip, now: i64) -> Result<Written, Cannot> {
    if !root.is_dir() {
        return Err(Cannot::NoVault);
    }
    // an empty folder is the default one: a clip never lands in the top folder (CLIP-057)
    let folder = crate::vault_path::VaultPath::parse(&super::check_folder(folder).map_err(Cannot::Folder)?).map_err(|e| Cannot::Folder(e.to_string()))?;
    let (text, images) = prepare(root, clip, now, &[])?;
    let dir = root.join(folder.as_path());
    std::fs::create_dir_all(&dir).map_err(|e| Cannot::Folder(e.to_string()))?;
    let stem = stem(clip, now);
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}.md") } else { format!("{stem} {n}.md") };
        match crate::fsutil::create_new(&dir.join(&name), text.as_bytes()) {
            Ok(()) => return Ok(Written { root: root.to_path_buf(), note: folder.as_path().join(name), images }),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e.into()),
        }
    }
}

/// The name a clip's note gets unless the person changes it: `YYYY-MM-DD <page title>`, like an imported mail
/// (CLIP-012), made portable.
pub fn stem(clip: &Clip, now: i64) -> String {
    let date = t::civil_from_days(t::utc_to_local(now).0);
    let title: String = clip.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = safe_title(&title);
    let name = if name.is_empty() { "Web clip".to_string() } else { name };
    crate::fsutil::portable_name(&format!("{:04}-{:02}-{:02} {name}", date.0, date.1, date.2), crate::fsutil::MADE_NAME_MAX - 3)
}

/// Write the pictures of `clip` below `root` and make the text of its note, with `tags` in the front matter
/// (CLIP-046, CLIP-068). The note itself is the caller's: the importer writes it at once, the Import dialog after
/// the person confirmed (CLIP-073).
pub fn prepare(root: &Path, clip: &Clip, now: i64, tags: &[String]) -> Result<(String, Vec<PathBuf>), Cannot> {
    let (body, images) = render_body(root, clip, now)?;
    let (day, secs) = t::utc_to_local(now);
    let date = t::civil_from_days(day);
    let title: String = clip.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut lines = vec![("type", yaml("web-clip")), ("url", yaml(&clip.url)), ("title", yaml(&title)), ("date", format!("{:04}-{:02}-{:02} {}", date.0, date.1, date.2, t::hhmm(secs)))];
    if clip.scope == super::Scope::Selection {
        lines.push(("selection", "true".into()));
    }
    let mut text = front(&lines, tags);
    text.push('\n');
    // CLIP-081: an article that starts with the page's own title says it once
    if !title.is_empty() && !starts_with_heading(&body, &title) {
        text.push_str(&format!("# {}\n\n", escape(&title)));
    }
    text.push_str(&body);
    text.push('\n');
    Ok((text, images))
}

/// Whether the first line of `body` is a heading (`#` to `######`) with the words of `title`, ignoring case and the
/// spaces between words (CLIP-081).
fn starts_with_heading(body: &str, title: &str) -> bool {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let Some(first) = body.lines().next() else { return false };
    let hashes = first.chars().take_while(|c| *c == '#').count();
    (1..=6).contains(&hashes) && first[hashes..].starts_with(' ') && words(first[hashes..].trim()) == words(&escape(title))
}

/// The Markdown of the clip's HTML, with its pictures written below `root` (CLIP-046): what a note and a pasted web
/// page (CLIP-056) have in common.
pub fn render_body(root: &Path, clip: &Clip, now: i64) -> Result<(String, Vec<PathBuf>), Cannot> {
    let date = t::civil_from_days(t::utc_to_local(now).0);
    let media_dir = PathBuf::from(MEDIA_DIR).join(format!("{:04}", date.0)).join(format!("{:02}", date.1));

    // the images: each of the page's addresses is its picture, or a link (CLIP-048)
    let mut used = 0;
    let mut made: HashMap<&str, Option<PathBuf>> = HashMap::new();
    let mut images: Vec<PathBuf> = Vec::new();
    for image in &clip.images {
        if made.contains_key(image.src.as_str()) {
            continue;
        }
        let stored = match reencode(image, &mut used) {
            Ok(stored) => stored,
            Err(Skip::TooLarge | Skip::ClipFull | Skip::Format | Skip::Broken) => {
                made.insert(&image.src, None);
                continue;
            }
        };
        let rel = media_dir.join(&stored.name);
        let full = root.join(&rel);
        std::fs::create_dir_all(full.parent().unwrap_or(root))?;
        match crate::fsutil::create_new(&full, &stored.bytes) {
            Ok(()) => {}
            // the same picture is one file (CLIP-046)
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        if !images.contains(&rel) {
            images.push(rel.clone());
        }
        made.insert(&image.src, Some(rel));
    }

    let mut sink = |src: &str, alt: &str, _title: &str, size: Option<(u32, u32)>| match made.get(src) {
        Some(Some(rel)) => {
            let words = caption(alt);
            let path = crate::vault::rel_to_string(rel);
            // CLIP-083: a small picture keeps the size the page drew it at; the size form of Obsidian has no room for words
            if let Some((w, h)) = size.filter(|&(w, h)| w <= SMALL_WIDTH && h <= SMALL_HEIGHT) {
                format!("![[{path}|{w}x{h}]]")
            } else if words.is_empty() {
                format!("![[{path}]]")
            } else {
                format!("![[{path}|{words}]]")
            }
        }
        _ => image_link(src, alt),
    };
    let body = to_markdown(&clip.html, &mut sink);
    Ok((body, images))
}

/// Move a spool file that cannot be a clip to the quarantine, never to be read again (CLIP-010).
pub fn quarantine(spool: &Path, file: &Path) -> io::Result<()> {
    let dir = spool.join(QUARANTINE);
    crate::fsutil::ensure_private_dir(&dir)?;
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "clip.json".into());
    let mut n = 0;
    loop {
        let to = dir.join(if n == 0 { name.clone() } else { format!("{n}-{name}") });
        match crate::fsutil::rename_noreplace(file, &to) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            r => return r,
        }
    }
}

/// Where clips land: the vault's folder, the clip folder in it, and whether the vault says to show the Import
/// dialog for a clip made with **Save to vault** (CLIP-071).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub root: PathBuf,
    pub folder: String,
    /// The vault's answer to "Show the Import dialog"; None while it has not been asked (CLIP-071).
    pub show_dialog: Option<bool>,
}

/// A clip that stays in the spool for the person: the file, the clip and where it would land.
#[derive(Debug, PartialEq, Eq)]
pub struct Pending {
    pub file: PathBuf,
    pub clip: Clip,
    pub target: Target,
}

/// What one pass over the spool did (CLIP-009).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Clips written at once.
    pub imported: Vec<Written>,
    /// Spool files for the Import dialog (CLIP-073): the file and its clip, still in the spool.
    pub for_dialog: Vec<Pending>,
    /// Clips made with **Save to vault** for a vault that was not asked yet whether to show the Import dialog
    /// (CLIP-071): they wait for the answer.
    pub undecided: Vec<Pending>,
    /// Files moved to the quarantine, each with the reason (CLIP-010).
    pub quarantined: Vec<(PathBuf, String)>,
    /// Why clips stay in the spool (CLIP-012): the target is missing or cannot be written.
    pub waiting: Option<String>,
    /// Requests to change the clip target, left in the spool for their own handling (CLIP-062).
    pub requests: Vec<(PathBuf, SetTarget)>,
}

/// The spool files in the order they arrived: oldest file time first, the name for files of the same time (the
/// names are random). Never the quarantine.
fn files(spool: &Path) -> Vec<PathBuf> {
    let mut out: Vec<(Option<std::time::SystemTime>, PathBuf)> =
        std::fs::read_dir(spool).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json") && p.is_file()).map(|p| (std::fs::metadata(&p).and_then(|m| m.modified()).ok(), p)).collect()).unwrap_or_default();
    out.sort();
    out.into_iter().map(|(_, p)| p).collect()
}

/// Import what waits in `spool` (CLIP-009). `target` is read once per file (the clip target is read when the
/// clip is imported, not when it was made, CLIP-012); None means Shale knows no clip vault yet and everything
/// waits. A panic while a file is converted quarantines that file and goes on (CLIP-067).
pub fn import_spool(spool: &Path, target: &dyn Fn() -> Option<Target>, now: i64) -> Report {
    let mut report = Report::default();
    for file in files(spool) {
        let clip = match check_spool_file(&file) {
            Ok(Message::Clip(clip)) => clip,
            Ok(Message::SetTarget(request)) => {
                report.requests.push((file, request));
                continue;
            }
            // a `hello` is never stored; check_spool_file refuses it before this
            Ok(Message::Hello) => continue,
            Err(e) => {
                let _ = quarantine(spool, &file);
                report.quarantined.push((file, e.to_string()));
                continue;
            }
        };
        let Some(target) = target() else {
            report.waiting = Some("no clip vault is set".into());
            continue;
        };
        match (clip.action, target.show_dialog) {
            (Action::Dialog, _) | (_, Some(true)) => {
                report.for_dialog.push(Pending { file, clip, target });
                continue;
            }
            (Action::Save, None) => {
                report.undecided.push(Pending { file, clip, target });
                continue;
            }
            (Action::Save, Some(false)) => {}
        }
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write_clip(&target.root, &target.folder, &clip, now)));
        match run {
            Ok(Ok(written)) => {
                if std::fs::remove_file(&file).is_ok() {
                    report.imported.push(written);
                }
            }
            Ok(Err(why)) => report.waiting = Some(why.to_string()),
            Err(_) => {
                let _ = quarantine(spool, &file);
                report.quarantined.push((file, "the clip could not be converted".into()));
            }
        }
    }
    report
}
