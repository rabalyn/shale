//! Checks the host runs on what an extension sends (support for EXT-005: every incoming message is untrusted).
//! They test sizes and shapes only; that an id belongs to this extension is the host's own check. A failure is an
//! error value naming the field, never a panic.

use crate::v1::{Account, BlobHandle, Changes, Collection, Hello, Item, Manifest, Notify, TaskProgress, Usage};
use std::fmt;

/// The longest id, in bytes.
pub const MAX_ID: usize = 256;
/// The longest label, title, name or hint, in bytes.
pub const MAX_TEXT: usize = 4 * 1024;
/// The longest sync token, in bytes (EXT-311): an add-on that keeps its cursors in the token of the host's index (the forge add-on: one per followed repository, at most 200
/// repositories of at most 200 bytes) needs more than a title does. The token is the add-on's own text, never a credential.
pub const MAX_TOKEN: usize = 64 * 1024;
/// The longest snippet, in bytes.
pub const MAX_SNIPPET: usize = 16 * 1024;
/// The most entries of any list (upserts, deletes, tags, features, ...).
pub const MAX_ENTRIES: usize = 10_000;
/// The most entries of the short lists (features, versions, flags, tags, families, targets).
pub const MAX_SMALL_LIST: usize = 256;
/// The longest path of a blob handle, in bytes.
pub const MAX_PATH: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    pub field: String,
    pub reason: String,
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

impl std::error::Error for ValidationError {}

pub(crate) fn fail(field: &str, reason: impl Into<String>) -> ValidationError {
    ValidationError { field: field.to_string(), reason: reason.into() }
}

/// The most bytes of a media key (EXT-167): the address of a plain file, or the whole description of an encrypted one (its address, key, vector and hashes), which is
/// several times the size of an id.
pub const MAX_MEDIA_KEY: usize = 4096;

/// A non-empty media key of at most [`MAX_MEDIA_KEY`] bytes without control characters.
pub fn check_media_key(field: &str, key: &str) -> Result<(), ValidationError> {
    if key.is_empty() {
        return Err(fail(field, "is empty"));
    }
    if key.len() > MAX_MEDIA_KEY {
        return Err(fail(field, format!("is longer than {MAX_MEDIA_KEY} bytes")));
    }
    if key.chars().any(char::is_control) {
        return Err(fail(field, "has a control character"));
    }
    Ok(())
}

/// A non-empty id of at most [`MAX_ID`] bytes without control characters.
pub fn check_id(field: &str, id: &str) -> Result<(), ValidationError> {
    if id.is_empty() {
        return Err(fail(field, "is empty"));
    }
    if id.len() > MAX_ID {
        return Err(fail(field, format!("is longer than {MAX_ID} bytes")));
    }
    if id.chars().any(char::is_control) {
        return Err(fail(field, "has a control character"));
    }
    Ok(())
}

/// The longest front-matter key or registry name, in bytes.
pub const MAX_KEY_NAME: usize = 64;

/// A front-matter key (EXT-095, EXT-096): 1 to [`MAX_KEY_NAME`] bytes of ASCII letters, digits, `-`, `_` and `.`, so it
/// is a plain YAML key that cannot hold a line break, a colon or a path.
pub fn check_key(field: &str, key: &str) -> Result<(), ValidationError> {
    if key.is_empty() || key.len() > MAX_KEY_NAME || !key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) || key.starts_with('.') {
        return Err(fail(field, format!("{key:?} is not a plain key name")));
    }
    Ok(())
}

/// A registry name (EXT-103): a lowercase key of at most [`MAX_KEY_NAME`] bytes, a-z, 0-9, `-`, `_` and `.`, starting
/// with a letter or digit.
pub fn check_registry_name(field: &str, name: &str) -> Result<(), ValidationError> {
    check_key(field, name)?;
    if !name.bytes().all(|b| !b.is_ascii_uppercase()) {
        return Err(fail(field, format!("{name:?} has an upper-case letter")));
    }
    Ok(())
}

