use crate::addon_settings::{self, Kind};
use crate::config::{text::to_toml, Config};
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
    assert_eq!(section.fields.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["enabled", "folder", "mode", "sync_minutes"], "by name: the schema's properties are a map");
    let minutes = section.fields.iter().find(|x| x.name == "sync_minutes").unwrap();
    assert_eq!((&minutes.kind, minutes.label.as_str()), (&Kind::Int { min: 1, max: 60 }, "Sync minutes"));
    assert!(f.app.settings.section("zammad").is_none() && f.app.settings.refusal("zammad").is_none(), "a shipped helper has no manifest yet: no section, and that is fine");
    // the registry the settings file is written with has it
    assert!(addon_settings::sections().contains(&Key::new("paper", "settings").unwrap()));
    // so the file is written whole for paper, described, and what it did not know stays
    let text = to_toml(&config_with(json!({ "sync_minutes": 999, "later": 1 })));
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
    assert!(!addon_settings::sections().contains(&Key::new("paper", "settings").unwrap()));
    // nothing is lost: the table is written back as it was read
    let c = config_with(json!({ "ratio": 0.5, "x": "y" }));
    let text = to_toml(&c);
    assert_eq!(Config::parse_text(&text).unwrap().0.addons, c.addons, "{text}");
    assert!(!text.contains("enabled ="), "no field is added: {text}");
}

// spec: EXT-089
#[test]
fn ext_089_an_add_on_without_a_schema_registers_nothing() {
    let f = plain("settings-none");
    assert!(f.app.settings.section("paper").is_none() && f.app.settings.refusal("paper").is_none());
    assert_eq!(addon_settings::sections().len(), 0);
}
