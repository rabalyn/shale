use crate::app::View;
use crate::chat::ChatRef;
use crate::registry::{Key, Payload};
use crate::social::FeedRef;
use crate::view_sources::*;

fn feed(name: &str) -> FeedRef {
    FeedRef::new("acct", name)
}

fn room(name: &str) -> ChatRef {
    ChatRef { account: "acct".into(), room: name.into() }
}

fn entry(i: usize) -> ViewSourceDesc {
    sources().at(i).map(|(_, d)| d.clone()).unwrap()
}

// spec: EXT-065
#[test]
fn ext_065_the_four_views_are_registered_from_inside_the_binary_under_core_keys() {
    let keys: Vec<String> = sources().iter().map(|(k, _)| k.to_string()).collect();
    assert_eq!(keys, ["shale/calendar", "shale/mail", "shale/social", "shale/chat", "shale/forge"]);
    for (s, name) in [(ViewSource::CALENDAR, "calendar"), (ViewSource::MAIL, "mail"), (ViewSource::SOCIAL, "social"), (ViewSource::CHAT, "chat"), (ViewSource::FORGE, "forge")] {
        assert_eq!(s.key(), &Key::core(name).unwrap());
        assert_eq!(ViewSource::of_key(s.key()), Some(s));
    }
    assert_eq!(ViewSource::of_key(&Key::new("other", "mail").unwrap()), None);
}

// spec: EXT-065
#[test]
fn ext_065_the_state_of_a_view_is_a_typed_payload_that_compares_and_downcasts() {
    assert_eq!(View::social(Some(feed("home"))), View::social(Some(feed("home"))));
    assert_ne!(View::social(Some(feed("home"))), View::social(Some(feed("list:1"))));
    assert_ne!(View::social(Some(feed("home"))), View::social(None));
    assert_ne!(View::social(None), View::chat(None), "two sources with no state are two views");
    assert_ne!(View::mail(), View::calendar());
    assert_eq!(View::chat(Some(room("!a:x"))).chat_ref(), Some(&room("!a:x")));
    assert_eq!(View::social(Some(feed("home"))).feed(), Some(&feed("home")));
    assert_eq!((View::social(None).feed(), View::chat(None).chat_ref(), View::mail().feed(), View::Tasks.chat_ref()), (None, None, None, None));
    assert!(View::social(None).is_social() && View::social(Some(feed("x"))).is_social() && !View::chat(None).is_social());
    assert!(View::chat(None).is_chat() && View::mail().is_mail() && View::calendar().is_calendar() && !View::Tasks.is_mail());
    // a state of another type than the source's own is no feed and never equals one
    let odd = View::source(ViewSource::SOCIAL, Payload::new(5_u8));
    assert_eq!((odd.feed(), odd == View::social(None)), (None, false));
    assert!(odd.is_social() && odd.source_desc().is_some() && View::Tasks.source_desc().is_none());
}

// spec: EXT-065
#[test]
fn ext_065_a_view_registers_without_a_core_enum_and_a_clash_is_refused() {
    let mut reg = builtin::registry();
    let desc = |addon: &str, name: &str| ViewSourceDesc { key: Key::new(addon, name).unwrap(), ..entry(1) };
    register(&mut reg, desc("zammad-extra", "tickets")).unwrap();
    assert_eq!(reg.len(), 6);
    assert!(register(&mut reg, desc("zammad-extra", "tickets")).is_err(), "a key twice");
    assert!(register(&mut reg, desc("shale", "mail")).is_err(), "the key of a built-in view");
}

// spec: EXT-065
#[test]
fn ext_065_the_views_say_which_keys_they_leave_alone() {
    let mail = ViewSource::MAIL.descriptor();
    assert!(!mail.vim_normal && mail.main_keys.is_some() && mail.own_pane_keys, "Space and f are mail keys");
    for s in [ViewSource::CALENDAR, ViewSource::SOCIAL, ViewSource::CHAT] {
        let d = s.descriptor();
        assert!(d.vim_normal && d.main_keys.is_none() && !d.own_pane_keys, "{}", d.key);
    }
    // `j` and `k` are the keys of the forge list, not of the editor's normal mode (FRG-134)
    let forge = ViewSource::FORGE.descriptor();
    assert!(!forge.vim_normal && forge.main_keys.is_none() && !forge.own_pane_keys);
}

// spec: FRG-133
#[test]
fn frg_133_the_forge_view_is_a_source_view_of_a_list_that_is_not_saved_with_the_tabs() {
    let list = crate::forge::ForgeRef::new("a", "o/n", crate::forge::ItemKind::Issue);
    assert!(View::forge(Some(list.clone())).is_forge() && View::forge(None).is_forge() && !View::chat(None).is_forge());
    assert_eq!(View::forge(Some(list.clone())), View::forge(Some(list)));
    assert_ne!(View::forge(None), View::chat(None), "two sources with no state are two views");
    assert_eq!(crate::forge::view::title(None), "Forges");
}
