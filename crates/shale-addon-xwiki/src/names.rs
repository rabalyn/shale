//! Page names and the nesting of folders (XWIKI-021, XWIKI-022): a folder of the vault is a nested page of the space, a note is the
//! page `WebHome` of a space of its own below it, and a name never holds a character that a reference of the XWiki uses. The notes are
//! the plan's keys: vault-relative paths with `/` (EXT-134), so nothing here knows a path of this computer.

use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// The longest name of a page, in characters.
const MAX_NAME: usize = 250;

/// A name as a page name: no character of an XWiki reference (`. : \ / @ ^`), none that breaks an address or a log (`% ? # " ' < > | * ;`
/// and the control characters), no space at the ends; never empty.
pub fn page_name(raw: &str) -> String {
    let mapped: String = raw.chars().map(|c| if c.is_control() || matches!(c, '.' | ':' | '\\' | '/' | '@' | '^' | '%' | '?' | '#' | '"' | '\'' | '<' | '>' | '|' | '*' | ';' | '&' | '[' | ']' | '{' | '}') { '_' } else { c }).collect();
    let name: String = mapped.trim().chars().take(MAX_NAME).collect();
    if name.is_empty() {
        "_".into()
    } else {
        name
    }
}

/// The first six hex digits of the SHA-256 of `text`: a short stable hash for names that would come out the same.
pub fn short_hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().take(3).map(|b| format!("{b:02x}")).collect()
}

/// Where a page is: the spaces from the top one (the target) down; the page itself is the `WebHome` of the last.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PageRef(pub Vec<String>);

impl PageRef {
    /// `Space.Folder.Note.WebHome`, the reference of the XWiki (a name holds none of the characters it escapes, XWIKI-022).
    pub fn reference(&self) -> String {
        format!("{}.WebHome", self.0.join("."))
    }

    /// The path of the REST API below `/rest/wikis/{wiki}`: `/spaces/A/spaces/B/pages/WebHome`, every name percent-encoded.
    pub fn rest_path(&self) -> String {
        let spaces: Vec<String> = self.0.iter().map(|s| format!("spaces/{}", encode(s))).collect();
        format!("/{}/pages/WebHome", spaces.join("/"))
    }

    /// Where the attachment `name` of this page is downloaded from, below the server's address: `/bin/download/Space/Folder/WebHome/clip.mp4`, every name
    /// percent-encoded. The check of an upload and the player of a video (XWIKI-143, XWIKI-146) build the address from this one function.
    pub fn download_path(&self, name: &str) -> String {
        let spaces: Vec<String> = self.0.iter().map(|s| encode(s)).collect();
        format!("/bin/download/{}/WebHome/{}", spaces.join("/"), encode(name))
    }
}

/// The address of the page in a browser (XWIKI-106): `{server}/bin/view/Space/Folder/Note/`, for another wiki than `xwiki`
/// `{server}/wiki/{wiki}/view/…`, every name percent-encoded. The status of the notes carries it as the `url` of an entry, so the host can offer a link.
pub fn view_url(server: &str, wiki: &str, page: &PageRef) -> String {
    let names: Vec<String> = page.0.iter().map(|n| encode(n)).collect();
    let (server, wiki) = (server.trim().trim_end_matches('/'), wiki.trim());
    if wiki.is_empty() || wiki == "xwiki" {
        format!("{server}/bin/view/{}/", names.join("/"))
    } else {
        format!("{server}/wiki/{}/view/{}/", encode(wiki), names.join("/"))
    }
}

/// A name for a path of the REST API or an attachment.
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The parts of a key (`a/b/c.md`).
fn parts(key: &str) -> Vec<&str> {
    key.split('/').collect()
}

/// The key as it is below the home folder `home` (empty: the top of the vault, else folder names joined with `/`): the key itself when it is
/// not below it.
fn below<'a>(key: &'a str, home: &str) -> &'a str {
    if home.is_empty() {
        return key;
    }
    key.strip_prefix(home).and_then(|r| r.strip_prefix('/')).unwrap_or(key)
}

/// The file name of a key without its last extension (`Setup.md` is `Setup`).
fn stem(file: &str) -> &str {
    match file.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s,
        _ => file,
    }
}

/// Whether the key is below the home folder (the whole vault when `home` is empty).
pub fn is_inside(key: &str, home: &str) -> bool {
    home.is_empty() || key.strip_prefix(home).is_some_and(|r| r.starts_with('/'))
}

/// The page of every note: `notes` are the plan keys of the chosen notes, `target` the names of the space and its nested pages that the
/// home folder is (XWIKI-053), `home` the vault-relative home folder (empty: the top of the vault); every note is below `home`, and the
/// folders from there on are the nested pages. A note named like its folder, or `index`, is the page of the folder itself (as BOOK-002
/// picks a folder note), a note in the home folder named `index` is the target's own page. Names that come out the same (or only differ in
/// case) get a short hash of the note's key (XWIKI-022). Returns the pages by note key and the keys whose page name is not their own name.
pub fn pages(notes: &[String], target: &[String], home: &str) -> (HashMap<String, PageRef>, Vec<String>) {
    let mut taken: HashSet<String> = HashSet::new();
    let mut out = HashMap::new();
    let mut changed = Vec::new();
    // folder notes first, so that a plain note of the same name is the one that is renamed
    let mut order: Vec<&String> = notes.iter().collect();
    order.sort_by_key(|k| (!is_folder_note(below(k, home)), parts(k).into_iter().map(String::from).collect::<Vec<_>>()));
    for key in order {
        let sub = below(key, home);
        let mut segments = parts(sub);
        let file = segments.pop().unwrap_or_default();
        let mut raw_parts: Vec<String> = target.to_vec();
        raw_parts.extend(segments.into_iter().map(String::from));
        if !is_folder_note(sub) {
            raw_parts.push(stem(file).to_string());
        }
        let mut spaces: Vec<String> = raw_parts.iter().map(|p| page_name(p)).collect();
        let natural = spaces.clone();
        let mut lower = spaces.join("\u{1}").to_lowercase();
        if taken.contains(&lower) {
            let last = spaces.last_mut().expect("a space");
            *last = format!("{last}-{}", short_hash(key));
            lower = spaces.join("\u{1}").to_lowercase();
        }
        taken.insert(lower);
        if spaces != natural || raw_parts != spaces {
            changed.push(key.clone());
        }
        out.insert(key.clone(), PageRef(spaces));
    }
    changed.sort();
    (out, changed)
}

/// Whether the note is the page of its folder: named like the folder, or `index` (and then not in the root, except `index`, the space's page).
pub fn is_folder_note(key: &str) -> bool {
    let mut segments = parts(key);
    let file = segments.pop().unwrap_or_default();
    let name = stem(file).to_lowercase();
    let folder = segments.last().map(|f| f.to_lowercase());
    name == "index" || folder.is_some_and(|f| f == name)
}

/// A name for an attachment: no path, no character that breaks a REST address or a reference.
pub fn attachment_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let name: String = base.chars().map(|c| if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | ';' | '#' | '%' | '[' | ']' | '{' | '}' | '@' | '^') { '_' } else { c }).collect();
    let name = name.trim().trim_matches('.').to_string();
    if name.is_empty() {
        "_".into()
    } else {
        name.chars().take(MAX_NAME).collect()
    }
}
