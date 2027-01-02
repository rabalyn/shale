//! Reading the source of a DokuWiki import (IMP-088, IMP-089): the folder the host hands over (EXT-145) with the pages, the
//! media, the meta files and the configuration of a DokuWiki. The host has unpacked an archive and checked the folder already
//! (not too deep, and what the helper reads holds no device); the helper reads that folder and nothing else, still treats it as
//! hostile input (every file that is read has a size limit) and writes nothing here.
//!
//! **Nothing outside the input is read, and no link is followed on the way** (a linked `data`, `conf` or `data/pages` is left out and said):
//! every path is walked from the input root with `symlink_metadata`, one name at a time ([`plain_dir`]).
//!
//! **What is read** (#1234, IMP-089, the manifest's `reads`): `data/pages`, `data/media`, `data/meta` and the files `conf/local.php`,
//! `conf/interwiki.conf`, `conf/plugins.local.php` and `conf/plugins.required.php`. Nothing else is opened or walked (`cache`, `index`,
//! `lib`, the rest of `conf`: in the Docker image of DokuWiki some of those are links into the program). A link or a special file
//! among what is read is never followed: it is left out and said in the report ([`left_out_note`]).

use super::names::Names;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The largest media file that is taken (IMP-089).
pub const MAX_MEDIA_BYTES: u64 = 100 << 20;
/// The most pages and the most media files that are taken, and the longest page.
pub const MAX_PAGES: usize = 20_000;
pub const MAX_MEDIA: usize = 20_000;
pub const MAX_PAGE_BYTES: u64 = 2 << 20;
/// The most bytes of a configuration or meta file that are read.
const MAX_SMALL: u64 = 4 << 20;
/// The deepest folder of a walk.
const MAX_DEPTH: usize = 40;
/// The most bytes of page texts, page ids and change records that one import keeps (IMP-112): the host's own limit for all of an
/// import's proposals (EXT-146). Media files are only paths here.
pub const MAX_HELD_BYTES: u64 = 1 << 30;

/// How much one import takes; a parameter for tests.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// [`MAX_HELD_BYTES`]
    pub held: u64,
    /// [`MAX_PAGES`]
    pub pages: usize,
    /// [`MAX_MEDIA`]
    pub media: usize,
    /// [`MAX_PAGE_BYTES`]
    pub page_bytes: u64,
    /// [`MAX_MEDIA_BYTES`]
    pub media_bytes: u64,
}

impl Limits {
    pub const DEFAULT: Limits = Limits { held: MAX_HELD_BYTES, pages: MAX_PAGES, media: MAX_MEDIA, page_bytes: MAX_PAGE_BYTES, media_bytes: MAX_MEDIA_BYTES };
}

/// Pages, media files or links that are not in the import for one reason (IMP-112), each named: an import with any is not complete.
/// The report's list of them is bounded in bytes; here they are at most the names of the source, whose files the walk limits to
/// [`MAX_PAGES`] + 1000 in `data/pages` and [`MAX_MEDIA`] + 1000 in `data/media` (it refuses the whole source above that).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// "page", "media file" or "link"
    pub what: &'static str,
    /// the reason, in words
    pub why: String,
    /// the id, or for a file without one its path
    pub ids: Vec<String>,
}

/// `id` into the group of `what` and `why`.
fn leave_out(all: &mut Vec<LeftOut>, what: &'static str, why: &str, id: String) {
    match all.iter_mut().find(|l| l.what == what && l.why == why) {
        Some(group) => group.ids.push(id),
        None => all.push(LeftOut { what, why: why.to_string(), ids: vec![id] }),
    }
}

/// A second file of one page id: it is not taken.
fn leave_out_twice(all: &mut Vec<LeftOut>, parts: &[String]) {
    leave_out(all, "page", "another file has the same page id", format!("pages/{}", parts.join("/")));
}

/// Links and special files where pages or media files are: each is said by its note (IMP-108) and counts as left out (IMP-112).
fn say_links(links: Vec<String>, notes: &mut Vec<String>, left_out: &mut Vec<LeftOut>) {
    for path in links {
        notes.push(left_out_note(&path));
        leave_out(left_out, "link", "links and special files are never followed", path);
    }
}

pub struct Page {
    pub id: String,
    pub text: String,
}

pub struct MediaFile {
    /// `ns:name.png`
    pub id: String,
    pub path: PathBuf,
}

/// What `data/meta/<id>.changes` says: seconds since 1970 of the first and the last change, and who made the last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub created: Option<i64>,
    pub modified: Option<i64>,
    pub author: Option<String>,
}

