//! Sync (EXT-011) and the requests the host sends: `sync`, `fetch`, `invoke`, `search`.

use super::model::Item;
use super::schema::AccountRecord;
use crate::validate::{check_id, check_len, check_text, fail, Validate, ValidationError, MAX_ENTRIES, MAX_ID, MAX_SMALL_LIST, MAX_TEXT, MAX_TOKEN};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shale_tzrule::Rule;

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

/// A proposal the host accepted and has not written into the vault yet (feature `sync-pending`, EXT-289, #1390): the account is the one of
/// the `sync` params, the family and the id are those of the `vault/propose` the host answered. Never a text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingProposal {
    /// The family of the proposal (EXT-111); none: the add-on's main family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    pub id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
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
    /// Feature `sync-confirm` (ZAM-059): the run was started by hand ("Sync now"), not by the schedule. An add-on may ask again a
    /// question that a scheduled run does not put twice. Not sent when false, so a 1.0 call is unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
    /// Feature `account-schema` (EXT-104): the account's record, which the host owns: its `name`, `url` and `folder` and the
    /// values of the `account_schema` fields, never a secret. The `collection` is the add-on's own; the scheduler sends `"*"` for
    /// every collection of the account (a source with no collections of its own, such as Zammad, runs all its queries).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<AccountRecord>,
    /// Feature `account-schema`: the age limit of the fetch in months (ZAM-049), the narrower of the fetch window and a confirmed
    /// retention, as the host works it out; none is no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon_months: Option<u32>,
    /// Feature `sync-pending` (EXT-289): the proposals of this account that the host accepted and has not written yet (it was refused, held, or
    /// Shale ended first). The add-on proposes each of them again at this run, whatever its sync point says and also when the item is as
    /// the note has it. An entry it does not propose again is the item that is gone. Not sent when empty, so a 1.0 call is unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<PendingProposal>,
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

/// What a run did (feature `sync-confirm`, ZAM-035): counts and the rights the token lacked, so that the host shows the result as
/// before. Nothing in it is a title or a name (ZAM-009).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCounts {
    #[serde(default)]
    pub new: u32,
    #[serde(default)]
    pub changed: u32,
    #[serde(default)]
    pub unchanged: u32,
    /// Items that were gone when they were asked for.
    #[serde(default)]
    pub gone: u32,
    #[serde(default)]
    pub failed: u32,
    /// Files the run listed for the host to fetch.
    #[serde(default)]
    pub files: u32,
    /// Files over the account's cap, linked back to the source.
    #[serde(default)]
    pub too_big: u32,
    /// Items left alone: older than the horizon, retired or anonymized.
    #[serde(default)]
    pub skipped: u32,
    /// Conflict copies the host made of notes the person had edited.
    #[serde(default)]
    pub conflicts: u32,
    /// What the token could not read (`users`, `tags`, ZAM-008).
    #[serde(default)]
    pub lacked: Vec<String>,
    /// What the run says in words besides the counts, one line each (a repository that was not found, a limit that cut the list, EXT-313): the host shows them after the
    /// counts. Nothing in them is a title or a name of a person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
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
    /// Feature `sync-confirm`: what the run did (ZAM-035).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<SyncCounts>,
}

/// The longest POSIX TZ rule, in bytes.
pub const MAX_TZ_RULE: usize = 256;

