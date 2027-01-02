use super::*;
use crate::keys::Binding;
use crate::list_model::Why;
use crate::list_model::{Ask, AskFail};
use crate::shared_lists::fake::{club, Fake};
use crate::shared_lists::testkit::typing;
use crate::sidebar::Item;
use crate::sidebar_tests::W;
use crate::vault_state::SavedTab;
use eframe::egui::{Event, Key as Press, Modifiers};
use std::cell::RefCell;
use std::rc::Rc;

/// What a test sees of the source behind the window.
#[derive(Default)]
struct State {
    fake: Fake,
    off: bool,
    account: Option<Account>,
}

struct Host(Rc<RefCell<State>>);

impl Source for Host {
    fn offers(&self) -> Vec<Offer> {
        let s = self.0.borrow();
        if s.off {
            Vec::new()
        } else {
            s.fake.offers()
        }
    }

    fn accounts(&self, addon: &str) -> Vec<Arc<crate::list_model::Account>> {
        self.0.borrow().fake.accounts(addon)
    }

    fn generation(&self) -> u64 {
        self.0.borrow().fake.generation()
    }

    fn in_view(&mut self, key: &Account, lists: &[String]) {
        self.0.borrow_mut().fake.in_view(key, lists);
    }

    fn refresh(&mut self, key: &Account) {
        self.0.borrow_mut().fake.refresh(key);
    }

    fn pack(&self, _: &str) -> Option<Arc<crate::icon_pack::Pack>> {
        None
    }

    fn open_account(&mut self, key: &Account) {
        self.0.borrow_mut().account = Some(key.clone());
    }

    fn change(&mut self, key: &Account, ask: Ask) -> Result<(), AskFail> {
        Source::change(&mut self.0.borrow_mut().fake, key, ask)
    }

    fn dismiss(&mut self, key: &Account) {
        self.0.borrow_mut().fake.dismiss(key);
    }
}

impl ListsHost for Host {
    fn frame(&mut self, _: &AddonsApp, _: &Map<String, Value>, _: &[Login], _: &[String], _: i64) -> Option<Duration> {
        None
    }

    fn take_account(&mut self) -> Option<Account> {
        self.0.borrow_mut().account.take()
    }
}

fn window(tag: &str) -> (W, Rc<RefCell<State>>) {
    let mut w = W::new(tag);
    let state = Rc::new(RefCell::new(State { fake: club(), ..State::default() }));
    w.app.shared_lists = SharedLists::new(Box::new(Host(state.clone())));
    w.frames(4);
    (w, state)
}

fn press(w: &mut W, modifiers: Modifiers, key: Press) {
    for pressed in [true, false] {
        w.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
    }
    w.frames(2);
}

fn open_tab(w: &mut W) {
    w.app.show_shared_lists("lists");
    w.frames(4);
}

fn pane(w: &W, form: Form) -> crate::shared_lists::state::Pane {
    w.app.shared_lists.states["lists"].place(form).pane
}

fn icon() -> Item {
    Item::Addon(leak_str("lists/view"))
}

fn has_keys(w: &W) -> Option<(String, Form)> {
    let ctx = w.app.ctx.clone().expect("a frame has run");
    w.app.shared_lists_keyboard(&ctx)
}

#[test]
fn ext_570_an_offer_adds_the_icon_the_view_and_the_panel_and_takes_them_back() {
    let (mut w, state) = window("lists-offer");
    let key = Key::new("lists", NAME).unwrap();
    assert!(w.ribbon().contains(&icon()), "no vault has to record the add-on");
    assert!(view_of("lists").is_some() && panel_sources::PanelSource::of_key(&key).is_some());
    state.borrow_mut().off = true;
    w.frames(4);
    assert!(!w.ribbon().contains(&icon()));
    assert!(view_of("lists").is_none() && panel_sources::PanelSource::of_key(&key).is_none());
    state.borrow_mut().off = false;
    w.frames(4);
    assert!(w.ribbon().contains(&icon()), "and comes back");
}

#[test]
fn ext_570_the_icon_opens_the_tab_and_a_saved_tab_comes_back() {
    let (mut w, state) = window("lists-tab");
    w.click_at(w.ribbon_icon(icon()).center());
    w.frames(4);
    assert!(w.window_has("Match day"));
    let key = view_of("lists").unwrap().key().clone();
    let saved = SavedTab::of_source(&key);
    assert!(w.app.saved_panes().iter().any(|p| p.tabs.iter().any(|t| t.view == saved.view)), "the tab is saved by its key");
    let kind = saved.view.clone().unwrap();
    assert!(w.app.restore_view_tab(&kind, &saved, true));
    state.borrow_mut().off = true;
    w.frames(4);
    assert!(!w.app.restore_view_tab(&kind, &saved, true), "kept as it is while the add-on offers nothing");
}

