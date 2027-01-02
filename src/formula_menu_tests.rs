//! The right-click menu on a formula (EDIT-151): the pictures of Copy as image, where the menu opens in the
//! editor's preview, the reading view and table cells, and what its three items do.

use crate::app::{Modal, Options, ShaleApp};
use crate::formula_menu::{self, Choice, Hit, Image};
use crate::ui_test_support::Headless;
use eframe::egui::{self, epaint::Shape, PointerButton, Pos2, Rect};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------- the pure parts

fn clear(img: &Image) -> usize {
    img.rgba.chunks(4).filter(|p| p[3] == 0).count()
}

// spec: EDIT-151
#[test]
fn edit_151_the_image_is_four_times_the_16_px_layout_with_black_ink_and_a_transparent_background_on_a_light_theme() {
    let img = formula_menu::image("x^2 + 1", false, false).unwrap();
    let f = crate::math::typeset("x^2 + 1", crate::math::svg::SIZE, false).unwrap();
    let mask = crate::math::raster::rasterise(&f.layout, formula_menu::IMAGE_SCALE);
    assert_eq!(mask.scale, 4.0, "the size of a formula SVG, four times");
    assert_eq!((img.width, img.height), (mask.width, mask.height));
    assert_eq!(img.rgba.len(), img.width * img.height * 4);
    assert!(img.width > 4 * (f.layout.width as usize), "at least four pixels to a point: {} for {}", img.width, f.layout.width);
    assert!(img.rgba.chunks(4).all(|p| p[..3] == [0, 0, 0]), "the ink is black wherever there is any");
    assert!(img.rgba.chunks(4).any(|p| p[3] == 255), "there is solid ink");
    assert!(clear(&img) > img.width, "and nothing around it: the corner is transparent");
    assert_eq!(&img.rgba[..4], &[0, 0, 0, 0]);
}

// spec: EDIT-151
#[test]
fn edit_151_the_image_has_a_white_background_on_a_dark_theme() {
    let light = formula_menu::image("\\frac{a}{b}", true, false).unwrap();
    let dark = formula_menu::image("\\frac{a}{b}", true, true).unwrap();
    assert_eq!((dark.width, dark.height), (light.width, light.height), "the same picture");
    assert_eq!(clear(&dark), 0, "no transparent pixel");
    assert_eq!(&dark.rgba[..4], &[255, 255, 255, 255], "white around the formula");
    assert!(dark.rgba.chunks(4).any(|p| p[..3] == [0, 0, 0]), "black ink on it");
    // the ink is the same: where the light picture has coverage a, the dark one is white less a
    for (l, d) in light.rgba.chunks(4).zip(dark.rgba.chunks(4)) {
        assert_eq!(d[0], 255 - l[3]);
    }
}

// spec: EDIT-151, EDIT-049
#[test]
fn edit_151_a_formula_that_does_not_typeset_has_no_image_and_says_why() {
    let why = formula_menu::image("\\frac{a}", false, false).unwrap_err();
    assert!(!why.is_empty());
    let hit = Hit::new("$\\frac{a}$", "\\frac{a}", false, false, 0..10, 0);
    assert_eq!(hit.error.as_deref(), Some(why.as_str()), "the menu disables the item with this reason");
    assert!(Hit::new("$x$", "x", false, false, 0..3, 0).error.is_none());
}

// spec: EDIT-151
#[test]
fn edit_151_copy_as_text_is_the_tex_with_its_delimiters_and_for_an_svg_those_of_its_display_flag() {
    let written = Hit::new("$$\\sum_k k$$", "\\sum_k k", true, false, 0..12, 0);
    assert_eq!(written.text, "$$\\sum_k k$$");
    let fence = Hit::new("```math\nx\n```", "x", true, false, 0..13, 0);
    assert_eq!(fence.text, "```math\nx\n```", "as it is written");
    assert_eq!(Hit::new("![[a.svg]]", " x^2 ", false, true, 0..10, 0).text, "$x^2$");
    assert_eq!(Hit::new("![[a.svg]]", "x^2", true, true, 0..10, 0).text, "$$x^2$$");
    assert_eq!(formula_menu::delimited("a", false), "$a$");
}

// spec: EDIT-151
#[test]
fn edit_151_a_hit_is_found_in_its_region_by_its_source_and_place() {
    let text = "$a$ and $b$ and $a$ and $a$";
    let all = 0..text.len();
    assert_eq!(formula_menu::locate(text, &all, "$a$", 0), Some(0..3));
    assert_eq!(formula_menu::locate(text, &all, "$a$", 1), Some(16..19));
    assert_eq!(formula_menu::locate(text, &all, "$a$", 2), Some(24..27));
    assert_eq!(formula_menu::locate(text, &all, "$a$", 3), None);
    assert_eq!(formula_menu::locate(text, &(10..text.len()), "$a$", 0), Some(16..19), "only in its region");
    assert_eq!(formula_menu::locate(text, &(0..1000), "$b$", 0), Some(8..11), "a region past the end is cut");
    assert_eq!(formula_menu::locate("é$x$", &(1..5), "$x$", 0), None, "not on a char boundary: nothing, no panic");
}

// ---------------------------------------------------------------- in the window

/// Where Copy as image puts its picture in these tests.
#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Image>>>);

