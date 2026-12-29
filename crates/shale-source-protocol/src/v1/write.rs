//! Writes with an expected version, the typed answer to them, and the discovery of collections (EXT-192, #1023). These are
//! the params and the results of `invoke` for the actions [`ACTION_PUT`], [`ACTION_DELETE`] and [`ACTION_COLLECTIONS`]; the wire
//! method stays `invoke` (EXT-013), so nothing of the method set changes. Each is behind a hello feature (see `feature`).

use super::model::{Collection, Payload};
use crate::validate::{check_id, check_text, fail, Validate, ValidationError, MAX_ENTRIES, MAX_ID, MAX_TEXT};
use serde::{Deserialize, Serialize};

/// The action of `invoke` that creates or changes an item (feature `item-write`): its params are [`PutParams`].
pub const ACTION_PUT: &str = "put";
/// The action of `invoke` that removes an item (feature `item-write`): its params are [`DeleteParams`].
pub const ACTION_DELETE: &str = "delete";
/// The action of `invoke` that lists the collections of an account (feature `collection-discovery`): the answer is
/// [`CollectionsResult`].
pub const ACTION_COLLECTIONS: &str = "collections";

/// The longest text of an item to write, in bytes (an iCalendar or vCard text; the host's own cap for a file is 32 MiB, a single
/// item is far smaller).
pub const MAX_WRITE_BYTES: usize = 4 << 20;

/// The params of the action `put`: create (no `id`) or change (an `id`) one item of a collection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PutParams {
    pub collection: String,
    /// The item's id; none creates a new item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The item's data: `Payload::Icalendar(text)` or `Payload::Vcard(text)`.
    pub payload: Payload,
    /// The `version` the host read; the write is done only while the item still has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_version: Option<String>,
    /// The item's data as the host read it, for a source that gives no versions: the add-on compares it with what the source
    /// has now and answers `conflict` when they differ (CAL-016).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

/// The params of the action `delete`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteParams {
    pub collection: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

open_enum! {
    /// Why a write found the item not as the host read it (EXT-192).
    ConflictKind {
        /// The item is not what was read: another version, or other data when the source has no versions.
        Changed = "changed",
        /// The item is not there (any more).
        Gone = "gone",
        /// A new item whose id is taken.
        Exists = "exists",
    }
}

/// The answer to `put` and `delete` (EXT-192), tagged by `result`. An answer this version does not know is `Unknown`, which the
/// host treats as an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum WriteResult {
    /// The write is done: the item's id and, when the source sent one, its new version.
    Done {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    /// The item is not as the host read it; nothing was written.
    Conflict {
        kind: ConflictKind,
        /// The item's version now, when it is known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current_version: Option<String>,
    },
    /// The answer was lost and the write may or may not have been done; what could be settled has been.
    Unsure {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
    },
    /// The source said no, in words for the person.
    Refused { reason: String },
    #[serde(other)]
    Unknown,
}

/// The answer to the action `collections`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CollectionsResult {
    #[serde(default)]
    pub collections: Vec<Collection>,
}

/// The longest version, in bytes.
pub const MAX_VERSION: usize = MAX_ID;

fn check_version(field: &str, v: &Option<String>) -> Result<(), ValidationError> {
    match v {
        Some(v) if v.is_empty() => Err(fail(field, "is empty")),
        Some(v) if v.len() > MAX_VERSION || v.chars().any(char::is_control) => Err(fail(field, format!("is longer than {MAX_VERSION} bytes or has a control character"))),
        _ => Ok(()),
    }
}

fn check_data(field: &str, p: &Payload) -> Result<(), ValidationError> {
    match p {
        Payload::Icalendar(t) | Payload::Vcard(t) if t.trim().is_empty() => Err(fail(field, "is empty")),
        Payload::Icalendar(t) | Payload::Vcard(t) if t.len() > MAX_WRITE_BYTES => Err(fail(field, format!("is more than {MAX_WRITE_BYTES} bytes"))),
        Payload::Icalendar(_) | Payload::Vcard(_) => Ok(()),
        _ => Err(fail(field, "is not an iCalendar or vCard text")),
    }
}