#[test]
fn ext_571_the_keys_reach_the_view_and_not_with_a_dialog_open() {
    let (mut w, _state) = window("lists-keys");
    open_tab(&mut w);
    assert_eq!(has_keys(&w), Some(("lists".to_string(), Form::Tab)));
    let before = pane(&w, Form::Tab);
    press(&mut w, Modifiers::NONE, Press::Tab);
    let after = pane(&w, Form::Tab);
    assert_ne!(before, after, "Tab goes to the next pane");
    let ctx = w.app.ctx.clone().unwrap();
    w.app.open_palette(&ctx);
    w.frames(2);
    assert_eq!(has_keys(&w), None);
    press(&mut w, Modifiers::NONE, Press::Tab);
    assert_eq!(pane(&w, Form::Tab), after);
}

#[test]
fn ux_002_a_key_changed_in_the_settings_works_and_is_shown() {
    let (mut w, _state) = window("lists-rebound");
    w.app.keymap.set(KeyAction::SHARED_LISTS_NEXT_PANE, Binding::parse("Ctrl+Alt+U").unwrap()).unwrap();
    open_tab(&mut w);
    let before = pane(&w, Form::Tab);
    press(&mut w, Modifiers::NONE, Press::Tab);
    assert_eq!(pane(&w, Form::Tab), before, "the old key does nothing");
    press(&mut w, Modifiers::COMMAND | Modifiers::ALT, Press::U);
    assert_ne!(pane(&w, Form::Tab), before);
    let shown = w.app.shared_list_keys().hint(Act::NextPane).unwrap();
    assert!(shown.contains('U'), "{shown}");
}

#[test]
fn ext_571_j_and_k_move_only_with_vim_style_editing() {
    let (mut w, _state) = window("lists-vim");
    w.app.cfg.vim_mode = false;
    assert!(!w.app.shared_list_keys().hint(Act::Down).unwrap().contains('j'));
    w.app.cfg.vim_mode = true;
    assert!(w.app.shared_list_keys().hint(Act::Down).unwrap().contains('j'));
}

#[test]
fn ext_571_escape_leaves_the_tab_step_by_step() {
    let (mut w, _state) = window("lists-leave");
    open_tab(&mut w);
    press(&mut w, Modifiers::NONE, Press::Escape);
    assert_eq!(pane(&w, Form::Tab), crate::shared_lists::state::Pane::Tree);
    assert_eq!(has_keys(&w), Some(("lists".to_string(), Form::Tab)), "from the entries to the lists");
    press(&mut w, Modifiers::NONE, Press::Escape);
    assert_eq!(has_keys(&w), None, "the keyboard went to the sidebar");
}

#[test]
fn ext_571_the_panel_takes_the_keyboard_and_a_click_elsewhere_takes_it_away() {
    let (mut w, _state) = window("lists-side");
    let ctx = w.app.ctx.clone().unwrap();
    w.app.show_shared_lists_panel(&ctx, "lists");
    w.frames(4);
    assert!(w.right_has("Match day"));
    assert_eq!(has_keys(&w), Some(("lists".to_string(), Form::Side)));
    let before = pane(&w, Form::Side);
    press(&mut w, Modifiers::NONE, Press::Tab);
    assert_ne!(pane(&w, Form::Side), before);
    let files = w.ribbon_icon(Item::Files).center();
    w.click_at(files);
    w.frames(2);
    assert!(!w.app.shared_lists.side_has_keys());
}

#[test]
fn ext_570_the_panel_keeps_its_list_on_this_computer() {
    let (mut w, _state) = window("lists-remember");
    w.app.cfg.interface.shared_lists_side = vec![crate::config::SideList { addon: "lists".into(), account: "anna".into(), list: "l3".into() }];
    let ctx = w.app.ctx.clone().unwrap();
    w.app.show_shared_lists_panel(&ctx, "lists");
    w.frames(4);
    assert_eq!(w.app.shared_lists.states["lists"].side_list().map(|l| l.list.as_str()), Some("l3"));
    assert_eq!(w.app.cfg.interface.shared_lists_side.len(), 1);
}

#[test]
fn ext_566_nothing_is_asked_while_no_view_is_on_the_screen() {
    let (mut w, state) = window("lists-quiet");
    w.frames(4);
    assert!(state.borrow().fake.seen.is_empty());
    open_tab(&mut w);
    assert!(!state.borrow().fake.seen.is_empty());
    w.app.show_view(View::Tasks, false);
    w.frames(2);
    state.borrow_mut().fake.seen.clear();
    w.frames(4);
    assert!(state.borrow().fake.seen.is_empty());
}

#[test]
fn ext_571_a_refused_key_leads_to_the_account_page() {
    let (mut w, state) = window("lists-refused");
    state.borrow_mut().fake.change(|accounts| accounts[0].failed = Some(Why::RefusedKey));
    open_tab(&mut w);
    assert!(w.app.modal.is_none());
    press(&mut w, Modifiers::SHIFT, Press::A);
    assert!(w.app.modal.is_some(), "the settings are open at the add-on");
}

