//! `device/state` (feature `device-state`, EXT-485 to EXT-488, ADR-0087): what an add-on keeps on this computer. A document
//! is a map from key to JSON value, per add-on, account and, where the run has one, vault. The core writes it; the add-on
//! names a document its manifest declares and never a file.

use crate::validate::{check_len, check_text, fail, Validate, ValidationError, MAX_ID};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The most a document may declare: 64 MiB of its file.
pub const MAX_STATE_SIZE: u64 = 64 * 1024 * 1024;
/// How many documents a manifest may declare.
pub const MAX_STATE_DOCUMENTS: usize = 16;
/// The most bytes of one value as JSON, so that it always fits into a page.
pub const MAX_STATE_ENTRY: usize = 512 * 1024;
/// The bytes of entries after which the host ends a page of `read`.
pub const STATE_PAGE: usize = 512 * 1024;
/// The most entries of one `write`.
pub const MAX_STATE_CHANGES: usize = 10_000;

/// Whether a document may be thrown away (`cache`) or is the person's data (`data`, EXT-488).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateKind {
    Data,
    Cache,
}

/// One `[[state]]` of a manifest (EXT-486).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateDecl {
    /// The name of the document, and of its file: `a-z`, `0-9`, `-` and `_`.
    pub id: String,
    pub kind: StateKind,
    /// The most bytes its file may have, at most [`MAX_STATE_SIZE`].
    pub max_size: u64,
}

/// The names Windows gives to devices, which no file may have.
const DEVICES: [&str; 22] = ["con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9"];

fn check_document(field: &str, id: &str) -> Result<(), ValidationError> {
    let plain = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if !plain || DEVICES.contains(&id) {
        return Err(fail(field, format!("{id:?} is not a document name (a-z, 0-9, - and _, at most 64, and no device name)")));
    }
    Ok(())
}

/// The `[[state]]` tables of a manifest: at most [`MAX_STATE_DOCUMENTS`], each named once and within the size.
pub fn check_state_decls(list: &[StateDecl]) -> Result<(), ValidationError> {
    check_len("manifest.state", list.len(), MAX_STATE_DOCUMENTS)?;
    for (i, d) in list.iter().enumerate() {
        check_document("manifest.state.id", &d.id)?;
        if d.max_size == 0 || d.max_size > MAX_STATE_SIZE {
            return Err(fail("manifest.state.max_size", format!("is 0 or more than {MAX_STATE_SIZE}")));
        }
        if list[..i].iter().any(|o| o.id == d.id) {
            return Err(fail("manifest.state.id", format!("{:?} is declared twice", d.id)));
        }
    }
    Ok(())
}

/// The most bytes a `[storage]` may name, and the most patterns it may list.
pub const MAX_STORAGE_SIZE: u64 = 16 << 30;
pub const MAX_STORAGE_FILES: usize = 16;
const MAX_STORAGE_WHY: usize = 200;

/// The `[storage]` of a manifest (EXT-490): the files the add-on keeps in its own folder and how big they may get.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageDecl {
    /// What the files are, in one line, shown to the person.
    pub why: String,
    /// The bytes of all of them that the person is told of.
    pub max_size: u64,
    /// The files, at least one.
    pub files: Vec<StorageFile>,
}

/// One `[[storage.files]]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageFile {
    /// A path below the add-on's folder, with `/`; `*` is any run of characters within one name.
    pub glob: String,
    /// `sqlite`: a database, whose `-wal`, `-shm` and `-journal` belong to it. Absent or unknown: a file of any content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// A `[storage]` table: at least one pattern, each a path inside the folder, and a size within the limit.
