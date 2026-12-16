use super::*;
use serde_json::json;

fn one(prop: Value) -> Value {
    json!({ "type": "object", "properties": { "x": prop } })
}

// spec: EXT-089, EXT-048
#[test]
fn ext_089_each_kind_of_property_becomes_its_field() {
    let schema = json!({
        "type": "object",
        "description": "Settings of paper.",
        "properties": {
            "enabled": { "type": "boolean", "title": "Fetch documents", "description": "Whether it fetches.", "default": true },
            "minutes": { "type": "integer", "minimum": 1, "maximum": 60, "default": 15, "description": "Minutes." },
            "folder": { "type": "string", "default": "INBOX", "description": "A folder." },
            "mode": { "type": "string", "enum": ["fast", "full"], "default": "fast", "description": "How much." }
        }
    });
    let s = section_of("paper", &schema).unwrap();
    assert_eq!((s.key.to_string().as_str(), s.description.as_str()), ("paper/settings", "Settings of paper."));
    let f = |n: &str| s.fields.iter().find(|f| f.name == n).unwrap();
    assert_eq!((&f("enabled").kind, &f("enabled").default, f("enabled").label.as_str()), (&Kind::Bool, &json!(true), "Fetch documents"));
    assert_eq!((&f("minutes").kind, &f("minutes").default, f("minutes").label.as_str()), (&Kind::Int { min: 1, max: 60 }, &json!(15), "Minutes"), "no title: the name as words");
    assert_eq!(f("folder").kind, Kind::Text);
    assert_eq!(f("mode").kind, Kind::Choice(vec!["fast".into(), "full".into()]));
    assert_eq!(f("mode").description, "How much.");
    // no description of the schema: one is made
    let bare = json!({ "properties": { "x": { "type": "boolean", "default": false, "description": "d" } } });
    assert_eq!(section_of("paper", &bare).unwrap().description, "The settings of the paper add-on.");
}

// spec: EXT-089
#[test]
fn ext_089_the_order_of_a_schema_puts_the_named_properties_first_and_the_rest_by_name() {
    let p = |t: &str| json!({ "type": "boolean", "default": true, "description": t });
    let schema = |order: Value| json!({ "properties": { "a": p("a"), "b": p("b"), "c": p("c"), "d": p("d") }, "order": order });
    let names = |s: &Value| section_of("paper", s).unwrap().fields.into_iter().map(|f| f.name).collect::<Vec<_>>();
    assert_eq!(names(&schema(json!(["c", "a"]))), ["c", "a", "b", "d"]);
    assert_eq!(names(&schema(json!([]))), ["a", "b", "c", "d"]);
    assert_eq!(names(&json!({ "properties": { "b": p("b"), "a": p("a") } })), ["a", "b"], "no order: by name");
    let why = section_of("paper", &schema(json!(["c", "zz"]))).unwrap_err();
    assert!(why.contains("names zz, which is not a property"), "{why}");
    assert!(section_of("paper", &schema(json!("c"))).unwrap_err().contains("not a list of names"));
    assert!(section_of("paper", &schema(json!(["c", 3]))).unwrap_err().contains("not a list of names"));
}

// spec: EXT-089, EXT-048
#[test]
fn ext_089_a_schema_that_a_section_cannot_express_is_refused_with_the_reason() {
    let ok = json!({ "type": "boolean", "default": true, "description": "d" });
    assert!(section_of("paper", &one(ok.clone())).is_ok());
    let range = |extra: Value| {
        let mut p = json!({ "type": "integer", "default": 3, "description": "d" });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        one(p)
    };
    let cases: Vec<(Value, &str)> = vec![
        (json!("text"), "not an object"),
        (json!({ "type": "array" }), "not of the type"),
        (json!({ "type": "object" }), "no \"properties\""),
        (json!({ "type": "object", "properties": {} }), "no \"properties\""),
        (json!({ "type": "string", "properties": { "x": ok.clone() } }), "not of the type"),
        (json!({ "properties": { "x": ok.clone() }, "required": ["x"] }), "\"required\""),
        (one(json!({ "type": "number", "default": 0.5, "description": "d" })), "the type \"number\""),
        (one(json!({ "type": "array", "default": [], "description": "d" })), "no \"items\""),
        (one(json!({ "default": true, "description": "d" })), "no \"type\""),
        (one(json!({ "type": "boolean", "description": "d" })), "no \"default\""),
        (one(json!({ "type": "boolean", "default": true })), "no \"description\""),
        (one(json!({ "type": "boolean", "default": true, "description": "d", "pattern": "x" })), "\"pattern\""),
        (one(json!({ "type": "string", "default": "", "description": "d", "maxLength": 3 })), "\"maxLength\""),
        (range(json!({ "minimum": 1 })), "\"maximum\""),
        (range(json!({ "minimum": 1, "maximum": 2.5 })), "\"maximum\""),
        (range(json!({ "minimum": 5, "maximum": 1 })), "empty range"),
        (range(json!({ "minimum": 5, "maximum": 9 })), "default that does not fit"),
        (one(json!({ "type": "string", "enum": [1, 2], "default": "a", "description": "d" })), "not a word"),
        (one(json!({ "type": "string", "enum": "ab", "default": "a", "description": "d" })), "not a list"),
        (one(json!({ "type": "string", "enum": ["a"], "default": "b", "description": "d" })), "default that does not fit"),
    ];
    for (schema, why) in cases {
        let e = section_of("paper", &schema).expect_err(&schema.to_string());
        assert!(e.contains(why), "{schema}: {e:?} should say {why:?}");
    }
    assert!(section_of("Bad Id", &one(ok)).is_err(), "an id that is no key part");
}

