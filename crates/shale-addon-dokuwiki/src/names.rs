//! Names of a DokuWiki (IMP-090, IMP-093): the id of a page from its file, DokuWiki's own cleaning of
//! a typed link target, the relative forms of a link (`.:page`, `..:page`, `ns:`), and the file name
//! a note gets in the vault.

use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

/// `%XX` decoded (a `%` not followed by two hex digits stays as it is).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut bytes = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = |c: u8| (c as char).to_digit(16);
            if let (Some(x), Some(y)) = (h(b[i + 1]), h(b[i + 2])) {
                bytes.push((x * 16 + y) as u8);
                i += 3;
                continue;
            }
        }
        bytes.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// How the file names of `data/pages` and `data/media` encode what is not plain ASCII (`$conf['fnencode']`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FnEncode {
    /// `%c3%a4` for `ä` (DokuWiki's default; `safe`, the old mode, is read the same way and reported)
    Url,
    /// the name is the text itself
    Utf8,
}

/// The settings of `conf/local.php` (and `conf/dokuwiki.php`'s defaults) that decide how names are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    pub fnencode: FnEncode,
    /// `$conf['start']`: the name of the start page of a namespace
    pub start: String,
    /// `$conf['deaccent']`: 0 keeps accents, 1 removes them (`ä` → `a`), 2 romanizes (`ä` → `ae`)
    pub deaccent: u8,
    /// `$conf['sepchar']`: what replaces a character an id cannot hold
    pub sepchar: char,
}

impl Default for Names {
    fn default() -> Self {
        Names { fnencode: FnEncode::Url, start: "start".into(), deaccent: 1, sepchar: '_' }
    }
}

impl Names {
    /// What `conf/local.php` says (`$conf['key'] = 'value';`, in single or double quotes, or a bare number);
    /// everything else in the file is ignored. Returns the names and the words of what could not be read as it was.
    pub fn from_local_php(text: &str) -> (Names, Vec<String>) {
        let mut names = Names::default();
        let mut notes = Vec::new();
        for line in text.lines().take(5000) {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("$conf[") else { continue };
            let Some((key, value)) = rest.split_once(']') else { continue };
            let key = key.trim().trim_matches(|c| c == '\'' || c == '"');
            let Some(value) = value.trim().strip_prefix('=') else { continue };
            let value = value.trim().trim_end_matches(';').trim().trim_matches(|c| c == '\'' || c == '"');
            match key {
                "fnencode" => match value {
                    "utf-8" => names.fnencode = FnEncode::Utf8,
                    "safe" => notes.push("fnencode is `safe` (the old mode): the file names are read as `url` names".to_string()),
                    _ => {}
                },
                "start" if is_plain_name(value) => names.start = value.to_string(),
                "deaccent" => {
                    if let Ok(n) = value.parse::<u8>() {
                        if n <= 2 {
                            names.deaccent = n;
                        }
                    }
                }
                "sepchar" => {
                    let mut it = value.chars();
                    if let (Some(c), None) = (it.next(), it.next()) {
                        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                            names.sepchar = c;
                        }
                    }
                }
                _ => {}
            }
        }
        (names, notes)
    }

    /// The id of the page or media file whose path below `pages/` or `media/` is `rel` (parts split at `/`, a file's extension
    /// already removed for a page). `None` for a name that makes no id.
    pub fn id_of(&self, parts: &[&str]) -> Option<String> {
        let decoded: Vec<String> = parts
            .iter()
            .map(|p| match self.fnencode {
                FnEncode::Url => percent_decode(p),
                FnEncode::Utf8 => (*p).to_string(),
            })
            .collect();
        if decoded.is_empty() || decoded.iter().any(|p| p.is_empty() || p.contains(':') || p.contains('/') || p.contains('\\') || p.chars().any(char::is_control)) {
            return None;
        }
        Some(decoded.join(":"))
    }

    /// DokuWiki's `cleanID`: what a typed link target becomes (lower case, accents handled as `deaccent` says, characters an id
    /// cannot hold replaced by the separator character, empty parts dropped). `:` separates the parts; a leading and a
    /// trailing `:` are kept.
    pub fn clean_id(&self, raw: &str) -> String {
        let lead = raw.starts_with(':');
        let trail = raw.ends_with(':') && raw.len() > 1;
        // `.` and `..` (and the dots in front of the first name, `.name`) are the relative marker of DokuWiki: they stay
        let parts: Vec<String> = raw
            .split(':')
            .enumerate()
            .map(|(i, p)| {
                if p == "." || p == ".." {
                    return p.to_string();
                }
                let dots = if i == 0 { p.chars().take_while(|c| *c == '.').count().min(2) } else { 0 };
                let name = self.clean_part(&p[dots..]);
                if name.is_empty() {
                    String::new()
                } else {
                    format!("{}{name}", ".".repeat(dots))
                }
            })
            .filter(|p| !p.is_empty())
            .collect();
        let mut out = parts.join(":");
        if lead {
            out.insert(0, ':');
        }
        if trail {
            out.push(':');
        }
        out
    }

    fn clean_part(&self, part: &str) -> String {
        let lower = part.to_lowercase();
        let accents = match self.deaccent {
            0 => lower,
            n => deaccent(&lower, n == 2),
        };
        let mut out = String::new();
        for c in accents.chars() {
            let keep = c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.') || (!c.is_ascii() && c.is_alphanumeric());
            let c = if keep && !(c == '_' && self.sepchar != '_') { c } else { self.sepchar };
            if c == self.sepchar && out.ends_with(self.sepchar) {
                continue;
            }
            out.push(c);
        }
        out.trim_matches(|c| matches!(c, '_' | '-' | '.')).to_string()
    }
}

