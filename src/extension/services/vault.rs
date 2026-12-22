//! `vault/list` and `vault/retire` (EXT-102): an add-on lists its own notes (identity keys, list keys and dates, never
//! text) and asks the host to retire one: trash it with its files, or replace its owned parts with anonymized ones and apply
//! replacement pairs to the rest. The host carries it out in [`crate::addons::retire`]; this is the check of the params and
//! the routes. Both are methods of the feature `vault-retire`, so a [`Dispatch`](super::Dispatch) routes them with
//! `route_feature`. The service reads and moves files on the thread of the host's handler and answers when it is done, so
//! the add-on knows whether the note was found; the add-on's retention runs on its own thread. Both name a family (EXT-112): none means the
//! main one, an unknown one is refused with `-32602` naming the declared ones.

use super::binding::{Binding, STALE_REQUEST};
use super::folders::AccountFolders;
use crate::addons::layout_note::Families;
use crate::addons::retire::Retirer;
use crate::git::TreeLock;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{VaultList, VaultListed, VaultRetire, VaultRetired};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// How long a retirement waits for the vault's lock (a sync, a save) before it answers an error that the add-on can repeat (SYNC-013, #1390).
const TREE_WAIT: Duration = Duration::from_secs(30);

/// The notes of one add-on in one vault: each account's notes are below that account's own folder (ZAM-045, EXT-099), so the
/// list and the retirement of an account look there and nowhere else.
pub struct VaultService {
    root: PathBuf,
    /// The vault's addons folder setting; the folder of an account is checked against it each time (ADDON-006).
    addons_folder: String,
    folders: Arc<AccountFolders>,
    families: Families,
    /// One retirer per folder and family, one retirement at a time: the link index of the vault it keeps is not shared.
    retirers: Mutex<HashMap<(String, String), Retirer>>,
    /// The vault's lock of the window (SYNC-013): a retirement is carried out inside one hold of it.
    tree: Mutex<TreeLock>,
    /// The source folders are being moved (ADDON-028): a retirement answers an error that the add-on can repeat.
    paused: AtomicBool,
    /// The binding of the services to this vault (EXT-410); none for a service that is used on its own. A retirement that waited for the vault's lock
    /// and finds the binding changed when it has it changes nothing.
    binding: OnceLock<Arc<Binding>>,
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, why)
}

fn failed(why: impl Into<String>) -> RpcError {
    RpcError::new(INTERNAL_ERROR, why)
}

impl VaultService {
    /// `addons_folder` is the vault's addons folder setting and `folders` the folders of the accounts below it (EXT-038).
    pub fn new(root: &Path, addons_folder: &str, folders: Arc<AccountFolders>, families: Families) -> Arc<VaultService> {
        Arc::new(VaultService {
            root: root.to_path_buf(),
            addons_folder: addons_folder.to_string(),
            folders,
            families,
            retirers: Mutex::new(HashMap::new()),
            tree: Mutex::new(TreeLock::for_vault(root)),
            paused: AtomicBool::new(false),
            binding: OnceLock::new(),
        })
    }

    /// The source folders are being moved, or were moved by a newer Shale: nothing is retired until it goes on (ADDON-028, #1389).
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    /// The binding these services belong to (EXT-410), set once by the services of the app before the first request.
    pub fn set_binding(&self, binding: Arc<Binding>) {
        let _ = self.binding.set(binding);
    }

    /// The number of the binding now: none for a service that has no binding, 0 when it is closed.
    fn number(&self) -> Option<u64> {
        self.binding.get().map(|b| b.number())
    }

    /// The vault's lock of the window, which a retirement holds while it moves, trashes or rewrites notes.
    pub fn set_tree(&self, tree: TreeLock) {
        *self.tree.lock().unwrap_or_else(|e| e.into_inner()) = tree;
    }

    /// Runs `f` with the retirer of the folder of `account`'s notes of family `family` (none: the main one).
    fn with_retirer<T>(&self, account: &str, family: Option<&str>, f: impl FnOnce(&mut Retirer) -> T) -> Result<T, RpcError> {
        let layout = self.families.get(family).map_err(|why| invalid(format!("vault.family: {why}")))?;
        let folder = self.folders.family(layout, account);
        let mut retirers = self.retirers.lock().unwrap_or_else(|e| e.into_inner());
        let retirer = retirers.entry((folder.clone(), layout.family_name().to_string())).or_insert_with(|| Retirer::new(&self.root, &self.addons_folder, &folder, layout.clone()));
        retirer.set_others(self.folders.others(layout, &self.families, account));
        Ok(f(retirer))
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
        // an error in Shale while the notes are read is an error for the whole list, never a list without that note, which the add-on would take as deleted (DATA-034);
        // the message of the panic is not passed on, it can hold text of a note
        let listed = self.with_retirer(&l.account, l.family.as_deref(), |r| crate::jobs::catch_job(crate::job_failure::Job::ReadNote, || r.list(&l)))?;
        listed.map_err(|_| failed("a note could not be read because of an error in Shale, so the list is not given"))?.map_err(failed)
    }

