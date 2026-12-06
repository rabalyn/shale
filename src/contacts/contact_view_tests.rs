//! The tests of what is computed for the views of the link between the records (ZAM-066). How the views are drawn is
//! tested in `contact_ui_tests.rs`.

use super::*;
use std::path::PathBuf;

const MAX: &str = "addons/Zammad-Kontakte/2026/10/Max Mustermann.md";
const LENA: &str = "addons/Zammad-Kontakte/2026/10/Lena Support.md";
const OTTO: &str = "addons/Zammad-Kontakte/2026/10/Otto.md";
const JULIA: &str = "addons/Zammad-Kontakte/2026/10/Julia.md";

fn zammad(name: &str, own: &str) -> String {
    format!("---\ntype: person\nsource: zammad\nzammad-account: Work\nname: {name}\n{own}---\n\n# {name}\n")
}

fn ticket(customer: &str, owner: &str, people: &[&str]) -> String {
    let list: Vec<String> = people.iter().map(|p| format!("  - \"[[{p}]]\"\n")).collect();
    format!("---\ntype: zammad-ticket\nzammad-account: Work\ncustomer: \"[[{customer}|x]]\"\nowner: \"[[{owner}|y]]\"\npeople:\n{}---\n\n# T\n", list.concat())
}

fn notes() -> Vec<(PathBuf, String)> {
    let own = |path: &str, how: &str| format!("own-contact: \"[[{path}|x]]\"\nown-contact-match: {how}\n");
    let mut v = vec![
        (MAX, zammad("Max Mustermann", &own("Adressbuch/Hans Meier", "email"))),
        (LENA, zammad("Lena Support", &own("Adressbuch/Hans Meier", "manual"))),
        (OTTO, zammad("Otto", "own-contact-possible:\n  - \"[[Adressbuch/A/Otto|Otto]]\"\n  - \"[[Adressbuch/B/Otto|Otto]]\"\n")),
        (JULIA, zammad("Julia", "own-contact: none\nown-contact-match: id\n")),
        ("Adressbuch/Hans Meier.md", "---\ntype: person\n---\n\n# Hans\n".to_string()),
    ]
    .into_iter()
    .map(|(p, t)| (PathBuf::from(p), t))
    .collect::<Vec<_>>();
    let max = "addons/Zammad-Kontakte/2026/10/Max Mustermann";
    let lena = "addons/Zammad-Kontakte/2026/10/Lena Support";
    // three tickets name Max (one of them twice, as customer and in the people), one names Lena
    v.push((PathBuf::from("addons/Zammad-Tickets/2026/11/1 a.md"), ticket(max, lena, &[max, lena])));
    v.push((PathBuf::from("addons/Zammad-Tickets/2026/11/2 b.md"), ticket(max, "addons/Zammad-Kontakte/2026/10/Nobody", &[])));
    v.push((PathBuf::from("addons/Zammad-Tickets/2026/11/3 c.md"), ticket("addons/Zammad-Kontakte/2026/10/Nobody", &max.to_lowercase(), &[])));
    v.push((PathBuf::from("Daily.md"), format!("# Daily\n\n[[{max}]] zammad\n")));
    v
}

fn views() -> Views {
    let n = notes();
    Views::build(n.iter().map(|(p, t)| (p.as_path(), t.as_str())))
}

// spec: ZAM-066
#[test]
fn zam_066_an_own_contact_lists_the_zammad_contacts_that_link_to_it_with_the_tickets_computed_from_the_ticket_notes() {
    let v = views();
    let also = v.also(Path::new("Adressbuch/Hans Meier.md"));
    assert_eq!(also.iter().map(Also::label).collect::<Vec<_>>(), ["Lena Support · 1 ticket", "Max Mustermann · 3 tickets"], "by name, the tickets that name the contact once each");
    assert_eq!(also[1].path, "addons/Zammad-Kontakte/2026/10/Max Mustermann", "a link target");
    assert!(v.also(Path::new("Adressbuch/A/Otto.md")).is_empty(), "a possible match is not a link");
    assert!(v.also(Path::new("Daily.md")).is_empty());
    assert_eq!((tickets_text(0), tickets_text(1), tickets_text(12)), ("no tickets".to_string(), "1 ticket".to_string(), "12 tickets".to_string()));
    assert_eq!(v.suffix(Path::new("Adressbuch/Hans Meier.md")), " · also in Zammad (4 tickets)");
}

// spec: ZAM-066, ZAM-064
#[test]
fn zam_066_a_zammad_contact_says_which_own_contact_how_it_was_found_and_what_is_possible_or_rejected() {
    let v = views();
    let max = v.of(Path::new(MAX)).unwrap();
    assert_eq!((max.link.clone(), max.how_text()), (Some(("Adressbuch/Hans Meier".into(), "x".into())), "matched by e-mail address"));
    assert_eq!(v.of(Path::new(LENA)).unwrap().how_text(), "linked by you");
    let otto = v.of(Path::new(OTTO)).unwrap();
    assert!(otto.link.is_none() && !otto.rejected);
    assert_eq!(otto.possible, [("Adressbuch/A/Otto".to_string(), "Otto".to_string()), ("Adressbuch/B/Otto".to_string(), "Otto".to_string())]);
    let julia = v.of(Path::new(JULIA)).unwrap();
    assert!(julia.rejected && julia.link.is_none() && julia.how.is_empty(), "a rejected match has no link, whatever else the note says: {julia:?}");
    assert!(v.of(Path::new("Adressbuch/Hans Meier.md")).is_none(), "an own note is no Zammad contact");
    assert_eq!(v.suffix(Path::new(MAX)), " · own contact: x");
    assert_eq!(v.suffix(Path::new(OTTO)), " · possible own contact");
    assert_eq!(v.suffix(Path::new(JULIA)), "");
    assert_eq!(v.suffix(Path::new("Daily.md")), "");
}

// spec: ZAM-066
#[test]
fn zam_066_the_views_are_made_for_contact_notes_only_and_once_per_state_of_the_index() {
    assert!(is_contact("---\ntype: person\n---\n"));
    assert!(is_contact("---\ntags: [x]\ntype: \"person\"\n---\n"));
    assert!(!is_contact("---\ntype: email\n---\n") && !is_contact("# Hans\n\ntype: person\n") && !is_contact(""));
    let dir = test_dir::TestDir::new("zammad-views");
    std::fs::write(dir.join("Hans Meier.md"), "---\ntype: person\n---\n").unwrap();
    std::fs::write(dir.join("Max.md"), zammad("Max", "own-contact: \"[[Hans Meier]]\"\nown-contact-match: id\n")).unwrap();
    let mut vault = Vault::open(&dir).unwrap();
    let a = of_vault(&vault);
    assert!(Arc::ptr_eq(&a, &of_vault(&vault)), "the same state: the same views");
    assert_eq!(a.also(Path::new("Hans Meier.md")).len(), 1);
    // the link is cut (the index changes): the views are made again
    vault.set_note_text(Path::new("Max.md"), &zammad("Max", "own-contact: none\n"));
    let b = of_vault(&vault);
    assert!(!Arc::ptr_eq(&a, &b) && b.also(Path::new("Hans Meier.md")).is_empty());
}
