//! Layout notes (#1020, feature `vault-layout`): the manifest's declaration of how an add-on's notes are built
//! (EXT-095) and the proposal that carries only the parts the add-on owns (EXT-096). The add-on never reads back the
//! person's text; the host merges (EXT-097), fingerprints (EXT-098) and finds notes by identity keys (EXT-099). A file
//! is a lazy request that the host runs only for a section that is new or changed (EXT-101).

use super::net::HttpRequest;
use crate::validate::{check_id, check_key, check_len, check_registry_name, check_text, fail, Validate, ValidationError, MAX_ENTRIES, MAX_TEXT};
use serde::{Deserialize, Serialize};
use serde_json::Number;

/// The longest text of a section's body, in bytes.
pub const MAX_SECTION_TEXT: usize = 512 * 1024;
/// The most lines of a section's block.
pub const MAX_BLOCK_LINES: usize = 64;
/// The most file requests (and `too_big` entries) of one proposal.
pub const MAX_FILES: usize = 1_000;
/// The most keys of one proposal (and of one listed note).
pub const MAX_KEYS: usize = 256;
/// The longest text value of a key, in bytes.
pub const MAX_KEY_TEXT: usize = 16 * 1024;
/// The most entries of a list value of a key.
pub const MAX_KEY_LIST: usize = 1_000;
/// The largest `skip_repeat_below` an add-on may ask for, in bytes.
pub const MAX_SKIP_REPEAT_BELOW: u64 = 1024 * 1024;

fn default_person_heading() -> String {
    "## My notes".to_string()
}

fn default_block_id_key() -> String {
    "id".to_string()
}

/// A list key of which only the entries that start with `prefix` are owned (`tags` with `zammad/`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefixList {
    pub key: String,
    pub prefix: String,
}

/// The manifest's `note_layout` (EXT-095): the front-matter keys the add-on owns, the keys that identify a note, and
/// the shape of an owned section. A manifest without it makes the host write whole notes only (EXT-057).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteLayout {
    /// The name of the family this layout declares (EXT-111): a registry name, unique within the add-on; `default` when the
    /// manifest's `note_layout` names none, required in `note_layouts`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// A folder name below the addons folder, shared by every account of the add-on (EXT-111); at most one of `folder` and
    /// `subfolder`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// A folder name below the account's folder (EXT-111).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subfolder: Option<String>,
    /// The family is the set of contact notes of one source: the host keeps a book for it (EXT-114).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address_book: Option<AddressBookDecl>,
    /// Owned keys, by name.
    #[serde(default)]
    pub owned_keys: Vec<String>,
    /// Owned keys, by prefix (`zammad-`).
    #[serde(default)]
    pub owned_prefixes: Vec<String>,
    /// The keys that name a note (`zammad-account`, `zammad-id`): never empty.
    pub identity_keys: Vec<String>,
    /// The key of the host's fingerprint of the owned text (EXT-098); none: no fingerprint, no conflict copy (EXT-111).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash_key: Option<String>,
    /// Keys whose list is merged, the note's entries first, the new ones appended, compared without case.
    #[serde(default)]
    pub union_keys: Vec<String>,
    /// Keys whose list is merged the other way round: the proposal's entries first, the note's old ones after them, each
    /// compared without case and written once (EXT-111: the `emails` of a contact).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leading_union_keys: Vec<String>,
    /// Lists of which only the entries with a prefix are owned.
    #[serde(default)]
    pub prefix_lists: Vec<PrefixList>,
    /// Keys written after the add-on's other keys (ZAM-057's custom attributes are named in `late_keys` of a proposal).
    #[serde(default)]
    pub late_keys: Vec<String>,
    /// A note that has this key is left as it is (ZAM-048).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen_key: Option<String>,
    /// The key that the host writes the number of owned sections to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_key: Option<String>,
    /// The key whose value, with the account folder, names the note's files folder (EXT-101).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_folder_key: Option<String>,
    /// Keys of a section's block that the compare of a section ignores (`attachments`).
    #[serde(default)]
    pub volatile_block_keys: Vec<String>,
    /// The keys `vault/list` may answer besides the identity keys (EXT-102).
    #[serde(default)]
    pub list_keys: Vec<String>,
    /// The heading of the person's part; the host writes it when the note has none.
    #[serde(default = "default_person_heading")]
    pub person_heading: String,
    /// The info string of the fenced block that opens an owned section (`zammad-article`); none: the family has no owned
    /// sections (EXT-111).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_info: Option<String>,
    /// The key of the block line that carries the section id.
    #[serde(default = "default_block_id_key")]
    pub block_id_key: String,
    /// The tree view of the family (EXT-121): what the host groups, dates, counts and filters the family's notes by. None: the
    /// family keeps the list of EXT-119. An older host ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewDecl>,
    /// The owned key that holds the web address of the item at its source (EXT-125): the host draws "Open in <add-on>" from it. None:
    /// no such link. An older host ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url_key: Option<String>,
}

/// The `view` of a family (EXT-121, `[note_layout.view]`): which properties the host draws the tree and the reading pane from. The
/// add-on draws nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewDecl {
    /// The property that names the branch of an item.
    pub group_key: String,
    /// A value `A::B` of the group is the branch `B` below `A` (the text between the parts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_separator: Option<String>,
    /// The date of an item, which the years, months and ages count from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_key: Option<String>,
    /// The state's name as shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_key: Option<String>,
    /// The state's type: `open`, `pending` or `closed`; another value or none is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_type_key: Option<String>,
    /// The properties of the reading pane, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub header_keys: Vec<String>,
    /// The filters the family offers besides the host's own (time, state, group), EXT-124.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<ViewFilter>,
}

open_enum! {
    /// How a declared filter of a view matches (EXT-124).
    FilterKind {
        Choice = "choice",
        Person = "person",
        Tag = "tag",
    }
}

/// A filter that a view declares (`[[note_layout.view.filters]]`, EXT-121).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewFilter {
    /// The properties it reads; with a `via`, the keys of the note it leads to.
    pub keys: Vec<String>,
    /// What the menu and the chip show.
    pub label: String,
    pub kind: FilterKind,
    /// Read `keys` from the note of another family that the item's property `via.key` links to (EXT-124).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<ViaDecl>,
}

/// The note a filter reads through (EXT-124): the item's property `key` links to a note of `family`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViaDecl {
    pub key: String,
    pub family: String,
}

/// The most filters of a view.
pub const MAX_VIEW_FILTERS: usize = 32;
/// The most keys of one filter.
pub const MAX_FILTER_KEYS: usize = 16;

/// The `address_book` of a family (EXT-114): its notes are the contacts of one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressBookDecl {
    /// The kind of book the host knows (`zammad`, `carddav`); the set is closed, [`ADDRESS_BOOK_KINDS`].
    pub kind: String,
    /// The default name of the book.
    pub name: String,
}

/// The kinds of address book a family may declare (EXT-114). A new source of contacts adds its kind here and in the host.
pub const ADDRESS_BOOK_KINDS: [&str; 2] = ["zammad", "carddav"];

/// A reference to a note of a family of the same add-on (EXT-113). The host writes a link to the note when exactly one note has
/// these identity values, else the label as text. A link with no `family` is text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteLink {
    /// What the link shows: one line.
    pub label: String,
    /// The family the note is of; none: the label is plain text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// All the identity keys of the family, in its order, each a `text`, `quoted` or `number` value; empty exactly when `family` is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<LayoutKey>,
}

