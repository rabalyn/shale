//! What the window does for the forge add-on besides drawing its views: the prefix of `[[` that is another add-on's (EXT-024).

use crate::app::tests::test_app;
use crate::forge::ADDON;
use crate::link_prefix::{self, Listing, Source};
use std::sync::Arc;

struct Nothing;

const SHOWN: link_prefix::Shown = link_prefix::Shown { name: "Test", icon: "test" };

impl Source for Nothing {
    fn list(&self, _typed: &str) -> Listing {
        Listing::default()
    }

    fn revision(&self) -> u64 {
        0
    }
}

// spec: FRG-216, EXT-024
#[test]
fn ext_024_a_prefix_that_is_another_add_ons_is_told_once_and_again_after_it_was_free() {
    let (mut app, _d) = test_app("forge-clash");
    let told = |app: &crate::app::ShaleApp| app.toasts.iter().filter(|(t, _)| t.contains("tqclash")).count();
    app.tell_link_clash();
    assert_eq!(told(&app), 0, "nothing is registered: nothing to tell");
    link_prefix::register("someone-else", SHOWN, "tqclash", None, Arc::new(Nothing));
    link_prefix::register(ADDON, SHOWN, "tqclash", None, Arc::new(Nothing));
    app.tell_link_clash();
    app.tell_link_clash();
    assert_eq!(told(&app), 1, "once, not in every frame");
    link_prefix::register(ADDON, SHOWN, "tqclash", Some("tqfree"), Arc::new(Nothing));
    app.tell_link_clash();
    assert_eq!(told(&app), 1, "the person chose another prefix: nothing more to tell");
    link_prefix::register(ADDON, SHOWN, "tqclash", None, Arc::new(Nothing));
    app.tell_link_clash();
    assert_eq!(told(&app), 2, "told again when it clashes again");
    link_prefix::unregister(ADDON);
    link_prefix::unregister("someone-else");
}

// spec: FRG-204
#[test]
fn frg_204_a_text_that_cannot_be_a_prefix_is_told_at_once_and_once_and_a_good_one_or_none_tells_nothing() {
    let (mut app, _d) = test_app("forge-bad-prefix");
    let told = |app: &crate::app::ShaleApp| app.toasts.iter().filter(|(t, _)| t.contains("cannot be a prefix")).count();
    for fine in [None, Some(""), Some("  "), Some("gh"), Some(" Forge1 ")] {
        app.tell_link_prefix(fine);
    }
    assert_eq!(told(&app), 0, "an empty setting is the declared prefix, and letters and digits are a prefix");
    app.tell_link_prefix(Some("a b"));
    app.tell_link_prefix(Some("a b"));
    assert_eq!(told(&app), 1, "once, not in every frame");
    app.tell_link_prefix(Some("far-too-long!"));
    assert_eq!(told(&app), 2, "another bad text is told too");
    app.tell_link_prefix(Some("ok"));
    app.tell_link_prefix(Some("a b"));
    assert_eq!(told(&app), 3, "told again when it comes back");
    assert!(crate::link_prefix::is_prefix("Forge1") && !crate::link_prefix::is_prefix("a b") && !crate::link_prefix::is_prefix("abcdefghi") && !crate::link_prefix::is_prefix(""));
}

// spec: FRG-204
#[test]
fn frg_204_the_two_settings_are_a_section_that_a_manifest_can_declare_and_the_add_on_reads_them_by_these_names() {
    // what the manifest of the add-on holds: the generic place for the settings of an add-on (EXT-089)
    let schema = serde_json::json!({
        "type": "object",
        "order": ["link_prefix", "link_label"],
        "properties": {
            "link_prefix": {"type": "string", "title": "Prefix after [[", "description": "The word that makes [[ complete forge items, for example “g” in [[g shale. Empty: the add-on's own. Letters and digits, one to eight.", "default": ""},
            "link_label": {"type": "string", "enum": ["short", "title"], "title": "Label of links", "description": "What the link text is when you pick an item after [[: short is shale#1062, title adds the title of the item.", "default": "short"}
        }
    });
    let section = crate::addon_settings::schema::section_of(ADDON, &schema).expect("a settings schema the host takes");
    let names: Vec<(&str, &str)> = section.fields.iter().map(|f| (f.name.as_str(), f.label.as_str())).collect();
    assert_eq!(names, [("link_prefix", "Prefix after [["), ("link_label", "Label of links")]);
    assert!(matches!(&section.fields[1].kind, crate::addon_settings::Kind::Choice(words) if words == &["short", "title"]));
    assert_eq!(crate::forge::completion::LabelStyle::parse(section.fields[1].default.as_str().unwrap()), crate::forge::completion::LabelStyle::Short);
}
