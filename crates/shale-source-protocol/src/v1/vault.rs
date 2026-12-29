//! `vault/propose` (EXT-020, EXT-057): an extension never writes into the vault; it proposes a note and the host's
//! import pipeline decides. The params carry no path: the host puts the note below the extension's folder of the
//! addons folder (ADR-0058), in the dated layout, with its own path checks.

use super::layout::MAX_FAMILY_NAME;
use super::layout::{LayoutKey, LayoutProposal, MAX_KEYS};
use crate::validate::{check_id, check_key, check_len, check_registry_name, check_text, fail, Validate, ValidationError, MAX_ENTRIES, MAX_SMALL_LIST, MAX_TEXT};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A `family` of a request: a registry name (EXT-112).
fn check_family(family: &Option<String>) -> Result<(), ValidationError> {
    if let Some(f) = family {
        check_registry_name("vault.family", f)?;
        check_text("vault.family", f, MAX_FAMILY_NAME)?;
    }
    Ok(())
}

/// The longest note text a proposal may carry, in bytes (a message is one line of at most 1 MiB).
pub const MAX_PROPOSE_TEXT: usize = 512 * 1024;

/// The params of `vault/propose`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultPropose {
    pub account: String,
    /// The extension's own id of what it proposes; proposing the same id again replaces that note.
    pub id: String,
    /// With a `layout` this is empty: the layout carries its own title.
    #[serde(default)]
    pub title: String,
    /// The note's Markdown text. With a `layout` this is empty.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Milliseconds since the Unix epoch; the note is filed in this month. None: now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<i64>,
    /// A free subfolder below the extension's folder; the host checks it like any folder name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Feature `vault-layout` (EXT-096): the owned parts of a note the host merges into the person's note. With it
    /// `title`, `text`, `tags`, `time` and `folder` are not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<LayoutProposal>,
    /// Feature `vault-families` (EXT-112): the declared family the note is of; none: the main family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
}

open_enum! {
    ProposeStatus {
        /// Accepted; the host writes it when the vault is next at hand.
        Queued = "queued",
        /// Accepted but held: the person has not allowed this extension to write yet (EXT-033).
        Waiting = "waiting",
    }
}

/// The result of `vault/propose`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultProposed {
    pub status: ProposeStatus,
    /// Feature `vault-layout`: the notes of the person's own edits the host kept as a copy (EXT-098).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub conflicts: u32,
    /// Feature `vault-layout`: the files the host did not save because they repeat an earlier one (EXT-101).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub files_skipped: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Validate for VaultPropose {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("vault.account", &self.account)?;
        check_id("vault.id", &self.id)?;
        check_family(&self.family)?;
        if let Some(l) = &self.layout {
            if !(self.title.is_empty() && self.text.is_empty() && self.tags.is_empty() && self.time.is_none() && self.folder.is_none()) {
                return Err(fail("vault.layout", "comes with a title, text, tags, time or folder of its own"));
            }
            return l.validate();
        }
        if self.title.trim().is_empty() {
            return Err(ValidationError { field: "vault.title".into(), reason: "is empty".into() });
        }
        if self.family.is_some() {
            return Err(fail("vault.family", "is for a layout note only"));
        }
        check_text("vault.title", &self.title, MAX_TEXT)?;
        check_text("vault.text", &self.text, MAX_PROPOSE_TEXT)?;
        check_len("vault.tags", self.tags.len(), MAX_SMALL_LIST)?;
        self.tags.iter().try_for_each(|t| check_text("vault.tags", t, MAX_TEXT))?;
        if let Some(f) = &self.folder {
            check_text("vault.folder", f, MAX_TEXT)?;
        }
        Ok(())
    }
}

/// The params of `vault/list` (feature `vault-retire`, EXT-102): the notes of the add-on's account. A page of the
/// answer ends with `next`, which the add-on sends back as `cursor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultList {
    pub account: String,
    /// Feature `vault-families` (EXT-112): the declared family the note is of; none: the main family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// One note in the answer of `vault/list`: its identity keys and the list keys of the layout, and its dates. Never any
/// text, and no section ids or digests (EXT-102).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedNote {
    pub keys: Vec<LayoutKey>,
    /// Milliseconds since the Unix epoch, from the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<i64>,
}