/// A list property of the tests: rows of a folder and a switch, up to 3.
fn homes(extra: Value) -> Value {
    let mut p = json!({
        "type": "array", "description": "The homes.", "title": "Homes", "maxItems": 3, "x-unique": "home", "default": [{ "home": "Team", "level": 1, "mode": "a", "on": true }],
        "items": { "type": "object", "properties": {
            "home": { "type": "string", "format": "vault-folder", "x-disjoint": true, "default": "", "description": "The folder." },
            "on": { "type": "boolean", "default": true, "description": "Whether it counts." },
            "level": { "type": "integer", "minimum": 1, "maximum": 3, "default": 1, "description": "How deep." },
            "mode": { "type": "string", "enum": ["a", "b"], "default": "a", "description": "Which." }
        } }
    });
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    one(p)
}

fn rows_of(schema: &Value) -> Rows {
    match section_of("paper", schema).unwrap().fields.remove(0).kind {
        Kind::Rows(r) => r,
        other => panic!("{other:?}"),
    }
}

// spec: EXT-152
#[test]
fn ext_152_an_array_of_flat_objects_becomes_a_list_of_rows() {
    let rows = rows_of(&homes(json!({})));
    assert_eq!((rows.min, rows.max, rows.unique.as_deref(), rows.disjoint.as_deref()), (0, 3, Some("home"), Some("home")));
    assert_eq!(rows.items.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["home", "level", "mode", "on"]);
    assert_eq!(rows.new_row(), json!({ "home": "", "level": 1, "mode": "a", "on": true }));
    let s = section_of("paper", &homes(json!({ "minItems": 1 }))).unwrap();
    assert_eq!(s.fields[0].label, "Homes");
    // a stored list is made whole: a field missing gets its default, a number moves into its range, a stranger and a row beyond the maximum go
    let fixed = s.fields[0].fix(Some(&json!([{ "home": "A", "level": 9, "x": 1 }, 5, { "home": "B" }, { "home": "C" }, { "home": "D" }])));
    assert_eq!(fixed, json!([{ "home": "A", "level": 3, "mode": "a", "on": true }, { "home": "B", "level": 1, "mode": "a", "on": true }, { "home": "C", "level": 1, "mode": "a", "on": true }]));
    assert_eq!(s.fields[0].fix(Some(&json!([]))), s.fields[0].default, "fewer rows than the minimum: the default");
    assert_eq!(s.fields[0].fix(Some(&json!("x"))), s.fields[0].default);
}

