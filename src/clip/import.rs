//! The import of the spool (CLIP-009, CLIP-010, CLIP-012, CLIP-036, CLIP-046, CLIP-047, CLIP-048): every spool file
//! is checked again, turned into a note and its images in the clip target, and deleted only after they are
//! written. A file that is not a clip is quarantined and never retried; a clip that cannot land (the vault or
//! folder is gone) stays in the spool. Nothing here opens a socket (CLIP-039).

use super::convert::{escape, to_markdown};
use super::image::{reencode, Skip};
use super::{check_spool_file, Action, Clip, Message, SetTarget};
use crate::addons::layout::{self, Month};
use crate::addons::path::addon_path;
use crate::import::{front, safe_title, yaml};
use crate::media::dedup::Reuse;
use crate::source_folders::Source;
use crate::time as t;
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
    match crate::html_markdown::md_url(src) {
        Some(url) => format!("[{text}]({url})"),
        None => text,
    }
}

/// Where a clip lands below the addons folder of its vault (ADDON-017, ADDON-018, CLIP-012, CLIP-046): the clip
/// folder (relative to the addons folder, CLIP-057) and the month of the capture time in local time. Every path it
/// gives is checked on the disk again each time it is asked for (ADDON-006): a refusal names the setting
/// (`Clip folder`), stops that one clip and writes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    addons: String,
    folder: String,
    month: Month,
}

impl Place {
    /// The place of a clip captured at `now` (seconds since 1970) in the vault at `root`, whose addons folder
    /// setting is `addons` and whose clip folder setting is `folder` (an empty one is the default, CLIP-057).
    pub fn new(root: &Path, addons: &str, folder: &str, now: i64) -> Result<Place, Cannot> {
        if !root.is_dir() {
            return Err(Cannot::NoVault);
        }
        let folder = super::check_folder(folder).map_err(|e| Cannot::Folder(format!("{}: {e}", Source::Clips.setting_name())))?;
        let place = Place { addons: addons.to_string(), folder, month: layout::month_of(now) };
        place.checked(root, Path::new(&place.folder))?;
        Ok(place)
    }

    /// `value` (relative to the addons folder) as a vault-relative path, checked as text and on the resolved path
    /// (ADDON-006).
    fn checked(&self, root: &Path, value: &Path) -> Result<PathBuf, Cannot> {
        addon_path(root, &self.addons, Source::Clips.setting_name(), &crate::vault::rel_to_string(value)).map(|p| p.as_path().to_path_buf()).map_err(|e| Cannot::Folder(e.to_string()))
    }

    /// The vault-relative folder of the clip's note: `<addons>/<clip folder>/<YYYY>/<MM>` (ADDON-017).
    pub fn notes_rel(&self, root: &Path) -> Result<PathBuf, Cannot> {
        let dir = layout::notes_dir(Path::new(&self.folder), None, self.month).map_err(|e| Cannot::Folder(e.to_string()))?;
        self.checked(root, &dir)
    }

    /// The vault-relative folder of the files of all notes of the month: `<addons>/<clip folder>/data/<YYYY>/<MM>`.
    fn data_rel(&self, root: &Path) -> Result<PathBuf, Cannot> {
        self.checked(root, &layout::data_dir(Path::new(&self.folder), self.month))
    }

    /// The vault-relative folder of the pictures of the note `note_name`: `…/data/<YYYY>/<MM>/<note name> files`
    /// (ADDON-018).
    pub fn files_rel(&self, root: &Path, note_name: &str) -> Result<PathBuf, Cannot> {
        self.checked(root, &layout::item_files_dir(Path::new(&self.folder), self.month, note_name))
    }
}

/// The length of the longest file name in a note's pictures folder, in UTF-16 units: `<sha256>.png` (CLIP-046).
const LONGEST_PICTURE: usize = 64 + ".png".len();

/// Write the note and the images of `clip` below the addons folder of the vault at `root` (CLIP-012, CLIP-046,
/// ADDON-017, ADDON-018): `addons` is the vault's addons folder setting, `folder` the clip folder setting. The
/// images are written first and the note last, so a note that exists has all of its images. `now` is the capture
/// time, seconds since 1970.
pub fn write_clip(tree: &crate::git::TreeGuard, root: &Path, addons: &str, folder: &str, clip: &Clip, now: i64) -> Result<Written, Cannot> {
    write_clip_limited(tree, root, addons, folder, clip, now, layout::platform_limit())
}

