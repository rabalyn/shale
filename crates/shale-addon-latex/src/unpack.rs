//! Reading a template archive into a folder (EXT-273; moved from the host's `unpack.rs`, #1239): a `.zip` (CTAN, GitHub's "Download ZIP") or a `.tar.gz` (GitHub's archive of a
//! commit), and copying the person's folder. This is **hostile input**, and the helper is where it is parsed, in its sandbox: one function decides which names and kinds of entry
//! are accepted. Nothing is written outside the folder (no `..`, no absolute name, no drive or stream name, no backslash, no name Windows would change), a link, a device or a
//! pipe is refused, a name that comes twice is refused, an encrypted file is refused, and the sizes are limited so that a small archive cannot fill the disk: the entries, the
//! bytes of each file, the bytes in all and how much an archive may grow compared to its own size (a zip bomb). Everything is read and checked in memory before the first file
//! is written.

use shale_source_protocol::{EXPANSION_SLACK, MAX_ARCHIVE_BYTES, MAX_EXPANSION, MAX_SET_BYTES, MAX_SET_FILES, MAX_SET_FILE_BYTES};
use std::path::{Component, Path, PathBuf};

/// What an archive may unpack to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most bytes in all.
    pub total: u64,
    /// The most bytes of one file.
    pub file: u64,
    /// The most entries (files and folders).
    pub entries: usize,
}

impl Limits {
    /// The limits of an archive of `archive_len` bytes: the caps of the protocol, and at most [`MAX_EXPANSION`] times the archive's own size plus [`EXPANSION_SLACK`] in all.
    pub fn for_archive(archive_len: u64) -> Limits {
        let grown = archive_len.saturating_mul(MAX_EXPANSION).saturating_add(EXPANSION_SLACK);
        Limits { total: MAX_SET_BYTES.min(grown), file: MAX_SET_FILE_BYTES, entries: MAX_SET_FILES }
    }
}

/// One thing of an archive: a folder (`data` none) or a file.
struct Entry {
    path: PathBuf,
    data: Option<Vec<u8>>,
}

/// Whether `part` is a name that every system the set may be used on keeps as it is: no device name, no trailing dot or space, none of `<>"|?*`.
fn portable_part(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |prefix: &str| stem.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit() && n != "0");
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT");
    !device && !part.ends_with(['.', ' ']) && !part.contains(['<', '>', '"', '|', '?', '*']) && part.len() <= 255
}

/// A name of an archive as a relative path of plain components, or why it is refused.
pub fn safe_path(raw: &str) -> Result<PathBuf, String> {
    let bad = |why: &str| Err(format!("the archive has an entry named {raw:?} ({why}): refused"));
    if raw.is_empty() {
        return bad("empty");
    }
    if raw.contains('\\') || raw.contains('\0') || raw.chars().any(char::is_control) {
        return bad("a backslash or a control character");
    }
    if raw.starts_with('/') {
        return bad("an absolute path");
    }
    let mut out = PathBuf::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => return bad("it climbs out of the folder"),
            p if p.contains(':') => return bad("a drive or stream name"),
            p if !portable_part(p) => return bad("a name Windows does not allow, such as a device name or a trailing dot or space"),
            p => out.push(p),
        }
    }
    if out.as_os_str().is_empty() {
        return bad("no name");
    }
    // belt and braces: whatever the splitting did, the result has only plain components
    if out.components().any(|c| !matches!(c, Component::Normal(_))) {
        return bad("not a plain relative path");
    }
    Ok(out)
}

/// A folder entry that names the archive's own top folder (`./` or `.`, which `tar -czf x.tar.gz .` writes first): nothing to make. Only a plain `.`/`./` qualifies: an absolute
/// name, `..` or anything with a real part still goes through [`safe_path`] and is refused.
fn is_own_folder(raw: &str) -> bool {
    !raw.is_empty() && !raw.starts_with('/') && raw.split('/').all(|p| p.is_empty() || p == ".")
}

