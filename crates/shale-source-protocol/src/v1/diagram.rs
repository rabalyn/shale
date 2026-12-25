//! The file-format contribution point for diagrams (#1435, ADR-0083, EXT-340 to EXT-344): what the manifest's `[[file_formats]]` declares and the
//! messages that open a diagram file, ask for one page and index files. A file format is a **reader**: the host prepares a read-only input folder,
//! the helper parses the file and leaves what the host paints (the display list of [`super::display_list`]) in an output folder. The helper
//! draws nothing and writes no vault file. Belongs to the protocol feature `diagrams` ([`super::feature::DIAGRAMS`]); the methods are used only
//! when both sides list it. Everything goes from the host to the helper; unknown fields are ignored (EXT-006).
//!
//! * [`FileFormatDecl`] is one `[[file_formats]]` entry (EXT-340); [`check_file_formats`] checks the whole table (EXT-342).
//! * [`DiagramOpen`] is the params of `diagram/open` and [`DiagramOpened`] its answer (EXT-344).
//! * [`DiagramPage`] is the params of `diagram/page` and [`DiagramPageFile`] its answer: the name of the display list in the output folder (EXT-345).
//! * [`DiagramIndex`] is the params of `diagram/index` and [`DiagramIndexed`] its answer (EXT-363).
//! * [`DiagramClose`] is the params of `diagram/close`; the answer has no field.
//!
//! **Not here yet:** `diagram/relink` (EXT-363) is added later; it changes nothing of what is written here, it only adds. The `session` is an id the host gives (the helper keeps
//! one open file per session); the host closes it with `diagram/close`.

use super::display_list::{check_chars, MAX_DISPLAY_ITEMS, MAX_DISPLAY_LIST_BYTES, MAX_LINK_CHARS, MAX_NAME_CHARS, MAX_TEXT_CHARS};
use super::engine::check_entry;
use super::importers::{plain_part, MAX_LABEL};
use crate::validate::{check_id, check_len, check_text, fail, Validate, ValidationError, MAX_ID, MAX_SMALL_LIST};
use serde::{Deserialize, Serialize};

/// `diagram/open` (host to helper): open one file and answer the [`DiagramOpened`] (EXT-344).
pub const DIAGRAM_OPEN: &str = "diagram/open";
/// `diagram/page` (host to helper): write the display list of one page and answer its [`DiagramPageFile`] (EXT-345).
pub const DIAGRAM_PAGE: &str = "diagram/page";
/// `diagram/index` (host to helper): the texts and links of every page of some files, for the links, the graph and the search (EXT-363).
pub const DIAGRAM_INDEX: &str = "diagram/index";
/// `diagram/close` (host to helper): forget a session and its input file (EXT-359).
pub const DIAGRAM_CLOSE: &str = "diagram/close";
/// Every method of the diagram point as far as it is built; the host sends no other (`diagram/relink` comes later).
pub const DIAGRAM_METHODS: [&str; 6] = [DIAGRAM_OPEN, DIAGRAM_PAGE, DIAGRAM_INDEX, DIAGRAM_CLOSE, super::DIAGRAM_EDIT, super::DIAGRAM_SAVE];

/// How many `[[file_formats]]` a manifest may declare (EXT-340).
pub const MAX_FILE_FORMATS: usize = 4;
/// The most suffixes of one format (EXT-340).
pub const MAX_FORMAT_SUFFIXES: usize = 8;
/// The longest suffix, dot included, in characters (EXT-340).
pub const MAX_SUFFIX_LEN: usize = 32;
/// The ceiling of `max_bytes` of a manifest: the file of a diagram, 32 MiB (EXT-340, EXT-360).
pub const MAX_FORMAT_BYTES: u64 = 32 << 20;
/// The ceiling of `max_pages` of a manifest (EXT-340, EXT-360).
pub const MAX_FORMAT_PAGES: u64 = 200;
/// The ceiling of `max_items` of a manifest: the items of one page (EXT-340, EXT-360).
pub const MAX_FORMAT_ITEMS: u64 = MAX_DISPLAY_ITEMS as u64;
/// The most notes `diagram/open` may answer.
pub const MAX_OPEN_NOTES: usize = 16;
/// The longest note or reason of `diagram/open` and the longest `error` of `diagram/index`, in characters.
pub const MAX_OPEN_TEXT: usize = 1000;
/// The most files one `diagram/index` call names.
pub const MAX_INDEX_FILES: usize = MAX_SMALL_LIST;

