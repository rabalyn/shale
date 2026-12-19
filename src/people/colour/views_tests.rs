//! Person colours in the properties card, the mail list and the header of a mail, and the live chat timeline (PPL-014, PPL-015, PPL-016),
//! drawn headless: what the views paint is read from the shapes (the colour of a name, a dot before it). The resolver itself is tested in
//! `tests.rs`; the colours here are the own colours of the people, so no count of the links is needed.

use super::auto::State;
use super::{views, Hue, Mode, Surface};
use crate::config::PropertiesView;
use crate::mail::db::{MessageSummary, STATE_FULL};
use crate::mail::view::{paint_message_row, RowState};
use crate::reader::{self, Caches, Extras, SceneCache};
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, Color32, Pos2, RawInput, Rect, Vec2};
use std::path::Path;

pub(crate) const ANNA_MAIL: &str = "anna@example.org";
pub(crate) const ANNA_MATRIX: &str = "@anna:matrix.example.org";
const MAIL: &str = "Mail/Hello.md";
const PROJECT: &str = "Notes/Project.md";

/// A vault with the person Anna (own colour blue, an address and a Matrix id), Dora (a person with no colour) and two notes that name
/// people; the snapshot of the colours is set for this thread as a frame of the window would set it.
pub(crate) fn vault(tag: &str, mode: Mode) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("person-colours-views-{tag}"));
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.join(rel).parent().unwrap()).unwrap();
        std::fs::write(d.join(rel), text).unwrap();
    };
    write("Adressbuch/Anna.md", &format!("---\ncolour: blue\nemail: {ANNA_MAIL}\nmatrix: \"{ANNA_MATRIX}\"\n---\n\n# Anna\n"));
    write("Adressbuch/Dora.md", "---\nemail: dora@example.org\n---\n\n# Dora\n");
    write(MAIL, &format!("---\ntype: email\nfrom: Anna <{ANNA_MAIL}>\nto: Dora <dora@example.org>, Eve <eve@example.org>\n---\n\nHello\n"));
    write(PROJECT, "---\nowner: Anna\npeople: Eve, Dora\n---\n\nProject\n");
    let v = Vault::open(&d).unwrap();
    State::default().refresh(Some(&v), mode, &["Adressbuch".to_string()]);
    (v, d)
}

/// What a frame painted that matters here, in order.
#[derive(Debug, PartialEq)]
pub(crate) enum Painted {
    Text(String, Color32),
    Dot(Color32),
}

pub(crate) fn walk(s: &egui::Shape, out: &mut Vec<Painted>) {
    match s {
        egui::Shape::Text(t) => out.push(Painted::Text(t.galley.job.text.clone(), t.galley.job.sections.first().map_or(Color32::PLACEHOLDER, |s| s.format.color))),
        egui::Shape::Circle(c) => out.push(Painted::Dot(c.fill)),
        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
        _ => {}
    }
}

fn frames(mut draw: impl FnMut(&mut egui::Ui)) -> Vec<Painted> {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut painted = vec![];
    for t in 0..2 {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0))), time: Some(f64::from(t) * 0.05), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| draw(ui));
        });
        out.textures_delta.clear();
        painted.clear();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut painted));
    }
    painted
}

/// The properties card of the note `rel` in the reading view.
fn card(v: &Vault, rel: &str) -> Vec<Painted> {
    let text = v.notes.get(Path::new(rel)).unwrap().text.clone();
    let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
    frames(|ui| {
        reader::show(ui, &text, v, Path::new(rel), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras { properties: PropertiesView::Card, ..Default::default() });
    })
}