/// The result of `vault/list`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VaultListed {
    #[serde(default)]
    pub notes: Vec<ListedNote>,
    /// More notes are waiting: the cursor for the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

open_enum! {
    /// What `vault/retire` does with a note (EXT-102).
    RetireMode {
        /// The note and its files folder go to the vault's trash, a file another note links to to `addons/shared/`.
        Trash = "trash",
        /// The owned parts are merged from `text`, the pairs are applied to the whole note, the links to files go.
        Replace = "replace",
    }
}

/// The params of `vault/retire` (feature `vault-retire`, EXT-102): the only way an add-on removes anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultRetire {
    pub account: String,
    /// Feature `vault-families` (EXT-112): the declared family the note is of; none: the main family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// The item id, the value of the note's identity key.
    pub id: String,
    pub mode: RetireMode,
    /// For `replace`: the anonymized owned parts, in the shape of a proposal (without name and month).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<LayoutProposal>,
    /// For `replace`: `[from, to]` pairs the host applies to the person's part too, longest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replace_pairs: Vec<[String; 2]>,
}

/// The result of `vault/retire`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultRetired {
    /// The host found the note and acted; false when it has no such note (nothing is an error).
    #[serde(default)]
    pub found: bool,
}

/// The longest value of `vault/state`, as JSON text, in bytes.
pub const MAX_STATE_VALUE: usize = 4 * 1024;

/// The params of `vault/state` (feature `vault-state`, EXT-103): small values the host keeps per vault, under
/// `addons.<id>` in the vault's `.shale/settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum VaultState {
    Get {
        key: String,
    },
    Set {
        key: String,
        value: Value,
    },
    #[serde(other)]
    Unknown,
}

/// The result of `vault/state`: the value of a `get` (none when the key is not set); empty for a `set`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VaultStateValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

impl Validate for VaultList {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("vault.account", &self.account)?;
        check_family(&self.family)?;
        if let Some(c) = &self.cursor {
            check_text("vault.cursor", c, MAX_TEXT)?;
        }
        Ok(())
    }
}

impl Validate for VaultListed {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("vault.notes", self.notes.len(), MAX_ENTRIES)?;
        for n in &self.notes {
            check_len("vault.notes.keys", n.keys.len(), MAX_KEYS)?;
            for k in &n.keys {
                check_key("vault.notes.keys", &k.key)?;
                k.value.validate()?;
            }
        }
        if let Some(c) = &self.next {
            check_text("vault.next", c, MAX_TEXT)?;
        }
        Ok(())
    }
}

impl Validate for VaultRetire {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("vault.account", &self.account)?;
        check_id("vault.id", &self.id)?;
        check_family(&self.family)?;
        check_len("vault.replace_pairs", self.replace_pairs.len(), MAX_ENTRIES)?;
        for [from, to] in &self.replace_pairs {
            if from.is_empty() {
                return Err(fail("vault.replace_pairs", "has an empty `from`"));
            }
            check_text("vault.replace_pairs", from, MAX_TEXT)?;
            check_text("vault.replace_pairs", to, MAX_TEXT)?;
        }
        match &self.mode {
            RetireMode::Trash if self.text.is_some() || !self.replace_pairs.is_empty() => Err(fail("vault.mode", "trash carries no text and no pairs")),
            RetireMode::Trash => Ok(()),
            RetireMode::Replace => match &self.text {
                Some(t) => t.validate_parts(),
                None => Err(fail("vault.text", "replace needs the anonymized parts")),
            },
            RetireMode::Other(m) => Err(fail("vault.mode", format!("{m:?} is not a mode of this protocol version"))),
        }
    }
}

