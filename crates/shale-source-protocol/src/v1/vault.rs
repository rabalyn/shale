//! `vault/propose` (EXT-020, EXT-057): an extension never writes into the vault; it proposes a note and the host's
//! import pipeline decides. The params carry no path: the host puts the note below the extension's folder of the
//! addons folder (ADR-0058), in the dated layout, with its own path checks.

use crate::validate::{check_id, check_len, check_text, Validate, ValidationError, MAX_SMALL_LIST, MAX_TEXT};
use serde::{Deserialize, Serialize};

/// The longest note text a proposal may carry, in bytes (a message is one line of at most 1 MiB).
pub const MAX_PROPOSE_TEXT: usize = 512 * 1024;

/// The params of `vault/propose`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultPropose {
    pub account: String,
    /// The extension's own id of what it proposes; proposing the same id again replaces that note.
    pub id: String,
    pub title: String,
    /// The note's Markdown text.
    pub text: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Milliseconds since the Unix epoch; the note is filed in this month. None: now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<i64>,
    /// A free subfolder below the extension's folder; the host checks it like any folder name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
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
}

impl Validate for VaultPropose {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("vault.account", &self.account)?;
        check_id("vault.id", &self.id)?;
        if self.title.trim().is_empty() {
            return Err(ValidationError { field: "vault.title".into(), reason: "is empty".into() });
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn propose() -> VaultPropose {
        VaultPropose { account: "a".into(), id: "t1".into(), title: "Ticket 1".into(), text: "Body".into(), tags: vec!["x".into()], time: Some(1), folder: Some("Open".into()) }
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
}
