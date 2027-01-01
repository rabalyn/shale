//! Tests of the panel's data: what is shown, and what is written.

use super::tests::{at, device, text};
use super::*;

const SWITCH: &str = "format = 1\nname = \"Switch 1\"\nstatus = \"active\"\nrole = \"switch\"\nserial = \"A1\"\nroom = \"Main\"\ntags = [\"a,b\", \"c\"]\n[own]\nowner = \"IT\"\ngone = \"kept\"\n[ports.\"hdmi-1\"]\nlabel = \"Laptop\"\n[ports.\"old-1\"]\nmac = \"x\"\n";

fn own() -> Vec<OwnField> {
    let field = |id: &str, unique| OwnField { id: id.to_string(), label: id.to_string(), sort: Sort::Text, choices: Vec::new(), unique };
    vec![field("owner", false), field("key", true)]
}

fn key(k: &str) -> PortKey {
    PortKey::parse(k).unwrap()
}

fn sheet(toml: &str) -> Sheet {
    vault_sheet(&device(toml), &own(), &[(key("hdmi-1"), "HDMI 1".to_string()), (key("hdmi-2"), "HDMI 2".to_string())])
}

fn port_at(port: &str, field: &str) -> At {
    At { port: Some(PortRef::Shape(key(port))), field: FieldId::parse(field).unwrap() }
}

fn address() -> ObjectUrl {
    ObjectUrl::parse("https://inventory.example/dcim/devices/7/").unwrap()
}

/// `field: old -> new` of a change.
fn told(change: Option<Change>) -> String {
    change.map_or_else(|| "-".to_string(), |c| format!("{}: {} -> {}", c.at.field.as_str(), text_of(c.old.as_ref()), text_of(c.new.as_ref())))
}

fn entered(t: &str) -> Content {
    Content::Text(t.to_string())
}

fn typed(sheet: &Sheet, field: &At, t: &str) -> String {
    let mut draft = sheet.draft(field).unwrap();
    draft.content = entered(t);
    told(draft.change())
}

fn in_field(draft: &Draft) -> Vec<&str> {
    match &draft.content {
        Content::Text(t) => vec![t],
        Content::Items(entries) => entries.iter().map(|e| e.text.as_str()).collect(),
    }
}

fn entries(draft: &mut Draft) -> &mut Vec<ListEntry> {
    let Content::Items(entries) = &mut draft.content else { panic!("not a list") };
    entries
}

/// The entries of a change: a text quoted as it is, a reference with its id.
fn exact(change: Option<Change>) -> Vec<String> {
    let Some(Value::List(items)) = change.and_then(|c| c.new) else { return Vec::new() };
    items
        .iter()
        .map(|i| match i {
            Item::Text(t) => format!("{t:?}"),
            Item::Ref { id, label, .. } => format!("#{id} {label}"),
        })
        .collect()
}

// spec: SHAPE-087
#[test]
fn shape_087_a_sheet_has_the_values_the_ports_of_the_shape_and_those_only_the_file_knows() {
    let s = sheet(SWITCH);
    assert_eq!(text_of(s.value(&at("name"))), "Switch 1");
    let ports: Vec<_> = s.ports.iter().map(|p| (p.label.as_str(), p.shape.is_some())).collect();
    assert_eq!(ports, [("Laptop", true), ("HDMI 2", true), ("old-1", false)]);
    assert_eq!(text_of(s.value(&port_at("old-1", "mac"))), "x");
    let gone = at("custom:gone");
    assert_eq!((text_of(s.value(&gone)), s.writable(&gone), s.draft(&gone).is_none()), ("kept".to_string(), false, true));
}

