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
        (one(json!({ "type": "array", "default": [], "description": "d" })), "the type \"array\""),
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
