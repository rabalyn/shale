//! A theme switch in the whole window (CFG-062, #689): every view follows it in the next frame,
//! also the editor, whose laid-out galley and formatted blocks are kept between frames and bake
//! the colours of the palette in, and point into egui's glyph atlas, which egui drops when a theme
//! changes between dark and light (#1678).

use crate::app::{Options, ShaleApp};
use crate::theme::{self, Palette};
use crate::ui_test_support::Headless;
use eframe::egui::{self, epaint::Shape, Color32};
use std::path::Path;

const NOTE: &str = "plainwords here and a [[A]] link\n\n```rust\nfn main() { let x = 1; }\n```\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("theme-switch-{tag}"));
        std::fs::write(dir.join("A.md"), NOTE).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.cfg.cursor_blink = false;
        app.open(Path::new("A.md"), false);
        let mut w = W { app, hl: Headless::new(), _dir: dir };
        w.hl.settle(&mut w.app);
        w
    }

    /// The colour the editor's layout of the last frame gives the first `word`.
    fn editor_colour(&self, word: &str) -> Color32 {
        let ed = &self.app.tabbar.tabs[self.app.tabbar.active].editor;
        let (galley, _) = ed.last_layout().expect("the editor was laid out");
        colour_in(&galley, word)
    }

    /// The colour the reading view gives the first `word`, from the shapes of one frame.
    fn reader_colour(&mut self, word: &str) -> Color32 {
        let out = self.hl.frame(&mut self.app, vec![]);
        let mut found = None;
        out.shapes.iter().for_each(|c| find_text(&c.shape, word, &mut found));
        found.unwrap_or_else(|| panic!("{word:?} was not painted in the reading view"))
    }

    /// Switch the theme the way the settings do, and run the next frame.
    fn switch(&mut self, palette: Palette) {
        theme::switch_palette(self.hl.ctx(), palette);
        self.hl.frame(&mut self.app, vec![]);
    }
}

impl W {
    /// Choose a theme by name, as the settings do: the window takes it up inside its next frame, after egui has made the style
    /// that frame draws with, and the frame after that starts with the new glyph atlas.
    fn choose(&mut self, name: &str) {
        self.app.cfg.theme.name = name.into();
        self.hl.frame(&mut self.app, vec![]);
        self.hl.frame(&mut self.app, vec![]);
    }

    fn builds(&self) -> u32 {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.layout.builds
    }

    /// The galley of the editor has the glyphs where egui's atlas has them now: a layout of its job made now places them the same.
    fn assert_glyphs_current(&self, when: &str) {
        let ed = &self.app.tabbar.tabs[self.app.tabbar.active].editor;
        let (kept, _) = ed.last_layout().expect("the editor was laid out");
        let fresh = self.hl.ctx().fonts_mut(|f| f.layout_job((*kept.job).clone()));
        assert_eq!(places(&kept), places(&fresh), "{when}: the kept layout points into an atlas that is gone");
    }
}

/// Where each glyph of a galley is in the font atlas.
fn places(galley: &egui::Galley) -> Vec<([u16; 2], [u16; 2])> {
    galley.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| (g.uv_rect.min, g.uv_rect.max))).collect()
}

impl Drop for W {
    fn drop(&mut self) {
        theme::set_palette(Palette::shale());
    }
}

fn colour_in(galley: &egui::Galley, word: &str) -> Color32 {
    let at = galley.job.text.find(word).unwrap_or_else(|| panic!("{word:?} is not in the text"));
    galley.job.sections.iter().find(|s| s.byte_range.contains(&egui::text::ByteIndex(at))).expect("a section").format.color
}

fn find_text(shape: &Shape, word: &str, found: &mut Option<Color32>) {
    match shape {
        Shape::Text(t) if found.is_none() && t.galley.job.text.contains(word) => *found = Some(colour_in(&t.galley, word)),
        Shape::Vec(v) => v.iter().for_each(|s| find_text(s, word, found)),
        _ => {}
    }
}

/// The dark palette the window starts with, and a light one.
fn palettes() -> (Palette, Palette) {
    let themes = crate::themes::Themes::load(None);
    (Palette::shale(), themes.get("Catppuccin Latte").expect("a built-in light theme").palette)
}