// spec: SHAPE-087
#[test]
fn shape_087_a_device_with_nothing_written_shows_few_fields_open() {
    let open = |s: &Sheet, port: Option<&PortRef>| s.fields(port).iter().filter(|(g, _)| *g == Group::Open).map(|(_, a)| a.field.as_str().to_string()).collect::<Vec<_>>();
    let new = sheet("format = 1\n");
    assert_eq!(open(&new, None), ["name", "status", "role", "room"]);
    let s = sheet(SWITCH);
    assert_eq!(open(&s, None), ["name", "status", "role", "room", "serial", "note"]);
    assert_eq!(open(&s, Some(&PortRef::Shape(key("hdmi-2")))), ["label", "description", "mac"]);
    assert!(!s.fields(None).iter().any(|(_, a)| matches!(a.field.as_str(), "origin" | "moved_to")));
    assert_eq!((s.filled(None, Group::More), s.filled(None, Group::Own), s.filled(None, Group::Place)), (1, 2, 0));
}

// spec: SHAPE-087
#[test]
fn shape_087_only_a_changed_text_is_a_change() {
    let s = sheet(SWITCH);
    // leaving a field untouched writes nothing
    assert_eq!(told(s.draft(&at("tags")).unwrap().change()), "-");
    assert_eq!(typed(&s, &at("name"), " Switch 1 "), "-");
    assert_eq!(typed(&s, &at("name"), "Switch 2"), "name: Switch 1 -> Switch 2");
    assert_eq!(typed(&s, &at("room"), "  "), "room: Main -> ");
    assert_eq!(typed(&s, &at("note"), "one\n"), "note:  -> one\n");
    let mut draft = s.draft(&at("tags")).unwrap();
    assert_eq!(in_field(&draft), ["a,b", "c"]);
    entries(&mut draft).push(ListEntry::new(" x, y "));
    entries(&mut draft).push(ListEntry::new("  "));
    assert_eq!(exact(draft.change()), ["\"a,b\"", "\"c\"", "\"x, y\""]);
    draft.restore();
    assert_eq!(told(draft.change()), "-");
    // the change is one the device takes
    let mut d = device(SWITCH);
    let mut draft = s.draft(&at("name")).unwrap();
    draft.content = entered("Switch 2");
    assert!(d.apply(&[draft.change().unwrap()]).unwrap());
}

// spec: SHAPE-087
#[test]
fn shape_087_a_value_from_outside_is_followed_or_asked_about() {
    let s = sheet(SWITCH);
    let room = at("room");
    let theirs = text("Rack room");
    let mut untouched = s.draft(&room).unwrap();
    assert_eq!(untouched.meet(text("Main").as_ref()), Met::Unchanged);
    assert_eq!(untouched.meet(theirs.as_ref()), Met::Followed);
    assert_eq!((in_field(&untouched), told(untouched.change())), (vec!["Rack room"], "-".to_string()));
    let mut same = s.draft(&room).unwrap();
    same.content = entered("Rack room");
    assert_eq!((same.meet(theirs.as_ref()), told(same.change())), (Met::Followed, "-".to_string()));
    let mut both = s.draft(&room).unwrap();
    both.content = entered("Hall");
    assert_eq!(both.meet(theirs.as_ref()), Met::Asks);
    assert_eq!(told(both.change()), "room: Main -> Hall");
    let mut mine = both.clone();
    mine.keep_mine(theirs.as_ref());
    assert_eq!(told(mine.change()), "room: Rack room -> Hall");
    both.take_theirs(theirs.as_ref());
    assert_eq!((in_field(&both), told(both.change())), (vec!["Rack room"], "-".to_string()));
}

// spec: SHAPE-087
#[test]
fn shape_087_several_devices_offer_only_shared_fields_and_change_only_who_differs() {
    let second = SWITCH.replace("Main", "Hall").replace("A1", "A2");
    let sheets = [sheet(SWITCH), sheet(&second)];
    let fields = shared_fields(&sheets);
    let of = |name: &str| {
        fields.iter().find(|(a, _)| a.field.as_str() == name).map(|(_, s)| match s {
            Shared::Empty => String::new(),
            Shared::Same(v) => text_of(Some(v)),
            Shared::Different => "different".to_string(),
        })
    };
    assert_eq!((of("status"), of("room"), of("note")), (Some("active".into()), Some("different".into()), Some(String::new())));
    for one in ["name", "serial", "asset_tag", "position", "primary_address4", "primary_address6", "shape", "custom:key", "custom:gone"] {
        assert_eq!(of(one), None, "{one}");
    }
    let changes = shared_changes(&sheets, &at("room"), &entered("Hall"));
    assert_eq!(changes.iter().map(|(i, c)| (*i, told(Some(c.clone())))).collect::<Vec<_>>(), [(0, "room: Main -> Hall".to_string())]);
    assert!(shared_changes(&sheets, &at("serial"), &entered("B")).is_empty());
}