/// CRC-32 (the checksum of zip and gzip).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?)))
}

fn u32_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?)))
}

fn inflate(raw: &[u8], size: u64, what: &str) -> Result<Vec<u8>, String> {
    let limit = usize::try_from(size).map_err(|_| format!("{what} is too large"))?;
    miniz_oxide::inflate::decompress_to_vec_with_limit(raw, limit).map_err(|e| format!("{what} cannot be unpacked ({e:?})"))
}

// ---------------------------------------------------------------- zip

/// The entries of a zip: central directory first, then each file's data (stored or deflated).
fn read_zip(b: &[u8], lim: Limits) -> Result<Vec<Entry>, String> {
    let broken = || "the zip file is damaged".to_string();
    let from = b.len().saturating_sub(22 + 65535);
    let eocd = (from..=b.len().saturating_sub(22)).rev().find(|&i| b.get(i..i + 4) == Some(&[0x50, 0x4b, 0x05, 0x06])).ok_or_else(broken)?;
    let count = u16_at(b, eocd + 10).ok_or_else(broken)?;
    let dir_at = usize::try_from(u32_at(b, eocd + 16).ok_or_else(broken)?).map_err(|_| broken())?;
    if count == 0xFFFF || dir_at == 0xFFFF_FFFF {
        return Err("zip64 files are not supported".into());
    }
    if count > lim.entries {
        return Err(format!("the archive has more than {} entries: refused", lim.entries));
    }
    let (mut at, mut total, mut entries) = (dir_at, 0u64, Vec::new());
    for _ in 0..count {
        if b.get(at..at + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            return Err(broken());
        }
        let (made_by, flags, method) = (u16_at(b, at + 4).ok_or_else(broken)?, u16_at(b, at + 8).ok_or_else(broken)?, u16_at(b, at + 10).ok_or_else(broken)?);
        let (crc, csize, usize_) = (u32_at(b, at + 16).ok_or_else(broken)?, u32_at(b, at + 20).ok_or_else(broken)?, u32_at(b, at + 24).ok_or_else(broken)?);
        let (n, m, k) = (u16_at(b, at + 28).ok_or_else(broken)?, u16_at(b, at + 30).ok_or_else(broken)?, u16_at(b, at + 32).ok_or_else(broken)?);
        let attrs = u32_at(b, at + 38).ok_or_else(broken)?;
        let local = usize::try_from(u32_at(b, at + 42).ok_or_else(broken)?).map_err(|_| broken())?;
        let raw_name = std::str::from_utf8(b.get(at + 46..at + 46 + n).ok_or_else(broken)?).map_err(|_| "the archive has a name that is not UTF-8: refused".to_string())?;
        at += 46 + n + m + k;
        // a link or another special file: the Unix mode is in the high bits when the zip was made on Unix
        let mode = (attrs >> 16) as u32;
        if made_by >> 8 == 3 && mode & 0o170000 != 0 && mode & 0o170000 != 0o100000 && mode & 0o170000 != 0o040000 {
            return Err(format!("the archive has {raw_name:?}, a link or a special file: refused"));
        }
        if raw_name.ends_with('/') && is_own_folder(raw_name) {
            continue;
        }
        let path = safe_path(raw_name)?;
        if raw_name.ends_with('/') {
            entries.push(Entry { path, data: None });
            continue;
        }
        if flags & 1 != 0 {
            return Err(format!("{raw_name:?} is encrypted: refused"));
        }
        if usize_ > lim.file {
            return Err(format!("{raw_name:?} is larger than {} MB: refused", lim.file >> 20));
        }
        total += usize_;
        if total > lim.total {
            return Err(format!("the archive unpacks to more than {} MB, far more than its own size: refused", lim.total >> 20));
        }
        if b.get(local..local + 4) != Some(&[0x50, 0x4b, 0x03, 0x04]) {
            return Err(broken());
        }
        let start = local + 30 + u16_at(b, local + 26).ok_or_else(broken)? + u16_at(b, local + 28).ok_or_else(broken)?;
        let raw = b.get(start..start + usize::try_from(csize).map_err(|_| broken())?).ok_or_else(broken)?;
        let data = match method {
            0 => raw.to_vec(),
            8 => inflate(raw, usize_, raw_name)?,
            other => return Err(format!("{raw_name:?} uses the compression method {other}, which is not supported")),
        };
        if data.len() as u64 != usize_ || u64::from(crc32(&data)) != crc {
            return Err(format!("{raw_name:?} is damaged (its checksum is wrong)"));
        }
        entries.push(Entry { path, data: Some(data) });
    }
    Ok(entries)
}

