//! Tests of the types, the device rules and the format.

use super::*;

pub(super) fn id(n: u8) -> DetailsId {
    DetailsId::new([n; 16])
}

pub(super) fn at(field: &str) -> At {
    At { port: None, field: FieldId::parse(field).unwrap() }
}

fn port(key: &str, field: &str) -> At {
    At { port: Some(PortRef::Shape(PortKey::parse(key).unwrap())), field: FieldId::parse(field).unwrap() }
}

pub(super) fn text(t: &str) -> Option<Value> {
    Some(Value::Text(t.to_string()))
}

fn list(items: &[&str]) -> Option<Value> {
    Some(Value::List(items.iter().map(|t| Item::Text(t.to_string())).collect()))
}

pub(super) fn change(at: At, old: Option<Value>, new: Option<Value>) -> Change {
    Change { at, old, new }
}

pub(super) fn device(toml: &str) -> Device {
    Device::from_bytes(toml.as_bytes()).unwrap()
}

/// The value as a text for assertions.
pub(super) fn got(d: &Device, at: &At) -> String {
    match d.get(at) {
        None => String::new(),
        Some(Value::Text(t)) => t,
        Some(Value::List(items)) => items.iter().map(|i| if let Item::Text(t) = i { t.as_str() } else { "?" }).collect::<Vec<_>>().join(","),
        Some(Value::Ref { .. }) => "?".to_string(),
    }
}

fn written(d: &Device) -> String {
    String::from_utf8(d.to_bytes().unwrap()).unwrap()
}

// spec: SHAPE-081
#[test]
fn shape_081_an_id_is_32_lower_case_hex_digits() {
    let made = DetailsId::new([0x0a; 16]);
    assert_eq!(made.as_hex(), "0a".repeat(16));
    assert_eq!(DetailsId::parse(&made.as_hex()), Some(made));
    for bad in ["", "0a", &"0A".repeat(16), &"0g".repeat(16), &format!("{}0", "0a".repeat(16)), &format!("+{}", "0".repeat(31))] {
        assert_eq!(DetailsId::parse(bad), None, "{bad}");
    }
}

// spec: SHAPE-065, SHAPE-084
#[test]
fn shape_065_an_object_address_is_a_web_address_without_a_user() {
    let good = "https://inventory.example/dcim/devices/17/";
    assert_eq!(ObjectUrl::parse(good).map(|u| u.as_str().to_string()), Some(good.to_string()));
    assert!(ObjectUrl::parse("http://inventory.example").is_some());
    let long = format!("https://a.example/{}", "x".repeat(MAX_TEXT));
    for bad in ["", "ftp://a.example/", "javascript:alert(1)", "https://", "https:///path", "https://user@a.example/", "https://a.example/a b", "https://a.example/\u{202e}", &long] {
        assert!(ObjectUrl::parse(bad).is_none(), "{bad}");
    }
}

// spec: EXT-541, EXT-542
#[test]
fn ext_541_field_and_port_names_are_open_but_well_formed() {
    for good in ["name", "primary_address4", "something_new", "custom:owner-group", "custom:A_1"] {
        assert_eq!(FieldId::parse(good).map(|f| f.as_str().to_string()), Some(good.to_string()), "{good}");
    }
    let long = "a".repeat(101);
    for bad in ["", "Name", "1a", "a-b", "custom:", "custom:a b", "custom:a/b", "other:x", &long] {
        assert!(FieldId::parse(bad).is_none(), "{bad}");
    }
    assert_eq!(FieldId::parse("custom:x").unwrap().custom(), Some("x"));
    assert_eq!(FieldId::parse("name").unwrap().custom(), None);
    assert!(PortRef::object("Ab-1_").is_some() && PortRef::object(&"a".repeat(65)).is_none() && PortRef::object("a b").is_none() && PortRef::object("").is_none());
    assert_eq!(PortKey::parse("in2/hdmi-1"), Some(PortKey { slot: Some("in2".to_string()), port: "hdmi-1".to_string() }));
    assert!(PortKey::parse("HDMI").is_none() && PortKey::parse("a/b/c").is_none() && PortKey::parse("/a").is_none());
}