// spec: EXT-152
#[test]
fn ext_152_an_array_schema_that_a_list_of_rows_cannot_express_is_refused_with_the_reason() {
    let item = |p: Value| json!({ "items": { "type": "object", "properties": { "home": p } } });
    let cases: Vec<(Value, &str)> = vec![
        (item(json!({ "type": "array", "default": [], "description": "d" })), "flat fields only"),
        (item(json!({ "type": "object", "default": {}, "description": "d" })), "flat fields only"),
        (item(json!({ "type": "string", "secret": true, "default": "", "description": "d" })), "no secret"),
        (json!({ "maxItems": null }), "\"maxItems\""),
        (json!({ "maxItems": 21 }), "from 1 to 20"),
        (json!({ "maxItems": 0 }), "from 1 to 20"),
        (json!({ "minItems": 4 }), "above its \"maxItems\""),
        (
            json!({ "default": [{ "home": "", "on": true, "level": 1, "mode": "a" }, { "home": "x", "on": true, "level": 1, "mode": "a" }, { "home": "y", "on": true, "level": 1, "mode": "a" }, { "home": "z", "on": true, "level": 1, "mode": "a" }] }),
            "default that does not fit",
        ),
        (json!({ "default": [{ "home": "Team", "level": 7 }] }), "default that does not fit"),
        (json!({ "default": "Team" }), "default that does not fit"),
        (json!({ "uniqueItems": true }), "\"uniqueItems\""),
        (json!({ "x-unique": "nothing" }), "x-unique"),
        (json!({ "items": { "type": "array" } }), "plain objects"),
        (json!({ "items": { "type": "object", "properties": {} } }), "without \"properties\""),
        (item(json!({ "type": "string", "format": "email", "default": "", "description": "d" })), "vault-folder"),
        (item(json!({ "type": "boolean", "format": "vault-folder", "default": true, "description": "d" })), "vault-folder"),
        (item(json!({ "type": "string", "x-disjoint": true, "default": "", "description": "d" })), "x-disjoint"),
        (item(json!({ "type": "string", "pattern": "x", "default": "", "description": "d" })), "\"pattern\""),
    ];
    for (patch, why) in cases {
        let mut schema = homes(json!({}));
        let prop = schema["properties"]["x"].as_object_mut().unwrap();
        for (k, v) in patch.as_object().unwrap() {
            if v.is_null() {
                prop.remove(k);
            } else {
                prop.insert(k.clone(), v.clone());
            }
        }
        let e = section_of("paper", &schema).expect_err(&schema.to_string());
        assert!(e.contains(why), "{e} should say {why}");
    }
}

// spec: EXT-152
#[test]
fn ext_152_x_unique_and_x_disjoint_refuse_duplicates_nested_and_equal_folders_and_allow_siblings() {
    let rows = rows_of(&homes(json!({})));
    let list = |homes: &[&str]| homes.iter().map(|h| json!({ "home": h, "on": true })).collect::<Vec<_>>();
    let said = |homes: &[&str]| rows.problems(&list(homes));
    assert!(said(&["Team", "Teams", "Other/Team"]).is_empty(), "siblings with a common beginning are fine");
    assert!(said(&[]).is_empty() && said(&[""]).is_empty(), "one empty row is the whole vault, alone");
    let same = said(&["Team", "Team"]);
    assert_eq!(same.len(), 1);
    assert!(same[0].0 == 1 && same[0].1.contains("Row 2 has the same home as row 1"), "{same:?}");
    assert!(said(&["Team", "Team/Infra"])[0].1.contains("Row 2 and row 1"), "both rows are named");
    assert_eq!(said(&["Team/Infra", "Team"]).len(), 1, "the other order too");
    assert_eq!(said(&["Team", "Team/"]).len(), 1, "a trailing slash");
    assert_eq!(said(&["Team", "team"]).len(), 1, "case");
    assert_eq!(said(&["Team", "Team\\Infra"]).len(), 1, "the other separator");
    assert_eq!(said(&["Team", ""]).len(), 1, "an empty folder is the whole vault and overlaps every other row");
    // x-unique alone: the same value of the key is named by its label
    let mut plain = rows;
    plain.disjoint = None;
    let dup = plain.problems(&list(&["A", "B", "A"]));
    assert_eq!(dup.len(), 1);
    assert_eq!(dup[0].0, 2);
    assert!(dup[0].1.contains("Row 3 has the same home as row 1"), "{dup:?}");
    plain.unique = None;
    assert!(plain.problems(&list(&["A", "A"])).is_empty());
}

// spec: EXT-152
#[test]
fn ext_152_the_list_is_an_array_of_tables_in_the_settings_file() {
    use crate::registry::Registry;
    let s = section_of("paper", &homes(json!({}))).unwrap();
    let mut reg = Registry::new();
    crate::addon_settings::register(&mut reg, s).unwrap();
    let mut addons = serde_json::Map::new();
    addons.insert("paper".into(), json!({ "x": [{ "home": "Team/A", "on": false, "level": 2, "mode": "b" }, { "home": "Team/B" }] }));
    crate::addon_settings::normalize(&reg, &mut addons);
    let toml = toml::to_string(&json!({ "addons": addons })).unwrap();
    assert!(toml.contains("[[addons.paper.x]]"), "{toml}");
    let back: Value = toml::from_str::<toml::Value>(&toml).map(|v| serde_json::to_value(v).unwrap()).unwrap();
    assert_eq!(back["addons"]["paper"]["x"], json!([{ "home": "Team/A", "level": 2, "mode": "b", "on": false }, { "home": "Team/B", "level": 1, "mode": "a", "on": true }]));
}