// ---------------------------------------------------------------- tar.gz

/// The deflated part of a gzip file (one member), checked against its trailer.
fn gunzip(b: &[u8], lim: Limits) -> Result<Vec<u8>, String> {
    let broken = || "the gzip file is damaged".to_string();
    if b.len() < 18 || b[0] != 0x1f || b[1] != 0x8b || b[2] != 8 {
        return Err(broken());
    }
    let flags = b[3];
    let mut at = 10;
    if flags & 4 != 0 {
        at += 2 + u16_at(b, at).ok_or_else(broken)?;
    }
    for bit in [8, 16] {
        if flags & bit != 0 {
            at += b.get(at..).ok_or_else(broken)?.iter().position(|&c| c == 0).ok_or_else(broken)? + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    let body = b.get(at..b.len() - 8).ok_or_else(broken)?;
    // (a tar adds headers and padding to its files: the limit of the whole stream is the limit of the files and a little more)
    let data = inflate(body, lim.total.saturating_add(lim.total / 8).saturating_add(1 << 20), "the gzip file")?;
    let (crc, size) = (u32_at(b, b.len() - 8).ok_or_else(broken)?, u32_at(b, b.len() - 4).ok_or_else(broken)?);
    if u64::from(crc32(&data)) != crc || data.len() as u64 & 0xFFFF_FFFF != size {
        return Err("the gzip file is damaged (its checksum is wrong)".into());
    }
    Ok(data)
}

/// An octal field of a tar header.
fn octal(field: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(field).ok()?.trim_matches(|c: char| c == '\0' || c == ' ');
    if text.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(text, 8).ok()
}

/// A NUL-ended text field.
fn text(field: &[u8]) -> String {
    String::from_utf8_lossy(field.split(|&c| c == 0).next().unwrap_or(&[])).into_owned()
}

/// The `path` of a pax extended header (`<length> path=<name>\n` records).
fn pax_path(data: &[u8]) -> Option<String> {
    let mut rest = data;
    while !rest.is_empty() {
        let space = rest.iter().position(|&c| c == b' ')?;
        let len: usize = std::str::from_utf8(&rest[..space]).ok()?.parse().ok()?;
        let record = rest.get(space + 1..len)?;
        if let Some(p) = record.strip_prefix(b"path=") {
            return Some(String::from_utf8_lossy(p.strip_suffix(b"\n").unwrap_or(p)).into_owned());
        }
        rest = rest.get(len..)?;
    }
    None
}

/// The entries of an (uncompressed) tar. A symbolic or hard link, a device, a pipe and every other special file are refused.
fn read_tar(b: &[u8], lim: Limits) -> Result<Vec<Entry>, String> {
    let broken = || "the tar file is damaged".to_string();
    let (mut at, mut total, mut entries) = (0usize, 0u64, Vec::new());
    let mut long_name: Option<String> = None;
    while at + 512 <= b.len() {
        let h = &b[at..at + 512];
        if h.iter().all(|&c| c == 0) {
            break;
        }
        let sum: u64 = h.iter().enumerate().map(|(i, &c)| if (148..156).contains(&i) { 32 } else { u64::from(c) }).sum();
        if octal(&h[148..156]) != Some(sum) {
            return Err(broken());
        }
        let size = octal(&h[124..136]).ok_or_else(broken)?;
        let kind = h[156];
        let body_at = at + 512;
        let len = usize::try_from(size).map_err(|_| broken())?;
        let end = body_at.checked_add(len).filter(|&e| e <= b.len()).ok_or_else(broken)?;
        let body = &b[body_at..end];
        at = body_at + len.div_ceil(512) * 512;
        let mut name = text(&h[0..100]);
        if &h[257..262] == b"ustar" && h[345] != 0 {
            name = format!("{}/{name}", text(&h[345..500]));
        }
        match kind {
            // global header of git archives (the commit id): nothing to unpack
            b'g' => continue,
            b'x' => {
                long_name = pax_path(body);
                continue;
            }
            b'L' => {
                long_name = Some(text(body));
                continue;
            }
            _ => {}
        }
        let name = long_name.take().unwrap_or(name);
        match kind {
            b'5' if is_own_folder(&name) => {}
            b'5' => entries.push(Entry { path: safe_path(&name)?, data: None }),
            b'0' | 0 | b'7' => {
                if size > lim.file {
                    return Err(format!("{name:?} is larger than {} MB: refused", lim.file >> 20));
                }
                total += size;
                if total > lim.total {
                    return Err(format!("the archive unpacks to more than {} MB, far more than its own size: refused", lim.total >> 20));
                }
                entries.push(Entry { path: safe_path(&name)?, data: Some(body.to_vec()) });
            }
            _ => return Err(format!("the archive has {name:?}, a link or a special file: refused")),
        }
        if entries.len() > lim.entries {
            return Err(format!("the archive has more than {} entries: refused", lim.entries));
        }
    }
    Ok(entries)
}

// ---------------------------------------------------------------- writing

/// A new file with `bytes` (never through a file or a link that is there already). It appears whole or not at all (the file crate that the program uses
/// too, #1366); it is not synced to disk, as the folders it goes into are the run's own (the compile's scratch folder, the set that the host takes whole).
pub fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    shale_fsio::create_new_scratch(path, bytes)
}

/// Copy `from` to the new file `to`, with the same guarantees as [`write_new`].
pub fn copy_new(from: &Path, to: &Path) -> std::io::Result<()> {
    shale_fsio::copy_new_scratch(from, to)
}

/// Unpack `bytes` (a zip or a gzipped tar, told apart by their first bytes) into `dest`, a folder that exists and is empty. Nothing is written when any entry is refused.
pub fn extract(bytes: &[u8], dest: &Path) -> Result<(), String> {
    extract_with(bytes, dest, Limits::for_archive(bytes.len() as u64))
}

/// [`extract`] with other limits (a test makes them small).
pub fn extract_with(bytes: &[u8], dest: &Path, lim: Limits) -> Result<(), String> {
    let entries = if bytes.starts_with(b"PK") {
        read_zip(bytes, lim)?
    } else if bytes.starts_with(&[0x1f, 0x8b]) {
        read_tar(&gunzip(bytes, lim)?, lim)?
    } else {
        return Err("that is neither a zip file nor a .tar.gz file".into());
    };
    let mut seen = std::collections::HashSet::new();
    for e in &entries {
        if e.data.is_some() && !seen.insert(e.path.clone()) {
            return Err(format!("the archive has {} twice: refused", e.path.display()));
        }
    }
    // no file may be a folder of another
    for e in entries.iter().filter(|e| e.data.is_some()) {
        if e.path.ancestors().skip(1).any(|a| seen.contains(a)) {
            return Err(format!("the archive has {} as a file and as a folder: refused", e.path.display()));
        }
    }
    for e in entries {
        let to = dest.join(&e.path);
        match e.data {
            None => std::fs::create_dir_all(&to).map_err(|x| format!("{} could not be made ({x})", to.display()))?,
            Some(data) => {
                if let Some(parent) = to.parent() {
                    std::fs::create_dir_all(parent).map_err(|x| format!("{} could not be made ({x})", parent.display()))?;
                }
                write_new(&to, &data).map_err(|x| format!("{} could not be written ({x})", to.display()))?;
            }
        }
    }
    Ok(())
}

/// Whether the text of an error of [`extract`] says that the archive is **damaged** (cut off, a wrong checksum, a body that does not inflate, no archive at all) and not that it was refused for what
/// it holds (a link, a name outside the folder, an encrypted file, a bomb, the limits): another copy of a damaged archive may be fine, another copy of a refused one is refused again (EXT-273).
pub fn is_damage(why: &str) -> bool {
    let inflate_limit = why.contains("HasMoreOutput");
    !inflate_limit && (why.contains(" is damaged") || why.contains("cannot be unpacked (") || why.contains("neither a zip file nor a .tar.gz"))
}

/// Read the archive file `path` (a plain file of at most [`MAX_ARCHIVE_BYTES`], not a link) and unpack it into `dest`.
pub fn extract_file(path: &Path, dest: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("the archive cannot be read ({e})"))?;
    if !meta.is_file() {
        return Err("the archive is not a plain file".into());
    }
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err(format!("the archive is larger than {} MB: refused", MAX_ARCHIVE_BYTES >> 20));
    }
    let bytes = shale_fsio::read(path).map_err(|e| format!("the archive cannot be read ({e})"))?;
    extract(&bytes, dest)
}

