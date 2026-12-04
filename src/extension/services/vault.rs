//! `vault/list` and `vault/retire` (EXT-102): an add-on lists its own notes (identity keys, list keys and dates, never
//! text) and asks the host to retire one: trash it with its files, or replace its owned parts with anonymized ones and apply
//! replacement pairs to the rest. The host carries it out in [`crate::addons::retire`]; this is the check of the params and
//! the routes. Both are methods of the feature `vault-retire`, so a [`Dispatch`](super::Dispatch) routes them with
//! `route_feature`. The service reads and moves files on the thread of the host's handler and answers when it is done, so
//! the add-on knows whether the note was found; the add-on's retention runs on its own thread.

use crate::addons::retire::Retirer;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{NoteLayout, VaultList, VaultListed, VaultRetire, VaultRetired};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The notes of one add-on in one vault.
pub struct VaultService {
    /// One retirement at a time: the link index of the vault it keeps is not shared.
    retirer: Mutex<Retirer>,
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, why)
}

fn failed(why: impl Into<String>) -> RpcError {
    RpcError::new(INTERNAL_ERROR, why)
}

impl VaultService {
    /// `addons_folder` is the vault's addons folder setting and `folder` the add-on's folder below it (EXT-038).
    pub fn new(root: &Path, addons_folder: &str, folder: &str, layout: NoteLayout) -> Arc<VaultService> {
        Arc::new(VaultService { retirer: Mutex::new(Retirer::new(root, addons_folder, folder, layout)) })
    }

    /// The function a [`Dispatch`](super::Dispatch) routes `vault/list` to.
    pub fn route_list(self: &Arc<Self>) -> impl Fn(&Value) -> Result<Value, RpcError> + Send + Sync + 'static {
        let me = Arc::clone(self);
        move |params| me.list(params).and_then(|r| serde_json::to_value(r).map_err(|e| failed(e.to_string())))
    }

    /// The function a [`Dispatch`](super::Dispatch) routes `vault/retire` to.
    pub fn route_retire(self: &Arc<Self>) -> impl Fn(&Value) -> Result<Value, RpcError> + Send + Sync + 'static {
        let me = Arc::clone(self);
        move |params| me.retire(params).and_then(|r| serde_json::to_value(r).map_err(|e| failed(e.to_string())))
    }

    pub fn list(&self, params: &Value) -> Result<VaultListed, RpcError> {
        let l: VaultList = serde_json::from_value(params.clone()).map_err(|e| invalid(e.to_string()))?;
        l.validate().map_err(|e| invalid(e.to_string()))?;
        let retirer = self.retirer.lock().unwrap_or_else(|e| e.into_inner());
        retirer.list(&l).map_err(failed)
    }

    pub fn retire(&self, params: &Value) -> Result<VaultRetired, RpcError> {
        let r: VaultRetire = serde_json::from_value(params.clone()).map_err(|e| invalid(e.to_string()))?;
        r.validate().map_err(|e| invalid(e.to_string()))?;
        let mut retirer = self.retirer.lock().unwrap_or_else(|e| e.into_inner());
        retirer.retire(&r).map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_fixture::item;
    use crate::addons::layout_note::zammad_layout;
    use crate::extension::services::propose::{Grant, Propose};
    use crate::vault::Vault;
    use serde_json::json;

    fn service(tag: &str) -> (Arc<VaultService>, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("ext-vault-service-{tag}"));
        (VaultService::new(&d, "addons", "Zammad", zammad_layout()), d)
    }

    // spec: EXT-102
    #[test]
    fn ext_102_the_params_of_list_and_retire_are_checked_before_anything_is_touched() {
        let (s, _d) = service("params");
        for bad in [json!({}), json!("x"), json!({"account": ""}), json!({"account": "a", "cursor": 5})] {
            assert_eq!(s.list(&bad).unwrap_err().code, INVALID_PARAMS, "list {bad}");
        }
        let pair = json!([["a", "b"]]);
        for bad in [
            json!({}),
            json!({"account": "a", "id": "1"}),
            json!({"account": "a", "id": "1", "mode": "trash", "replace_pairs": pair}),
            json!({"account": "a", "id": "1", "mode": "replace"}),
            json!({"account": "a", "id": "1", "mode": "shred"}),
            json!({"account": "a", "id": "1", "mode": "replace", "text": {"sections": []}, "replace_pairs": [["", "x"]]}),
        ] {
            assert_eq!(s.retire(&bad).unwrap_err().code, INVALID_PARAMS, "retire {bad}");
        }
    }

    // spec: EXT-102
    #[test]
    fn ext_102_the_routes_list_the_notes_of_an_account_and_trash_one_and_say_whether_they_found_it() {
        let (s, d) = service("routes");
        let mut v = Vault::open(&d).unwrap();
        let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1000).unwrap();
        propose.set_grant(Grant { allowed: true, folders: vec![] });
        propose.propose(&json!({"account": "Work", "id": "7", "layout": item(7, "Printer")})).unwrap();
        propose.apply(&mut v, "addons");
        let (list, retire) = (s.route_list(), s.route_retire());
        let listed = list(&json!({"account": "Work"})).unwrap();
        assert_eq!(listed["notes"].as_array().unwrap().len(), 1, "{listed}");
        assert_eq!(listed["notes"][0]["keys"][1], json!({"key": "zammad-id", "value": {"type": "text", "value": "7"}}));
        assert!(listed.get("next").is_none(), "{listed}");
        assert_eq!(list(&json!({"account": "Nobody"})).unwrap()["notes"], json!([]));
        assert_eq!(retire(&json!({"account": "Work", "id": "7", "mode": "trash"})).unwrap(), json!({"found": true}));
        assert_eq!(retire(&json!({"account": "Work", "id": "7", "mode": "trash"})).unwrap(), json!({"found": false}));
        assert_eq!(list(&json!({"account": "Work"})).unwrap()["notes"], json!([]));
    }
}
