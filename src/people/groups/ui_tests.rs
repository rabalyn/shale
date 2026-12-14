//! The groups of a person on the card of the reading view, headless (PPL-040). The model is tested in `tests.rs`.

use crate::config::PropertiesView;
use crate::reader::{self, Caches, Extras, ReaderAction, SceneCache};
use crate::vault::Vault;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::path::Path;

fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("groups-card-{tag}"));
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.join(rel).parent().unwrap()).unwrap();
        std::fs::write(d.join(rel), text).unwrap();
    };
    write("Adressbuch/Anna.md", "---\ntype: person\nname: Anna\n---\n\n# Anna\n");
    write("Adressbuch/Cara.md", "---\ntype: person\nname: Cara\n---\n\n# Cara\n");
    write("Adressbuch/Team B.md", "---\ntype: group\nmembers: [\"[[Anna]]\"]\n---\n");
    write("Adressbuch/Team A.md", "---\ntype: group\nmembers: [\"[[Anna]]\"]\n---\n");
    (Vault::open(&d).unwrap(), d)
}

fn walk(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match s {
        egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
        _ => {}
    }
}

/// Frames of the reading view of the note `rel`, then a click on the text `click` when given: the texts painted last and the action taken.
fn run(v: &Vault, rel: &str, view: PropertiesView, click: Option<&str>) -> (Vec<(String, Rect)>, Option<ReaderAction>) {
    crate::people::groups::model::set_books(&["Adressbuch".to_string()]);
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
    if let Some(c) = click {
        let at = painted.iter().find(|(t, _)| t == c).unwrap_or_else(|| panic!("{c:?} is painted: {painted:?}")).1.center();
        let button = |pressed| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
        frame(button(true));
        let (a, _) = frame(button(false));
        action = a.or(action);
        (_, painted) = frame(vec![]);
    }
    (painted, action)
}

fn texts(painted: &[(String, Rect)]) -> Vec<String> {
    painted.iter().map(|(t, _)| t.clone()).collect()
}

// spec: PPL-040
#[test]
fn ppl_040_the_card_of_a_person_lists_the_groups_as_links_sorted_by_name() {
    let (v, _d) = vault("list");
    for view in PropertiesView::ALL {
        let (painted, _) = run(&v, "Adressbuch/Anna.md", view, None);
        let t = texts(&painted);
        assert!(t.contains(&"Groups:".to_string()), "{view:?}: {t:?}");
        let (a, b) = (t.iter().position(|x| x == "Team A"), t.iter().position(|x| x == "Team B"));
        assert!(a.is_some() && b.is_some() && a < b, "{view:?}: Team A before Team B in {t:?}");
    }
    let (_, action) = run(&v, "Adressbuch/Anna.md", PropertiesView::Card, Some("Team B"));
    match action {
        Some(ReaderAction::OpenLink { target, .. }) => assert_eq!(target, "Adressbuch/Team B"),
        _ => panic!("a group is a link that opens its note"),
    }
}

// spec: PPL-040
#[test]
fn ppl_040_a_person_in_no_group_has_no_groups_row() {
    let (v, _d) = vault("none");
    let (painted, _) = run(&v, "Adressbuch/Cara.md", PropertiesView::Card, None);
    assert!(!texts(&painted).iter().any(|x| x.starts_with("Groups")), "{:?}", texts(&painted));
}