open_enum! {
    /// What a file format holds (EXT-340): only `diagram` is known; any other word makes the manifest invalid.
    FileFormatKind {
        Diagram = "diagram",
    }
}

/// What a format may use at most, as its manifest says (EXT-340); the host opens a file with these values, each at most its ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFormatLimits {
    /// The largest file, in bytes ([`MAX_FORMAT_BYTES`]).
    pub max_bytes: u64,
    /// The most pages of one file ([`MAX_FORMAT_PAGES`]).
    pub max_pages: u64,
    /// The most items of one page ([`MAX_FORMAT_ITEMS`]).
    pub max_items: u64,
}

impl FileFormatLimits {
    /// Each limit is at least 1 and at most its ceiling; `prefix` names the field in the error.
    fn check(&self, prefix: &str) -> Result<(), ValidationError> {
        for (name, value, ceiling) in [("max_bytes", self.max_bytes, MAX_FORMAT_BYTES), ("max_pages", self.max_pages, MAX_FORMAT_PAGES), ("max_items", self.max_items, MAX_FORMAT_ITEMS)] {
            if value == 0 || value > ceiling {
                return Err(fail(&format!("{prefix}.{name}"), format!("is {value}, which is not between 1 and {ceiling}")));
            }
        }
        Ok(())
    }
}

/// One `[[file_formats]]` entry of a manifest (EXT-340). The key is `<addon-id>/<id>` (EXT-043).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFormatDecl {
    pub id: String,
    /// Plain text, at most 80 characters.
    pub name: String,
    pub kind: FileFormatKind,
    /// The file suffixes the format claims, each with its dot and in lower case (`.drawio`, `.drawio.svg`); the longest suffix of a file name wins (EXT-341).
    pub suffixes: Vec<String>,
    /// The suffixes of `suffixes` whose files open read-only: `diagram/open` always answers a reason for them (EXT-344).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_only_suffixes: Vec<String>,
    /// The suffix of a new file of this format (editing); one of `suffixes`, not a read-only one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_suffix: Option<String>,
    /// The text of the menu entry that makes a new file ("New draw.io diagram"), plain text, at most 80 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu_label: Option<String>,
    /// The label of the open-with button of the system's own program ("draw.io"), plain text, at most 80 characters (EXT-364).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_name: Option<String>,
    /// The root elements of an XML file that make a plain `.xml` one of this format (EXT-518): the host offers to open a copy of such a file, it never claims `.xml`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xml_roots: Vec<String>,
    pub limits: FileFormatLimits,
}

/// Plain text of 1 to [`MAX_LABEL`] characters without a control character.
fn check_label(field: &str, text: &str) -> Result<(), ValidationError> {
    if text.trim().is_empty() || text.chars().count() > MAX_LABEL || text.chars().any(char::is_control) {
        return Err(fail(field, format!("is not plain text of 1 to {MAX_LABEL} characters")));
    }
    Ok(())
}

/// A suffix: a dot, then parts of lower-case ASCII letters and digits told apart by dots, none empty, at most [`MAX_SUFFIX_LEN`] characters; and not one Shale
/// opens itself (EXT-341).
fn check_suffix(field: &str, suffix: &str) -> Result<(), ValidationError> {
    let parts_ok = |body: &str| body.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
    let ok = suffix.len() <= MAX_SUFFIX_LEN && suffix.strip_prefix('.').is_some_and(parts_ok);
    if !ok {
        return Err(fail(field, format!("{suffix:?} is not a suffix: a dot, then lower-case letters and digits in parts told apart by dots, at most {MAX_SUFFIX_LEN} characters")));
    }
    if is_owned_suffix(suffix) {
        return Err(fail(field, format!("{suffix:?} is a suffix Shale opens itself and cannot be claimed alone (a longer one such as \".drawio.svg\" can)")));
    }
    Ok(())
}

