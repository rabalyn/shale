//! Page names and the nesting of folders (XWIKI-021, XWIKI-022): a folder of the vault is a nested page of the space, a note is the
//! page `WebHome` of a space of its own below it, and a name never holds a character that a reference of the XWiki uses.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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

/// A short stable hash of a path, for the page names that would come out the same.
fn short_hash(s: &str) -> String {
    crate::digest::sha256_hex(s.as_bytes())[..6].to_string()
}

/// Where a page is: the spaces from the top one (the vault's space) down; the page itself is the `WebHome` of the last.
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

/// The page of every note: `notes` are the vault paths of the chosen notes, `target` the names of the space and its nested pages that the
/// home folder is (XWIKI-053), `home` the vault-relative home folder (empty: the top of the vault); every note is below `home`, and the folders
/// from there on are the nested pages. A note named like its folder, or `index`, is the page of the folder itself (as BOOK-002 picks a folder
/// note), a note in the home folder named `index` is the target's own page. Names that come out the same (or only differ in case) get a
/// short hash of the note's path (XWIKI-022). Returns the pages by note and the notes whose page name is not their own name.
pub fn pages(notes: &[PathBuf], target: &[String], home: &Path) -> (HashMap<PathBuf, PageRef>, Vec<PathBuf>) {
    let mut taken: HashSet<String> = HashSet::new();
    let mut out = HashMap::new();
    let mut changed = Vec::new();
    // the path of a note as it is below the home folder
    let below = |rel: &Path| rel.strip_prefix(home).unwrap_or(rel).to_path_buf();
    // folder notes first, so that a plain note of the same name is the one that is renamed
    let mut order: Vec<&PathBuf> = notes.iter().collect();
    order.sort_by_key(|p| (!is_folder_note(&below(p)), (*p).clone()));
    for rel in order {
        let sub = below(rel);
        let stem = sub.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dirs: Vec<String> = sub.parent().unwrap_or(Path::new("")).components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let mut raw_parts: Vec<String> = target.to_vec();
        raw_parts.extend(dirs);
        if !is_folder_note(&sub) {
            raw_parts.push(stem);
        }
        let mut spaces: Vec<String> = raw_parts.iter().map(|p| page_name(p)).collect();
        let natural = spaces.clone();
        let mut key = spaces.join("\u{1}").to_lowercase();
        if taken.contains(&key) {
            let last = spaces.last_mut().expect("a space");
            *last = format!("{last}-{}", short_hash(&crate::vault::rel_to_string(rel)));
            key = spaces.join("\u{1}").to_lowercase();
        }
        taken.insert(key);
        if spaces != natural || raw_parts != spaces {
            changed.push(rel.clone());
        }
        out.insert(rel.clone(), PageRef(spaces));
    }
    changed.sort();
    (out, changed)
}

/// Whether the note is the page of its folder: named like the folder, or `index` (and then not in the root, except `index`, the space's page).
pub fn is_folder_note(rel: &Path) -> bool {
    let stem = rel.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let folder = rel.parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_lowercase());
    stem == "index" || folder.is_some_and(|f| f == stem)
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