pub struct Loaded {
    pub names: Names,
    /// the pages, sorted by id
    pub pages: Vec<Page>,
    pub media: Vec<MediaFile>,
    /// `conf/interwiki.conf` (and the shortcuts of DokuWiki itself): `wp` → `https://en.wikipedia.org/wiki/{NAME}`
    pub interwiki: HashMap<String, String>,
    pub changes: HashMap<String, Changes>,
    /// what was read as it is not, or left out, in words (for the report)
    pub notes: Vec<String>,
    /// what of the pages and media files is not taken
    pub left_out: Vec<LeftOut>,
    /// the data folder, as the names below the input
    data: Vec<String>,
    /// the plugins named by `conf/plugins.local.php` or found as `lib/plugins` folders, for the report
    pub plugins: Vec<String>,
}

impl Loaded {
    /// The links of an archive that the host did not make (EXT-145), as paths below the input: each is said, and one where pages or
    /// media files are counts as left out; one in `conf/` or `data/meta` is settings or history.
    pub fn archive_links(&mut self, links: &[String]) {
        let within = |path: &str, dir: &str| path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'));
        let folders = ["pages", "media"].map(|f| below(&self.data, f).join("/"));
        for path in links {
            if folders.iter().any(|f| within(path, f) || within(f, path)) {
                say_links(vec![path.clone()], &mut self.notes, &mut self.left_out);
            } else {
                self.notes.push(left_out_note(path));
            }
        }
    }
}

/// What the report says of a link or special file that was left out: `path` is where it was, below the input.
pub fn left_out_note(path: &str) -> String {
    format!("{path}: a link or a special file, left out (it is never followed)")
}

/// The file `path` when it is at most `max` bytes, else an error (a file that grows while it is read is cut at the limit).
fn read_capped(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = shale_fsio::open_read(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(format!("larger than {} bytes", max));
    }
    Ok(bytes)
}

/// Read the DokuWiki in the folder `root` that the host handed over, taking at most `limits`.
pub(crate) fn load_within(root: &Path, limits: Limits) -> Result<Loaded, String> {
    let meta = std::fs::symlink_metadata(root).map_err(|e| format!("{} cannot be read ({e})", root.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    read_tree(root, limits)
}

/// What stopped a walk down from the input root ([`plain_dir`]).
enum Way {
    /// there is nothing at that path
    Missing,
    /// the path (below the input root) of the first link, special file or plain file on the way
    Link(String),
}

/// The folder `parts` below `root`, walked one name at a time with `symlink_metadata`: only real folders are accepted, so a link on
/// the way (`data`, `conf`, `data/pages`...) is never followed and nothing outside `root` is reached. `root` itself is the input the
/// host handed over.
fn plain_dir(root: &Path, parts: &[String]) -> Result<PathBuf, Way> {
    let mut at = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Err(_) => return Err(Way::Missing),
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(Way::Link(parts[..=i].join("/"))),
        }
    }
    Ok(at)
}

/// `base` and then `name`.
fn below(base: &[String], name: &str) -> Vec<String> {
    base.iter().cloned().chain([name.to_string()]).collect()
}

/// Whether `parts` (below `root`) names something that is there and is not a plain file: a folder, or a link or special file, which is
/// left out later and said. A link on the way to it is said now and counts as not there.
fn entry_at(root: &Path, parts: &[String], links: &mut Vec<String>) -> bool {
    let Some((last, dirs)) = parts.split_last() else { return true };
    match plain_dir(root, dirs) {
        Ok(dir) => std::fs::symlink_metadata(dir.join(last)).is_ok_and(|m| !m.is_file()),
        Err(Way::Link(path)) => {
            links.push(path);
            false
        }
        Err(Way::Missing) => false,
    }
}

/// Where the pages are, as the names below `root`: `data/pages`, `<top>/data/pages` (a tar of the whole DokuWiki folder), `pages` (a tar
/// of `data/` itself) or `<top>/pages`. Returns the data folder and the folder that holds `conf/` (next to `data/`, or in the folder that
/// holds both; `conf/` of the root when the data is below one top folder and the root has one). Both are inside `root`: the folder above
/// the input is never looked at, and no link is followed on the way (a link among them is added to `links`).
fn find_data(root: &Path, links: &mut Vec<String>) -> Option<(Vec<String>, Vec<String>)> {
    let mut candidates: Vec<Vec<String>> = vec![Vec::new()];
    if let Ok(rd) = std::fs::read_dir(root) {
        let mut tops: Vec<String> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().to_str().map(String::from)).collect();
        tops.sort();
        candidates.extend(tops.into_iter().map(|t| vec![t]));
    }
    for c in candidates {
        let data = below(&c, "data");
        if entry_at(root, &below(&data, "pages"), links) {
            return Some((data, c));
        }
        if entry_at(root, &below(&c, "pages"), links) {
            let home = if c.is_empty() || plain_dir(root, &below(&[], "conf")).is_ok() { Vec::new() } else { c.clone() };
            return Some((c, home));
        }
    }
    None
}

