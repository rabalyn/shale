//! Shared lists, the host side (#1780, ADR-0091, EXT-561 to EXT-569): [`Lists`] is the [`Source`] the view reads. It asks the add-ons
//! that have `shared-lists` for the lists on the screen, checks and cleans what comes back, keeps the last state on this computer and
//! reads the add-on's icon pack. It names no add-on and no server.
//!
//! The window calls [`Lists::tick`] once a frame; the view calls [`Source::in_view`] for what it draws.

mod changes;
mod changes_ask;
mod changes_undo;
mod changes_value;
mod changes_view;
mod convert;
pub mod kept;
mod round;
mod schedule;
mod window;
pub mod write;

#[cfg(test)]
pub(crate) use changes::account_folder;
pub use changes::{waiting_count, waiting_folders};

use crate::extension::chat::link::{link_for, AddonLink};
use crate::extension::chat::ChatLink;
use crate::extension::host::Pending;
use crate::extension::net::NetService;
use crate::extension::texts::Package;
use crate::icon_pack::Pack;
use crate::list_model::{Account, Ask, AskFail, Key, Offer, Source};
use serde_json::Value;
use shale_source_protocol::{AccountRecord, Manifest};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use window::Seen;

/// The features the host offers an add-on with `[shared_lists]` (EXT-561), and the writing one when the manifest names forms to write (EXT-593).
pub fn features(manifest: Option<&Manifest>) -> Vec<&'static str> {
    use shale_source_protocol::feature::{SHARED_LISTS, SHARED_LISTS_WRITE};
    match manifest.and_then(|m| m.shared_lists.as_ref()) {
        Some(lists) if !lists.write.is_empty() => vec![SHARED_LISTS, SHARED_LISTS_WRITE],
        Some(_) => vec![SHARED_LISTS],
        None => Vec::new(),
    }
}

/// What of the helper's link a source needs.
pub trait Link: Send + Sync {
    fn request(&self, method: &str, params: Value) -> Pending;
    fn generation(&self) -> u64;
    fn allow_account(&self, id: &str);
    /// The broker that lets one write through, while a helper runs that can change lists.
    fn writer(&self) -> Option<Arc<NetService>> {
        None
    }
}

impl Link for AddonLink {
    fn request(&self, method: &str, params: Value) -> Pending {
        ChatLink::request(self, method, params)
    }
    fn generation(&self) -> u64 {
        ChatLink::generation(self)
    }
    fn allow_account(&self, id: &str) {
        ChatLink::allow_account(self, id);
    }
    fn writer(&self) -> Option<Arc<NetService>> {
        AddonLink::writer(self)
    }
}

/// An installed, switched-on add-on with shared lists, as the settings and its manifest say.
#[derive(Clone, Debug)]
pub struct AddonInput {
    pub id: String,
    pub name: String,
    pub icon: String,
    /// Seconds between two readings of a list in view.
    pub refresh: u32,
    /// None: the manifest names no way to write. Else whether a request may be sent twice (EXT-597).
    pub write: Option<bool>,
    pub accounts: Vec<AccountInput>,
    /// Its icon pack; none without one or with the pictures switched off.
    pub pack: Option<PackFile>,
    /// Moves when the installed set does: the pack is then read again.
    pub installed: u64,
}

/// The file of an icon pack in an add-on's package.
#[derive(Clone, Debug)]
pub struct PackFile {
    pub package: Package,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct AccountInput {
    pub id: String,
    pub name: String,
    /// The account's settings, never a secret; its `url` is the server's address.
    pub record: AccountRecord,
}

struct Addon {
    id: String,
    name: String,
    icon: String,
    accounts: Vec<round::Watched>,
    /// The file's name and the installed generation the pack was read at.
    pack_from: Option<(String, u64)>,
    pack: Option<Arc<Pack>>,
}

type Links = Box<dyn Fn(&str) -> Arc<dyn Link> + Send>;

/// The source of shared lists of all add-ons.
pub struct Lists {
    data_root: PathBuf,
    links: Links,
    addons: Vec<Addon>,
    in_view: HashMap<Key, BTreeSet<String>>,
    generation: u64,
    open: Option<Key>,
    seen: Option<Seen>,
}

impl Lists {
    pub fn new(data_root: PathBuf) -> Lists {
        Lists::with_links(data_root, Box::new(|addon| link_for(addon) as Arc<dyn Link>))
    }

    /// With the links to the add-ons that `links` gives, for a caller that serves them itself.
    pub(crate) fn with_links(data_root: PathBuf, links: Links) -> Lists {
        Lists { data_root, links, addons: Vec::new(), in_view: HashMap::new(), generation: 0, open: None, seen: None }
    }