impl formula_menu::Clipboard for Recorder {
    fn set_image(&mut self, image: &Image) -> Result<(), String> {
        self.0.lock().unwrap().push(image.clone());
        Ok(())
    }
}

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
    images: Recorder,
}

fn pictures(shapes: &[egui::epaint::ClippedShape]) -> Vec<Rect> {
    fn walk(s: &Shape, out: &mut Vec<Rect>) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            Shape::Mesh(m) if m.texture_id != egui::TextureId::default() => out.push(m.calc_bounds()),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out.sort_by(|a, b| (a.min.y, a.min.x).partial_cmp(&(b.min.y, b.min.x)).unwrap());
    out
}

fn svg(tex: &str, display: bool) -> Vec<u8> {
    crate::math::svg::write(tex, display, "A.md").unwrap()
}

impl W {
    fn new(tag: &str, note: &str, reading: bool) -> W {
        let dir = test_dir::TestDir::new(&format!("formula-menu-{tag}"));
        std::fs::write(dir.join("A.md"), note).unwrap();
        std::fs::write(dir.join("B.md"), "Inside $x^2$ the other note.\n").unwrap();
        std::fs::write(dir.join("fx.svg"), svg("x^2+1", false)).unwrap();
        std::fs::write(dir.join("fy.svg"), svg("\\frac{a}{b}", true)).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.cfg.cursor_blink = false;
        app.cfg.live_preview = true;
        app.open(Path::new("A.md"), false);
        let images = Recorder::default();
        app.formula_clipboard = Box::new(images.clone());
        let mut w = W { app, hl: Headless::new_held(), _dir: dir, images };
        w.hl.frames(&mut w.app, 4);
        if reading {
            let active = w.app.tabbar.active;
            w.app.tabbar.tabs[active].reading = true;
        }
        w.hl.frames(&mut w.app, 4);
        w
    }

    /// The pictures of the formulas on the screen, from the top.
    fn look(&mut self) -> Vec<Rect> {
        let out = self.hl.frame(&mut self.app, vec![]);
        pictures(&out.shapes)
    }

    /// The items of the menu that is open: label, whether it is disabled and where it is.
    fn items(&mut self) -> Vec<(String, bool, Rect)> {
        self.hl.ctx().enable_accesskit();
        let mut out = self.hl.frame(&mut self.app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        let mut items: Vec<(String, bool, Rect)> = tree
            .nodes
            .iter()
            .filter(|(_, n)| matches!(n.label(), Some(l) if [formula_menu::COPY_TEXT, formula_menu::COPY_IMAGE, formula_menu::EDIT].contains(&l)))
            .filter_map(|(_, n)| n.bounds().map(|b| (n.label().unwrap().to_string(), n.is_disabled(), Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32)))))
            .collect();
        items.sort_by(|a, b| a.2.min.y.partial_cmp(&b.2.min.y).unwrap());
        items
    }

    fn right_click(&mut self, p: Pos2) {
        self.hl.click(&mut self.app, p, PointerButton::Secondary);
    }

    /// Click the item `label` of the open menu; the texts that were copied meanwhile.
    fn choose(&mut self, label: &str) -> Vec<String> {
        let at = self.items().into_iter().find(|i| i.0 == label).unwrap_or_else(|| panic!("no {label:?} in the menu")).2.center();
        let mut copied = Vec::new();
        let steps = [vec![egui::Event::PointerMoved(at)], vec![Headless::button(at, PointerButton::Primary, true)], vec![Headless::button(at, PointerButton::Primary, false)], vec![], vec![]];
        for events in steps {
            let out = self.hl.frame(&mut self.app, events);
            copied.extend(out.platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(s) = c { Some(s.clone()) } else { None }));
        }
        copied
    }

    fn builder_tex(&self) -> Option<String> {
        match &self.app.modal {
            Some(Modal::Formula(f)) => Some(f.tex.clone()),
            _ => None,
        }
    }
}

const NOTE: &str = "Before $x^2 + 1$ after, and ![[fx.svg]] inline.\n\n$$\\sum_{k=1}^n k$$\n\n![[fy.svg]]\n\n| Name | Formula |\n|---|---|\n| one | $a + b$ |\n\nPlain words stay plain.\n";

/// The text that each picture of `NOTE` is expected to copy, from the top.
const COPIED: [&str; 5] = ["$x^2 + 1$", "$x^2+1$", "$$\\sum_{k=1}^n k$$", "$$\\frac{a}{b}$$", "$a + b$"];

fn menu_opens_on_every_formula(reading: bool, tag: &str) {
    let mut w = W::new(tag, NOTE, reading);
    let pics = w.look();
    assert_eq!(pics.len(), COPIED.len(), "an inline formula, an inline SVG, two display ones and a cell: {pics:?}");
    assert!(w.items().is_empty(), "no menu until a right click");
    for (n, want) in COPIED.iter().enumerate() {
        // a window of its own for each: a right click in the editor moves the cursor, and its line shows its text
        let mut w = W::new(&format!("{tag}-{n}"), NOTE, reading);
        let p = w.look()[n].center();
        w.right_click(p);
        let items: Vec<String> = w.items().into_iter().map(|i| i.0).collect();
        assert_eq!(items, [formula_menu::COPY_TEXT, formula_menu::COPY_IMAGE, formula_menu::EDIT], "the menu on formula {n}");
        assert_eq!(w.choose(formula_menu::COPY_TEXT), [want.to_string()], "formula {n}");
        assert!(w.items().is_empty(), "choosing an item closes the menu");
    }
}

