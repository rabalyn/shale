use crate::app::View;
use crate::layout::Icon;
use crate::registry::Key;
use crate::sidebar::Item;
use crate::sidebar_sources::*;

fn desc(addon: &str, name: &'static str, after: &'static str) -> SidebarSourceDesc {
    SidebarSourceDesc { key: Key::new(addon, name).unwrap(), icon: Icon::Mail, name, tip: "a source", movable: true, hidden_by_default: false, after, view: || View::mail(), shows: |v| *v == View::mail(), pane: Some(Pane::Mail) }
}

// spec: EXT-047
#[test]
fn ext_047_the_four_sources_are_registered_from_inside_the_binary_under_core_keys() {
    let keys: Vec<String> = sources().iter().map(|(k, _)| k.to_string()).collect();
    assert_eq!(keys, ["shale/calendar", "shale/mail", "shale/social", "shale/chat", "shale/forge"]);
    for (s, key) in [(SidebarSource::CALENDAR, "calendar"), (SidebarSource::MAIL, "mail"), (SidebarSource::SOCIAL, "social"), (SidebarSource::CHAT, "chat"), (SidebarSource::FORGE, "forge")] {
        assert_eq!(s.key(), &Key::core(key).unwrap());
        assert_eq!(s.id(), key, "a built-in source is stored by its bare name, as before the registry");
        assert_eq!(SidebarSource::from_id(key), Some(s));
    }
    assert_eq!(SidebarSource::from_id("shale/mail"), Some(SidebarSource::MAIL));
    assert_eq!(SidebarSource::from_id("nothing"), None);
    assert_eq!(SidebarSource::from_id("other/mail"), None);
}

// spec: FRG-301
#[test]
fn frg_301_the_forges_icon_is_a_source_of_the_ribbon_alone_that_waits_hidden_until_the_add_on_is_in_use() {
    let d = SidebarSource::FORGE.descriptor();
    assert_eq!((d.key.to_string().as_str(), d.name, d.pane, d.movable, d.hidden_by_default, d.after), ("shale/forge", "Forges", None, false, true, "chat"));
    assert_eq!(SidebarSource::FORGE.id(), "forge");
    assert_ne!(d.icon, SidebarSource::CHAT.descriptor().icon, "its own glyph");
}

// spec: EXT-047
#[test]
fn ext_047_a_click_opens_the_view_of_the_source_and_that_view_marks_its_icon() {
    assert_eq!(SidebarSource::SOCIAL.view(), View::social(None));
    assert_eq!(SidebarSource::CHAT.view(), View::chat(None));
    assert_eq!(SidebarSource::FORGE.view(), View::forge(None));
    assert!(SidebarSource::FORGE.shows(Some(&View::forge(None))) && !SidebarSource::FORGE.shows(Some(&View::chat(None))));
    assert!(SidebarSource::FORGE.descriptor().hidden_by_default, "the Forges icon waits for the add-on (FRG-301)");
    assert!(SidebarSource::SOCIAL.shows(Some(&View::social(None))));
    assert!(!SidebarSource::SOCIAL.shows(Some(&View::mail())) && !SidebarSource::MAIL.shows(None));
    assert!(SidebarSource::CHAT.descriptor().hidden_by_default && !SidebarSource::MAIL.descriptor().hidden_by_default);
}

// spec: EXT-047
#[test]
fn ext_047_a_source_registers_without_a_core_enum_and_a_clash_is_refused() {
    let mut reg = builtin();
    register(&mut reg, desc("zammad-extra", "tickets", "mail")).unwrap();
    assert_eq!(reg.len(), 6);
    assert!(register(&mut reg, desc("zammad-extra", "tickets", "mail")).is_err(), "a key twice");
    let mut taken = desc("third", "mail2", "mail");
    taken.name = "Mail";
    assert!(register(&mut reg, taken).unwrap_err().to_string().contains("has the name of shale/mail"));
    let mut nameless = desc("third", "none", "mail");
    nameless.name = "";
    assert!(register(&mut reg, nameless).is_err());
}

// spec: EXT-047
#[test]
fn ext_047_a_registered_source_has_its_place_in_the_default_ribbon() {
    let mut reg = builtin();
    register(&mut reg, desc("zammad-extra", "tickets", "mail")).unwrap();
    register(&mut reg, desc("zammad-extra", "lost", "no-such-item")).unwrap();
    let ids = crate::sidebar::default_order(&reg);
    let at = |id: &str| ids.iter().position(|i| i == id).unwrap_or_else(|| panic!("{id} is in the default order"));
    assert_eq!(at("zammad-extra/tickets"), at("mail") + 1);
    assert!(at("zammad-extra/lost") < at("panel:backlinks") && at("zammad-extra/lost") > at("new-note"), "an unknown anchor: after the last ribbon item");
    // the built-in order is the one from before the registry
    let builtin_ids = crate::sidebar::default_order(&builtin());
    assert_eq!(builtin_ids[..13], ["files", "search", "tags", "switcher", "graph", "calendar", "mail", "tasks", "boards", "social", "chat", "forge", "keymap"]);
}

// spec: EXT-047
#[test]
fn ext_047_the_ids_the_settings_file_stored_before_the_registry_still_load() {
    for (id, item) in [("calendar", Item::CALENDAR), ("mail", Item::MAIL), ("social", Item::SOCIAL), ("chat", Item::CHAT), ("forge", Item::FORGE)] {
        assert_eq!(Item::from_id(id), Some(item));
        assert_eq!(item.id(), id);
    }
    assert_eq!(Item::from_id("shale/mail"), Some(Item::MAIL), "the whole key reads too");
    assert_eq!(Item::from_id("panel:calendar"), Some(Item::Panel(crate::app::RightPanel::CALENDAR)));
}
