//! The forge views in the app: showing the tab, what a click in it asks for, the frame's work and the made-up accounts of `--view forge` (FRG-130, FRG-132,
//! FRG-135, FRG-139). The accounts are the ones of the forge add-on in the settings (`[[addons.forge.accounts]]`, EXT-104); the source is the add-on's helper
//! through `extension::forge`, started when there is an account and the add-on is installed and on.

use super::{ShaleApp, View};
use crate::forge::follow::Followed;
use crate::forge::view::{self, Ask};
use crate::forge::{fake, AccountEntry, AddonNote, ForgeRef, ItemKind, Kind, ADDON};
use crate::i18n::tr_args;
use eframe::egui::{Context, Ui};
use std::time::Duration;

/// The repositories of an account's `repos` value: a list of names, or one text with a name on each line or between commas.
fn repos_of(value: Option<&serde_json::Value>) -> Vec<String> {
    let names: Vec<String> = match value {
        // (the manifest's list of records with one column `name`; a plain list of names reads too)
        Some(serde_json::Value::Array(a)) => a.iter().filter_map(|v| v.get("name").and_then(|n| n.as_str()).or_else(|| v.as_str()).map(str::to_string)).collect(),
        Some(serde_json::Value::String(s)) => s.split(|c: char| c == ',' || c.is_whitespace()).map(str::to_string).collect(),
        _ => Vec::new(),
    };
    names.into_iter().map(|n| crate::forge::text::line(&n)).filter(|n| !n.is_empty()).take(200).collect()
}

/// The accounts of the forge add-on as the settings hold them.
pub(crate) fn forge_accounts(addons: &serde_json::Map<String, serde_json::Value>) -> Vec<AccountEntry> {
    crate::extension::accounts::model::read(addons, ADDON)
        .into_iter()
        .map(|a| AccountEntry {
            write: a.values.get("write").and_then(|v| v.as_bool()).unwrap_or(false),
            kind: Kind::parse(a.values.get("kind").and_then(|v| v.as_str()).unwrap_or_default()),
            repos: repos_of(a.values.get("repos")),
            name: crate::forge::text::line(&a.name),
            url: a.url.clone(),
            id: a.id,
        })
        .collect()
}

/// The note and the button for the forge add-on when it cannot be used: none when it can (the Matrix precedent, EXT-186).
pub(crate) fn forge_note(down: Option<crate::extension::app::runs::Down>) -> Option<AddonNote> {
    use crate::extension::app::runs::Down;
    let name = crate::extension::app::page::name_of(ADDON);
    let args = [("name", name.as_str())];
    let (note, button) = match down? {
        Down::NotInstalled => (tr_args("forge-addon-missing", &args), tr_args("addon-page-missing-button", &args)),
        Down::Off => (tr_args("forge-addon-off", &args), tr_args("addon-page-off-button", &args)),
    };
    Some(AddonNote { note, button, addon: ADDON.to_string() })
}

/// What the host's index holds of the item a note follows: its kind and the time it was updated at, in seconds. The payload comes from a file on disk and is not trusted: it is read
/// with the type's own check, and an item that fails it is not there. A GitLab merge request (`!`) is a pull request; of a `#` the index says which it is.
fn indexed(index: &crate::extension::services::index::Index, f: &Followed) -> Option<(ItemKind, i64)> {
    let kinds: &[(&str, ItemKind)] = if f.bang { &[("pull", ItemKind::Pull)] } else { &[("issue", ItemKind::Issue), ("pull", ItemKind::Pull)] };
    kinds.iter().find_map(|(word, kind)| {
        let item = index.get(&f.account, &f.repo, &format!("{word}/{}", f.number))?;
        let Some(shale_source_protocol::Payload::Other(value)) = &item.payload else { return None };
        let row: shale_source_protocol::ForgeItem = serde_json::from_value(value.clone()).ok()?;
        row.check().ok()?;
        Some((*kind, crate::forge::parse_time(&row.updated)?))
    })
}

impl ShaleApp {
    /// The forge tab on screen: `r` is the list its view says.
    pub fn forge_view(&mut self, ui: &mut Ui, r: Option<ForgeRef>) {
        let font = self.fonts.area(crate::fonts::Area::Social);
        let asks = crate::fonts::with_area(ui, &font, |ui| view::show(ui, &mut self.forge, r.as_ref()));
        for a in asks {
            self.forge_ask(a);
        }
    }

    /// Do what the forge view or the sidebar's Forges section asked for.
    pub fn forge_ask(&mut self, a: Ask) {
        match a {
            Ask::Open { r, new_tab } => self.open_forge(r, new_tab),
            Ask::OpenUrl(url) => crate::ui_text::open_web(&url),
            Ask::OpenAddon(id) => self.open_addon_page(&id, None),
            Ask::OpenNote(rel) => self.actions.push(crate::app::Action::Open { rel, new_tab: false }),
        }
    }