// spec: CFG-062
#[test]
fn cfg_062_the_editor_follows_a_theme_switch_in_the_next_frame_text_and_code_block() {
    let (dark, light) = palettes();
    assert_ne!(dark.text, light.text);
    assert_ne!(dark.syntax_keyword, light.syntax_keyword);
    let mut w = W::new("editor");
    assert_eq!(w.editor_colour("plainwords"), dark.text, "laid out with the dark palette");
    assert_eq!(w.editor_colour("fn main"), dark.syntax_keyword, "the code block is coloured by the dark palette");
    w.switch(light);
    assert_eq!(w.editor_colour("plainwords"), light.text, "the next frame has the text colour of the light palette");
    assert_eq!(w.editor_colour("fn main"), light.syntax_keyword, "and its code block the light palette's colours");
    w.switch(dark);
    assert_eq!(w.editor_colour("plainwords"), dark.text, "and back");
    assert_eq!(w.editor_colour("fn main"), dark.syntax_keyword);
}

// spec: CFG-062
#[test]
fn cfg_062_the_reading_view_follows_a_theme_switch_in_the_next_frame_text_and_code_block() {
    let (dark, light) = palettes();
    let mut w = W::new("reader");
    let tab = w.app.tabbar.active;
    w.app.tabbar.tabs[tab].reading = true;
    w.hl.settle(&mut w.app);
    assert_eq!(w.reader_colour("plainwords"), dark.text);
    assert_eq!(w.reader_colour("fn main"), dark.syntax_keyword);
    w.switch(light);
    assert_eq!(w.reader_colour("plainwords"), light.text);
    assert_eq!(w.reader_colour("fn main"), light.syntax_keyword);
}

// spec: CFG-062
#[test]
fn cfg_062_a_theme_chosen_between_dark_and_light_lays_the_note_out_again_in_the_new_glyph_atlas() {
    let (dark, light) = palettes();
    let mut w = W::new("atlas");
    w.app.cfg.theme.follow_system = false;
    for (name, palette, when) in [("Catppuccin Latte", light, "dark to light"), (crate::themes::SHALE, dark, "light to dark")] {
        let (options, builds) = (w.hl.ctx().global_style().visuals.text_options, w.builds());
        w.choose(name);
        assert!(w.hl.ctx().global_style().visuals.text_options != options, "{when}: egui makes a new atlas for this switch");
        assert!(w.builds() >= builds + 2, "{when}: laid out in the frame of the switch and again with the new atlas");
        assert_eq!(w.editor_colour("plainwords"), palette.text, "{when}");
        assert_eq!(w.editor_colour("fn main"), palette.syntax_keyword, "{when}");
        w.assert_glyphs_current(when);
        // code that another test of this process colours meanwhile makes a layout with code again, once each time (EDIT-121)
        let coloured = crate::syntax::generation();
        w.hl.frame(&mut w.app, vec![]);
        let after = w.builds();
        for _ in 0..3 {
            w.hl.frame(&mut w.app, vec![]);
        }
        let again = u64::from(w.builds() - after);
        assert!(again <= crate::syntax::generation() - coloured, "{when}: frames without a change lay nothing out, but {again} did");
    }
}

// spec: CFG-062
#[test]
fn cfg_062_the_note_follows_the_system_between_light_and_dark() {
    let (dark, light) = palettes();
    let mut w = W::new("system");
    w.app.cfg.theme.follow_system = true;
    w.app.cfg.theme.light = "Catppuccin Latte".into();
    w.app.cfg.theme.dark = crate::themes::SHALE.into();
    for (system, palette) in [(egui::Theme::Dark, dark), (egui::Theme::Light, light), (egui::Theme::Dark, dark)] {
        for _ in 0..3 {
            w.hl.frame_with(&mut w.app, vec![], |_, raw| raw.system_theme = Some(system));
        }
        assert_eq!(w.editor_colour("plainwords"), palette.text, "{system:?}");
        w.assert_glyphs_current(&format!("{system:?}"));
    }
}

// spec: CFG-062, EDIT-315
#[test]
fn cfg_062_a_text_file_follows_a_switch_between_two_dark_themes() {
    let (shale, _) = palettes();
    let dracula = crate::themes::Themes::load(None).get("Dracula").expect("a built-in dark theme").palette;
    assert!(dracula.dark);
    assert_ne!(shale.syntax_keyword, dracula.syntax_keyword);
    let mut w = W::new("text");
    std::fs::write(w._dir.join("b.rs"), "fn main() { let x = 1; }\n").unwrap();
    w.app.rescan();
    w.app.open(Path::new("b.rs"), false);
    w.hl.settle(&mut w.app);
    crate::ui_test_support::poll_until("the text file is coloured", || w.reader_colour("fn main") == shale.syntax_keyword);
    w.choose("Dracula");
    assert_eq!(w.reader_colour("fn main"), dracula.syntax_keyword, "the kept layout of the text file has the new colours");
}
