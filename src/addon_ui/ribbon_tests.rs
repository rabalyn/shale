//! The icons of add-ons in the ribbon (EXT-417), through the whole window: a fake add-on (`extension::app::testkit`) with a
//! `ticket` family, a name and an icon. Each test takes an add-on id of its own (DEV-052).

#![cfg(test)]

use super::ribbon::{declared, icon_named};
use super::view::ViewRef;
use crate::app::{ShaleApp, View};
use crate::config::{Config, SidebarCfg};
use crate::extension::accounts::{model, Account};
use crate::extension::app::testkit::{with_manifest, Fixture};
use crate::layout::Icon;
use crate::registry::{Key, Payload};
use crate::sidebar::{Item, Layout};
use crate::ui_test_support::Headless;
use crate::view_sources::ViewSource;
use eframe::egui::{Event, Key as KeyCode, Modifiers, PointerButton, Pos2, Vec2};
use serde_json::Map;
use shale_source_protocol::Manifest;
use test_dir::TestDir;

struct H {
    app: ShaleApp,
    hl: Headless,
    id: &'static str,
    item: Item,
    _dirs: (TestDir, TestDir),
}

impl H {
    /// The add-on `id`, installed and switched on, without an account, in a vault of its own.
    fn new(tag: &str, id: &'static str) -> H {
        let f = with_manifest(tag, id, "families = [\"ticket\"]\nname = \"Help desk\"\nicon = \"ticket\"", "");
        let vault = TestDir::new(&format!("addon-ribbon-{tag}"));
        std::fs::write(vault.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir, .. } = f;
        app.addons_app = addons;
        app.cfg.enabled_addons = vec![id.to_string()];
        let mut hl = Headless::new_held();
        hl.set_size(Vec2::new(1500.0, 900.0));
        let item = Item::from_id(&format!("{id}/view")).unwrap();
        let mut h = H { app, hl, id, item, _dirs: (dir, vault) };
        h.frames();
        h
    }

    fn frames(&mut self) {
        self.hl.frames(&mut self.app, 4);
    }

    /// An account for the add-on, and the open vault records the add-on, as after its first start there (EXT-088).
    fn account(&mut self, account: &str) {
        model::upsert(&mut self.app.cfg.addons, self.id, Account { id: account.into(), name: account.into(), url: "https://h.example".into(), folder: String::new(), sync_on_start: false, sync_hours: 0, values: Map::new() });
        crate::extension::app::requires::record(&mut self.app.vdata.settings, self.id);
        // (a test window keeps no file by itself)
        self.app.vdata.save().unwrap();
        self.frames();
    }

    fn drawn(&self) -> Vec<Item> {
        self.app.side.ribbon_icons.iter().map(|(i, _)| *i).collect()
    }

    fn icons(&self) -> usize {
        self.drawn().iter().filter(|i| **i == self.item).count()
    }

    fn at(&self, item: Item) -> Pos2 {
        self.app.side.ribbon_icons.iter().find(|(i, _)| *i == item).unwrap_or_else(|| panic!("{item:?} is not drawn")).1.center()
    }

    fn click(&mut self, p: Pos2, button: PointerButton) {
        self.hl.click(&mut self.app, p, button);
        self.frames();
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(from)], vec![press(from, true)], vec![Event::PointerMoved(from + Vec2::new(0.0, 12.0))], vec![Event::PointerMoved(to)], vec![Event::PointerMoved(to)], vec![press(to, false)]] {
            self.hl.frame(&mut self.app, events);
        }
        self.frames();
    }

    fn switch(&mut self, on: bool) {
        self.app.cfg.enabled_addons = if on { vec![self.id.to_string()] } else { vec![] };
        self.frames();
    }

    fn source(&self) -> ViewSource {
        ViewSource::of_key(&Key::new(self.id, "ticket").unwrap()).expect("the view is registered")
    }

    fn view(&self) -> View {
        View::source(self.source(), Payload::new(ViewRef::default()))
    }

    fn active(&self) -> View {
        self.app.tabbar.tabs[self.app.tabbar.active].view.clone()
    }
}