// spec: EDIT-151
#[test]
fn edit_151_the_reading_view_opens_the_menu_on_inline_and_display_formulas_svgs_and_cells() {
    menu_opens_on_every_formula(true, "reading");
}

// spec: EDIT-151
#[test]
fn edit_151_the_editor_preview_opens_the_menu_on_inline_and_display_formulas_svgs_and_cells() {
    menu_opens_on_every_formula(false, "editor");
}

fn right_click_elsewhere_opens_nothing(reading: bool, tag: &str) {
    let mut w = W::new(tag, NOTE, reading);
    w.hl.frames(&mut w.app, 2);
    let pics = w.look();
    let text_row = |w: &mut W, needle: &str| {
        let out = w.hl.frame(&mut w.app, vec![]);
        let mut found = None;
        fn walk(s: &Shape, needle: &str, out: &mut Option<Rect>) {
            match s {
                Shape::Text(t) if t.galley.job.text.contains(needle) => *out = Some(t.visual_bounding_rect()),
                Shape::Vec(v) => v.iter().for_each(|s| walk(s, needle, out)),
                _ => {}
            }
        }
        out.shapes.iter().for_each(|c| walk(&c.shape, needle, &mut found));
        found.unwrap_or_else(|| panic!("no text {needle:?}"))
    };
    let plain = text_row(&mut w, "Plain words");
    w.right_click(Pos2::new(plain.min.x + 20.0, plain.center().y));
    assert!(w.items().is_empty(), "plain text");
    // next to a formula, on the same line but not on it
    let before = text_row(&mut w, "Before");
    w.right_click(Pos2::new(before.min.x + 6.0, before.center().y));
    assert!(w.items().is_empty(), "the words before a formula");
    // the header of the table
    w.right_click(Pos2::new(pics[4].min.x - 60.0, pics[4].center().y));
    assert!(w.items().is_empty(), "another cell");
}

// spec: EDIT-151
#[test]
fn edit_151_a_right_click_elsewhere_in_the_reading_view_opens_nothing() {
    right_click_elsewhere_opens_nothing(true, "else-reading");
}

// spec: EDIT-151
#[test]
fn edit_151_a_right_click_elsewhere_in_the_editor_opens_nothing_new() {
    right_click_elsewhere_opens_nothing(false, "else-editor");
}

// spec: EDIT-151
#[test]
fn edit_151_the_menu_closes_on_a_click_elsewhere_and_on_escape() {
    let mut w = W::new("closes", NOTE, true);
    let p = w.look()[0].center();
    w.right_click(p);
    assert_eq!(w.items().len(), 3);
    w.hl.click(&mut w.app, Pos2::new(1200.0, 800.0), PointerButton::Primary);
    assert!(w.items().is_empty(), "a click elsewhere");
    w.right_click(p);
    assert_eq!(w.items().len(), 3);
    w.hl.frame(&mut w.app, vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
    assert!(w.items().is_empty(), "Escape");
}

fn copy_as_image(reading: bool, tag: &str) {
    let dark = crate::theme::palette().dark;
    // an inline formula, and the display SVG, which is made with its display flag
    for (n, tex, display) in [(0, "x^2 + 1", false), (3, "\\frac{a}{b}", true)] {
        let mut w = W::new(&format!("{tag}-{n}"), NOTE, reading);
        let p = w.look()[n].center();
        w.right_click(p);
        w.choose(formula_menu::COPY_IMAGE);
        let got = w.images.0.lock().unwrap().last().cloned().expect("a picture was put on the clipboard");
        assert_eq!(got, formula_menu::image(tex, display, dark).unwrap(), "formula {n}");
        assert_eq!(w.images.0.lock().unwrap().len(), 1);
    }
}

// spec: EDIT-151
#[test]
fn edit_151_copy_as_image_puts_the_picture_on_the_clipboard_in_the_reading_view_and_the_editor() {
    copy_as_image(true, "image-reading");
    copy_as_image(false, "image-editor");
}

/// The middle of the glyph `chr` in the row of the painted text that holds `row_has`.
fn glyph_at(w: &mut W, row_has: &str, chr: char) -> Pos2 {
    fn walk(s: &Shape, row_has: &str, chr: char, out: &mut Option<Pos2>) {
        match s {
            Shape::Text(t) => {
                for row in &t.galley.rows {
                    let line: String = row.row.glyphs.iter().map(|g| g.chr).collect();
                    if line.contains(row_has) {
                        if let Some(g) = row.row.glyphs.iter().find(|g| g.chr == chr && g.font_height > 2.0) {
                            *out = Some(t.pos + row.pos.to_vec2() + egui::vec2(g.pos.x + g.advance_width / 2.0, row.row.size.y / 2.0));
                        }
                    }
                }
            }
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, row_has, chr, out)),
            _ => {}
        }
    }
    let out = w.hl.frame(&mut w.app, vec![]);
    let mut found = None;
    out.shapes.iter().for_each(|c| walk(&c.shape, row_has, chr, &mut found));
    found.unwrap_or_else(|| panic!("no {chr:?} in a row with {row_has:?}"))
}

