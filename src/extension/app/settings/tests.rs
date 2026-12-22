use crate::addon_settings::{self, Kind};
use crate::config::{text::to_toml_with, Config};
use crate::extension::app::testkit::{plain, with_settings, PAPER_SETTINGS, PAPER_SETTINGS_REFUSED};
use crate::registry::Key;
use serde_json::{json, Value};

fn config_with(table: Value) -> Config {
    let mut c = Config::default();
    c.addons.insert("paper".into(), table);
    c
}

// spec: EXT-089, EXT-048
#[test]
fn ext_089_the_add_on_state_registers_the_section_of_an_installed_add_on_from_its_manifest() {
    let f = with_settings("settings-reg", PAPER_SETTINGS);
    let section = f.app.settings.section("paper").expect("the manifest of paper has a settings_schema");
    assert_eq!(section.fields.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["enabled", "sync_minutes", "folder", "mode"], "the order of the schema");
    let minutes = section.fields.iter().find(|x| x.name == "sync_minutes").unwrap();
    assert_eq!((&minutes.kind, minutes.label.as_str()), (&Kind::Int { min: 1, max: 60 }, "Sync minutes"));
    assert!(f.app.settings.section("zammad").is_none() && f.app.settings.refusal("zammad").is_none(), "a shipped helper has no manifest yet: no section, and that is fine");
    // the registry of these sections, which the app would make the one of the settings file, has it
    let reg = f.app.settings.registry();
    assert!(reg.contains(&Key::new("paper", "settings").unwrap()));
    // so the file is written whole for paper, described, and what it did not know stays
    let text = to_toml_with(&config_with(json!({ "sync_minutes": 999, "later": 1 })), &reg);
    for line in ["[addons.paper]", "sync_minutes = 60", "enabled = true", "folder = \"INBOX\"", "mode = \"fast\"", "later = 1"] {
        assert!(text.lines().any(|l| l == line), "{line:?} is not in\n{text}");
    }
    assert!(text.contains("# Minutes between two fetches.") && text.contains("# Settings of the paper add-on."), "{text}");
}

// spec: EXT-089, EXT-048
#[test]
fn ext_089_a_schema_that_cannot_be_expressed_leaves_the_add_on_without_a_section_and_its_table_unchanged() {
    let f = with_settings("settings-refused", PAPER_SETTINGS_REFUSED);
    assert!(f.app.settings.section("paper").is_none());
    let why = f.app.settings.refusal("paper").expect("the reason is kept");
    assert!(why.contains("the property ratio has the type \"number\""), "{why}");
    assert_eq!(f.app.settings.registry().len(), 0);
    // nothing is lost: the table is written back as it was read
    let c = config_with(json!({ "ratio": 0.5, "x": "y" }));
    let text = to_toml_with(&c, &f.app.settings.registry());
    let back = Config::parse_text(&text).unwrap().0.addons;
    assert_eq!(back, c.addons, "{text}");
    assert!(back["paper"].get("enabled").is_none(), "no field is added: {text}");
}

// spec: EXT-089
#[test]
fn ext_089_an_add_on_without_a_schema_registers_nothing() {
    let f = plain("settings-none");
    assert!(f.app.settings.section("paper").is_none() && f.app.settings.refusal("paper").is_none());
}

// spec: EXT-089
#[test]
fn ext_089_loading_the_add_on_state_publishes_nothing() {
    // (tests run as threads of one process in a release build: none may change what every settings file is written with)
    let before = addon_settings::sections();
    let f = with_settings("settings-publish", PAPER_SETTINGS);
    assert!(f.app.settings.section("paper").is_some());
    assert!(std::sync::Arc::ptr_eq(&before, &addon_settings::sections()), "the published registry is the one it was");
    assert_eq!(addon_settings::sections().len(), 0);
}

// spec: EXT-232
#[test]
fn ext_232_a_schema_without_a_description_is_described_with_the_name_of_the_add_on() {
    let mut bare = serde_json::json!({"type": "object"});
    super::describe(&mut bare, "PaperBox");
    assert_eq!(bare["description"], "The settings of the PaperBox add-on.");
    let mut own = serde_json::json!({"description": "What paper does."});
    super::describe(&mut own, "PaperBox");
    assert_eq!(own["description"], "What paper does.");
}