impl Validate for VaultState {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            VaultState::Get { key } => check_registry_name("vault.state.key", key),
            VaultState::Set { key, value } => {
                check_registry_name("vault.state.key", key)?;
                check_text("vault.state.value", &value.to_string(), MAX_STATE_VALUE)
            }
            VaultState::Unknown => Err(fail("vault.state", "is not an operation of this protocol version")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn propose() -> VaultPropose {
        VaultPropose { account: "a".into(), id: "t1".into(), title: "Ticket 1".into(), text: "Body".into(), tags: vec!["x".into()], time: Some(1), folder: Some("Open".into()), layout: None, family: None }
    }

    #[test]
    fn ext_057_a_proposal_round_trips_and_has_no_path_field() {
        let p = propose();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(serde_json::from_value::<VaultPropose>(v.clone()).unwrap(), p);
        assert!(v.get("path").is_none());
        // a path the extension sends anyway is dropped, never kept
        let p2: VaultPropose = serde_json::from_value(json!({"account": "a", "id": "i", "title": "t", "text": "x", "path": "../../etc"})).unwrap();
        assert!(!serde_json::to_string(&p2).unwrap().contains("etc"));
        assert_eq!(ProposeStatus::Waiting.as_str(), "waiting");
        assert_eq!(serde_json::from_value::<VaultProposed>(json!({"status": "later"})).unwrap().status, ProposeStatus::Other("later".into()));
    }

    #[test]
    fn ext_057_a_proposal_is_checked_for_size_and_shape() {
        propose().validate().unwrap();
        assert!(VaultPropose { title: "  ".into(), ..propose() }.validate().is_err());
        assert!(VaultPropose { id: String::new(), ..propose() }.validate().is_err());
        assert!(VaultPropose { text: "x".repeat(MAX_PROPOSE_TEXT + 1), ..propose() }.validate().is_err());
        assert!(VaultPropose { tags: vec!["t".into(); MAX_SMALL_LIST + 1], ..propose() }.validate().is_err());
    }

    fn layout_proposal() -> LayoutProposal {
        LayoutProposal { name: "10042 Printer".into(), month: "2026-11".into(), title: "Printer".into(), ..LayoutProposal::default() }
    }

    // spec: EXT-096
    #[test]
    fn ext_096_a_layout_proposal_rides_in_vault_propose_and_replaces_title_and_text() {
        let p = VaultPropose { title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(layout_proposal()), family: None, ..propose() };
        p.validate().unwrap();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["layout"]["month"], json!("2026-11"));
        assert_eq!(serde_json::from_value::<VaultPropose>(v).unwrap(), p);
        // a 1.0 proposal has no layout and is unchanged on the wire
        assert!(serde_json::to_value(propose()).unwrap().get("layout").is_none());
        // the old checks still apply without a layout
        assert!(VaultPropose { title: String::new(), ..propose() }.validate().is_err());
        for bad in [
            VaultPropose { title: "t".into(), ..p.clone() },
            VaultPropose { text: "t".into(), ..p.clone() },
            VaultPropose { tags: vec!["t".into()], ..p.clone() },
            VaultPropose { time: Some(1), ..p.clone() },
            VaultPropose { folder: Some("f".into()), ..p.clone() },
            VaultPropose { layout: Some(LayoutProposal { month: "2026-99".into(), ..layout_proposal() }), ..p.clone() },
        ] {
            assert!(bad.validate().is_err());
        }
    }

    // spec: EXT-098, EXT-101
    #[test]
    fn ext_098_the_result_counts_conflicts_and_skipped_files_and_a_1_0_result_is_unchanged() {
        let r = VaultProposed { status: ProposeStatus::Queued, conflicts: 1, files_skipped: 2 };
        assert_eq!(serde_json::to_value(&r).unwrap(), json!({"status": "queued", "conflicts": 1, "files_skipped": 2}));
        assert_eq!(serde_json::from_value::<VaultProposed>(serde_json::to_value(&r).unwrap()).unwrap(), r);
        let plain = VaultProposed { status: ProposeStatus::Queued, conflicts: 0, files_skipped: 0 };
        assert_eq!(serde_json::to_value(&plain).unwrap(), json!({"status": "queued"}));
        assert_eq!(serde_json::from_value::<VaultProposed>(json!({"status": "queued"})).unwrap(), plain);
    }

