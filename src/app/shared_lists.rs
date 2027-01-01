//! Shared lists in the window (EXT-566, EXT-570, EXT-571, ADR-0091, #1783): for each add-on that offers lists, a view (the tab) and a
//! panel of the right side bar are registered while it offers them, with an icon in the ribbon; the views get their keys from the key
//! settings and what they ask for is done here. No add-on is named: everything goes by what [`Source::offers`] says.
//!
//! The keys (UX-002): the place that has the keyboard is one at a time, the tab of the focused pane or a panel that was clicked or
//! opened by a command. While one has it, the presses of the views' keys are taken out of the input at the start of the frame and
//! given back when that view is drawn, so that no other part of the window reads them first.

use super::{RightPanel, ShaleApp, View};
use crate::extension::app::AddonsApp;
use crate::extension::lists::{waiting_count, Lists};
use crate::i18n::{tr, tr_args, tr_count};
use crate::icon_pack::{Pack, MAX_BYTES};
use crate::keys::Action as KeyAction;
use crate::list_model::{Key as Account, Offer, Source};
use crate::logins::Login;
use crate::palette::{Command, Flow, When};
use crate::panel_sources::{self, PanelDesc};
use crate::registry::{leak_str, Key, Payload};
use crate::shared_lists::act::Ask;
use crate::shared_lists::demo::{Demo, ADDON as DEMO};
use crate::shared_lists::fields::field_ids;
use crate::shared_lists::keys::{Act, ListKeys};
use crate::shared_lists::rows::ListRef;
use crate::shared_lists::state::{Form, ListsState};
use crate::shared_lists::typed_ahead::Held;
use crate::shared_lists::view;
use crate::sidebar::EQUAL;
use crate::view_sources::{self, SourceView, ViewSource, ViewSourceDesc};
use eframe::egui::{self, Context, Ui};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[cfg(test)]
#[path = "shared_lists_tests.rs"]
mod tests;

/// The name of the view and of the panel of an add-on: `<addon>/shared-lists`, which no family of items can be named (EXT-417).
pub(crate) const NAME: &str = "shared-lists";

/// The source of the palette commands.
const COMMANDS: &str = "shared_lists";

/// Each key of the views and the action of the key settings that holds it.
pub(crate) const ACTIONS: [(Act, KeyAction); 24] = [
    (Act::Up, KeyAction::SHARED_LISTS_UP),
    (Act::Down, KeyAction::SHARED_LISTS_DOWN),
    (Act::First, KeyAction::SHARED_LISTS_FIRST),
    (Act::Last, KeyAction::SHARED_LISTS_LAST),
    (Act::PageUp, KeyAction::SHARED_LISTS_PAGE_UP),
    (Act::PageDown, KeyAction::SHARED_LISTS_PAGE_DOWN),
    (Act::Fold, KeyAction::SHARED_LISTS_FOLD),
    (Act::Unfold, KeyAction::SHARED_LISTS_UNFOLD),
    (Act::PrevSection, KeyAction::SHARED_LISTS_PREV_SECTION),
    (Act::NextSection, KeyAction::SHARED_LISTS_NEXT_SECTION),
    (Act::Open, KeyAction::SHARED_LISTS_OPEN),
    (Act::Filter, KeyAction::SHARED_LISTS_FILTER),
    (Act::NextPane, KeyAction::SHARED_LISTS_NEXT_PANE),
    (Act::PrevPane, KeyAction::SHARED_LISTS_PREV_PANE),
    (Act::Back, KeyAction::SHARED_LISTS_BACK),
    (Act::Refresh, KeyAction::SHARED_LISTS_REFRESH),
    (Act::OpenPage, KeyAction::SHARED_LISTS_OPEN_PAGE),
    (Act::Account, KeyAction::SHARED_LISTS_ACCOUNT),
    (Act::Lists, KeyAction::SHARED_LISTS_LISTS),
    (Act::Tick, KeyAction::SHARED_LISTS_TICK),
    (Act::SetAmount, KeyAction::SHARED_LISTS_AMOUNT),
    (Act::AddLine, KeyAction::SHARED_LISTS_ADD),
    (Act::Undo, KeyAction::SHARED_LISTS_UNDO),
    (Act::Waiting, KeyAction::SHARED_LISTS_WAITING),
];

/// Where the window gets the lists from: the add-ons, or made-up data.
pub(crate) trait ListsHost: Source {
    /// Once a frame: takes the answers and sends what is due; returns when to look again.
    fn frame(&mut self, app: &AddonsApp, addons: &Map<String, Value>, logins: &[Login], enabled: &[String], now: i64) -> Option<Duration>;
    /// The account the person asked to open, once.
    fn take_account(&mut self) -> Option<Account>;
}