impl Validate for PutParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("put.collection", &self.collection)?;
        if let Some(id) = &self.id {
            check_id("put.id", id)?;
        }
        check_version("put.expected_version", &self.expected_version)?;
        check_data("put.payload", &self.payload)?;
        if self.id.is_none() && self.expected_version.is_some() {
            return Err(fail("put.expected_version", "a new item has no version to expect"));
        }
        if let Some(b) = &self.before {
            check_text("put.before", b, MAX_WRITE_BYTES)?;
        }
        Ok(())
    }
}

impl Validate for DeleteParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("delete.collection", &self.collection)?;
        check_id("delete.id", &self.id)?;
        check_version("delete.expected_version", &self.expected_version)?;
        if let Some(b) = &self.before {
            check_text("delete.before", b, MAX_WRITE_BYTES)?;
        }
        Ok(())
    }
}

impl Validate for WriteResult {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            WriteResult::Done { id, version } => {
                check_id("write.id", id)?;
                check_version("write.version", version)
            }
            WriteResult::Conflict { kind, current_version } => {
                if matches!(kind, ConflictKind::Other(k) if k.is_empty() || k.len() > MAX_ID) {
                    return Err(fail("write.kind", "names no kind of conflict"));
                }
                check_version("write.current_version", current_version)
            }
            WriteResult::Unsure { reason } => check_text("write.reason", reason, MAX_TEXT),
            WriteResult::Refused { reason } => {
                if reason.trim().is_empty() {
                    return Err(fail("write.reason", "is empty"));
                }
                check_text("write.reason", reason, MAX_TEXT)
            }
            WriteResult::Unknown => Err(fail("write.result", "is not an answer of this protocol version")),
        }
    }
}

