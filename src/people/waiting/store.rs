//! Where a waiting value is kept (PPL-061, ADR-0086): one JSON file each in the hidden folder `.waiting/` of the note's address book. A file
//! holds a field that two devices changed differently, or the SHA-256 of a new value of a source that the person declined (PPL-065), never
//! forgotten data. The files come from other devices through git, so every one is read as hostile input: bounded in size and number, no link
//! is followed, a path that leaves its book is refused, and a file that cannot be read is named and left where it is.

use crate::git::TreeGuard;
use crate::vault_path::VaultPath;
use crate::{fsutil, markdown, vault};
use serde_json::{Map, Value};
use std::io::{self, Read as _};
use std::path::{Component, Path, PathBuf};

/// The hidden folder of an address book.
pub const DIR: &str = ".waiting";
/// The version of the files written here.
const FORMAT: u64 = 1;
/// The largest file that is read: a value is one line of a note.
pub const MAX_FILE: usize = 64 * 1024;
/// The most files of one book that are read; a book with more says so.
pub const MAX_FILES: usize = 5000;

/// What a file asks or remembers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// two devices changed the field differently (SYNC-133): `value` is this device's, `against` the one the note took, both YAML text
    Field { value: String, against: String },
    /// a new value of a source that the person declined: the SHA-256 of it, never the value (PPL-065)
    Declined { sha256: String },
}

/// What a file holds, as it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// the note, vault relative
    pub note: PathBuf,
    /// the ids of the note's `identities`, to find it after a rename by another program (PPL-067)
    pub identities: Vec<String>,
    pub field: String,
    /// the device or the source
    pub source: String,
    /// `YYYY-MM-DD`
    pub day: String,
    pub kind: Kind,
}

/// A waiting file that was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// the file, vault relative
    pub file: PathBuf,
    /// the folder of its address book, vault relative
    pub book: PathBuf,
    pub record: Record,
    /// the bytes that were read: the file is only removed or replaced while it holds them
    pub bytes: Vec<u8>,
}

/// Why a file in `.waiting/` is no entry. It is never deleted by Shale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Damaged(String),
    /// written by a newer Shale
    Newer(u64),
    TooLarge,
    /// more than [`MAX_FILES`] files in the folder: the rest was not read
    TooMany,
}

impl Problem {
    /// What the view says about the file.
    pub fn words(&self) -> String {
        match self {
            Problem::Damaged(why) => why.clone(),
            Problem::Newer(v) => format!("Written by a newer Shale (format {v}); update Shale to answer it."),
            Problem::TooLarge => "The waiting file is too large and is not read.".into(),
            Problem::TooMany => "There are too many waiting files in this folder; not all are read.".into(),
        }
    }
}

/// What the `.waiting/` folders of the books hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    pub stored: Vec<Stored>,
    pub problems: Vec<(PathBuf, Problem)>,
}

/// The folder of the address books `books` that holds the note `rel`, the longest one; `None` for a note that is in no book.
pub fn book_of<S: AsRef<str>>(rel: &Path, books: &[S]) -> Option<PathBuf> {
    let path = vault::rel_to_string(rel).to_lowercase();
    books.iter().map(|b| b.as_ref().trim().trim_matches('/')).filter(|b| !b.is_empty() && path.starts_with(&format!("{}/", b.to_lowercase()))).max_by_key(|b| b.len()).map(PathBuf::from)
}

/// `path` relative to its book, written with `/`: only plain names, so that it cannot leave the book.
fn inside_path(path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    let plain = !path.is_empty() && !path.contains('\\') && p.components().all(|c| matches!(c, Component::Normal(_)));
    (plain && VaultPath::new(p).is_ok() && markdown::strip_md_ext(path) != path).then(|| p.to_path_buf())
}