impl ListsHost for Lists {
    fn frame(&mut self, app: &AddonsApp, addons: &Map<String, Value>, logins: &[Login], enabled: &[String], now: i64) -> Option<Duration> {
        self.tick(app, addons, logins, enabled, now)
    }

    fn take_account(&mut self) -> Option<Account> {
        self.take_open_account()
    }
}

impl ListsHost for Demo {
    fn frame(&mut self, _: &AddonsApp, _: &Map<String, Value>, _: &[Login], _: &[String], _: i64) -> Option<Duration> {
        None
    }

    fn take_account(&mut self) -> Option<Account> {
        None
    }
}

/// The panel that has the keyboard, and the tab that was open when it got it.
struct SideKeys {
    addon: String,
    tab: Option<u64>,
}

/// What the window keeps of the shared lists.
pub(crate) struct SharedLists {
    pub(crate) source: Box<dyn ListsHost>,
    /// what the views keep between frames, one for each add-on
    pub(crate) states: BTreeMap<String, ListsState>,
    /// the names the add-ons' views and panels are registered with
    names: BTreeMap<String, &'static str>,
    /// the add-ons whose view and panel are registered now
    offered: Vec<String>,
    side: Option<SideKeys>,
    /// this frame: a press landed in a panel, and the panel that was drawn
    claimed: bool,
    drawn: Option<String>,
    /// presses of the views' keys, held until their view is drawn
    held: Held,
    language: u64,
    /// the account whose removal was held back once because changes wait for it: the next press removes it (EXT-599)
    removal_told: Option<(String, String)>,
}

impl SharedLists {
    /// The person removes an account: when changes of its lists wait, they are told how many and the removal waits for the next
    /// press (EXT-599). The words to tell, when it waits. When they cannot be counted, that is told and the next press removes it.
    pub(crate) fn warn_removal(&mut self, data_root: &Path, addon: &str, account: &str) -> Option<String> {
        let this = (addon.to_string(), account.to_string());
        if self.removal_told.take().as_ref() == Some(&this) {
            return None;
        }
        let words = match waiting_count(data_root, addon, account) {
            Ok(0) => return None,
            Ok(n) => tr_count("shared-lists-remove-waiting", n),
            Err(why) => tr_args("shared-lists-waiting-not-counted", &[("why", why.as_str())]),
        };
        self.removal_told = Some(this);
        Some(words)
    }

    pub(crate) fn new(source: Box<dyn ListsHost>) -> SharedLists {
        SharedLists { source, states: BTreeMap::new(), names: BTreeMap::new(), offered: Vec::new(), side: None, claimed: false, drawn: None, held: Held::default(), language: crate::i18n::language_generation(), removal_told: None }
    }

    /// Does a panel have the keyboard.
    pub(crate) fn side_has_keys(&self) -> bool {
        self.side.is_some()
    }

    /// The add-ons whose view is registered, in the order of their ids.
    pub(crate) fn offered(&self) -> &[String] {
        &self.offered
    }

    /// The name of the offer of `addon`, as it was last registered.
    pub(crate) fn name(&self, addon: &str) -> Option<&'static str> {
        self.names.get(addon).copied()
    }
}

fn view_desc(key: Key) -> ViewSourceDesc {
    ViewSourceDesc { key, title, draw, area: |_, _| {}, saved: |_, v| Some(crate::vault_state::SavedTab::of_source(v.source.key())), vim_normal: false, main_keys: None, own_pane_keys: true }
}

fn title(app: &ShaleApp, view: &SourceView) -> String {
    let addon = view.source.key().addon();
    app.shared_lists.name(addon).unwrap_or(addon).to_string()
}

fn draw(app: &mut ShaleApp, ui: &mut Ui, view: &SourceView) {
    app.shared_lists_show(ui, view.source.key().addon(), Form::Tab);
}

fn draw_panel(app: &mut ShaleApp, ui: &mut Ui, key: &Key) {
    app.shared_lists_show(ui, key.addon(), Form::Side);
}

/// The registered view of `addon`'s lists.
pub(crate) fn view_of(addon: &str) -> Option<ViewSource> {
    Key::new(addon, NAME).ok().and_then(|k| ViewSource::of_key(&k))
}