    /// Show a list: in the active tab when it is a forge tab, else in a forge tab that already shows it, else in a new tab.
    pub fn open_forge(&mut self, r: ForgeRef, new_tab: bool) {
        let same = self.tabbar.tabs.iter().position(|t| t.view == View::forge(Some(r.clone())));
        let active_is_forge = self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.view.is_forge());
        match (new_tab, same) {
            (_, Some(i)) => self.tabbar.active = i,
            (false, None) if active_is_forge => self.show_view(View::forge(Some(r)), false),
            _ => self.show_view(View::forge(Some(r)), true),
        }
        self.remember_open_files();
    }

    /// Every frame: the accounts of the settings, the source, and what the source delivered; its messages are shown as toasts.
    pub fn forge_tick(&mut self, ctx: &Context) {
        self.forge.set_ctx(ctx);
        if self.forge.demo {
            self.forge.now = fake::NOW;
        } else {
            self.forge.now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
            self.forge.addon_note = forge_note(self.addons_app.runner().down(ADDON));
            let entries = forge_accounts(&self.cfg.addons);
            // the helper learns an account's settings from its record, never the token (FRG-114): the same record the other add-ons get
            // read once for each state of the installed set: `Cached` keeps a manifest, a missing one too (EXT-155)
            let manifest = self.addons_app.manifest(ADDON);
            let records = crate::extension::accounts::model::read(&self.cfg.addons, ADDON).iter().map(|a| (a.id.clone(), crate::extension::app::target::record_of(a, manifest.as_ref()))).collect();
            crate::extension::forge::set_records(records);
            self.forge.sync_accounts(&entries);
            self.forge_drafts();
            if !entries.is_empty() {
                let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
                crate::extension::forge::allow_accounts(&ids);
                if !self.forge.has_source() {
                    self.forge.set_source(crate::extension::forge::start(self.forge.waker()));
                }
                // the first account brings the Forges icon to the ribbon, once (a person who takes it off does not get it back)
                if !std::mem::replace(&mut self.forge.accounts_seen, true) && self.side.layout.restore(crate::sidebar::Item::FORGE) {
                    self.side.layout.store(&mut self.cfg);
                    self.save_config();
                }
            }
        }
        if self.forge.tick() {
            ctx.request_repaint();
        }
        if self.forge.waiting() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        for m in std::mem::take(&mut self.forge.messages) {
            self.toast(m);
        }
    }

    /// The file of unsent texts: in the data folder of Shale, and never where the open vault is (FRG-187). Made once, and told which vault is open.
    fn forge_drafts(&mut self) {
        if self.forge.composer.store.path().is_none() {
            self.forge.composer.store = crate::forge::drafts::default_path().map(crate::forge::drafts::Store::at).unwrap_or_default();
        }
        self.forge.composer.store.set_vault(self.vault.as_ref().map(|v| v.root.as_path()));
        // Follow makes a note in the open vault (FRG-203): without one the button is off, with the reason. Another vault drops what belonged to the old one; the notes are looked at
        // only when a forge view is on screen or a comparison with the index is due, never on every save
        self.forge.follow.vault_open = self.vault.is_some();
        self.forge.follow.vault_seen(self.vault.as_ref());
        let showing = self.forge.showing();
        self.forge.follow.refresh(self.vault.as_ref(), showing);
        self.forge_updates();
    }

    /// The followed notes are brought up to date (FRG-203): when a run of the index ended well, or a vault with such notes opened, each note is compared once with the item the host's
    /// index holds, and the ones that are older are asked for one after the other. Only on the computer that syncs this vault and only while the add-on is on; it reads no file and
    /// no network by itself (the request goes through the add-on, and its proposal through the host's layout merge, which never makes a note that is not there).
    fn forge_updates(&mut self) {
        if self.forge.follow.check_due() {
            let root = self.vault.as_ref().map(|v| v.root.clone());
            // (the comparison is made, and its reason spent, also where nothing is asked: the next run is the next reason)
            let handle = self.addons_app.index_for_updates(&self.cfg.enabled_addons, root.as_deref(), &crate::git::host_name(), ADDON);
            self.forge.follow.compare(|f| handle.and_then(|h| h.with(|index| indexed(index, f))));
        }
        if let Some(cmd) = self.forge.follow.next_update() {
            self.forge.send_cmd(cmd);
        }
    }

    /// `--view forge…`: the made-up accounts (a Forgejo one and a GitHub one) with a list and its detail: `forge` (issues), `forge-hostile` (the issue with hostile
    /// text), `forge-pulls` (pull requests with CI) and `forge-commits`.
    pub(crate) fn show_forge_demo(&mut self, view: &str) {
        self.forge = crate::forge::state::ForgeState::new();
        self.forge.demo = true;
        self.forge.now = fake::NOW;
        self.forge.sync_accounts(&fake::accounts());
        // (the drafts of the demo are kept in a folder of its own, never in the real one)
        self.forge.composer.store = crate::forge::drafts::Store::at(crate::userdirs::temp_dir().join(format!("shale-forge-demo-{}", std::process::id())).join("drafts.json"));
        self.forge.set_source(Box::new(fake::FakeSource::new(self.forge.waker())));
        self.side.layout.restore(crate::sidebar::Item::FORGE);
        let (kind, sel) = match view {
            "forge-hostile" => (ItemKind::Issue, fake::HOSTILE),
            "forge-pulls" => (ItemKind::Pull, "101"),
            "forge-commits" => (ItemKind::Commit, ""),
            _ => (ItemKind::Issue, "1"),
        };
        let r = ForgeRef::new(fake::FORGEJO, fake::MAIN_REPO, kind);
        if !sel.is_empty() {
            self.forge.ui_of(&r).sel = Some(sel.to_string());
        }
        self.show_view(View::forge(Some(r)), false);
    }
}
