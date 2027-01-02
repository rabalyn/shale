use crate::keys::sources::*;
use crate::keys::{actions, defs, Action, Binding, Keymap, Scope};
use crate::registry::Key;
use eframe::egui::Key as EguiKey;
use std::collections::BTreeMap;

fn b(s: &str) -> Binding {
    Binding::parse(s).unwrap()
}

// spec: EXT-067
#[test]
fn ext_067_the_scopes_of_mail_chat_and_the_forge_tree_are_registered_from_inside_the_binary_under_core_keys() {
    let keys: Vec<String> = sources().iter().map(|(k, _)| k.to_string()).collect();
    assert_eq!(keys, ["shale/mail_view", "shale/chat_box", "shale/forge_tree", "shale/shared_lists"]);
    assert_eq!(SourceScope::MAIL_VIEW.key(), &Key::core("mail_view").unwrap());
    assert_eq!(SourceScope::of_key(SourceScope::CHAT_BOX.key()), Some(SourceScope::CHAT_BOX));
    assert_eq!((Scope::MAIL_VIEW, Scope::CHAT_BOX), (Scope::Source(SourceScope::MAIL_VIEW), Scope::Source(SourceScope::CHAT_BOX)));
    assert_eq!((Scope::MAIL_VIEW.label(), Scope::CHAT_BOX.label()), ("Mail view", "Chat input box (text box has the keyboard)"));
    assert_eq!(Scope::ALL.iter().filter(|s| s.source_desc().is_some()).count(), 4, "the list of the keybindings shows all four");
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
    assert!(k.check_rules(Action::CHAT_BOLD, &b("B")).unwrap_err().contains("needs Ctrl or Alt"), "a text box has the keyboard");
    assert!(k.check_rules(Action::CHAT_BOLD, &b("Ctrl+Z")).unwrap_err().contains("reserved for text editing"));
    assert_eq!(k.check_rules(Action::CHAT_BOLD, &b("Ctrl+Alt+B")), Ok(()));
    assert_eq!(k.check_rules(Action::MAIL_REPLY, &b("Q")), Ok(()), "the mail view takes single keys");
    assert!(k.check_rules(Action::MAIL_REPLY, &b("Enter")).unwrap_err().contains("fixed meaning"));
    assert_eq!(SourceScope::MAIL_VIEW.descriptor().reserved, &[EguiKey::Enter, EguiKey::Escape]);
}

// spec: EXT-067
#[test]
fn ext_067_a_scope_registers_without_a_core_enum_and_a_clash_is_refused() {
    let mut reg = builtin();
    let desc = |addon: &str, name: &str| ScopeDesc { key: Key::new(addon, name).unwrap(), ..sources().at(0).map(|(_, d)| d.clone()).unwrap() };
    register(&mut reg, desc("zammad-extra", "tickets")).unwrap();
    assert_eq!(reg.len(), sources().len() + 1);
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
    let (mail, chat) = (defs().filter(|d| d.scope == Scope::MAIL_VIEW).count(), defs().filter(|d| d.scope == Scope::CHAT_BOX).count());
    assert!(mail > 30 && chat == 4, "{mail} {chat}");
    for id in ids {
        assert!(defs().any(|d| d.id == id), "{id} is still an action of the keymap");
    }
    // a keymap file of before the registry: the ids are the keys, and its bindings are read
    let saved: BTreeMap<String, Vec<String>> = [("mail.reply".to_string(), vec!["Ctrl+Alt+Y".to_string()]), ("chat.bold".to_string(), vec!["Ctrl+Alt+B".to_string()])].into();
    let k = Keymap::from_overrides_for(&saved, false);
    assert_eq!(k.bindings(Action::MAIL_REPLY), vec![b("Ctrl+Alt+Y")]);
    assert_eq!(k.bindings(Action::CHAT_BOLD), vec![b("Ctrl+Alt+B")]);
    assert_eq!(k.overrides(), saved, "and written back as they were");
    assert_eq!((Action::MAIL_REPLY.def().id, Action::MAIL_REPLY.def().scope), ("mail.reply", Scope::MAIL_VIEW));
    assert_eq!((Action::CHAT_BOLD.def().id, Action::CHAT_BOLD.def().scope), ("chat.bold", Scope::CHAT_BOX));
}