/// A field name that an answer may write: a plain top-level key, never the list of identities.
pub fn field_name_ok(field: &str) -> bool {
    !field.is_empty()
        && field.len() <= 100
        && field == field.trim()
        && !field.starts_with(['-', '#', '[', ']', '{', '}', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`', '?'])
        && !field.chars().any(|c| c == ':' || c.is_control())
        && !field.eq_ignore_ascii_case("identities")
}

/// A value an answer may write after `key: `: one line with one scalar (quoted or plain) and no comment, so that it can neither end the
/// front matter nor start another key, a block or an anchor. Empty is the empty value.
pub fn value_ok(value: &str) -> bool {
    if value.len() > MAX_FILE / 4 || value != value.trim() || value.chars().any(|c| c.is_control() && c != '\t') {
        return false;
    }
    match value.chars().next() {
        None => true,
        Some('"') => quoted_to_the_end(value, '"'),
        Some('\'') => quoted_to_the_end(value, '\''),
        Some('|' | '>' | '&' | '*' | '!' | '{' | '[' | '#' | '%' | '@' | '`') => false,
        Some(_) => markdown::cut_yaml_comment(value) == value && !value.contains(": ") && !value.ends_with(':') && !value.starts_with("- ") && value != "-",
    }
}

/// Whether the quoted scalar `v` ends at its last character and not before.
fn quoted_to_the_end(v: &str, q: char) -> bool {
    let inner = match v.len() {
        0 | 1 => return false,
        n if v.ends_with(q) => &v[1..n - 1],
        _ => return false,
    };
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        let escapes = (q == '"' && c == '\\') || (q == '\'' && c == '\'' && chars.peek() == Some(&'\''));
        if escapes {
            if chars.next().is_none() {
                return false;
            }
        } else if c == q {
            return false;
        }
    }
    true
}

/// The ids of the `identities` of a note's text, `<source>:<account>/<id>` (PPL-029).
pub fn identities(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut inside = false;
    let mut entry: Vec<(String, String)> = vec![];
    let mut flush = |entry: &mut Vec<(String, String)>| {
        let get = |name: &str| entry.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty());
        if let Some(id) = identity_id(get("source"), get("account"), get("id")) {
            out.push(id);
        }
        entry.clear();
    };
    for line in markdown::front_matter_head(text).lines() {
        let line = markdown::cut_yaml_comment(line);
        if line.trim() == "---" || line.trim().is_empty() {
            continue;
        }
        if !line.starts_with([' ', '\t', '-']) {
            flush(&mut entry);
            inside = line.split_once(':').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("identities"));
            continue;
        }
        if !inside {
            continue;
        }
        let field = line.trim_start();
        let field = match field.strip_prefix("- ") {
            Some(rest) => {
                flush(&mut entry);
                rest.trim_start()
            }
            None => field,
        };
        match field.split_once(": ") {
            Some((k, v)) => entry.push((k.trim().to_string(), markdown::yaml_scalar(v))),
            // an entry that is one text is the identity itself
            None => entry.extend((!field.ends_with(':') && field.contains(':')).then(|| ("id".to_string(), markdown::yaml_scalar(field)))),
        }
    }
    flush(&mut entry);
    out
}

/// `<source>:<account>/<id>`; an `id` that holds a `:` is the whole identity already.
pub fn identity_id(source: Option<&str>, account: Option<&str>, id: Option<&str>) -> Option<String> {
    let id = id?;
    if id.contains(':') {
        return Some(id.to_string());
    }
    let source = source?;
    Some(match account {
        Some(account) => format!("{source}:{account}/{id}"),
        None => format!("{source}:{id}"),
    })
}

/// The `.waiting/` folders of the books `books` of the vault at `root`, read. No link is followed; the hidden file that an interrupted save left beside a waiting
/// file is no second value (DATA-022).
pub fn read_all(root: &Path, books: &[String]) -> Contents {
    let mut out = Contents::default();
    for book in books {
        let book = PathBuf::from(book);
        let dir = book.join(DIR);
        if fsutil::ensure_no_links(root, &root.join(&dir)).is_err() {
            out.problems.push((dir, Problem::Damaged(crate::i18n::tr("waiting-problem-link"))));
            continue;
        }
        let Ok(entries) = std::fs::read_dir(root.join(&dir)) else { continue };
        let is_value = |n: &std::ffi::OsString| Path::new(n).extension().is_some_and(|e| e == "json") && !shale_fsio::is_save_leftover(&n.to_string_lossy());
        let mut names: Vec<std::ffi::OsString> = entries.filter_map(|e| e.ok()).map(|e| e.file_name()).filter(is_value).collect();
        names.sort();
        if names.len() > MAX_FILES {
            out.problems.push((dir.clone(), Problem::TooMany));
            names.truncate(MAX_FILES);
        }
        for name in names {
            let file = dir.join(name);
            match read_bytes(&root.join(&file)).and_then(|bytes| parse(&bytes, &book).map(|record| (record, bytes))) {
                Ok((record, bytes)) => out.stored.push(Stored { file, book: book.clone(), record, bytes }),
                Err(p) => out.problems.push((file, p)),
            }
        }
    }
    out
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, Problem> {
    let damaged = |e: io::Error| Problem::Damaged(e.to_string());
    if !std::fs::symlink_metadata(path).map_err(damaged)?.is_file() {
        return Err(Problem::Damaged(crate::i18n::tr("waiting-problem-link")));
    }
    let mut bytes = vec![];
    fsutil::open_read(path).map_err(damaged)?.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes).map_err(damaged)?;
    if bytes.len() > MAX_FILE {
        return Err(Problem::TooLarge);
    }
    Ok(bytes)
}