    /// A retirement. Its vault is the one of the binding it was asked of: a binding that is closed refuses it at once, and [`VaultService::retire_at`]
    /// looks again when it has the vault's lock (EXT-410).
    pub fn retire(&self, params: &Value) -> Result<VaultRetired, RpcError> {
        let at = self.number();
        if at == Some(0) {
            return Err(failed(STALE_REQUEST));
        }
        self.retire_at(params, at)
    }

    /// [`VaultService::retire`] for the binding that had number `at` when the request came in. The retirement may wait for the vault's lock for a long time
    /// (a sync or a save holds it), and the vault may be switched meanwhile: it is refused, and nothing is changed, when the number is another one by the
    /// time it has the lock (EXT-410, EXT-118).
    fn retire_at(&self, params: &Value, at: Option<u64>) -> Result<VaultRetired, RpcError> {
        let r: VaultRetire = serde_json::from_value(params.clone()).map_err(|e| invalid(e.to_string()))?;
        r.validate().map_err(|e| invalid(e.to_string()))?;
        if self.paused.load(Ordering::SeqCst) {
            return Err(failed("the source folders are being moved into the addons folder, or were moved by a newer Shale: nothing was changed, try again when that is done"));
        }
        let tree = self.tree.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // (the whole carrying out, the keeping of shared files, the trash and the replace, is inside one hold: no save lands in between)
        let held = tree.hold_for(TREE_WAIT).ok_or_else(|| failed("the vault's files are being changed (a sync or a save): nothing was changed, try again in a moment"))?;
        if self.number() != at {
            return Err(failed(STALE_REQUEST));
        }
        self.with_retirer(&r.account, r.family.as_deref(), |ret| ret.retire(&held, &r))?.map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_fixture::item;
    use crate::addons::layout_note::zammad_layout;
    use crate::extension::services::propose::{Grant, Outcome, Propose};
    use crate::vault::Vault;
    use serde_json::json;

    fn service(tag: &str) -> (Arc<VaultService>, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("ext-vault-service-{tag}"));
        (VaultService::new(&d, "addons", AccountFolders::new("Zammad"), Families::new(vec![zammad_layout()]).unwrap()), d)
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
        propose.set_grant(Grant { folders: vec!["addons".into()] });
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

    // spec: DATA-034, EXT-102
    #[test]
    fn data_034_a_panic_while_one_note_is_read_is_an_error_for_the_whole_list_and_never_a_list_without_it() {
        let (s, d) = service("panic");
        let mut v = Vault::open(&d).unwrap();
        let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1000).unwrap();
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        for id in [7, 8] {
            propose.propose(&json!({"account": "Work", "id": id.to_string(), "layout": item(id, "Printer")})).unwrap();
        }
        let out = propose.apply(&mut v, "addons");
        let Outcome::Layout { path, .. } = &out[0] else { panic!("{out:?}") };
        let all = || s.list(&json!({"account": "Work"})).map(|l| l.notes.len());
        assert_eq!(all().unwrap(), 2);
        // the front matter of one note makes the reading fail; the text of the panic holds the text of the note
        let good = std::fs::read_to_string(d.join(path)).unwrap();
        let bad = good.replacen("---\n", &format!("---\nremark: \"SECRET {}\"\n", crate::vault::PANIC_MARKER), 1);
        assert_ne!(good, bad);
        std::fs::write(d.join(path), &bad).unwrap();
        // the break: in `list` call `r.list(&l)` without `catch_job`: the panic goes through the handler of the request
        let refused = all().unwrap_err();
        assert_eq!(refused.code, INTERNAL_ERROR);
        assert!(refused.message.contains("error in Shale") && !refused.message.contains("SECRET"), "{refused:?}");
        assert_eq!(std::fs::read_to_string(d.join(path)).unwrap(), bad);
        // the same service lists again when the note reads
        std::fs::write(d.join(path), &good).unwrap();
        assert_eq!(all().unwrap(), 2);
    }