fn no_image_for_a_formula_that_does_not_typeset(reading: bool, tag: &str) {
    let note = "Try $\\unknown{x}$ here.\n\n$$\n\\frac{a}\n$$\n\n| A | B |\n|---|---|\n| one | $\\unknown$ |\n\nEnd.\n";
    // the code that shows the inline formula, the display one and the cell's
    for (n, (row, chr)) in [("Try", 'u'), ("\\frac{a}", 'f'), ("\\unknown$", 'u')].into_iter().enumerate() {
        let mut w = W::new(&format!("{tag}-{n}"), note, reading);
        assert!(w.look().is_empty(), "nothing is typeset");
        let at = glyph_at(&mut w, row, chr);
        w.right_click(at);
        let items = w.items();
        assert_eq!(items.len(), 3, "the menu opens on {row:?} at {at:?}");
        let disabled: Vec<(&str, bool)> = items.iter().map(|i| (i.0.as_str(), i.1)).collect();
        assert_eq!(disabled, [(formula_menu::COPY_TEXT, false), (formula_menu::COPY_IMAGE, true), (formula_menu::EDIT, false)], "Copy as image is off for {row:?}");
        // the disabled item does nothing
        let over = items[1].2.center();
        w.hl.click(&mut w.app, over, PointerButton::Primary);
        assert!(w.images.0.lock().unwrap().is_empty());
        // the others still work
        let mut w = W::new(&format!("{tag}-{n}-text"), note, reading);
        let at = glyph_at(&mut w, row, chr);
        w.right_click(at);
        let copied = w.choose(formula_menu::COPY_TEXT);
        assert_eq!(copied.len(), 1);
        assert!(copied[0].contains("unknown") || copied[0].contains("frac"), "{copied:?}");
    }
}

// spec: EDIT-151, EDIT-049
#[test]
fn edit_151_copy_as_image_is_disabled_for_a_formula_that_does_not_typeset_in_the_reading_view_and_the_editor() {
    no_image_for_a_formula_that_does_not_typeset(true, "broken-reading");
    no_image_for_a_formula_that_does_not_typeset(false, "broken-editor");
}

// spec: EDIT-151, EDIT-149
#[test]
fn edit_151_edit_formula_opens_the_builder_on_that_formula() {
    for (n, tex) in ["x^2 + 1", "x^2+1", "\\sum_{k=1}^n k", "\\frac{a}{b}", "a + b"].into_iter().enumerate() {
        for reading in [true, false] {
            let mut w = W::new(&format!("edit-{n}-{reading}"), NOTE, reading);
            let p = w.look()[n].center();
            w.right_click(p);
            w.choose(formula_menu::EDIT);
            w.hl.frames(&mut w.app, 2);
            assert_eq!(w.builder_tex().as_deref(), Some(tex), "formula {n}, reading {reading}");
            let Some(Modal::Formula(b)) = &w.app.modal else { unreachable!() };
            assert_eq!(b.rel, Path::new("A.md"));
            let active = w.app.tabbar.active;
            assert!(!w.app.tabbar.tabs[active].reading, "the note is in its editor, where the change shows");
        }
    }
}

// spec: EDIT-151
#[test]
fn edit_151_edit_formula_finds_the_one_that_was_clicked_among_equal_formulas() {
    let note = "$a$ then $a$.\n\n| h | k |\n|---|---|\n| $a$ | $a$ |\n";
    for reading in [true, false] {
        let mut w = W::new(&format!("equal-{reading}"), note, reading);
        let pics = w.look();
        assert_eq!(pics.len(), 4, "{pics:?}");
        let mut wanted = Vec::new();
        for (n, at) in [(0usize, 0usize), (1, 9), (2, 37), (3, 43)] {
            let mut w = W::new(&format!("equal-{reading}-{n}"), note, reading);
            let p = w.look()[n].center();
            w.right_click(p);
            w.choose(formula_menu::EDIT);
            w.hl.frames(&mut w.app, 2);
            let Some(Modal::Formula(b)) = &w.app.modal else { panic!("no builder for formula {n}") };
            let crate::formula_builder::At::Formula { range, .. } = &b.place.at else { panic!("not on a formula: {:?}", b.place.at) };
            wanted.push((range.start, at));
        }
        for (start, at) in wanted {
            assert_eq!(start, at, "reading {reading}");
        }
    }
}

// spec: EDIT-151
#[test]
fn edit_151_a_note_that_changed_says_so_instead_of_editing_something_else() {
    let mut w = W::new("gone", "Before $x$ after.\n", true);
    let ctx = w.hl.ctx().clone();
    let hit = Hit::new("$y$", "y", false, false, 0..18, 0);
    w.app.formula_pick(&ctx, formula_menu::Pick { choice: Choice::Edit, hit, rel: PathBuf::from("A.md") });
    assert!(w.app.modal.is_none(), "no builder");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("not in the note")), "{:?}", w.app.toasts);
}

