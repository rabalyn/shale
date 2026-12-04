//! The tests of the contact notes (ZAM-061, ZAM-062, ADDON-012): the text of a note, its update, who gets none,
//! and where a note goes. The sync that uses them is tested in `sync_tests.rs`.

use super::*;
use serde_json::json;

fn user() -> Value {
    json!({"id": 77, "login": "max.mustermann@kunde.de", "firstname": "Max", "lastname": "Mustermann", "email": "max.mustermann@kunde.de", "phone": "+49 30 12345678", "mobile": "",
        "department": "Einkauf", "organization": "Kunde GmbH", "roles": ["Customer"], "vip": false, "active": true, "created_at": "2026-10-05T09:00:00.000Z"})
}

fn contact(v: &Value) -> Contact {
    Contact::from_user(v, "Max Mustermann").unwrap()
}

const BOOK: &str = "addons/Zammad-Kontakte";

/// The notes below a folder, in name order.
fn notes_in(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    super::super::sync::notes_below(dir, true, 0, &mut out);
    out
}

// spec: ZAM-061
#[test]
fn zam_061_a_new_note_has_the_fields_the_api_gives_in_order_and_a_field_without_a_value_is_left_out() {
    let text = render(&contact(&user()), "Work", None);
    assert_eq!(
        text,
        "---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 77\nname: Max Mustermann\nemail: max.mustermann@kunde.de\nemails: [max.mustermann@kunde.de]\nphone: +49 30 12345678\n\
         department: Einkauf\norganization: Kunde GmbH\nzammad-role: customer\nzammad-vip: false\nzammad-active: true\n---\n\n# Max Mustermann\n\n## My notes\n",
        "no `mobile`: Zammad gave none"
    );
    // a user the token could read little of: only what is there
    let bare = Contact::from_user(&json!({"id": 8, "login": "x"}), "Lena").unwrap();
    assert_eq!(render(&bare, "Work", None), "---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 8\nname: Lena\n---\n\n# Lena\n\n## My notes\n");
    // a number is text, not a number
    let mut v = user();
    v["mobile"] = json!("+4917112345");
    assert!(render(&contact(&v), "Work", None).contains("\nmobile: \"+4917112345\"\n"));
}

// spec: ZAM-061
#[test]
fn zam_061_the_role_is_the_highest_of_the_roles_and_the_organisation_is_its_name() {
    let role = |roles: Value| Contact::from_user(&json!({"id": 9, "roles": roles}), "A B").unwrap().role;
    assert_eq!(role(json!(["Customer"])), "customer");
    assert_eq!(role(json!(["Agent", "Customer"])), "agent");
    assert_eq!(role(json!(["Customer", "Admin", "Agent"])), "admin");
    assert_eq!(role(json!(["Something else"])), "");
    assert_eq!(role(json!(null)), "", "the roles were not given");
    assert_eq!(Contact::from_user(&json!({"id": 9, "organization": {"id": 2, "name": "Kunde GmbH"}}), "A B").unwrap().organization, "Kunde GmbH");
}

// spec: ZAM-062
#[test]
fn zam_062_the_system_user_robots_and_a_user_without_a_name_get_no_note() {
    assert!(Contact::from_user(&json!({"id": 1, "login": "-", "firstname": "", "lastname": ""}), "System").is_none(), "the system user is 1");
    assert!(Contact::from_user(&json!({"id": 9, "login": "noreply@kunde.example", "email": "noreply@kunde.example"}), "Mail Robot").is_none());
    assert!(Contact::from_user(&json!({"id": 9, "login": "mailer-daemon", "email": ""}), "Mail Robot").is_none());
    assert!(Contact::from_user(&json!({"id": 9, "login": "a"}), " \n ").is_none());
    assert!(Contact::from_user(&json!({"firstname": "A"}), "A").is_none(), "no id");
    assert!(Contact::from_user(&json!({"id": 9, "login": "a"}), "Anna").is_some());
}

