//! `vault/state` (EXT-103, ADR-0056 decision 5): small values the host keeps per vault for an add-on, under
//! `addons.<id>` in the vault's `.shale/settings.json` (the sync device of the vault, the time of the last sync, the
//! pseudonym salt of ZAM-048), so they travel with the vault. Each key is a registry name and each value is limited in
//! size (the crate checks both). Large device-local data stays in the add-on's own data folder.

use crate::git::TreeGuard;
use crate::vault_state::VaultData;
use serde_json::{Map, Value};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{VaultState, VaultStateValue};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The per-vault state of one add-on.
pub struct StateService {
    root: PathBuf,
    id: String,
    /// Set when a value was written, so the window reads the vault's settings again (it holds a copy that would otherwise write the
    /// old values back with its own next change).
    changed: Option<Arc<AtomicBool>>,
}

/// How long a `set` waits for the lock of the vault's files.
const TREE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The settings key that holds the add-ons' values.
const KEY: &str = "addons";

impl StateService {
    pub fn new(root: &std::path::Path, id: &str) -> Arc<StateService> {
        Arc::new(StateService { root: root.to_path_buf(), id: id.to_string(), changed: None })
    }

    /// [`StateService::new`] that sets `changed` whenever it wrote a value.
    pub fn with_flag(root: &std::path::Path, id: &str, changed: Arc<AtomicBool>) -> Arc<StateService> {
        Arc::new(StateService { root: root.to_path_buf(), id: id.to_string(), changed: Some(changed) })
    }