/// The record in `bytes`, a file of the book `book`.
pub fn parse(bytes: &[u8], book: &Path) -> Result<Record, Problem> {
    let bad = || Problem::Damaged(crate::i18n::tr("waiting-problem-content"));
    let map: Map<String, Value> = serde_json::from_slice(bytes).map_err(|_| bad())?;
    let format = map.get("format").and_then(Value::as_u64).ok_or_else(bad)?;
    if format > FORMAT {
        return Err(Problem::Newer(format));
    }
    let text = |key: &str, max: usize| map.get(key).and_then(Value::as_str).filter(|v| v.len() <= max && !v.chars().any(|c| c.is_control() && c != '\t')).map(str::to_string).ok_or_else(bad);
    let note = book.join(inside_path(&text("note", 4096)?).ok_or_else(bad)?);
    let identities = match map.get("identities") {
        Some(Value::Array(a)) if a.len() <= 100 => a.iter().map(|v| v.as_str().filter(|s| s.len() <= 1000).map(str::to_string).ok_or_else(bad)).collect::<Result<Vec<_>, _>>()?,
        _ => return Err(bad()),
    };
    let field = text("field", 100)?;
    let kind = match map.get("kind").and_then(Value::as_str) {
        Some("field") => {
            let (value, against) = (text("value", MAX_FILE)?, text("against", MAX_FILE)?);
            if !value_ok(&value) || !value_ok(&against) {
                return Err(bad());
            }
            Kind::Field { value, against }
        }
        Some("declined") => Kind::Declined { sha256: text("sha256", 64)? },
        _ => return Err(bad()),
    };
    if !field_name_ok(&field) {
        return Err(bad());
    }
    Ok(Record { note, identities, field, source: text("source", 200)?, day: text("day", 32)?, kind })
}

/// The bytes of the file of `record` in the book `book`.
fn render(record: &Record, book: &Path) -> io::Result<Vec<u8>> {
    let note = record.note.strip_prefix(book).map_err(|_| io::Error::other("the note is not in the address book"))?;
    let mut map = Map::new();
    map.insert("format".into(), FORMAT.into());
    map.insert("note".into(), vault::rel_to_string(note).into());
    map.insert("identities".into(), record.identities.clone().into());
    map.insert("field".into(), record.field.clone().into());
    map.insert("source".into(), record.source.clone().into());
    map.insert("day".into(), record.day.clone().into());
    match &record.kind {
        Kind::Field { value, against } => {
            map.insert("kind".into(), "field".into());
            map.insert("value".into(), value.clone().into());
            map.insert("against".into(), against.clone().into());
        }
        Kind::Declined { sha256 } => {
            map.insert("kind".into(), "declined".into());
            map.insert("sha256".into(), sha256.clone().into());
        }
    }
    let mut bytes = serde_json::to_vec_pretty(&map)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// The name of a waiting file with the random hex digits `random`. The letter in front keeps the check before a push, which looks at names too, from
/// taking digits at the start for a phone number (`00…`, #1838).
pub(crate) fn file_name(random: &str) -> String {
    format!("w{random}.json")
}

/// Write the new waiting file of `record` into the book `book` and give its vault path. A record that could not be read back (a value that no
/// answer may write, a file that is too large) is an error, so the caller keeps the value another way.
pub fn add(tree: &TreeGuard, root: &Path, book: &Path, record: &Record) -> io::Result<(PathBuf, Vec<u8>)> {
    tree.covers(root)?;
    let bytes = render(record, book)?;
    if bytes.len() > MAX_FILE || parse(&bytes, book).ok().as_ref() != Some(record) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the value cannot be kept as a waiting value"));
    }
    let file = book.join(DIR).join(file_name(&crate::random::random_hex(16)));
    put(root, &file, &bytes)?;
    Ok((file, bytes))
}

/// Make the file `file` (vault relative) with `bytes`; never replaces one.
fn put(root: &Path, file: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = vault::write_path(root, &root.join(file.parent().unwrap_or(Path::new(""))))?;
    crate::fsutil::make_dirs_in(root, &dir)?;
    let abs = vault::write_path(root, &root.join(file))?;
    fsutil::create_new(&abs, bytes)
}

/// Remove the file `file` (vault relative) if it still holds `bytes`; false when it is gone or holds something else.
pub fn remove(tree: &TreeGuard, root: &Path, file: &Path, bytes: &[u8]) -> io::Result<bool> {
    tree.covers(root)?;
    fsutil::remove_if_unchanged_in(root, &root.join(file), bytes)
}