pub fn check_text(field: &str, text: &str, max: usize) -> Result<(), ValidationError> {
    if text.len() > max {
        return Err(fail(field, format!("is longer than {max} bytes")));
    }
    Ok(())
}

pub fn check_len(field: &str, len: usize, max: usize) -> Result<(), ValidationError> {
    if len > max {
        return Err(fail(field, format!("has more than {max} entries")));
    }
    Ok(())
}

fn check_texts(field: &str, texts: &[String], max_entries: usize) -> Result<(), ValidationError> {
    check_len(field, texts.len(), max_entries)?;
    texts.iter().try_for_each(|t| check_text(field, t, MAX_TEXT))
}

/// Anything the host receives that can be checked.
pub trait Validate {
    fn validate(&self) -> Result<(), ValidationError>;
}

impl Validate for BlobHandle {
    /// The path is relative to the spool, with `/` and no `..`, drive letter or leading separator; the hash is 64
    /// lowercase hex digits.
    fn validate(&self) -> Result<(), ValidationError> {
        let p = &self.path;
        if p.is_empty() || p.len() > MAX_PATH {
            return Err(fail("blob.path", "is empty or too long"));
        }
        let bad = p.starts_with('/') || p.contains('\\') || p.contains('\0') || p.split('/').any(|s| s == ".." || s.is_empty()) || p.as_bytes().get(1) == Some(&b':');
        if bad {
            return Err(fail("blob.path", "is not a plain relative path"));
        }
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(fail("blob.sha256", "is not 64 lowercase hex digits"));
        }
        Ok(())
    }
}

impl Validate for Hello {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.protocol.is_empty() {
            return Err(fail("hello.protocol", "is empty"));
        }
        check_len("hello.protocol", self.protocol.len(), MAX_SMALL_LIST)?;
        check_texts("hello.features", &self.features, MAX_SMALL_LIST)?;
        if let Some(b) = &self.build_id {
            check_text("hello.build_id", b, MAX_ID)?;
        }
        if let Some(e) = &self.extension {
            check_id("hello.extension.id", &e.id)?;
            check_text("hello.extension.version", &e.version, MAX_ID)?;
            check_text("hello.extension.manifest_hash", &e.manifest_hash, MAX_ID)?;
        }
        Ok(())
    }
}

