//! Links to people (PPL-013): which target names which person, and what a link to a person looks like in the theme. The editor and
//! the reading view draw it; their tests are in `editor/format.rs` and `reader.rs`.

use super::testing::{self, blue, of_link, people_vault};
use super::*;
use crate::theme;
use crate::vault::Vault;

// spec: PPL-013
#[test]
fn ppl_013_a_link_target_names_a_person_by_name_alias_or_path() {
    let (_v, _d) = people_vault("targets", Mode::Auto);
    let blue = blue();
    // the name of the note, an alias, in any case; the full path with or without the extension
    for target in ["Anna Berg", "anna berg", "Berg, Anna", "Annie", "Adressbuch/Anna Berg", "adressbuch/anna berg.md", "/Adressbuch/Anna Berg.md", " Anna Berg "] {
        assert_eq!(of_link(target), blue, "{target}");
    }
    // a person with no colour, a note that is no person (its key is ignored), a name nobody has, a web address and a path that names none
    for target in ["Bob Berg", "Plain", "Notes/Plain", "Notes/Other", "Nobody", "https://example.org/Anna Berg", "Other/Anna Berg", "../Adressbuch/Anna Berg", "./Anna Berg/../Anna Berg", ""] {
        assert!(of_link(target).is_none(), "{target}");
    }
    assert!(with_colours().is_some());
}

// spec: PPL-013, PPL-011
#[test]
fn ppl_013_with_the_setting_off_no_link_has_a_colour() {
    let (_v, _d) = people_vault("off", Mode::Off);
    for target in ["Anna Berg", "Annie", "Adressbuch/Anna Berg"] {
        assert!(of_link(target).is_none(), "{target}");
    }
    assert!(with_colours().is_none());
}

// spec: PPL-013
#[test]
fn ppl_013_a_look_is_text_in_the_one_colour_and_a_split_underline_for_two() {
    let p = theme::palette();
    let (red, green) = (Hue::Named(0), Hue::Named(4));
    assert_eq!(look(&Colour::default()), None);
    let one = look(&Colour { own: Some(red), ..Default::default() }).unwrap();
    assert_eq!(one, Look { text: red.text(&p), split: None });
    // a group colour and a personal one: the text in the personal colour, the underline split (left group, right personal)
    let two = look(&Colour { own: Some(red), group: Some(green), auto: None }).unwrap();
    assert_eq!(two, Look { text: red.text(&p), split: Some((green.surface(&p), red.surface(&p))) });
    // a group colour alone is the one colour
    assert_eq!(look(&Colour { group: Some(green), ..Default::default() }), Some(Look { text: green.text(&p), split: None }));
}

// spec: PPL-013
#[test]
fn ppl_013_a_look_is_made_once_per_colour_and_theme_not_per_link() {
    let c = Colour { own: Some(Hue::Named(2)), ..Default::default() };
    let before = look::MADE.with(|m| m.get());
    for _ in 0..500 {
        assert!(look(&c).is_some());
        assert!(look(&Colour::default()).is_none());
    }
    assert_eq!(look::MADE.with(|m| m.get()) - before, 1, "lifted once for 500 links");
    // another theme: made again, once
    let other = crate::themes::Themes::load(None).list.into_iter().map(|t| t.palette).find(|p| *p != theme::palette()).expect("a second theme");
    theme::set_palette(other);
    for _ in 0..500 {
        look(&c);
    }
    assert_eq!(look::MADE.with(|m| m.get()) - before, 2);
}

// spec: PPL-013
#[test]
fn ppl_013_the_split_underline_goes_from_the_group_colour_to_the_personal_one_under_every_row() {
    use eframe::egui::{Color32, Pos2, Rect, Shape};
    let (left, right) = (Color32::from_rgb(10, 200, 30), Color32::from_rgb(220, 20, 40));
    let rows = [Rect::from_min_max(Pos2::new(10.0, 0.0), Pos2::new(110.0, 20.0)), Rect::from_min_max(Pos2::new(0.0, 20.0), Pos2::new(40.0, 40.0)), Rect::from_min_max(Pos2::new(5.0, 40.0), Pos2::new(5.0, 60.0))];
    let shapes = paint::split_underline(&rows, left, right, 1.0);
    assert_eq!(shapes.len(), 2, "a row with no width has no underline");
    let Shape::Mesh(mesh) = &shapes[0] else { panic!("a mesh") };
    let (first, last) = (mesh.vertices.first().unwrap(), mesh.vertices.last().unwrap());
    assert_eq!((first.color, last.color), (left, right));
    assert_eq!((first.pos.x, last.pos.x), (10.0, 110.0));
    assert!(mesh.vertices.iter().all(|v| v.pos.y >= 18.0 && v.pos.y <= 20.0), "under the row");
    // a pale underline
    let Shape::Mesh(pale) = &paint::split_underline(&rows[..1], left, right, 0.5)[0] else { panic!("a mesh") };
    assert_eq!(pale.vertices[0].color, left.gamma_multiply(0.5));
}

// spec: PPL-013
#[test]
fn ppl_013_a_name_that_a_note_that_is_no_person_has_too_is_not_coloured_but_the_path_is() {
    let d = test_dir::TestDir::new("person-links-namesake");
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.join(rel).parent().unwrap()).unwrap();
        std::fs::write(d.join(rel), text).unwrap();
    };
    write("Adressbuch/Anna Berg.md", "---\ncolour: Blue\naliases: [Annie]\n---\n");
    write("Adressbuch/Eva Roth.md", "---\ncolour: red\n---\n");
    // a note that is no person with the same name as the person, and one with the same name as an alias
    write("Notes/Anna Berg.md", "# Anna\n");
    write("Notes/Annie.md", "# Annie\n");
    let vault = Vault::open(&d).unwrap();
    State::new().refresh(Some(&vault), Mode::Auto, &testing::books());
    for target in ["Anna Berg", "annie", "Annie"] {
        assert!(of_link(target).is_none(), "{target} may be the other note");
    }
    // the full path is the person's; a name nobody else has still works
    assert_eq!(of_link("Adressbuch/Anna Berg"), testing::blue());
    assert_eq!(of_link("Adressbuch/Anna Berg.md"), testing::blue());
    assert!(of_link("Eva Roth").own.is_some());
}
