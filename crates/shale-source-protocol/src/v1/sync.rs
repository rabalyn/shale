//! Sync (EXT-011) and the requests the host sends: `sync`, `fetch`, `invoke`, `search`.

use super::model::Item;
use crate::tzrule::Rule;
use crate::validate::{check_id, check_text, fail, Validate, ValidationError, MAX_ID, MAX_TEXT};
use serde::{Deserialize, Serialize};
use serde_json::Value;

open_enum! {
    /// How an ordered list (a timeline) changes.
    ListDiffKind {
        Insert = "insert",
        Remove = "remove",
        Move = "move",
    }
}

/// One edit of an ordered list: the item `id` is inserted at, removed from, or moved to `index`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDiff {
    pub kind: ListDiffKind,
    pub id: String,
    #[serde(default)]
    pub index: u32,
}

/// The params of the `changes` notification: a batch for one collection (EXT-011). The new token is held by the
/// extension; the host stores it and sends it back with the next `sync`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Changes {
    pub account: String,
    pub collection: String,
    #[serde(default)]
    pub upserts: Vec<Item>,
    /// Ids of the items that are gone.
    #[serde(default)]
    pub deletes: Vec<String>,
    /// The host drops what it holds for the collection before applying this batch.
    #[serde(default)]
    pub reset: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_token: Option<String>,
    /// Ordered list edits of a timeline, applied in order after the upserts and deletes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list_diffs: Vec<ListDiff>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncParams {
    pub account: String,
    pub collection: String,
    /// The token of the last batch the host stored; none means a first sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Feature `vault-state` (EXT-103): the opaque id of the vault the run is for (a hash, never a path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    /// Feature `vault-layout` (EXT-099): the computer's time zone as a POSIX TZ rule, for the times of headings and the
    /// month of a new note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// Feature `sync-confirm` (EXT-105): the person said yes to the `needs_confirm` of the earlier answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmed: bool,
}

/// The question a run puts to the person before it writes anything (EXT-105, ZAM-031): the host asks and calls `sync`
/// again with `confirmed: true` only after a yes; a no ends the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeedsConfirm {
    /// How many items the run would fetch (the seed's count).
    pub count: u64,
    /// What they are, for the question (`tickets`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
}

/// The result of `sync`, sent after the extension's `changes` notifications for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncResult {
    /// More batches are waiting: the host calls `sync` again with the latest token.
    #[serde(default)]
    pub more: bool,
    /// Feature `sync-confirm`: the run waits for the person's yes and has written nothing yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_confirm: Option<NeedsConfirm>,
}

/// The longest POSIX TZ rule, in bytes.
pub const MAX_TZ_RULE: usize = 256;

impl Validate for SyncParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("sync.account", &self.account)?;
        check_id("sync.collection", &self.collection)?;
        if let Some(t) = &self.token {
            check_text("sync.token", t, MAX_TEXT)?;
        }
        if let Some(v) = &self.vault {
            check_id("sync.vault", v)?;
            check_text("sync.vault", v, MAX_ID)?;
        }
        if let Some(z) = &self.time_zone {
            if z.len() > MAX_TZ_RULE || Rule::parse(z).is_none() {
                return Err(fail("sync.time_zone", "is not a POSIX TZ rule"));
            }
        }
        Ok(())
    }
}

impl Validate for SyncResult {
    fn validate(&self) -> Result<(), ValidationError> {
        if let Some(what) = self.needs_confirm.as_ref().and_then(|n| n.what.as_ref()) {
            check_text("sync.needs_confirm.what", what, MAX_TEXT)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchParams {
    pub account: String,
    pub collection: String,
    pub item: String,
    /// The body id of the item's `BodyRef`, or a blob name; the extension answers with a `BlobHandle`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InvokeParams {
    pub account: String,
    pub action: String,
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default)]
    pub params: Value,
}

/// The params of `search` (in the extension's own store) and `remote_search` (on the server).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchParams {
    pub account: String,
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::super::model::fixtures::item;
    use super::*;
    use serde_json::json;

