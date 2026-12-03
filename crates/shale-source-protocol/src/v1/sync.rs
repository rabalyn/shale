//! Sync (EXT-011) and the requests the host sends: `sync`, `fetch`, `invoke`, `search`.

use super::model::Item;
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
}

/// The result of `sync`, sent after the extension's `changes` notifications for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncResult {
    /// More batches are waiting: the host calls `sync` again with the latest token.
    #[serde(default)]
    pub more: bool,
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
        round_trip(&SyncParams { account: "a".into(), collection: "c".into(), token: Some("t".into()) });
        round_trip(&SyncResult { more: true });
        round_trip(&FetchParams { account: "a".into(), collection: "c".into(), item: "i".into(), what: Some("b1".into()) });
        round_trip(&InvokeParams { account: "a".into(), action: "delete".into(), items: vec!["i".into()], params: json!({"hard": true}) });
        round_trip(&SearchParams { account: "a".into(), query: "q".into(), limit: Some(5) });
    }
}