/// Write the file of `stored` again as it was (the undo of an answer, PPL-068); a file that is there again is left alone.
pub fn restore(tree: &TreeGuard, root: &Path, file: &Path, bytes: &[u8]) -> io::Result<()> {
    tree.covers(root)?;
    match put(root, file, bytes) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && fsutil::read(root.join(file))? == bytes => Ok(()),
        other => other,
    }
}

/// A waiting file that has to follow its note (PPL-067): the file, the file it is afterwards (another one when the note goes into another
/// book), and the note's path before and after, all vault relative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Follow {
    pub file: PathBuf,
    pub to_file: PathBuf,
    pub was: PathBuf,
    pub now: PathBuf,
}

/// The waiting files that have to follow when `from` becomes `to`. A file of a note that leaves every book stays as it is.
pub fn follows(root: &Path, books: &[String], from: &Path, to: &Path) -> Vec<Follow> {
    let Some(book) = book_of(to, books) else { return Vec::new() };
    read_all(root, books)
        .stored
        .into_iter()
        .filter_map(|stored| {
            let rest = stored.record.note.strip_prefix(from).ok()?;
            let now = if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) };
            let to_file = if stored.book == book { stored.file.clone() } else { book.join(DIR).join(stored.file.file_name()?) };
            Some(Follow { file: stored.file, to_file, was: stored.record.note, now })
        })
        .collect()
}

/// The book whose `.waiting/` holds `file`, if it is one.
pub fn book_of_file(file: &Path) -> Option<&Path> {
    let dir = file.parent()?;
    (dir.file_name()? == DIR && file.extension().is_some_and(|e| e == "json")).then(|| dir.parent()).flatten()
}

/// The `identities` ids in the waiting file `file`; none when it is not there or cannot be read.
pub fn identities_in(root: &Path, file: &Path) -> Vec<String> {
    read_stored(root, file).ok().flatten().map_or_else(Vec::new, |s| s.record.identities)
}

/// The waiting file `file`, read through no link; `None` only when nothing is there. One that is there and cannot be read is an error.
fn read_stored(root: &Path, file: &Path) -> io::Result<Option<Stored>> {
    let book = book_of_file(file).ok_or_else(|| io::Error::other("not a waiting file"))?.to_path_buf();
    let abs = root.join(file);
    fsutil::ensure_no_links(root, &abs)?;
    match std::fs::symlink_metadata(&abs) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        found => found?,
    };
    let why = |p: Problem| io::Error::other(p.words());
    let bytes = read_bytes(&abs).map_err(why)?;
    let record = parse(&bytes, &book).map_err(why)?;
    Ok(Some(Stored { file: file.to_path_buf(), book, record, bytes }))
}

/// Make one waiting file follow its note. A file that is gone, or does not name `was` any more, is left alone, so this can be done again
/// after a stop at any point. The new file is written before the old one is removed.
pub fn follow(tree: &TreeGuard, root: &Path, f: &Follow) -> io::Result<()> {
    tree.covers(root)?;
    let Some(stored) = read_stored(root, &f.file)? else { return Ok(()) };
    if stored.record.note != f.was {
        return Ok(());
    }
    let book = book_of_file(&f.to_file).ok_or_else(|| io::Error::other("not a waiting file"))?;
    let inside = f.now.strip_prefix(book).map_err(|_| io::Error::other("the note is not in the address book"))?;
    let mut map: Map<String, Value> = serde_json::from_slice(&stored.bytes)?;
    map.insert("note".into(), vault::rel_to_string(inside).into());
    let mut bytes = serde_json::to_vec_pretty(&map)?;
    bytes.push(b'\n');
    if f.to_file == f.file {
        return match vault::replace_file_bytes(tree, root, &f.file, &stored.bytes, &bytes)? {
            vault::BytesWrite::Written => Ok(()),
            vault::BytesWrite::Changed { .. } => Err(io::Error::other("it was changed by another program meanwhile")),
        };
    }
    match put(root, &f.to_file, &bytes) {
        Err(e) if !(e.kind() == io::ErrorKind::AlreadyExists && fsutil::read(root.join(&f.to_file)).is_ok_and(|b| b == bytes)) => return Err(e),
        _ => {}
    }
    remove(tree, root, &f.file, &stored.bytes).map(|_| ())
}

/// PPL-067: the note `from` is `to` now: every waiting file that names it names `to`, in the folder of `to`'s book.
pub fn rename(tree: &TreeGuard, root: &Path, books: &[String], from: &Path, to: &Path) -> io::Result<()> {
    follows(root, books, from, to).iter().try_for_each(|f| follow(tree, root, f))
}