fn is_plain_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Accents removed (`é` → `e`) or, with `romanize`, the letters DokuWiki spells out (`ä` → `ae`, `ß` → `ss`).
fn deaccent(s: &str, romanize: bool) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let spelled = match c {
            'ß' => Some("ss"),
            'æ' => Some("ae"),
            'œ' => Some("oe"),
            'ø' => Some(if romanize { "oe" } else { "o" }),
            'đ' | 'ð' => Some("d"),
            'ł' => Some("l"),
            'ä' if romanize => Some("ae"),
            'ö' if romanize => Some("oe"),
            'ü' if romanize => Some("ue"),
            _ => None,
        };
        match spelled {
            Some(w) => out.push_str(w),
            None => out.extend(std::iter::once(c).nfd().filter(|d| !('\u{300}'..='\u{36f}').contains(d))),
        }
    }
    out
}

/// A link target made absolute: `current` is the id of the page the link is on, `target` what the link says (already without
/// `#section`). `.` and `..` climb as DokuWiki's `resolve_id` does, a target with a leading `:` is from the root and every other one,
/// `ns:page` too, is relative to the namespace of the page. `None` for a target that climbs above the root.
pub fn resolve_id(current: &str, target: &str) -> Option<String> {
    let ns: Vec<&str> = {
        let mut parts: Vec<&str> = current.split(':').collect();
        parts.pop();
        parts
    };
    let trail = target.ends_with(':');
    let mut parts: Vec<String>;
    if let Some(rest) = target.strip_prefix(':') {
        parts = rest.split(':').filter(|p| !p.is_empty()).map(String::from).collect();
    } else {
        // everything else is relative to the namespace of the page, `ns:page` too (the leading `:` is what makes an id absolute)
        parts = ns.iter().map(|s| s.to_string()).collect();
        for p in target.split(':') {
            match p {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                // `.name` (a leading dot with the name stuck to it) is the name in the current namespace
                p if p.starts_with("..") => {
                    parts.pop()?;
                    parts.push(p.trim_start_matches('.').to_string());
                }
                p if p.starts_with('.') => parts.push(p[1..].to_string()),
                p => parts.push(p.to_string()),
            }
        }
    }
    parts.retain(|p| !p.is_empty());
    let mut id = parts.join(":");
    if trail {
        id.push(':');
    }
    Some(id)
}

/// A name that is a file name on every system (DEV-049): no character Windows forbids, no trailing dot or space, no reserved
/// device name; never empty.
pub fn file_name(raw: &str) -> String {
    let mut name: String = raw.chars().map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c }).collect();
    name = name.trim_matches(|c| c == ' ' || c == '.').to_string();
    if name.is_empty() {
        name = "_".into();
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul") || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        name.insert(0, '_');
    }
    // far below every limit of a file name (the note's `.md` comes on top)
    name.chars().take(120).collect()
}

/// The vault path (below the import folder, `/` between the parts, no `.md`) of every page, by id.
///
/// A start page (`ns:start` or `ns:ns`) is the folder note of its namespace (`ns/ns`), the start page of the root is the folder
/// note of the import folder itself (`root_name`). Two ids that come to one path (a name changed by [`file_name`], or a
/// system that ignores case) get ` 2`, ` 3`, … The second list names the ids whose name had to change.
pub fn note_paths(ids: &[String], start: &str, root_name: &str) -> (HashMap<String, String>, Vec<(String, String)>) {
    let mut sorted: Vec<&String> = ids.iter().collect();
    // a start page claims its folder note before any other page can, and `ns:start` before `ns:ns`; then plain order
    sorted.sort_by_key(|id| (!is_start(id, start), id.rsplit(':').next() != Some(start), (*id).clone()));
    let mut taken: std::collections::HashSet<String> = std::collections::HashSet::new(); // lower-case paths
    let mut paths = HashMap::new();
    let mut changed = Vec::new();
    for id in sorted {
        let parts: Vec<&str> = id.split(':').collect();
        let (dirs, last) = parts.split_at(parts.len() - 1);
        let mut rel: Vec<String> = dirs.iter().map(|d| file_name(d)).collect();
        let mut natural: Vec<String> = dirs.iter().map(|d| (*d).to_string()).collect();
        if is_start(id, start) {
            let folder = rel.last().cloned().unwrap_or_else(|| file_name(root_name));
            natural.push(dirs.last().map_or_else(|| root_name.to_string(), |d| (*d).to_string()));
            rel.push(folder);
        } else {
            natural.push(last[0].to_string());
            rel.push(file_name(last[0]));
        }
        let base = rel.join("/");
        let mut path = base.clone();
        let mut n = 2;
        while taken.contains(&path.to_lowercase()) {
            path = format!("{base} {n}");
            n += 1;
        }
        taken.insert(path.to_lowercase());
        if path != natural.join("/") {
            changed.push((id.clone(), path.clone()));
        }
        paths.insert(id.clone(), path);
    }
    changed.sort();
    (paths, changed)
}

/// Whether the id is the start page of its namespace: its last part is `start`, or is the name of the namespace.
pub fn is_start(id: &str, start: &str) -> bool {
    let parts: Vec<&str> = id.split(':').collect();
    match parts.as_slice() {
        [only] => *only == start,
        [.., ns, last] => *last == start || last == ns,
        [] => false,
    }
}