// spec: EXT-541
#[test]
fn ext_541_values_are_compared_by_their_sort() {
    let tags = |t: &[&str]| list(t).unwrap();
    assert!(same(Sort::Tags, &tags(&["a", "b"]), &tags(&["b", "a"])));
    assert!(same(Sort::Vlans, &tags(&["1", "2"]), &tags(&["2", "1"])));
    assert!(same(Sort::Addresses, &tags(&["1", "2"]), &tags(&["2", "1"])));
    assert!(!same(Sort::Choices, &tags(&["a", "b"]), &tags(&["b", "a"])));
    assert!(!same(Sort::Tags, &tags(&["a", "a"]), &tags(&["a"])));
    let one = |kind: &str, id: &str, label: &str| Value::Ref { kind: kind.into(), id: id.into(), label: label.into() };
    assert!(same(Sort::Reference, &one("site", "1", "Old name"), &one("site", "1", "New name")));
    assert!(!same(Sort::Reference, &one("site", "1", "x"), &one("site", "2", "x")));
    assert!(!same(Sort::Reference, &one("site", "1", "x"), &one("rack", "1", "x")));
    let item = |id: &str, label: &str| Value::List(vec![Item::Ref { kind: "tag".into(), id: id.into(), label: label.into() }]);
    assert!(same(Sort::Tags, &item("1", "a"), &item("1", "b")) && !same(Sort::Tags, &item("1", "a"), &item("2", "a")));
    assert!(!same(Sort::Text, &Value::Text("1".into()), &one("site", "1", "1")));
    // the label is kept to be shown
    let Value::Ref { label, .. } = one("site", "1", "Hall") else { panic!() };
    let Value::List(items) = item("1", "av") else { panic!() };
    let Item::Ref { label: of_item, .. } = &items[0] else { panic!() };
    assert_eq!((label.as_str(), of_item.as_str()), ("Hall", "av"));
    assert!(same_opt(Sort::Text, None, None) && !same_opt(Sort::Text, None, text("").as_ref()));
}

const FULL: &str = r#"format = 1
name = "Switcher \"1\""
status = "active"
site = "Main house"
serial = "A1"
tags = [
  "av",
  "core",
]
note = "line one\nline two"
moved_to = "https://inventory.example/dcim/devices/17/"
[own]
warranty = "2028-05-01"
[ports."in2/hdmi-1"]
label = "Laptop"
addresses = [
  "192.168.10.21/24",
]
mode = "tagged"
"#;

// spec: SHAPE-084, SHAPE-085
#[test]
fn shape_085_the_file_is_written_in_one_order_and_reads_back_the_same() {
    let d = device(FULL);
    assert_eq!(written(&d), FULL);
    assert_eq!(got(&d, &at("name")), "Switcher \"1\"");
    assert_eq!(got(&d, &at("note")), "line one\nline two");
    assert_eq!(got(&d, &at("tags")), "av,core");
    assert_eq!(got(&d, &at("custom:warranty")), "2028-05-01");
    assert_eq!(got(&d, &port("in2/hdmi-1", "addresses")), "192.168.10.21/24");
    assert_eq!(d.ports(), vec![PortKey::parse("in2/hdmi-1").unwrap()]);
    assert_eq!(d.moved_to().map(|u| u.as_str().to_string()), Some("https://inventory.example/dcim/devices/17/".to_string()));
    let mut made = Device::empty();
    assert!(made.apply(&[change(at("role"), None, text("switch")), change(at("name"), None, text("A"))]).unwrap());
    assert_eq!(written(&made), "format = 1\nname = \"A\"\nrole = \"switch\"\n");
}

// spec: SHAPE-084
#[test]
fn shape_084_keys_and_types_shale_does_not_know_stay() {
    let source = "color = \"red\"\nname = \"A\"\nweight = 1.5\nwhen = 2026-01-02T03:04:05Z\nbig = 1e30\nhuge = -inf\nnested = [[1, 2], [{ a = true }]]\n\"odd key\" = \"\\u0001\"\n\n[[extra_list]]\nx = 1\n\n[own]\nempty = \"\"\n\n[ports]\nstray = 3\n\n[ports.\"BAD KEY\"]\nlabel = \"x\"\n\n[ports.p]\nlabel = \"y\"\nextra = { deep = { deeper = [] } }\n\n[zz]\nk = 1\n\n[aa]\n";
    let d = device(source);
    let out = written(&d);
    let table = |s: &str| {
        let mut t: toml::Table = toml::from_str(s).unwrap();
        t.insert("format".to_string(), toml::Value::Integer(1));
        t
    };
    assert_eq!(table(&out), table(source), "{out}");
    assert_eq!(written(&device(&out)), out, "writing is stable");
    assert_eq!(d.ports(), vec![PortKey::parse("p").unwrap()]);
}