// spec: SHAPE-094
#[test]
fn shape_094_a_moved_device_and_an_address_alone_take_no_typing() {
    let moved = sheet(&SWITCH.replace("format = 1\n", "format = 1\nmoved_to = \"https://inventory.example/dcim/devices/7/\"\n"));
    assert!(matches!(&moved.home, Home::Inventory { object, state: State::NoAccount, .. } if *object == address()));
    assert_eq!(text_of(moved.only_in_vault.get(&at("serial"))), "A1");
    assert!(!moved.only_in_vault.contains_key(&at("moved_to")));
    for s in [moved, address_sheet(address())] {
        assert!(s.values.is_empty() && s.fields(None).is_empty() && s.draft(&at("name")).is_none() && shared_fields(std::slice::from_ref(&s)).is_empty());
        assert_eq!(s.left_out, 0);
    }
}

// spec: SHAPE-094
#[test]
fn shape_094_only_values_just_read_from_an_inventory_are_changed_and_a_draft_stands_before_them() {
    let inventory = |state| {
        let mut s = sheet(SWITCH);
        s.home = Home::Inventory { name: "Inventory".to_string(), object: address(), state, read_at: None };
        s
    };
    for state in [State::Kept, State::NoAnswer, State::NotVisible, State::Gone, State::NoAccount] {
        assert!(inventory(state).draft(&at("name")).is_none(), "{state:?}");
    }
    let mut s = inventory(State::Read);
    // the line of the home has the inventory's name, and no time when nothing was kept
    assert!(matches!(&s.home, Home::Inventory { name, read_at: None, .. } if name == "Inventory"));
    let name = at("name");
    s.pending.insert(name.clone(), Change { at: name.clone(), old: text("Switch 1"), new: text("Core") });
    assert_eq!(text_of(s.value(&name)), "Core");
}

// spec: SHAPE-087, SHAPE-094
#[test]
fn shape_087_a_change_not_sent_yet_is_what_the_field_opens_with() {
    let mut s = sheet(SWITCH);
    s.home = Home::Inventory { name: "Inventory".to_string(), object: address(), state: State::Read, read_at: None };
    let name = at("name");
    s.pending.insert(name.clone(), Change { at: name.clone(), old: text("Switch 1"), new: text("Core") });
    let mut draft = s.draft(&name).unwrap();
    assert_eq!((in_field(&draft), told(draft.change())), (vec!["Core"], "-".to_string()));
    draft.content = entered("Edge");
    // planned against what the inventory has, not against the change not sent
    assert_eq!(told(draft.change()), "name: Switch 1 -> Edge");
    draft.restore();
    assert_eq!(in_field(&draft), ["Core"]);
    // typing what the inventory has takes the waiting change back
    draft.content = entered("Switch 1");
    assert_eq!(told(draft.change()), "name: Switch 1 -> Switch 1");
    draft.restore();
    // the inventory changed: the field keeps the waiting change, now over the new value
    assert_eq!(draft.meet(text("Switch 1").as_ref()), Met::Unchanged);
    assert_eq!(draft.meet(text("Other").as_ref()), Met::Followed);
    assert_eq!((in_field(&draft), told(draft.change())), (vec!["Core"], "-".to_string()));
    draft.content = entered("Edge");
    assert_eq!(told(draft.change()), "name: Other -> Edge");
    assert_eq!(draft.meet(text("Edge").as_ref()), Met::Followed);
    assert_eq!(told(draft.change()), "-");
}

