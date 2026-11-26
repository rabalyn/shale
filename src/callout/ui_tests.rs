//! Callouts in the reading view (EDIT-159), headless: the box, the colours of the type, the title,
//! the body with its nesting, and the clicks and keys that fold. What a click writes into the note
//! is tested in the whole window (`app/callout_ui_tests.rs`).

use super::palette::tokens;
use super::Kind;
use crate::reader::{show, Caches, Extras, ReaderAction, SceneCache};
use crate::vault::Vault;
use eframe::egui::{self, epaint::Shape, Color32, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use std::path::Path;

/// What a frame painted: the texts with their places, the filled rectangles, the colours of the strokes
/// (the icons), and the labelled widgets.
struct Seen {
    texts: Vec<(String, Rect)>,
    fills: Vec<(Rect, Color32)>,
    strokes: Vec<Color32>,
    buttons: Vec<(String, Rect)>,
}

impl Seen {
    fn shows(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t == text)
    }

    fn text(&self, text: &str) -> Rect {
        self.texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("no {text:?}: {:?}", self.texts)).1
    }

    fn button(&self, label: &str) -> Option<Rect> {
        self.buttons.iter().find(|(l, _)| l == label).map(|(_, r)| *r)
    }

    fn filled(&self, colour: Color32) -> bool {
        self.fills.iter().any(|(_, c)| *c == colour)
    }
}

/// The reading view of a note in a 700 x 500 window, which keeps its state between the frames.
struct Rig {
    _dir: test_dir::TestDir,
    vault: Vault,
    ctx: egui::Context,
    text: String,
    scenes: SceneCache,
    media: crate::media::MediaPlayer,
    time: f64,
    /// what the frames asked the note for
    asked: Vec<ReaderAction>,
}