// spec: EDIT-151
#[test]
fn edit_151_a_reading_view_that_does_not_ask_for_the_menu_has_none() {
    // the preview of a link and a note embedded in another show the reading view without it
    for (asked, tag) in [(false, "off"), (true, "on")] {
        let d = test_dir::TestDir::new(&format!("formula-menu-gate-{tag}"));
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = crate::vault::Vault::open(&d).unwrap();
        let (mut scenes, media) = (crate::reader::SceneCache::default(), crate::media::MediaPlayer::default());
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let extras = crate::reader::Extras { formula_menu: asked, ..Default::default() };
        let mut at = None;
        for n in 0..12 {
            let events = match (n, at) {
                (6, Some(p)) => vec![egui::Event::PointerMoved(p)],
                (7, Some(p)) => vec![Headless::button(p, PointerButton::Secondary, true)],
                (8, Some(p)) => vec![Headless::button(p, PointerButton::Secondary, false)],
                _ => vec![],
            };
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(700.0, 500.0))), time: Some(n as f64 * 0.05), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    crate::reader::show(ui, "Inside $x^2$ the note.\n", &v, Path::new("Start here.md"), &mut crate::reader::Caches { scenes: &mut scenes, media: &media }, (15.0, true), &extras);
                });
            });
            out.textures_delta.clear();
            if n == 5 {
                at = pictures(&out.shapes).first().map(|r| r.center());
                assert!(at.is_some(), "the formula is drawn");
            }
        }
        assert_eq!(formula_menu::is_open(&ctx), asked, "menu asked for: {asked}");
    }
}

// ---------------------------------------------------------------- a cell being edited and the outline (#731)

// spec: EDIT-151
#[test]
fn edit_151_a_formula_in_the_text_of_a_cell_is_found_by_the_byte_under_the_pointer() {
    let none = |_: &str| None;
    let text = "a $x$ b $$y$$ c $x$";
    assert!(formula_menu::hit_at_byte(text, 0, none).is_none(), "plain text");
    assert!(formula_menu::hit_at_byte(text, 5, none).is_none(), "the blank after a formula is not on it");
    let first = formula_menu::hit_at_byte(text, 3, none).unwrap();
    assert_eq!((first.source.as_str(), first.tex.as_str(), first.display, first.svg, first.nth, first.region.clone()), ("$x$", "x", false, false, 0, 0..text.len()));
    assert_eq!(first.text, "$x$");
    let display = formula_menu::hit_at_byte(text, 10, none).unwrap();
    assert_eq!((display.source.as_str(), display.display, display.nth), ("$$y$$", true, 0));
    let equal = formula_menu::hit_at_byte(text, 17, none).unwrap();
    assert_eq!((equal.source.as_str(), equal.nth), ("$x$", 1), "the second of equal formulas");
    assert_eq!(first.cell, None);
    assert_eq!(first.in_cell((1, 2, 3)).cell, Some((1, 2, 3)));
    // an embed is a formula when the scope names a formula SVG for its target
    let file = crate::math::svg::read(&svg("x^2+1", true)).map(Arc::new);
    let with_svg = |t: &str| file.clone().filter(|_| t == "f.svg");
    let text = "see ![[f.svg]] and ![[g.png]]";
    let hit = formula_menu::hit_at_byte(text, 8, with_svg).unwrap();
    assert_eq!((hit.source.as_str(), hit.tex.as_str(), hit.svg, hit.display, hit.text.as_str()), ("![[f.svg]]", "x^2+1", true, true, "$$x^2+1$$"));
    assert!(formula_menu::hit_at_byte(text, 24, with_svg).is_none(), "an embed that is no formula SVG");
    assert!(formula_menu::hit_at_byte(text, 1, with_svg).is_none());
}

const CELL_NOTE: &str = "Intro.\n\n| H | K |\n|---|---|\n| p $q^2$ r ![[fx.svg]] s $$tz$$ u | other |\n";
const CELL_EQUAL: &str = "Intro.\n\n| A header with a lot of room for the text | K |\n|---|---|\n| m $a$ n $a$ o $a$ p | other |\n";

impl W {
    /// Edit the cell that holds the first formula drawn: a click into it puts the cell's own text box over it.
    fn edit_cell(&mut self) {
        let p = self.look()[0].center();
        self.hl.click(&mut self.app, p, PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
        assert!(self.editing_cell(), "a cell is edited");
    }

    fn editing_cell(&self) -> bool {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.editing_cell().is_some()
    }
}

/// The middle of each glyph `chr` in the row of the last painted text that holds `row_has`, from the left.
fn glyphs_at(w: &mut W, row_has: &str, chr: char) -> Vec<Pos2> {
    fn walk(s: &Shape, row_has: &str, chr: char, out: &mut Vec<Pos2>) {
        match s {
            Shape::Text(t) => {
                for row in &t.galley.rows {
                    let line: String = row.row.glyphs.iter().map(|g| g.chr).collect();
                    if line.contains(row_has) {
                        let found: Vec<Pos2> = row.row.glyphs.iter().filter(|g| g.chr == chr && g.font_height > 2.0).map(|g| t.pos + row.pos.to_vec2() + egui::vec2(g.pos.x + g.advance_width / 2.0, row.row.size.y / 2.0)).collect();
                        if !found.is_empty() {
                            *out = found;
                        }
                    }
                }
            }
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, row_has, chr, out)),
            _ => {}
        }
    }
    let out = w.hl.frame(&mut w.app, vec![]);
    let mut found = Vec::new();
    out.shapes.iter().for_each(|c| walk(&c.shape, row_has, chr, &mut found));
    assert!(!found.is_empty(), "no {chr:?} in a row with {row_has:?}");
    found
}

