//! The add-ons in the window (EXT-086 to EXT-088): the tick that stops what was switched off and tells a crash loop, what the
//! page of Settings → Add-ons asks for, the `requires` list written when an add-on is first started for a vault, and the
//! notice when a vault that needs an add-on opens.

use super::ShaleApp;
use crate::chat::Waker;
use crate::extension::app::page::Page;
use crate::extension::app::scheduler::Outcome;
use crate::extension::app::{grant, requires};
use crate::i18n::{tr, tr_args};
use crate::settings::addon_accounts::Action as AccountAction;
use crate::settings::addons::Action;
use eframe::egui::Context;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The add-ons of the window: kept in the data folder when this is the app itself (`persist`), else in a temporary one.
pub(super) fn addons_of_the_window(persist: bool) -> crate::extension::app::AddonsApp {
    let addons = crate::extension::app::AddonsApp::real(addons_data_root(persist));
    // only the app itself makes the sections of its add-ons the ones the settings file is written with (EXT-089)
    if persist {
        crate::addon_settings::publish(addons.settings.registry());
    }
    addons
}

/// Where the add-ons and what they keep live; a window that keeps nothing uses a temporary folder.
pub(super) fn addons_data_root(persist: bool) -> PathBuf {
    if persist {
        crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir)
    } else {
        crate::userdirs::temp_dir().join("shale-addons-unsaved")
    }
}

/// A waker that repaints the window, for the hosts' threads.
fn waker_of(ctx: &Context) -> Waker {
    let ctx = ctx.clone();
    Arc::new(move || ctx.request_repaint())
}

impl ShaleApp {
    /// The folder of the open vault.
    fn addons_vault(&self) -> Option<PathBuf> {
        self.vault.as_ref().map(|v| v.root.clone())
    }