impl Rig {
    fn new(text: &str) -> Rig {
        let dir = test_dir::TestDir::new("callout-view");
        crate::userguide::write_demo_vault(&dir).unwrap();
        let vault = Vault::open(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        ctx.enable_accesskit();
        let mut rig = Rig { _dir: dir, vault, ctx, text: text.to_string(), scenes: SceneCache::default(), media: crate::media::MediaPlayer::default(), time: 0.0, asked: vec![] };
        rig.frames(3);
        rig
    }

    fn frame(&mut self, events: Vec<Event>) -> Seen {
        self.time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(700.0, 500.0))), time: Some(self.time), events, ..Default::default() };
        let (text, vault) = (self.text.clone(), &self.vault);
        let (scenes, media) = (&mut self.scenes, &self.media);
        let mut asked = None;
        let mut out = self.ctx.run_ui(raw, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                asked = show(ui, &text, vault, Path::new("Welcome.md"), &mut Caches { scenes, media }, (15.0, true), &Extras::default());
            });
        });
        self.asked.extend(asked);
        out.textures_delta.clear();
        let mut seen = Seen { texts: vec![], fills: vec![], strokes: vec![], buttons: vec![] };
        fn walk(s: &Shape, seen: &mut Seen) {
            match s {
                Shape::Text(t) => seen.texts.push((t.galley.job.text.clone(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
                Shape::Rect(r) if r.fill != Color32::TRANSPARENT => seen.fills.push((r.rect, r.fill)),
                Shape::Path(p) => {
                    if let egui::epaint::ColorMode::Solid(c) = p.stroke.color {
                        seen.strokes.push(c);
                    }
                }
                Shape::Circle(c) => seen.strokes.push(c.fill),
                Shape::Vec(v) => v.iter().for_each(|s| walk(s, seen)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut seen));
        if let Some(tree) = out.platform_output.accesskit_update.take() {
            for (_, n) in tree.nodes.iter() {
                if let (Some(label), Some(b)) = (n.label(), n.bounds()) {
                    seen.buttons.push((label.to_string(), Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32))));
                }
            }
        }
        seen
    }

    fn frames(&mut self, n: usize) -> Seen {
        let mut last = self.frame(vec![]);
        for _ in 1..n {
            last = self.frame(vec![]);
        }
        last
    }

    fn click(&mut self, at: Pos2) -> Seen {
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frames(3)
    }

    fn key(&mut self, key: Key) -> Seen {
        self.frame(vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        self.frame(vec![Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
        self.frames(2)
    }

    /// The fold marks written asked for so far, each as the character of the note at its place and the mark asked for.
    fn marks(&self) -> Vec<(char, crate::callout::Fold)> {
        self.asked
            .iter()
            .filter_map(|a| match a {
                ReaderAction::ToggleCallout { offset, to } => Some((self.text[*offset..].chars().next().unwrap(), *to)),
                _ => None,
            })
            .collect()
    }
}

const THREE: &str = "> [!note]- Closed\n> hidden body\n\n> [!note]+ Open\n> shown body\n\n> [!note] Plain\n> plain body\n";

// spec: EDIT-159, CFG-085, EDIT-161
#[test]
fn edit_159_a_callout_is_one_box_in_the_colours_of_its_type_with_its_icon_title_and_body() {
    let mut rig = Rig::new("> [!warning] Careful\n> Mind the **gap**\n> > [!tip] Inner\n> > deep\n");
    let seen = rig.frames(2);
    let p = crate::theme::palette();
    for kind in [Kind::Warning, Kind::Tip] {
        let t = tokens(&p, kind);
        assert!(seen.filled(t.tint), "{kind:?}: the tint of the box");
        assert!(seen.filled(t.bar), "{kind:?}: the bar at the left");
        assert!(seen.strokes.contains(&t.bar), "{kind:?}: the icon in the colour of the bar");
    }
    for text in ["Careful", "Mind the gap", "Inner", "deep"] {
        assert!(seen.shows(text), "{text:?} in {:?}", seen.texts);
    }
    let (outer, inner) = (seen.text("Careful"), seen.text("Inner"));
    assert!(inner.min.x > outer.min.x + 8.0 && inner.min.y > outer.min.y, "the nested box is inside the body of the outer one");
    assert!(!seen.shows("[!warning] Careful") && !seen.shows("> Mind the gap"), "no marker and no quote marks");
}

// spec: EDIT-159, EDIT-158
#[test]
fn edit_159_no_title_shows_the_name_of_the_type_in_the_language_of_the_note() {
    let seen = Rig::new("> [!tip]\n> body\n").frames(2);
    assert!(seen.shows("Tip"), "{:?}", seen.texts);
    let seen = Rig::new("---\nlanguage: de\n---\n> [!tip]\n> body\n").frames(2);
    assert!(seen.shows("Tipp"), "{:?}", seen.texts);
    let seen = Rig::new("> [!whatever]\n> body\n").frames(2);
    assert!(seen.shows("Note"), "an unknown type is a note");
    assert!(seen.filled(tokens(&crate::theme::palette(), Kind::Note).tint));
}

// spec: EDIT-159, EDIT-158
#[test]
fn edit_159_a_carousel_without_an_image_line_is_a_note_callout() {
    let seen = Rig::new("> [!carousel] Pictures\n> just text\n").frames(2);
    assert!(seen.shows("Pictures") && seen.shows("just text"));
    assert!(seen.filled(tokens(&crate::theme::palette(), Kind::Note).tint));
}

// spec: EDIT-159
#[test]
fn edit_159_the_mark_says_whether_the_body_shows_and_only_a_marked_callout_can_fold() {
    let mut rig = Rig::new(THREE);
    let seen = rig.frames(2);
    assert!(!seen.shows("hidden body"), "- starts closed: only the title shows");
    assert!(seen.shows("shown body") && seen.shows("plain body"));
    assert!(seen.button("Closed").is_some() && seen.button("Open").is_some(), "a marked callout has a button on its title");
    assert!(seen.button("Plain").is_none(), "no mark: it cannot fold");
    let plain = seen.text("Plain");
    let after = rig.click(plain.center());
    assert!(rig.asked.is_empty(), "a click on a title with no mark does nothing");
    assert!(after.shows("plain body"));
}

// spec: EDIT-159
#[test]
fn edit_159_a_click_on_the_title_asks_for_the_other_mark_and_the_box_follows_at_once() {
    let mut rig = Rig::new(THREE);
    let seen = rig.frames(2);
    let seen = rig.click(seen.button("Closed").unwrap().center());
    assert_eq!(rig.marks(), vec![('-', crate::callout::Fold::Open)], "the closed callout asks for +");
    assert!(seen.shows("hidden body"), "the body shows although the note is not written here");
    let seen = rig.click(seen.button("Closed").unwrap().center());
    assert_eq!(rig.marks().len(), 2);
    assert_eq!(rig.marks()[1].1, crate::callout::Fold::Closed, "the box was open in the view, so the next click closes it");
    assert!(!seen.shows("hidden body"));
    // the open one closes
    let seen = rig.click(seen.button("Open").unwrap().center());
    assert_eq!(rig.marks()[2], ('+', crate::callout::Fold::Closed));
    assert!(!seen.shows("shown body"));
}

// spec: EDIT-159
#[test]
fn edit_159_the_title_takes_the_focus_and_enter_and_space_fold_it() {
    let mut rig = Rig::new("> [!note]- Closed\n> hidden body\n");
    rig.key(Key::Tab);
    let seen = rig.key(Key::Enter);
    assert_eq!(rig.marks(), vec![('-', crate::callout::Fold::Open)], "Enter on the focused title");
    assert!(seen.shows("hidden body"));
    let seen = rig.key(Key::Space);
    assert_eq!(rig.marks().len(), 2, "Space too");
    assert!(!seen.shows("hidden body"));
}

// spec: EDIT-159
#[test]
fn edit_159_a_callout_inside_a_callout_and_a_task_in_its_body_tell_the_offsets_of_the_note() {
    let text = "> [!note] Outer\n> - [ ] job\n> > [!tip]- Inner\n> > hidden\n";
    let mut rig = Rig::new(text);
    let seen = rig.frames(2);
    rig.click(seen.button("Inner").unwrap().center());
    assert_eq!(rig.marks(), vec![('-', crate::callout::Fold::Open)], "the mark of the inner callout, in the note");
    let ReaderAction::ToggleCallout { offset, .. } = &rig.asked[0] else { panic!("a fold") };
    assert_eq!(*offset, text.find("tip]-").unwrap() + 4);
    // the checkbox is left of the text of the task
    let job = seen.text("job");
    rig.click(Pos2::new(job.min.x - 10.0, job.center().y));
    let task = rig.asked.iter().find_map(|a| match a {
        ReaderAction::ToggleTask(o) => Some(*o),
        _ => None,
    });
    assert_eq!(task, Some(text.find("[ ]").unwrap() + 1), "the check of the task, in the note");
}

// spec: EDIT-162, EDIT-159
#[test]
fn edit_162_the_reading_view_draws_a_custom_type_in_its_colour_with_its_name_and_icon() {
    use super::custom::{set, test_lock, CustomType};
    let _g = test_lock();
    set(&[CustomType { name: "idea".into(), colour: "#e0a030".into(), icon: "tip".into(), aliases: vec!["lightbulb".into()] }]);
    let mut rig = Rig::new("> [!lightbulb]\n> shiny\n\n> [!idea]- Mine\n> hidden\n");
    let seen = rig.frames(2);
    let t = tokens(&crate::theme::palette(), Kind::Custom(0));
    assert!(seen.filled(t.tint) && seen.filled(t.bar) && seen.strokes.contains(&t.bar), "the box, the bar and the icon in the colour of the table");
    assert!(seen.shows("Idea") && seen.shows("shiny") && seen.shows("Mine"), "{:?}", seen.texts);
    assert!(!seen.shows("hidden"), "a custom type folds by its mark like any other");
    assert!(seen.button("Mine").is_some(), "it is foldable");
    set(&[]);
}