// spec: SHAPE-084
#[test]
fn shape_084_a_broken_or_newer_file_says_why() {
    let why = |b: &[u8]| Device::from_bytes(b).map(|_| ()).unwrap_err();
    assert_eq!(why(&vec![b'#'; MAX_FILE_BYTES + 1]), Broken::TooBig);
    assert_eq!(why(&[0xff, 0xfe]), Broken::NotText);
    assert_eq!(why(b"name = \"a\"\nname = \n"), Broken::Syntax { line: 2 });
    assert_eq!(why(b"format = 2\n"), Broken::Newer { format: 2 });
    assert_eq!(why(b"name = \"a\"\nformat = \"one\"\n"), Broken::Syntax { line: 2 });
    assert_eq!(why(b"format = 0\n"), Broken::Syntax { line: 1 });
    assert!(Device::from_bytes(b"name = \"a\"\n").is_ok(), "a file without a format counts as this one");
}

// spec: SHAPE-084
#[test]
fn shape_084_hand_written_values_read_as_text_and_hidden_characters_are_not_shown() {
    let d = device("position = 12\nserial = true\nname = \"a\\u202eb\\nc\"\nnote = \"a\\u0007\\nb\"\ntags = [1, \"x\"]\nrole = { a = 1 }\nrack = \"\"\n");
    assert_eq!(got(&d, &at("position")), "12");
    assert_eq!(got(&d, &at("serial")), "true");
    assert_eq!(got(&d, &at("name")), "ab c");
    assert_eq!(got(&d, &at("note")), "a\nb");
    assert_eq!(got(&d, &at("tags")), "1,x");
    assert!(d.get(&at("role")).is_none() && d.get(&at("rack")).is_none() && d.get(&at("something_new")).is_none());
    assert!(written(&d).contains("a\u{202e}b"), "the file keeps its own characters");
}

// spec: SHAPE-084
#[test]
fn shape_084_a_change_is_made_only_over_the_value_that_was_read() {
    let mut d = device("name = \"A\"\nrole = \"r\"\ntags = [\"a\", \"b\"]\n");
    let before = written(&d);
    let two = [change(at("role"), text("r"), text("s")), change(at("name"), text("Z"), text("B"))];
    let Err(Refusal::Changed(conflicts)) = d.apply(&two) else { panic!("a conflict") };
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].change.at, at("name"));
    assert!(same_opt(Sort::Text, conflicts[0].now.as_ref(), text("A").as_ref()));
    assert_eq!(written(&d), before, "all or none");
    assert!(!d.apply(&[change(at("name"), text("Z"), text("A")), change(at("tags"), None, list(&["b", "a"])), change(at("serial"), text("x"), None)]).unwrap(), "what is wanted is there");
    assert_eq!(written(&d), before);
    assert!(d.apply(&[change(at("name"), text("A"), None), change(at("note"), text(""), text("n\n\tm"))]).unwrap());
    assert!(d.get(&at("name")).is_none() && got(&d, &at("note")) == "n\n\tm");
    assert!(d.apply(&[change(port("p", "label"), None, text("x")), change(at("custom:k"), None, list(&["v"]))]).unwrap());
    assert!(d.apply(&[change(port("p", "label"), text("x"), None), change(at("custom:k"), list(&["v"]), list(&[]))]).unwrap());
    assert!(!written(&d).contains("[ports") && !written(&d).contains("[own]"), "an emptied table goes");
}