/// Whether Shale opens files with this suffix itself, so that a format may not claim it alone (EXT-341): the notes, the drawings, the bases, the calendars, the
/// pictures, the audio and video and the text files of `src/vault.rs` `kind_of` and `src/media/mod.rs`, and `.excalidraw.md`. The suffix is valid ([`check_suffix`]).
fn is_owned_suffix(suffix: &str) -> bool {
    let body = suffix.trim_start_matches('.');
    body == "excalidraw.md" || (!body.contains('.') && OWNED_EXTENSIONS.contains(&body))
}

impl Validate for FileFormatDecl {
    fn validate(&self) -> Result<(), ValidationError> {
        plain_part("file_formats.id", &self.id)?;
        check_label("file_formats.name", &self.name)?;
        if self.kind != FileFormatKind::Diagram {
            return Err(fail("file_formats.kind", format!("{:?} is not a kind this Shale knows (only \"diagram\")", self.kind.as_str())));
        }
        if self.suffixes.is_empty() {
            return Err(fail("file_formats.suffixes", "is empty"));
        }
        for (field, list) in [("file_formats.suffixes", &self.suffixes), ("file_formats.read_only_suffixes", &self.read_only_suffixes)] {
            check_len(field, list.len(), MAX_FORMAT_SUFFIXES)?;
            for (i, s) in list.iter().enumerate() {
                check_suffix(field, s)?;
                if list[..i].contains(s) {
                    return Err(fail(field, format!("{s:?} is listed twice")));
                }
            }
        }
        if let Some(s) = self.read_only_suffixes.iter().find(|s| !self.suffixes.contains(s)) {
            return Err(fail("file_formats.read_only_suffixes", format!("{s:?} is not one of the suffixes")));
        }
        if let Some(s) = &self.new_suffix {
            if !self.suffixes.contains(s) {
                return Err(fail("file_formats.new_suffix", format!("{s:?} is not one of the suffixes")));
            }
            if self.read_only_suffixes.contains(s) {
                return Err(fail("file_formats.new_suffix", format!("{s:?} is a read-only suffix")));
            }
        }
        for (field, text) in [("file_formats.menu_label", &self.menu_label), ("file_formats.external_name", &self.external_name)] {
            text.as_deref().map_or(Ok(()), |t| check_label(field, t))?;
        }
        check_len("file_formats.xml_roots", self.xml_roots.len(), MAX_FORMAT_SUFFIXES)?;
        if let Some(name) = self.xml_roots.iter().find(|n| n.is_empty() || n.len() > MAX_SUFFIX_LEN || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))) {
            return Err(fail("file_formats.xml_roots", format!("{name:?} is not the name of an XML element of at most {MAX_SUFFIX_LEN} characters")));
        }
        self.limits.check("file_formats.limits")
    }
}

impl FileFormatDecl {
    /// Whether the file name ends with a suffix of this format, the case ignored; the longest suffix that matches is returned (EXT-341).
    pub fn suffix_of(&self, file_name: &str) -> Option<&str> {
        let name = file_name.to_ascii_lowercase();
        self.suffixes.iter().filter(|s| name.len() > s.len() && name.ends_with(s.as_str())).max_by_key(|s| s.len()).map(String::as_str)
    }

    /// Whether files with this suffix open read-only (EXT-344).
    pub fn is_read_only(&self, suffix: &str) -> bool {
        self.read_only_suffixes.iter().any(|s| s == suffix)
    }
}

/// The file formats of a manifest, checked: at most [`MAX_FILE_FORMATS`], each valid, no id and no suffix twice (EXT-340, EXT-342).
pub fn check_file_formats(list: &[FileFormatDecl]) -> Result<(), ValidationError> {
    check_len("manifest.file_formats", list.len(), MAX_FILE_FORMATS)?;
    for (i, d) in list.iter().enumerate() {
        d.validate()?;
        let before = &list[..i];
        if before.iter().any(|o| o.id == d.id) {
            return Err(fail("file_formats.id", format!("{:?} is declared twice", d.id)));
        }
        if let Some(s) = d.suffixes.iter().find(|s| before.iter().any(|o| o.suffixes.contains(s))) {
            return Err(fail("file_formats.suffixes", format!("{s:?} is claimed by two formats of the manifest")));
        }
    }
    Ok(())
}

