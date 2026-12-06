//! How the other record of a contact is drawn in the reading view, the card and the peek (ZAM-066, ZAM-064), headless. The
//! model is tested in `contact_view_tests.rs`; Confirm and Reject writing into the note in `app/property_edit_tests.rs`.

use crate::config::PropertiesView;
use crate::contacts::matching::Decision;
use crate::reader::{self, Caches, Extras, ReaderAction, SceneCache};
use crate::vault::Vault;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::path::Path;

const OWN: &str = "Adressbuch/Hans Meier.md";
const MAX: &str = "addons/Zammad-Kontakte/2026/10/Max Mustermann.md";
const OTTO: &str = "addons/Zammad-Kontakte/2026/10/Otto.md";
const REJECTED: &str = "addons/Zammad-Kontakte/2026/10/Julia.md";
const PLAIN: &str = "Plain.md";

fn person(name: &str, own: &str) -> String {
    format!("---\ntype: person\nsource: zammad\nzammad-account: Work\nname: {name}\n{own}---\n\n# {name}\n")
}

fn ticket(n: u32, customer: &str) -> String {
    format!("---\ntype: zammad-ticket\nzammad-account: Work\ncustomer: \"[[{customer}|Max]]\"\n---\n\n# Ticket {n}\n")
}

/// A vault with the own contact Hans, Max (linked to him by e-mail address, two tickets), Otto (a possible match of two own
/// notes), Julia (rejected) and a note that is no contact.
fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("zammad-contact-ui-{tag}"));
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.join(rel).parent().unwrap()).unwrap();
        std::fs::write(d.join(rel), text).unwrap();
    };
    let own = "---\ntype: person\n---\n\n# Otto\n";
    write(OWN, "---\ntype: person\nemail: max@kunde.example\n---\n\n# Hans Meier\n");
    write("Adressbuch/A/Otto.md", own);
    write("Adressbuch/B/Otto.md", own);
    write(MAX, &person("Max Mustermann", "own-contact: \"[[Adressbuch/Hans Meier|Hans Meier]]\"\nown-contact-match: email\n"));
    write(OTTO, &person("Otto", "own-contact-possible:\n  - \"[[Adressbuch/A/Otto|Otto]]\"\n  - \"[[Adressbuch/B/Otto|Otto]]\"\n"));
    write(REJECTED, &person("Julia", "own-contact: none\n"));
    write("addons/Zammad-Tickets/2026/11/1 a.md", &ticket(1, "addons/Zammad-Kontakte/2026/10/Max Mustermann"));
    write("addons/Zammad-Tickets/2026/11/2 b.md", &ticket(2, "addons/Zammad-Kontakte/2026/10/Max Mustermann"));
    write(PLAIN, "---\ntype: email\nsubject: Hi\n---\n\nBody\n");
    (Vault::open(&d).unwrap(), d)
}

fn walk(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match s {
        egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
        _ => {}
    }
}

/// Run frames of the reading view of the note `rel`; `clicks` are texts to click once they are painted. Returns the last
/// painted texts and the action taken.
fn run(v: &Vault, rel: &str, view: PropertiesView, clicks: &[&str]) -> (Vec<String>, Option<ReaderAction>) {
    let text = v.notes.get(Path::new(rel)).unwrap().text.clone();
    let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |events: Vec<Event>| {
        time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 500.0))), time: Some(time), events, ..Default::default() };
        let mut action = None;
        let mut painted: Vec<(String, Rect)> = vec![];
        let mut out = ctx.run_ui(raw, |ui| {
            action = reader::show(ui, &text, v, Path::new(rel), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras { properties: view, ..Default::default() });
        });
        out.textures_delta.clear();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut painted));
        (action, painted)
    };
    frame(vec![]);
    let (mut action, mut painted) = frame(vec![]);
    for c in clicks {
        let at = painted.iter().find(|(t, _)| t == c).unwrap_or_else(|| panic!("{c:?} is painted: {painted:?}")).1.center();
        let click = |pressed| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
        frame(click(true));
        let (a, _) = frame(click(false));
        action = a.or(action);
        (_, painted) = frame(vec![]);
    }
    (painted.into_iter().map(|(t, _)| t).collect(), action)
}