// spec: SHAPE-084, EXT-541
#[test]
fn shape_084_what_the_file_has_no_place_for_is_refused() {
    let mut d = device("role = { a = 1 }\nown = 3\nports = { p = 4 }\n");
    let before = written(&d);
    let object = At { port: PortRef::object("7"), field: FieldId::parse("label").unwrap() };
    let reference = Some(Value::Ref { kind: "site".into(), id: "1".into(), label: "x".into() });
    let ref_list = Some(Value::List(vec![Item::Ref { kind: "tag".into(), id: "1".into(), label: "x".into() }]));
    let bad = [
        change(object, None, text("x")),
        change(at("something_new"), None, text("x")),
        change(port("q", "name"), None, text("x")),
        change(at("name"), None, list(&["a"])),
        change(at("tags"), None, text("a")),
        change(at("tags"), None, ref_list),
        change(at("site"), None, reference),
        change(at("moved_to"), None, text("not an address")),
        change(at("role"), None, text("x")),
        change(at("custom:k"), None, text("x")),
        change(port("p", "label"), None, text("x")),
    ];
    for c in bad {
        let place = c.at.clone();
        assert!(matches!(d.apply(&[c]), Err(Refusal::BadField(a)) if a == place), "{place:?}");
    }
    for (field, value) in [("name", "a\nb"), ("name", "a\u{202e}"), ("note", "a\u{0}")] {
        assert!(matches!(d.apply(&[change(at(field), None, text(value))]), Err(Refusal::NotPlain(a)) if a == at(field)), "{value:?}");
    }
    assert!(matches!(d.apply(&[change(at("tags"), None, list(&["a\nb"]))]), Err(Refusal::NotPlain(_))));
    assert_eq!(written(&d), before);
}

// spec: SHAPE-084
#[test]
fn shape_084_values_over_their_limits_are_refused() {
    let mut d = Device::empty();
    let long = |n: usize| "x".repeat(n);
    assert!(matches!(d.apply(&[change(at("name"), None, text(&long(MAX_TEXT + 1)))]), Err(Refusal::TooBig)));
    assert!(d.apply(&[change(at("note"), None, text(&long(MAX_LONG_TEXT)))]).unwrap());
    assert!(matches!(d.apply(&[change(at("description"), None, text(&long(MAX_LONG_TEXT + 1)))]), Err(Refusal::TooBig)));
    let many = Some(Value::List((0..=MAX_LIST).map(|n| Item::Text(n.to_string())).collect()));
    assert!(matches!(d.apply(&[change(at("tags"), None, many)]), Err(Refusal::TooBig)));
    let ports: String = (0..MAX_PORTS).map(|n| format!("[ports.p{n}]\nlabel = \"x\"\n")).collect();
    let mut full = device(&ports);
    assert!(matches!(full.apply(&[change(port("more", "label"), None, text("x"))]), Err(Refusal::TooBig)));
    assert!(full.apply(&[change(port("p0", "description"), None, text("y"))]).unwrap());
    let own: String = (0..MAX_OWN_FIELDS).map(|n| format!("f{n} = \"x\"\n")).collect();
    let mut full = device(&format!("[own]\n{own}"));
    assert!(matches!(full.apply(&[change(at("custom:more"), None, text("x"))]), Err(Refusal::TooBig)));
    assert!(full.apply(&[change(at("custom:f0"), text("x"), text("y"))]).unwrap());
    let big = long(MAX_LONG_TEXT);
    let mut d = Device::empty();
    let five: Vec<Change> = (0..5).map(|n| change(at(&format!("custom:f{n}")), None, text(&big))).collect();
    assert!(d.apply(&five).unwrap());
    assert!(matches!(d.to_bytes(), Err(Refusal::TooBig)), "a file over the limit is never written");
}

fn own(id: &str, unique: bool) -> OwnField {
    OwnField { id: id.to_string(), label: id.to_uppercase(), sort: Sort::Choice, choices: vec!["a".to_string()], unique }
}

// spec: SHAPE-089
#[test]
fn shape_089_a_copy_keeps_what_two_devices_can_share() {
    let d = device("name = \"N\"\nstatus = \"active\"\nrole = \"r\"\nsite = \"s\"\nbuilding = \"b\"\nfloor = \"f\"\nroom = \"m\"\nrack = \"k\"\nposition = \"3\"\nserial = \"1\"\nasset_tag = \"2\"\ntags = [\"t\"]\ndescription = \"d\"\nnote = \"n\"\nprimary_address4 = \"10.0.0.1\"\nshape = \"x/y\"\narticle = \"a\"\norigin = \"vault\"\nmoved_to = \"https://a.example/1\"\n[own]\nkeep = \"1\"\nmine = \"2\"\nloose = \"3\"\n[ports.p]\nmac = \"00:11:22:33:44:55\"\n");
    let copy = d.copy_of(&[own("keep", false), own("mine", true)]);
    assert_eq!(
        written(&copy),
        "format = 1\nstatus = \"planned\"\nrole = \"r\"\nsite = \"s\"\nbuilding = \"b\"\nfloor = \"f\"\nroom = \"m\"\ntags = [\n  \"t\",\n]\ndescription = \"d\"\nshape = \"x/y\"\narticle = \"a\"\norigin = \"vault\"\n[own]\nkeep = \"1\"\n"
    );
}

