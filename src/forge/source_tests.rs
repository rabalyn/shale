//! The window never waits on the source, a stopped helper keeps the cached view, `forge/changed` refreshes what is shown, and without the add-on the views say so
//! (FRG-130, FRG-026).

use super::fake::*;
use super::state::ForgeState;
use super::testkit::H;
use super::view::Ask;
use super::*;
use eframe::egui::Key;

fn issues() -> ForgeRef {
    ForgeRef::new(FORGEJO, MAIN_REPO, ItemKind::Issue)
}

fn count_lists(h: &H, key: &ListKey) -> usize {
    h.lists().iter().filter(|k| *k == key).count()
}

fn page(n: u32) -> ListKey {
    ListKey { r: issues(), filter: Filter::default(), page: n }
}

// spec: FRG-130
#[test]
fn frg_130_a_source_that_never_answers_leaves_the_ui_responsive_and_is_asked_once() {
    let (mut h, log) = H::silent();
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert!(h.has("Loading…"), "the view says that it waits, in words: {:?}", h.text);
    assert!(h.rect("forge:filter").is_some() && h.rect("forge:refresh").is_some(), "the chips, the filter box and the footer are there and work");
    h.key(Key::J);
    h.key(Key::N);
    h.click("forge:chip:closed");
    let lists: Vec<ListKey> = log.lock().unwrap().iter().filter_map(|c| if let ForgeCommand::List(k) = c { Some(k.clone()) } else { None }).collect();
    assert_eq!(lists.len(), 2, "the first list once, and the closed list once after the chip: {lists:?}");
    assert!(h.st.waiting(), "something is in flight: the window looks again soon");
    h.pane_frame(vec![]);
    assert!(h.pane_rect("forgepane:account:fk-forgejo").is_some(), "the sidebar section is drawn without its answers");
}

// spec: FRG-130
#[test]
fn frg_130_a_tick_says_whether_something_arrived_so_the_window_draws_again() {
    let mut st = ForgeState::new();
    assert!(!st.tick(), "no source: nothing arrives");
    let ctx = eframe::egui::Context::default();
    st.set_ctx(&ctx);
    st.sync_accounts(&accounts());
    st.set_source(Box::new(FakeSource::new(st.waker())));
    st.want_repos(FORGEJO);
    assert!(st.tick(), "the repositories came");
    assert!(!st.tick(), "and nothing since");
    assert_eq!(st.account(FORGEJO).unwrap().repos.len(), 3);
    st.want_repos(FORGEJO);
    assert!(!st.waiting(), "an account that has its repositories is not asked again");
}

// spec: FRG-130
#[test]
fn frg_130_a_stopped_helper_shows_not_running_and_keeps_what_was_loaded() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    assert!(!h.has_part("not running"));
    h.extra.lock().unwrap().push(ForgeUpdate::Running(false));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("The forge add-on is not running. What was loaded is shown."), "{:?}", h.text);
    assert!(h.rect("forge:row:1").is_some(), "the cached rows stay");
    h.pane_frame(vec![]);
    assert!(h.has("The forge add-on is not running. What was loaded is shown."), "the sidebar section says it too");
    h.extra.lock().unwrap().push(ForgeUpdate::Running(true));
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(!h.has_part("not running"));
}

// spec: FRG-130
#[test]
fn frg_130_changed_asks_again_for_what_is_shown_and_drops_what_is_not_and_only_for_its_account() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    h.key(Key::N);
    h.settle("page two", |h| h.rect("forge:row:43").is_some());
    h.key(Key::P);
    h.settle("page one", |h| h.rect("forge:row:1").is_some());
    let r = issues();
    h.st.ui_of(&r).sel = Some("1".into());
    h.settle("the detail", |h| h.rect("forge:open-browser").is_some());
    assert!(h.st.lists.contains_key(&page(2)), "page two is held, though not shown");
    let (shown, items) = (count_lists(&h, &page(1)), h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(_))).count());
    // another account's keys change: nothing here
    h.extra.lock().unwrap().push(ForgeUpdate::Changed { account: GITHUB.into(), keys: vec![r.list_key()] });
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(count_lists(&h, &page(1)), shown);
    h.extra.lock().unwrap().push(ForgeUpdate::Changed { account: FORGEJO.into(), keys: vec![r.list_key()] });
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(count_lists(&h, &page(1)), shown + 1, "the page that is shown is asked for again");
    assert_eq!(h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(_))).count(), items + 1, "so is the item that is open");
    assert!(!h.st.lists.contains_key(&page(2)), "the page that is not shown is dropped and asked for when it is");
    assert!(h.rect("forge:row:1").is_some(), "what is shown stays while it is refreshed");
    // one item's key: only that item
    h.extra.lock().unwrap().push(ForgeUpdate::Changed { account: FORGEJO.into(), keys: vec![r.item_key("1")] });
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(_))).count(), items + 2);
}