    fn round_trip<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
        let text = serde_json::to_string(v).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), v, "{text}");
    }

    #[test]
    fn ext_011_changes_carry_upserts_deletes_reset_and_a_new_token() {
        let c = Changes {
            account: "a".into(),
            collection: "inbox".into(),
            upserts: vec![item("1"), item("2")],
            deletes: vec!["3".into()],
            reset: true,
            new_token: Some("t2".into()),
            list_diffs: vec![ListDiff { kind: ListDiffKind::Insert, id: "1".into(), index: 0 }, ListDiff { kind: ListDiffKind::Move, id: "2".into(), index: 4 }],
        };
        round_trip(&c);
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["new_token"], json!("t2"));
        assert_eq!(v["reset"], json!(true));
    }

    #[test]
    fn ext_011_a_bare_batch_has_defaults_and_unknown_fields_are_ignored() {
        let c: Changes = serde_json::from_value(json!({"account": "a", "collection": "c", "future": 1})).unwrap();
        assert!(c.upserts.is_empty() && c.deletes.is_empty() && !c.reset && c.new_token.is_none());
    }

    #[test]
    fn ext_011_an_unknown_list_diff_kind_is_other() {
        let d: ListDiff = serde_json::from_value(json!({"kind": "teleport", "id": "x"})).unwrap();
        assert_eq!(d.kind, ListDiffKind::Other("teleport".into()));
        assert_eq!(d.index, 0);
    }

    #[test]
    fn ext_011_the_host_requests_round_trip() {
        round_trip(&SyncParams { account: "a".into(), collection: "c".into(), token: Some("t".into()), ..SyncParams::default() });
        round_trip(&SyncResult { more: true, needs_confirm: None });
        round_trip(&FetchParams { account: "a".into(), collection: "c".into(), item: "i".into(), what: Some("b1".into()) });
        round_trip(&InvokeParams { account: "a".into(), action: "delete".into(), items: vec!["i".into()], params: json!({"hard": true}) });
        round_trip(&SearchParams { account: "a".into(), query: "q".into(), limit: Some(5) });
    }

    // spec: EXT-099, EXT-103, EXT-105
    #[test]
    fn ext_103_the_sync_params_carry_the_vault_id_the_zone_and_the_confirmation_and_a_1_0_call_is_unchanged() {
        let p = SyncParams { account: "a".into(), collection: "c".into(), token: None, vault: Some("9f2c".into()), time_zone: Some("CET-1CEST,M3.5.0,M10.5.0/3".into()), confirmed: true };
        round_trip(&p);
        p.validate().unwrap();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!((v["vault"].clone(), v["time_zone"].clone(), v["confirmed"].clone()), (json!("9f2c"), json!("CET-1CEST,M3.5.0,M10.5.0/3"), json!(true)));
        let old = SyncParams { account: "a".into(), collection: "c".into(), ..SyncParams::default() };
        assert_eq!(serde_json::to_value(&old).unwrap(), json!({"account": "a", "collection": "c"}));
        assert!(!serde_json::from_value::<SyncParams>(json!({"account": "a", "collection": "c", "future": 1})).unwrap().confirmed);
        // refusals: a zone that is not a rule, a vault id that is empty or a path-like blob of text
        for z in ["Europe/Berlin", "", "CET", &"A".repeat(MAX_TZ_RULE + 1)] {
            assert_eq!(SyncParams { time_zone: Some(z.into()), ..old.clone() }.validate().unwrap_err().field, "sync.time_zone", "{z:?}");
        }
        assert!(SyncParams { vault: Some(String::new()), ..old.clone() }.validate().is_err());
        assert!(SyncParams { vault: Some("v".repeat(MAX_ID + 1)), ..old.clone() }.validate().is_err());
        assert!(SyncParams { account: String::new(), ..old.clone() }.validate().is_err());
        assert!(SyncParams { token: Some("t".repeat(MAX_TEXT + 1)), ..old }.validate().is_err());
    }

    // spec: EXT-105
    #[test]
    fn ext_105_a_result_can_ask_for_a_confirmation() {
        let r = SyncResult { more: false, needs_confirm: Some(NeedsConfirm { count: 1200, what: Some("tickets".into()) }) };
        round_trip(&r);
        r.validate().unwrap();
        assert_eq!(serde_json::to_value(&r).unwrap()["needs_confirm"], json!({"count": 1200, "what": "tickets"}));
        assert_eq!(serde_json::to_value(SyncResult::default()).unwrap(), json!({"more": false}));
        let bare: SyncResult = serde_json::from_value(json!({"needs_confirm": {"count": 3, "x": 1}})).unwrap();
        assert_eq!(bare.needs_confirm, Some(NeedsConfirm { count: 3, what: None }));
        assert!(SyncResult { needs_confirm: Some(NeedsConfirm { count: 1, what: Some("w".repeat(MAX_TEXT + 1)) }), ..SyncResult::default() }.validate().is_err());
    }
}
