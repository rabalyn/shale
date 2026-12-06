//! The tests of the contact proposal (ZAM-061, ZAM-062, ZAM-063, ZAM-056): what the add-on sends for a Zammad user. The sync that sends it
//! before the tickets, and what the host writes of it, have their own tests.

use super::*;
use crate::clock::now;
use serde_json::json;

/// A user as `users/{id}?expand=true` gives it, with every field the proposal reads.
fn full() -> Value {
    json!({"id": 5, "login": "max@kunde.example", "firstname": "Max", "lastname": "Mustermann", "email": "max@kunde.example", "phone": "+49 30 1234567", "mobile": "0170 1234567",
        "department": "Einkauf", "organization": "Kunde GmbH", "vip": true, "active": true, "roles": ["Customer"], "created_at": "2026-10-14T08:00:00.000Z", "staff_id": "A-17"})
}

fn contact(v: &Value) -> Contact {
    Contact::from_user(v, &person_name(v).unwrap(), "").expect("a contact")
}

fn value<'a>(p: &'a LayoutProposal, key: &str) -> &'a KeyValue {
    &p.keys.iter().find(|k| k.key == key).unwrap_or_else(|| panic!("no key {key}")).value
}

fn text(s: &str) -> KeyValue {
    KeyValue::Text(s.into())
}

// spec: ZAM-061, EXT-111, EXT-112
#[test]
fn zam_061_a_new_contact_has_the_fields_the_api_gives_in_order_and_a_field_without_a_value_is_left_out() {
    let p = proposal(&contact(&full()), "Work", &Zone::utc(), now());
    assert_eq!(p.keys.iter().map(|k| k.key.as_str()).collect::<Vec<_>>(), OWNED, "the owned keys of today's people.rs in its order");
    assert_eq!(value(&p, "type"), &text("person"));
    assert_eq!(value(&p, "source"), &text("zammad"));
    assert_eq!(value(&p, "zammad-account"), &text("Work"));
    assert_eq!(value(&p, "zammad-user-id"), &KeyValue::Number(5.into()), "the identity as a number, as the tickets' links name it");
    assert_eq!((value(&p, "name"), value(&p, "email")), (&text("Max Mustermann"), &text("max@kunde.example")));
    assert_eq!(value(&p, "emails"), &KeyValue::List(vec!["max@kunde.example".into()]), "the current address; the host adds those the note has");
    assert_eq!((value(&p, "phone"), value(&p, "mobile"), value(&p, "department"), value(&p, "organization")), (&text("+49 30 1234567"), &text("0170 1234567"), &text("Einkauf"), &text("Kunde GmbH")));
    assert_eq!((value(&p, "zammad-role"), value(&p, "zammad-vip"), value(&p, "zammad-active")), (&text("customer"), &KeyValue::Bool(true), &KeyValue::Bool(true)), "flags are booleans, which the host writes bare");
    assert_eq!((p.title.as_str(), p.name.as_str(), p.month.as_str()), ("Max Mustermann", "Max Mustermann", "2026-10"));
    assert!(p.sections.is_empty() && p.files.is_empty() && p.late_keys.is_empty(), "no sections: the note is its front matter, the title and the person's part");
    // a field the token cannot read is not in the record: the key is sent empty, which the host leaves out of the note
    let bare = json!({"id": 9, "login": "ann", "name": "Ann"});
    let p = proposal(&contact(&bare), "Work", &Zone::utc(), now());
    for k in ["email", "phone", "mobile", "department", "organization", "org-user-id", "zammad-role", "zammad-vip", "zammad-active"] {
        assert_eq!(value(&p, k), &text(""), "{k}");
    }
    assert_eq!(value(&p, "emails"), &KeyValue::List(vec![]), "no address, no entry");
    // a name that no file can hold gets a hint, and an empty one is none
    let odd = Contact { name: "Ann: [x]|y?".into(), ..contact(&bare) };
    assert_eq!(proposal(&odd, "Work", &Zone::utc(), now()).name, "Ann- [x]-y-");
    let none = Contact { name: String::new(), ..contact(&bare) };
    assert_eq!(proposal(&none, "Work", &Zone::utc(), now()).name, "zammad user 9");
    // an address-like text that is no address is not offered as one
    let odd_mail = Contact { email: "not-an-address".into(), ..contact(&bare) };
    assert_eq!(value(&proposal(&odd_mail, "Work", &Zone::utc(), now()), "emails"), &KeyValue::List(vec![]));
}

// spec: ZAM-061
#[test]
fn zam_061_the_role_is_the_highest_of_the_roles_and_the_organisation_is_its_name() {
    let with = |extra: Value| {
        let mut v = full();
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        contact(&v)
    };
    assert_eq!(with(json!({"roles": ["Customer", "Agent"]})).role, "agent");
    assert_eq!(with(json!({"roles": ["Agent", "Admin", "Customer"]})).role, "admin");
    assert_eq!(with(json!({"roles": [{"name": "Agent"}]})).role, "agent", "a role as a record has its name");
    assert_eq!(with(json!({"roles": ["Something else"]})).role, "", "a role that is none of the three is left out");
    assert_eq!(with(json!({"roles": null})).role, "");
    assert_eq!(with(json!({"organization": {"id": 3, "name": "Kunde AG"}})).organization, "Kunde AG", "`expand=true` gives the organisation as a record");
    assert_eq!(with(json!({"organization": null})).organization, "");
    assert_eq!((with(json!({"vip": false, "active": false})).vip, with(json!({"vip": null})).vip), (Some(false), None), "a deactivated user stays, with its flag");
    assert_eq!(with(json!({"active": false})).active, Some(false));
}