/// A folder the host names: not empty, without a control character, of a bounded length.
fn check_dir(field: &str, dir: &str) -> Result<(), ValidationError> {
    check_text(field, dir, MAX_ID * 4)?;
    if dir.is_empty() || dir.chars().any(char::is_control) {
        return Err(fail(field, "is empty or has a control character"));
    }
    Ok(())
}

/// The params of `diagram/open` (EXT-344). The folders are the host's: `in_dir` is read-only and holds the file, `out_dir` is the session's own and the only
/// place the helper writes. Unknown fields are ignored (EXT-006).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramOpen {
    /// The id the host gives to this open file; every later call names it.
    pub session: String,
    /// The id of the format (the `id` of its declaration, not the key).
    pub format: String,
    pub in_dir: String,
    /// The file to open: a file name inside `in_dir`, never a path.
    pub file: String,
    pub out_dir: String,
    /// The host wants to edit the file (EXT-477). Without it the add-on shows the file and refuses every change.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub editing: bool,
    /// An empty diagram of one page is to be made (EXT-344, EXT-514): `file` is not read (the host puts an empty file of that name there, which an add-on that
    /// does not know this flag cannot read, so it answers an error). The host then takes the file's bytes with `diagram/save`, so it sends this with `editing`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub new: bool,
}

impl Validate for DiagramOpen {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("diagram.session", &self.session)?;
        plain_part("diagram.format", &self.format)?;
        check_entry("diagram.file", &self.file)?;
        check_dir("diagram.in_dir", &self.in_dir)?;
        check_dir("diagram.out_dir", &self.out_dir)
    }
}

/// One page of a diagram as `diagram/open` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramPageInfo {
    /// The id of the page in the file; `diagram/page` names it.
    pub id: String,
    /// The name of the page, plain text (`remote_text`, EXT-017).
    pub name: String,
}

/// The answer of `diagram/open` (EXT-344). Every text is the add-on's (`remote_text`, EXT-005): the host makes it safe before it shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramOpened {
    /// The pages in their order; at least one.
    pub pages: Vec<DiagramPageInfo>,
    /// Why the file opens read-only, or none. A file of a read-only suffix always has a reason ([`DiagramOpened::validate_for`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<String>,
    /// Things the person should know about the file (a part that is shown as a placeholder), at most [`MAX_OPEN_NOTES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The state of the session; the calls that change it name it (the editing, EXT-349).
    #[serde(default)]
    pub revision: u64,
}

impl Validate for DiagramOpened {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.pages.is_empty() {
            return Err(fail("opened.pages", "is empty"));
        }
        check_len("opened.pages", self.pages.len(), MAX_FORMAT_PAGES as usize)?;
        for (i, p) in self.pages.iter().enumerate() {
            check_id("opened.pages.id", &p.id)?;
            check_chars("opened.pages.name", &p.name, MAX_NAME_CHARS, false)?;
            if self.pages[..i].iter().any(|o| o.id == p.id) {
                return Err(fail("opened.pages.id", format!("{:?} is used twice", p.id)));
            }
        }
        if let Some(why) = &self.read_only {
            check_chars("opened.read_only", why, MAX_OPEN_TEXT, false)?;
        }
        check_len("opened.notes", self.notes.len(), MAX_OPEN_NOTES)?;
        self.notes.iter().try_for_each(|n| check_chars("opened.notes", n, MAX_OPEN_TEXT, true))
    }
}

