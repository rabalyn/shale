//! The write question (EXT-020, EXT-033, EXT-120): an add-on that proposes a note into a folder the person has not granted is held, and the
//! window asks, in a dialog that names the add-on and the vault-relative folders it would write into (the first time every account and
//! family folder, resolved; later only the new ones), with Allow and Not now. The answer Allow adds exactly those folders to the add-on's
//! grant in `addon_grants` of the vault's settings, which Settings → Add-ons shows and revokes ([`super::grant`]); Not now keeps the
//! proposals held and the question is not asked again in this run. What the grant covers is written meanwhile.

use super::grant::WriteGrant;
use super::page::title_of;
use super::services::Services;
use super::AddonsApp;
use crate::extension::accounts::model;
use crate::extension::services::propose::{normalized, Grant};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// What the dialog says: the add-on and the vault folders its notes would go into that the grant does not cover yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub id: String,
    /// The add-on's name, as the page lists it.
    pub name: String,
    /// The folders, vault-relative and resolved: every account and family folder at the first question, later only the new ones.
    pub folders: Vec<String>,
    /// The add-on has a grant already: this asks for more.
    pub again: bool,
}

impl Ask {
    /// The question in words.
    pub fn text(&self) -> String {
        let folders = self.folders.join(", ");
        match self.again {
            false => format!("{} wants to write notes into this vault, into {folders}.", self.name),
            true => format!("{} wants to write notes into more folders of this vault: {folders}.", self.name),
        }
    }
}

/// The person said Allow to `folders`: they are added to the add-on's grant, which names exactly what the question named (EXT-120). False when
/// the grant had them all already.
pub fn allow(grants: &mut BTreeMap<String, WriteGrant>, id: &str, folders: &[String]) -> bool {
    let grant = grants.entry(id.to_string()).or_default();
    let before = grant.folders.clone();
    grant.folders.extend(folders.iter().filter_map(|f| normalized(f)));
    grant.folders.sort();
    grant.folders.dedup();
    grant.folders != before
}

/// The question for add-on `id` whose services are `services`, given its `grant` in the open vault and the ids of its `accounts` (EXT-120); none while
/// no proposal is held for a folder the grant does not cover.
fn ask_of(id: &str, services: &Services, grant: Option<&WriteGrant>, accounts: &[String]) -> Option<Ask> {
    let covered = Grant { folders: grant.map(|g| g.folders.clone()).unwrap_or_default() };
    let held = services.held_folders(&covered);
    if held.is_empty() {
        return None;
    }
    let mut folders = services.write_folders(accounts);
    folders.extend(held);
    folders.retain(|f| !covered.covers(f));
    folders.sort();
    folders.dedup();
    Some(Ask { id: id.to_string(), name: title_of(id), folders, again: !covered.folders.is_empty() })
}

impl AddonsApp {
    /// The person said Not now: the proposals stay held and the question is not asked again in this run (Settings → Add-ons shows that
    /// the add-on has not asked yet, EXT-087; a restart asks again).
    pub fn decline_consent(&mut self, id: &str) {
        self.consent_declined.insert(id.to_string());
    }