// spec: EXT-417
#[test]
fn ext_417_the_icon_appears_with_the_first_account_and_goes_with_the_last() {
    let mut h = H::new("first", "iconfirst");
    assert_eq!(h.icons(), 0, "no account, no icon");
    h.account("one");
    h.account("two");
    assert_eq!(h.icons(), 1, "one icon for the add-on, whatever the number of accounts");
    assert_eq!(h.drawn().last(), Some(&h.item), "a new one comes at the end");
    assert_eq!((h.app.side.name_of(h.item), h.app.side.icon_of(h.item), h.app.side.tip_of(h.item)), ("Help desk", Icon::Ticket, "Help desk"));
    assert!(h.app.addons_app.status(h.id).is_none(), "nothing was started for the icon");
    model::remove(&mut h.app.cfg.addons, h.id, "one");
    h.frames();
    assert_eq!(h.icons(), 1);
    model::remove(&mut h.app.cfg.addons, h.id, "two");
    h.frames();
    assert_eq!(h.icons(), 0, "the last account is gone");
    assert!(h.app.side.layout.on_left(h.item), "its place is kept");
}

// spec: EXT-417
#[test]
fn ext_417_the_icon_is_gone_while_the_add_on_is_off_and_comes_back_at_its_place() {
    let mut h = H::new("off", "iconoff");
    h.account("one");
    // moved between Files and Search
    let search = h.at(Item::Search);
    h.drag(h.at(h.item), search - Vec2::new(0.0, 10.0));
    assert_eq!(h.drawn()[..3], [Item::Files, h.item, Item::Search]);
    h.switch(false);
    assert_eq!(h.icons(), 0);
    // another icon is dragged while this one is not drawn: the drop lands where the marker was
    let (tags, switcher) = (h.at(Item::Tags), h.at(Item::Switcher));
    h.drag(switcher, tags - Vec2::new(0.0, 10.0));
    assert_eq!(h.drawn()[..4], [Item::Files, Item::Search, Item::Switcher, Item::Tags]);
    h.switch(true);
    assert_eq!(h.drawn()[..5], [Item::Files, h.item, Item::Search, Item::Switcher, Item::Tags], "back between the same icons");
    assert_eq!(h.app.cfg.sidebars.ribbon[1], "iconoff/view", "stored");
}

