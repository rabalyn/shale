use super::*;
use serde_json::json;

pub(crate) fn field(name: &str, kind: Kind, default: Value) -> Field {
    Field { name: name.into(), label: String::new(), kind, default, description: format!("The {name} of the extension.") }
}

/// The section of an extension `mail-extra` with one field of each kind.
pub(crate) fn mail_extra() -> Section {
    Section::new(
        "mail-extra",
        "Settings of the mail-extra extension.",
        vec![
            field("enabled", Kind::Bool, json!(true)),
            field("sync_minutes", Kind::Int { min: 1, max: 60 }, json!(15)),
            field("folder", Kind::Text, json!("INBOX")),
            field("mode", Kind::Choice(vec!["fast".into(), "full".into()]), json!("fast")),
        ],
    )
    .unwrap()
}

pub(crate) fn registry() -> Registry<Section> {
    let mut reg = Registry::new();
    register(&mut reg, mail_extra()).unwrap();
    reg
}

fn path(p: &str) -> Vec<String> {
    p.split('.').map(String::from).collect()
}

// spec: EXT-048
#[test]
fn ext_048_a_field_keeps_a_value_that_fits_and_falls_back_to_its_default_for_one_that_does_not() {
    let s = mail_extra();
    let f = |n: &str| s.fields.iter().find(|f| f.name == n).unwrap();
    assert_eq!(f("enabled").fix(Some(&json!(false))), json!(false));
    assert_eq!(f("enabled").fix(Some(&json!("yes"))), json!(true), "the wrong kind is the default");
    assert_eq!(f("enabled").fix(None), json!(true));
    assert_eq!(f("sync_minutes").fix(Some(&json!(30))), json!(30));
    assert_eq!((f("sync_minutes").fix(Some(&json!(0))), f("sync_minutes").fix(Some(&json!(500)))), (json!(1), json!(60)), "moved into the range");
    assert_eq!(f("sync_minutes").fix(Some(&json!(2.5))), json!(15));
    assert_eq!(f("folder").fix(Some(&json!("Archive"))), json!("Archive"));
    assert_eq!(f("folder").fix(Some(&json!(3))), json!("INBOX"));
    assert_eq!(f("mode").fix(Some(&json!("full"))), json!("full"));
    assert_eq!(f("mode").fix(Some(&json!("turbo"))), json!("fast"), "a word that is not offered");
}

// spec: EXT-048
#[test]
fn ext_048_a_section_registers_without_a_core_field_and_a_bad_one_is_refused() {
    let mut reg = registry();
    assert_eq!(reg.iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>(), ["mail-extra/settings"]);
    assert!(register(&mut reg, mail_extra()).is_err(), "one section for an addon");
    let other = Section::new("zammad", "Zammad.", vec![field("url", Kind::Text, json!(""))]).unwrap();
    assert_eq!(register(&mut reg, other), Ok(()));
    assert_eq!(reg.len(), 2);
    let bad = [
        Section::new("Bad", "x", vec![field("a", Kind::Bool, json!(true))]),
        Section::new("ok", "", vec![field("a", Kind::Bool, json!(true))]),
        Section::new("ok", "x", vec![]),
        Section::new("ok", "x", vec![field("A b", Kind::Bool, json!(true))]),
        Section::new("ok", "x", vec![field("a", Kind::Bool, json!(true)), field("a", Kind::Bool, json!(false))]),
        Section::new("ok", "x", vec![field("a", Kind::Int { min: 5, max: 1 }, json!(3))]),
        Section::new("ok", "x", vec![field("a", Kind::Choice(vec![]), json!("x"))]),
        Section::new("ok", "x", vec![field("a", Kind::Bool, json!("no"))]),
        Section::new("ok", "x", vec![field("a", Kind::Int { min: 1, max: 5 }, json!(9))]),
        Section::new("ok", "x", vec![Field { description: String::new(), ..field("a", Kind::Bool, json!(true)) }]),
    ];
    for (i, b) in bad.iter().enumerate() {
        assert!(b.is_err(), "case {i}");
    }
}

// spec: EXT-048
#[test]
fn ext_048_normalizing_fills_the_registered_sections_and_leaves_everything_else_alone() {
    let reg = registry();
    let mut addons = match json!({
        "mail-extra": { "sync_minutes": 999, "mode": "turbo", "added_later": [1, 2] },
        "gone": { "x": { "y": 1 } },
        "odd": 5
    }) {
        Value::Object(m) => m,
        _ => unreachable!(),
    };
    normalize(&reg, &mut addons);
    assert_eq!(
        Value::Object(addons.clone()),
        json!({
            "mail-extra": { "enabled": true, "sync_minutes": 60, "folder": "INBOX", "mode": "fast", "added_later": [1, 2] },
            "gone": { "x": { "y": 1 } },
            "odd": 5
        }),
        "a field of a newer version, an extension that is not installed and a value that is no table stay as they are"
    );
    // a table that is not one is the defaults of the section
    let mut addons = match json!({ "mail-extra": "oops" }) {
        Value::Object(m) => m,
        _ => unreachable!(),
    };
    normalize(&reg, &mut addons);
    assert_eq!(addons["mail-extra"]["sync_minutes"], json!(15));
    // no sections registered: nothing is added
    let mut none = Map::new();
    normalize(&Registry::new(), &mut none);
    assert!(none.is_empty());
}

// spec: EXT-048
#[test]
fn ext_048_the_file_describes_the_registered_sections_and_nothing_else() {
    let reg = registry();
    assert!(describe(&reg, &path("addons")).unwrap().contains("[addons.<id>]"));
    assert_eq!(describe(&reg, &path("addons.mail-extra")), Some("Settings of the mail-extra extension."));
    assert_eq!(describe(&reg, &path("addons.mail-extra.folder")), Some("The folder of the extension."));
    assert_eq!(describe(&reg, &path("addons.gone")), None);
    assert_eq!(describe(&reg, &path("addons.mail-extra.unknown")), None);
    assert_eq!(describe(&reg, &path("fonts")), None);
    assert_eq!((rank(&reg, &path("addons.mail-extra")), rank(&reg, &path("addons.mail-extra.mode")), rank(&reg, &path("addons.gone"))), (Some(0), Some(3), None));
    assert_eq!(sections().len(), 0, "Shale registers no section of its own");
}

// spec: EXT-087
#[test]
fn ext_087_an_add_on_is_shown_by_the_name_of_its_manifest_else_by_its_id_as_written() {
    assert_eq!(addon_name(Some("Alpha Wiki"), "alpha"), "Alpha Wiki");
    assert_eq!(addon_name(Some("  Beta "), "beta"), "Beta");
    assert_eq!(addon_name(None, "git-sync"), "git-sync");
    assert_eq!(addon_name(Some("   "), "paper"), "paper");
}

// spec: EXT-232
#[test]
fn ext_232_a_title_writes_the_add_on_as_its_manifest_does() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates");
    let mut read = 0;
    for dir in std::fs::read_dir(crates).unwrap().flatten().filter(|d| d.file_name().to_string_lossy().starts_with("shale-addon-")) {
        let Ok(text) = std::fs::read_to_string(dir.path().join("manifest.toml")) else { continue };
        let value = |key: &str| text.lines().take_while(|l| !l.starts_with('[')).find_map(|l| l.strip_prefix(key)?.trim_start().strip_prefix('=').map(|v| v.trim().trim_matches('"').to_string()));
        let (id, name) = (value("id").unwrap(), value("name").unwrap());
        assert_eq!(super::title_of(&id), name, "{id}");
        read += 1;
    }
    assert!(read > 5, "the manifests were found");
}