    /// The function a [`Dispatch`](super::Dispatch) routes `vault/state` to.
    pub fn route(self: &Arc<Self>) -> impl Fn(&Value) -> Result<Value, RpcError> + Send + Sync + 'static {
        let me = Arc::clone(self);
        move |params| me.handle(params).and_then(|r| serde_json::to_value(r).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string())))
    }

    /// A `set` of a caller that holds the lock of the vault's files already (SYNC-160): [`handle`](Self::handle) takes it itself and would wait for this caller.
    pub fn set_held(&self, key: String, value: Value, tree: &TreeGuard) -> Result<VaultStateValue, RpcError> {
        let gate = crate::vault_state::settings_gate();
        let (data, _problems) = VaultData::load(&self.root);
        self.store(data, key, value, tree, &gate)
    }

    /// Put `value` under `key` of this add-on into the settings read in `data` and write them.
    fn store(&self, mut data: VaultData, key: String, value: Value, tree: &TreeGuard, gate: &crate::vault_state::SettingsGate) -> Result<VaultStateValue, RpcError> {
        if !data.settings_writable() {
            return Err(RpcError::new(INTERNAL_ERROR, "the vault's settings were written by a newer Shale and are not changed"));
        }
        let all = data.settings.other.entry(KEY.to_string()).or_insert_with(|| Value::Object(Map::new()));
        let mine = all.as_object_mut().ok_or_else(|| RpcError::new(INTERNAL_ERROR, "addons in the vault's settings is not a table"))?.entry(self.id.clone()).or_insert_with(|| Value::Object(Map::new()));
        mine.as_object_mut().ok_or_else(|| RpcError::new(INTERNAL_ERROR, "the settings of this add-on are not a table"))?.insert(key, value);
        data.save_settings_with(gate, tree).map_err(|e| RpcError::new(INTERNAL_ERROR, e))?;
        if let Some(flag) = &self.changed {
            flag.store(true, Ordering::SeqCst);
        }
        Ok(VaultStateValue::default())
    }

    pub fn handle(&self, params: &Value) -> Result<VaultStateValue, RpcError> {
        let op: VaultState = serde_json::from_value(params.clone()).map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
        op.validate().map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
        // one read-change-write at a time, shared with the window's save of the settings (CFG-094): neither loses the other's change
        // a `set` writes, so it holds the lock of the vault's files; that lock comes before the gate, the order the window takes them in (SYNC-160)
        let lock = crate::git::TreeLock::for_vault(&self.root);
        let tree = match op {
            VaultState::Set { .. } => Some(lock.hold_for(TREE_WAIT).ok_or_else(|| RpcError::new(INTERNAL_ERROR, "the vault's files are being changed (a sync or a save): nothing was changed, try again in a moment"))?),
            _ => None,
        };
        let gate = crate::vault_state::settings_gate();
        let (data, _problems) = VaultData::load(&self.root);
        match op {
            VaultState::Get { key } => {
                let value = data.settings.other.get(KEY).and_then(|a| a.get(&self.id)).and_then(|m| m.get(&key)).cloned();
                Ok(VaultStateValue { value })
            }
            VaultState::Set { key, value } => {
                let tree = tree.as_ref().ok_or_else(|| RpcError::new(INTERNAL_ERROR, "no lock was taken"))?;
                self.store(data, key, value, tree, &gate)
            }
            VaultState::Unknown => Err(RpcError::new(INVALID_PARAMS, "not an operation of this protocol version")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn service(tag: &str) -> (Arc<StateService>, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("ext-state-{tag}"));
        (StateService::new(&d, "zammad"), d)
    }

    // spec: SYNC-161, SYNC-163, EXT-103
    #[test]
    fn sync_161_a_value_is_not_written_while_the_files_are_busy_and_the_add_on_is_told() {
        let (s, d) = service("busy");
        let held = crate::git::TreeLock::for_vault(&d).try_hold().unwrap();
        assert!(s.handle(&json!({"op": "set", "key": "sync-device", "value": "laptop"})).is_err());
        assert!(!VaultData::settings_path(&d).exists(), "nothing was written");
        drop(held);
        s.handle(&json!({"op": "set", "key": "sync-device", "value": "laptop"})).unwrap();
        assert_eq!(s.handle(&json!({"op": "get", "key": "sync-device"})).unwrap().value, Some(json!("laptop")));
    }

    // spec: EXT-103
    #[test]
    fn ext_103_a_value_is_kept_under_the_add_on_in_the_vaults_settings_file_and_read_back() {
        let (s, d) = service("roundtrip");
        assert_eq!(s.handle(&json!({"op": "get", "key": "sync-device"})).unwrap().value, None);
        s.handle(&json!({"op": "set", "key": "sync-device", "value": "laptop"})).unwrap();
        s.handle(&json!({"op": "set", "key": "salt", "value": {"a": [1, 2]}})).unwrap();
        assert_eq!(s.handle(&json!({"op": "get", "key": "sync-device"})).unwrap().value, Some(json!("laptop")));
        let file = std::fs::read_to_string(VaultData::settings_path(&d)).unwrap();
        let on_disk: Value = serde_json::from_str(&file).unwrap();
        assert_eq!(on_disk["addons"]["zammad"], json!({"sync-device": "laptop", "salt": {"a": [1, 2]}}), "{file}");
        // another add-on has its own table
        let other = StateService::new(&d, "paperless");
        assert_eq!(other.handle(&json!({"op": "get", "key": "sync-device"})).unwrap().value, None);
        other.handle(&json!({"op": "set", "key": "sync-device", "value": "desktop"})).unwrap();
        assert_eq!(s.handle(&json!({"op": "get", "key": "sync-device"})).unwrap().value, Some(json!("laptop")));
    }

    // spec: EXT-103
    #[test]
    fn ext_103_a_bad_key_a_big_value_or_an_unknown_operation_is_refused_and_nothing_is_written() {
        let (s, d) = service("refuse");
        for bad in [
            json!({"op": "set", "key": "Upper", "value": 1}),
            json!({"op": "set", "key": "../x", "value": 1}),
            json!({"op": "set", "key": "k", "value": "x".repeat(5000)}),
            json!({"op": "get", "key": ""}),
            json!({"op": "delete", "key": "k"}),
            json!("text"),
        ] {
            assert_eq!(s.handle(&bad).unwrap_err().code, INVALID_PARAMS, "{bad}");
        }
        assert!(!VaultData::settings_path(&d).exists());
    }

    // spec: EXT-103, EXT-094
    #[test]
    fn ext_103_the_route_answers_an_add_on_that_negotiated_vault_state_and_refuses_one_that_did_not() {
        use crate::extension::services::testkit::{answer, host_featured, invoke};
        use crate::extension::services::Dispatch;
        use shale_source_protocol::framing::{Message, METHOD_NOT_FOUND};
        use shale_source_protocol::{feature, methods};
        let (s, d) = service("route");
        let handler = Arc::new(Dispatch::new().route_feature(methods::VAULT_STATE, feature::VAULT_STATE, s.route()));
        let sent = || vec![Message::request(1, methods::VAULT_STATE, json!({"op": "set", "key": "k", "value": 5})), Message::request(2, methods::VAULT_STATE, json!({"op": "get", "key": "k"}))];
        let (h, rx) = host_featured("zammad", Some(Arc::clone(&handler) as Arc<dyn crate::extension::services::ServiceHandler>), sent(), json!("done"), &[feature::VAULT_STATE]);
        invoke(&h);
        assert_eq!(answer(&rx).unwrap(), json!({}));
        assert_eq!(answer(&rx).unwrap(), json!({"value": 5}));
        drop(h);
        let (h, rx) = host_featured("zammad", Some(handler), sent(), json!("done"), &[]);
        invoke(&h);
        assert_eq!(answer(&rx).unwrap_err().code, METHOD_NOT_FOUND);
        assert_eq!(answer(&rx).unwrap_err().code, METHOD_NOT_FOUND);
        assert_eq!(service_value(&d), Some(json!(5)), "the second add-on changed nothing");
    }

    fn service_value(d: &test_dir::TestDir) -> Option<Value> {
        StateService::new(d, "zammad").handle(&json!({"op": "get", "key": "k"})).unwrap().value
    }

    // spec: EXT-103
    #[test]
    fn ext_103_a_value_that_was_written_sets_the_flag_the_window_reads_the_settings_again_by() {
        let d = test_dir::TestDir::new("ext-state-flag");
        let flag = Arc::new(AtomicBool::new(false));
        let s = StateService::with_flag(&d, "zammad", Arc::clone(&flag));
        s.handle(&json!({"op": "get", "key": "k"})).unwrap();
        assert!(!flag.load(Ordering::SeqCst), "a read changes nothing");
        s.handle(&json!({"op": "set", "key": "k", "value": 1})).unwrap();
        assert!(flag.load(Ordering::SeqCst));
    }

    // spec: EXT-103
    #[test]
    fn ext_103_the_other_settings_of_the_vault_stay_as_they_are() {
        let (s, d) = service("others");
        std::fs::create_dir_all(d.join(".shale")).unwrap();
        std::fs::write(VaultData::settings_path(&d), r#"{"version": 1, "future-key": {"x": 1}}"#).unwrap();
        s.handle(&json!({"op": "set", "key": "k", "value": 1})).unwrap();
        let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(VaultData::settings_path(&d)).unwrap()).unwrap();
        assert_eq!((&on_disk["future-key"], &on_disk["addons"]["zammad"]["k"]), (&json!({"x": 1}), &json!(1)));
    }

    // spec: EXT-112, EXT-103
    #[test]
    fn ext_112_vault_state_is_per_add_on_and_names_no_family() {
        let (s, d) = service("family");
        s.handle(&json!({"op": "set", "key": "salt", "value": 1})).unwrap();
        // a family is no parameter of vault/state: it is ignored, and the value is the add-on's, whatever family is named
        s.handle(&json!({"op": "set", "key": "salt", "value": 2, "family": "contact"})).unwrap();
        for family in [json!("contact"), json!("default"), json!("orders"), Value::Null] {
            assert_eq!(s.handle(&json!({"op": "get", "key": "salt", "family": family})).unwrap().value, Some(json!(2)), "{family}");
        }
        let file = std::fs::read_to_string(VaultData::settings_path(&d)).unwrap();
        let on_disk: Value = serde_json::from_str(&file).unwrap();
        assert_eq!(on_disk["addons"]["zammad"], json!({"salt": 2}), "one table for the add-on, nothing per family: {file}");
        // an add-on that wants a value per family puts the family into the key
        s.handle(&json!({"op": "set", "key": "contact-synced", "value": "2026-12-01"})).unwrap();
        assert_eq!(s.handle(&json!({"op": "get", "key": "contact-synced"})).unwrap().value, Some(json!("2026-12-01")));
    }

    // spec: EXT-103, CFG-094
    #[test]
    fn cfg_094_a_value_of_an_add_on_and_a_setting_changed_in_the_window_are_both_kept() {
        let (s, d) = service("window-merge");
        let (mut window, _) = VaultData::load(&d);
        s.handle(&json!({"op": "set", "key": "k", "value": 1})).unwrap();
        // the window holds a copy from before the add-on's write and changes another setting
        window.settings.bibliography = "mine.bib".into();
        window.save_settings().unwrap();
        let on_disk: Value = serde_json::from_str(&std::fs::read_to_string(VaultData::settings_path(&d)).unwrap()).unwrap();
        assert_eq!((&on_disk["addons"]["zammad"]["k"], &on_disk["bibliography"]), (&json!(1), &json!("mine.bib")));
        assert_eq!(window.settings.other["addons"]["zammad"]["k"], json!(1), "the window took the add-on's value over");
    }
}