    // spec: EXT-102
    #[test]
    fn ext_102_vault_list_has_keys_and_dates_and_no_text_and_pages() {
        let l = VaultList { account: "a".into(), family: None, cursor: None };
        l.validate().unwrap();
        assert_eq!(serde_json::to_value(&l).unwrap(), json!({"account": "a"}));
        assert_eq!(serde_json::from_value::<VaultList>(json!({"account": "a", "cursor": "c2", "x": 1})).unwrap().cursor.as_deref(), Some("c2"));
        let r = VaultListed {
            notes: vec![ListedNote {
                keys: vec![LayoutKey { key: "zammad-id".into(), value: super::super::KeyValue::Quoted("42".into()) }, LayoutKey { key: "zammad-queries".into(), value: super::super::KeyValue::List(vec!["mine".into()]) }],
                created: Some(1),
                modified: Some(2),
            }],
            next: Some("c3".into()),
        };
        r.validate().unwrap();
        assert_eq!(serde_json::from_value::<VaultListed>(serde_json::to_value(&r).unwrap()).unwrap(), r);
        let keys: Vec<String> = serde_json::to_value(&r.notes[0]).unwrap().as_object().unwrap().keys().cloned().collect();
        assert!(!keys.iter().any(|k| ["text", "body", "sections", "digest", "hash"].contains(&k.as_str())), "no text, no section state: {keys:?}");
        assert_eq!(serde_json::from_value::<VaultListed>(json!({})).unwrap(), VaultListed::default());
        let mut bad = r.clone();
        bad.notes[0].keys[0].key = "a b".into();
        assert!(bad.validate().is_err());
        let mut bad = r.clone();
        bad.notes[0].keys[0].value = super::super::KeyValue::Unknown;
        assert!(bad.validate().is_err());
        assert!(VaultListed { notes: vec![r.notes[0].clone(); MAX_ENTRIES + 1], next: None }.validate().is_err());
        assert!(VaultList { account: String::new(), family: None, cursor: None }.validate().is_err());
        assert!(VaultList { cursor: Some("c".repeat(MAX_TEXT + 1)), ..l }.validate().is_err());
    }

    // spec: EXT-102
    #[test]
    fn ext_102_vault_retire_trash_and_replace_round_trip_and_are_checked() {
        let trash = VaultRetire { account: "a".into(), id: "42".into(), family: None, mode: RetireMode::Trash, text: None, replace_pairs: vec![] };
        trash.validate().unwrap();
        assert_eq!(serde_json::to_value(&trash).unwrap(), json!({"account": "a", "id": "42", "mode": "trash"}));
        let replace = VaultRetire {
            mode: RetireMode::Replace,
            text: Some(LayoutProposal { title: "Anonymized".into(), ..LayoutProposal::default() }),
            replace_pairs: vec![["Ann Example".into(), "Person-1a2b3c".into()], ["ann@example.org".into(), "Person-1a2b3c".into()]],
            ..trash.clone()
        };
        replace.validate().unwrap();
        let v = serde_json::to_value(&replace).unwrap();
        assert_eq!(v["replace_pairs"][0], json!(["Ann Example", "Person-1a2b3c"]));
        assert_eq!(serde_json::from_value::<VaultRetire>(v).unwrap(), replace);
        assert_eq!(serde_json::from_value::<VaultRetire>(json!({"account": "a", "id": "i", "mode": "shred"})).unwrap().mode, RetireMode::Other("shred".into()));
        assert_eq!((RetireMode::Trash.as_str(), RetireMode::Replace.as_str()), ("trash", "replace"));
        assert!(serde_json::from_value::<VaultRetired>(json!({})).unwrap() == VaultRetired { found: false });
        assert!(serde_json::from_value::<VaultRetired>(serde_json::to_value(VaultRetired { found: true }).unwrap()).unwrap().found);
        // refusals
        assert!(VaultRetire { mode: RetireMode::Other("shred".into()), ..trash.clone() }.validate().is_err());
        assert!(VaultRetire { replace_pairs: vec![["a".into(), "b".into()]], ..trash.clone() }.validate().is_err(), "trash has no pairs");
        assert!(VaultRetire { text: Some(LayoutProposal::default()), ..trash.clone() }.validate().is_err(), "trash has no text");
        assert!(VaultRetire { text: None, ..replace.clone() }.validate().is_err(), "replace needs text");
        assert!(VaultRetire { replace_pairs: vec![[String::new(), "x".into()]], ..replace.clone() }.validate().is_err());
        assert!(VaultRetire { replace_pairs: vec![["x".repeat(MAX_TEXT + 1), "x".into()]], ..replace.clone() }.validate().is_err());
        assert!(VaultRetire { replace_pairs: vec![["a".into(), "b".into()]; MAX_ENTRIES + 1], ..replace.clone() }.validate().is_err());
        assert!(VaultRetire { id: String::new(), ..trash.clone() }.validate().is_err());
        assert!(VaultRetire { account: String::new(), ..trash }.validate().is_err());
        let mut broken = replace;
        broken.text.as_mut().unwrap().sections.push(super::super::LayoutSection {
            id: "s".into(),
            heading: "h".into(),
            block: vec![],
            body: super::super::SectionBody { kind: super::super::BodyKind::Text, text: String::new() },
            callout: None,
        });
        assert!(broken.validate().is_err(), "the parts of the text are checked like a proposal's");
    }