impl DiagramOpened {
    /// The checks of [`Validate`] and that the answer fits the format and the file: no more pages than `max_pages` of the format, and a reason for a file of a
    /// read-only suffix (EXT-344).
    pub fn validate_for(&self, format: &FileFormatDecl, file: &str) -> Result<(), ValidationError> {
        self.validate()?;
        if self.pages.len() as u64 > format.limits.max_pages {
            return Err(fail("opened.pages", format!("has more than the {} pages the format allows", format.limits.max_pages)));
        }
        let read_only_file = format.suffix_of(file).is_some_and(|s| format.is_read_only(s));
        if read_only_file && self.read_only.is_none() {
            return Err(fail("opened.read_only", "is missing for a file of a read-only suffix"));
        }
        Ok(())
    }
}

/// The params of `diagram/page` (EXT-345): the helper writes the display list of this page into the session's output folder and answers [`DiagramPageFile`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramPage {
    pub session: String,
    /// The `id` of a page that `diagram/open` listed.
    pub page: String,
}

impl Validate for DiagramPage {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("diagram.session", &self.session)?;
        check_id("diagram.page", &self.page)
    }
}

/// The answer of `diagram/page` (EXT-345): the display list does not travel in the message, it is the JSON file `file` in the output folder
/// ([`super::DisplayPage::parse`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramPageFile {
    /// A file name inside the session's `out_dir`.
    pub file: String,
    /// Its size in bytes, at most [`MAX_DISPLAY_LIST_BYTES`]; the host checks it against the file.
    pub bytes: u64,
    /// Things the person should know about this page (a shape shown as a box, a picture not shown), at most [`MAX_OPEN_NOTES`], each at most [`MAX_OPEN_TEXT`] characters,
    /// like the notes of [`DiagramOpened`]. Left out of the JSON when empty; a helper that has none sends none (the feature `diagrams` is not released, so this is no break).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Validate for DiagramPageFile {
    fn validate(&self) -> Result<(), ValidationError> {
        check_entry("page.file", &self.file)?;
        if self.bytes > MAX_DISPLAY_LIST_BYTES {
            return Err(fail("page.bytes", format!("is {}, more than the {MAX_DISPLAY_LIST_BYTES} bytes of a display list", self.bytes)));
        }
        check_len("page.notes", self.notes.len(), MAX_OPEN_NOTES)?;
        self.notes.iter().try_for_each(|n| check_chars("page.notes", n, MAX_OPEN_TEXT, true))?;
        Ok(())
    }
}

/// The params of `diagram/index` (EXT-363): files of `format` in `in_dir`, which need no session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramIndex {
    pub format: String,
    pub in_dir: String,
    /// File names inside `in_dir`, at most [`MAX_INDEX_FILES`].
    pub files: Vec<String>,
}

impl Validate for DiagramIndex {
    fn validate(&self) -> Result<(), ValidationError> {
        plain_part("index.format", &self.format)?;
        check_dir("index.in_dir", &self.in_dir)?;
        check_len("index.files", self.files.len(), MAX_INDEX_FILES)?;
        self.files.iter().try_for_each(|f| check_entry("index.files", f))
    }
}

/// What one page of a file holds for the search and the links (EXT-363).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedPage {
    pub id: String,
    pub name: String,
    /// The texts of the page, plain, at most [`MAX_DISPLAY_ITEMS`] of at most [`MAX_TEXT_CHARS`] characters.
    #[serde(default)]
    pub texts: Vec<String>,
    /// The links of the page as written (a note name, an address), at most [`MAX_DISPLAY_ITEMS`] of at most [`MAX_LINK_CHARS`] characters.
    #[serde(default)]
    pub links: Vec<String>,
}

/// What `diagram/index` answers for one file: its pages, or an `error` when the file cannot be read (then it has no pages).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedFile {
    /// The file name as the host sent it.
    pub file: String,
    #[serde(default)]
    pub pages: Vec<IndexedPage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The answer of `diagram/index` (EXT-363). Every text is the add-on's (`remote_text`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramIndexed {
    #[serde(default)]
    pub files: Vec<IndexedFile>,
}