impl Validate for Manifest {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("manifest.id", &self.id)?;
        if !self.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') {
            return Err(fail("manifest.id", "may only have a-z, 0-9, - and _"));
        }
        check_text("manifest.version", &self.version, MAX_ID)?;
        if self.protocol.min > self.protocol.max {
            return Err(fail("manifest.protocol", "min is higher than max"));
        }
        check_len("manifest.families", self.families.len(), MAX_SMALL_LIST)?;
        check_texts("manifest.targets", &self.targets, MAX_SMALL_LIST)?;
        check_len("manifest.actions", self.actions.len(), MAX_ENTRIES)?;
        for a in &self.actions {
            check_id("manifest.actions.id", &a.id)?;
            check_text("manifest.actions.label", &a.label, MAX_TEXT)?;
            check_texts("manifest.actions.applies_to.flags", &a.applies_to.flags, MAX_SMALL_LIST)?;
        }
        if let Some(p) = &self.link_assist {
            check_id("manifest.link_assist", p)?;
            check_text("manifest.link_assist", p, 32)?;
        }
        if let Some(p) = &self.search_prefix {
            let mut letters = p.chars();
            if !matches!((letters.next(), letters.next()), (Some(c), None) if c.is_alphabetic()) {
                return Err(fail("manifest.search_prefix", "is not one letter"));
            }
        }
        if let Some(c) = &self.credential {
            c.validate()?;
        }
        if let Some(l) = &self.note_layout {
            l.validate()?;
        }
        check_len("manifest.note_layouts", self.note_layouts.len(), MAX_SMALL_LIST)?;
        for l in &self.note_layouts {
            l.validate()?;
            if l.family.is_none() {
                return Err(fail("manifest.note_layouts.family", "is required"));
            }
        }
        let layouts = self.layouts();
        for l in &layouts {
            if let Some(v) = &l.view {
                v.check_via(l.family_name(), &layouts)?;
            }
        }
        if let Some(l) = layouts.iter().enumerate().find(|(i, l)| layouts[..*i].iter().any(|o| o.family_name() == l.family_name())).map(|(_, l)| l) {
            return Err(fail("manifest.note_layouts.family", format!("{:?} is declared twice", l.family_name())));
        }
        crate::v1::check_sinks(&self.sinks)?;
        crate::v1::check_link_manifest(self)?;
        crate::v1::check_shared_lists_manifest(self)?;
        crate::v1::check_importers(&self.importers)?;
        crate::v1::check_state_decls(&self.state)?;
        if let Some(storage) = &self.storage {
            crate::v1::check_storage_decl(storage)?;
        }
        crate::v1::check_engines(&self.engines)?;
        crate::v1::check_engine_programs(&self.capabilities, &self.engines)?;
        crate::v1::check_file_formats(&self.file_formats)?;
        if let Some(c) = &self.catalogue {
            c.validate()?;
        }
        if let Some(a) = &self.account_schema {
            a.validate()?;
            // (a row action is an action of this manifest, EXT-104)
            for f in &a.fields {
                if let Some(ra) = &f.row_action {
                    if !self.actions.iter().any(|x| x.id == ra.action) {
                        return Err(fail(&format!("account_schema.{}.row_action.action", f.id), format!("names the action {:?}, which the manifest does not have", ra.action)));
                    }
                }
            }
        }
        Ok(())
    }
}

impl Validate for Account {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("account.id", &self.id)?;
        check_text("account.display", &self.display, MAX_TEXT)
    }
}

impl Validate for Collection {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("collection.id", &self.id)?;
        check_id("collection.account", &self.account)?;
        check_text("collection.name", &self.name, MAX_TEXT)?;
        if let Some(p) = &self.parent {
            check_id("collection.parent", p)?;
        }
        if let Some(t) = &self.sync_token {
            check_text("collection.sync_token", t, MAX_TEXT)?;
        }
        if let Some(c) = &self.color {
            let hex = c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|h| h.is_ascii_hexdigit());
            if !hex {
                return Err(fail("collection.color", "is not #RRGGBB"));
            }
        }
        if let Some(u) = &self.url {
            check_text("collection.url", u, MAX_TEXT)?;
            if u.chars().any(char::is_control) {
                return Err(fail("collection.url", "has a control character"));
            }
        }
        Ok(())
    }
}

impl Validate for Item {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("item.id", &self.id)?;
        check_id("item.collection", &self.collection)?;
        let e = &self.envelope;
        check_text("item.envelope.title", &e.title, MAX_TEXT)?;
        check_text("item.envelope.snippet", &e.snippet, MAX_SNIPPET)?;
        check_len("item.envelope.authors", e.authors.len(), MAX_SMALL_LIST)?;
        check_len("item.envelope.participants", e.participants.len(), MAX_ENTRIES)?;
        check_texts("item.envelope.flags", &e.flags, MAX_SMALL_LIST)?;
        check_texts("item.envelope.tags", &e.tags, MAX_SMALL_LIST)?;
        for key in [&e.thread_key, &e.reply_to].into_iter().flatten() {
            check_id("item.envelope.thread_key", key)?;
        }
        if let Some(v) = &e.version {
            check_id("item.envelope.version", v)?;
        }
        if let Some(b) = &self.body {
            check_id("item.body.id", &b.id)?;
        }
        check_len("item.attachments", self.attachments.len(), MAX_ENTRIES)?;
        self.attachments.iter().try_for_each(Validate::validate)
    }
}

