use crate::app::tests::test_app;
use crate::app::Modal;
use crate::calendar::dialog::CalendarDialog;
use crate::modal_sources::*;
use crate::registry::Key;
use eframe::egui;

// spec: EXT-066
#[test]
fn ext_066_the_dialogs_are_registered_from_inside_the_binary_under_core_keys() {
    let keys: Vec<String> = sources().iter().map(|(k, _)| k.to_string()).collect();
    assert_eq!(keys, ["shale/calendars", "shale/event", "shale/mail_accounts", "shale/social"]);
    for (s, name) in [(ModalSource::CALENDARS, "calendars"), (ModalSource::EVENT, "event"), (ModalSource::MAIL_ACCOUNTS, "mail_accounts"), (ModalSource::SOCIAL, "social")] {
        assert_eq!(s.key(), &Key::core(name).unwrap());
        assert_eq!(ModalSource::of_key(s.key()), Some(s));
    }
    let secret: Vec<&str> = sources().iter().filter(|(_, d)| d.secret_input).map(|(k, _)| k.name()).collect();
    assert_eq!(secret, ["calendars", "mail_accounts"], "the dialogs with a password field");
}

// spec: EXT-066
#[test]
fn ext_066_a_dialog_of_a_source_holds_a_state_of_the_type_its_entry_says() {
    let social = Modal::social(Default::default());
    assert!(social.is_social() && social.as_social().is_some() && !social.is_mail_accounts() && social.as_calendars().is_none() && !social.is_secret_input());
    let calendars = Modal::calendars(CalendarDialog::new(vec![], false));
    assert!(calendars.is_calendars() && calendars.as_calendars().is_some() && calendars.as_event().is_none() && calendars.is_secret_input());
    assert!(!Modal::DataUsage.is_social() && !Modal::DataUsage.is_secret_input() && Modal::DataUsage.as_social().is_none());
}

// spec: EXT-066
#[test]
fn ext_066_a_dialog_registers_without_a_core_enum_and_a_clash_is_refused() {
    let mut reg = builtin::registry();
    let desc = |addon: &str, name: &str| ModalDesc { key: Key::new(addon, name).unwrap(), draw: |_, _, _| true, secret_input: false, held: |_| crate::app::dialog_text::DialogText::Nothing };
    register(&mut reg, desc("zammad-extra", "accounts")).unwrap();
    assert_eq!(reg.len(), 5);
    assert!(register(&mut reg, desc("zammad-extra", "accounts")).is_err(), "a key twice");
    assert!(register(&mut reg, desc("shale", "event")).is_err(), "the key of a built-in dialog");
}

// spec: EXT-066
#[test]
fn ext_066_a_state_of_the_wrong_type_leaves_the_dialog_open_and_draws_nothing() {
    let (mut app, _d) = test_app("ext066-modal");
    let ctx = egui::Context::default();
    let mut odd = SourceModal { source: ModalSource::SOCIAL, state: Box::new(5_u8) };
    assert!(app.source_modal(&ctx, &mut odd));
}