pub fn check_storage_decl(decl: &StorageDecl) -> Result<(), ValidationError> {
    if decl.files.is_empty() {
        return Err(fail("manifest.storage.files", "names no file".to_string()));
    }
    check_len("manifest.storage.files", decl.files.len(), MAX_STORAGE_FILES)?;
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
    if decl.why.trim().is_empty() || decl.why.chars().count() > MAX_STORAGE_WHY || decl.why.chars().any(hidden) {
        return Err(fail("manifest.storage.why", format!("is not one plain line of at most {MAX_STORAGE_WHY} characters")));
    }
    for f in decl.files.iter().map(|f| &f.glob) {
        let name = |n: &str| !n.is_empty() && n != "." && n != ".." && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.*".contains(&b));
        if f.len() > 256 || !f.split('/').all(name) {
            return Err(fail("manifest.storage.files", format!("{f:?} is not a path inside the add-on's folder")));
        }
    }
    if decl.max_size == 0 || decl.max_size > MAX_STORAGE_SIZE {
        return Err(fail("manifest.storage.max_size", format!("is 0 or more than {MAX_STORAGE_SIZE}")));
    }
    Ok(())
}

/// The params of `device/state`. `account` is left out for what belongs to the add-on as a whole; `vault` is the opaque id
/// the host sent with the run, left out where the run has none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DeviceState {
    /// A page of a document, in the order of the keys, from behind `after`.
    Read {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vault: Option<String>,
        document: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    /// The keys to set and to remove, as one write of the document. The answer comes after the file is written.
    Write {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vault: Option<String>,
        document: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        set: BTreeMap<String, Value>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        remove: Vec<String>,
    },
    /// Removes every document of an account, in every vault.
    Forget { account: String },
    /// Removes every `cache` document of the add-on.
    ClearCache,
    /// The bytes of every document of the add-on.
    Size,
    /// An operation this version does not know; the host answers an error.
    #[serde(other)]
    Unknown,
}

fn check_part(field: &str, part: &str) -> Result<(), ValidationError> {
    check_text(field, part, MAX_ID)?;
    if part.is_empty() {
        return Err(fail(field, "is empty"));
    }
    Ok(())
}

fn check_entry_key(field: &str, key: &str) -> Result<(), ValidationError> {
    check_part(field, key)?;
    if key.chars().any(char::is_control) {
        return Err(fail(field, "has a control character"));
    }
    Ok(())
}

impl Validate for DeviceState {
    fn validate(&self) -> Result<(), ValidationError> {
        let (account, vault, document) = match self {
            DeviceState::Read { account, vault, document, after } => {
                if let Some(a) = after {
                    check_entry_key("device/state.after", a)?;
                }
                (account, vault, document)
            }
            DeviceState::Write { account, vault, document, set, remove } => {
                check_len("device/state.set", set.len().saturating_add(remove.len()), MAX_STATE_CHANGES)?;
                for (k, v) in set {
                    check_entry_key("device/state.set", k)?;
                    if serde_json::to_vec(v).map_or(usize::MAX, |b| b.len()) > MAX_STATE_ENTRY {
                        return Err(fail("device/state.set", format!("the value of {k:?} is longer than {MAX_STATE_ENTRY} bytes")));
                    }
                }
                remove.iter().try_for_each(|k| check_entry_key("device/state.remove", k))?;
                (account, vault, document)
            }
            DeviceState::Forget { account } => return check_part("device/state.account", account),
            DeviceState::ClearCache | DeviceState::Size => return Ok(()),
            DeviceState::Unknown => return Err(fail("device/state.op", "is not one this host knows")),
        };
        for (field, part) in [("device/state.account", account), ("device/state.vault", vault)] {
            if let Some(p) = part {
                check_part(field, p)?;
            }
        }
        check_document("device/state.document", document)
    }
}