impl Validate for CollectionsResult {
    fn validate(&self) -> Result<(), ValidationError> {
        crate::validate::check_len("collections", self.collections.len(), MAX_ENTRIES)?;
        self.collections.iter().try_for_each(Validate::validate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn round_trip<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
        let text = serde_json::to_string(v).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), v, "{text}");
    }

    fn put() -> PutParams {
        PutParams { collection: "work".into(), id: Some("a.ics".into()), payload: Payload::Icalendar("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n".into()), expected_version: Some("\"e1\"".into()), before: None }
    }

    // spec: EXT-192
    #[test]
    fn ext_192_put_and_delete_params_round_trip_and_a_bare_one_has_only_what_it_needs() {
        round_trip(&put());
        round_trip(&PutParams { before: Some("BEGIN:VCALENDAR".into()), ..put() });
        round_trip(&DeleteParams { collection: "work".into(), id: "a.ics".into(), expected_version: Some("v".into()), before: None });
        let create = PutParams { id: None, expected_version: None, ..put() };
        let v = serde_json::to_value(&create).unwrap();
        assert_eq!(v, json!({"collection": "work", "payload": {"type": "icalendar", "data": "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n"}}));
        let d: DeleteParams = serde_json::from_value(json!({"collection": "c", "id": "i", "future": 1})).unwrap();
        assert_eq!((d.expected_version, d.before), (None, None));
        assert_eq!((ACTION_PUT, ACTION_DELETE, ACTION_COLLECTIONS), ("put", "delete", "collections"));
    }

    // spec: EXT-192
    #[test]
    fn ext_192_every_write_answer_is_typed_and_round_trips() {
        for r in [
            WriteResult::Done { id: "a.ics".into(), version: Some("\"e2\"".into()) },
            WriteResult::Done { id: "a.ics".into(), version: None },
            WriteResult::Conflict { kind: ConflictKind::Changed, current_version: Some("\"e3\"".into()) },
            WriteResult::Conflict { kind: ConflictKind::Gone, current_version: None },
            WriteResult::Conflict { kind: ConflictKind::Exists, current_version: None },
            WriteResult::Unsure { reason: "the connection was lost".into() },
            WriteResult::Refused { reason: "this calendar is read-only".into() },
        ] {
            round_trip(&r);
            r.validate().unwrap();
        }
        assert_eq!(serde_json::to_value(WriteResult::Conflict { kind: ConflictKind::Exists, current_version: None }).unwrap(), json!({"result": "conflict", "kind": "exists"}));
        assert_eq!(serde_json::to_value(WriteResult::Done { id: "i".into(), version: None }).unwrap(), json!({"result": "done", "id": "i"}));
        assert_eq!(serde_json::to_value(WriteResult::Unsure { reason: String::new() }).unwrap(), json!({"result": "unsure"}));
    }

    // spec: EXT-192
    #[test]
    fn ext_192_an_unknown_result_is_unknown_and_an_unknown_conflict_kind_is_other() {
        let r: WriteResult = serde_json::from_value(json!({"result": "teleported", "id": "x"})).unwrap();
        assert_eq!(r, WriteResult::Unknown);
        assert!(r.validate().is_err(), "the host takes an answer it does not know for an error");
        let c: WriteResult = serde_json::from_value(json!({"result": "conflict", "kind": "locked"})).unwrap();
        assert_eq!(c, WriteResult::Conflict { kind: ConflictKind::Other("locked".into()), current_version: None });
        c.validate().unwrap();
        assert!(WriteResult::Conflict { kind: ConflictKind::Other(String::new()), current_version: None }.validate().is_err());
    }

    // spec: EXT-192
    #[test]
    fn ext_192_the_checks_refuse_an_empty_id_a_long_version_an_empty_payload_and_a_new_item_with_a_version() {
        put().validate().unwrap();
        let bad = |p: PutParams| p.validate().unwrap_err().field;
        assert_eq!(bad(PutParams { collection: String::new(), ..put() }), "put.collection");
        assert_eq!(bad(PutParams { id: Some(String::new()), ..put() }), "put.id");
        assert_eq!(bad(PutParams { expected_version: Some("v".repeat(MAX_VERSION + 1)), ..put() }), "put.expected_version");
        assert_eq!(bad(PutParams { expected_version: Some(String::new()), ..put() }), "put.expected_version");
        assert_eq!(bad(PutParams { payload: Payload::Icalendar("  ".into()), ..put() }), "put.payload");
        assert_eq!(bad(PutParams { payload: Payload::Vcard("x".repeat(MAX_WRITE_BYTES + 1)), ..put() }), "put.payload");
        assert_eq!(bad(PutParams { payload: Payload::Post(json!(1)), ..put() }), "put.payload");
        assert_eq!(bad(PutParams { id: None, ..put() }), "put.expected_version");
        assert_eq!(bad(PutParams { before: Some("b".repeat(MAX_WRITE_BYTES + 1)), ..put() }), "put.before");
        let del = DeleteParams { collection: "c".into(), id: "i".into(), expected_version: None, before: None };
        del.validate().unwrap();
        assert!(DeleteParams { id: String::new(), ..del.clone() }.validate().is_err());
        assert!(DeleteParams { expected_version: Some("v\n".into()), ..del }.validate().is_err());
        assert!(WriteResult::Refused { reason: " ".into() }.validate().is_err());
        assert!(WriteResult::Done { id: String::new(), version: None }.validate().is_err());
    }

    // spec: EXT-192
    #[test]
    fn ext_192_a_collections_answer_carries_the_colour_the_address_and_the_read_only_flag() {
        let c: Collection = serde_json::from_value(json!({
            "id": "work", "account": "a", "kind": "calendar", "name": "Work", "color": "#336699", "url": "https://dav.example/cal/work/",
            "caps": {"read": true, "write": false}, "sync_token": "ctag:7"
        }))
        .unwrap();
        assert_eq!((c.color.as_deref(), c.url.as_deref(), c.caps.write), (Some("#336699"), Some("https://dav.example/cal/work/"), false));
        let r = CollectionsResult { collections: vec![c] };
        round_trip(&r);
        r.validate().unwrap();
        let bare: CollectionsResult = serde_json::from_value(json!({})).unwrap();
        assert!(bare.collections.is_empty());
    }
}