// spec: EDIT-151
#[test]
fn edit_151_a_cell_being_edited_opens_the_menu_on_inline_and_display_math_and_on_an_svg() {
    // the glyph to click on in the box's text, and what Copy as text puts on the clipboard
    for (n, (row, chr, want)) in [("p $q^2$", 'q', "$q^2$"), ("![[fx.svg]]", 'f', "$x^2+1$"), ("$$tz$$", 'z', "$$tz$$")].into_iter().enumerate() {
        let mut w = W::new(&format!("cell-menu-{n}"), CELL_NOTE, false);
        w.edit_cell();
        assert!(w.items().is_empty(), "no menu until a right click");
        let at = glyphs_at(&mut w, row, chr)[0];
        w.right_click(at);
        let items: Vec<String> = w.items().into_iter().map(|i| i.0).collect();
        assert_eq!(items, [formula_menu::COPY_TEXT, formula_menu::COPY_IMAGE, formula_menu::EDIT], "the menu on {row:?}");
        assert!(w.editing_cell(), "the cell is still edited while the menu is open");
        assert_eq!(w.choose(formula_menu::COPY_TEXT), [want.to_string()], "{row:?}");
        assert!(w.items().is_empty());
        assert!(w.editing_cell(), "and after an item was chosen");
    }
}

// spec: EDIT-151
#[test]
fn edit_151_a_right_click_elsewhere_in_a_cell_being_edited_opens_nothing() {
    for chr in ['p', 'r', 's', 'u'] {
        let mut w = W::new(&format!("cell-else-{chr}"), CELL_NOTE, false);
        w.edit_cell();
        let at = glyphs_at(&mut w, "p $q^2$", chr)[0];
        w.right_click(at);
        assert!(w.items().is_empty(), "plain text of the cell: {chr:?}");
        assert!(w.editing_cell());
    }
    // beside the text, in the empty part of the cell
    let mut w = W::new("cell-beside", CELL_NOTE, false);
    w.edit_cell();
    let last = *glyphs_at(&mut w, "p $q^2$", 'u').last().unwrap();
    w.right_click(Pos2::new(last.x + 30.0, last.y));
    assert!(w.items().is_empty(), "past the end of the text");
}

// spec: EDIT-151, EDIT-149
#[test]
fn edit_151_edit_formula_in_a_cell_being_edited_opens_the_builder_on_that_formula_in_the_cell() {
    for (n, (row, chr, tex)) in [("p $q^2$", 'q', "q^2"), ("![[fx.svg]]", 'f', "x^2+1"), ("$$tz$$", 'z', "tz")].into_iter().enumerate() {
        let mut w = W::new(&format!("cell-edit-{n}"), CELL_NOTE, false);
        w.edit_cell();
        let at = glyphs_at(&mut w, row, chr)[0];
        w.right_click(at);
        w.choose(formula_menu::EDIT);
        w.hl.frames(&mut w.app, 2);
        assert_eq!(w.builder_tex().as_deref(), Some(tex), "{row:?}");
        let Some(Modal::Formula(b)) = &w.app.modal else { unreachable!() };
        assert!(matches!(b.place.target, crate::formula_builder::Target::Cell { table: 0, row: 1, col: 0 }), "it writes into the cell: {:?}", b.place.target);
        assert_eq!(b.place.display(), row.contains("$$"), "{row:?}");
    }
}

// spec: EDIT-151, EDIT-149
#[test]
fn edit_151_edit_formula_in_a_cell_finds_the_one_that_was_clicked_among_equal_formulas() {
    for n in 0..3 {
        let mut w = W::new(&format!("cell-equal-{n}"), CELL_EQUAL, false);
        w.edit_cell();
        let at = glyphs_at(&mut w, "m $a$", 'a');
        assert_eq!(at.len(), 3, "{at:?}");
        w.right_click(at[n]);
        w.choose(formula_menu::EDIT);
        w.hl.frames(&mut w.app, 2);
        let Some(Modal::Formula(b)) = &w.app.modal else { panic!("no builder for formula {n}") };
        let crate::formula_builder::At::Formula { range, .. } = &b.place.at else { panic!("not on a formula: {:?}", b.place.at) };
        assert_eq!(b.place.text, "m $a$ n $a$ o $a$ p");
        assert_eq!(range.start, 2 + 6 * n, "the {n}th of the three");
    }
}

const OUTLINE_NOTE: &str = "# Energy $x^2 + 1$ and ![[fx.svg]] done\n\nPlain words stay plain.\n\n## Sum $$\\sum_k k$$\n\n## Same $a$ and $a$ and $a$\n";

impl W {
    /// The window with the outline panel open.
    fn outline(tag: &str) -> W {
        let mut w = W::new(tag, OUTLINE_NOTE, false);
        w.app.side.peek = Some(crate::app::RightPanel::Outline);
        w.hl.frames(&mut w.app, 4);
        w
    }

    /// The formulas the outline draws, from the top: the panel is at the right edge of the window, the note's own are left of it.
    fn outline_pictures(&mut self) -> Vec<Rect> {
        self.look().into_iter().filter(|r| r.min.x > 1100.0).collect()
    }
}

