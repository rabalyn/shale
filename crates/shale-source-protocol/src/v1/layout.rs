//! Layout notes (#1020, feature `vault-layout`): the manifest's declaration of how an add-on's notes are built
//! (EXT-095) and the proposal that carries only the parts the add-on owns (EXT-096). The add-on never reads back the
//! person's text; the host merges (EXT-097), fingerprints (EXT-098) and finds notes by identity keys (EXT-099). A file
//! is a lazy request that the host runs only for a section that is new or changed (EXT-101).

use super::net::HttpRequest;
use crate::validate::{check_id, check_key, check_len, check_text, fail, Validate, ValidationError, MAX_ENTRIES, MAX_TEXT};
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
    /// Owned keys, by name.
    #[serde(default)]
    pub owned_keys: Vec<String>,
    /// Owned keys, by prefix (`zammad-`).
    #[serde(default)]
    pub owned_prefixes: Vec<String>,
    /// The keys that name a note (`zammad-account`, `zammad-id`): never empty.
    pub identity_keys: Vec<String>,
    /// The key of the host's fingerprint of the owned text (EXT-098).
    pub hash_key: String,
    /// Keys whose list is merged, the note's entries first, the new ones appended, compared without case.
    #[serde(default)]
    pub union_keys: Vec<String>,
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
    /// The info string of the fenced block that opens an owned section (`zammad-article`).
    pub block_info: String,
    /// The key of the block line that carries the section id.
    #[serde(default = "default_block_id_key")]
    pub block_id_key: String,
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
        check_key("note_layout.hash_key", &self.hash_key)?;
        check_keys("note_layout.union_keys", &self.union_keys)?;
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
        for k in [Some(&self.hash_key), self.frozen_key.as_ref(), self.count_key.as_ref()].into_iter().flatten() {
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
        if self.block_info.is_empty() || self.block_info.chars().any(|c| c.is_whitespace() || c == '`') {
            return Err(fail("note_layout.block_info", "is empty or has a space or a backtick"));
        }
        check_text("note_layout.block_info", &self.block_info, MAX_ID_SHORT)?;
        check_key("note_layout.block_id_key", &self.block_id_key)
    }
}

const MAX_ID_SHORT: usize = 64;

impl Validate for KeyValue {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            KeyValue::Text(s) | KeyValue::Quoted(s) => check_text("layout.value", s, MAX_KEY_TEXT),
            KeyValue::Number(_) | KeyValue::Bool(_) => Ok(()),
            KeyValue::List(l) => {
                check_len("layout.value", l.len(), MAX_KEY_LIST)?;
                l.iter().try_for_each(|s| check_text("layout.value", s, MAX_KEY_TEXT))
            }
            KeyValue::Unknown => Err(fail("layout.value", "is of a type this protocol version does not know")),
        }
    }
}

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
            owned_keys: vec!["type".into(), "number".into(), "title".into(), "state".into(), "tags".into()],
            owned_prefixes: vec!["zammad-".into()],
            identity_keys: vec!["zammad-account".into(), "zammad-id".into()],
            hash_key: "zammad-hash".into(),
            union_keys: vec!["zammad-queries".into(), "people".into()],
            prefix_lists: vec![PrefixList { key: "tags".into(), prefix: "zammad/".into() }],
            late_keys: vec!["zammad-custom".into()],
            frozen_key: Some("zammad-anonymized".into()),
            count_key: Some("articles".into()),
            files_folder_key: Some("number".into()),
            volatile_block_keys: vec!["attachments".into()],
            list_keys: vec!["zammad-updated-at".into(), "zammad-queries".into(), "zammad-anonymized".into()],
            person_heading: "## My notes".into(),
            block_info: "zammad-article".into(),
            block_id_key: "id".into(),
        }
    }

    fn section(id: &str, body: &str) -> LayoutSection {
        LayoutSection { id: id.into(), heading: "Ann, 2026-11-02".into(), block: vec![format!("id: {id}"), "from: Ann".into()], body: SectionBody { kind: BodyKind::Html, text: body.into() } }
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
            request: HttpRequest { account: "a".into(), method: "GET".into(), url: "https://z.example/api/v1/a/9".into(), headers: vec![], body: None, follow: true, to_blob: true },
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
        }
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
        assert_eq!(bad(&|l| l.hash_key = "zammad-id".into()), "note_layout");
        assert_eq!(bad(&|l| l.count_key = Some("zammad-hash".into())), "note_layout");
        assert_eq!(bad(&|l| l.owned_prefixes = vec!["a-".into(), "a-".into()]), "note_layout.owned_prefixes");
        assert_eq!(bad(&|l| l.owned_keys.push("a: b".into())), "note_layout.owned_keys");
        assert_eq!(bad(&|l| l.late_keys.push(String::new())), "note_layout.late_keys");
        assert_eq!(bad(&|l| l.prefix_lists[0].prefix.clear()), "note_layout.prefix_lists.prefix");
        assert_eq!(bad(&|l| l.person_heading = "My notes".into()), "note_layout.person_heading");
        assert_eq!(bad(&|l| l.person_heading = "##".into()), "note_layout.person_heading");
        assert_eq!(bad(&|l| l.person_heading = "## a\nb".into()), "note_layout.person_heading");
        assert_eq!(bad(&|l| l.block_info = "zammad article".into()), "note_layout.block_info");
        assert_eq!(bad(&|l| l.block_info.clear()), "note_layout.block_info");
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
}