    /// Takes the add-ons and accounts as they are now. An account that is gone, or has another address, loses what is held in memory,
    /// with a request that is out; its kept file is removed where the account is removed, not here.
    pub fn configure(&mut self, inputs: Vec<AddonInput>) {
        let mut old = std::mem::take(&mut self.addons);
        for input in inputs {
            let before = old.iter().position(|a| a.id == input.id).map(|i| old.swap_remove(i));
            self.addons.push(configured(&self.data_root, before, input));
        }
        self.generation += 1;
    }

    /// One frame: takes what the view said it shows, the answers that came, and sends what is due. `negotiated` says whether an
    /// add-on's running helper listed `shared-lists`. Returns when to look again at the latest; none with nothing in view and nothing out.
    pub fn poll(&mut self, now: i64, negotiated: &dyn Fn(&str) -> bool) -> Option<Duration> {
        let mut in_view = std::mem::take(&mut self.in_view);
        let mut wake: Option<Duration> = None;
        for addon in &mut self.addons {
            if addon.accounts.is_empty() {
                continue;
            }
            let link = (self.links)(&addon.id);
            let world = round::World { link: link.as_ref(), negotiated: negotiated(&addon.id), now, data_root: &self.data_root };
            for account in &mut addon.accounts {
                if account.tick(in_view.remove(&account.key), &world) {
                    self.generation += 1;
                }
                wake = [wake, account.wake(now)].into_iter().flatten().min();
            }
        }
        wake
    }

    /// The account the person asked to open (for a refused key), once.
    pub fn take_open_account(&mut self) -> Option<Key> {
        self.open.take()
    }

    fn account_mut(&mut self, key: &Key) -> Option<&mut round::Watched> {
        self.addons.iter_mut().find(|a| a.id == key.addon)?.accounts.iter_mut().find(|a| a.key == *key)
    }
}

/// The state of one add-on for `input`, keeping what `before` still holds.
fn configured(data_root: &std::path::Path, before: Option<Addon>, input: AddonInput) -> Addon {
    let (mut accounts, pack_from, pack) = before.map(|a| (a.accounts, a.pack_from, a.pack)).unwrap_or_default();
    let refresh = i64::from(input.refresh);
    let mut now_accounts = Vec::with_capacity(input.accounts.len());
    for account in input.accounts {
        let held = accounts.iter().position(|w| w.key.account == account.id && w.record.url == account.record.url).map(|i| accounts.swap_remove(i));
        now_accounts.push(match held {
            Some(mut watched) => {
                watched.changed(input.name.clone(), account.name, account.record, refresh, input.write);
                watched
            }
            None => {
                let key = Key { addon: input.id.clone(), account: account.id };
                round::Watched::new(key, input.name.clone(), account.name, account.record, refresh, input.write, data_root)
            }
        });
    }
    let from = input.pack.as_ref().map(|p| (p.name.clone(), input.installed));
    let pack = if from == pack_from { pack } else { input.pack.as_ref().and_then(|p| window::read_pack(&input.id, p)) };
    Addon { id: input.id, name: input.name, icon: input.icon, accounts: now_accounts, pack_from: from, pack }
}

impl Source for Lists {
    fn offers(&self) -> Vec<Offer> {
        self.addons.iter().filter(|a| !a.accounts.is_empty()).map(|a| Offer { addon: a.id.clone(), name: convert::line(&a.name, 200), icon: a.icon.clone() }).collect()
    }

    fn accounts(&self, addon: &str) -> Vec<Arc<Account>> {
        self.addons.iter().filter(|a| a.id == addon).flat_map(|a| a.accounts.iter().map(|w| w.view.clone())).collect()
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn in_view(&mut self, key: &Key, lists: &[String]) {
        self.in_view.entry(key.clone()).or_default().extend(lists.iter().cloned());
    }

    fn refresh(&mut self, key: &Key) {
        if let Some(account) = self.account_mut(key) {
            account.refresh_by_hand();
        }
    }

    fn pack(&self, addon: &str) -> Option<Arc<Pack>> {
        self.addons.iter().find(|a| a.id == addon)?.pack.clone()
    }

    fn open_account(&mut self, key: &Key) {
        self.open = Some(key.clone());
    }

    fn change(&mut self, key: &Key, ask: Ask) -> Result<(), AskFail> {
        let done = self.account_mut(key).ok_or(AskFail::Gone)?.ask(ask);
        self.generation += 1;
        done
    }

    fn dismiss(&mut self, key: &Key) {
        if let Some(account) = self.account_mut(key) {
            account.dismiss();
            self.generation += 1;
        }
    }
}

#[cfg(test)]
mod changes_tests;
#[cfg(test)]
mod tests;