/// [`write_clip`] with the path limit of the system as a parameter, so the rule of Windows is tested everywhere
/// (ADDON-026).
pub fn write_clip_limited(tree: &crate::git::TreeGuard, root: &Path, addons: &str, folder: &str, clip: &Clip, now: i64, limit: Option<usize>) -> Result<Written, Cannot> {
    // in the stored form of its path, once, for everything below: the lock of the vault is compared by it (SYNC-145)
    let root = &crate::known_vaults::canonical(root);
    tree.covers(root)?;
    let place = Place::new(root, addons, folder, now)?;
    let dir = place.notes_rel(root)?;
    let data = place.data_rel(root)?;
    for folder in [&dir, &data] {
        crate::vault::write_path(root, &root.join(folder))?;
    }
    crate::fsutil::make_dirs_in(root, &root.join(&dir)).map_err(|e| Cannot::Folder(e.to_string()))?;
    let (prefix, title) = stem_parts(clip, now);
    // room for the number of a second note of the same name (" 99")
    let limit = limit.map(|l| l.saturating_sub(3));
    let fitted = layout::fit_name(limit, &root.join(&dir), &root.join(&data), LONGEST_PICTURE, &prefix, &title, ".md");
    for _ in 0..1000 {
        let name = layout::free_name(&root.join(&dir), &fitted, false);
        let files = place.files_rel(root, &name)?;
        let (text, images) = prepare(tree, root, clip, now, &[], &files, &Reuse::Read)?;
        // a note that holds a NUL is never written (#1487)
        crate::vault::check_note_text(&text).map_err(|e| Cannot::Io(e.to_string()))?;
        match crate::fsutil::create_new(&root.join(&dir).join(&name), text.as_bytes()) {
            Ok(()) => return Ok(Written { root: root.to_path_buf(), note: dir.join(name), images }),
            // someone made the name since it was free: the next number
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Cannot::Io("no free name for the note".into()))
}

/// The name a clip's note gets unless the person changes it: `YYYY-MM-DD <page title>`, like an imported mail
/// (CLIP-012), made portable.
pub fn stem(clip: &Clip, now: i64) -> String {
    let (prefix, title) = stem_parts(clip, now);
    format!("{prefix}{title}")
}

/// The date part of a clip's note name (`YYYY-MM-DD `, kept whole) and its title part (the one a path that is too
/// long on Windows shortens, ADDON-026), made portable together.
fn stem_parts(clip: &Clip, now: i64) -> (String, String) {
    let date = t::civil_from_days(t::utc_to_local(now).0);
    let prefix = format!("{:04}-{:02}-{:02} ", date.0, date.1, date.2);
    let title: String = clip.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = safe_title(&title);
    let name = if name.is_empty() { "Web clip".to_string() } else { name };
    let whole = crate::fsutil::portable_name(&format!("{prefix}{name}"), crate::fsutil::MADE_NAME_MAX - 3);
    let title = whole.strip_prefix(&prefix).unwrap_or(&whole).to_string();
    (prefix, title)
}

/// Write the pictures of `clip` into the vault folder `files` (below `root`, the note's `… files` folder,
/// ADDON-018) and make the text of its note, with `tags` in the front matter (CLIP-046, CLIP-068). The note itself
/// is the caller's: the importer writes it at once, the Import dialog after the person confirmed (CLIP-073). `reuse` says
/// how a picture the vault holds already is looked for (IMP-101): the spool's worker reads, the dialog holds what its
/// job proved.
pub fn prepare(tree: &crate::git::TreeGuard, root: &Path, clip: &Clip, now: i64, tags: &[String], files: &Path, reuse: &Reuse) -> Result<(String, Vec<PathBuf>), Cannot> {
    let (body, images) = render_body(Some(tree), root, clip, files, reuse)?;
    let (day, secs) = t::utc_to_local(now);
    let date = t::civil_from_days(day);
    let title: String = clip.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = crate::remote_text::replace_nul(&title).into_owned();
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

/// The bytes of `image` as a clip writes them: re-encoded as a PNG (CLIP-046); none when the picture is not kept (CLIP-043 to CLIP-045). What the
/// Import dialog's job hashes to look for a copy in the vault before the pictures are written (IMP-101).
pub fn reencoded(image: &super::Image) -> Option<Vec<u8>> {
    reencode(image, &mut 0).ok().map(|stored| stored.bytes)
}

/// Write the picture `bytes` to `own` below `root` and give the vault-relative path it is at (CLIP-046, CLIP-091). The name is made of
/// the picture's hash, so a file that is at it is the same picture, but only when its bytes say so: the person may have edited it, or another
/// program written it. A file that holds other bytes (compared by size first, and read at most as far as a clip's picture may be) is left
/// as it is and the picture takes the next free name `<hash>-2.png`, `<hash>-3.png` … (the hash cut so that the name stays as short as the
/// longest one that the path limit reserves room for).
fn put_picture(tree: &crate::git::TreeGuard, root: &Path, own: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    tree.covers(root)?;
    let dir = own.parent().unwrap_or_else(|| Path::new(""));
    crate::vault::write_path(root, &root.join(dir))?;
    crate::fsutil::make_dirs_in(root, &root.join(dir))?;
    let stem = own.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    for n in 1..=99u32 {
        let rel = if n == 1 { own.to_path_buf() } else { dir.join(format!("{}-{n}.png", stem.get(..60).unwrap_or(&stem))) };
        match crate::fsutil::create_new(&root.join(&rel), bytes) {
            Ok(()) => return Ok(rel),
            // the same picture is one file (CLIP-046); other bytes under this name stay as they are
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if same_picture(&root.join(&rel), bytes) {
                    return Ok(rel);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name for the picture"))
}

/// Whether the plain file at `path` holds exactly `bytes`: a link or another size is no (nothing is read for it), the read is capped by a clip's picture limit.
fn same_picture(path: &Path, bytes: &[u8]) -> bool {
    let plain = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64);
    plain && crate::limits::read_capped(path, super::image::MAX_IMAGE as u64).is_ok_and(|b| b == bytes)
}

/// The Markdown of the clip's HTML, with its pictures written into the vault folder `media_dir` below `root`
/// (CLIP-046): what a note and a pasted web page (CLIP-056) have in common. `reuse` says how a picture the vault holds
/// already is looked for (IMP-101); a paste on the window's thread passes [`Reuse::Never`] and reads no file of the vault.
pub fn render_body(tree: Option<&crate::git::TreeGuard>, root: &Path, clip: &Clip, media_dir: &Path, reuse: &Reuse) -> Result<(String, Vec<PathBuf>), Cannot> {
    // the images: each of the page's addresses is its picture, or a link (CLIP-048)
    let mut used = 0;
    // the picture of each address: its path, and whether the vault held it already (CLIP-090)
    let mut made: HashMap<&str, Option<(PathBuf, bool)>> = HashMap::new();
    let style = crate::media::dedup::LinkStyle::of(root);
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
        // the bytes anywhere in the vault are linked, not written again; a new picture goes to the clip's own folder (CLIP-090, CLIP-091)
        let own = media_dir.join(&stored.name);
        let Some(tree) = tree else { return Err(Cannot::Io(crate::i18n::tr("paste-tree-busy"))) };
        let put = crate::media::dedup::store(root, &stored.bytes, reuse, || put_picture(tree, root, &own, &stored.bytes))?;
        let reused = matches!(put, crate::media::dedup::Stored::Reused(_));
        let rel = put.rel().to_path_buf();
        if !reused && !images.contains(&rel) {
            images.push(rel.clone());
        }
        made.insert(&image.src, Some((rel, reused)));
    }

    let mut sink = |src: &str, alt: &str, _title: &str, size: Option<(u32, u32)>| match made.get(src) {
        Some(Some((rel, reused))) => {
            let words = caption(alt);
            let path = crate::vault::rel_to_string(rel);
            // CLIP-083: a small picture keeps the size the page drew it at; the size form of Obsidian has no room for words
            if let Some((w, h)) = size.filter(|&(w, h)| w <= SMALL_WIDTH && h <= SMALL_HEIGHT) {
                format!("![[{path}|{w}x{h}]]")
            } else if *reused {
                // CLIP-092: the picture's alt text is the text of the link, in the vault's link style
                style.link(rel, &words, true, None)
            } else if words.is_empty() {
                format!("![[{path}]]")
            } else {
                format!("![[{path}|{words}]]")
            }
        }
        _ => image_link(src, alt),
    };
    // a NUL of the page becomes U+FFFD: a note that holds one is not read (#1487)
    let body = crate::remote_text::replace_nul(&to_markdown(&clip.html, &mut sink)).into_owned();
    // the index is written once the pictures are (IMP-100)
    let _ = crate::media::dedup::flush(root);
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
    /// The vault's addons folder setting (ADDON-001), read from its own settings file.
    pub addons: String,
    /// The clip folder setting, relative to the addons folder (CLIP-057).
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
    /// Where the clip lands (ADDON-017, ADDON-018).
    pub place: Place,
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
/// waits. A panic while a file is converted quarantines that file and goes on (CLIP-067). A clip is written under the lock on the files of
/// its vault, open or not (SYNC-151): the job waits for it in steps and stops when `stop` is set; a clip that was not written stays in the spool.
pub fn import_spool(spool: &Path, target: &dyn Fn() -> Option<Target>, now: i64, stop: &std::sync::atomic::AtomicBool) -> Report {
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
        // a path that fails the check on use stops this clip and names the setting (ADDON-006)
        let place = match Place::new(&target.root, &target.addons, &target.folder, now) {
            Ok(place) => place,
            Err(why) => {
                report.waiting = Some(why.to_string());
                continue;
            }
        };
        match (clip.action, target.show_dialog) {
            (Action::Dialog, _) | (_, Some(true)) => {
                report.for_dialog.push(Pending { file, clip, target, place });
                continue;
            }
            (Action::Save, None) => {
                report.undecided.push(Pending { file, clip, target, place });
                continue;
            }
            (Action::Save, Some(false)) => {}
        }
        // the lock of this vault, whether the window has it open or not; the folder is worked out again by `write_clip` under it
        let Some(tree) = crate::git::TreeLock::for_vault(&crate::known_vaults::canonical(&target.root)).hold_in_steps(stop) else {
            report.waiting = Some(crate::i18n::tr("clip-tree-busy"));
            break;
        };
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write_clip(&tree, &target.root, &target.addons, &target.folder, &clip, now)));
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