/// A typed value of a front-matter key (EXT-096): `{"type": "text", "value": "x"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum KeyValue {
    /// Plain text, quoted by the host's scalar rule when it has to be.
    Text(String),
    /// Text that is always quoted (the ticket number).
    Quoted(String),
    Number(Number),
    /// A truth value, written as the bare `true` or `false` (a custom attribute of a ticket, ZAM-057).
    Bool(bool),
    List(Vec<String>),
    /// A link to a note of a family (feature `vault-families`, EXT-113).
    Link(NoteLink),
    /// A list of such links.
    Links(Vec<NoteLink>),
    /// A type this version does not know; refused by validation.
    #[serde(other)]
    Unknown,
}

impl KeyValue {
    /// A value that says nothing: the host leaves such a key out (ZAM-050).
    pub fn is_empty(&self) -> bool {
        match self {
            KeyValue::Text(s) | KeyValue::Quoted(s) => s.is_empty(),
            KeyValue::List(l) => l.is_empty(),
            KeyValue::Link(l) => l.label.trim().is_empty(),
            KeyValue::Links(l) => l.iter().all(|l| l.label.trim().is_empty()),
            KeyValue::Number(_) | KeyValue::Bool(_) | KeyValue::Unknown => false,
        }
    }
}

/// One key and its value, in the order the add-on wants them written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutKey {
    pub key: String,
    pub value: KeyValue,
}

open_enum! {
    /// How the host turns a section's body into Markdown (EXT-100).
    BodyKind {
        Html = "html",
        Text = "text",
        Markdown = "markdown",
    }
}

/// The body of a section: `kind` says how the host converts `text`. It may hold `{{file:<key>}}` placeholders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionBody {
    pub kind: BodyKind,
    pub text: String,
}

/// An owned section: `## <n>. <heading>`, then a fenced block whose first line carries the id, then the body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutSection {
    pub id: String,
    /// The heading text without the number (the host numbers the sections).
    pub heading: String,
    /// The lines of the fenced block, the `id:` line first.
    pub block: Vec<String>,
    pub body: SectionBody,
    /// The callout the host writes the body of the section into; none: the body stands as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callout: Option<SectionCallout>,
}

/// The callout of a section (EXT-096): `> [!<word>] <title>`, every line of the body and of the files below it quoted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionCallout {
    /// The type word: lower case letters, digits and `-`, at most 32.
    pub word: String,
    /// The title, one line.
    pub title: String,
}

/// A file of a section as a **request** (EXT-101): the host runs `request` only when the section is new or changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRequest {
    /// The key a `{{file:<key>}}` placeholder names.
    pub key: String,
    /// The id of the section the file belongs to.
    pub section: String,
    /// The name the host saves the file under, link-safe: the add-on's choice (Zammad: `<article>-<attachment>-<name>`, so the files of
    /// an existing note keep matching, ZAM-053).
    pub name: String,
    /// What a link to the file shows when the host links a file of the same bytes that the vault holds instead of saving this one
    /// (IMP-103, ZAM-121): the name the source calls the file, which `name` (a name to save under) may not be; none: `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    #[serde(default)]
    pub picture: bool,
    /// The `Content-ID` of an inline picture (`cid:` in the HTML).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
    /// The end of the download path that an inline picture's `src` ends in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_tail: Option<String>,
    /// The size the source reports, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// The host does not keep a file of less than this many bytes whose hash an earlier section's file has (ZAM-054).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_repeat_below: Option<u64>,
    /// The `http/request` to run, with `to_blob: true`.
    pub request: HttpRequest,
}

/// A file over the account's cap: no request, a line with the address instead (EXT-101).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TooBigFile {
    pub key: String,
    pub section: String,
    pub name: String,
    pub size: u64,
    /// Where the person can open it.
    pub url: String,
}

/// The layout part of `vault/propose` (EXT-096): the owned parts and nothing of the person's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutProposal {
    /// Owned keys in order. A key with an empty value is left out; a key that is absent keeps the note's value.
    #[serde(default)]
    pub keys: Vec<LayoutKey>,
    /// The same, for the late keys of the layout.
    #[serde(default)]
    pub late_keys: Vec<LayoutKey>,
    /// The text of the `# ` line.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub sections: Vec<LayoutSection>,
    #[serde(default)]
    pub files: Vec<FileRequest>,
    #[serde(default)]
    pub too_big: Vec<TooBigFile>,
    /// The name of a new note, frozen at creation (`<number> <title>`). Not used by `vault/retire`.
    #[serde(default)]
    pub name: String,
    /// The month a new note is filed in, `YYYY-MM`, from the item's creation time in the computer's zone (EXT-099).
    /// Not used by `vault/retire`.
    #[serde(default)]
    pub month: String,
    /// The proposal is an update of a note that is there (EXT-312): when the host finds no note of the identity right before it writes, it writes nothing and says so, and
    /// never makes the note (a note the person deleted stays deleted). Not used by `vault/retire`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub update_only: bool,
}

/// The `{{file:<key>}}` placeholders of a text, in order.
pub fn file_placeholders(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("{{file:") {
        rest = &rest[at + "{{file:".len()..];
        let Some(end) = rest.find("}}") else { break };
        out.push(&rest[..end]);
        rest = &rest[end + 2..];
    }
    out
}

fn check_keys(field: &str, names: &[String]) -> Result<(), ValidationError> {
    check_len(field, names.len(), MAX_KEYS)?;
    names.iter().try_for_each(|n| check_key(field, n))
}

fn check_line(field: &str, text: &str) -> Result<(), ValidationError> {
    if text.contains(['\n', '\r']) {
        return Err(fail(field, "has a line break"));
    }
    check_text(field, text, MAX_TEXT)
}

