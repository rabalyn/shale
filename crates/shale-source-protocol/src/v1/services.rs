//! Notifications, task progress and cache usage (EXT-014, EXT-015, EXT-016).

use crate::validate::{check_id, fail, Validate, ValidationError};
use serde::{Deserialize, Serialize};

open_enum! {
    Urgency {
        Low = "low",
        Normal = "normal",
        High = "high",
    }
}

/// The params of the `notify` notification (EXT-014): which item, how urgent, which group. There is no text field
/// on purpose: the host shows what it has in its index and applies do-not-disturb and the per-source policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notify {
    pub account: String,
    pub item: String,
    pub urgency: Urgency,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// The params of the `progress` notification (EXT-015); the host lists it as a busy job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskProgress {
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default)]
    pub cancellable: bool,
}

/// The key of the task of a run of `account`: what the add-on reports `progress` under and what the host names in `tasks/cancel` (EXT-105).
pub fn sync_task_key(account: &str) -> String {
    format!("sync:{account}")
}

/// The params of `tasks/cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCancel {
    pub key: String,
}

/// One cache an extension holds (EXT-016); the result of `usage` is a list of these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub id: String,
    pub label: String,
    pub bytes: u64,
    /// The cache has a retention setting the host's cleanup drives with `usage/prune` (feature `vault-retire`, EXT-102).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retention: bool,
}

/// The params of `usage/clear`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageClear {
    pub id: String,
}

open_enum! {
    /// What the host's scheduled cleanup asks an add-on to do with items older than the horizon (ZAM-046).
    PruneAction {
        Delete = "delete",
        Anonymize = "anonymize",
    }
}

/// The most months a retention may be set to (ZAM-046: 1 to 120).
pub const MAX_RETENTION_MONTHS: u32 = 120;

/// The params of `usage/prune` (feature `vault-retire`, EXT-102): the add-on decides which items are older than
/// `months` and carries it out through `vault/retire`; the host never names an item.
///
/// The host stops a cleanup that was started for a vault it has left (another vault was opened, or none) with `tasks/cancel`, the key of the account's
/// sync (`sync_task_key`; a run and a cleanup of one account never overlap, EXT-105): an add-on that sees it stops at its next item, keeps what it retired
/// and answers an error that says so, which the host reports and the next cleanup goes on from (EXT-410). The host refuses every `vault/*` request of a
/// cleanup of the earlier vault whatever the add-on does, so a cleanup that ignores the cancel changes nothing in the vault that is open. No wire change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsagePrune {
    pub id: String,
    pub months: u32,
    pub action: PruneAction,
    /// Feature `account-schema` (EXT-102, EXT-104): the account the cleanup is for. The host runs it per account, so the add-on keeps
    /// no list of the accounts it served.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The opaque id of the vault the cleanup is for (EXT-103), which names the add-on's own state of the account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    /// The account's record (EXT-104), for an add-on that needs its settings to retire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<super::schema::AccountRecord>,
}

/// The result of `usage/prune`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsagePruned {
    /// How many items the add-on retired.
    #[serde(default)]
    pub retired: u64,
}

impl Validate for UsagePrune {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("usage.id", &self.id)?;
        if !(1..=MAX_RETENTION_MONTHS).contains(&self.months) {
            return Err(fail("usage.months", format!("is not between 1 and {MAX_RETENTION_MONTHS}")));
        }
        if let PruneAction::Other(a) = &self.action {
            return Err(fail("usage.action", format!("{a:?} is not an action of this protocol version")));
        }
        for (field, v) in [("usage.account", &self.account), ("usage.vault", &self.vault)] {
            if let Some(v) = v {
                check_id(field, v)?;
            }
        }
        if let Some(r) = &self.record {
            r.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ext_014_a_notification_names_item_urgency_and_group_and_has_no_text() {
        let n = Notify { account: "a".into(), item: "i".into(), urgency: Urgency::High, group: Some("mail".into()) };
        let v = serde_json::to_value(&n).unwrap();
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["account", "group", "item", "urgency"]);
        assert_eq!(serde_json::from_value::<Notify>(v).unwrap(), n);
        // a text the extension sends anyway is dropped, never kept
        let n2: Notify = serde_json::from_value(json!({"account": "a", "item": "i", "urgency": "low", "text": "secret"})).unwrap();
        assert!(!serde_json::to_string(&n2).unwrap().contains("secret"));
    }

    #[test]
    fn ext_014_an_unknown_urgency_is_other() {
        let n: Notify = serde_json::from_value(json!({"account": "a", "item": "i", "urgency": "panic"})).unwrap();
        assert_eq!(n.urgency, Urgency::Other("panic".into()));
        assert_eq!(Urgency::Normal.as_str(), "normal");
    }