    // spec: EXT-103
    #[test]
    fn ext_103_vault_state_get_and_set_round_trip_and_are_checked() {
        let get = VaultState::Get { key: "sync-device".into() };
        let set = VaultState::Set { key: "salt".into(), value: json!("a1b2") };
        assert_eq!(serde_json::to_value(&get).unwrap(), json!({"op": "get", "key": "sync-device"}));
        assert_eq!(serde_json::to_value(&set).unwrap(), json!({"op": "set", "key": "salt", "value": "a1b2"}));
        for m in [get, set] {
            m.validate().unwrap();
            assert_eq!(serde_json::from_value::<VaultState>(serde_json::to_value(&m).unwrap()).unwrap(), m);
        }
        assert_eq!(serde_json::from_value::<VaultState>(json!({"op": "delete", "key": "k"})).unwrap(), VaultState::Unknown);
        assert!(VaultState::Unknown.validate().is_err());
        for key in ["", "Upper", "a b", "a/b", "../x", ".hidden", &"k".repeat(65)] {
            assert!(VaultState::Get { key: key.into() }.validate().is_err(), "{key:?}");
        }
        assert!(VaultState::Set { key: "k".into(), value: json!("x".repeat(MAX_STATE_VALUE)) }.validate().is_err());
        VaultState::Set { key: "k".into(), value: json!(1_700_000_000_000_i64) }.validate().unwrap();
        let r = VaultStateValue { value: Some(json!("dev1")) };
        assert_eq!(serde_json::from_value::<VaultStateValue>(serde_json::to_value(&r).unwrap()).unwrap(), r);
        assert_eq!(serde_json::to_value(VaultStateValue::default()).unwrap(), json!({}));
    }

    // spec: EXT-112
    #[test]
    fn ext_112_propose_list_and_retire_name_a_family_and_none_means_the_main_family() {
        let some = Some("contact".to_string());
        let p = VaultPropose { title: String::new(), text: String::new(), tags: vec![], time: None, folder: None, layout: Some(layout_proposal()), family: some.clone(), ..propose() };
        p.validate().unwrap();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["family"], json!("contact"));
        assert_eq!(serde_json::from_value::<VaultPropose>(v).unwrap(), p);
        let none = VaultPropose { family: None, ..p.clone() };
        assert!(serde_json::to_value(&none).unwrap().get("family").is_none(), "no family on the wire means the main family");
        let list = VaultList { account: "a".into(), family: some.clone(), cursor: None };
        list.validate().unwrap();
        assert_eq!(serde_json::to_value(&list).unwrap(), json!({"account": "a", "family": "contact"}));
        assert_eq!(serde_json::from_value::<VaultList>(json!({"account": "a"})).unwrap().family, None);
        let retire = VaultRetire { account: "a".into(), id: "42".into(), family: some, mode: RetireMode::Trash, text: None, replace_pairs: vec![] };
        retire.validate().unwrap();
        assert_eq!(serde_json::to_value(&retire).unwrap(), json!({"account": "a", "id": "42", "family": "contact", "mode": "trash"}));
        // a family is a registry name, and a note that is no layout note has none
        for bad in ["Contact", "", "a b", &"x".repeat(33)] {
            let f = Some(bad.to_string());
            assert_eq!(VaultPropose { family: f.clone(), ..p.clone() }.validate().unwrap_err().field, "vault.family", "{bad:?}");
            assert_eq!(VaultList { family: f.clone(), ..list.clone() }.validate().unwrap_err().field, "vault.family");
            assert_eq!(VaultRetire { family: f, ..retire.clone() }.validate().unwrap_err().field, "vault.family");
        }
        assert_eq!(VaultPropose { family: Some("contact".into()), ..propose() }.validate().unwrap_err().field, "vault.family");
    }
}
