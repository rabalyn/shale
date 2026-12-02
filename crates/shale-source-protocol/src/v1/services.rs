//! Notifications, task progress and cache usage (EXT-014, EXT-015, EXT-016).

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
}

/// The params of `usage/clear`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageClear {
    pub id: String,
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
        let c = TaskCancel { key: "k".into() };
        assert_eq!(serde_json::from_value::<TaskCancel>(serde_json::to_value(&c).unwrap()).unwrap(), c);
    }

    #[test]
    fn ext_016_usage_round_trips() {
        let u = vec![Usage { id: "thumbs".into(), label: "Thumbnails".into(), bytes: 1 << 40 }];
        assert_eq!(serde_json::from_str::<Vec<Usage>>(&serde_json::to_string(&u).unwrap()).unwrap(), u);
        let c = UsageClear { id: "thumbs".into() };
        assert_eq!(serde_json::from_value::<UsageClear>(serde_json::to_value(&c).unwrap()).unwrap(), c);
    }
}