// spec: ZAM-062, ZAM-038
#[test]
fn zam_062_a_change_in_zammad_changes_the_note_and_the_persons_keys_and_text_and_the_matching_keys_stay() {
    let first = render(&contact(&user()), "Work", None);
    // the person added a key and text; the matching (a later phase) wrote its keys
    let edited = first
        .replace("zammad-active: true\n", "zammad-active: true\nown-contact: \"[[Hans Müller]]\"\nown-contact-match: email\nrating: 5\n")
        .replace("## My notes\n", "## My notes\nMeine Notiz.\n")
        .replace("emails: [max.mustermann@kunde.de]", "emails: [max.mustermann@kunde.de, m.mustermann@kunde.example]");
    let mut changed = user();
    changed["phone"] = json!("+49 30 999");
    changed["department"] = json!("Technik");
    changed["organization"] = json!("Andere AG");
    changed["active"] = json!(false);
    let out = render(&contact(&changed), "Work", Some(edited.as_str()));
    for want in ["\nphone: +49 30 999\n", "\ndepartment: Technik\n", "\norganization: Andere AG\n", "\nzammad-active: false\n", "\nemails: [max.mustermann@kunde.de, m.mustermann@kunde.example]\n"] {
        assert!(out.contains(want), "{want:?} missing:\n{out}");
    }
    assert!(!out.contains("+49 30 12345678") && !out.contains("Einkauf"), "the old values are gone:\n{out}");
    assert!(out.contains("zammad-active: false\nown-contact: \"[[Hans Müller]]\"\nown-contact-match: email\nrating: 5\n---\n"), "the keys that are not the sync's stay:\n{out}");
    assert!(out.ends_with("\n# Max Mustermann\n\n## My notes\nMeine Notiz.\n"), "the text stays byte for byte:\n{out}");
    // the same record again changes nothing
    assert_eq!(render(&contact(&changed), "Work", Some(out.as_str())), out);
    // a field that Zammad no longer gives leaves the note
    changed["department"] = json!("");
    assert!(!render(&contact(&changed), "Work", Some(out.as_str())).contains("department"));
}

// spec: ZAM-061, ADDON-009, ADDON-012, ZAM-036
#[test]
fn zam_061_a_note_is_in_the_month_of_the_users_creation_and_one_that_the_person_moved_is_still_the_note() {
    let dir = test_dir::TestDir::new("zammad-people");
    let root = dir.path().to_path_buf();
    let mut book = Book::open(&root, BOOK, "Work");
    assert!(!book.any());
    let mut n = 0;
    book.write(&user(), "Max Mustermann", &mut n).unwrap();
    let path = root.join(BOOK).join("2026").join("10").join("Max Mustermann.md");
    assert!(path.is_file(), "{:?}", notes_in(&root));
    assert_eq!((n, book.any(), book.ids()), (1, true, vec![77]));
    assert_eq!(book.links()["max mustermann"], "[[addons/Zammad-Kontakte/2026/10/Max Mustermann|Max Mustermann]]");
    // the same record: nothing is written
    book.write(&user(), "Max Mustermann", &mut n).unwrap();
    assert_eq!(n, 1);
    // the person moves the note within the book; the next run finds it by the user id, updates it there, and makes no second one
    let moved = root.join(BOOK).join("Kunden");
    std::fs::create_dir_all(&moved).unwrap();
    std::fs::rename(&path, moved.join("Max.md")).unwrap();
    let mut book = Book::open(&root, BOOK, "Work");
    assert_eq!(book.ids(), vec![77]);
    let mut v = user();
    v["phone"] = json!("+49 1");
    book.write(&v, "Max Mustermann", &mut n).unwrap();
    assert_eq!(n, 2);
    assert_eq!(notes_in(&root.join(BOOK)), vec![moved.join("Max.md")], "no second note, and it stays where the person put it");
    assert!(std::fs::read_to_string(moved.join("Max.md")).unwrap().contains("\nphone: +49 1\n"));
    assert_eq!(book.links()["max mustermann"], "[[addons/Zammad-Kontakte/Kunden/Max|Max Mustermann]]", "the link follows the note");
    // another account's note of the same user id is not this account's
    assert!(!Book::open(&root, BOOK, "Other").any());
}