impl Validate for NoteLayout {
    /// What the declaration alone can show; a collision with another add-on's layout is the host's check at install.
    fn validate(&self) -> Result<(), ValidationError> {
        check_keys("note_layout.owned_keys", &self.owned_keys)?;
        check_len("note_layout.owned_prefixes", self.owned_prefixes.len(), MAX_KEYS)?;
        for (i, p) in self.owned_prefixes.iter().enumerate() {
            check_key("note_layout.owned_prefixes", p)?;
            if self.owned_prefixes[..i].contains(p) {
                return Err(fail("note_layout.owned_prefixes", format!("{p:?} is named twice")));
            }
        }
        if self.identity_keys.is_empty() {
            return Err(fail("note_layout.identity_keys", "is empty"));
        }
        check_keys("note_layout.identity_keys", &self.identity_keys)?;
        if let Some(h) = &self.hash_key {
            check_key("note_layout.hash_key", h)?;
        }
        check_keys("note_layout.union_keys", &self.union_keys)?;
        check_keys("note_layout.leading_union_keys", &self.leading_union_keys)?;
        let owned = |k: &str| self.owns_key(k);
        for k in &self.leading_union_keys {
            if !owned(k) {
                return Err(fail("note_layout.leading_union_keys", format!("{k:?} is not an owned key")));
            }
            if self.union_keys.contains(k) || self.prefix_lists.iter().any(|p| &p.key == k) {
                return Err(fail("note_layout.leading_union_keys", format!("{k:?} has another merge rule too")));
            }
        }
        if let Some(f) = &self.family {
            check_registry_name("note_layout.family", f)?;
            check_text("note_layout.family", f, MAX_FAMILY_NAME)?;
        }
        if self.folder.is_some() && self.subfolder.is_some() {
            return Err(fail("note_layout", "names both a folder and a subfolder"));
        }
        for (field, name) in [("folder", &self.folder), ("subfolder", &self.subfolder)] {
            if let Some(n) = name {
                check_folder_name(&format!("note_layout.{field}"), n)?;
            }
        }
        if let Some(b) = &self.address_book {
            if !ADDRESS_BOOK_KINDS.contains(&b.kind.as_str()) {
                return Err(fail("note_layout.address_book.kind", format!("{:?} is not a kind of book the host knows ({})", b.kind, ADDRESS_BOOK_KINDS.join(", "))));
            }
            if b.name.trim().is_empty() {
                return Err(fail("note_layout.address_book.name", "is empty"));
            }
            check_line("note_layout.address_book.name", &b.name)?;
        }
        check_keys("note_layout.late_keys", &self.late_keys)?;
        check_keys("note_layout.volatile_block_keys", &self.volatile_block_keys)?;
        check_keys("note_layout.list_keys", &self.list_keys)?;
        check_len("note_layout.prefix_lists", self.prefix_lists.len(), MAX_KEYS)?;
        for p in &self.prefix_lists {
            check_key("note_layout.prefix_lists.key", &p.key)?;
            if p.prefix.is_empty() {
                return Err(fail("note_layout.prefix_lists.prefix", "is empty"));
            }
            check_line("note_layout.prefix_lists.prefix", &p.prefix)?;
        }
        for (field, key) in [("frozen_key", &self.frozen_key), ("count_key", &self.count_key), ("files_folder_key", &self.files_folder_key)] {
            if let Some(k) = key {
                check_key(&format!("note_layout.{field}"), k)?;
            }
        }
        // the keys that mean something to the host must be told apart
        let mut special: Vec<&String> = self.identity_keys.iter().collect();
        for k in [self.hash_key.as_ref(), self.frozen_key.as_ref(), self.count_key.as_ref()].into_iter().flatten() {
            if special.contains(&k) {
                return Err(fail("note_layout", format!("the key {k:?} has two jobs")));
            }
            special.push(k);
        }
        if self.identity_keys.iter().enumerate().any(|(i, k)| self.identity_keys[..i].contains(k)) {
            return Err(fail("note_layout.identity_keys", "names a key twice"));
        }
        let heading = self.person_heading.trim_start_matches('#');
        if !self.person_heading.starts_with('#') || !heading.starts_with(' ') || heading.trim().is_empty() {
            return Err(fail("note_layout.person_heading", "is not a Markdown heading"));
        }
        check_line("note_layout.person_heading", &self.person_heading)?;
        if let Some(info) = &self.block_info {
            if info.is_empty() || info.chars().any(|c| c.is_whitespace() || c == '`') {
                return Err(fail("note_layout.block_info", "is empty or has a space or a backtick"));
            }
            check_text("note_layout.block_info", info, MAX_ID_SHORT)?;
        }
        check_key("note_layout.block_id_key", &self.block_id_key)?;
        if let Some(v) = &self.view {
            v.validate(&owned)?;
        }
        if let Some(k) = &self.source_url_key {
            check_key("note_layout.source_url_key", k)?;
            if !owned(k) {
                return Err(fail("note_layout.source_url_key", format!("{k:?} is not an owned key of the family")));
            }
        }
        Ok(())
    }
}

impl ViewDecl {
    /// A `view` that is well formed and names only keys the family owns (EXT-121); `owned` says whether the family owns a key. The
    /// `keys` of a `via` filter are the other family's, which [`ViewDecl::check_via`] checks against it.
    fn validate(&self, owned: &dyn Fn(&str) -> bool) -> Result<(), ValidationError> {
        let own = |field: &str, key: &str| -> Result<(), ValidationError> {
            check_key(field, key)?;
            if !owned(key) {
                return Err(fail(field, format!("{key:?} is not an owned key of the family")));
            }
            Ok(())
        };
        own("note_layout.view.group_key", &self.group_key)?;
        if let Some(sep) = &self.group_separator {
            if sep.is_empty() {
                return Err(fail("note_layout.view.group_separator", "is empty"));
            }
            check_line("note_layout.view.group_separator", sep)?;
            check_text("note_layout.view.group_separator", sep, MAX_ID_SHORT)?;
        }
        for (field, key) in [("date_key", &self.date_key), ("state_key", &self.state_key), ("state_type_key", &self.state_type_key)] {
            if let Some(k) = key {
                own(&format!("note_layout.view.{field}"), k)?;
            }
        }
        check_len("note_layout.view.header_keys", self.header_keys.len(), MAX_KEYS)?;
        self.header_keys.iter().try_for_each(|k| own("note_layout.view.header_keys", k))?;
        check_len("note_layout.view.filters", self.filters.len(), MAX_VIEW_FILTERS)?;
        for f in &self.filters {
            if f.keys.is_empty() {
                return Err(fail("note_layout.view.filters.keys", "is empty"));
            }
            check_len("note_layout.view.filters.keys", f.keys.len(), MAX_FILTER_KEYS)?;
            if f.label.trim().is_empty() {
                return Err(fail("note_layout.view.filters.label", "is empty"));
            }
            check_line("note_layout.view.filters.label", &f.label)?;
            if let FilterKind::Other(k) = &f.kind {
                return Err(fail("note_layout.view.filters.kind", format!("{k:?} is not a kind of filter the host knows (choice, person, tag)")));
            }
            match &f.via {
                None => f.keys.iter().try_for_each(|k| own("note_layout.view.filters.keys", k))?,
                Some(via) => {
                    f.keys.iter().try_for_each(|k| check_key("note_layout.view.filters.keys", k))?;
                    own("note_layout.view.filters.via.key", &via.key)?;
                    check_registry_name("note_layout.view.filters.via.family", &via.family)?;
                }
            }
        }
        Ok(())
    }

    /// The `via` filters against the declared families of the manifest (EXT-121): the family must be declared, must not be the
    /// family itself, and must own every key the filter reads.
    pub(crate) fn check_via(&self, own_family: &str, layouts: &[&NoteLayout]) -> Result<(), ValidationError> {
        for f in &self.filters {
            let Some(v) = &f.via else { continue };
            if v.family == own_family {
                return Err(fail("note_layout.view.filters.via.family", "is the family itself"));
            }
            let Some(other) = layouts.iter().find(|l| l.family_name() == v.family) else {
                return Err(fail("note_layout.view.filters.via.family", format!("{:?} is not a family of this manifest", v.family)));
            };
            if let Some(k) = f.keys.iter().find(|k| !other.owns_key(k)) {
                return Err(fail("note_layout.view.filters.keys", format!("{k:?} is not an owned key of the family {:?}", v.family)));
            }
        }
        Ok(())
    }
}

const MAX_ID_SHORT: usize = 64;

/// The longest name of a family, in bytes (EXT-111).
pub const MAX_FAMILY_NAME: usize = 32;

/// The name of the family of a `note_layout` that names none (EXT-111).
pub const DEFAULT_FAMILY: &str = "default";

impl NoteLayout {
    /// Whether the family owns the key, by name or by prefix (EXT-095).
    pub(crate) fn owns_key(&self, key: &str) -> bool {
        self.owned_keys.iter().any(|o| o == key) || self.owned_prefixes.iter().any(|p| key.starts_with(p.as_str()))
    }