fn action_desc(addon: &str, name: &str) -> actions::ActionDesc {
    let key = Key::new(addon, name).unwrap();
    let id: &'static str = if addon == "shale" { Box::leak(format!("{addon}.{name}").into_boxed_str()) } else { Box::leak(key.to_string().into_boxed_str()) };
    actions::ActionDesc { key, id, label: "Archive", scope: Scope::Global, defaults: &["Ctrl+Alt+7"], after: None }
}

// spec: EXT-067
#[test]
fn ext_067_the_actions_of_mail_chat_and_the_forge_tree_are_registered_from_inside_the_binary_under_core_keys() {
    let keys: Vec<String> = actions::actions().iter().map(|(k, _)| k.to_string()).collect();
    assert!(keys.iter().all(|k| k.starts_with("shale/")), "{keys:?}");
    assert!(keys.contains(&"shale/mail_reply".to_string()) && keys.contains(&"shale/chat_bold".to_string()) && keys.contains(&"shale/mail_button_reply_all".to_string()));
    assert_eq!(actions::SourceAction::of_key(&Key::core("mail_reply").unwrap()).map(Action::Source), Some(Action::MAIL_REPLY));
    assert_eq!(Action::MAIL_REPLY.def().id, "mail.reply");
    // none is a variant of the core's enum any more: the handle is the whole action
    assert!(matches!(Action::MAIL_REPLY, Action::Source(_)) && matches!(Action::CHAT_BOLD, Action::Source(_)));
    assert!(!matches!(Action::Save, Action::Source(_)), "the actions of the core stay variants");
    // the list of the keymap shows them where the rows of the table were: the chat keys after note.replace, the key of the forge tree and the mail keys last
    let all: Vec<&str> = defs().map(|d| d.id).collect();
    assert_eq!(all.len(), crate::keys::DEFS.len() + keys.len());
    let at = |id: &str| all.iter().position(|i| *i == id).unwrap();
    assert_eq!(at("chat.bold"), at("note.replace") + 1);
    assert_eq!(at("chat.link") + 1, at("normal.alternate_view"));
    assert_eq!((at("list.filter_form") + 1, at("list.filter_form") + 2), (at("forge.star"), at("shared_lists.up")));
    assert_eq!(at("shared_lists.waiting") + 1, at("mail.reply_all"));
    assert_eq!(all.last(), Some(&"mail.menu"));
    let of_a_source = |id: &str| ["mail.", "chat.", "forge.", "shared_lists."].iter().any(|p| id.starts_with(p));
    assert_eq!(all.iter().filter(|id| of_a_source(id)).count(), keys.len());
    assert!(!crate::keys::DEFS.iter().any(|d| of_a_source(d.id)), "the table of the core has none");
}

// spec: EXT-067
#[test]
fn ext_067_an_action_registers_without_a_core_enum_and_a_clash_is_refused() {
    let mut reg = actions::builtin();
    let n = reg.len();
    let handle = actions::register(&mut reg, action_desc("mail-extra", "archive")).unwrap();
    assert_eq!(reg.len(), n + 1);
    let (key, entry) = reg.at(n).unwrap();
    assert_eq!((key.as_str(), entry.def.id, entry.def.action), ("mail-extra/archive", "mail-extra/archive", Action::Source(handle)));
    assert!(actions::register(&mut reg, action_desc("mail-extra", "archive")).is_err(), "a key twice");
    let mut taken = action_desc("shale", "other");
    taken.id = "mail.reply";
    assert!(actions::register(&mut reg, taken).is_err(), "the id of a built-in action");
    let mut core_id = action_desc("shale", "other2");
    core_id.id = "global.save";
    assert!(actions::register(&mut reg, core_id).is_err(), "the id of an action of the core");
    assert!(actions::register(&mut reg, action_desc("shale", "chat_bold")).is_err(), "the key of a built-in action");
    let mut other_id = action_desc("third", "x");
    other_id.id = "third.x";
    assert!(actions::register(&mut reg, other_id).is_err(), "an extension's id is its key");
    let mut nameless = action_desc("third", "none");
    nameless.label = "";
    assert!(actions::register(&mut reg, nameless).is_err());
    let mut bad_key = action_desc("third", "bad");
    bad_key.defaults = &["Ctrl+NoSuchKey"];
    assert!(actions::register(&mut reg, bad_key).is_err(), "a default that is no key");
    assert_eq!(reg.len(), n + 1, "a refusal changes nothing");
}

