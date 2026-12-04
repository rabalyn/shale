//! The first-write question (EXT-020, EXT-033): an add-on that proposes a note into a vault where the person has not granted it anything is
//! held, and the window asks once, in a dialog that names the add-on and the folders it would write into, with Allow and Not now. The
//! answer Allow is stored as the add-on's grant in `addon_grants` of the vault's settings, which Settings → Add-ons shows and revokes
//! ([`super::grant`]); Not now keeps the proposals held and the question is not asked again in this run.

use super::grant::WriteGrant;
use super::page::name_of;
use super::AddonsApp;
use crate::extension::accounts::model;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// What the dialog says: the add-on and the vault folders its notes would go into (below the addons folder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub id: String,
    /// The add-on's name, as the page lists it.
    pub name: String,
    /// The folders, vault-relative, one for each account (the add-on's own folder for an account that names none).
    pub folders: Vec<String>,
}

impl Ask {
    /// The question in words.
    pub fn text(&self) -> String {
        format!("{} wants to write notes into this vault, into {}.", self.name, self.folders.join(", "))
    }
}

/// The person said Allow: the add-on may write anywhere below its own folders (the grant of [`super::grant`] with no folder limit). False
/// when it has a grant already.
pub fn allow(grants: &mut BTreeMap<String, WriteGrant>, id: &str) -> bool {
    if grants.contains_key(id) {
        return false;
    }
    grants.insert(id.to_string(), WriteGrant::default());
    true
}

impl AddonsApp {
    /// The person said Not now: the proposals stay held and the question is not asked again in this run (Settings → Add-ons shows that
    /// the add-on has not asked yet, EXT-087; a restart asks again).
    pub fn decline_consent(&mut self, id: &str) {
        self.consent_declined.insert(id.to_string());
    }

    /// Every frame, after the proposals were offered to [`AddonsApp::apply_proposals`]: the add-ons whose proposals are held for want of
    /// a grant in the open vault (`grants` is its `addon_grants`), each with the folders of its accounts below `addons_folder` (`addons` is the
    /// settings file's table). An add-on with an entry in `grants` is never asked about.
    pub fn consent_asks(&self, grants: &BTreeMap<String, WriteGrant>, addons: &Map<String, Value>, addons_folder: &str) -> Vec<Ask> {
        let mut out = Vec::new();
        for (id, running) in &self.hosts {
            if grants.contains_key(id) || self.consent_declined.contains(id) || !running.services.needs_consent() {
                continue;
            }
            let name = name_of(id);
            let mut folders: Vec<String> = model::read(addons, id)
                .into_iter()
                .map(|a| Some(a.folder.trim().trim_matches('/').to_string()).filter(|f| !f.is_empty()).unwrap_or_else(|| name.clone()))
                .map(|f| format!("{}/{f}", addons_folder.trim_matches('/')))
                .collect();
            if folders.is_empty() {
                folders.push(format!("{}/{name}", addons_folder.trim_matches('/')));
            }
            folders.sort();
            folders.dedup();
            out.push(Ask { id: id.clone(), name, folders });
        }
        out
    }
}
