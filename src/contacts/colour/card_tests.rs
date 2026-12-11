//! The colour row of the contact card (PPL-012), drawn in the reading view headless. The model is `contacts::colour`; the write of the key
//! into the note is the existing property edit (EDIT-180, `app/property_edit_tests.rs`).

use super::auto::{Assigned, State};
use super::Mode;
use crate::config::PropertiesView;
use crate::reader::{self, Caches, Extras, ReaderAction, SceneCache};
use crate::vault::Vault;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::path::Path;

const OWN: &str = "Adressbuch/Anna.md";
const ODD: &str = "Adressbuch/Bob.md";
const AUTO: &str = "Adressbuch/Cy.md";
const PLAIN: &str = "Notes/Plain.md";

fn vault(tag: &str, mode: Mode) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("person-colours-card-{tag}"));
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.join(rel).parent().unwrap()).unwrap();
        std::fs::write(d.join(rel), text).unwrap();
    };
    write(OWN, "---\ncolour: blue\n---\n\n# Anna\n");
    write(ODD, "---\ncolour: chartreuse\n---\n\n# Bob\n");
    write(AUTO, "---\ntags: [x]\n---\n\n# Cy\n");
    write(PLAIN, "---\ntitle: Plain\n---\n\nText\n");
    let v = Vault::open(&d).unwrap();
    // the colours of the people as the frame would have set them
    let mut state = State::with_assigned(Assigned { people: [(AUTO.to_string(), 3)].into() });
    state.refresh(Some(&v), mode, &["Adressbuch".to_string()]);
    (v, d)
}

fn walk(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match s {
        egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
        _ => {}
    }
}

/// Frames of the reading view of the note `rel`; `clicks` are texts to click once they are painted. The painted texts and the action taken.
fn run(v: &Vault, rel: &str, clicks: &[&str]) -> (Vec<String>, Option<ReaderAction>) {
    let text = v.notes.get(Path::new(rel)).unwrap().text.clone();
    let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |events: Vec<Event>| {
        time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 500.0))), time: Some(time), events, ..Default::default() };
        let mut action = None;
        let mut painted: Vec<(String, Rect)> = vec![];
        let mut out = ctx.run_ui(raw, |ui| {
            action = reader::show(ui, &text, v, Path::new(rel), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras { properties: PropertiesView::Card, ..Default::default() });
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

// spec: PPL-012
#[test]
fn ppl_012_a_person_note_has_a_colour_row_with_the_colour_as_it_resolves_and_where_it_comes_from() {
    let (v, _d) = vault("row", Mode::Auto);
    let (t, _) = run(&v, OWN, &[]);
    for want in ["Automatic", "shown as:", "own colour (blue)"] {
        assert!(t.contains(&want.to_string()), "{want:?} in {t:?}");
    }
    let (t, _) = run(&v, AUTO, &[]);
    assert!(t.contains(&"automatic colour (lime)".to_string()), "{t:?}");
    // a note that is no person has no such row
    let (t, _) = run(&v, PLAIN, &[]);
    assert!(!t.iter().any(|x| x == "shown as:" || x == "Automatic"), "{t:?}");
}

// spec: PPL-012
#[test]
fn ppl_012_automatic_takes_the_key_away_and_is_off_while_the_note_has_none() {
    let (v, _d) = vault("automatic", Mode::Auto);
    let (_, action) = run(&v, OWN, &["Automatic"]);
    assert!(matches!(action, Some(ReaderAction::RemoveProperty(k)) if k == "colour"), "only the colour key is taken away");
    let (_, action) = run(&v, AUTO, &["Automatic"]);
    assert!(action.is_none(), "no colour key to take away");
}

// spec: PPL-012, PPL-005
#[test]
fn ppl_012_a_value_that_is_no_colour_is_said_to_be_ignored() {
    let (v, _d) = vault("invalid", Mode::Auto);
    let (t, _) = run(&v, ODD, &[]);
    assert!(t.iter().any(|x| x.contains("chartreuse") && x.contains("is ignored")), "{t:?}");
    let (t, _) = run(&v, OWN, &[]);
    assert!(!t.iter().any(|x| x.contains("is ignored")), "{t:?}");
}

// spec: PPL-012, PPL-011
#[test]
fn ppl_012_the_row_says_when_the_colours_are_off_in_this_vault() {
    let (v, _d) = vault("off", Mode::Off);
    let (t, _) = run(&v, OWN, &[]);
    assert!(t.iter().any(|x| x.contains("person colours are off")), "{t:?}");
    assert!(t.contains(&"Automatic".to_string()), "the key can still be set or taken away");
}