// spec: EXT-067
#[test]
fn ext_067_a_registered_action_is_bound_checked_and_polled_like_a_variant_was() {
    use eframe::egui::{Context, Event, Modifiers, RawInput};
    let mut k = Keymap::for_os(false);
    // the defaults and the rules are the ones of the table of before
    assert_eq!(k.bindings(Action::MAIL_REPLY), vec![b("R")]);
    assert_eq!(k.bindings(Action::MAIL_FLAG), vec![b("S"), b("F")]);
    assert_eq!(k.bindings(Action::CHAT_LINK), vec![b("Ctrl+K")]);
    assert!(k.check(Action::MAIL_COMPOSE, &b("R")).unwrap_err().contains("already used by “Reply”"));
    assert_eq!(k.set(Action::MAIL_REPLY, b("Ctrl+Alt+Y")), Ok(()));
    assert_eq!(k.bindings(Action::MAIL_REPLY), vec![b("Ctrl+Alt+Y")]);
    k.reset(Action::MAIL_REPLY);
    // a key of the scope reads the action
    let mut poll = |scope: Scope, key: EguiKey, modifiers: Modifiers| {
        let ctx = Context::default();
        let mut out = None;
        let event = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        let mut full = ctx.run_ui(RawInput { events: vec![event], ..Default::default() }, |ui| out = ui.input_mut(|i| k.poll(i, scope)));
        full.textures_delta.clear();
        out
    };
    assert_eq!(poll(Scope::MAIL_VIEW, EguiKey::R, Modifiers::NONE), Some(Action::MAIL_REPLY));
    assert_eq!(poll(Scope::CHAT_BOX, EguiKey::B, Modifiers::COMMAND), Some(Action::CHAT_BOLD));
    assert_eq!(poll(Scope::Global, EguiKey::R, Modifiers::NONE), None, "another scope does not read it");
}

// spec: EXT-080
#[test]
fn ext_080_an_id_of_an_extension_that_is_not_registered_survives_a_save() {
    let saved: BTreeMap<String, Vec<String>> =
        [("mail.reply".to_string(), vec!["Ctrl+Alt+Y".to_string()]), ("mail-extra/archive".to_string(), vec!["Ctrl+Alt+7".to_string(), "Ctrl+Alt+8".to_string()]), ("mail-extra/cleared".to_string(), vec![])].into();
    let mut k = Keymap::from_overrides_for(&saved, false);
    assert_eq!(k.bindings(Action::MAIL_REPLY), vec![b("Ctrl+Alt+Y")]);
    assert_eq!(k.overrides(), saved, "the ids of an extension that is not installed are written back as they were");
    // a change of another action is stored next to them
    k.set(Action::MAIL_COMPOSE, b("Ctrl+Alt+C")).unwrap();
    assert_eq!(k.overrides().len(), 4);
    assert_eq!(k.overrides().get("mail-extra/archive"), saved.get("mail-extra/archive"));
}

// spec: EXT-080
#[test]
fn ext_080_a_stored_id_that_is_no_key_and_no_action_is_dropped_as_before() {
    let saved: BTreeMap<String, Vec<String>> = [("mail.old_name".to_string(), vec!["Ctrl+Alt+Y".to_string()]), ("Not A/Key".to_string(), vec!["Ctrl+Alt+Z".to_string()])].into();
    assert!(Keymap::from_overrides_for(&saved, false).overrides().is_empty());
}