impl Validate for Changes {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("changes.account", &self.account)?;
        check_id("changes.collection", &self.collection)?;
        check_len("changes.upserts", self.upserts.len(), MAX_ENTRIES)?;
        check_len("changes.deletes", self.deletes.len(), MAX_ENTRIES)?;
        check_len("changes.list_diffs", self.list_diffs.len(), MAX_ENTRIES)?;
        self.deletes.iter().try_for_each(|d| check_id("changes.deletes", d))?;
        if let Some(t) = &self.new_token {
            check_text("changes.new_token", t, MAX_TOKEN)?;
        }
        self.upserts.iter().try_for_each(Validate::validate)
    }
}

impl Validate for Notify {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("notify.account", &self.account)?;
        check_id("notify.item", &self.item)?;
        if let Some(g) = &self.group {
            check_id("notify.group", g)?;
        }
        Ok(())
    }
}

impl Validate for TaskProgress {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("progress.key", &self.key)?;
        check_text("progress.label", &self.label, MAX_TEXT)?;
        if let Some(s) = &self.step {
            check_text("progress.step", s, MAX_TEXT)?;
        }
        Ok(())
    }
}

impl Validate for Usage {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("usage.id", &self.id)?;
        check_text("usage.label", &self.label, MAX_TEXT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v1::{Action, Capabilities, Envelope, Family, ProtocolRange, ProtocolVersion, Urgency};

    fn blob(path: &str, sha: &str) -> BlobHandle {
        BlobHandle { path: path.into(), size: 1, sha256: sha.into() }
    }

    fn item(id: &str) -> Item {
        Item { id: id.into(), collection: "c".into(), family: Family::Post, envelope: Envelope::default(), body: None, attachments: vec![], payload: None }
    }

    #[test]
    fn ext_005_ids_must_be_non_empty_bounded_and_without_control_characters() {
        assert!(check_id("f", "abc").is_ok());
        assert_eq!(check_id("f", "").unwrap_err().reason, "is empty");
        assert!(check_id("f", &"x".repeat(MAX_ID)).is_ok());
        assert!(check_id("f", &"x".repeat(MAX_ID + 1)).is_err());
        assert!(check_id("f", "a\nb").is_err());
        let e = item("").validate().unwrap_err();
        assert_eq!(e.field, "item.id");
        assert!(e.to_string().starts_with("item.id: "));
    }

    #[test]
    fn ext_005_blob_paths_stay_inside_the_spool_and_hashes_are_hex() {
        let good = "ab".repeat(32);
        assert!(blob("a/b.bin", &good).validate().is_ok());
        for bad in ["", "/etc/passwd", "../x", "a/../x", "a//b", "a\\b", "C:/x", "a/", "a\0b"] {
            assert!(blob(bad, &good).validate().is_err(), "{bad:?}");
        }
        assert!(blob("a", &"AB".repeat(32)).validate().is_err());
        assert!(blob("a", "abcd").validate().is_err());
        assert!(blob(&"a".repeat(MAX_PATH + 1), &good).validate().is_err());
    }

    // spec: EXT-311
    #[test]
    fn ext_005_arrays_and_strings_are_bounded() {
        let mut c = Changes { account: "a".into(), collection: "c".into(), ..Changes::default() };
        assert!(c.validate().is_ok());
        c.deletes = vec!["d".to_string(); MAX_ENTRIES + 1];
        assert!(c.validate().unwrap_err().reason.contains("more than"));
        c.deletes = vec![String::new()];
        assert!(c.validate().is_err());
        c.deletes.clear();
        c.upserts = vec![item("1")];
        assert!(c.validate().is_ok());
        c.upserts[0].envelope.snippet = "s".repeat(MAX_SNIPPET + 1);
        assert_eq!(c.validate().unwrap_err().field, "item.envelope.snippet");
        c.upserts[0].envelope.snippet.clear();
        c.upserts[0].attachments = vec![blob("../x", &"0".repeat(64))];
        assert_eq!(c.validate().unwrap_err().field, "blob.path");
        c.upserts.clear();
        c.new_token = Some("t".repeat(MAX_TOKEN));
        assert!(c.validate().is_ok(), "a token of the longest size is taken (EXT-311)");
        c.new_token = Some("t".repeat(MAX_TOKEN + 1));
        assert!(c.validate().is_err());
    }

    #[test]
    fn ext_005_a_hello_needs_a_version_and_bounded_features() {
        let mut h = Hello::new(vec![ProtocolVersion::CURRENT], &["a"]);
        assert!(h.validate().is_ok());
        h.features = vec!["f".to_string(); MAX_SMALL_LIST + 1];
        assert!(h.validate().is_err());
        h.features.clear();
        h.protocol.clear();
        assert_eq!(h.validate().unwrap_err().field, "hello.protocol");
    }

    // spec: EXT-091
    #[test]
    fn ext_005_a_manifest_is_checked() {
        let mut m = Manifest {
            id: "mail".into(),
            version: "1".into(),
            protocol: ProtocolRange { min: ProtocolVersion::new(1, 0), max: ProtocolVersion::new(1, 0) },
            families: vec![],
            capabilities: Capabilities::default(),
            settings_schema: None,
            actions: vec![Action { id: "a".into(), label: "A".into(), applies_to: Default::default(), params_schema: None, destructive: false, undoable: false, account: false }],
            targets: vec![],
            link_assist: Some("mail".into()),
            link_source: None,
            read_only: false,
            read_posts: vec![],
            search_prefix: None,
            credential: None,
            note_layout: None,
            note_layouts: vec![],
            account_schema: None,
            sinks: vec![],
            importers: vec![],
            state: vec![],
            storage: None,
            engines: vec![],
            file_formats: vec![],
            templates: vec![],
            shape_sets: vec![],
            catalogue: None,
            links: vec![],
            default_enabled: false,
            icon: None,
            name: None,
            note_types: vec![],
            languages: vec![],
            shared_lists: None,
            icon_pack: None,
        };
        assert!(m.validate().is_ok());
        m.id = "Mail/../".into();
        assert!(m.validate().is_err());
        m.id = "mail".into();
        m.protocol.min = ProtocolVersion::new(2, 0);
        assert_eq!(m.validate().unwrap_err().field, "manifest.protocol");
        m.protocol.min = ProtocolVersion::new(1, 0);
        m.actions[0].id.clear();
        assert!(m.validate().is_err());
        m.actions[0].id = "a".into();
        m.link_assist = Some("x".repeat(33));
        assert!(m.validate().is_err());
        m.link_assist = None;
        for ok in ["z", "Ä"] {
            m.search_prefix = Some(ok.into());
            assert!(m.validate().is_ok(), "{ok}");
        }
        for bad in ["", "zz", "1", " ", ":"] {
            m.search_prefix = Some(bad.into());
            assert_eq!(m.validate().unwrap_err().field, "manifest.search_prefix", "{bad:?}");
        }
    }

    // spec: EXT-094, EXT-095, EXT-104
    #[test]
    fn ext_095_a_manifest_with_the_1_1_declarations_is_checked_and_round_trips() {
        use crate::v1::{AccountSchema, CredentialDecl, CredentialScheme, FieldKind, NoteLayout, SchemaField};
        let mut m: crate::v1::Manifest = serde_json::from_value(serde_json::json!({"id": "zammad", "version": "1", "protocol": {"min": "1.0", "max": "1.1"}, "future": 1})).unwrap();
        assert!(m.validate().is_ok());
        let v = serde_json::to_value(&m).unwrap();
        assert!(v.get("credential").is_none() && v.get("note_layout").is_none() && v.get("account_schema").is_none(), "a 1.0 manifest is unchanged on the wire");
        m.credential = Some(CredentialDecl { field: "token".into(), scheme: CredentialScheme::Token, user_field: None, hosts: vec![], own_hosts: Default::default(), bearer_prefix: None });
        m.note_layout = Some(serde_json::from_value::<NoteLayout>(serde_json::json!({"identity_keys": ["zammad-id"], "hash_key": "zammad-hash", "block_info": "zammad-article"})).unwrap());
        m.account_schema = Some(AccountSchema {
            sync: true,
            fields: vec![SchemaField { id: "token".into(), label: "Token".into(), kind: FieldKind::Secret, required: true, default: None, help: None, fields: vec![], max_records: None, row_action: None }],
        });
        m.validate().unwrap();
        assert_eq!(serde_json::from_value::<crate::v1::Manifest>(serde_json::to_value(&m).unwrap()).unwrap(), m);
        let mut bad = m.clone();
        bad.credential.as_mut().unwrap().field.clear();
        assert_eq!(bad.validate().unwrap_err().field, "credential.field");
        let mut bad = m.clone();
        bad.note_layout.as_mut().unwrap().identity_keys.clear();
        assert_eq!(bad.validate().unwrap_err().field, "note_layout.identity_keys");
        let mut bad = m.clone();
        bad.account_schema.as_mut().unwrap().fields[0].id = "url".into();
        assert_eq!(bad.validate().unwrap_err().field, "account_schema.url");
    }

    // spec: EXT-104
    #[test]
    fn ext_104_a_row_action_of_a_manifest_names_an_action_the_manifest_has() {
        let mut m: crate::v1::Manifest = serde_json::from_value(serde_json::json!({
            "id": "zammad", "version": "1", "protocol": {"min": "1.0", "max": "1.1"},
            "actions": [{"id": "preview", "label": "Preview"}],
            "account_schema": {"fields": [{"id": "queries", "label": "Queries", "kind": "list",
                "fields": [{"id": "text", "label": "Search", "kind": "text"}],
                "row_action": {"action": "preview", "label": "Preview", "params": {"text": "text"}}}]}
        }))
        .unwrap();
        m.validate().unwrap();
        m.actions.clear();
        assert_eq!(m.validate().unwrap_err().field, "account_schema.queries.row_action.action");
    }

    fn families(extra: serde_json::Value) -> crate::v1::Manifest {
        serde_json::from_value(serde_json::json!({
            "id": "zammad", "version": "1", "protocol": {"min": "1.0", "max": "1.1"},
            "note_layout": {"identity_keys": ["zammad-id"], "hash_key": "zammad-hash", "block_info": "zammad-article", "owned_keys": ["emails"]},
            "note_layouts": [extra]
        }))
        .unwrap()
    }

    // spec: EXT-038
    // spec: EXT-111
    #[test]
    fn ext_111_family_names_are_unique_registry_names_and_a_family_has_one_folder_form_only() {
        let contact = |f: &dyn Fn(&mut serde_json::Value)| {
            let mut v = serde_json::json!({"family": "contact", "identity_keys": ["zammad-user-id"], "owned_keys": ["emails"]});
            f(&mut v);
            families(v).validate()
        };
        contact(&|_| {}).unwrap();
        assert_eq!(
            contact(&|v| {
                v.as_object_mut().unwrap().remove("family");
            })
            .unwrap_err()
            .field,
            "manifest.note_layouts.family",
            "a family of note_layouts needs its name"
        );
        assert_eq!(contact(&|v| v["family"] = "default".into()).unwrap_err().field, "manifest.note_layouts.family", "the main family is `default` when it names none");
        assert_eq!(contact(&|v| v["family"] = "Contact".into()).unwrap_err().field, "note_layout.family");
        assert_eq!(contact(&|v| v["family"] = "x".repeat(33).into()).unwrap_err().field, "note_layout.family");
        assert_eq!(
            contact(&|v| {
                v["folder"] = "a".into();
                v["subfolder"] = "b".into();
            })
            .unwrap_err()
            .field,
            "note_layout"
        );
        for bad in ["", "/abs", "a/../b", "..", "a//b", "a\\b", "C:x", "a\nb"] {
            assert_eq!(contact(&|v| v["folder"] = bad.into()).unwrap_err().field, "note_layout.folder", "{bad:?}");
            assert_eq!(contact(&|v| v["subfolder"] = bad.into()).unwrap_err().field, "note_layout.subfolder", "{bad:?}");
        }
        contact(&|v| v["folder"] = "Zammad-Kontakte/Sub".into()).unwrap();
        // the main family may be named, and a second one with the same name is refused
        let mut m = families(serde_json::json!({"family": "contact", "identity_keys": ["zammad-user-id"]}));
        m.note_layout.as_mut().unwrap().family = Some("contact".into());
        assert_eq!(m.validate().unwrap_err().field, "manifest.note_layouts.family");
    }

    // spec: EXT-111
    #[test]
    fn ext_111_a_family_without_hash_key_or_block_info_is_valid_and_has_no_fingerprint_and_no_sections() {
        let m = families(serde_json::json!({"family": "contact", "identity_keys": ["zammad-user-id"], "owned_keys": ["emails"]}));
        m.validate().unwrap();
        let l = &m.note_layouts[0];
        assert!(l.hash_key.is_none() && l.block_info.is_none());
        let v = serde_json::to_value(l).unwrap();
        assert!(v.get("hash_key").is_none() && v.get("block_info").is_none(), "nothing is written for what is not there");
        // a fingerprint key that is another job's is still refused, and a block info is still checked when it is there
        let mut bad = m.clone();
        bad.note_layouts[0].hash_key = Some("zammad-user-id".into());
        assert_eq!(bad.validate().unwrap_err().field, "note_layout");
        let mut bad = m;
        bad.note_layouts[0].block_info = Some("a b".into());
        assert_eq!(bad.validate().unwrap_err().field, "note_layout.block_info");
    }

    // spec: EXT-111
    #[test]
    fn ext_111_a_leading_union_key_must_be_an_owned_key() {
        let with = |keys: serde_json::Value, extra: &dyn Fn(&mut serde_json::Value)| {
            let mut v = serde_json::json!({"family": "contact", "identity_keys": ["zammad-user-id"], "owned_keys": ["emails"], "owned_prefixes": ["zammad-"], "leading_union_keys": keys});
            extra(&mut v);
            families(v).validate()
        };
        with(serde_json::json!(["emails"]), &|_| {}).unwrap();
        with(serde_json::json!(["zammad-emails"]), &|_| {}).unwrap();
        assert_eq!(with(serde_json::json!(["phone"]), &|_| {}).unwrap_err().field, "note_layout.leading_union_keys", "not owned");
        assert_eq!(with(serde_json::json!(["emails"]), &|v| v["union_keys"] = serde_json::json!(["emails"])).unwrap_err().field, "note_layout.leading_union_keys", "two merge rules");
        assert_eq!(with(serde_json::json!(["emails"]), &|v| v["prefix_lists"] = serde_json::json!([{"key": "emails", "prefix": "x/"}])).unwrap_err().field, "note_layout.leading_union_keys");
        assert_eq!(with(serde_json::json!(["a b"]), &|_| {}).unwrap_err().field, "note_layout.leading_union_keys");
    }

    // spec: EXT-121
    #[test]
    fn ext_121_a_via_filter_names_another_family_of_the_manifest_that_owns_the_keys_it_reads() {
        let with = |f: &dyn Fn(&mut serde_json::Value)| {
            let mut v = serde_json::json!({
                "id": "zammad", "version": "1", "protocol": {"min": "1.0", "max": "1.1"},
                "note_layout": {"identity_keys": ["zammad-id"], "hash_key": "zammad-hash", "block_info": "zammad-article", "owned_keys": ["customer", "group"],
                    "view": {"group_key": "group", "filters": [{"keys": ["department"], "label": "Department", "kind": "choice", "via": {"key": "customer", "family": "contact"}}]}},
                "note_layouts": [{"family": "contact", "identity_keys": ["zammad-user-id"], "owned_keys": ["department"]}]
            });
            f(&mut v);
            serde_json::from_value::<crate::v1::Manifest>(v).unwrap().validate()
        };
        with(&|_| {}).unwrap();
        let field = |f: &dyn Fn(&mut serde_json::Value)| with(f).unwrap_err().field;
        assert_eq!(field(&|v| v["note_layouts"][0]["family"] = "people".into()), "note_layout.view.filters.via.family", "a family the manifest does not declare");
        assert_eq!(field(&|v| v["note_layouts"][0]["owned_keys"] = serde_json::json!(["phone"])), "note_layout.view.filters.keys", "a key the other family does not own");
        assert_eq!(field(&|v| v["note_layout"]["view"]["filters"][0]["via"]["family"] = "default".into()), "note_layout.view.filters.via.family", "the family itself");
        // a view in a second family is checked against the declared families too
        assert_eq!(
            field(&|v| {
                v["note_layouts"][0]["owned_keys"] = serde_json::json!(["department", "g"]);
                v["note_layouts"][0]["view"] = serde_json::json!({"group_key": "g", "filters": [{"keys": ["x"], "label": "X", "kind": "tag", "via": {"key": "g", "family": "ghost"}}]});
            }),
            "note_layout.view.filters.via.family"
        );
    }

    // spec: EXT-096
    #[test]
    fn ext_096_key_names_and_registry_names_are_plain() {
        for ok in ["zammad-id", "number", "a_b.c", "A1"] {
            assert!(check_key("k", ok).is_ok(), "{ok}");
        }
        for bad in ["", "a b", "a:b", "a\nb", "a/b", "ä", ".x", &"k".repeat(MAX_KEY_NAME + 1)] {
            assert!(check_key("k", bad).is_err(), "{bad:?}");
        }
        assert!(check_registry_name("k", "sync-device").is_ok());
        assert!(check_registry_name("k", "Salt").is_err());
    }

    #[test]
    fn ext_005_the_small_messages_are_checked() {
        let n = Notify { account: "a".into(), item: "i".into(), urgency: Urgency::Low, group: Some(String::new()) };
        assert_eq!(n.validate().unwrap_err().field, "notify.group");
        assert!(TaskProgress { key: String::new(), label: "l".into(), step: None, cancellable: false }.validate().is_err());
        assert!(Usage { id: "u".into(), label: "l".repeat(MAX_TEXT + 1), bytes: 1, retention: false }.validate().is_err());
        assert!(Usage { id: "u".into(), label: "l".into(), bytes: 1, retention: false }.validate().is_ok());
        assert!(Account { id: String::new(), display: "x".into(), status: crate::v1::AccountStatus::Ok, login: None }.validate().is_err());
        let col = Collection {
            id: "c".into(),
            account: "a".into(),
            kind: crate::v1::CollectionKind::Feed,
            name: "n".into(),
            parent: Some(String::new()),
            counts: Default::default(),
            caps: Default::default(),
            sync_token: None,
            color: None,
            url: None,
        };
        assert_eq!(col.validate().unwrap_err().field, "collection.parent");
        // spec: EXT-192: the colour is #RRGGBB, the address has no control character, a version is an id
        let ok = Collection { parent: None, ..col };
        assert!(Collection { color: Some("#336699".into()), url: Some("https://dav.example/c/".into()), ..ok.clone() }.validate().is_ok());
        for c in ["336699", "#33669", "#33669g", "red"] {
            assert_eq!(Collection { color: Some(c.into()), ..ok.clone() }.validate().unwrap_err().field, "collection.color", "{c}");
        }
        assert_eq!(Collection { url: Some("https://x/\n".into()), ..ok }.validate().unwrap_err().field, "collection.url");
        let mut it = item("i");
        it.envelope.version = Some(String::new());
        assert_eq!(it.validate().unwrap_err().field, "item.envelope.version");
        it.envelope.version = Some("\"e1\"".into());
        assert!(it.validate().is_ok());
    }
}