    /// Every frame: an add-on that is switched off is stopped, and a crash loop is told once (EXT-002). The started add-ons are told
    /// their accounts (EXT-104), the account that was saved is taken in, and the syncs that are due start and the ones that ended are
    /// taken in (EXT-105).
    pub(crate) fn addons_tick(&mut self, ctx: &Context) {
        self.sinks_tick(ctx);
        self.link_download_tick(ctx);
        // the embeds and the exports get their source of diagram pages and the registry of the formats (EXT-362)
        self.diagram_embed_tick(ctx);
        self.shapes_tick(ctx);
        for notice in self.addons_app.tick(&self.cfg.enabled_addons) {
            self.toast(notice);
        }
        let (waker, root, me) = (waker_of(ctx), self.addons_vault(), crate::git::host_name());
        if self.addons_app.form().is_some_and(crate::extension::accounts::form::Form::busy) {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        // the answers of the buttons of the rows (the preview of a query) come in without anyone waiting for them
        if self.addons_app.form_mut().is_some_and(crate::extension::accounts::form::Form::poll_calls) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.addons_app.poll_form(&mut self.cfg.addons, root.as_deref(), &me) {
            // (the first account of an add-on names this computer in the vault's settings, which the window holds a copy of: read it
            // again before the config is saved, so the copy does not write the old settings back, EXT-103)
            self.vault_settings_reloaded();
            self.save_config();
            self.toast("Saved the account".to_string());
        }
        // the logins registry (EXT-194): the end of the keyring step of a login that was saved
        if self.addons_app.login_form().is_some_and(crate::extension::accounts::login_form::LoginForm::busy) {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        if self.addons_app.poll_login(&mut self.cfg.logins) {
            self.save_config();
            self.toast(tr("settings-logins-saved"));
        }
        self.addons_app.sync_accounts(&self.cfg.addons, &self.cfg.logins, &self.vdata.settings);
        // the helpers of the chat add-ons: what the chat's source and sign-in asked of them, after the accounts were told (EXT-170, EXT-180)
        for link in crate::extension::chat::link::links() {
            self.addons_app.serve_chat(&link, &self.cfg.enabled_addons, &waker);
        }
        self.calendar_logins_tick();
        self.addons_serve(ctx, root.as_deref());
        // the retentions that are on in this frame's settings, before the line starts anything: a retention that waited begins with them, or not at all (EXT-412)
        self.addons_app.set_retentions(Self::addon_retentions(&self.cfg.caches));
        let started = self.addons_app.schedule(&self.cfg.addons, &self.cfg.enabled_addons, root.as_deref(), &me, &waker, Instant::now());
        // a forge view that is on screen asks for a run of the index when the last one is a minute old (FRG-201)
        if self.forge.showing() {
            self.addons_app.refresh_when_stale(&self.cfg.addons, &self.cfg.enabled_addons, root.as_deref(), &me, &waker, (Instant::now(), crate::forge::ADDON));
        }
        if started.into_iter().fold(false, |any, id| requires::record(&mut self.vdata.settings, &id) | any) {
            self.save_config();
        }
        for done in self.addons_app.poll_syncs() {
            // a run of the forge index that ended well: the followed notes are compared with it (FRG-203)
            if done.addon == crate::forge::ADDON && done.outcome == Outcome::Done {
                self.forge.follow.run_ended();
            }
            let name = crate::extension::app::page::name_of(&done.addon);
            // (a run that failed still says what it did, ZAM-035)
            let counted = done.counts.as_ref().map(|c| format!(" ({})", crate::extension::app::scheduler::counts_line(c, 0, 0))).unwrap_or_default();
            match done.outcome {
                Outcome::Failed(why) => self.toast(format!("The {name} sync stopped: {why}{counted}")),
                Outcome::NeedsConfirm(_) => self.toast_setting(format!("{name}: the first sync is big and waits for your yes in Settings → Add-ons"), "addons.list"),
                Outcome::Done | Outcome::Cancelled => {}
            }
            ctx.request_repaint();
        }
        // what the running add-ons reported goes to the search, the busy list, the notification bus and the data usage (EXT-091)
        for post in self.addons_app.pump(&self.cfg.enabled_addons) {
            self.notify_post_extension(post.incoming, post.immediate);
        }
        // after the pump, which registers the views the icons open (EXT-417)
        self.addon_icons_tick();
        // the notes the search of a layout-note add-on reads (EXT-282)
        crate::addon_ui::view::set_search_scopes(self);
        // the contacts of the address-book families are matched with the own address books after a run and when an own note changed (EXT-115)
        let tick = self.addons_app.match_contacts(&self.cfg.addons, self.vault.as_ref(), &self.vdata.settings, &me, &waker);
        for toast in tick.toasts {
            self.toast(toast);
        }
        if tick.changed {
            self.rescan();
        }
        if let Some(after) = tick.repaint_after {
            ctx.request_repaint_after(after);
        }
        // a sync or a retention that waited for its add-on and did not start has an answer that the next frame takes in, also when nobody moves the mouse (EXT-412)
        if self.addons_app.answers_waiting() {
            ctx.request_repaint();
        }
    }

    /// What the started add-ons are served every frame (EXT-057, EXT-102, EXT-103): their services are bound to the open vault, the notes
    /// they proposed are handed to the background writers and what they finished is taken on this thread, which owns the vault (EXT-118), and the settings of the vault are read again when an add-on kept
    /// a value of its own in them.
    fn addons_serve(&mut self, ctx: &Context, root: Option<&std::path::Path>) {
        self.addons_app.set_tree(&self.sync.tree);
        self.addons_app.set_paused(self.sources_blocked().is_some());
        self.addons_app.bind_vault(root, &self.vdata.settings.addons_folder);
        // the ledger of accepted notes was damaged or cannot be read (EXT-289): the person is told
        for notice in self.addons_app.take_ledger_notices() {
            self.toast(notice);
        }
        self.addons_claims(false);
        // (the index is changed only for what comes back as an outcome: only that is counted, VAULT-072)
        if let Some(vault) = self.vault.uncounted().as_mut() {
            let outcomes = self.addons_app.apply_proposals(vault, &self.vdata.settings.addon_grants);
            if !outcomes.is_empty() {
                self.vault.count();
            }
            for (addon, outcome) in &outcomes {
                if let crate::extension::services::propose::Outcome::Refused { account, id, update_only, why } = outcome {
                    if addon.as_str() == crate::forge::ADDON {
                        // the refusal of an update (the person deleted the note: an update makes none) is told to nobody; the button of a click's note asks again (FRG-203)
                        if *update_only {
                            continue;
                        }
                        self.forge.follow.refused(account, id);
                    }
                    let name = crate::extension::app::page::name_of(addon);
                    self.toast(format!("A note of {name} was not written: {why}"));
                }
            }
            self.addons_add_books(&outcomes);
            // a batch that ended: the background scan picks up the new files, nothing is scanned in the frame (EXT-118)
            if self.addons_app.take_batch_done() {
                self.rescan.due_now();
                ctx.request_repaint();
            }
            // an add-on whose notes are held for want of a grant in this vault: the first write asks (EXT-020, EXT-033)
            if self.modal.is_none() {
                let asks = self.addons_app.consent_asks(&self.vdata.settings.addon_grants, &self.cfg.addons);
                if let Some(ask) = asks.into_iter().next() {
                    self.open_modal(crate::app::Modal::AddonConsent(ask));
                }
            }
        }
        if self.addons_app.take_state_changed() {
            self.vault_settings_reloaded();
        }
        // a writer is at work: come back soon for what it has finished (EXT-118)
        if self.addons_app.writing() {
            // (a held lock is a sync or a save: the window comes back less often until it is free)
            let held = self.sync.tree.try_hold().is_none();
            ctx.request_repaint_after(Duration::from_millis(if held { 500 } else { 50 }));
        }
    }

    /// The first note of an address-book family makes its book a book of the vault, and a book the person removed comes back with the next note
    /// (EXT-114, ZAM-060): `add_book` does nothing while the vault has a book of the kind. The settings are saved when a book was added.
    pub(crate) fn addons_add_books(&mut self, outcomes: &[(String, crate::extension::services::propose::Outcome)]) {
        let mut added = false;
        for (addon, outcome) in outcomes {
            if let crate::extension::services::propose::Outcome::Layout { family, .. } = outcome {
                if let Some((kind, name, folder)) = self.addons_app.book_of(&self.cfg.addons, addon, family) {
                    added |= self.vdata.settings.add_book(kind, &name, &folder);
                }
            }
        }
        if added {
            self.save_config();
        }
    }

    /// At the start: a profile with Matrix accounts gets the Matrix add-on switched on, once (#1359, EXT-174: `chat::migrate::enable_once`). Saved when it changed.
    pub(crate) fn migrate_matrix(&mut self) {
        let Some(data) = crate::userdirs::data_dir() else { return };
        let installed = self.addons_app.is_installed(crate::extension::chat::MATRIX);
        if crate::extension::chat::migrate::enable_once(&mut self.cfg, &data, installed) {
            self.save_config();
        }
    }

    /// `--view zammad-settings` (a screenshot run only): the page of the Zammad add-on, switched on, with a made-up account with two
    /// queries, as the page lists the accounts of an add-on (EXT-104, EXT-232).
    pub(crate) fn show_zammad_demo(&mut self) {
        use crate::extension::accounts::{model, Account};
        if !self.cfg.enabled_addons.iter().any(|e| e == "zammad") {
            self.cfg.enabled_addons.push("zammad".to_string());
        }
        if let Some(schema) = self.addons_app.manifest("zammad").and_then(|m| m.account_schema) {
            let mut account = Account::new(&schema);
            account.id = "Support".to_string();
            account.name = "Support".to_string();
            account.url = "https://helpdesk.example.com".to_string();
            account.folder = "Zammad-Tickets".to_string();
            account.values.insert("queries".into(), serde_json::json!([{"name": "VPN", "text": "tags:vpn", "paused": false}, {"name": "Open at 2nd level", "text": "group.name:\"2nd Level\" AND state.name:open", "paused": false}]));
            model::upsert(&mut self.cfg.addons, "zammad", account);
        }
        self.open_addon_page("zammad", None);
    }

    /// `--view netbox-settings`, `immich-settings`, `link-sources` and `link-sources:<file>` (a screenshot run only, DEV-007): the NetBox
    /// and Immich add-ons switched on, each with a made-up account whose answers are made up too. Then an add-on's page, or the file.
    pub(crate) fn show_link_demo(&mut self, view: &str) {
        use crate::extension::accounts::{model, Account};
        use crate::extension::link_demo;
        use std::path::Path;
        if self.shot.path.is_none() {
            return;
        }
        self.addons_app.link_demo = Some(link_demo::LinkDemo);
        for made_up in &link_demo::ACCOUNTS {
            if !self.cfg.enabled_addons.iter().any(|e| e == made_up.addon) {
                self.cfg.enabled_addons.push(made_up.addon.to_string());
            }
            if let Some(schema) = self.addons_app.manifest(made_up.addon).and_then(|m| m.account_schema) {
                let mut account = Account::new(&schema);
                account.id = made_up.name.to_string();
                account.name = made_up.name.to_string();
                account.url = made_up.server.to_string();
                model::upsert(&mut self.cfg.addons, made_up.addon, account);
            }
        }
        if let Some(addon) = view.strip_suffix("-settings") {
            self.open_addon_page(addon, None);
        } else if let Some(file) = view.strip_prefix("link-sources:") {
            self.open(Path::new(file), false);
        }
    }

    /// `--view data-usage` and `--view settings-data` (a screenshot run only): the cache row of the Zammad add-on as it is listed while the
    /// add-on runs (USE-029, EXT-058), which the demo does not run.
    pub(crate) fn show_addon_cache_demo(&mut self) {
        if let Err(e) = crate::extension::app::demo::register("zammad", &crate::extension::app::demo::zammad_answer()) {
            eprintln!("could not make the demo cache row of the Zammad add-on: {e}");
        }
    }

    /// Opens Settings at the page of add-on `id`, at one of its sections (`status`, `settings`, `accounts`, `sink.<id>`) when `section` names one (EXT-235). It is the one way
    /// to open an add-on's page: the note of a missing add-on, the template hint and a notice that names an add-on use it. An id that is not installed opens
    /// the Add-ons page with the line "X is not installed" and does not fail.
    pub(crate) fn open_addon_page(&mut self, id: &str, section: Option<&str>) {
        let page = crate::settings::addon_tabs::list(&self.addons_app, &self.cfg.enabled_addons).into_iter().find(|p| p.id == id);
        let Some(page) = page else {
            self.open_settings(super::SettingsTab::Addons);
            if let Some(super::Modal::Settings { find, .. }) = &mut self.modal {
                find.say(tr_args("addon-page-not-installed-line", &[("name", crate::extension::app::page::name_of(id).as_str())]));
            }
            return;
        };
        self.open_settings(super::SettingsTab::Addon(page.key()));
        if let (Some(section), Some(super::Modal::Settings { find, .. })) = (section, &mut self.modal) {
            find.go_to(crate::settings::addon_tabs::section_anchor(id, section));
        }
    }

    /// The folders the installed add-ons and the core sources write into, as the settings name them now (EXT-120): the family folders of an add-on
    /// are checked against them; made again when a setting changed, or `force`d (before an add-on starts).
    pub(crate) fn addons_claims(&mut self, force: bool) {
        let core = crate::source_folders::source_folders(&self.vdata, &self.cfg);
        self.addons_app.refresh_claims(&self.cfg.addons, &self.vdata.settings, core, force);
    }

    /// The person said Allow to the question of add-on `id` about `folders` (EXT-120): they are added to its grant in this vault's settings, and
    /// the notes that were held are written on the next frame (EXT-020, EXT-033).
    pub(crate) fn addons_allow(&mut self, id: &str, folders: &[String]) {
        if crate::extension::app::consent::allow(&mut self.vdata.settings.addon_grants, id, folders) {
            self.save_config();
        }
    }

    /// Reads the settings of the vault again, for a value an add-on or the host's own store put into them (EXT-103); a problem with the
    /// file is told like any other.
    fn vault_settings_reloaded(&mut self) {
        if let Some(problem) = self.vdata.reload_settings() {
            self.toast(problem);
        }
    }

    /// Starts add-on `id` for the open vault: the add-on state checks that it is installed and switched on, and the vault
    /// records that it uses it (EXT-088). A start that is refused says why and records nothing.
    pub(crate) fn addon_start(&mut self, ctx: &Context, id: &str) -> Result<(), String> {
        self.addons_claims(true);
        self.addons_app.allow_start(id);
        self.addons_app.start(id, &self.cfg.enabled_addons, &waker_of(ctx))?;
        if self.vault.is_some() && requires::record(&mut self.vdata.settings, id) {
            self.save_config();
        }
        Ok(())
    }

    /// What the person did on the page of Settings → Add-ons; whether a setting changed (it is then saved).
    pub(crate) fn addons_apply(&mut self, ctx: &Context, action: Action) -> bool {
        match action {
            Action::Enable(id, on) => {
                let list = &mut self.cfg.enabled_addons;
                let was = list.contains(&id);
                if on && !was {
                    self.addons_app.allow_start(&id);
                    list.push(id);
                    list.sort();
                } else if !on && was {
                    list.retain(|e| *e != id);
                    self.addons_app.stop(&id);
                } else {
                    return false;
                }
                true
            }
            Action::Start(id) => {
                // the button starts it and asks it to answer a ping, which shows that the helper runs and speaks the protocol
                match self.addon_start(ctx, &id) {
                    Ok(()) => self.addons_app.check(&id),
                    Err(why) => self.toast(why),
                }
                false
            }
            Action::Stop(id) => {
                self.addons_app.stop_by_person(&id);
                false
            }
            Action::Retry(id) => {
                self.addons_app.retry(&id);
                false
            }
            Action::Revoke(id) => grant::revoke(&mut self.vdata.settings.addon_grants, &id),
            // the view of an add-on opens in a tab behind the dialog (EXT-090)
            Action::OpenView(key) => {
                match crate::registry::Key::parse(&key).ok().and_then(|k| crate::view_sources::ViewSource::of_key(&k)) {
                    Some(source) => self.actions.push(crate::app::Action::ShowViewInNewTab(crate::app::View::source(source, crate::registry::Payload::new(crate::addon_ui::view::ViewRef::default())))),
                    None => self.toast("That view is not there: switch the add-on on first."),
                }
                false
            }
            // (the link to an add-on's page is the Settings tab's: it chooses the page, `settings::addons::addons_tab`)
            Action::OpenPage(_) => false,
            // a link of an add-on in its row: the window opens its page or Settings → Add-ons (EXT-241)
            Action::OpenLink(click) => {
                self.actions.push(crate::app::Action::AddonLink(click));
                false
            }
            Action::ShowPanel(key) => {
                let source = crate::registry::Key::parse(&key).ok().and_then(|k| crate::panel_sources::PanelSource::of_key(&k));
                if source.is_some_and(|p| self.side.layout.show_panel(crate::app::RightPanel::Source(p))) {
                    self.cfg.show_right = true;
                    return true;
                }
                self.toast("That panel is not in the right sidebar.");
                false
            }
        }
    }

    /// A vault was opened: one notice when it needs an add-on that is missing or switched off (EXT-029).
    pub(crate) fn addons_needs_notice(&mut self) {
        self.addons_app.missing_views.clear();
        let page = Page::build(&self.addons_app, &self.cfg.enabled_addons, Some(&self.vdata.settings));
        if let Some(notice) = requires::notice(&page.needs) {
            self.toast(notice);
        }
    }

    /// The button of a row of a list in the account form was pressed (EXT-104, ZAM-015, EXT-390): a call of its own is made from the account as the form holds
    /// it and runs in the background, the answer is taken in by [`ShaleApp::addons_tick`] and shown under the row; the window is never held up.
    fn addon_row_action(&mut self, ctx: &Context, list: &str, row: usize) {
        let c = ctx.clone();
        self.addons_app.press_row(list, row, move || c.request_repaint());
        ctx.request_repaint();
    }

    /// The button of an account action of the form was pressed (EXT-104, #1101, EXT-390): like [`ShaleApp::addon_row_action`]; the answer is shown under the
    /// button.
    fn addon_account_action(&mut self, ctx: &Context, action: &str) {
        let c = ctx.clone();
        self.addons_app.press_action(action, move || c.request_repaint());
        ctx.request_repaint();
    }

    /// The logins of Settings → Add-ons (EXT-194): draws the list and the form, and does what was clicked. Whether a setting changed (it is then saved).
    pub(crate) fn logins_ui(&mut self, ui: &mut eframe::egui::Ui) -> bool {
        let actions = crate::settings::anchor::anchor(ui, "addons.logins", |ui| crate::settings::logins::show(ui, &self.cfg.logins, self.addons_app.login_form_mut()));
        let mut changed = false;
        for action in actions {
            use crate::settings::logins::Action as Login;
            match action {
                Login::New => self.addons_app.new_login(),
                Login::Edit(id) => self.addons_app.edit_login(&self.cfg.logins, &id),
                Login::Cancel => self.addons_app.close_login_form(),
                Login::Save => {
                    let c = ui.ctx().clone();
                    self.addons_app.save_login(&self.cfg.logins, move || c.request_repaint());
                }
                Login::Remove(id) => changed |= self.remove_login_action(&id),
            }
        }
        changed
    }

    /// The Remove of a login (EXT-194): it leaves the registry unless an account uses it (then the reason is told). Its password is only **noted**: it goes from the keyring when the
    /// settings file holds the registry without the login, after the save that the caller makes when this says the registry changed (CFG-096, #1547).
    pub(super) fn remove_login_action(&mut self, id: &str) -> bool {
        match self.addons_app.remove_login(&self.cfg.addons, &mut self.cfg.logins, id) {
            Ok(true) => {
                self.leaving.note_login(id);
                self.toast(tr("settings-logins-removed"));
                true
            }
            Ok(false) => false,
            Err(why) => {
                self.toast(why);
                false
            }
        }
    }

    /// What goes or is left behind with an account is named first, and the next press removes it: the unsent texts of a forge
    /// account (FRG-010) and the waiting changes of shared lists (EXT-599).
    fn removal_held_back(&mut self, id: &str, account: &str) -> bool {
        let forge = if id == crate::forge::ADDON { self.forge.warn_removal(account) } else { None };
        let words = forge.or_else(|| self.shared_lists.warn_removal(self.addons_app.data_root(), id, account));
        words.map(|words| self.toast(words)).is_some()
    }

    /// What the person did with the accounts on the page of Settings → Add-ons; whether a setting changed (it is then saved).
    pub(crate) fn addon_accounts_apply(&mut self, ctx: &Context, action: AccountAction) -> bool {
        let (waker, root, me) = (waker_of(ctx), self.addons_vault(), crate::git::host_name());
        match action {
            AccountAction::Add(id) => {
                self.addons_app.add_account(&id);
                false
            }
            AccountAction::Edit(id, account) => {
                self.addons_app.edit_account(&self.cfg.addons, &id, &account);
                false
            }
            AccountAction::CancelForm => {
                self.addons_app.close_form();
                false
            }
            AccountAction::Save => {
                let c = ctx.clone();
                self.addons_app.save_form(&self.cfg.addons, move || c.request_repaint());
                false
            }
            AccountAction::Remove(id, account) => {
                if self.removal_held_back(&id, &account) {
                    return false;
                }
                let fields = self.addons_app.account_secret_fields(&id);
                let removed = self.addons_app.remove_account(&mut self.cfg.addons, &id, &account, &self.cfg.enabled_addons, &waker);
                // (its unsent texts are noted like its secrets below: they go when the settings file holds the accounts without it, #1551)
                if removed && id == crate::forge::ADDON {
                    self.forge.account_removed(&account);
                }
                if removed {
                    // its stored secrets go when the settings file holds the accounts without it (CFG-096, #1547)
                    self.leaving.note_addon_account(&id, &account, fields);
                    self.toast(tr("settings-account-removed"));
                    // (what waited for the account was answered: the next frame takes it in, EXT-412)
                    ctx.request_repaint();
                }
                removed
            }
            AccountAction::SyncNow(id, account) => {
                let Some(root) = root else {
                    self.toast("Open a vault to sync into.".to_string());
                    return false;
                };
                let started = self.addon_start(ctx, &id).and_then(|()| self.addons_app.sync_by_hand(&self.cfg.addons, &id, &account, &root, &crate::extension::app::RunEnv { enabled: &self.cfg.enabled_addons, waker: &waker }));
                if let Err(why) = started {
                    self.toast(why);
                }
                false
            }
            AccountAction::CancelSync(id, account) => {
                self.addons_app.cancel_sync(&self.cfg.addons, &id, &account);
                false
            }
            AccountAction::Answer(id, account, yes) => {
                if let Err(why) = self.addons_app.answer_sync(&self.cfg.addons, &id, &account, yes, root.as_deref(), &crate::extension::app::RunEnv { enabled: &self.cfg.enabled_addons, waker: &waker }) {
                    self.toast(why);
                }
                false
            }
            AccountAction::SignIn(id, account) => {
                self.addon_sign_in(ctx, &id, &account);
                false
            }
            AccountAction::PressRow(list, row) => {
                self.addon_row_action(ctx, &list, row);
                false
            }
            AccountAction::PressButton(action) => {
                self.addon_account_action(ctx, &action);
                false
            }
            AccountAction::NewLogin => {
                self.addons_app.new_login();
                false
            }
            AccountAction::EditLogin(id) => {
                self.addons_app.edit_login(&self.cfg.logins, &id);
                false
            }
            AccountAction::SyncHere(id) => {
                if let Some(root) = root {
                    if let Err(e) = self.addons_app.claim(&root, &id, &me) {
                        self.toast(format!("This computer could not be made the one that syncs: {e}"));
                    }
                    self.vault_settings_reloaded();
                }
                false
            }
        }
    }
}