impl IndexedPage {
    fn check(&self) -> Result<(), ValidationError> {
        check_id("indexed.pages.id", &self.id)?;
        check_chars("indexed.pages.name", &self.name, MAX_NAME_CHARS, false)?;
        check_len("indexed.pages.texts", self.texts.len(), MAX_DISPLAY_ITEMS)?;
        check_len("indexed.pages.links", self.links.len(), MAX_DISPLAY_ITEMS)?;
        self.texts.iter().try_for_each(|t| check_chars("indexed.pages.texts", t, MAX_TEXT_CHARS, true))?;
        self.links.iter().try_for_each(|l| check_chars("indexed.pages.links", l, MAX_LINK_CHARS, false))
    }
}

impl Validate for DiagramIndexed {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("indexed.files", self.files.len(), MAX_INDEX_FILES)?;
        for f in &self.files {
            check_entry("indexed.files.file", &f.file)?;
            check_len("indexed.files.pages", f.pages.len(), MAX_FORMAT_PAGES as usize)?;
            f.pages.iter().try_for_each(IndexedPage::check)?;
            if let Some(why) = &f.error {
                check_chars("indexed.files.error", why, MAX_OPEN_TEXT, false)?;
                if !f.pages.is_empty() {
                    return Err(fail("indexed.files.pages", "is not empty for a file with an error"));
                }
            }
        }
        Ok(())
    }
}

impl DiagramIndexed {
    /// The checks of [`Validate`] and that the answer names only files that were asked for, each at most once.
    pub fn validate_for(&self, asked: &DiagramIndex) -> Result<(), ValidationError> {
        self.validate()?;
        for (i, f) in self.files.iter().enumerate() {
            if !asked.files.contains(&f.file) {
                return Err(fail("indexed.files.file", format!("{:?} was not asked for", f.file)));
            }
            if self.files[..i].iter().any(|o| o.file == f.file) {
                return Err(fail("indexed.files.file", format!("{:?} is answered twice", f.file)));
            }
        }
        Ok(())
    }
}

/// The params of `diagram/close` (EXT-359): the helper forgets the session; the host removes the input file and the output folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramClose {
    pub session: String,
}

impl Validate for DiagramClose {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("diagram.session", &self.session)
    }
}

/// The one-part suffixes (without the dot) that Shale opens itself, so that a format cannot claim them alone (EXT-341): note, drawing, canvas, base and
/// calendar; the pictures, audio and video of `src/media/mod.rs`; `svg` and `pdf`; and the text files of `src/text_view/kind.rs`. `.excalidraw.md` is the
/// one two-part suffix ([`is_owned_suffix`]).
#[rustfmt::skip]
const OWNED_EXTENSIONS: &[&str] = &[
    "md", "excalidraw", "canvas", "base", "ics", "svg", "pdf", "png", "jpg", "jpeg", "webp", "gif", "bmp", "mp3", "ogg", "oga", "opus", "m4a", "aac", "wav", "flac", "mp4", "m4v", "webm", "mkv", "mov", "avi", "ogv", "txt", "text",
    "log", "csv", "tsv", "ini", "cfg", "conf", "toml", "yaml", "yml", "json", "jsonc", "json5", "jsonl", "ndjson", "xml", "html", "htm", "xhtml", "css", "scss", "sass", "less", "js", "mjs", "cjs", "jsx", "ts", "tsx", "mts", "cts",
    "vue", "svelte", "rs", "py", "pyw", "rb", "go", "java", "kt", "kts", "scala", "groovy", "gradle", "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "hxx", "cs", "fs", "vb", "swift", "m", "mm", "php", "pl", "pm", "lua", "r", "jl", "dart",
    "ex", "exs", "erl", "hrl", "hs", "elm", "clj", "cljs", "lisp", "el", "scm", "rkt", "ml", "mli", "nim", "zig", "v", "sv", "vhd", "vhdl", "sh", "bash", "zsh", "fish", "ps1", "bat", "cmd", "awk", "sql", "graphql", "gql", "proto", "tex",
    "bib", "sty", "cls", "rst", "adoc", "org", "diff", "patch", "properties", "env", "gitignore", "editorconfig", "mk", "cmake", "tf", "hcl", "nix", "lock", "srt", "vtt",
];

#[cfg(test)]
#[path = "diagram_tests.rs"]
mod tests;