// spec: ZAM-061, ZAM-056, ADDON-010, ADDON-013
#[test]
fn zam_061_a_user_without_a_creation_time_goes_to_the_month_it_is_first_written_in_and_a_taken_name_gets_a_number() {
    let dir = test_dir::TestDir::new("zammad-people");
    let root = dir.path().to_path_buf();
    let mut book = Book::open(&root, BOOK, "Work");
    let mut n = 0;
    let mut no_date = user();
    no_date.as_object_mut().unwrap().remove("created_at");
    book.write(&no_date, "Max Mustermann", &mut n).unwrap();
    let (y, m) = layout::current_month();
    assert!(root.join(BOOK).join(format!("{y:04}")).join(format!("{m:02}")).join("Max Mustermann.md").is_file());
    // a second person of the same name and month: a number, and no link, because a link to the wrong person is worse than text
    let mut twin = no_date.clone();
    twin["id"] = json!(78);
    book.write(&twin, "Max Mustermann", &mut n).unwrap();
    assert!(root.join(BOOK).join(format!("{y:04}")).join(format!("{m:02}")).join("Max Mustermann 2.md").is_file());
    assert_eq!((n, notes_in(&root.join(BOOK)).len()), (2, 2));
    assert!(book.links().is_empty(), "{:?}", book.links());
    // a name that a file cannot have is made portable
    let mut odd = user();
    odd["id"] = json!(79);
    odd["created_at"] = json!("2026-10-05T09:00:00.000Z");
    book.write(&odd, "A: B/C?", &mut n).unwrap();
    assert!(root.join(BOOK).join("2026").join("10").join("A- B-C-.md").is_file(), "{:?}", notes_in(&root.join(BOOK)));
}

// spec: ZAM-062, ZAM-067
#[test]
fn zam_062_a_robot_writes_nothing_and_makes_no_folder() {
    let dir = test_dir::TestDir::new("zammad-people");
    let root = dir.path().to_path_buf();
    let mut book = Book::open(&root, BOOK, "Work");
    let mut n = 0;
    book.write(&json!({"id": 1, "login": "-"}), "System", &mut n).unwrap();
    book.write(&json!({"id": 9, "login": "noreply@x.example", "email": "noreply@x.example"}), "Robot", &mut n).unwrap();
    assert_eq!(n, 0);
    assert!(!root.join("addons").exists() && !book.any() && book.links().is_empty());
}

// spec: ZAM-063, ZAM-061
#[test]
fn zam_063_the_user_id_attribute_of_the_account_is_read_from_the_user_record_into_org_user_id() {
    let dir = test_dir::TestDir::new("zammad-people");
    let root = dir.path().to_path_buf();
    let path = root.join(BOOK).join("2026").join("10").join("Max Mustermann.md");
    let (mut v, mut n) = (user(), 0);
    v["employee_id"] = json!("P-4711");
    // no attribute set in the account: the key is not written
    Book::open(&root, BOOK, "Work").write(&v, "Max Mustermann", &mut n).unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("org-user-id"));
    // the attribute is set: the key comes in its place, after the organisation, and a number is text
    let mut book = Book::open(&root, BOOK, "Work").with_user_id_field(" employee_id ");
    book.write(&v, "Max Mustermann", &mut n).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains("organization: Kunde GmbH\norg-user-id: P-4711\nzammad-role: customer\n"));
    v["employee_id"] = json!(4712);
    book.write(&v, "Max Mustermann", &mut n).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains("\norg-user-id: \"4712\"\n"));
    // the user has none any more (null): the key leaves the note, the person's own keys stay
    v["employee_id"] = Value::Null;
    book.write(&v, "Max Mustermann", &mut n).unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("org-user-id"));
}