// spec: SHAPE-085
#[test]
fn shape_085_a_value_that_cannot_be_is_marked_and_nothing_else() {
    let marked = |sort, t: &str| looks_wrong(sort, &Value::Text(t.to_string()));
    for (sort, good, bad) in [
        (Sort::Addresses, "10.0.0.1/24", "10.0.0.1/33"),
        (Sort::Addresses, "fe80::1/64", "10.0.0.256"),
        (Sort::Mac, "00:11:22:aa:BB:cc", "00:11:22"),
        (Sort::Vlan, "4094", "4095"),
        (Sort::Vlans, "1", "0"),
        (Sort::VlanMode, "tagged-all", "trunk"),
        (Sort::Date, "2026-12-30", "2026-13-01"),
        (Sort::DateTime, "2026-12-30T10:00", "2026-12-30"),
        (Sort::Integer, "-4", "4.5"),
        (Sort::Decimal, "4.5", "inf"),
        (Sort::YesNo, "true", "yes"),
        (Sort::Url, "https://a.example", "a.example"),
    ] {
        assert!(!marked(sort, good) && marked(sort, bad), "{sort:?} {good} {bad}");
        assert!(!marked(sort, ""));
    }
    assert!(looks_wrong(Sort::Vlans, &list(&["1", "x"]).unwrap()));
    assert!(!marked(Sort::Other, "anything"));
    assert!(!looks_wrong(Sort::Mac, &Value::Ref { kind: "mac".into(), id: "1".into(), label: "x".into() }));
}

// spec: EXT-541, SHAPE-086
#[test]
fn shape_086_the_vault_describes_its_fields_and_the_own_ones() {
    let specs = vault_specs(&[own("owner", true)]);
    let by = |id: &str, on_port: bool| specs.iter().find(|s| s.id.as_str() == id && s.port == on_port).unwrap();
    assert_eq!(specs.len(), DEVICE_FIELDS.len() + PORT_FIELDS.len() + 1);
    let status = by("status", false);
    assert_eq!(status.choices.iter().map(|c| (c.value.as_str(), c.label.as_str())).collect::<Vec<_>>(), STATUS.iter().map(|s| (*s, *s)).collect::<Vec<_>>());
    assert!(!status.may_be_new && !status.choices_left_out && status.refers.is_none() && status.editable && !status.required && status.label.is_none());
    assert_eq!(by("mode", true).choices.len(), VLAN_MODES.len());
    assert!(by("serial", false).unique && by("name", false).may_be_new && !by("moved_to", false).editable);
    assert_eq!(by("description", false).sort, Sort::LongText);
    assert_eq!(by("description", true).sort, Sort::LongText);
    let mine = by("custom:owner", false);
    assert_eq!((mine.label.as_deref(), mine.unique, mine.may_be_new, mine.choices[0].value.as_str(), mine.choices[0].label.as_str()), (Some("OWNER"), true, false, "a", "a"));
}

// spec: SHAPE-082
#[test]
fn shape_082_two_versions_differ_value_by_value() {
    let a = device("name = \"A\"\nrole = \"r\"\ntags = [\"a\", \"b\"]\n[own]\nk = \"1\"\n[ports.p]\nlabel = \"x\"\n");
    let b = device("name = \"B\"\nrole = \"r\"\ntags = [\"b\", \"a\"]\n[ports.q]\nlabel = \"y\"\n");
    let found = differences(&a, &b);
    let places: Vec<At> = found.iter().map(|c| c.at.clone()).collect();
    assert_eq!(places, vec![at("custom:k"), at("name"), port("p", "label"), port("q", "label")]);
    let mut taken = a.clone();
    assert!(taken.apply(&found).unwrap());
    assert!(differences(&taken, &b).is_empty());
}
