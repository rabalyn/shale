//! The highlighted row of a long list after `[[` stays in sight while the keys go down and up it, with Shale's own style, a larger font and a zoom, with and
//! without a picture and a Download button in the rows (#1626). The rows and the list are read from what was painted, not from the list's arithmetic.

use super::tests::{vault_for_tests, Harness};
use super::*;
use crate::dms::client::Page;
use crate::dms::completion::{Backend, Row as Document};
use crate::link_file::Download;
use crate::link_prefix::{self, Listing, Row, Source};
use egui::epaint::ClippedShape;
use egui::Event;
use std::sync::Arc;

const REL: &str = "Start here.md";
const ROWS: usize = 30;
/// The font sizes and zoom factors the lists are looked at with.
const LOOKS: [(f32, f32); 3] = [(crate::fonts::UI_SIZE, 1.0), (24.0, 1.0), (crate::fonts::UI_SIZE, 1.6)];

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

struct Many {
    pictured: bool,
    downloads: bool,
}

impl Source for Many {
    fn list(&self, _typed: &str) -> Listing {
        let rows = (0..ROWS)
            .map(|i| {
                let download = (self.downloads && i % 2 == 0).then(|| Download { account: "a".into(), url: format!("https://files.example.test/{i}"), title: format!("Item {i:02}.pdf") });
                Row {
                    label: format!("Item {i:02}"),
                    detail: "a detail long enough to be cut to the width of the list, and more of it".into(),
                    link: link_prefix::markdown_link(&format!("Item {i:02}"), &format!("https://forge.example.test/{i}")),
                    download,
                }
            })
            .collect();
        Listing { header: "Test many".into(), rows, hint: None }
    }

    fn revision(&self) -> u64 {
        0
    }

    fn rest(&self) -> crate::link_pages::Rest {
        crate::link_pages::Rest::All
    }

    fn pictured(&self) -> bool {
        self.pictured
    }
}

/// An editor with the keyboard, Shale's style, a font of `size` points and the window zoomed by `zoom`.
struct Fx {
    ed: NoteEditor,
    h: Harness,
    v: Vault,
    _dir: test_dir::TestDir,
    text: String,
}

impl Fx {
    fn new(tag: &str, (size, zoom): (f32, f32)) -> Fx {
        let (v, dir) = vault_for_tests(tag);
        let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
        ed.request_focus = true;
        let h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        crate::theme::apply(&h.ctx);
        crate::theme::set_text_styles(&h.ctx, &crate::fonts::AreaFont::shale(size));
        h.ctx.set_zoom_factor(zoom);
        let mut fx = Fx { ed, h, v, _dir: dir, text: String::new() };
        fx.frame(vec![]);
        fx.frame(vec![]);
        fx
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<ClippedShape> {
        self.h.frame_shapes(&mut self.ed, &mut self.text, &self.v, Path::new(REL), events).2
    }
}

/// Every filled rectangle and every text of the frame, with what it was cut to.
fn walk<'a>(shape: &'a egui::Shape, clip: Rect, out: &mut Vec<(&'a egui::Shape, Rect)>) {
    match shape {
        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
        s => out.push((s, clip)),
    }
}

/// The painted background of the row `label`, which is the chosen one, and the part of the screen it is cut to (the list's rows).
fn chosen_row(ctx: &egui::Context, shapes: &[ClippedShape], label: &str) -> Option<(Rect, Rect)> {
    let fill = ctx.global_style().visuals.selection.bg_fill;
    let mut all = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, c.clip_rect, &mut all));
    let words = all.iter().find_map(|(s, _)| match s {
        egui::Shape::Text(t) if t.galley.job.text.starts_with(label) => Some(t.visual_bounding_rect()),
        _ => None,
    })?;
    all.iter().find_map(|(s, clip)| match s {
        egui::Shape::Rect(r) if r.fill == fill && r.rect.contains(words.center()) => Some((r.rect, *clip)),
        _ => None,
    })
}