    // spec: ADDON-028, ADDON-040
    #[test]
    fn addon_028_a_retirement_waits_while_the_source_folders_move_and_nothing_is_changed() {
        let (s, _d) = service("paused");
        let params = json!({"account": "Work", "id": "7", "mode": "trash"});
        s.set_paused(true);
        assert_eq!(s.retire(&params).unwrap_err().code, INTERNAL_ERROR);
        s.set_paused(false);
        assert_eq!(s.retire(&params).unwrap(), VaultRetired { found: false });
    }

    // spec: EXT-112
    #[test]
    fn ext_112_list_and_retire_act_on_the_notes_of_the_named_family_only() {
        use crate::addons::layout_note::contact_layout;
        use crate::addons::layout_note::zammad_fixture::contact_item;
        let d = test_dir::TestDir::new("ext-vault-service-families");
        let mut v = Vault::open(&d).unwrap();
        let folders = AccountFolders::new("Zammad");
        let layouts = vec![zammad_layout(), contact_layout()];
        let s = VaultService::new(&d, "addons", Arc::clone(&folders), Families::new(layouts.clone()).unwrap());
        let propose = Propose::with_families("zammad", folders, layouts, None, 1000).unwrap();
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        // the user 7 and the ticket 7 have the same id: only the family tells them apart
        propose.propose(&json!({"account": "Work", "id": "7", "family": "contact", "layout": contact_item(7, "Julia Agent", &[])})).unwrap();
        propose.propose(&json!({"account": "Work", "id": "7", "layout": item(7, "Printer")})).unwrap();
        propose.apply(&mut v, "addons");
        let keys = |l: &VaultListed| l.notes.iter().map(|n| n.keys.iter().map(|k| k.key.clone()).collect::<Vec<_>>()).collect::<Vec<_>>();
        let main = s.list(&json!({"account": "Work"})).unwrap();
        assert_eq!(keys(&main), [["zammad-account", "zammad-id", "zammad-updated-at", "zammad-queries"]], "none means the main family: its notes only");
        let contacts = s.list(&json!({"account": "Work", "family": "contact"})).unwrap();
        assert_eq!(keys(&contacts), [["zammad-account", "zammad-user-id", "zammad-updated-at"]], "the identity keys and the list keys of the family, and no text");
        let err = s.list(&json!({"account": "Work", "family": "orders"})).unwrap_err();
        assert!(err.code == INVALID_PARAMS && err.message.contains("default, contact"), "{err:?}");
        assert_eq!(s.retire(&json!({"account": "Work", "id": "7", "family": "orders", "mode": "trash"})).unwrap_err().code, INVALID_PARAMS);
        // the contact is retired by its family and the ticket of the same number stays
        assert_eq!(s.retire(&json!({"account": "Work", "id": "7", "family": "contact", "mode": "trash"})).unwrap(), VaultRetired { found: true });
        assert!(s.list(&json!({"account": "Work", "family": "contact"})).unwrap().notes.is_empty());
        assert_eq!(s.list(&json!({"account": "Work"})).unwrap().notes.len(), 1);
        assert_eq!(s.retire(&json!({"account": "Work", "id": "7", "family": "contact", "mode": "trash"})).unwrap(), VaultRetired { found: false });
        assert_eq!(s.retire(&json!({"account": "Work", "id": "7", "mode": "trash"})).unwrap(), VaultRetired { found: true });
    }

    // spec: EXT-410
    #[test]
    fn ext_410_a_retirement_that_has_the_lock_after_the_vault_was_switched_changes_nothing() {
        use crate::extension::services::binding::Works;
        let (s, d) = service("switched");
        let mut v = Vault::open(&d).unwrap();
        let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1000).unwrap();
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        propose.propose(&json!({"account": "Work", "id": "7", "layout": item(7, "Printer")})).unwrap();
        propose.apply(&mut v, "addons");
        let works = Works::default();
        let binding = Arc::new(Binding::default());
        works.open(&binding);
        s.set_binding(Arc::clone(&binding));
        let params = json!({"account": "Work", "id": "7", "mode": "trash"});
        let at = s.number();
        assert!(at.is_some_and(|n| n > 0));
        // another vault is bound while the retirement waits for the lock: when it has it, the number is another one
        works.open(&binding);
        let refused = s.retire_at(&params, at).unwrap_err();
        assert_eq!((refused.code, refused.message.as_str()), (INTERNAL_ERROR, STALE_REQUEST));
        assert_eq!(s.list(&json!({"account": "Work"})).unwrap().notes.len(), 1, "the note is where it was");
        // a binding that is closed refuses at once; a retirement that is asked of the bound one goes through
        binding.close();
        assert_eq!(s.retire(&params).unwrap_err().message, STALE_REQUEST);
        works.open(&binding);
        assert_eq!(s.retire(&params).unwrap(), VaultRetired { found: true });
    }
}