fn register(addon: &str, name: &'static str, icon: &str) -> bool {
    let Ok(key) = Key::new(addon, NAME) else { return false };
    if let Err(e) = view_sources::register_live(view_desc(key.clone()), |a, b| a.key == b.key) {
        tracing::warn!("the view {key} of an add-on is not registered: {e}");
        return false;
    }
    let panel = PanelDesc::new(key.clone(), crate::addon_ui::ribbon::icon_named(Some(icon)), name, name, draw_panel);
    if let Err(e) = panel_sources::register_live(panel, |a, b| a.name == b.name && a.tip == b.tip && a.stored == b.stored) {
        tracing::warn!("the panel {key} of an add-on is not registered: {e}");
    }
    true
}

fn unregister(addon: &str) {
    if let Ok(key) = Key::new(addon, NAME) {
        view_sources::unregister_live(&key);
        panel_sources::unregister_live(&key);
    }
}

/// The name an offer is shown with: the id of the add-on when it has none.
fn name_of(offer: &Offer) -> &str {
    if offer.name.is_empty() {
        &offer.addon
    } else {
        &offer.name
    }
}

fn now() -> i64 {
    i64::try_from(crate::scheduler::unix_now()).unwrap_or(i64::MAX)
}

impl ShaleApp {
    /// Asks the add-ons for what is due and brings the views, panels and icons in line with what they offer. Returns when to look
    /// again. Run before saved tabs are restored too, so that a tab of lists finds its view.
    pub(crate) fn shared_lists_sync(&mut self) -> Option<Duration> {
        let language = crate::i18n::language_generation();
        if language != self.shared_lists.language {
            self.shared_lists.language = language;
            // the labels of the add-ons' actions are words of their manifests (LANG-028)
            self.addons_app.relabel_wired();
        }
        let wake = self.shared_lists.source.frame(&self.addons_app, &self.cfg.addons, &self.cfg.logins, &self.cfg.enabled_addons, now());
        self.shared_lists_register();
        wake
    }

    fn shared_lists_register(&mut self) {
        let offers = self.shared_lists.source.offers();
        let lists = &mut self.shared_lists;
        let before = lists.offered.len();
        let mut changed = false;
        lists.offered.retain(|addon| {
            let keep = offers.iter().any(|o| &o.addon == addon && lists.names.get(addon).is_some_and(|n| *n == name_of(o)));
            if !keep {
                unregister(addon);
            }
            keep
        });
        changed |= before != lists.offered.len();
        for offer in &offers {
            if lists.offered.contains(&offer.addon) {
                continue;
            }
            let name = leak_str(name_of(offer));
            if register(&offer.addon, name, &offer.icon) {
                lists.names.insert(offer.addon.clone(), name);
                lists.offered.push(offer.addon.clone());
                changed = true;
            }
        }
        if changed {
            lists.offered.sort();
            self.addon_panels_in_layout();
        }
    }

    /// Every frame, after the views are drawn: tells the source what is on the screen, asks for what is due, and opens the account
    /// page when a view asked for it.
    pub(crate) fn shared_lists_tick(&mut self, ctx: &Context) {
        self.shared_lists_drop_side(ctx);
        let lists = &mut self.shared_lists;
        lists.held = Held::default();
        for state in lists.states.values_mut() {
            state.end_frame(ctx, lists.source.as_mut());
        }
        let before = lists.source.generation();
        if let Some(wake) = self.shared_lists_sync() {
            ctx.request_repaint_after(wake);
        }
        if self.shared_lists.source.generation() != before {
            ctx.request_repaint();
        }
        if let Some(account) = self.shared_lists.source.take_account() {
            self.open_addon_page(&account.addon, Some("accounts"));
        }
    }

