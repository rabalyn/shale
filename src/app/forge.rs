//! The forge views in the app: showing the tab, what a click in it asks for, the frame's work and the made-up accounts of `--view forge` (FRG-130, FRG-132,
//! FRG-135, FRG-139). The accounts are the ones of the forge add-on in the settings (`[[addons.forge.accounts]]`, EXT-104); the source is the add-on's helper
//! through `extension::forge`, started when there is an account and the add-on is installed and on.

use super::{ShaleApp, View};
use crate::forge::follow::Followed;
use crate::forge::view::{self, Ask};
use crate::forge::{fake, AccountEntry, AddonNote, ForgeRef, ItemKind, Kind, ADDON};
use crate::i18n::tr_args;
use crate::keys::Scope;
use crate::settings_file::has_addon_account;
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
    /// The star key of the forge tree, while the tree has the keyboard (FRG-297).
    fn forge_tree_keys(&mut self, ui: &Ui) {
        if self.shortcuts_blocked() {
            return;
        }
        let pane = self.panes.drawn();
        if ui.memory(|m| m.has_focus(crate::forge::nav::tree_id(pane))) {
            if ui.input_mut(|i| self.keymap.poll(i, Scope::FORGE_TREE)) == Some(crate::keys::Action::FORGE_STAR) {
                self.forge.nav.star_key = true;
            }
        } else if pane == self.panes.focused {
            self.keymap.cancel(Scope::FORGE_TREE);
        }
    }

    /// The forge tab on screen: `r` is the list its view says.
    pub fn forge_view(&mut self, ui: &mut Ui, r: Option<ForgeRef>) {
        self.forge_tree_keys(ui);
        let font = self.fonts.area(crate::fonts::Area::Social);
        let width = self.cfg.widths.addon_tree_width;
        let pane = self.panes.drawn();
        let place = view::Place { pane, focused: pane == self.panes.focused };
        let mut env = view::Env { place, vault: self.vault.as_ref().map(|v| v.root.as_path()), folds: &mut self.vdata.state.tree_folds, width: &mut self.cfg.widths.addon_tree_width };
        let asks = crate::fonts::with_area(ui, &font, |ui| view::show(ui, &mut self.forge, r.as_ref(), &mut env));
        if width != self.cfg.widths.addon_tree_width {
            self.save_config();
        }
        for a in asks {
            self.forge_ask(a);
        }
    }

    /// Do what the forge view asked for.
    pub fn forge_ask(&mut self, a: Ask) {
        match a {
            Ask::Open { r, new_tab } => self.open_forge(r, new_tab),
            Ask::OpenUrl(url) => crate::ui_text::open_web(&url),
            Ask::OpenAddon(id) => self.open_addon_page(&id, None),
            Ask::OpenNote(rel) => self.actions.push(crate::app::Action::Open { rel, new_tab: false }),
            Ask::Search(words) => {
                let mut picker = crate::picker::Picker::new(crate::picker::Source::Everything);
                // (the prefix of the forges, `g:` FRG-202)
                picker.query = format!("g:{words}");
                self.open_modal(crate::app::Modal::Picker(picker));
            }
            Ask::Favourite { account, repo, on } => {
                self.set_forge_favourite(&account, &repo, on);
            }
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
        // (this thread draws the window: it gets the chips of notes, `link_chip`; an export on a job of its own gets none)
        crate::link_chip::this_is_the_window();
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
            self.forge_records();
            self.forge.sync_accounts(&entries);
            // (an account that the settings have again keeps its unsent texts, FRG-010)
            let cfg = &self.cfg;
            self.forge.composer.accounts_back(|a| has_addon_account(cfg, ADDON, a));
            let declared = manifest.as_ref().and_then(|m| m.link_assist.clone());
            self.forge_links(ctx, &entries, declared);
            self.forge_drafts();
            if !entries.is_empty() {
                let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
                crate::extension::forge::allow_accounts(&ids);
                if !self.forge.has_source() {
                    self.forge.set_source(crate::extension::forge::start(self.forge.waker()));
                }
            }
        }
        if self.forge.tick() {
            ctx.request_repaint();
        }
        if self.forge.waiting() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        // a run or a list of checks that is going on is asked for again when it is due (FRG-232): the window wakes then, for the time that is left and not every frame
        if let Some(wait) = self.forge.wake_in {
            ctx.request_repaint_after(wait);
        }
        for m in std::mem::take(&mut self.forge.messages) {
            self.toast(m);
        }
    }

    /// The accounts' records that the source tells the add-on (FRG-114): the settings' as they are now.
    pub(crate) fn forge_records(&mut self) {
        let manifest = self.addons_app.manifest(ADDON);
        let records = crate::extension::accounts::model::read(&self.cfg.addons, ADDON).iter().map(|a| (a.id.clone(), crate::extension::app::target::record_of(a, manifest.as_ref()))).collect();
        crate::extension::forge::set_records(records);
    }

    /// Every frame: the snapshot of the index follows the accounts and the add-on being on, the sources that read it (`g:`, `[[g `, the chips of notes) are there while it is,
    /// and the server search of `g:` is asked when its pause is over (FRG-202, FRG-204, FRG-206, FRG-212). Each does something only when what it is given changed.
    fn forge_links(&mut self, ctx: &Context, entries: &[AccountEntry], declared: Option<String>) {
        use crate::extension::forge_index::{remote_tick_real, remote_wake_in, sync_sources, sync_state, Wanted};
        let on = self.addons_app.index(ADDON).is_some() && !entries.is_empty();
        sync_state(on, entries);
        let setting = |key: &str| self.cfg.addons.get(ADDON).and_then(|v| v.get(key)).and_then(|v| v.as_str()).map(str::to_string);
        let chosen = setting("link_prefix");
        sync_sources(&Wanted { on, prefix: declared, chosen: chosen.clone(), label: setting("link_label").unwrap_or_default() });
        self.tell_link_clash();
        self.tell_link_prefix(chosen.as_deref());
        if on {
            let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
            let now = crate::scheduler::now();
            remote_tick_real(&ids, now, crate::search_sources::take_search_drawn());
            if let Some(wait) = remote_wake_in(now) {
                ctx.request_repaint_after(wait);
            }
        }
    }

    /// A prefix of `[[` that the forge add-on declares and another add-on has (EXT-024): the add-on is installed and its completion waits for the person to choose another prefix;
    /// the person is told once for as long as it is so.
    pub(crate) fn tell_link_clash(&mut self) {
        match crate::link_prefix::clashes().into_iter().find(|(owner, _)| owner == ADDON) {
            Some((_, prefix)) => {
                if !std::mem::replace(&mut self.forge.link_clash_told, true) {
                    self.toast_setting(tr_args("forge-link-clash", &[("prefix", prefix.as_str())]), "addons.list");
                }
            }
            None => self.forge.link_clash_told = false,
        }
    }

    /// A text in the setting for the prefix of `[[` that cannot be a prefix (not one to eight letters or digits): the person is told at once, once for as long as the setting holds it,
    /// and the prefix the add-on declares stays (FRG-204).
    pub(crate) fn tell_link_prefix(&mut self, chosen: Option<&str>) {
        let bad = chosen.map(str::trim).filter(|c| !c.is_empty() && !crate::link_prefix::is_prefix(c));
        match bad {
            Some(text) => {
                if self.forge.link_invalid_told.as_deref() != Some(text) {
                    self.forge.link_invalid_told = Some(text.to_string());
                    self.toast_setting(tr_args("forge-link-invalid", &[("prefix", text)]), "addons.list");
                }
            }
            None => self.forge.link_invalid_told = None,
        }
    }

    /// Shows the list of `r` with `id` selected in it (none: the list alone): what a pick of `g:` and a click on a chip open (FRG-202, FRG-206).
    pub fn show_forge_item(&mut self, r: ForgeRef, id: String) {
        if !id.is_empty() {
            self.forge.ui_of(&r).sel = Some(id);
        }
        self.open_forge(r, false);
    }

    /// A click on an address that the forge add-on knows (a chip): the item opens in the forge window; an address that is not known any more opens the browser as it always did.
    pub fn open_chip(&mut self, url: &str) {
        let target = crate::forge::index::current().and_then(|s| s.find_address(url).map(crate::forge::index::target_of));
        match target {
            Some((r, id)) => self.show_forge_item(r, id),
            None => {
                if let Err(e) = crate::opener::open_url(url) {
                    self.toast(e);
                }
            }
        }
    }

    /// After a save after which the settings file holds the settings in use: the unsent texts of the forge accounts that were removed go now, not before (FRG-010, CFG-096, #1551).
    pub(crate) fn forge_settings_saved(&mut self) {
        let cfg = &self.cfg;
        self.forge.settings_saved(|a| has_addon_account(cfg, ADDON, a));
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