/// The text that each formula of the outline is expected to copy, from the top.
const OUTLINE_COPIED: [&str; 6] = ["$x^2 + 1$", "$x^2+1$", "$$\\sum_k k$$", "$a$", "$a$", "$a$"];

// spec: EDIT-151
#[test]
fn edit_151_the_outline_opens_the_menu_on_inline_and_display_math_and_on_an_svg() {
    let mut w = W::outline("outline-menu");
    let pics = w.outline_pictures();
    assert_eq!(pics.len(), OUTLINE_COPIED.len(), "an inline formula, an SVG, a display one and three equal ones: {pics:?}");
    assert!(w.items().is_empty(), "no menu until a right click");
    for (n, want) in OUTLINE_COPIED.iter().enumerate() {
        let mut w = W::outline(&format!("outline-menu-{n}"));
        let p = w.outline_pictures()[n].center();
        w.right_click(p);
        let items: Vec<String> = w.items().into_iter().map(|i| i.0).collect();
        assert_eq!(items, [formula_menu::COPY_TEXT, formula_menu::COPY_IMAGE, formula_menu::EDIT], "the menu on formula {n}");
        assert_eq!(w.choose(formula_menu::COPY_TEXT), [want.to_string()], "formula {n}");
        assert!(w.items().is_empty());
    }
}

// spec: EDIT-151
#[test]
fn edit_151_a_right_click_on_the_plain_text_of_the_outline_opens_nothing_and_a_left_click_on_a_formula_none() {
    let mut w = W::outline("outline-else");
    let pics = w.outline_pictures();
    // the words of a heading before a formula
    w.right_click(Pos2::new(pics[0].min.x - 8.0, pics[0].center().y));
    assert!(w.items().is_empty(), "the words before a formula");
    w.right_click(Pos2::new(pics[2].min.x - 6.0, pics[2].center().y));
    assert!(w.items().is_empty(), "the words before the display formula");
    w.right_click(Pos2::new(pics[1].max.x + 6.0, pics[1].center().y));
    assert!(w.items().is_empty(), "the words after a formula");
    // a left click is the label's own: it opens no menu
    w.hl.click(&mut w.app, pics[0].center(), PointerButton::Primary);
    assert!(w.items().is_empty(), "a left click on a formula");
    assert!(w.app.modal.is_none());
}

// spec: EDIT-151, EDIT-149
#[test]
fn edit_151_edit_formula_in_the_outline_opens_the_builder_on_that_formula_in_the_heading_line() {
    let at = |needle: &str, nth: usize| OUTLINE_NOTE.match_indices(needle).nth(nth).unwrap().0;
    // the TeX of each formula and where it starts in the note
    let wanted = [("x^2 + 1", at("$x^2 + 1$", 0)), ("x^2+1", at("![[fx.svg]]", 0)), ("\\sum_k k", at("$$\\sum_k k$$", 0)), ("a", at("$a$", 0)), ("a", at("$a$", 1)), ("a", at("$a$", 2))];
    for (n, (tex, start)) in wanted.into_iter().enumerate() {
        let mut w = W::outline(&format!("outline-edit-{n}"));
        let p = w.outline_pictures()[n].center();
        w.right_click(p);
        w.choose(formula_menu::EDIT);
        w.hl.frames(&mut w.app, 2);
        assert_eq!(w.builder_tex().as_deref(), Some(tex), "formula {n}");
        let Some(Modal::Formula(b)) = &w.app.modal else { unreachable!() };
        assert_eq!(b.rel, Path::new("A.md"));
        assert!(matches!(b.place.target, crate::formula_builder::Target::Note));
        let range = match &b.place.at {
            crate::formula_builder::At::Formula { range, .. } | crate::formula_builder::At::Embed { range, .. } => range.clone(),
            other => panic!("not on a formula: {other:?}"),
        };
        assert_eq!(range.start, start, "formula {n}: the one that was clicked, among equal ones");
    }
}

// spec: PERF-063, EDIT-151
#[test]
fn perf_063_the_menu_of_a_formula_in_a_title_gets_the_bytes_of_the_text_as_it_is() {
    // the panels are not given the time to settle: the wall clock is held
    let _held = crate::ui_test_support::HeldClock::new();
    let mut w = W::outline("outline-bytes");
    crate::scheduler::advance(std::time::Duration::from_secs(5));
    w.hl.frames(&mut w.app, 2);
    let a = Path::new("A.md");
    let edit = |w: &mut W, text: &str| {
        w.app.notes.get_mut(a).unwrap().text = text.into();
        w.app.vault.as_mut().unwrap().set_note_text(a, text);
        w.hl.frames(&mut w.app, 2);
        assert!(w.app.side.settle.is_pending(), "the outline still shows the text it was made from");
    };
    // five lines typed above the headings: the formulas of the outline are where they were, in the text they are not
    let typed = format!("{}{OUTLINE_NOTE}", "typed above\n".repeat(5));
    edit(&mut w, &typed);
    let p = w.outline_pictures()[3].center();
    w.right_click(p);
    w.choose(formula_menu::EDIT);
    w.hl.frames(&mut w.app, 2);
    let Some(Modal::Formula(b)) = &w.app.modal else { panic!("no builder") };
    let crate::formula_builder::At::Formula { range, .. } = &b.place.at else { panic!("not on a formula: {:?}", b.place.at) };
    assert_eq!(range.start, typed.match_indices("$a$").next().unwrap().0, "the first `$a$` of the note as it is, not the bytes of the text the outline was made from");
    assert!(b.place.text.contains("Same $a$ and $a$ and $a$"), "in the line of its heading: {:?}", b.place.text);
    // the heading deleted since: there is no formula to write to, and no menu
    let mut w = W::outline("outline-bytes-gone");
    crate::scheduler::advance(std::time::Duration::from_secs(5));
    w.hl.frames(&mut w.app, 2);
    edit(&mut w, "# Energy\n\nPlain words stay plain.\n");
    let p = w.outline_pictures()[3].center();
    w.right_click(p);
    assert!(w.items().is_empty(), "the heading of the formula is gone: no menu");
}