/// Copy the folder `src` into the empty folder `dest`. A link (which could lead anywhere) and anything that is not a plain file or folder is refused, and so is a folder that is
/// too big.
pub fn copy_folder(src: &Path, dest: &Path) -> Result<(), String> {
    fn walk(from: &Path, to: &Path, count: &mut usize, total: &mut u64) -> Result<(), String> {
        for entry in std::fs::read_dir(from).map_err(|e| format!("{} cannot be read ({e})", from.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let (path, target) = (entry.path(), to.join(entry.file_name()));
            let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
            *count += 1;
            if *count > MAX_SET_FILES {
                return Err(format!("the folder has more than {MAX_SET_FILES} files: refused"));
            }
            if meta.is_dir() {
                std::fs::create_dir(&target).map_err(|e| format!("{} could not be made ({e})", target.display()))?;
                walk(&path, &target, count, total)?;
            } else if meta.is_file() {
                *total += meta.len();
                if meta.len() > MAX_SET_FILE_BYTES || *total > MAX_SET_BYTES {
                    return Err(format!("the folder is larger than {} MB: refused", MAX_SET_BYTES >> 20));
                }
                copy_new(&path, &target).map_err(|e| format!("{} could not be copied ({e})", path.display()))?;
            } else {
                return Err(format!("{} is a link or a special file: refused", path.display()));
            }
        }
        Ok(())
    }
    let meta = std::fs::symlink_metadata(src).map_err(|e| format!("{} cannot be read ({e})", src.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", src.display()));
    }
    walk(src, dest, &mut 0, &mut 0)
}

/// The folder an unpacked archive keeps everything in (GitHub's `repo-<commit>/`, CTAN's `tuda-ci/`): `dir` itself when there is more than one thing in it.
pub fn single_root(dir: &Path) -> PathBuf {
    let mut it = match std::fs::read_dir(dir) {
        Ok(it) => it,
        Err(_) => return dir.to_path_buf(),
    };
    match (it.next(), it.next()) {
        (Some(Ok(only)), None) if only.file_type().is_ok_and(|t| t.is_dir()) && !matches!(only.file_name().to_str(), Some("tex" | "kinds" | "logo")) => only.path(),
        _ => dir.to_path_buf(),
    }
}