    /// Every frame, after the proposals were offered to [`AddonsApp::apply_proposals`]: the add-ons whose proposals are held because the grant in
    /// the open vault (`grants` is its `addon_grants`) does not cover their folder, each with the folders to ask about (EXT-120): every account and
    /// family folder, resolved and vault-relative (`addons` is the settings file's table), that the grant does not cover. An add-on whose held
    /// notes are all covered is not asked about.
    pub fn consent_asks(&self, grants: &BTreeMap<String, WriteGrant>, addons: &Map<String, Value>) -> Vec<Ask> {
        let mut out = Vec::new();
        for (id, running) in self.hosts.iter().filter(|(id, _)| !self.consent_declined.contains(*id)) {
            let accounts: Vec<String> = model::read(addons, id).into_iter().map(|a| a.id).collect();
            out.extend(ask_of(id, &running.services, grants.get(id), &accounts));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_fixture::{contact_item, item};
    use crate::addons::layout_note::{contact_layout, zammad_layout};
    use crate::extension::net::NetService;
    use crate::extension::services::propose::Outcome;
    use crate::extension::services::spool::Spool;
    use crate::extension::services::ServiceHandler;
    use crate::vault::Vault;
    use serde_json::json;
    use shale_source_protocol::framing::{Id, Request};
    use shale_source_protocol::{feature, methods, KeyValue, Manifest};
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;
    use test_dir::TestDir;

    /// The services of an add-on with two families, the tickets in the account's folder and the contacts in a folder of their own.
    fn services(dir: &TestDir) -> Arc<Services> {
        let mut manifest: Manifest = toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the Zammad add-on reads");
        manifest.note_layout = Some(zammad_layout());
        manifest.note_layouts = vec![contact_layout()];
        let s = Services::new("zammad", Some(&manifest), Arc::new(NetService::new()), Arc::new(Spool::new(&dir.join("spool")).unwrap()));
        s.bind(Some(dir), "addons");
        s
    }

    fn send(s: &Services, account: &str, params: serde_json::Value) {
        let request = Request { id: Id::Number(1), method: methods::VAULT_PROPOSE.to_string(), params };
        let features = [feature::VAULT_LAYOUT, feature::VAULT_FAMILIES].map(str::to_string);
        s.handle(&request, &HashSet::from([account.to_string()]), &features).unwrap();
    }

    fn ticket(s: &Services, account: &str, id: u64) {
        let mut layout = item(id, "Printer");
        layout.keys.iter_mut().find(|k| k.key == "zammad-account").unwrap().value = KeyValue::Text(account.to_string());
        send(s, account, json!({"account": account, "id": id.to_string(), "layout": layout}));
    }

    fn contact(s: &Services, id: u64) {
        send(s, "Work", json!({"account": "Work", "id": id.to_string(), "family": "contact", "layout": contact_item(id, "Julia Agent", &[])}));
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    fn grant(folders: &[&str]) -> WriteGrant {
        WriteGrant { folders: strings(folders) }
    }

    // spec: EXT-120, EXT-020
    #[test]
    fn ext_120_the_question_names_every_account_and_family_folder_resolved_and_vault_relative() {
        let d = TestDir::new("consent-names");
        let s = services(&d);
        s.set_account_folders(HashMap::from([("Work".to_string(), "Zammad-Work".to_string()), ("Home".to_string(), "  ".to_string())]));
        s.set_family_folders(HashMap::from([("contact".to_string(), "Kontakte/Zammad".to_string())]));
        ticket(&s, "Work", 1);
        let accounts = strings(&["Work", "Home"]);
        let ask = ask_of("zammad", &s, None, &accounts).expect("a proposal is held");
        // the account folders (the one that names none has the add-on's own) and the family folder with the person's rename, below the addons folder
        assert_eq!(ask.folders, ["addons/Kontakte/Zammad", "addons/Zammad", "addons/Zammad-Work"]);
        assert!(!ask.again && ask.name == "Zammad");
        let text = ask.text();
        assert!(ask.folders.iter().all(|f| text.contains(f.as_str())) && !text.contains("more folders"), "{text}");
        // without a rename the contacts have the folder of the manifest
        s.set_family_folders(HashMap::new());
        assert_eq!(ask_of("zammad", &s, None, &accounts).unwrap().folders, ["addons/Zammad", "addons/Zammad-Kontakte", "addons/Zammad-Work"]);
        // nothing held: nothing to ask
        assert_eq!(ask_of("zammad", &services(&TestDir::new("consent-none")), None, &accounts), None);
    }

    // spec: EXT-120, EXT-033
    #[test]
    fn ext_120_allow_stores_exactly_the_folders_asked_about() {
        let d = TestDir::new("consent-allow");
        let s = services(&d);
        s.set_account_folders(HashMap::from([("Work".to_string(), "Zammad-Work".to_string())]));
        ticket(&s, "Work", 1);
        let ask = ask_of("zammad", &s, None, &strings(&["Work"])).unwrap();
        let mut grants = BTreeMap::new();
        assert!(allow(&mut grants, "zammad", &ask.folders));
        assert_eq!(grants["zammad"].folders, ["addons/Zammad-Kontakte", "addons/Zammad-Work"], "no more and no fewer than the question named");
        assert!(!allow(&mut grants, "zammad", &ask.folders), "a grant that has them is not made again");
        // a folder is stored in one form, and one that cannot be a folder is not stored
        let mut other = BTreeMap::new();
        assert!(allow(&mut other, "paper", &strings(&["/addons//Paper/", "../out"])));
        assert_eq!(other["paper"].folders, ["addons/Paper"]);
        // with the grant the question ends
        assert_eq!(ask_of("zammad", &s, grants.get("zammad"), &strings(&["Work"])), None);
    }

    // spec: EXT-120, EXT-112
    #[test]
    fn ext_120_a_write_into_a_folder_the_grant_does_not_name_is_held_and_the_new_question_names_only_the_new_folders() {
        let d = TestDir::new("consent-held");
        let s = services(&d);
        let mut v = Vault::open(&d).unwrap();
        s.set_account_folders(HashMap::from([("Work".to_string(), "Zammad-Work".to_string())]));
        // the person granted the tickets' folder only; a family added by an update brings contacts
        let granted = grant(&["addons/Zammad-Work"]);
        ticket(&s, "Work", 1);
        contact(&s, 5);
        ticket(&s, "Work", 2);
        let out = s.apply(&mut v, Grant { folders: granted.folders.clone() });
        let written: Vec<String> = out
            .iter()
            .map(|o| match o {
                Outcome::Layout { id, path, .. } => format!("{id} {}", crate::vault::rel_to_string(path).split('/').take(2).collect::<Vec<_>>().join("/")),
                other => panic!("only written notes: {other:?}"),
            })
            .collect();
        assert_eq!(written, ["1 addons/Zammad-Work", "2 addons/Zammad-Work"], "what the grant covers goes on meanwhile, past the held contact");
        let ask = ask_of("zammad", &s, Some(&granted), &strings(&["Work"])).expect("the contact is held and asks again");
        assert_eq!(ask.folders, ["addons/Zammad-Kontakte"], "only the new folder");
        assert!(ask.again && ask.text().contains("more folders") && ask.text().contains("addons/Zammad-Kontakte") && !ask.text().contains("Zammad-Work"), "{}", ask.text());
        // Not now keeps it held: nothing is written and the question stays open for the window to hold back
        assert!(s.apply(&mut v, Grant { folders: granted.folders.clone() }).is_empty());
        assert!(!s.all_written());
    }

    // spec: EXT-120, EXT-038, EXT-111
    #[test]
    fn ext_120_allow_adds_the_new_folders_for_an_added_family_a_renamed_folder_and_a_new_account() {
        let d = TestDir::new("consent-adds");
        let s = services(&d);
        let mut v = Vault::open(&d).unwrap();
        let mut grants = BTreeMap::new();
        let round = |s: &Services, grants: &mut BTreeMap<String, WriteGrant>, v: &mut Vault, accounts: &[&str]| -> (Vec<String>, usize) {
            let ask = ask_of("zammad", s, grants.get("zammad"), &strings(accounts)).expect("something is held");
            assert!(allow(grants, "zammad", &ask.folders));
            let out = s.apply(v, Grant { folders: grants["zammad"].folders.clone() });
            assert!(s.all_written(), "after Allow nothing is held: {out:?}");
            (ask.folders, out.len())
        };
        // the first question: the ticket family
        ticket(&s, "Work", 1);
        assert_eq!(round(&s, &mut grants, &mut v, &["Work"]), (strings(&["addons/Zammad", "addons/Zammad-Kontakte"]), 1));
        // a family added by an update: its contacts go into a folder the grant does not name yet
        s.set_family_folders(HashMap::from([("contact".to_string(), "Kontakte".to_string())]));
        contact(&s, 5);
        assert_eq!(round(&s, &mut grants, &mut v, &["Work"]), (strings(&["addons/Kontakte"]), 1), "a folder renamed in Settings asks for the new one only");
        // a new account with a folder of its own
        s.set_account_folders(HashMap::from([("Home".to_string(), "Zammad-Home".to_string())]));
        ticket(&s, "Home", 9);
        assert_eq!(round(&s, &mut grants, &mut v, &["Work", "Home"]), (strings(&["addons/Zammad-Home"]), 1));
        assert_eq!(grants["zammad"].folders, ["addons/Kontakte", "addons/Zammad", "addons/Zammad-Home", "addons/Zammad-Kontakte"]);
    }
}