    #[test]
    fn ext_015_task_progress_round_trips() {
        let p = TaskProgress { key: "sync-1".into(), label: "Syncing".into(), step: Some("3 of 10".into()), cancellable: true };
        assert_eq!(serde_json::from_str::<TaskProgress>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
        let bare: TaskProgress = serde_json::from_value(json!({"key": "k", "label": "l"})).unwrap();
        assert!(!bare.cancellable && bare.step.is_none());
        // spec: EXT-105
        assert_eq!(sync_task_key("a1"), "sync:a1", "the key the host cancels is the key the add-on reports");
        let c = TaskCancel { key: "k".into() };
        assert_eq!(serde_json::from_value::<TaskCancel>(serde_json::to_value(&c).unwrap()).unwrap(), c);
    }

    #[test]
    fn ext_016_usage_round_trips() {
        let u = vec![Usage { id: "thumbs".into(), label: "Thumbnails".into(), bytes: 1 << 40, retention: false }];
        assert_eq!(serde_json::from_str::<Vec<Usage>>(&serde_json::to_string(&u).unwrap()).unwrap(), u);
        let c = UsageClear { id: "thumbs".into() };
        assert_eq!(serde_json::from_value::<UsageClear>(serde_json::to_value(&c).unwrap()).unwrap(), c);
    }

    // spec: EXT-102
    #[test]
    fn ext_102_usage_says_whether_it_has_a_retention_and_prune_names_months_and_action() {
        let u = Usage { id: "tickets".into(), label: "Tickets".into(), bytes: 5, retention: true };
        let v = serde_json::to_value(&u).unwrap();
        assert_eq!(v["retention"], json!(true));
        assert_eq!(serde_json::from_value::<Usage>(v).unwrap(), u);
        let old = Usage { retention: false, ..u };
        assert!(serde_json::to_value(&old).unwrap().get("retention").is_none(), "a 1.0 usage is unchanged on the wire");
        assert!(!serde_json::from_value::<Usage>(json!({"id": "i", "label": "l", "bytes": 1})).unwrap().retention);
        let p = UsagePrune { id: "tickets".into(), months: 6, action: PruneAction::Anonymize, account: None, vault: None, record: None };
        assert_eq!(serde_json::to_value(&p).unwrap(), json!({"id": "tickets", "months": 6, "action": "anonymize"}));
        assert_eq!(serde_json::from_value::<UsagePrune>(serde_json::to_value(&p).unwrap()).unwrap(), p);
        assert_eq!(serde_json::from_value::<UsagePrune>(json!({"id": "i", "months": 1, "action": "shred"})).unwrap().action, PruneAction::Other("shred".into()));
        assert_eq!(serde_json::from_value::<UsagePruned>(json!({"future": 1})).unwrap(), UsagePruned::default());
        assert_eq!(serde_json::from_value::<UsagePruned>(serde_json::to_value(UsagePruned { retired: 3 }).unwrap()).unwrap().retired, 3);
    }

    // spec: EXT-102
    #[test]
    fn ext_102_a_prune_is_checked() {
        let ok = UsagePrune { id: "t".into(), months: 120, action: PruneAction::Delete, account: Some("w".into()), vault: Some("9f2c".into()), record: None };
        ok.validate().unwrap();
        assert_eq!(UsagePrune { months: 0, ..ok.clone() }.validate().unwrap_err().field, "usage.months");
        assert!(UsagePrune { months: 121, ..ok.clone() }.validate().is_err());
        assert!(UsagePrune { id: String::new(), ..ok.clone() }.validate().is_err());
        assert_eq!(UsagePrune { action: PruneAction::Other("x".into()), ..ok }.validate().unwrap_err().field, "usage.action");
    }

    // spec: EXT-102, EXT-104
    #[test]
    fn ext_102_a_prune_names_the_account_and_the_vault_and_may_carry_the_record() {
        let p: UsagePrune = serde_json::from_value(json!({"id": "tickets", "months": 6, "action": "delete", "account": "Work", "vault": "9f2c4a1b07", "record": {"url": "https://z.example"}})).unwrap();
        p.validate().unwrap();
        assert_eq!((p.account.as_deref(), p.vault.as_deref(), p.record.as_ref().map(|r| r.url.as_str())), (Some("Work"), Some("9f2c4a1b07"), Some("https://z.example")));
        assert_eq!(serde_json::from_value::<UsagePrune>(serde_json::to_value(&p).unwrap()).unwrap(), p);
        let old: UsagePrune = serde_json::from_value(json!({"id": "i", "months": 1, "action": "delete"})).unwrap();
        assert!(old.account.is_none() && serde_json::to_value(&old).unwrap().get("account").is_none(), "a prune without them is unchanged on the wire");
        assert_eq!(UsagePrune { account: Some(String::new()), ..p.clone() }.validate().unwrap_err().field, "usage.account");
        assert_eq!(UsagePrune { vault: Some("v\u{0}".into()), ..p }.validate().unwrap_err().field, "usage.vault");
    }
}