    /// The family's name: `default` when the declaration names none (EXT-111).
    pub fn family_name(&self) -> &str {
        self.family.as_deref().unwrap_or(DEFAULT_FAMILY)
    }
}

/// A folder name of a layout (EXT-111): text only, one line, not absolute, no empty, `.` or `..` part and no backslash or colon. The
/// host checks the resolved path at every use (ADDON-006).
fn check_folder_name(field: &str, name: &str) -> Result<(), ValidationError> {
    check_line(field, name)?;
    let bad = name.trim().is_empty() || name.starts_with('/') || name.contains(['\\', ':']) || name.split('/').any(|p| p.trim().is_empty() || p == "." || p == "..");
    if bad {
        return Err(fail(field, format!("{name:?} is not a plain relative folder name")));
    }
    Ok(())
}

impl Validate for KeyValue {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            KeyValue::Text(s) | KeyValue::Quoted(s) => check_text("layout.value", s, MAX_KEY_TEXT),
            KeyValue::Number(_) | KeyValue::Bool(_) => Ok(()),
            KeyValue::List(l) => {
                check_len("layout.value", l.len(), MAX_KEY_LIST)?;
                l.iter().try_for_each(|s| check_text("layout.value", s, MAX_KEY_TEXT))
            }
            KeyValue::Link(l) => l.validate(),
            KeyValue::Links(l) => {
                check_len("layout.value", l.len(), MAX_KEY_LIST)?;
                l.iter().try_for_each(Validate::validate)
            }
            KeyValue::Unknown => Err(fail("layout.value", "is of a type this protocol version does not know")),
        }
    }
}

impl Validate for NoteLink {
    fn validate(&self) -> Result<(), ValidationError> {
        check_line("layout.link.label", &self.label)?;
        check_text("layout.link.label", &self.label, MAX_LINK_LABEL)?;
        match &self.family {
            Some(f) => {
                check_registry_name("layout.link.family", f)?;
                check_text("layout.link.family", f, MAX_FAMILY_NAME)?;
                if self.keys.is_empty() {
                    return Err(fail("layout.link.keys", "is empty for a link that names a family"));
                }
            }
            None if !self.keys.is_empty() => return Err(fail("layout.link.keys", "is not empty for a link with no family")),
            None => {}
        }
        check_len("layout.link.keys", self.keys.len(), MAX_KEYS)?;
        let mut seen: Vec<&str> = Vec::new();
        for k in &self.keys {
            check_key("layout.link.keys", &k.key)?;
            if seen.contains(&k.key.as_str()) {
                return Err(fail("layout.link.keys", format!("the key {:?} is named twice", k.key)));
            }
            seen.push(&k.key);
            if !matches!(k.value, KeyValue::Text(_) | KeyValue::Quoted(_) | KeyValue::Number(_)) {
                return Err(fail("layout.link.keys", format!("the value of {:?} is not a text, quoted or number", k.key)));
            }
            k.value.validate()?;
        }
        Ok(())
    }
}

/// The longest label of a note link, in bytes (EXT-113).
pub const MAX_LINK_LABEL: usize = 1024;

fn check_layout_keys(field: &str, keys: &[LayoutKey], seen: &mut Vec<String>) -> Result<(), ValidationError> {
    check_len(field, keys.len(), MAX_KEYS)?;
    for k in keys {
        check_key(field, &k.key)?;
        if seen.contains(&k.key) {
            return Err(fail(field, format!("the key {:?} is named twice", k.key)));
        }
        seen.push(k.key.clone());
        k.value.validate()?;
    }
    Ok(())
}

impl Validate for LayoutProposal {
    /// Sizes, counts, names and the references inside the message; that the keys are owned by the layout, and the
    /// rest of EXT-095, the host checks against the manifest.
    fn validate(&self) -> Result<(), ValidationError> {
        self.validate_parts()?;
        if self.name.trim().is_empty() {
            return Err(fail("layout.name", "is empty"));
        }
        check_line("layout.name", &self.name)?;
        let month_ok = self.month.len() == 7
            && self.month.is_ascii()
            && self.month.as_bytes()[4] == b'-'
            && self.month[..4].bytes().all(|b| b.is_ascii_digit())
            && matches!(self.month[5..].parse::<u32>(), Ok(1..=12))
            && self.month[5..].bytes().all(|b| b.is_ascii_digit());
        if !month_ok {
            return Err(fail("layout.month", "is not YYYY-MM"));
        }
        Ok(())
    }
}

