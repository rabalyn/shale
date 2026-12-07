//! What an add-on may write into a vault, as Settings → Add-ons shows it (EXT-033, EXT-120, ADR-0056 decision 4): the person grants
//! it per add-on for the folders the question named, and revokes it in Settings. The grant is kept with the vault
//! (`addon_grants` in `.shale/settings.json`) because its folders are folders of that vault. Asking for it, the first time an
//! add-on proposes a write, is built with EXT-033; this is the part that is shown and taken back.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A grant of one add-on in one vault.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteGrant {
    /// The vault-relative folders the add-on may write into (EXT-120); none: it may write nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
}

/// What the page says about the grant of an add-on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrantView {
    /// No vault is open, so there is nothing to grant.
    NoVault,
    /// The add-on has not asked to write into this vault yet.
    NotAsked,
    /// It may write into these folders.
    Folders(Vec<String>),
}

impl GrantView {
    /// The grant of add-on `id` in the open vault (`grants` is its `addon_grants`, none while no vault is open).
    pub fn of(grants: Option<&BTreeMap<String, WriteGrant>>, id: &str) -> GrantView {
        match grants.map(|g| g.get(id)) {
            None => GrantView::NoVault,
            Some(None) => GrantView::NotAsked,
            // a grant that names no folder covers nothing (EXT-120): it is not a grant
            Some(Some(g)) if g.folders.is_empty() => GrantView::NotAsked,
            Some(Some(g)) => GrantView::Folders(g.folders.clone()),
        }
    }

    pub fn text(&self) -> String {
        match self {
            GrantView::NoVault => "no vault is open".to_string(),
            GrantView::NotAsked => "not asked yet: the first note it wants to write asks you".to_string(),
            GrantView::Folders(f) => format!("may write notes in {}", f.join(", ")),
        }
    }

    /// Whether there is a grant to take back.
    pub fn can_revoke(&self) -> bool {
        matches!(self, GrantView::Folders(_))
    }
}

/// Takes the grant of `id` back; whether there was one.
pub fn revoke(grants: &mut BTreeMap<String, WriteGrant>, id: &str) -> bool {
    grants.remove(id).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::services::propose::Grant;

    // spec: EXT-120, EXT-087
    #[test]
    fn ext_120_a_grant_with_no_folders_covers_nothing() {
        let empty = WriteGrant::default();
        assert_eq!(empty, serde_json::from_str::<WriteGrant>("{}").unwrap(), "an old grant that names no folder reads as one that names none");
        let grant = Grant { folders: empty.folders.clone() };
        assert!(!grant.covers("addons/Zammad") && !grant.covers("") && !grant.covers("addons"));
        // the page shows it as not granted, and there is nothing to take back
        let grants = BTreeMap::from([("zammad".to_string(), empty)]);
        let view = GrantView::of(Some(&grants), "zammad");
        assert_eq!(view, GrantView::NotAsked);
        assert!(!view.can_revoke());
        // with folders the page names them and offers Revoke
        let named = BTreeMap::from([("zammad".to_string(), WriteGrant { folders: vec!["addons/Zammad".into(), "addons/Zammad-Kontakte".into()] })]);
        let view = GrantView::of(Some(&named), "zammad");
        assert_eq!(view.text(), "may write notes in addons/Zammad, addons/Zammad-Kontakte");
        assert!(view.can_revoke());
    }
}