/// The words painted in the frame, for a failure.
fn drawn(shapes: &[ClippedShape]) -> Vec<String> {
    let mut all = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, c.clip_rect, &mut all));
    all.iter()
        .filter_map(|(s, _)| match s {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect()
}

/// Goes down past the last row and up past the first; after every step the chosen row lies wholly inside the list's rows, and every chosen row is as high.
fn walk_the_list(fx: &mut Fx, chosen: impl Fn(&NoteEditor) -> String, what: &str) {
    let mut height = None;
    let steps = std::iter::repeat_n(Key::ArrowDown, ROWS + 3).chain(std::iter::repeat_n(Key::ArrowUp, ROWS + 6));
    for (step, k) in steps.enumerate() {
        fx.frame(vec![key(k)]);
        let shapes = fx.frame(vec![]);
        let label = chosen(&fx.ed);
        let (row, clip) = chosen_row(&fx.h.ctx, &shapes, &label).unwrap_or_else(|| panic!("{what}, step {step}: the row {label} is not drawn: {:?}", drawn(&shapes)));
        assert!(row.top() >= clip.top() - 0.5 && row.bottom() <= clip.bottom() + 0.5, "{what}, step {step}: the row {label} {row:?} is not wholly in the list {clip:?}");
        let high = *height.get_or_insert(row.height());
        assert!((row.height() - high).abs() < 0.5, "{what}, step {step}: the row {label} is {} high, the others {high}", row.height());
    }
}

// spec: EXT-463, EXT-465
#[test]
fn ext_463_the_chosen_row_of_a_long_list_of_an_add_on_stays_in_sight_with_every_font_and_zoom() {
    for (n, look) in LOOKS.into_iter().enumerate() {
        for (pictured, downloads) in [(false, false), (false, true), (true, false), (true, true)] {
            let tag = format!("rows-{n}-{pictured}-{downloads}");
            let prefix = format!("rw{n}{}{}", u8::from(pictured), u8::from(downloads));
            link_prefix::register(&tag, link_prefix::Shown { name: "Test many", icon: "test" }, &prefix, None, Arc::new(Many { pictured, downloads }));
            let mut fx = Fx::new(&tag, look);
            fx.frame(vec![Event::Text(format!("[[{prefix} x"))]);
            fx.frame(vec![]);
            assert!(fx.ed.assist.ext.open, "{look:?}");
            // (a list that just opened fades in)
            (0..30).for_each(|_| drop(fx.frame(vec![])));
            walk_the_list(&mut fx, |ed| ed.assist.ext.rows().nth(ed.assist.ext.sel).unwrap().label.clone(), &format!("font {} zoom {} pictured {pictured} downloads {downloads}", look.0, look.1));
            link_prefix::unregister(&tag);
        }
    }
}

// spec: DMS-065, EXT-463, EXT-465
#[test]
fn dms_065_the_chosen_row_of_a_long_list_of_documents_stays_in_sight_with_every_font_and_zoom() {
    for (n, look) in LOOKS.into_iter().enumerate() {
        let backend: Backend = Arc::new(|_, _| Ok(Page { items: (1..=ROWS as u64).map(|i| Document { id: i, title: format!("Document {i:02}"), detail: "a detail".into() }).collect(), more: false }));
        let mut fx = Fx::new(&format!("rows-dms-{n}"), look);
        fx.ed.assist.dms.set_server("https://paperless.example", "d", backend);
        fx.frame(vec![Event::Text("[[d doc".into())]);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while fx.ed.assist.dms.rows.is_empty() {
            assert!(std::time::Instant::now() < end, "no rows came");
            fx.frame(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        (0..30).for_each(|_| drop(fx.frame(vec![])));
        walk_the_list(&mut fx, |ed| ed.assist.dms.rows[ed.assist.dms.sel].title.clone(), &format!("font {} zoom {}", look.0, look.1));
    }
}