impl LayoutProposal {
    /// The checks of the owned parts alone, without the name and the month of a new note: what `vault/retire` carries.
    pub fn validate_parts(&self) -> Result<(), ValidationError> {
        let mut seen = Vec::new();
        check_layout_keys("layout.keys", &self.keys, &mut seen)?;
        check_layout_keys("layout.late_keys", &self.late_keys, &mut seen)?;
        check_line("layout.title", &self.title)?;
        check_len("layout.sections", self.sections.len(), MAX_ENTRIES)?;
        let mut ids: Vec<&str> = Vec::new();
        for s in &self.sections {
            check_id("layout.sections.id", &s.id)?;
            if ids.contains(&s.id.as_str()) {
                return Err(fail("layout.sections.id", format!("{:?} is used twice", s.id)));
            }
            ids.push(&s.id);
            check_line("layout.sections.heading", &s.heading)?;
            check_len("layout.sections.block", s.block.len(), MAX_BLOCK_LINES)?;
            if !s.block.first().is_some_and(|l| l.starts_with("id:")) {
                return Err(fail("layout.sections.block", "does not start with the id line"));
            }
            s.block.iter().try_for_each(|l| check_line("layout.sections.block", l))?;
            if let Some(c) = &s.callout {
                if c.word.is_empty() || c.word.len() > 32 || !c.word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
                    return Err(fail("layout.sections.callout.word", "is not a word of lower case letters, digits and `-`"));
                }
                check_line("layout.sections.callout.title", &c.title)?;
                if c.title.trim().is_empty() {
                    return Err(fail("layout.sections.callout.title", "is empty"));
                }
            }
            if matches!(s.body.kind, BodyKind::Other(_)) {
                return Err(fail("layout.sections.body.kind", "is not a kind of this protocol version"));
            }
            check_text("layout.sections.body.text", &s.body.text, MAX_SECTION_TEXT)?;
        }
        check_len("layout.files", self.files.len() + self.too_big.len(), MAX_FILES)?;
        let mut keys: Vec<&str> = Vec::new();
        let file_key = |k: &'_ str, sec: &str| -> Result<(), ValidationError> {
            check_key("layout.files.key", k)?;
            if !ids.contains(&sec) {
                return Err(fail("layout.files.section", format!("names no section: {sec:?}")));
            }
            Ok(())
        };
        for f in &self.files {
            file_key(&f.key, &f.section)?;
            keys.push(&f.key);
            check_line("layout.files.name", &f.name)?;
            if f.name.trim().is_empty() {
                return Err(fail("layout.files.name", "is empty"));
            }
            for opt in [&f.content_id, &f.url_tail, &f.display].into_iter().flatten() {
                check_line("layout.files", opt)?;
            }
            if f.skip_repeat_below.is_some_and(|n| n > MAX_SKIP_REPEAT_BELOW) {
                return Err(fail("layout.files.skip_repeat_below", format!("is more than {MAX_SKIP_REPEAT_BELOW} bytes")));
            }
            if !f.request.to_blob {
                return Err(fail("layout.files.request", "does not ask for a blob"));
            }
            f.request.validate()?;
        }
        for t in &self.too_big {
            file_key(&t.key, &t.section)?;
            keys.push(&t.key);
            check_line("layout.too_big.name", &t.name)?;
            check_line("layout.too_big.url", &t.url)?;
        }
        if let Some(k) = keys.iter().enumerate().find(|(i, k)| keys[..*i].contains(k)).map(|(_, k)| *k) {
            return Err(fail("layout.files.key", format!("{k:?} is used twice")));
        }
        for text in self.sections.iter().map(|s| s.body.text.as_str()) {
            if let Some(p) = file_placeholders(text).into_iter().find(|p| !keys.contains(p)) {
                return Err(fail("layout.sections.body.text", format!("{{{{file:{p}}}}} names no file")));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn layout() -> NoteLayout {
        NoteLayout {
            family: None,
            folder: None,
            subfolder: None,
            address_book: None,
            leading_union_keys: vec![],
            owned_keys: vec!["type".into(), "number".into(), "title".into(), "state".into(), "tags".into()],
            owned_prefixes: vec!["zammad-".into()],
            identity_keys: vec!["zammad-account".into(), "zammad-id".into()],
            hash_key: Some("zammad-hash".into()),
            union_keys: vec!["zammad-queries".into()],
            prefix_lists: vec![PrefixList { key: "tags".into(), prefix: "zammad/".into() }],
            late_keys: vec!["zammad-custom".into()],
            frozen_key: Some("zammad-anonymized".into()),
            count_key: Some("articles".into()),
            files_folder_key: Some("number".into()),
            volatile_block_keys: vec!["attachments".into()],
            list_keys: vec!["zammad-updated-at".into(), "zammad-queries".into(), "zammad-anonymized".into()],
            person_heading: "## My notes".into(),
            block_info: Some("zammad-article".into()),
            block_id_key: "id".into(),
            view: None,
            source_url_key: None,
        }
    }

    fn section(id: &str, body: &str) -> LayoutSection {
        LayoutSection { id: id.into(), heading: "Ann, 2026-11-02".into(), block: vec![format!("id: {id}"), "from: Ann".into()], body: SectionBody { kind: BodyKind::Html, text: body.into() }, callout: None }
    }

    fn file(key: &str, section: &str) -> FileRequest {
        FileRequest {
            key: key.into(),
            section: section.into(),
            name: "log.txt".into(),
            display: Some("the log.txt".into()),
            picture: false,
            content_id: Some("c1".into()),
            url_tail: Some("/attachments/9".into()),
            size: Some(10),
            skip_repeat_below: Some(10_240),
            request: HttpRequest { account: "a".into(), method: "GET".into(), url: "https://z.example/api/v1/a/9".into(), headers: vec![], body: None, follow: true, to_blob: true, from_input: None, from_output: None, tail_bytes: None },
        }
    }

    fn proposal() -> LayoutProposal {
        LayoutProposal {
            keys: vec![
                LayoutKey { key: "number".into(), value: KeyValue::Quoted("10042".into()) },
                LayoutKey { key: "title".into(), value: KeyValue::Text("Printer".into()) },
                LayoutKey { key: "articles".into(), value: KeyValue::Number(3.into()) },
                LayoutKey { key: "tags".into(), value: KeyValue::List(vec!["zammad/hw".into()]) },
            ],
            late_keys: vec![LayoutKey { key: "zammad-custom".into(), value: KeyValue::Text("x".into()) }],
            title: "Printer".into(),
            sections: vec![section("a1", "<p>Hi {{file:f1}}</p>"), section("a2", "text")],
            files: vec![file("f1", "a1")],
            too_big: vec![TooBigFile { key: "f2".into(), section: "a2".into(), name: "big.iso".into(), size: 90_000_000, url: "https://z.example/#ticket/zoom/1".into() }],
            name: "10042 Printer".into(),
            month: "2026-11".into(),
            update_only: false,
        }
    }

    // spec: EXT-312
    #[test]
    fn ext_312_a_proposal_says_whether_it_is_an_update_and_an_older_one_is_not() {
        let mut p = proposal();
        assert!(serde_json::to_value(&p).unwrap().get("update_only").is_none(), "not sent when false: a proposal of an older add-on is unchanged");
        p.update_only = true;
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["update_only"], json!(true));
        assert_eq!(serde_json::from_value::<LayoutProposal>(v).unwrap(), p);
        let mut old = serde_json::to_value(proposal()).unwrap();
        old.as_object_mut().unwrap().remove("update_only");
        assert!(!serde_json::from_value::<LayoutProposal>(old).unwrap().update_only);
        p.validate().expect("an update is a proposal like another");
    }

    // spec: EXT-095
    #[test]
    fn ext_095_a_note_layout_round_trips_with_every_knob_and_its_defaults() {
        let l = layout();
        l.validate().unwrap();
        assert_eq!(serde_json::from_value::<NoteLayout>(serde_json::to_value(&l).unwrap()).unwrap(), l);
        let bare: NoteLayout = serde_json::from_value(json!({"identity_keys": ["id"], "hash_key": "h", "block_info": "x-art", "future": 1})).unwrap();
        assert_eq!((bare.person_heading.as_str(), bare.block_id_key.as_str()), ("## My notes", "id"));
        assert!(bare.owned_keys.is_empty() && bare.frozen_key.is_none() && bare.files_folder_key.is_none());
        bare.validate().unwrap();
        assert_eq!(serde_json::to_value(&l).unwrap()["files_folder_key"], json!("number"));
    }

    // spec: EXT-095
    #[test]
    fn ext_095_a_layout_that_breaks_the_rules_is_refused() {
        let bad = |f: &dyn Fn(&mut NoteLayout)| {
            let mut l = layout();
            f(&mut l);
            l.validate().unwrap_err().field
        };
        assert_eq!(bad(&|l| l.identity_keys.clear()), "note_layout.identity_keys");
        assert_eq!(bad(&|l| l.identity_keys = vec!["a".into(), "a".into()]), "note_layout.identity_keys");
        assert_eq!(bad(&|l| l.hash_key = Some("zammad-id".into())), "note_layout");
        assert_eq!(bad(&|l| l.count_key = Some("zammad-hash".into())), "note_layout");
        assert_eq!(bad(&|l| l.owned_prefixes = vec!["a-".into(), "a-".into()]), "note_layout.owned_prefixes");
        assert_eq!(bad(&|l| l.owned_keys.push("a: b".into())), "note_layout.owned_keys");
        assert_eq!(bad(&|l| l.late_keys.push(String::new())), "note_layout.late_keys");
        assert_eq!(bad(&|l| l.prefix_lists[0].prefix.clear()), "note_layout.prefix_lists.prefix");
        assert_eq!(bad(&|l| l.person_heading = "My notes".into()), "note_layout.person_heading");
        assert_eq!(bad(&|l| l.person_heading = "##".into()), "note_layout.person_heading");
        assert_eq!(bad(&|l| l.person_heading = "## a\nb".into()), "note_layout.person_heading");
        assert_eq!(bad(&|l| l.block_info = Some("zammad article".into())), "note_layout.block_info");
        assert_eq!(bad(&|l| l.block_info = Some(String::new())), "note_layout.block_info");
        assert_eq!(bad(&|l| l.block_id_key = "i d".into()), "note_layout.block_id_key");
        assert_eq!(bad(&|l| l.files_folder_key = Some("..".into())), "note_layout.files_folder_key");
        assert_eq!(bad(&|l| l.list_keys = vec!["k".into(); MAX_KEYS + 1]), "note_layout.list_keys");
    }

    // spec: EXT-096, EXT-101
    #[test]
    fn ext_096_a_layout_proposal_round_trips_with_typed_values_and_lazy_files() {
        let p = proposal();
        p.validate().unwrap();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["keys"][0], json!({"key": "number", "value": {"type": "quoted", "value": "10042"}}));
        assert_eq!(v["keys"][2]["value"], json!({"type": "number", "value": 3}));
        assert_eq!(v["keys"][3]["value"], json!({"type": "list", "value": ["zammad/hw"]}));
        assert_eq!(v["files"][0]["request"]["to_blob"], json!(true));
        assert_eq!(v["files"][0]["skip_repeat_below"], json!(10_240));
        assert_eq!(v["too_big"][0]["size"], json!(90_000_000));
        assert_eq!(v["sections"][0]["body"], json!({"kind": "html", "text": "<p>Hi {{file:f1}}</p>"}));
        assert_eq!(serde_json::from_value::<LayoutProposal>(v).unwrap(), p);
        // unknown fields are ignored, an unknown value type (without a value: serde's `other` is a unit variant, so one with a value is
        // refused when the message is read, which is a refusal too) and body kind are tolerated on the wire
        let with_value = json!({"name": "n", "month": "2026-01", "keys": [{"key": "k", "value": {"type": "map", "value": {}}}]});
        assert!(serde_json::from_value::<LayoutProposal>(with_value).is_err());
        let p2: LayoutProposal =
            serde_json::from_value(json!({"name": "n", "month": "2026-01", "future": 1, "keys": [{"key": "k", "value": {"type": "map"}}], "sections": [{"id": "s", "heading": "h", "block": ["id: s"], "body": {"kind": "rtf", "text": ""}}]}))
                .unwrap();
        assert_eq!(p2.keys[0].value, KeyValue::Unknown);
        assert_eq!(p2.sections[0].body.kind, BodyKind::Other("rtf".into()));
        assert!(p2.validate().is_err(), "but validation refuses them");
        let b: LayoutKey = serde_json::from_value(json!({"key": "zammad-urgent", "value": {"type": "bool", "value": true}})).unwrap();
        assert_eq!(b.value, KeyValue::Bool(true));
        assert_eq!(serde_json::to_value(&b).unwrap()["value"], json!({"type": "bool", "value": true}));
        assert!(!KeyValue::Bool(false).is_empty() && KeyValue::Bool(false).validate().is_ok(), "a false is a value, not an empty key");
        assert!(KeyValue::Text(String::new()).is_empty() && KeyValue::List(vec![]).is_empty() && !KeyValue::Number(0.into()).is_empty());
    }

    // spec: EXT-096
    #[test]
    fn ext_096_a_proposal_that_breaks_the_rules_is_refused() {
        let bad = |f: &dyn Fn(&mut LayoutProposal)| {
            let mut p = proposal();
            f(&mut p);
            p.validate().unwrap_err()
        };
        assert_eq!(bad(&|p| p.keys.push(LayoutKey { key: "title".into(), value: KeyValue::Text("x".into()) })).field, "layout.keys");
        assert_eq!(bad(&|p| p.late_keys.push(LayoutKey { key: "number".into(), value: KeyValue::Text("x".into()) })).field, "layout.late_keys", "a key in both lists");
        assert_eq!(bad(&|p| p.keys[0].key = "a b".into()).field, "layout.keys");
        assert_eq!(bad(&|p| p.keys[0].value = KeyValue::Text("x".repeat(MAX_KEY_TEXT + 1))).field, "layout.value");
        assert_eq!(bad(&|p| p.keys[3].value = KeyValue::List(vec![String::new(); MAX_KEY_LIST + 1])).field, "layout.value");
        assert_eq!(bad(&|p| p.keys = vec![LayoutKey { key: "k".into(), value: KeyValue::Quoted(String::new()) }; MAX_KEYS + 1]).field, "layout.keys");
        assert_eq!(bad(&|p| p.title = "a\nb".into()).field, "layout.title");
        assert_eq!(bad(&|p| p.name = " ".into()).field, "layout.name");
        for m in ["2026-13", "2026-00", "2026-1", "26-11", "2026/11", "2026-1a", "+026-11", ""] {
            assert_eq!(bad(&|p| p.month = m.into()).field, "layout.month", "{m:?}");
        }
        assert_eq!(bad(&|p| p.sections[1].id = "a1".into()).field, "layout.sections.id");
        assert_eq!(bad(&|p| p.sections[0].id.clear()).field, "layout.sections.id");
        assert_eq!(bad(&|p| p.sections[0].heading = "a\nb".into()).field, "layout.sections.heading");
        assert_eq!(bad(&|p| p.sections[0].block[0] = "from: x".into()).field, "layout.sections.block");
        assert_eq!(bad(&|p| p.sections[0].block.clear()).field, "layout.sections.block");
        assert_eq!(bad(&|p| p.sections[0].block.push("a\nb".into())).field, "layout.sections.block");
        assert_eq!(bad(&|p| p.sections[0].block = vec!["id: a1".into(); MAX_BLOCK_LINES + 1]).field, "layout.sections.block");
        assert_eq!(bad(&|p| p.sections[1].body.text = "x".repeat(MAX_SECTION_TEXT + 1)).field, "layout.sections.body.text");
        assert_eq!(bad(&|p| p.files[0].section = "zz".into()).field, "layout.files.section");
        assert_eq!(bad(&|p| p.too_big[0].section = "zz".into()).field, "layout.files.section");
        assert_eq!(bad(&|p| p.too_big[0].key = "f1".into()).field, "layout.files.key", "a key twice");
        assert_eq!(bad(&|p| p.files[0].name.clear()).field, "layout.files.name");
        assert_eq!(bad(&|p| p.files[0].skip_repeat_below = Some(MAX_SKIP_REPEAT_BELOW + 1)).field, "layout.files.skip_repeat_below");
        assert_eq!(bad(&|p| p.files[0].request.to_blob = false).field, "layout.files.request");
        assert_eq!(bad(&|p| p.files[0].request.url.clear()).field, "http.url");
        assert_eq!(bad(&|p| p.files = vec![file("f1", "a1"); MAX_FILES + 1]).field, "layout.files");
        assert_eq!(bad(&|p| p.sections[1].body.text = "see {{file:nope}}".into()).field, "layout.sections.body.text");
    }

    // spec: EXT-096
    #[test]
    fn ext_096_the_placeholders_of_a_text_are_found_in_order() {
        assert_eq!(file_placeholders("a {{file:x}} b {{file:y z}} {{file:}} {{file:open"), ["x", "y z", ""]);
        assert!(file_placeholders("{{ file:x }} {file:x}").is_empty());
    }

    fn contact() -> NoteLayout {
        NoteLayout {
            family: Some("contact".into()),
            folder: Some("Zammad-Kontakte".into()),
            address_book: Some(AddressBookDecl { kind: "zammad".into(), name: "Zammad contacts".into() }),
            leading_union_keys: vec!["emails".into()],
            owned_keys: vec!["type".into(), "name".into(), "emails".into()],
            identity_keys: vec!["zammad-account".into(), "zammad-user-id".into()],
            hash_key: None,
            block_info: None,
            ..layout()
        }
    }

    fn link_value(label: &str, family: Option<&str>, keys: &[(&str, KeyValue)]) -> NoteLink {
        NoteLink { label: label.into(), family: family.map(Into::into), keys: keys.iter().map(|(k, v)| LayoutKey { key: (*k).into(), value: v.clone() }).collect() }
    }

    // spec: EXT-111
    #[test]
    fn ext_111_a_manifest_with_several_layouts_round_trips_and_a_single_note_layout_is_the_main_family() {
        let m: crate::v1::Manifest = serde_json::from_value(json!({
            "id": "zammad", "version": "1", "protocol": {"min": "1.0", "max": "1.1"},
            "note_layout": {"identity_keys": ["zammad-account", "zammad-id"], "hash_key": "zammad-hash", "block_info": "zammad-article"},
            "note_layouts": [{
                "family": "contact", "folder": "Zammad-Kontakte", "identity_keys": ["zammad-account", "zammad-user-id"],
                "owned_keys": ["emails"], "leading_union_keys": ["emails"],
                "address_book": {"kind": "zammad", "name": "Zammad contacts"}
            }]
        }))
        .unwrap();
        crate::validate::Validate::validate(&m).unwrap();
        let all = m.layouts();
        assert_eq!(all.iter().map(|l| l.family_name()).collect::<Vec<_>>(), ["default", "contact"], "the note_layout is the main family and comes first");
        assert_eq!((all[1].folder.as_deref(), all[1].hash_key.as_deref(), all[1].block_info.as_deref()), (Some("Zammad-Kontakte"), None, None));
        assert_eq!(all[1].leading_union_keys, ["emails"]);
        let back: crate::v1::Manifest = serde_json::from_value(serde_json::to_value(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        let only = crate::v1::Manifest { note_layouts: vec![], ..m.clone() };
        assert_eq!(only.layouts().len(), 1);
        let none = crate::v1::Manifest { note_layout: None, ..m };
        assert_eq!(none.layouts().iter().map(|l| l.family_name()).collect::<Vec<_>>(), ["contact"], "without a note_layout the first of note_layouts is the main family");
        // a layout without the new fields is written as the layout of EXT-095 was
        let v = serde_json::to_value(layout()).unwrap();
        for k in ["family", "folder", "subfolder", "address_book", "leading_union_keys"] {
            assert!(v.get(k).is_none(), "{k}");
        }
        contact().validate().unwrap();
        assert_eq!(serde_json::from_value::<NoteLayout>(serde_json::to_value(contact()).unwrap()).unwrap(), contact());
    }

    // spec: EXT-113
    #[test]
    fn ext_113_a_note_link_has_a_label_and_optionally_a_family_and_the_identity_values_and_validate_checks_them() {
        let keys = [("zammad-account", KeyValue::Text("acme".into())), ("zammad-user-id", KeyValue::Text("42".into()))];
        let link = link_value("Julia Agent", Some("contact"), &keys);
        let v = serde_json::to_value(KeyValue::Link(link.clone())).unwrap();
        assert_eq!(
            v,
            json!({"type": "link", "value": {"label": "Julia Agent", "family": "contact", "keys": [
                {"key": "zammad-account", "value": {"type": "text", "value": "acme"}},
                {"key": "zammad-user-id", "value": {"type": "text", "value": "42"}}]}})
        );
        assert_eq!(serde_json::from_value::<KeyValue>(v).unwrap(), KeyValue::Link(link.clone()));
        let text = link_value("Robot", None, &[]);
        assert_eq!(serde_json::to_value(KeyValue::Links(vec![link.clone(), text.clone()])).unwrap()["value"][1], json!({"label": "Robot"}));
        for ok in [KeyValue::Link(link.clone()), KeyValue::Link(text.clone()), KeyValue::Links(vec![link.clone(), text.clone()]), KeyValue::Links(vec![])] {
            ok.validate().unwrap();
        }
        let bad = |l: NoteLink| KeyValue::Link(l).validate().unwrap_err().field;
        assert_eq!(bad(link_value("a\nb", None, &[])), "layout.link.label");
        assert_eq!(bad(link_value(&"x".repeat(MAX_LINK_LABEL + 1), None, &[])), "layout.link.label");
        assert_eq!(bad(link_value("a", Some("Contact"), &keys)), "layout.link.family");
        assert_eq!(bad(link_value("a", Some("contact"), &[])), "layout.link.keys");
        assert_eq!(bad(link_value("a", None, &keys)), "layout.link.keys");
        assert_eq!(bad(link_value("a", Some("contact"), &[("k", KeyValue::List(vec![]))])), "layout.link.keys");
        assert_eq!(bad(link_value("a", Some("contact"), &[("k", KeyValue::Text("x".into())), ("k", KeyValue::Text("y".into()))])), "layout.link.keys");
        assert_eq!(bad(link_value("a", Some("contact"), &[("a b", KeyValue::Text("x".into()))])), "layout.link.keys");
        assert_eq!(KeyValue::Links(vec![link.clone(); MAX_KEY_LIST + 1]).validate().unwrap_err().field, "layout.value");
        assert!(KeyValue::Link(link_value("  ", None, &[])).is_empty() && KeyValue::Links(vec![link_value("", None, &[])]).is_empty() && KeyValue::Links(vec![]).is_empty());
        assert!(!KeyValue::Link(link).is_empty() && !KeyValue::Links(vec![text]).is_empty());
        for n in [KeyValue::Number(4.into()), KeyValue::Quoted("5".into())] {
            link_value("a", Some("contact"), &[("k", n)]).validate().unwrap();
        }
    }

    // spec: EXT-114, EXT-193
    #[test]
    fn ext_114_an_address_book_declaration_has_a_kind_and_a_name_and_validate_checks_them() {
        let bad = |f: &dyn Fn(&mut AddressBookDecl)| {
            let mut l = contact();
            f(l.address_book.as_mut().unwrap());
            l.validate().unwrap_err().field
        };
        assert_eq!(bad(&|b| b.kind = "carrier-pigeon".into()), "note_layout.address_book.kind", "the set of kinds is closed");
        assert_eq!(bad(&|b| b.kind.clear()), "note_layout.address_book.kind");
        assert_eq!(bad(&|b| b.name = "  ".into()), "note_layout.address_book.name");
        assert_eq!(bad(&|b| b.name = "a\nb".into()), "note_layout.address_book.name");
        assert_eq!(ADDRESS_BOOK_KINDS, ["zammad", "carddav"]);
        assert_eq!(serde_json::to_value(contact()).unwrap()["address_book"], json!({"kind": "zammad", "name": "Zammad contacts"}));
    }

    // spec: EXT-193
    #[test]
    fn ext_193_the_carddav_kind_is_in_the_closed_set_and_any_other_kind_is_refused() {
        let mut l = contact();
        l.address_book = Some(AddressBookDecl { kind: "carddav".into(), name: "Contacts".into() });
        l.validate().unwrap();
        for kind in ["CardDAV", "caldav", "mail", " carddav"] {
            l.address_book = Some(AddressBookDecl { kind: kind.into(), name: "Contacts".into() });
            assert_eq!(l.validate().unwrap_err().field, "note_layout.address_book.kind", "{kind:?}");
        }
    }

    fn viewed() -> NoteLayout {
        let mut l = layout();
        l.owned_keys.extend(["group", "created", "customer", "organization"].map(String::from));
        l.view = Some(ViewDecl {
            group_key: "group".into(),
            group_separator: Some("::".into()),
            date_key: Some("created".into()),
            state_key: Some("state".into()),
            state_type_key: Some("zammad-state-type".into()),
            header_keys: vec!["state".into(), "group".into(), "customer".into()],
            filters: vec![
                ViewFilter { keys: vec!["customer".into()], label: "Person".into(), kind: FilterKind::Person, via: None },
                ViewFilter { keys: vec!["tags".into()], label: "Tag".into(), kind: FilterKind::Tag, via: None },
                ViewFilter { keys: vec!["department".into()], label: "Department".into(), kind: FilterKind::Choice, via: Some(ViaDecl { key: "customer".into(), family: "contact".into() }) },
            ],
        });
        l
    }

    // spec: EXT-121
    #[test]
    fn ext_121_a_view_round_trips_and_a_layout_without_one_is_unchanged_on_the_wire() {
        let l = viewed();
        l.validate().unwrap();
        assert_eq!(serde_json::from_value::<NoteLayout>(serde_json::to_value(&l).unwrap()).unwrap(), l);
        assert!(serde_json::to_value(layout()).unwrap().get("view").is_none(), "an older manifest is the same on the wire");
        let v = serde_json::to_value(&l).unwrap()["view"].clone();
        assert_eq!(v["group_key"], json!("group"));
        assert_eq!(v["filters"][2], json!({"keys": ["department"], "label": "Department", "kind": "choice", "via": {"key": "customer", "family": "contact"}}));
        // the minimal view is the group alone; fields this version does not know are ignored
        let bare: NoteLayout = serde_json::from_value(json!({"identity_keys": ["id"], "owned_keys": ["g"], "view": {"group_key": "g", "future": 1}})).unwrap();
        bare.validate().unwrap();
        assert_eq!(bare.view, Some(ViewDecl { group_key: "g".into(), ..ViewDecl::default() }));
        let none: NoteLayout = serde_json::from_value(json!({"identity_keys": ["id"], "block_info": "x"})).unwrap();
        assert!(none.view.is_none());
    }

    // spec: EXT-121
    #[test]
    fn ext_121_a_view_that_names_a_key_the_family_does_not_own_or_is_malformed_is_refused_with_the_key() {
        let bad = |f: &dyn Fn(&mut ViewDecl)| {
            let mut l = viewed();
            f(l.view.as_mut().unwrap());
            l.validate().unwrap_err()
        };
        for (name, e) in [
            ("group_key", bad(&|v| v.group_key = "nope".into())),
            ("date_key", bad(&|v| v.date_key = Some("nope".into()))),
            ("state_key", bad(&|v| v.state_key = Some("nope".into()))),
            ("state_type_key", bad(&|v| v.state_type_key = Some("nope".into()))),
            ("header_keys", bad(&|v| v.header_keys.push("nope".into()))),
            ("filters.keys", bad(&|v| v.filters[0].keys.push("nope".into()))),
            ("filters.via.key", bad(&|v| v.filters[2].via.as_mut().unwrap().key = "nope".into())),
        ] {
            assert_eq!(e.field, format!("note_layout.view.{name}"));
            assert!(e.reason.contains("\"nope\""), "the refusal names the key: {e}");
        }
        // a prefix owns a key too; a key with a space is not a key
        assert!(bad_ok(&|v| v.state_type_key = Some("zammad-anything".into())));
        assert_eq!(bad(&|v| v.group_key = "a b".into()).field, "note_layout.view.group_key");
        assert_eq!(bad(&|v| v.group_separator = Some(String::new())).field, "note_layout.view.group_separator");
        assert_eq!(bad(&|v| v.group_separator = Some("a\nb".into())).field, "note_layout.view.group_separator");
        assert_eq!(bad(&|v| v.header_keys = vec!["state".into(); MAX_KEYS + 1]).field, "note_layout.view.header_keys");
        assert_eq!(bad(&|v| v.filters = vec![v.filters[0].clone(); MAX_VIEW_FILTERS + 1]).field, "note_layout.view.filters");
        assert_eq!(bad(&|v| v.filters[0].keys.clear()).field, "note_layout.view.filters.keys");
        assert_eq!(bad(&|v| v.filters[0].keys = vec!["state".into(); MAX_FILTER_KEYS + 1]).field, "note_layout.view.filters.keys");
        assert_eq!(bad(&|v| v.filters[0].label = "  ".into()).field, "note_layout.view.filters.label");
        assert_eq!(bad(&|v| v.filters[0].label = "a\nb".into()).field, "note_layout.view.filters.label");
        let e = bad(&|v| v.filters[0].kind = FilterKind::Other("range".into()));
        assert_eq!(e.field, "note_layout.view.filters.kind");
        assert!(e.reason.contains("range"));
        assert_eq!(bad(&|v| v.filters[2].keys = vec!["a b".into()]).field, "note_layout.view.filters.keys", "the keys of a via filter are plain keys");
        assert_eq!(bad(&|v| v.filters[2].via.as_mut().unwrap().family = "Contact".into()).field, "note_layout.view.filters.via.family");
    }

    fn bad_ok(f: &dyn Fn(&mut ViewDecl)) -> bool {
        let mut l = viewed();
        f(l.view.as_mut().unwrap());
        l.validate().is_ok()
    }

    // spec: EXT-125
    #[test]
    fn ext_125_a_source_url_key_round_trips_and_a_layout_without_one_is_unchanged_on_the_wire() {
        let mut l = layout();
        l.owned_keys.push("zammad-url".into());
        l.source_url_key = Some("zammad-url".into());
        l.validate().unwrap();
        let wire = serde_json::to_value(&l).unwrap();
        assert_eq!(wire["source_url_key"], json!("zammad-url"));
        assert_eq!(serde_json::from_value::<NoteLayout>(wire).unwrap(), l);
        assert!(serde_json::to_value(layout()).unwrap().get("source_url_key").is_none(), "an older manifest is the same on the wire");
        let none: NoteLayout = serde_json::from_value(json!({"identity_keys": ["id"], "block_info": "x"})).unwrap();
        assert!(none.source_url_key.is_none());
        // an owned prefix owns the key too
        let mut by_prefix = layout();
        by_prefix.owned_prefixes = vec!["zammad-".into()];
        by_prefix.source_url_key = Some("zammad-url".into());
        by_prefix.validate().unwrap();
    }

    // spec: EXT-125
    #[test]
    fn ext_125_a_source_url_key_that_is_not_owned_or_is_malformed_is_refused_with_the_key() {
        let with = |k: &str| {
            let mut l = layout();
            l.source_url_key = Some(k.into());
            l.validate().unwrap_err()
        };
        let e = with("nope");
        assert_eq!(e.field, "note_layout.source_url_key");
        assert!(e.reason.contains("\"nope\""), "the refusal names the key: {e}");
        assert_eq!(with("a b").field, "note_layout.source_url_key");
        assert_eq!(with("").field, "note_layout.source_url_key");
    }
}