// spec: ZAM-061, EXT-111
#[test]
fn zam_061_the_month_is_the_one_of_created_at_and_the_current_one_without_it() {
    let berlin = Zone::of(Some("CET-1CEST,M3.5.0,M10.5.0/3"));
    let at = parse_iso_utc("2026-11-28T18:00:00Z").unwrap();
    assert_eq!(month("2026-10-14T08:00:00.000Z", &Zone::utc(), at), "2026-10");
    assert_eq!(month("2026-10-31T23:30:00.000Z", &Zone::utc(), at), "2026-10");
    assert_eq!(month("2026-10-31T23:30:00.000Z", &berlin, at), "2026-11", "this computer's zone: half past midnight in Berlin is the next month");
    assert_eq!(month("", &Zone::utc(), at), "2026-11", "no creation time: the month of the first write");
    assert_eq!(month("sometime", &berlin, at), "2026-11");
    let mut v = full();
    v.as_object_mut().unwrap().remove("created_at");
    assert_eq!(proposal(&contact(&v), "Work", &Zone::utc(), at).month, "2026-11");
}

// spec: ZAM-063, ZAM-061
#[test]
fn zam_063_the_user_id_attribute_of_the_account_is_read_into_org_user_id() {
    let v = full();
    let read = |attr: &str| Contact::from_user(&v, "Max Mustermann", attr).unwrap().org_user_id;
    assert_eq!(read("staff_id"), "A-17");
    assert_eq!(read(""), "", "no attribute is named");
    assert_eq!(read("missing"), "", "the user has none");
    let mut n = full();
    n["staff_id"] = json!(4711);
    assert_eq!(Contact::from_user(&n, "Max", "staff_id").unwrap().org_user_id, "4711", "a number as it is written");
    for other in [json!(null), json!(["a"]), json!({"a": 1}), json!(true)] {
        n["staff_id"] = other;
        assert_eq!(Contact::from_user(&n, "Max", "staff_id").unwrap().org_user_id, "");
    }
    n["staff_id"] = json!(" A [1]|\n2 ");
    assert_eq!(Contact::from_user(&n, "Max", "staff_id").unwrap().org_user_id, "A 1 2", "one line, without the characters of a link");
    let p = proposal(&Contact::from_user(&v, "Max Mustermann", "staff_id").unwrap(), "Work", &Zone::utc(), now());
    assert_eq!(value(&p, "org-user-id"), &text("A-17"));
}

// spec: ZAM-062
#[test]
fn zam_062_the_system_user_a_robot_and_a_user_without_a_name_get_no_contact() {
    let user = |extra: Value| {
        let mut v = full();
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    assert!(Contact::from_user(&user(json!({"id": 1})), "System", "").is_none(), "the system user is 1");
    assert!(Contact::from_user(&user(json!({"id": null})), "Max", "").is_none());
    assert!(Contact::from_user(&user(json!({})), " [ ] | ", "").is_none(), "a name of nothing but the characters of a link is none");
    assert!(Contact::from_user(&user(json!({"email": "noreply@kunde.example"})), "Max", "").is_none(), "a robot by its address");
    assert!(Contact::from_user(&user(json!({"login": "mailer-daemon@kunde.example"})), "Max", "").is_none(), "a robot by its login");
    assert!(Contact::from_user(&user(json!({})), "Max", "").is_some());
    assert_eq!(person_name(&json!({"firstname": "Max", "lastname": "M", "name": "x", "login": "y"})).as_deref(), Some("Max M"));
    assert_eq!(person_name(&json!({"firstname": "", "lastname": "M"})).as_deref(), Some("M"));
    assert_eq!(person_name(&json!({"name": "Just Name", "login": "y"})).as_deref(), Some("Just Name"));
    assert_eq!(person_name(&json!({"login": "y"})).as_deref(), Some("y"));
    assert_eq!(person_name(&json!({})), None);
}

// spec: ZAM-056, EXT-113
#[test]
fn zam_056_a_link_names_the_family_and_both_identity_keys_and_a_person_with_no_contact_is_a_label_only() {
    let mut links = ContactLinks::default();
    links.add(5, "Max Mustermann");
    links.add(7, "Julia Agent");
    links.add(8, "Twin Name");
    links.add(9, "twin name");
    let l = links.link("Work", Some(5), "Max M.");
    assert_eq!((l.label.as_str(), l.family.as_deref()), ("Max Mustermann", Some("contact")), "the contact's own name is the label");
    assert_eq!(l.keys, [LayoutKey { key: "zammad-account".into(), value: text("Work") }, LayoutKey { key: "zammad-user-id".into(), value: KeyValue::Number(5.into()) }], "all the identity keys of the family, in its order");
    for stranger in [links.link("Work", Some(99), "Ann"), links.link("Work", None, "Ann")] {
        assert_eq!((stranger.label.as_str(), stranger.family, stranger.keys.is_empty()), ("Ann", None, true), "a link with no family is text");
    }
    assert_eq!((links.named("julia AGENT"), links.named("Nobody")), (Some(7), None), "a name is found without regard to case");
    assert_eq!(links.named("Twin Name"), None, "a name that two people have is not one person: the link is by user id");
    assert!(links.has(8) && links.has(9) && !links.has(1));
}