#[test]
fn ext_570_the_key_and_the_palette_open_the_lists() {
    let (mut w, _state) = window("lists-open");
    w.app.keymap.set(KeyAction::SharedListsShow, Binding::parse("Ctrl+Alt+U").unwrap()).unwrap();
    press(&mut w, Modifiers::COMMAND | Modifiers::ALT, Press::U);
    assert_eq!(has_keys(&w), Some(("lists".to_string(), Form::Tab)));
    w.app.show_view(View::Tasks, false);
    let ctx = w.app.ctx.clone().unwrap();
    let context = w.app.palette_context(&ctx);
    w.app.run_shared_lists_command(&Flow::new(COMMANDS, "tab:lists", context));
    w.frames(2);
    assert_eq!(has_keys(&w), Some(("lists".to_string(), Form::Tab)));
}

#[test]
fn lang_028_the_texts_of_the_window_follow_the_language() {
    let (mut w, _state) = window("lists-language");
    // (each frame chooses the language of the settings)
    w.app.cfg.interface.language = "de".into();
    w.frames(2);
    assert_eq!(w.app.shared_lists.language, crate::i18n::language_generation());
    let german = [tr_args("shared-lists-cmd-tab", &[("name", "X")]), tr_args("shared-lists-cmd-side", &[("name", "X")])];
    crate::i18n::select("en");
    let english = [tr_args("shared-lists-cmd-tab", &[("name", "X")]), tr_args("shared-lists-cmd-side", &[("name", "X")])];
    for (de, en) in german.iter().zip(&english) {
        assert!(de != en && de.contains('X') && en.contains('X'), "{de} / {en}");
    }
}

// spec: LANG-028
#[test]
fn lang_028_the_palette_finds_the_lists_by_the_add_ons_english_name() {
    let (mut w, _state) = window("lists-english");
    // (each frame chooses the language of the settings)
    w.app.cfg.interface.language = "de".into();
    w.frames(2);
    let dir = test_dir::TestDir::new("lists-english-addon");
    w.app.addons_app = crate::settings::addon_english_search_tests::keyed_app(&dir, "lists").0;
    w.app.register_shared_lists_palette();
    let hits = w.app.palette.listed(&w.app.keymap, &crate::palette::Context::default(), "Shopping lists");
    let tab = hits.iter().find(|i| i.id == "shared_lists:tab:lists").expect("found by the English name");
    assert!(!tab.label.contains("Shopping"), "the English name is never shown: {}", tab.label);
    crate::i18n::select("en");
}

#[test]
fn ext_570_the_demo_shows_made_up_lists() {
    let mut w = W::new("lists-demo");
    w.app.show_start_view(Some("shared-lists"));
    w.frames(4);
    assert!(w.window_has("Apples"));
}

#[test]
fn adr_0090_the_window_names_no_add_on() {
    for source in [include_str!("shared_lists.rs"), include_str!("../addon_ui/ribbon.rs")] {
        assert!(!source.to_ascii_lowercase().contains("kitchenowl"));
    }
}

// spec: EXT-599
#[test]
fn ext_599_removing_an_account_names_the_waiting_changes_first() {
    let dir = test_dir::TestDir::new("lists-remove");
    let mut lists = SharedLists::new(Box::new(Host(Rc::default())));
    assert_eq!(lists.warn_removal(dir.path(), "lists", "anna"), None, "nothing waits");
    let store = crate::waiting_changes::Store::new(crate::extension::lists::account_folder(dir.path(), "lists", "anna"));
    let new = crate::waiting_changes::NewChange {
        owner: "lists".into(),
        account: "anna".into(),
        target: "t".into(),
        field: "amount".into(),
        kind: "set".into(),
        label: "Milk".into(),
        seen: serde_json::json!("1 l"),
        wanted: serde_json::json!("2 l"),
    };
    store.add(new, 100).unwrap();
    let words = lists.warn_removal(dir.path(), "lists", "anna");
    assert_eq!(words, Some(tr_count("shared-lists-remove-waiting", 1)));
    assert_eq!(lists.warn_removal(dir.path(), "lists", "anna"), None, "the next press removes it");
}

// spec: EXT-602
#[test]
fn ext_602_keys_typed_in_one_frame_reach_the_line_through_the_window() {
    let (mut w, state) = window("lists-typed");
    open_tab(&mut w);
    w.frame(typing("a").into_iter().chain(typing("carrots, 1 kg")).collect());
    w.frames(2);
    assert_eq!(w.app.shared_lists.states["lists"].place(Form::Tab).edit.add, "carrots, 1 kg");
    assert!(state.borrow().fake.asked.is_empty());
}