// ---------------------------------------------------------------- the real clipboard (#732)

/// A clipboard that refuses, as one without image support or without a display does.
struct Failing;

impl formula_menu::Clipboard for Failing {
    fn set_image(&mut self, _: &Image) -> Result<(), String> {
        Err("no clipboard here".to_string())
    }
}

// spec: EDIT-151
#[test]
fn edit_151_a_failed_copy_as_image_shows_a_toast_and_does_not_panic() {
    let mut w = W::new("fails", NOTE, true);
    w.app.formula_clipboard = Box::new(Failing);
    let p = w.look()[0].center();
    w.right_click(p);
    w.choose(formula_menu::COPY_IMAGE);
    assert!(w.app.toasts.iter().any(|(t, _)| t == "Could not copy the formula as an image: no clipboard here"), "{:?}", w.app.toasts);
    assert!(w.app.toasts.iter().all(|(t, _)| !t.starts_with("Copied the formula as an image")), "{:?}", w.app.toasts);
    assert!(w.images.0.lock().unwrap().is_empty());
}

/// The picture through `System` onto a real clipboard and back through `arboard::Clipboard::get_image`. It touches
/// the system clipboard, so it only runs when `scripts/clipboard-test.sh` says so (`SHALE_CLIPBOARD_TEST=1`, a
/// private X server of its own), never on a desktop that runs `cargo nextest run`.
// spec: EDIT-151, DEV-053
#[test]
fn edit_151_the_picture_survives_the_real_clipboard_pixel_for_pixel() {
    use formula_menu::Clipboard as _;
    if std::env::var("SHALE_CLIPBOARD_TEST").as_deref() != Ok("1") {
        eprintln!("skipped: SHALE_CLIPBOARD_TEST=1 is not set (scripts/clipboard-test.sh runs this on a private X server)");
        return;
    }
    let mut system = formula_menu::System::default();
    for (tex, display, dark) in [("x^2 + 1", false, false), ("\\frac{a}{b}", true, true)] {
        let img = formula_menu::image(tex, display, dark).unwrap();
        system.set_image(&img).expect("the clipboard takes the picture");
        let got = arboard::Clipboard::new().unwrap().get_image().expect("the picture is on the clipboard");
        assert_eq!((got.width, got.height), (img.width, img.height), "{tex}: size");
        assert!(got.bytes.as_ref() == img.rgba.as_slice(), "{tex}: the pixels, RGBA with straight alpha");
    }
}

// ---------------------------------------------------------------- by keyboard

impl W {
    fn tap(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.hl.tap(&mut self.app, key, modifiers);
    }
}

// spec: UX-003, EDIT-151
#[test]
fn ux_002_the_menu_of_the_formula_at_the_cursor_opens_and_closes_by_keyboard() {
    let mut w = W::new("by-key-editor", "a $x^2$ b\n", false);
    let at = glyph_at(&mut w, " b", 'b');
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.tap(egui::Key::Home, egui::Modifiers::NONE);
    for _ in 0..3 {
        w.tap(egui::Key::ArrowRight, egui::Modifiers::NONE);
    }
    for round in 0..2 {
        w.tap(egui::Key::F10, egui::Modifiers::SHIFT);
        assert!(formula_menu::is_open(w.hl.ctx()), "the menu is open (round {round}: the keyboard came back to the text)");
        assert_eq!(w.hl.focused_label(&mut w.app), formula_menu::COPY_TEXT);
        w.tap(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(!formula_menu::is_open(w.hl.ctx()));
    }
}

// spec: UX-003, EDIT-151
#[test]
fn ux_002_the_menu_of_a_formula_of_the_reading_view_opens_by_keyboard() {
    let mut w = W::new("by-key-reading", "$$x^2$$\n", true);
    // (the side bars come first: the icons, the rows of the file list with their actions and the panels are over 100 stops)
    for _ in 0..300 {
        w.tap(egui::Key::Tab, egui::Modifiers::NONE);
        w.tap(egui::Key::F10, egui::Modifiers::SHIFT);
        if formula_menu::is_open(w.hl.ctx()) {
            break;
        }
    }
    assert!(formula_menu::is_open(w.hl.ctx()), "a formula reached with Tab has its menu");
    assert_eq!(w.hl.focused_label(&mut w.app), formula_menu::COPY_TEXT);
}