fn reference(id: &str, label: &str) -> Item {
    Item::Ref { kind: "vlan".to_string(), id: id.to_string(), label: label.to_string() }
}

// spec: SHAPE-087
#[test]
fn shape_087_a_reference_stays_the_one_it_was() {
    let mut s = sheet(SWITCH);
    s.home = Home::Inventory { name: "Inventory".to_string(), object: address(), state: State::Read, read_at: None };
    let room = at("room");
    s.values.insert(room.clone(), Value::Ref { kind: "room".to_string(), id: "4".to_string(), label: "Main".to_string() });
    let mut draft = s.draft(&room).unwrap();
    assert_eq!(told(draft.change()), "-");
    draft.content = entered("Hall");
    assert!(matches!(draft.change().unwrap().new, Some(Value::Text(t)) if t == "Hall"));
    draft.content = entered("Main");
    assert_eq!(told(draft.change()), "-");
    // the same after a change not sent yet, to another object with another label
    let other = Value::Ref { kind: "room".to_string(), id: "9".to_string(), label: "Rack".to_string() };
    s.pending.insert(room.clone(), Change { at: room.clone(), old: s.values.get(&room).cloned(), new: Some(other) });
    let mut draft = s.draft(&room).unwrap();
    draft.content = entered("Main");
    assert!(matches!(draft.change().unwrap().new, Some(Value::Ref { id, .. }) if id == "4"));
    draft.content = entered("Rack");
    assert_eq!(told(draft.change()), "-");

    // in a list: what was not touched comes back with its id, in its order, also two of one label
    let vlans = port_at("hdmi-1", "tagged_vlans");
    let items = vec![reference("1", "office"), reference("2", "office"), Item::Text("7".to_string()), reference("3", "a, b\nc")];
    s.values.insert(vlans.clone(), Value::List(items));
    let mut draft = s.draft(&vlans).unwrap();
    assert_eq!(in_field(&draft), ["office", "office", "7", "a, b c"]);
    assert_eq!(told(draft.change()), "-");
    entries(&mut draft)[2].text = "8".to_string();
    assert_eq!(exact(draft.change()), ["#1 office", "#2 office", "\"8\"", "#3 a, b\nc"]);
    entries(&mut draft)[2].text = "7".to_string();
    assert_eq!(told(draft.change()), "-");
    entries(&mut draft).remove(0);
    assert_eq!(exact(draft.change()), ["#2 office", "\"7\"", "#3 a, b\nc"]);
}

// spec: SHAPE-087, SHAPE-084
#[test]
fn shape_087_entries_of_a_list_that_were_not_touched_stay_in_the_file_as_they_were() {
    let toml = "format = 1\ntags = [\"Room 1, left\", \"two\\nlines\", \"two lines\", 7, \" x \", \"a\\u202eb\"]\n";
    let s = sheet(toml);
    let tags = at("tags");
    let mut draft = s.draft(&tags).unwrap();
    assert_eq!(in_field(&draft), ["Room 1, left", "two lines", "two lines", "7", " x ", "ab"]);
    entries(&mut draft).push(ListEntry::new("new"));
    let mut d = device(toml);
    assert!(d.apply(&[draft.change().unwrap()]).unwrap());
    let written = String::from_utf8(d.to_bytes().unwrap()).unwrap();
    // the file's own entries, also their sorts, then the new one
    let in_file = |t: &str| t.parse::<toml::Table>().unwrap()["tags"].as_array().unwrap().clone();
    let mut want = in_file(toml);
    want.push("new".into());
    assert_eq!(in_file(&written), want);
    // a typed entry is still checked
    let mut draft = s.draft(&tags).unwrap();
    entries(&mut draft).push(ListEntry::new("a\u{7}"));
    assert!(matches!(device(toml).apply(&[draft.change().unwrap()]), Err(Refusal::NotPlain(_))));
}
