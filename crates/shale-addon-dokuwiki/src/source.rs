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
use std::collections::HashMap;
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
    /// the plugins named by `conf/plugins.local.php` or found as `lib/plugins` folders, for the report
    pub plugins: Vec<String>,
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

/// Read the DokuWiki in the folder `root` that the host handed over.
pub fn load(root: &Path) -> Result<Loaded, String> {
    let meta = std::fs::symlink_metadata(root).map_err(|e| format!("{} cannot be read ({e})", root.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    read_tree(root)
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
fn entry_at(root: &Path, parts: &[String], notes: &mut Vec<String>) -> bool {
    let Some((last, dirs)) = parts.split_last() else { return true };
    match plain_dir(root, dirs) {
        Ok(dir) => std::fs::symlink_metadata(dir.join(last)).is_ok_and(|m| !m.is_file()),
        Err(Way::Link(path)) => {
            notes.push(left_out_note(&path));
            false
        }
        Err(Way::Missing) => false,
    }
}

/// Where the pages are, as the names below `root`: `data/pages`, `<top>/data/pages` (a tar of the whole DokuWiki folder), `pages` (a tar
/// of `data/` itself) or `<top>/pages`. Returns the data folder and the folder that holds `conf/` (next to `data/`, or in the folder that
/// holds both; `conf/` of the root when the data is below one top folder and the root has one). Both are inside `root`: the folder above
/// the input is never looked at, and no link is followed on the way (a link among them is said in `notes`).
fn find_data(root: &Path, notes: &mut Vec<String>) -> Option<(Vec<String>, Vec<String>)> {
    let mut candidates: Vec<Vec<String>> = vec![Vec::new()];
    if let Ok(rd) = std::fs::read_dir(root) {
        let mut tops: Vec<String> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().to_str().map(String::from)).collect();
        tops.sort();
        candidates.extend(tops.into_iter().map(|t| vec![t]));
    }
    for c in candidates {
        let data = below(&c, "data");
        if entry_at(root, &below(&data, "pages"), notes) {
            return Some((data, c));
        }
        if entry_at(root, &below(&c, "pages"), notes) {
            let home = if c.is_empty() || plain_dir(root, &below(&[], "conf")).is_ok() { Vec::new() } else { c.clone() };
            return Some((c, home));
        }
    }
    None
}

/// Every file below the folder `rel` of `root` (the folder `label` of `data/`) as (the parts of its path below it, its path). A link, a
/// device or any other thing that is not a file or a folder is not followed and not opened: it is left out and said in `notes`, and so
/// is a link on the way to the folder. Folders deeper than [`MAX_DEPTH`] are an error: the source is refused.
fn files_below(root: &Path, rel: &[String], cap: usize, label: &str, notes: &mut Vec<String>) -> Result<Vec<(Vec<String>, PathBuf)>, String> {
    fn walk(dir: &Path, parts: &mut Vec<String>, out: &mut Vec<(Vec<String>, PathBuf)>, cap: usize, label: &str, notes: &mut Vec<String>) -> Result<(), String> {
        if parts.len() > MAX_DEPTH {
            return Err(format!("{} is nested more than {MAX_DEPTH} folders deep: refused", dir.display()));
        }
        let mut entries: Vec<_> = std::fs::read_dir(dir).map_err(|e| format!("{} cannot be read ({e})", dir.display()))?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
            let Some(name) = entry.file_name().to_str().map(String::from) else { return Err(format!("{} has a name that is no text: refused", path.display())) };
            if meta.is_dir() {
                parts.push(name);
                walk(&path, parts, out, cap, label, notes)?;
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
                notes.push(left_out_note(&format!("{label}/{}", shown.join("/"))));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    match plain_dir(root, rel) {
        Ok(dir) => walk(&dir, &mut Vec::new(), &mut out, cap, label, notes)?,
        Err(Way::Link(path)) => notes.push(left_out_note(&path)),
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

fn read_tree(root: &Path) -> Result<Loaded, String> {
    let mut notes = Vec::new();
    let Some((data, home)) = find_data(root, &mut notes) else {
        let mut why = "no DokuWiki found: there is no `data/pages` folder (name the tar of the `data/` folder, or the folder itself)".to_string();
        if !notes.is_empty() {
            why.push_str(&format!(" ({})", notes.join("; ")));
        }
        return Err(why);
    };
    let (names, interwiki, plugins) = read_settings(root, &home, &mut notes);
    // the pages
    let mut pages = Vec::new();
    let mut seen = HashMap::new();
    for (parts, path) in files_below(root, &below(&data, "pages"), MAX_PAGES + 1000, "pages", &mut notes)? {
        let Some((file, dirs)) = parts.split_last() else { continue };
        let Some(stem) = file.strip_suffix(".txt") else { continue };
        let mut all: Vec<&str> = dirs.iter().map(String::as_str).collect();
        all.push(stem);
        let Some(id) = names.id_of(&all) else {
            notes.push(format!("pages/{}: a file name that makes no page id: left out", parts.join("/")));
            continue;
        };
        if pages.len() >= MAX_PAGES {
            notes.push(format!("more than {MAX_PAGES} pages: the rest is left out"));
            break;
        }
        let bytes = match read_capped(&path, MAX_PAGE_BYTES) {
            Ok(b) => b,
            Err(e) => {
                notes.push(format!("page {id}: {e}: left out"));
                continue;
            }
        };
        if seen.insert(id.clone(), ()).is_some() {
            notes.push(format!("page {id} is in the source twice: the first one is taken"));
            continue;
        }
        pages.push(Page { id, text: String::from_utf8_lossy(&bytes).into_owned() });
    }
    pages.sort_by(|a, b| a.id.cmp(&b.id));
    // the media
    let mut media = Vec::new();
    for (parts, path) in files_below(root, &below(&data, "media"), MAX_MEDIA + 1000, "media", &mut notes)? {
        let all: Vec<&str> = parts.iter().map(String::as_str).collect();
        let Some(id) = names.id_of(&all) else {
            notes.push(format!("media/{}: a file name that makes no media id: left out", parts.join("/")));
            continue;
        };
        if media.len() >= MAX_MEDIA {
            notes.push(format!("more than {MAX_MEDIA} media files: the rest is left out"));
            break;
        }
        let too_big = std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_MEDIA_BYTES);
        if too_big {
            notes.push(format!("media {id} is larger than {} MB: left out", MAX_MEDIA_BYTES >> 20));
            continue;
        }
        media.push(MediaFile { id, path });
    }
    // data/meta/<id>.changes
    let mut changes = HashMap::new();
    for (parts, path) in files_below(root, &below(&data, "meta"), MAX_PAGES * 3, "meta", &mut notes)? {
        let Some((file, dirs)) = parts.split_last() else { continue };
        let Some(stem) = file.strip_suffix(".changes") else { continue };
        let mut all: Vec<&str> = dirs.iter().map(String::as_str).collect();
        all.push(stem);
        let Some(id) = names.id_of(&all) else { continue };
        if let Ok(bytes) = read_capped(&path, MAX_SMALL) {
            changes.insert(id, parse_changes(&String::from_utf8_lossy(&bytes)));
        }
    }
    Ok(Loaded { names, pages, media, interwiki, changes, notes, plugins })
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
