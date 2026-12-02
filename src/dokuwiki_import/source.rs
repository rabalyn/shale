//! Reading the source of a DokuWiki import (IMP-088, IMP-089): a tar (`.tar`, `.tar.gz`, `.tgz`) or a folder with the
//! pages, the media, the meta files and the configuration of a DokuWiki. The source is hostile input: the archive is
//! unpacked by the one checked reader of the program (no path out of the folder, no link, no device, no name twice, sizes and counts
//! limited), a folder is walked without following a link and refused when it holds one, and every file that is read has a size
//! limit. Nothing here writes to the vault.

use super::names::Names;
use crate::pdf::tex::archive::{self, Limits};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The most bytes of an archive that are read, packed.
pub const MAX_ARCHIVE: u64 = 1 << 30;
/// What an archive may unpack to.
pub const LIMITS: Limits = Limits { total: 1 << 30, file: 100 << 20, entries: 100_000 };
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
    /// the unpacked archive: removed when this is dropped
    _unpacked: Option<Unpacked>,
}

struct Unpacked(PathBuf);

impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        // the private folder above it goes too when no other import uses it (it fails when it is not empty)
        if let Some(base) = self.0.parent() {
            let _ = std::fs::remove_dir(base);
        }
    }
}

/// Read the DokuWiki at `source`: a folder, or an archive file.
pub fn load(source: &Path) -> Result<Loaded, String> {
    let meta = std::fs::symlink_metadata(source).map_err(|e| format!("{} cannot be read ({e})", source.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a link: refused (name the folder or the file itself)", source.display()));
    }
    let (root, unpacked) = if meta.is_dir() {
        (source.to_path_buf(), None)
    } else if meta.is_file() {
        let bytes = crate::limits::read_capped(source, MAX_ARCHIVE).map_err(|e| format!("{} cannot be read ({e})", source.display()))?;
        let base = crate::fsutil::private_temp_root_in(&crate::userdirs::temp_dir(), "shale-dokuwiki-import").map_err(|e| format!("no private temporary folder ({e})"))?;
        let dest = unique_folder(&base)?;
        let guard = Unpacked(dest.clone());
        archive::extract_with(&bytes, &dest, LIMITS)?;
        drop(bytes);
        (dest, Some(guard))
    } else {
        return Err(format!("{} is neither a folder nor a file", source.display()));
    };
    let mut loaded = read_tree(&root)?;
    loaded._unpacked = unpacked;
    Ok(loaded)
}

fn unique_folder(base: &Path) -> Result<PathBuf, String> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..1000 {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = base.join(format!("unpack-{nanos}-{n}"));
        if std::fs::create_dir(&dir).is_ok() {
            return Ok(dir);
        }
    }
    Err("no free temporary folder".into())
}

/// Where the pages are: `<root>/data/pages`, `<root>/<top>/data/pages` (a tar of the whole DokuWiki folder), `<root>/pages` (a tar of
/// `data/` itself) or `<root>/<top>/pages`. Returns the data folder and the folder that holds `conf/` (next to `data/`, or in the
/// folder that holds both).
fn find_data(root: &Path) -> Option<(PathBuf, PathBuf)> {
    let is_dir = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let mut candidates = vec![root.to_path_buf()];
    if let Ok(rd) = std::fs::read_dir(root) {
        let mut tops: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| is_dir(p)).collect();
        tops.sort();
        candidates.extend(tops);
    }
    for c in candidates {
        if is_dir(&c.join("data").join("pages")) {
            return Some((c.join("data"), c));
        }
        if is_dir(&c.join("pages")) {
            let home = c.parent().filter(|p| p.join("conf").is_dir()).map(Path::to_path_buf).unwrap_or_else(|| c.clone());
            return Some((c, home));
        }
    }
    None
}