impl Validate for SyncParams {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("sync.account", &self.account)?;
        check_id("sync.collection", &self.collection)?;
        if let Some(t) = &self.token {
            check_text("sync.token", t, MAX_TOKEN)?;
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
        if let Some(r) = &self.record {
            r.validate()?;
        }
        if self.horizon_months.is_some_and(|m| !(1..=crate::v1::MAX_RETENTION_MONTHS).contains(&m)) {
            return Err(fail("sync.horizon_months", "is not between 1 and 120"));
        }
        check_len("sync.pending", self.pending.len(), MAX_ENTRIES)?;
        for p in &self.pending {
            check_id("sync.pending.id", &p.id)?;
            if let Some(f) = &p.family {
                check_id("sync.pending.family", f)?;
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
        if let Some(c) = &self.counts {
            check_len("sync.counts.lacked", c.lacked.len(), MAX_SMALL_LIST)?;
            c.lacked.iter().try_for_each(|l| check_text("sync.counts.lacked", l, MAX_ID))?;
            check_len("sync.counts.notes", c.notes.len(), MAX_SMALL_LIST)?;
            c.notes.iter().try_for_each(|n| check_text("sync.counts.notes", n, MAX_ID))?;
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
    /// Feature `account-schema` (EXT-104): the account's record (not a secret), for an action that needs the account's settings
    /// (the check, the example queries, the preview, `account_removed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<AccountRecord>,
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
        round_trip(&SyncResult { more: true, needs_confirm: None, counts: None });
        round_trip(&FetchParams { account: "a".into(), collection: "c".into(), item: "i".into(), what: Some("b1".into()) });
        round_trip(&InvokeParams { account: "a".into(), action: "delete".into(), items: vec!["i".into()], params: json!({"hard": true}), record: None });
        round_trip(&SearchParams { account: "a".into(), query: "q".into(), limit: Some(5) });
    }

    // spec: EXT-311, EXT-099, EXT-103, EXT-105
    #[test]
    fn ext_103_the_sync_params_carry_the_vault_id_the_zone_and_the_confirmation_and_a_1_0_call_is_unchanged() {
        let p = SyncParams {
            account: "a".into(),
            collection: "c".into(),
            token: None,
            vault: Some("9f2c".into()),
            time_zone: Some("CET-1CEST,M3.5.0,M10.5.0/3".into()),
            confirmed: true,
            manual: true,
            record: None,
            horizon_months: None,
            pending: vec![],
        };
        round_trip(&p);
        p.validate().unwrap();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!((v["vault"].clone(), v["time_zone"].clone(), v["confirmed"].clone()), (json!("9f2c"), json!("CET-1CEST,M3.5.0,M10.5.0/3"), json!(true)));
        let old = SyncParams { account: "a".into(), collection: "c".into(), ..SyncParams::default() };
        assert_eq!(serde_json::to_value(&old).unwrap(), json!({"account": "a", "collection": "c"}));
        assert!(!serde_json::from_value::<SyncParams>(json!({"account": "a", "collection": "c", "future": 1})).unwrap().confirmed);
        // spec: ZAM-059: `manual` is not sent when false and is false when it is not there
        assert_eq!(v["manual"], json!(true));
        assert!(serde_json::to_value(&old).unwrap().get("manual").is_none());
        assert!(!serde_json::from_value::<SyncParams>(json!({"account": "a", "collection": "c"})).unwrap().manual);
        // refusals: a zone that is not a rule, a vault id that is empty or a path-like blob of text
        for z in ["Europe/Berlin", "", "CET", &"A".repeat(MAX_TZ_RULE + 1)] {
            assert_eq!(SyncParams { time_zone: Some(z.into()), ..old.clone() }.validate().unwrap_err().field, "sync.time_zone", "{z:?}");
        }
        assert!(SyncParams { vault: Some(String::new()), ..old.clone() }.validate().is_err());
        assert!(SyncParams { vault: Some("v".repeat(MAX_ID + 1)), ..old.clone() }.validate().is_err());
        assert!(SyncParams { account: String::new(), ..old.clone() }.validate().is_err());
        assert!(SyncParams { token: Some("t".repeat(MAX_TOKEN + 1)), ..old }.validate().is_err());
    }

    // spec: EXT-105
    #[test]
    fn ext_105_a_result_can_ask_for_a_confirmation() {
        let r = SyncResult { more: false, needs_confirm: Some(NeedsConfirm { count: 1200, what: Some("tickets".into()) }), counts: None };
        round_trip(&r);
        r.validate().unwrap();
        assert_eq!(serde_json::to_value(&r).unwrap()["needs_confirm"], json!({"count": 1200, "what": "tickets"}));
        assert_eq!(serde_json::to_value(SyncResult::default()).unwrap(), json!({"more": false}));
        let bare: SyncResult = serde_json::from_value(json!({"needs_confirm": {"count": 3, "x": 1}})).unwrap();
        assert_eq!(bare.needs_confirm, Some(NeedsConfirm { count: 3, what: None }));
        assert!(SyncResult { needs_confirm: Some(NeedsConfirm { count: 1, what: Some("w".repeat(MAX_TEXT + 1)) }), ..SyncResult::default() }.validate().is_err());
    }

    // spec: EXT-104, ZAM-049
    #[test]
    fn ext_104_the_sync_params_carry_the_account_record_and_the_horizon_and_a_1_0_call_is_unchanged() {
        let p: SyncParams =
            serde_json::from_value(json!({"account": "w", "collection": "*", "vault": "9f2c", "record": {"name": "Work", "url": "https://z.example", "folder": "Zammad-Tickets", "max_file_mb": 10}, "horizon_months": 6})).unwrap();
        p.validate().unwrap();
        let r = p.record.as_ref().unwrap();
        assert_eq!((r.url.as_str(), r.values["max_file_mb"].clone(), p.horizon_months), ("https://z.example", json!(10), Some(6)));
        round_trip(&p);
        let old = SyncParams { account: "a".into(), collection: "c".into(), ..SyncParams::default() };
        let v = serde_json::to_value(&old).unwrap();
        assert!(v.get("record").is_none() && v.get("horizon_months").is_none());
        for m in [0, 121] {
            assert_eq!(SyncParams { horizon_months: Some(m), ..old.clone() }.validate().unwrap_err().field, "sync.horizon_months");
        }
        assert!(SyncParams { record: Some(AccountRecord { url: "u\u{7}".into(), ..AccountRecord::default() }), ..old }.validate().is_err());
        let i: InvokeParams = serde_json::from_value(json!({"account": "w", "action": "check", "record": {"url": "https://z.example"}})).unwrap();
        assert_eq!(i.record.unwrap().url, "https://z.example");
        assert!(serde_json::to_value(InvokeParams { account: "a".into(), action: "x".into(), items: vec![], params: json!(null), record: None }).unwrap().get("record").is_none());
    }

    // spec: EXT-289
    #[test]
    fn ext_289_the_sync_params_name_the_pending_proposals_and_a_call_without_any_is_unchanged() {
        let old = SyncParams { account: "a".into(), collection: "c".into(), ..SyncParams::default() };
        assert!(serde_json::to_value(&old).unwrap().get("pending").is_none(), "not sent when empty");
        assert!(serde_json::from_value::<SyncParams>(json!({"account": "a", "collection": "c"})).unwrap().pending.is_empty());
        let p = SyncParams { pending: vec![PendingProposal { family: None, id: "42".into() }, PendingProposal { family: Some("contact".into()), id: "7".into() }], ..old.clone() };
        round_trip(&p);
        p.validate().unwrap();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["pending"], json!([{"id": "42"}, {"family": "contact", "id": "7"}]), "no text, and no family for the main one");
        // an add-on of a later version that sends more fields in an entry is read as well
        let later: SyncParams = serde_json::from_value(json!({"account": "a", "collection": "c", "pending": [{"id": "1", "future": true}]})).unwrap();
        assert_eq!(later.pending, vec![PendingProposal { family: None, id: "1".into() }]);
        for bad in [
            PendingProposal { family: None, id: String::new() },
            PendingProposal { family: Some(String::new()), id: "1".into() },
            PendingProposal { family: None, id: "i".repeat(MAX_ID + 1) },
            PendingProposal { family: None, id: "a\nb".into() },
        ] {
            assert!(SyncParams { pending: vec![bad.clone()], ..old.clone() }.validate().is_err(), "{bad:?}");
        }
        assert!(SyncParams { pending: vec![PendingProposal { family: None, id: "1".into() }; MAX_ENTRIES + 1], ..old }.validate().is_err());
    }

    // spec: EXT-313, ZAM-035, EXT-105
    #[test]
    fn zam_035_a_result_carries_the_counts_of_the_run_and_the_rights_it_lacked() {
        let counts = SyncCounts { new: 3, changed: 2, unchanged: 5, gone: 1, failed: 0, files: 4, too_big: 1, skipped: 2, conflicts: 1, lacked: vec!["tags".into(), "users".into()], notes: vec![] };
        let r = SyncResult { more: false, needs_confirm: None, counts: Some(counts.clone()) };
        round_trip(&r);
        r.validate().unwrap();
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!((v["counts"]["new"].clone(), v["counts"]["gone"].clone(), v["counts"]["lacked"].clone()), (json!(3), json!(1), json!(["tags", "users"])));
        assert_eq!(serde_json::from_value::<SyncCounts>(json!({"new": 1, "future": 9})).unwrap(), SyncCounts { new: 1, ..SyncCounts::default() });
        assert!(SyncResult { counts: Some(SyncCounts { lacked: vec!["x".repeat(MAX_ID + 1)], ..counts.clone() }), ..SyncResult::default() }.validate().is_err());
        assert!(SyncResult { counts: Some(SyncCounts { lacked: vec!["l".into(); MAX_SMALL_LIST + 1], ..counts }), ..SyncResult::default() }.validate().is_err());
        assert_eq!(serde_json::to_value(SyncResult::default()).unwrap(), json!({"more": false}), "a 1.0 result is unchanged");
    }
}