// spec: ZAM-066
#[test]
fn zam_066_an_own_contact_says_also_in_zammad_with_the_ticket_count_in_every_view_of_the_front_matter() {
    let (v, _d) = vault("own");
    for view in PropertiesView::ALL {
        let (t, _) = run(&v, OWN, view, &[]);
        assert!(t.contains(&"Also in Zammad:".to_string()) && t.contains(&"Max Mustermann · 2 tickets".to_string()), "{view:?}: {t:?}");
        assert!(!t.iter().any(|x| x.contains("Own contact")), "{view:?}");
    }
    // a click on the chip opens the Zammad contact
    let (_, action) = run(&v, OWN, PropertiesView::Card, &["Max Mustermann · 2 tickets"]);
    match action {
        Some(ReaderAction::OpenLink { target, .. }) => assert_eq!(target, "addons/Zammad-Kontakte/2026/10/Max Mustermann"),
        _ => panic!("the chip is a link"),
    }
}

// spec: ZAM-066
#[test]
fn zam_066_a_zammad_contact_says_which_own_contact_and_how_it_was_matched() {
    let (v, _d) = vault("zammad");
    for view in PropertiesView::ALL {
        let (t, _) = run(&v, MAX, view, &[]);
        for want in ["Own contact:", "Hans Meier", "(matched by e-mail address)"] {
            assert!(t.contains(&want.to_string()), "{view:?}: {want:?} in {t:?}");
        }
        assert!(!t.iter().any(|x| x.contains("Also in Zammad")), "{view:?}");
    }
    let (_, action) = run(&v, MAX, PropertiesView::Card, &["Hans Meier"]);
    match action {
        Some(ReaderAction::OpenLink { target, .. }) => assert_eq!(target, "Adressbuch/Hans Meier"),
        _ => panic!("the own contact is a link"),
    }
    let (t, _) = run(&v, REJECTED, PropertiesView::Card, &[]);
    assert!(t.contains(&"Own contact: none (you rejected the match)".to_string()), "{t:?}");
}

// spec: ZAM-064, ZAM-066
#[test]
fn zam_064_a_possible_match_offers_confirm_for_each_note_and_reject_and_a_click_hands_over_the_decision() {
    let (v, _d) = vault("possible");
    let (t, _) = run(&v, OTTO, PropertiesView::Card, &[]);
    assert!(t.contains(&"Possible own contact:".to_string()), "{t:?}");
    assert_eq!((t.iter().filter(|x| *x == "Confirm").count(), t.iter().filter(|x| *x == "Reject").count()), (2, 1), "{t:?}");
    assert!(!t.iter().any(|x| x.starts_with("Own contact")), "no link yet: {t:?}");
    let (_, action) = run(&v, OTTO, PropertiesView::Card, &["Confirm"]);
    assert!(matches!(action, Some(ReaderAction::MatchContact(Decision::Confirm(p))) if p == "Adressbuch/A/Otto"), "the first note");
    let (_, action) = run(&v, OTTO, PropertiesView::Card, &["Reject"]);
    assert!(matches!(action, Some(ReaderAction::MatchContact(Decision::Reject))));
}

// spec: ZAM-066
#[test]
fn zam_066_a_note_that_is_no_contact_and_a_contact_with_no_link_get_no_row() {
    let (v, _d) = vault("none");
    let (t, _) = run(&v, PLAIN, PropertiesView::Card, &[]);
    assert!(!t.iter().any(|x| x.contains("Zammad") || x.contains("Own contact") || x == "Confirm"), "{t:?}");
    let (t, _) = run(&v, "Adressbuch/A/Otto.md", PropertiesView::Card, &[]);
    assert!(!t.iter().any(|x| x.contains("Zammad")), "an own contact nobody links to: {t:?}");
}