/// Every file below `dir` as (the parts of its path below `dir`, its path). A link, a device or any other thing that is not a file
/// or a folder is an error: the source is refused. Folders deeper than [`MAX_DEPTH`] are an error too.
fn files_below(dir: &Path, cap: usize) -> Result<Vec<(Vec<String>, PathBuf)>, String> {
    fn walk(dir: &Path, parts: &mut Vec<String>, out: &mut Vec<(Vec<String>, PathBuf)>, cap: usize) -> Result<(), String> {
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
                walk(&path, parts, out, cap)?;
                parts.pop();
            } else if meta.is_file() {
                if out.len() >= cap {
                    return Err(format!("{} holds more than {cap} files: refused", dir.display()));
                }
                let mut p = parts.clone();
                p.push(name);
                out.push((p, path));
            } else {
                return Err(format!("{} is a link or a special file: refused", path.display()));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    if std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        walk(dir, &mut Vec::new(), &mut out, cap)?;
    }
    Ok(out)
}

fn read_tree(root: &Path) -> Result<Loaded, String> {
    let (data, home) = find_data(root).ok_or("no DokuWiki found: there is no `data/pages` folder (name the tar of the `data/` folder, or the folder itself)")?;
    let mut notes = Vec::new();
    // the configuration: conf/local.php says how names are encoded
    let conf = home.join("conf");
    let read_conf = |name: &str| std::fs::symlink_metadata(conf.join(name)).ok().filter(|m| m.is_file()).and_then(|_| crate::limits::read_capped(&conf.join(name), MAX_SMALL).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
    let (names, mut conf_notes) = match read_conf("local.php") {
        Some(text) => Names::from_local_php(&text),
        None => {
            notes.push("there is no conf/local.php: the defaults of DokuWiki are used (file names encoded as `url`, start page `start`)".to_string());
            (Names::default(), Vec::new())
        }
    };
    notes.append(&mut conf_notes);
    let mut interwiki: HashMap<String, String> =
        [("wp", "https://en.wikipedia.org/wiki/{NAME}"), ("doku", "https://www.dokuwiki.org/{NAME}"), ("wpde", "https://de.wikipedia.org/wiki/{NAME}")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if let Some(text) = read_conf("interwiki.conf") {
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
        if let Some(text) = read_conf(name) {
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
    // the pages
    let mut pages = Vec::new();
    let mut seen = HashMap::new();
    for (parts, path) in files_below(&data.join("pages"), MAX_PAGES + 1000)? {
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
        let bytes = match crate::limits::read_capped(&path, MAX_PAGE_BYTES) {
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
    for (parts, path) in files_below(&data.join("media"), MAX_MEDIA + 1000)? {
        let all: Vec<&str> = parts.iter().map(String::as_str).collect();
        let Some(id) = names.id_of(&all) else {
            notes.push(format!("media/{}: a file name that makes no media id: left out", parts.join("/")));
            continue;
        };
        if media.len() >= MAX_MEDIA {
            notes.push(format!("more than {MAX_MEDIA} media files: the rest is left out"));
            break;
        }
        let too_big = std::fs::metadata(&path).is_ok_and(|m| m.len() > LIMITS.file);
        if too_big {
            notes.push(format!("media {id} is larger than {} MB: left out", LIMITS.file >> 20));
            continue;
        }
        media.push(MediaFile { id, path });
    }
    // data/meta/<id>.changes
    let mut changes = HashMap::new();
    for (parts, path) in files_below(&data.join("meta"), MAX_PAGES * 3)? {
        let Some((file, dirs)) = parts.split_last() else { continue };
        let Some(stem) = file.strip_suffix(".changes") else { continue };
        let mut all: Vec<&str> = dirs.iter().map(String::as_str).collect();
        all.push(stem);
        let Some(id) = names.id_of(&all) else { continue };
        if let Ok(bytes) = crate::limits::read_capped(&path, MAX_SMALL) {
            changes.insert(id, parse_changes(&String::from_utf8_lossy(&bytes)));
        }
    }
    Ok(Loaded { names, pages, media, interwiki, changes, notes, plugins, _unpacked: None })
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