    /// A panel loses the keyboard when something else was pressed, the sidebar is browsed, another tab is opened or the panel is gone.
    fn shared_lists_drop_side(&mut self, ctx: &Context) {
        let drawn = self.shared_lists.drawn.take();
        let claimed = std::mem::take(&mut self.shared_lists.claimed);
        let tab = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.id);
        let browsing = self.tree.sel.is_some() || self.search.sel.is_some();
        let pressed = ctx.input(|i| i.pointer.any_pressed());
        let lost = self.shared_lists.side.as_ref().is_some_and(|s| (pressed && !claimed) || browsing || s.tab != tab || drawn.as_deref() != Some(s.addon.as_str()));
        if lost {
            self.shared_lists.side = None;
        }
    }

    /// The place that has the keyboard: the add-on and the form of its view. None with a dialog or menu open, while the sidebar is
    /// browsed and while another text box is typed in.
    pub(crate) fn shared_lists_keyboard(&self, ctx: &Context) -> Option<(String, Form)> {
        if self.shortcuts_blocked() || egui::Popup::is_any_open(ctx) || self.tree.sel.is_some() || self.search.sel.is_some() {
            return None;
        }
        let at = match &self.shared_lists.side {
            Some(side) => (side.addon.clone(), Form::Side),
            None => match self.tabbar.tabs.get(self.tabbar.active).map(|t| &t.view) {
                Some(View::Source(v)) if v.source.key().name() == NAME => (v.source.key().addon().to_string(), Form::Tab),
                _ => return None,
            },
        };
        let own = |id: egui::Id| field_ids(at.1).contains(&id);
        let other_text = ctx.text_edit_focused() && !ctx.memory(|m| m.focused()).is_some_and(own);
        (!other_text).then_some(at)
    }

    /// At the start of a frame, before the window reads any key: the presses of the views' keys wait for their view.
    pub(crate) fn shared_lists_hold_keys(&mut self, ctx: &Context) {
        self.shared_lists.held = Held::default();
        let Some((_, form)) = self.shared_lists_keyboard(ctx) else { return };
        let typing = ctx.memory(|m| m.focused()).is_some_and(|id| field_ids(form).contains(&id));
        let keys = self.shared_list_keys();
        self.shared_lists.held = ctx.input_mut(|i| keys.hold(i, typing));
    }

    /// The keys of the views as the key settings have them; the built-in ones add `j` and `k` with Vim-style editing.
    pub(crate) fn shared_list_keys(&self) -> ListKeys {
        let mut keys = ListKeys::defaults(self.cfg.vim_mode);
        for (act, action) in ACTIONS {
            if !self.keymap.is_default(action) {
                keys.set(act, self.keymap.bindings(action).iter().filter(|b| b.0.len() == 1).map(|b| b.0[0]).collect());
            }
        }
        keys
    }

    fn shared_lists_show(&mut self, ui: &mut Ui, addon: &str, form: Form) {
        let ctx = ui.ctx().clone();
        if form == Form::Side {
            self.shared_lists.drawn = Some(addon.to_string());
            if ctx.input(|i| i.pointer.any_pressed()) && ui.rect_contains_pointer(ui.max_rect()) {
                self.shared_lists_claim(&ctx, addon);
            }
        }
        let focused_pane = form == Form::Side || self.panes.drawn() == self.panes.focused;
        let active = focused_pane && self.shared_lists_keyboard(&ctx).is_some_and(|(a, f)| a == addon && f == form);
        if active {
            // the keys held at the start of the frame, and no button that Tab gave the keyboard to
            let held = std::mem::take(&mut self.shared_lists.held);
            ctx.input_mut(|i| held.give_back(i));
            if let Some(f) = ctx.memory(|m| m.focused()).filter(|_| !ctx.text_edit_focused()) {
                ctx.memory_mut(|m| m.surrender_focus(f));
            }
        }
        let keys = self.shared_list_keys();
        let saved = self.cfg.interface.shared_lists_side.iter().find(|s| s.addon == addon);
        let state = self.shared_lists.states.entry(addon.to_string()).or_insert_with(|| {
            let mut state = ListsState::new(addon);
            if let Some(s) = saved {
                state.set_side_list(ListRef { key: Account { addon: addon.to_string(), account: s.account.clone() }, list: s.list.clone() });
            }
            state
        });
        let asks = view::show(ui, state, self.shared_lists.source.as_mut(), &keys, form, active);
        if form == Form::Side {
            self.shared_lists_remember(addon);
        }
        for ask in asks {
            self.shared_lists_ask(&ctx, form, ask);
        }
    }

    /// Keeps the list the panel shows, on this computer (it names an account, so never in the vault).
    fn shared_lists_remember(&mut self, addon: &str) {
        let Some(list) = self.shared_lists.states.get(addon).and_then(|s| s.side_list()) else { return };
        let now = crate::config::SideList { addon: addon.to_string(), account: list.key.account.clone(), list: list.list.clone() };
        if self.cfg.interface.shared_lists_side.contains(&now) {
            return;
        }
        self.cfg.interface.shared_lists_side.retain(|s| s.addon != addon);
        self.cfg.interface.shared_lists_side.push(now);
        self.save_config();
    }

    /// The panel of `addon` gets the keyboard.
    fn shared_lists_claim(&mut self, ctx: &Context, addon: &str) {
        self.tree.sel = None;
        self.search.sel = None;
        let own = field_ids(Form::Side);
        if let Some(f) = ctx.memory(|m| m.focused()).filter(|f| !own.contains(f)) {
            ctx.memory_mut(|m| m.surrender_focus(f));
        }
        let tab = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.id);
        self.shared_lists.side = Some(SideKeys { addon: addon.to_string(), tab });
        self.shared_lists.claimed = true;
    }

    fn shared_lists_ask(&mut self, ctx: &Context, form: Form, ask: Ask) {
        match ask {
            Ask::OpenUrl(url) => crate::ui_text::open_web(&url),
            Ask::Leave if form == Form::Side => {
                self.shared_lists.side = None;
                self.focus_pane_keyboard(self.panes.focused);
            }
            Ask::Leave => self.move_keyboard(ctx, false, true, false),
        }
    }

    /// Opens the lists of `addon` in a tab (the one that shows them already, if any).
    pub(crate) fn show_shared_lists(&mut self, addon: &str) {
        if let Some(source) = view_of(addon) {
            self.show_view(View::source(source, Payload::none()), false);
        }
    }

    /// The key *Show the shared lists*: those of the first add-on, or of the one after the add-on whose lists are shown.
    pub(crate) fn show_next_shared_lists(&mut self) {
        let offered = self.shared_lists.offered();
        let current = match self.tabbar.tabs.get(self.tabbar.active).map(|t| &t.view) {
            Some(View::Source(v)) if v.source.key().name() == NAME => offered.iter().position(|a| a == v.source.key().addon()),
            _ => None,
        };
        let next = current.map_or(0, |i| (i + 1) % offered.len().max(1));
        match offered.get(next).cloned() {
            Some(addon) => self.show_shared_lists(&addon),
            None => self.toast(tr("shared-lists-no-account")),
        }
    }

    /// Shows the panel of `addon` in the right sidebar and gives it the keyboard (UX-002).
    fn show_shared_lists_panel(&mut self, ctx: &Context, addon: &str) {
        let Some(panel) = Key::new(addon, NAME).ok().and_then(|k| panel_sources::PanelSource::of_key(&k)) else { return };
        let panel = RightPanel::Source(panel);
        if !self.side.layout.show_panel(panel) {
            self.side.peek = Some(panel);
            self.side.peek_weight = EQUAL;
        }
        self.cfg.show_right = true;
        self.shared_lists_claim(ctx, addon);
        self.shared_lists.drawn = Some(addon.to_string());
    }

    /// The commands of the palette for the lists: each add-on's lists in a tab and in the sidebar, with the key of the Global action.
    pub(crate) fn register_shared_lists_palette(&mut self) {
        let shown = self.keymap.hint(KeyAction::SharedListsShow);
        let mut commands = Vec::new();
        for addon in self.shared_lists.offered() {
            let name = self.shared_lists.name(addon).unwrap_or(addon);
            let group = tr("shared-lists-title");
            let mut tab = tr_args("shared-lists-cmd-tab", &[("name", name)]);
            if let Some(key) = &shown {
                tab = format!("{tab} ({key})");
            }
            // the add-on's own name in English finds them too (LANG-028)
            let english = self.addons_app.english_manifest(addon).and_then(|m| m.shared_lists).map(|s| s.name).filter(|en| en != name).unwrap_or_default();
            let tab = Command::of_source(COMMANDS, &format!("tab:{addon}"), &tab, &group, When::Always);
            let side = Command::of_source(COMMANDS, &format!("side:{addon}"), &tr_args("shared-lists-cmd-side", &[("name", name)]), &group, When::Always);
            commands.extend([tab, side].map(|command| Command { also: english.clone(), ..command }));
        }
        self.palette.set_source(COMMANDS, commands);
        self.register_palette_handler(COMMANDS, Arc::new(|app, flow| app.run_shared_lists_command(flow)));
    }

    fn run_shared_lists_command(&mut self, flow: &Flow) {
        if let Some(addon) = flow.key.strip_prefix("tab:") {
            self.show_shared_lists(addon);
        } else if let Some(addon) = flow.key.strip_prefix("side:") {
            if let Some(ctx) = self.ctx.clone() {
                self.show_shared_lists_panel(&ctx, addon);
            }
        }
    }

    /// `--view shared-lists`: made-up lists, no add-on and no server.
    pub(crate) fn show_shared_lists_demo(&mut self) {
        // (a file named by the recipe of a picture; without one every entry has the neutral sign)
        let pack = std::env::var_os("SHALE_DEMO_ICON_PACK").and_then(|file| crate::fsutil::read_small(file, MAX_BYTES)).and_then(|bytes| Pack::read(&bytes).ok()).map(|(pack, _)| pack);
        self.shared_lists = SharedLists::new(Box::new(Demo::new(pack)));
        self.shared_lists_sync();
        self.show_shared_lists(DEMO);
    }
}