/// Every file below the folder `rel` of `root` (the folder `label` of `data/`) as (the parts of its path below it, its path). A link, a
/// device or any other thing that is not a file or a folder is not followed and not opened: its path is added to `links`, and so
/// is a link on the way to the folder. Folders deeper than [`MAX_DEPTH`] are an error: the source is refused.
fn files_below(root: &Path, rel: &[String], cap: usize, label: &str, links: &mut Vec<String>) -> Result<Vec<(Vec<String>, PathBuf)>, String> {
    fn walk(dir: &Path, parts: &mut Vec<String>, out: &mut Vec<(Vec<String>, PathBuf)>, cap: usize, label: &str, links: &mut Vec<String>) -> Result<(), String> {
        if parts.len() > MAX_DEPTH {
            return Err(format!("{} is nested more than {MAX_DEPTH} folders deep: refused", dir.display()));
        }
        // an entry that cannot be read is an error like the folder itself: nothing is skipped without a word
        let unread = |e: std::io::Error| format!("{} cannot be read ({e})", dir.display());
        let mut entries = std::fs::read_dir(dir).map_err(unread)?.collect::<Result<Vec<_>, _>>().map_err(unread)?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
            let Some(name) = entry.file_name().to_str().map(String::from) else { return Err(format!("{} has a name that is no text: refused", path.display())) };
            if meta.is_dir() {
                parts.push(name);
                walk(&path, parts, out, cap, label, links)?;
                parts.pop();
            } else if meta.is_file() {
                if out.len() >= cap {
                    return Err(format!("{} holds more than {cap} files: refused", dir.display()));
                }
                let mut p = parts.clone();
                p.push(name);
                out.push((p, path));
            } else {
                let shown: Vec<&str> = parts.iter().map(String::as_str).chain([name.as_str()]).collect();
                links.push(format!("{label}/{}", shown.join("/")));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    match plain_dir(root, rel) {
        Ok(dir) => walk(&dir, &mut Vec::new(), &mut out, cap, label, links)?,
        Err(Way::Link(path)) => links.push(path),
        Err(Way::Missing) => {}
    }
    Ok(out)
}

/// The text of `conf/<name>` when it is a plain file of a fair size. A link or a special file is left out and said, never followed; a
/// file that is not there is not an error.
fn read_conf(conf: Option<&Path>, name: &str, notes: &mut Vec<String>) -> Option<String> {
    let conf = conf?;
    let meta = std::fs::symlink_metadata(conf.join(name)).ok()?;
    if !meta.is_file() {
        notes.push(left_out_note(&format!("conf/{name}")));
        return None;
    }
    read_capped(&conf.join(name), MAX_SMALL).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The settings of the wiki from the files of `conf/` that are read: how names are encoded, the interwiki shortcuts, the plugins. The
/// folder `conf` is the one in `home` (below the input); a link instead of it, or of one of the files, is left out and said.
fn read_settings(root: &Path, home: &[String], notes: &mut Vec<String>) -> (Names, HashMap<String, String>, Vec<String>) {
    // the configuration: conf/local.php says how names are encoded
    let conf = match plain_dir(root, &below(home, "conf")) {
        Ok(dir) => Some(dir),
        Err(Way::Link(path)) => {
            notes.push(left_out_note(&path));
            None
        }
        Err(Way::Missing) => None,
    };
    let (names, mut conf_notes) = match read_conf(conf.as_deref(), "local.php", notes) {
        Some(text) => Names::from_local_php(&text),
        None => {
            notes.push("there is no conf/local.php: the defaults of DokuWiki are used (file names encoded as `url`, start page `start`)".to_string());
            (Names::default(), Vec::new())
        }
    };
    notes.append(&mut conf_notes);
    let mut interwiki: HashMap<String, String> =
        [("wp", "https://en.wikipedia.org/wiki/{NAME}"), ("doku", "https://www.dokuwiki.org/{NAME}"), ("wpde", "https://de.wikipedia.org/wiki/{NAME}")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if let Some(text) = read_conf(conf.as_deref(), "interwiki.conf", notes) {
        for line in text.lines().take(2000) {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let mut it = line.split_whitespace();
            if let (Some(key), Some(url), None) = (it.next(), it.next(), it.next()) {
                if (url.starts_with("https://") || url.starts_with("http://")) && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                    interwiki.insert(key.to_lowercase(), url.to_string());
                }
            }
        }
    }
    let mut plugins = Vec::new();
    for name in ["plugins.local.php", "plugins.required.php"] {
        if let Some(text) = read_conf(conf.as_deref(), name, notes) {
            for line in text.lines().take(2000) {
                if let Some(rest) = line.trim().strip_prefix("$plugins[") {
                    if let Some(p) = rest.split(']').next() {
                        let p = p.trim_matches(|c| c == '\'' || c == '"');
                        if !p.is_empty() && p.len() <= 64 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && !plugins.contains(&p.to_string()) {
                            plugins.push(p.to_string());
                        }
                    }
                }
            }
        }
    }
    plugins.sort();
    (names, interwiki, plugins)
}

fn read_tree(root: &Path, limits: Limits) -> Result<Loaded, String> {
    let mut notes = Vec::new();
    let mut links = Vec::new();
    let Some((data, home)) = find_data(root, &mut links) else {
        let mut why = "no DokuWiki found: there is no `data/pages` folder (name the tar of the `data/` folder, or the folder itself)".to_string();
        if !links.is_empty() {
            why.push_str(&format!(" ({})", links.iter().map(|p| left_out_note(p)).collect::<Vec<_>>().join("; ")));
        }
        return Err(why);
    };
    let mut left_out = Vec::new();
    links.sort();
    links.dedup();
    say_links(links, &mut notes, &mut left_out);
    let (names, interwiki, plugins) = read_settings(root, &home, &mut notes);
    let history = change_files(root, &data, &names, &mut notes)?;
    let (pages, changes) = read_pages(root, &data, &names, &history, limits, &mut notes, &mut left_out)?;
    // the media
    let mut media = Vec::new();
    let mut over = Vec::new();
    let mut links = Vec::new();
    let found = files_below(root, &below(&data, "media"), MAX_MEDIA + 1000, "media", &mut links)?;
    say_links(links, &mut notes, &mut left_out);
    for (parts, path) in found {
        let all: Vec<&str> = parts.iter().map(String::as_str).collect();
        let Some(id) = names.id_of(&all) else {
            leave_out(&mut left_out, "media file", "the file name makes no media id", format!("media/{}", parts.join("/")));
            continue;
        };
        if media.len() >= limits.media {
            over.push(id);
            continue;
        }
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > limits.media_bytes) {
            leave_out(&mut left_out, "media file", &format!("the file is larger than {} MB", limits.media_bytes >> 20), id);
            continue;
        }
        media.push(MediaFile { id, path });
    }
    if !over.is_empty() {
        let why = format!("there are more than {} media files", limits.media);
        notes.push(format!("{why}: the rest is left out"));
        left_out.push(LeftOut { what: "media file", why, ids: over });
    }
    Ok(Loaded { names, pages, media, interwiki, changes, notes, left_out, data, plugins })
}

/// The `data/meta/<id>.changes` files by page id: only their paths, a record is read with its page.
fn change_files(root: &Path, data: &[String], names: &Names, notes: &mut Vec<String>) -> Result<HashMap<String, PathBuf>, String> {
    let mut out = HashMap::new();
    let mut links = Vec::new();
    let found = files_below(root, &below(data, "meta"), MAX_PAGES * 3, "meta", &mut links)?;
    // (history, not pages: a note only)
    notes.extend(links.iter().map(|p| left_out_note(p)));
    for (parts, path) in found {
        let Some((file, dirs)) = parts.split_last() else { continue };
        let Some(stem) = file.strip_suffix(".changes") else { continue };
        let mut all: Vec<&str> = dirs.iter().map(String::as_str).collect();
        all.push(stem);
        if let Some(id) = names.id_of(&all) {
            out.insert(id, path);
        }
    }
    Ok(out)
}

/// The pages, sorted by id, and their change records. At most `limits.pages` pages are taken and `limits.held` bytes of ids, texts
/// (as kept: decoding what is not UTF-8 makes it longer) and authors are kept (IMP-112): the first page that does not fit ends the
/// taking. Every page that is not taken, for whatever reason, is added to `left_out`; a file that is left out is not read.
fn read_pages(root: &Path, data: &[String], names: &Names, history: &HashMap<String, PathBuf>, limits: Limits, notes: &mut Vec<String>, left_out: &mut Vec<LeftOut>) -> Result<(Vec<Page>, HashMap<String, Changes>), String> {
    let mut pages = Vec::new();
    let mut changes = HashMap::new();
    let mut seen = HashSet::new();
    let (mut held, mut full) = (0u64, false);
    let (mut over_held, mut over_count) = (Vec::new(), Vec::new());
    let mut links = Vec::new();
    let found = files_below(root, &below(data, "pages"), MAX_PAGES + 1000, "pages", &mut links)?;
    say_links(links, notes, left_out);
    for (parts, path) in found {
        let Some((file, dirs)) = parts.split_last() else { continue };
        let Some(stem) = file.strip_suffix(".txt") else { continue };
        let mut all: Vec<&str> = dirs.iter().map(String::as_str).collect();
        all.push(stem);
        let Some(id) = names.id_of(&all) else {
            leave_out(left_out, "page", "the file name makes no page id", format!("pages/{}", parts.join("/")));
            continue;
        };
        if full || pages.len() >= limits.pages {
            if seen.insert(id.clone()) {
                let list = if full { &mut over_held } else { &mut over_count };
                list.push(id);
            } else {
                leave_out_twice(left_out, &parts);
            }
            continue;
        }
        let room = (limits.held - held).checked_sub(id.len() as u64);
        let len = std::fs::metadata(&path).map_or(0, |m| m.len());
        let room = match room {
            Some(room) if len <= room || len > limits.page_bytes => room,
            _ => {
                full = true;
                if seen.insert(id.clone()) {
                    over_held.push(id);
                } else {
                    leave_out_twice(left_out, &parts);
                }
                continue;
            }
        };
        if len > limits.page_bytes {
            leave_out(left_out, "page", &format!("the file is larger than {} MB", limits.page_bytes >> 20), id);
            continue;
        }
        let bytes = match read_capped(&path, room.min(limits.page_bytes)) {
            Ok(b) => b,
            Err(e) => {
                leave_out(left_out, "page", "the file cannot be read", format!("{id}: {e}"));
                continue;
            }
        };
        if !seen.insert(id.clone()) {
            leave_out_twice(left_out, &parts);
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let record = history.get(&id).and_then(|p| read_capped(p, MAX_SMALL).ok()).map(|b| parse_changes(&String::from_utf8_lossy(&b)));
        let author = record.as_ref().and_then(|c| c.author.as_ref()).map_or(0, String::len);
        let cost = (id.len() + text.len() + author) as u64;
        if cost > limits.held - held {
            full = true;
            over_held.push(id);
            continue;
        }
        held += cost;
        if let Some(record) = record {
            changes.insert(id.clone(), record);
        }
        pages.push(Page { id, text });
    }
    if !over_held.is_empty() {
        let why = format!("the pages are more than {} MB in all", limits.held >> 20);
        // first, so that the bounded summary (IMP-109) always says it
        notes.insert(0, format!("{why}: {} page{} left out", over_held.len(), if over_held.len() == 1 { " was" } else { "s were" }));
        left_out.push(LeftOut { what: "page", why, ids: over_held });
    }
    if !over_count.is_empty() {
        let why = format!("there are more than {} pages", limits.pages);
        notes.push(format!("{why}: the rest is left out"));
        left_out.push(LeftOut { what: "page", why, ids: over_count });
    }
    pages.sort_by(|a, b| a.id.cmp(&b.id));
    Ok((pages, changes))
}

/// A `.changes` file: one change per line, `timestamp \t ip \t type \t id \t user \t summary \t extra`. The first line is the
/// creation (or the oldest change kept), the last is the newest.
pub fn parse_changes(text: &str) -> Changes {
    let mut rows = text.lines().filter(|l| !l.trim().is_empty()).take(100_000).filter_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        let at = f.first()?.trim().parse::<i64>().ok().filter(|t| (0..=32_503_680_000).contains(t))?;
        let user = f.get(4).map(|u| u.trim()).filter(|u| !u.is_empty() && u.len() <= 64 && !u.chars().any(char::is_control)).map(String::from);
        Some((at, user))
    });
    let first = rows.next();
    let last = rows.last().or_else(|| first.clone());
    Changes { created: first.as_ref().map(|r| r.0), modified: last.as_ref().map(|r| r.0), author: last.and_then(|r| r.1) }
}