// spec: EXT-417
#[test]
fn ext_417_a_hidden_icon_stays_hidden_and_is_offered_only_while_in_use() {
    let mut h = H::new("hidden", "iconhidden");
    h.account("one");
    h.click(h.at(h.item), PointerButton::Secondary);
    let remove = h.app.side.menu.remove.expect("the menu of the icon").center();
    h.click(remove, PointerButton::Primary);
    assert_eq!(h.icons(), 0);
    let offered = |h: &mut H| {
        h.click(h.at(Item::Files), PointerButton::Secondary);
        let offered = h.app.side.menu.restore.iter().any(|(i, _)| *i == h.item);
        h.hl.frame(&mut h.app, vec![Event::Key { key: KeyCode::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        h.frames();
        offered
    };
    assert!(offered(&mut h), "it can be restored while the add-on is in use");
    h.switch(false);
    assert!(!offered(&mut h), "not while the add-on is off");
    h.switch(true);
    assert_eq!(h.icons(), 0, "still hidden");
    assert_eq!(h.app.cfg.sidebars.hidden.iter().filter(|i| *i == "iconhidden/view").count(), 1);
}

// spec: EXT-417
#[test]
fn ext_417_an_icon_is_shown_only_in_a_vault_that_uses_the_add_on() {
    let mut h = H::new("vaults", "iconvaults");
    h.account("one");
    assert_eq!(h.icons(), 1);
    let first = h.app.vault.as_ref().unwrap().root.clone();
    let other = TestDir::new("addon-ribbon-vaults-other");
    std::fs::write(other.join("B.md"), "# B\n").unwrap();
    h.app.open_vault(&other);
    h.frames();
    assert_eq!(h.icons(), 0, "the account is there, this vault does not use the add-on");
    // the vault that another computer syncs uses it too (EXT-103)
    h.app.vdata.settings.other.insert("addons".into(), serde_json::json!({ "iconvaults": { "sync-device": "elsewhere" } }));
    h.frames();
    assert_eq!(h.icons(), 1);
    h.app.vdata.settings.other.remove("addons");
    h.app.open_vault(&first);
    h.frames();
    assert_eq!(h.icons(), 1);
}

// spec: EXT-417
#[test]
fn ext_417_a_click_shows_the_view_a_middle_click_opens_a_tab_and_the_alt_keys_work() {
    let mut h = H::new("click", "iconclick");
    // the Linux/Windows Alt keys, which macOS does not have (KEY-015)
    h.app.keymap = crate::keys::Keymap::from_overrides_for(&h.app.cfg.keybindings, false);
    h.account("one");
    let tabs = h.app.tabbar.tabs.len();
    h.click(h.at(h.item), PointerButton::Primary);
    assert_eq!(h.active(), h.view());
    let n = h.app.tabbar.tabs.len();
    let current = h.app.side.addons.in_use.values().next().unwrap().shows(Some(&h.active()));
    assert!(current && n >= tabs, "the icon is marked as current while its view is shown");
    h.click(h.at(h.item), PointerButton::Primary);
    assert_eq!(h.app.tabbar.tabs.len(), n, "the tab that shows the view is used again");
    h.click(h.at(h.item), PointerButton::Middle);
    assert_eq!(h.app.tabbar.tabs.len(), n + 1, "a new tab");
    assert_eq!(h.active(), h.view());
    // Alt+1 presses the first drawn icon (KEY-015): the add-on's, once it is first
    h.app.actions.push(crate::app::Action::ShowViewInNewTab(View::graph()));
    h.frames();
    h.app.side.layout.ribbon.retain(|i| *i != h.item);
    h.app.side.layout.ribbon.insert(0, h.item);
    h.frames();
    h.hl.frame(&mut h.app, vec![Event::Key { key: KeyCode::Num1, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::ALT }]);
    h.frames();
    assert_eq!(h.active(), h.view());
    // and while it is not drawn, Alt+1 presses the icon that is first on screen
    h.switch(false);
    h.app.side.left = crate::app::LeftPanel::Search;
    h.hl.frame(&mut h.app, vec![Event::Key { key: KeyCode::Num1, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::ALT }]);
    h.frames();
    assert_eq!(h.app.side.left, crate::app::LeftPanel::Files);
}

fn manifest(extra: &str) -> Manifest {
    toml::from_str(&format!("id = \"helpdesk\"\nversion = \"1.0.0\"\n{extra}\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n")).unwrap()
}

// spec: EXT-417
#[test]
fn ext_417_an_unknown_icon_and_a_hostile_or_missing_name_still_give_an_icon() {
    let of = |extra: &str| declared("helpdesk", &manifest(&format!("families = [\"ticket\"]\n{extra}"))).expect("a view of its own");
    for icon in ["", "icon = \"skull\"", "icon = \"../x.png\"", "icon = 5", "icon = [\"ticket\"]"] {
        assert_eq!(of(icon).icon(), Icon::Addon, "{icon}");
    }
    assert_eq!((of("icon = \"ticket\"").icon(), icon_named(Some("chat"))), (Icon::Ticket, Icon::Chat));
    assert_eq!(of("").name(), "helpdesk", "no name: the id");
    assert_eq!(of("name = \"  \\u202E\\u200B \"").name(), "helpdesk", "a name of nothing that shows: the id");
    assert_eq!(of("name = \"Help\\n\\u202Edesk\"").name(), "Help desk");
    assert_eq!(of(&format!("name = \"{}\"", "x".repeat(500))).name().chars().count(), 40);
}

// spec: EXT-417
#[test]
fn ext_417_a_name_a_built_in_icon_has_already_is_told_apart() {
    let f = with_manifest("clash", "iconclash", "families = [\"ticket\"]\nname = \"files\"", "");
    let vault = TestDir::new("addon-ribbon-clash");
    let mut app = ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
    let Fixture { app: addons, dir, .. } = f;
    app.addons_app = addons;
    app.cfg.enabled_addons = vec!["iconclash".into()];
    let mut h = H { app, hl: Headless::new_held(), id: "iconclash", item: Item::from_id("iconclash/view").unwrap(), _dirs: (dir, vault) };
    h.frames();
    h.account("one");
    assert_eq!(h.app.side.name_of(h.item), "files (iconclash)");
}

// spec: EXT-417, ZAM-127
#[test]
fn ext_417_an_add_on_without_a_view_of_its_own_gets_no_second_icon() {
    for families in ["", "families = [\"icalendar\"]", "families = [\"chat_event\"]", "families = [\"rfc5322\", \"post\"]"] {
        assert_eq!(declared("helpdesk", &manifest(families)), None, "{families}");
    }
    // the forge view is Shale's own and has its icon already (FRG-132)
    assert_eq!(declared("forge", &manifest("families = [\"ticket\"]")), None);
    let zammad: Manifest = toml::from_str(include_str!("../../crates/shale-addon-zammad/manifest.toml")).unwrap();
    let icon = declared("zammad", &zammad).expect("Zammad has a view");
    assert_eq!((icon.name(), icon.icon()), ("Zammad", Icon::Ticket));
}

// spec: EXT-434, EXT-445
#[test]
fn ext_434_the_icons_of_the_link_sources_shale_ships_are_of_the_hosts_set() {
    for (text, icon) in [(include_str!("../../crates/shale-addon-netbox/manifest.toml"), Icon::Server), (include_str!("../../crates/shale-addon-immich/manifest.toml"), Icon::Picture)] {
        let manifest: Manifest = toml::from_str(text).unwrap();
        let source = manifest.link_source.expect("a source of links");
        assert_eq!(icon_named(Some(&source.icon)), icon, "{}", manifest.id);
        assert!(source.insert.is_none_or(|i| icon_named(Some(&i.icon)) == icon), "{}", manifest.id);
    }
}

// spec: EXT-417, EXT-561
#[test]
fn ext_417_shared_lists_have_a_cart_that_is_not_the_sign_of_the_tasks() {
    // (its texts are keys, which only the reader of a package resolves)
    let manifest: toml::Table = toml::from_str(include_str!("../../crates/shale-addon-kitchenowl/manifest.toml")).unwrap();
    assert_eq!(icon_named(manifest["shared_lists"]["icon"].as_str()), Icon::Cart);
    // a host asks for the exact name: any other word is the puzzle piece, as in a host that does not know the cart
    for other in ["shopping_cart", "Shopping-Cart", "cart", "shopping-cart "] {
        assert_eq!(icon_named(Some(other)), Icon::Addon, "{other:?}");
    }
}

// spec: EXT-417, LAY-002
#[test]
fn ext_417_a_stored_key_that_nothing_registers_survives_a_save() {
    let stored = SidebarCfg { ribbon: vec!["files".into(), "gone/view".into(), "search".into(), "bogus".into(), "shale/nothing".into()], right: vec![], hidden: vec!["other/view".into()] };
    let mut cfg = Config { sidebars: stored, ..Config::default() };
    let layout = Layout::from_config(&cfg);
    layout.store(&mut cfg);
    assert_eq!(cfg.sidebars.ribbon[..3], ["files", "gone/view", "search"]);
    assert!(cfg.sidebars.hidden.contains(&"other/view".to_string()));
    assert!(!cfg.sidebars.ribbon.iter().any(|i| i == "bogus" || i == "shale/nothing"), "what is no add-on's key is repaired away as before");
}

// spec: EXT-232
#[test]
fn ext_232_a_tab_title_and_an_open_button_write_the_name_the_manifest_writes() {
    let mut h = H::new("written", "iconwritten");
    h.account("one");
    assert_eq!(&*h.app.addons_app.written_name(h.id), "Help desk", "not the name made from the id");
    let View::Source(shown) = h.view() else { panic!("the view of a source") };
    assert_eq!(super::view::title(&h.app, &shown), "Help desk Tickets");
    let page = crate::extension::app::page::Page::build(&h.app.addons_app, &h.app.cfg.enabled_addons, None);
    let row = page.rows.iter().find(|r| r.id == h.id).expect("the row of the add-on");
    assert_eq!(row.views.iter().map(|(_, title)| title.as_str()).collect::<Vec<_>>(), vec!["Help desk Tickets"]);
}