/// The answer of `device/state`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceStateReply {
    /// `read`: the entries of the page.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<String, Value>,
    /// `read`: the `after` of the next page; none: this was the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// `size`: the bytes of every document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn decl(id: &str, max_size: u64) -> StateDecl {
        StateDecl { id: id.into(), kind: StateKind::Data, max_size }
    }

    fn write(set: Value) -> DeviceState {
        serde_json::from_value(json!({ "op": "write", "document": "people", "set": set })).unwrap()
    }

    #[test]
    fn ext_486_a_manifest_declares_each_document_once_within_the_size() {
        check_state_decls(&[decl("people", MAX_STATE_SIZE), decl("cursors", 1)]).unwrap();
        for bad in [decl("people", 0), decl("people", MAX_STATE_SIZE + 1), decl("People", 1), decl("a/b", 1), decl("..", 1), decl("", 1), decl("con", 1)] {
            assert!(check_state_decls(std::slice::from_ref(&bad)).is_err(), "{bad:?}");
        }
        assert!(check_state_decls(&[decl("a", 1), decl("a", 2)]).is_err(), "twice");
    }

    // spec: EXT-490
    #[test]
    fn ext_490_a_storage_names_paths_inside_the_folder_and_a_size_within_the_limit() {
        let storage = |files: &[&str], max_size| StorageDecl { why: "keys".into(), max_size, files: files.iter().map(|f| StorageFile { glob: f.to_string(), kind: None }).collect() };
        check_storage_decl(&storage(&["*/matrix-sdk-*.sqlite3", "a.db"], MAX_STORAGE_SIZE)).unwrap();
        let many = vec!["a"; MAX_STORAGE_FILES + 1];
        for bad in [storage(&[], 1), storage(&many, 1), storage(&["a"], 0), storage(&["a"], MAX_STORAGE_SIZE + 1)] {
            assert!(check_storage_decl(&bad).is_err(), "{bad:?}");
        }
        for path in ["", "/etc/passwd", "../x", "a/../x", "a//b", "a/.", "c:x", "a\\b", "a/"] {
            assert!(check_storage_decl(&storage(&[path], 1)).is_err(), "{path:?}");
        }
        for why in [String::new(), " ".into(), "a\nb".into(), "a\u{202e}b".into(), "a".repeat(MAX_STORAGE_WHY + 1)] {
            assert!(check_storage_decl(&StorageDecl { why: why.clone(), ..storage(&["a"], 1) }).is_err(), "{why:?}");
        }
    }

    // spec: EXT-490
    #[test]
    fn ext_490_only_the_storage_table_grants_a_folder_to_write_and_validation_reads_it() {
        use crate::validate::Validate;
        let text = |tail: &str| format!("id = \"x\"\nname = \"X\"\nversion = \"1.0.0\"\nfamilies = [\"chat\"]\nprotocol = {{ min = \"1.0\", max = \"1.0\" }}\n{tail}");
        let read = |tail: &str| toml::from_str::<crate::v1::Manifest>(&text(tail)).unwrap();
        let without = read("[capabilities]\nnetwork = true\nstorage = true\n");
        assert!(without.storage.is_none() && !without.granted().storage, "[capabilities] cannot say it");
        let with = read("[capabilities]\nnetwork = true\n[storage]\nwhy = \"keys\"\nmax_size = 10\n[[storage.files]]\nglob = \"*.db\"\nkind = \"sqlite\"\n");
        assert!(with.granted().storage && with.granted().network);
        with.validate().unwrap();
        assert!(read("[storage]\nwhy = \"keys\"\nmax_size = 10\n[[storage.files]]\nglob = \"../x\"\n").validate().is_err());
    }

    #[test]
    fn ext_485_the_params_are_checked() {
        write(json!({ "7": { "title": "x" } })).validate().unwrap();
        for bad in [json!({ "": 1 }), json!({ "a\nb": 1 }), json!({ "big": "x".repeat(MAX_STATE_ENTRY) })] {
            assert!(write(bad.clone()).validate().is_err(), "{bad:?}");
        }
        for params in [json!({ "op": "read", "document": "../x" }), json!({ "op": "read", "document": "x", "account": "" }), json!({ "op": "shred" })] {
            let s: DeviceState = serde_json::from_value(params.clone()).unwrap();
            assert!(s.validate().is_err(), "{params}");
        }
    }
}
