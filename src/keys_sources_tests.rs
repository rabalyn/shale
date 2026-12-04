use crate::keys::sources::*;
use crate::keys::{Action, Binding, Keymap, Scope, DEFS};
use crate::registry::Key;
use eframe::egui::Key as EguiKey;
use std::collections::BTreeMap;

fn b(s: &str) -> Binding {
    Binding::parse(s).unwrap()
}

// spec: EXT-067
#[test]
fn ext_067_the_scopes_of_mail_and_chat_are_registered_from_inside_the_binary_under_core_keys() {
    let keys: Vec<String> = sources().iter().map(|(k, _)| k.to_string()).collect();
    assert_eq!(keys, ["shale/mail_view", "shale/chat_box"]);
    assert_eq!(SourceScope::MAIL_VIEW.key(), &Key::core("mail_view").unwrap());
    assert_eq!(SourceScope::of_key(SourceScope::CHAT_BOX.key()), Some(SourceScope::CHAT_BOX));
    assert_eq!((Scope::MAIL_VIEW, Scope::CHAT_BOX), (Scope::Source(SourceScope::MAIL_VIEW), Scope::Source(SourceScope::CHAT_BOX)));
    assert_eq!((Scope::MAIL_VIEW.label(), Scope::CHAT_BOX.label()), ("Mail view", "Chat input box (text box has the keyboard)"));
    assert_eq!(Scope::ALL.iter().filter(|s| s.source_desc().is_some()).count(), 2, "the list of the keybindings shows both");
    assert!(Scope::Global.source_desc().is_none());
}

// spec: EXT-067
#[test]
fn ext_067_the_rules_of_the_scopes_of_mail_and_chat_are_the_ones_from_before_the_registry() {
    // what a scope sees
    assert!(Scope::MAIL_VIEW.overlaps(Scope::Global) && Scope::MAIL_VIEW.overlaps(Scope::MainViews) && Scope::MainViews.overlaps(Scope::MAIL_VIEW));
    assert!(!Scope::MAIL_VIEW.overlaps(Scope::NoteView) && !Scope::MAIL_VIEW.overlaps(Scope::FileList) && !Scope::MAIL_VIEW.overlaps(Scope::CHAT_BOX));
    assert!(Scope::CHAT_BOX.overlaps(Scope::CHAT_BOX) && !Scope::CHAT_BOX.overlaps(Scope::Global) && !Scope::Global.overlaps(Scope::CHAT_BOX));
    // the rules for a binding
    let k = Keymap::for_os(false);
    assert!(k.check_rules(Action::ChatBold, &b("B")).unwrap_err().contains("needs Ctrl or Alt"), "a text box has the keyboard");
    assert!(k.check_rules(Action::ChatBold, &b("Ctrl+Z")).unwrap_err().contains("reserved for text editing"));
    assert_eq!(k.check_rules(Action::ChatBold, &b("Ctrl+Alt+B")), Ok(()));
    assert_eq!(k.check_rules(Action::MailReply, &b("Q")), Ok(()), "the mail view takes single keys");
    assert!(k.check_rules(Action::MailReply, &b("Enter")).unwrap_err().contains("fixed meaning"));
    assert_eq!(SourceScope::MAIL_VIEW.descriptor().reserved, &[EguiKey::Enter, EguiKey::Escape]);
}

// spec: EXT-067
#[test]
fn ext_067_a_scope_registers_without_a_core_enum_and_a_clash_is_refused() {
    let mut reg = builtin();
    let desc = |addon: &str, name: &str| ScopeDesc { key: Key::new(addon, name).unwrap(), ..sources().at(0).map(|(_, d)| d.clone()).unwrap() };
    register(&mut reg, desc("zammad-extra", "tickets")).unwrap();
    assert_eq!(reg.len(), 3);
    assert!(register(&mut reg, desc("zammad-extra", "tickets")).is_err(), "a key twice");
    assert!(register(&mut reg, desc("shale", "chat_box")).is_err(), "the key of a built-in scope");
    let mut nameless = desc("third", "none");
    nameless.label = "";
    assert!(register(&mut reg, nameless).is_err());
}

// spec: EXT-067
#[test]
fn ext_067_the_stored_names_of_the_mail_and_chat_keys_still_load() {
    let ids = ["mail.reply", "mail.button_import", "chat.bold", "chat.link"];
    let (mail, chat) = (DEFS.iter().filter(|d| d.scope == Scope::MAIL_VIEW).count(), DEFS.iter().filter(|d| d.scope == Scope::CHAT_BOX).count());
    assert!(mail > 30 && chat == 4, "{mail} {chat}");
    for id in ids {
        assert!(DEFS.iter().any(|d| d.id == id), "{id} is still an action of the keymap");
    }
    // a keymap file of before the registry: the ids are the keys, and its bindings are read
    let saved: BTreeMap<String, Vec<String>> = [("mail.reply".to_string(), vec!["Ctrl+Alt+Y".to_string()]), ("chat.bold".to_string(), vec!["Ctrl+Alt+B".to_string()])].into();
    let k = Keymap::from_overrides_for(&saved, false);
    assert_eq!(k.bindings(Action::MailReply), vec![b("Ctrl+Alt+Y")]);
    assert_eq!(k.bindings(Action::ChatBold), vec![b("Ctrl+Alt+B")]);
    assert_eq!(k.overrides(), saved, "and written back as they were");
    assert_eq!((Action::MailReply.def().id, Action::MailReply.def().scope), ("mail.reply", Scope::MAIL_VIEW));
    assert_eq!((Action::ChatBold.def().id, Action::ChatBold.def().scope), ("chat.bold", Scope::CHAT_BOX));
}