fn colour_of(painted: &[Painted], text: &str) -> Color32 {
    painted
        .iter()
        .find_map(|p| match p {
            Painted::Text(t, c) if t == text => Some(*c),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{text:?} is painted: {painted:?}"))
}

fn dots(painted: &[Painted]) -> Vec<Color32> {
    painted.iter().filter_map(|p| if let Painted::Dot(c) = p { Some(*c) } else { None }).collect()
}

fn blue() -> Hue {
    Hue::parse("blue").unwrap()
}

// spec: PPL-014
#[test]
fn ppl_014_the_people_of_a_mail_card_take_the_colour_of_their_person_with_a_dot() {
    let (v, _d) = vault("card-mail", Mode::Auto);
    let p = theme::palette();
    let painted = card(&v, MAIL);
    assert_eq!(colour_of(&painted, "Anna"), blue().text(&p), "the sender takes the colour of the person matched by address");
    assert_eq!(dots(&painted), [blue().surface(&p)], "one dot, before the sender; Dora has no colour and Eve is no person");
    // a person with no colour and an unknown address keep today's colours: a link for a note, plain text otherwise
    assert_eq!(colour_of(&painted, "Dora"), p.link);
    assert_eq!(colour_of(&painted, "Eve"), p.text);
}

// spec: PPL-014
#[test]
fn ppl_014_the_person_keys_of_any_card_are_drawn_person_by_person_and_a_row_with_no_colour_is_unchanged() {
    let (v, _d) = vault("card-keys", Mode::Auto);
    let p = theme::palette();
    let painted = card(&v, PROJECT);
    // `owner: Anna` has a coloured person; `people: Eve, Dora` has none and stays the row it was
    assert_eq!(colour_of(&painted, "Anna"), blue().text(&p));
    assert_eq!(dots(&painted), [blue().surface(&p)]);
    assert!(painted.iter().any(|x| matches!(x, Painted::Text(t, _) if t == "owner:")), "{painted:?}");
    assert!(painted.iter().any(|x| matches!(x, Painted::Text(t, _) if t.contains("Eve") && t.contains("Dora"))), "the row with no coloured person is one text: {painted:?}");
}

// spec: PPL-014, PPL-011
#[test]
fn ppl_014_with_the_colours_off_the_card_is_as_before() {
    let (v, _d) = vault("card-off", Mode::Off);
    let p = theme::palette();
    let painted = card(&v, MAIL);
    assert_eq!(colour_of(&painted, "Anna"), p.link, "a note of a person is a link as before");
    assert!(dots(&painted).is_empty(), "{painted:?}");
}

fn message(from: &str) -> MessageSummary {
    MessageSummary {
        id: 1,
        account: "a".into(),
        folder_id: 1,
        folder: "INBOX".into(),
        uid: 1,
        uidvalidity: 1,
        path: String::new(),
        state: STATE_FULL,
        flags: "\\Seen".into(),
        date: Some(1_794_657_600),
        from: from.into(),
        to: String::new(),
        cc: String::new(),
        subject: "Hello".into(),
        message_id: String::new(),
        size: 1,
        has_attachments: false,
        parsed: true,
        gone_on_server: false,
        missing_file: false,
        pending: None,
    }
}

/// The row of a message in the mail list.
fn row(from: &str, cursor: bool) -> Vec<Painted> {
    let m = message(from);
    frames(|ui| {
        paint_message_row(ui, 0, &m, RowState { cursor, ..Default::default() }, 1_794_657_600, &mut vec![]);
    })
}

// spec: PPL-015
#[test]
fn ppl_015_the_sender_of_a_row_takes_the_colour_of_the_person_matched_by_address_with_a_dot() {
    let (_v, _d) = vault("row", Mode::Auto);
    let p = theme::palette();
    let anna = row(&format!("Anna <{ANNA_MAIL}>"), false);
    assert_eq!(colour_of(&anna, "Anna"), blue().text(&p));
    assert_eq!(dots(&anna), [blue().surface(&p)], "the dot before the name");
    // the address decides, not the name
    let other = row(&format!("Somebody Else <{}>", ANNA_MAIL.to_uppercase()), false);
    assert_eq!(colour_of(&other, "Somebody Else"), blue().text(&p));
    // an unknown sender, and a person with no colour, are drawn as before: no dot, the colour of a read message
    for from in ["Frank <frank@example.org>", "Dora <dora@example.org>", "frank@example.org", ""] {
        let plain = row(from, false);
        assert!(dots(&plain).is_empty(), "{from:?}: {plain:?}");
        assert!(plain.iter().any(|x| matches!(x, Painted::Text(_, c) if *c == p.text)), "{from:?}: {plain:?}");
    }
}

// spec: PPL-015
#[test]
fn ppl_015_the_row_of_the_cursor_keeps_the_text_colour_and_the_dot() {
    let (_v, _d) = vault("row-cursor", Mode::Auto);
    let p = theme::palette();
    let anna = row(&format!("Anna <{ANNA_MAIL}>"), true);
    assert_eq!(colour_of(&anna, "Anna"), p.text, "the name reads on the accent fill as in every row of the cursor");
    assert_eq!(dots(&anna), [blue().surface(&p)]);
}

// spec: PPL-015, PPL-011
#[test]
fn ppl_015_with_the_colours_off_the_row_is_as_before() {
    let (_v, _d) = vault("row-off", Mode::Off);
    let anna = row(&format!("Anna <{ANNA_MAIL}>"), false);
    assert_eq!(colour_of(&anna, "Anna"), theme::palette().text);
    assert!(dots(&anna).is_empty(), "{anna:?}");
}

// spec: PPL-015
#[test]
fn ppl_015_a_long_list_lifts_each_colour_once_per_theme_and_snapshot() {
    let (_v, _d) = vault("row-cache", Mode::Auto);
    let before = views::lifts();
    let m = message(&format!("Anna <{ANNA_MAIL}>"));
    frames(|ui| {
        for i in 0..200 {
            paint_message_row(ui, i, &m, RowState::default(), 1_794_657_600, &mut vec![]);
        }
    });
    assert!(views::lifts() - before <= 2, "the text and the surface of one colour are lifted once for 400 rows: {}", views::lifts() - before);
}

// spec: PPL-015
#[test]
fn ppl_015_the_header_lines_give_each_address_its_person_by_address() {
    let (_v, _d) = vault("header", Mode::Auto);
    let list = views::addresses(&format!("Anna <{ANNA_MAIL}>, \"Eve\" <eve@example.org>, solo@example.org"));
    let shown: Vec<&str> = list.iter().map(|a| a.shown.as_str()).collect();
    assert_eq!(shown[..2], [format!("Anna <{ANNA_MAIL}>").as_str(), "Eve <eve@example.org>"]);
    assert!(shown[2].contains("solo@example.org"), "{shown:?}");
    let coloured: Vec<bool> = list.iter().map(|a| !a.colour.is_none()).collect();
    assert_eq!(coloured, [true, false, false], "only the known person has a colour; the line of the others is drawn as before");
    assert_eq!(list[0].colour.own, Some(blue()));
    assert_eq!(views::of_first_address(&format!("Anna <{ANNA_MAIL}>, x@y.de")), list[0].colour);
    assert!(views::of_first_address("").is_none());
}

// spec: PPL-014, PPL-010
#[test]
fn ppl_014_a_person_of_two_colours_has_a_split_surface() {
    let p = theme::palette();
    let two = super::Colour { own: Some(blue()), group: Hue::parse("red"), auto: None };
    assert_eq!(views::surface(&two), Some(Surface::Split { left: Hue::parse("red").unwrap().surface(&p), right: blue().surface(&p) }));
    assert_eq!(views::text(&two), Some(blue().text(&p)), "the text is the personal colour");
    assert_eq!(views::surface(&super::Colour::default()), None);
    assert_eq!(views::text(&super::Colour::default()), None);
}

// spec: PPL-016
#[test]
fn ppl_016_a_sender_is_a_person_by_matrix_id_else_by_name() {
    let (_v, _d) = vault("sender", Mode::Auto);
    assert_eq!(views::of_sender(ANNA_MATRIX, "whoever").own, Some(blue()), "by the Matrix id, whatever the display name");
    assert_eq!(views::of_sender("@x:example.org", "Anna").own, Some(blue()), "else by the name");
    assert!(views::of_sender("@x:example.org", "Nobody").is_none());
    assert!(views::of_sender("@x:example.org", "").is_none());
}
