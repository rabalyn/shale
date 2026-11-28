//! `<details>` in the reading view (EDIT-188), headless: the title, the body that shows or not, and the click that flips it.

use super::{show, Caches, Extras, ReaderAction, SceneCache};
use crate::vault::Vault;
use eframe::egui::{self, epaint::Shape, Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use std::path::Path;

/// The texts a frame painted with their places, and its labelled widgets.
type Seen = (Vec<(String, Rect)>, Vec<(String, Rect)>);

/// The reading view of a note in a 700 x 500 window, which keeps its state between the frames.
struct Rig {
    _dir: test_dir::TestDir,
    vault: Vault,
    ctx: egui::Context,
    text: String,
    scenes: SceneCache,
    media: crate::media::MediaPlayer,
    time: f64,
    asked: Vec<ReaderAction>,
}

impl Rig {
    fn new(text: &str) -> Rig {
        let dir = test_dir::TestDir::new("details-view");
        crate::userguide::write_demo_vault(&dir).unwrap();
        let vault = Vault::open(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        ctx.enable_accesskit();
        let mut rig = Rig { _dir: dir, vault, ctx, text: text.to_string(), scenes: SceneCache::default(), media: crate::media::MediaPlayer::default(), time: 0.0, asked: vec![] };
        rig.frames(3);
        rig
    }

    /// One frame: the texts it painted with their places, and the labelled widgets.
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
        let mut texts = Vec::new();
        fn walk(s: &Shape, texts: &mut Vec<(String, Rect)>) {
            match s {
                Shape::Text(t) => texts.push((t.galley.job.text.clone(), Rect::from_min_size(t.pos, t.galley.size()))),
                Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        let mut buttons = Vec::new();
        if let Some(tree) = out.platform_output.accesskit_update.take() {
            for (_, n) in tree.nodes.iter() {
                if let (Some(label), Some(b)) = (n.label(), n.bounds()) {
                    buttons.push((label.to_string(), Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32))));
                }
            }
        }
        (texts, buttons)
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
}

fn shows(texts: &[(String, Rect)], text: &str) -> bool {
    texts.iter().any(|(t, _)| t == text)
}

// spec: EDIT-188
#[test]
fn edit_188_a_details_block_shows_its_title_and_a_body_that_starts_closed_unless_it_is_open() {
    let mut rig = Rig::new("before\n\n<details>\n<summary>Closed one</summary>\n\nhidden body\n</details>\n\n<details open>\n<summary>Open one</summary>\n\nshown body\n</details>\n\nafter\n");
    let (texts, buttons) = rig.frames(2);
    for t in ["before", "Closed one", "Open one", "shown body", "after"] {
        assert!(shows(&texts, t), "{t:?} in {texts:?}");
    }
    assert!(!shows(&texts, "hidden body"), "a block without `open` starts closed");
    assert!(!texts.iter().any(|(t, _)| t.contains('<')), "no tag is shown: {texts:?}");
    assert!(buttons.iter().any(|(l, _)| l == "Closed one") && buttons.iter().any(|(l, _)| l == "Open one"), "a chevron for each: {buttons:?}");
}

// spec: EDIT-188
#[test]
fn edit_188_a_click_on_the_chevron_opens_and_closes_the_block_without_writing_the_note() {
    let mut rig = Rig::new("<details>\n<summary>Title</summary>\n\nsecret\n</details>\n");
    let (_, buttons) = rig.frames(2);
    let chevron = buttons.iter().find(|(l, _)| l == "Title").unwrap().1.center();
    let (texts, _) = rig.click(chevron);
    assert!(shows(&texts, "secret"), "opened: {texts:?}");
    let (_, buttons) = rig.frames(2);
    let chevron = buttons.iter().find(|(l, _)| l == "Title").unwrap().1.center();
    let (texts, _) = rig.click(chevron);
    assert!(!shows(&texts, "secret"), "closed again");
    assert!(rig.asked.is_empty(), "the note is not written");
}

// spec: EDIT-188
#[test]
fn edit_188_blocks_nest_and_one_that_is_never_closed_is_plain_text() {
    let text = "<details open>\n<summary>Outer</summary>\n\n<details open>\n<summary>Inner</summary>\n\ndeep text\n</details>\n\nouter text\n</details>\n";
    let (texts, buttons) = Rig::new(text).frames(2);
    assert!(shows(&texts, "Outer") && shows(&texts, "Inner") && shows(&texts, "deep text") && shows(&texts, "outer text"), "{texts:?}");
    assert!(buttons.iter().any(|(l, _)| l == "Outer") && buttons.iter().any(|(l, _)| l == "Inner"));
    let (texts, buttons) = Rig::new("<details>\n<summary>Open end</summary>\nbody\n").frames(2);
    assert!(shows(&texts, "body") && !buttons.iter().any(|(l, _)| l == "Open end"), "no chevron: {buttons:?}");
}
