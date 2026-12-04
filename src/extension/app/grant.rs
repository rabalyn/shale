//! What an add-on may write into a vault, as Settings → Add-ons shows it (EXT-033, ADR-0056 decision 4): the person grants
//! it once per add-on, optionally for some folders only, and revokes it in Settings. The grant is kept with the vault
//! (`addon_grants` in `.shale/settings.json`) because its folders are folders of that vault. Asking for it, the first time an
//! add-on proposes a write, is built with EXT-033; this is the part that is shown and taken back.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A grant of one add-on in one vault.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteGrant {
    /// The vault folders the add-on may write into; none: the whole vault.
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
    /// It may write anywhere in the vault.
    Whole,
    /// It may write into these folders.
    Folders(Vec<String>),
}

impl GrantView {
    /// The grant of add-on `id` in the open vault (`grants` is its `addon_grants`, none while no vault is open).
    pub fn of(grants: Option<&BTreeMap<String, WriteGrant>>, id: &str) -> GrantView {
        match grants.map(|g| g.get(id)) {
            None => GrantView::NoVault,
            Some(None) => GrantView::NotAsked,
            Some(Some(g)) if g.folders.is_empty() => GrantView::Whole,
            Some(Some(g)) => GrantView::Folders(g.folders.clone()),
        }
    }

    pub fn text(&self) -> String {
        match self {
            GrantView::NoVault => "no vault is open".to_string(),
            GrantView::NotAsked => "not asked yet: the first note it wants to write asks you".to_string(),
            GrantView::Whole => "may write notes anywhere in this vault".to_string(),
            GrantView::Folders(f) => format!("may write notes in {}", f.join(", ")),
        }
    }

    /// Whether there is a grant to take back.
    pub fn can_revoke(&self) -> bool {
        matches!(self, GrantView::Whole | GrantView::Folders(_))
    }
}

/// Takes the grant of `id` back; whether there was one.
pub fn revoke(grants: &mut BTreeMap<String, WriteGrant>, id: &str) -> bool {
    grants.remove(id).is_some()
}