// spec: FRG-130
#[test]
fn frg_130_removing_an_account_drops_everything_held_of_it_and_the_order_is_the_settings() {
    let mut h = H::demo(ItemKind::Issue);
    h.loaded();
    h.st.ui_of(&issues()).sel = Some("1".into());
    h.settle("the detail", |h| h.rect("forge:open-browser").is_some());
    let mut entries = accounts();
    entries.reverse();
    h.st.sync_accounts(&entries);
    assert_eq!(h.st.accounts.iter().map(|a| a.entry.id.as_str()).collect::<Vec<_>>(), [GITHUB, FORGEJO], "the settings' order");
    h.st.sync_accounts(&entries[..1]);
    assert!(h.st.lists.is_empty() && h.st.details.is_empty() && h.st.ui.is_empty(), "nothing of the removed account stays in memory");
    assert!(h.st.account(FORGEJO).is_none());
    let mut map: std::collections::HashMap<u32, u32> = Default::default();
    for i in 0..10 {
        put_capped(&mut map, i, i, 3);
    }
    assert!(map.len() <= 3 && map.contains_key(&9), "a full map makes room by dropping what it holds: {map:?}");
    put_capped(&mut map, 9, 99, 3);
    assert_eq!((map.len() <= 3, map[&9]), (true, 99), "a key it has is updated");
}

// spec: FRG-026
#[test]
fn frg_026_without_the_add_on_the_tab_and_the_section_say_so_and_offer_its_page() {
    let mut h = H::demo(ItemKind::Issue);
    h.st.sync_accounts(&[]);
    h.st.addon_note = Some(AddonNote { note: "The forge views need the add-on Forge, which is not installed.".into(), button: "Click here to install Forge".into(), addon: ADDON.into() });
    h.frame(vec![]);
    assert!(h.has("The forge views need the add-on Forge, which is not installed.") && h.has("Click here to install Forge"), "{:?}", h.text);
    assert_eq!(h.click("forge:addon-button"), [Ask::OpenAddon(ADDON.into())]);
    h.pane_frame(vec![]);
    assert!(h.has("Click here to install Forge"), "the section shows the same note instead of accounts");
    assert_eq!(h.pane_click("forgepane:addon-button").open_addon.as_deref(), Some(ADDON));
    assert!(h.rect("forge:row:1").is_none(), "no list is drawn while the add-on is missing");
}

// spec: FRG-026
#[test]
fn frg_026_without_an_account_the_views_offer_to_add_one_and_with_accounts_they_ask_for_a_repository() {
    let mut h = H::demo(ItemKind::Issue);
    h.st.sync_accounts(&[]);
    h.frame(vec![]);
    assert!(h.has("No forge account yet. Add one in Settings → Add-ons → Forges."), "{:?}", h.text);
    assert_eq!(h.click("forge:add-account"), [Ask::OpenAddon(ADDON.into())]);
    h.pane_frame(vec![]);
    assert_eq!(h.pane_click("forgepane:add-account").open_addon.as_deref(), Some(ADDON));
    h.st.sync_accounts(&accounts());
    h.r = None;
    h.frame(vec![]);
    assert!(h.has("Choose a repository in the sidebar."), "{:?}", h.text);
    // a tab that names an account the settings no longer have is the same as none
    h.r = Some(ForgeRef::new("gone", "a/b", ItemKind::Issue));
    h.frame(vec![]);
    assert!(h.has("Choose a repository in the sidebar."));
    assert_eq!(view::title(None), "Forges");
    assert_eq!(view::title(Some(&issues())), "ada/shale · Issues");
}
