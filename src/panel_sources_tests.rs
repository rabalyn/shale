use crate::app::RightPanel;
use crate::layout::Icon;
use crate::panel_sources::*;
use crate::registry::Key;
use crate::sidebar::Item;

// spec: EXT-066
#[test]
fn ext_066_the_calendar_panel_is_registered_and_its_icon_is_stored_as_before() {
    let keys: Vec<String> = sources().iter().map(|(k, _)| k.to_string()).collect();
    assert_eq!(keys, ["shale/calendar"]);
    assert_eq!(PanelSource::CALENDAR.key(), &Key::core("calendar").unwrap());
    assert_eq!(PanelSource::of_key(PanelSource::CALENDAR.key()), Some(PanelSource::CALENDAR));
    let item = Item::Panel(RightPanel::CALENDAR);
    assert_eq!((item.id(), item.name(), item.tip()), ("panel:calendar", "Calendar panel", "Calendar"));
    assert!(matches!(item.icon(), Icon::CalendarPanel));
    assert_eq!(Item::from_id("panel:calendar"), Some(item), "a stored layout names the panel as before");
    assert_eq!(Item::from_id("panel:shale/calendar"), None);
    assert_eq!(PanelSource::from_stored("panel:calendar"), Some(PanelSource::CALENDAR));
}

// spec: EXT-066
#[test]
fn ext_066_a_panel_registers_without_a_core_enum_and_a_clash_is_refused() {
    let mut reg = builtin();
    let desc = |addon: &str, name: &str| PanelDesc::new(Key::new(addon, name).unwrap(), Icon::Mail, "Tickets panel", "Tickets", |_, _, _| {});
    assert_eq!(desc("zammad-extra", "tickets").stored, "panel:zammad-extra/tickets", "a panel of an extension is stored by its whole key");
    register(&mut reg, desc("zammad-extra", "tickets")).unwrap();
    assert_eq!(reg.len(), 2);
    assert!(register(&mut reg, desc("zammad-extra", "tickets")).is_err(), "a key twice");
    assert!(register(&mut reg, desc("shale", "calendar")).is_err(), "the key of a built-in panel");
    let mut nameless = desc("third", "none");
    nameless.name = "";
    assert!(register(&mut reg, nameless).is_err());
}
