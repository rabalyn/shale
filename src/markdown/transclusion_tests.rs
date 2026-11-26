//! Embedded notes, sections and blocks (LINK-019).

use super::transclusion::excerpt;
use crate::reader::{show, Caches, Extras, SceneCache};
use crate::vault::Vault;
use eframe::egui::{self, Pos2, RawInput, Rect};
use std::path::Path;

const NOTE: &str = "---\ntitle: x\n---\n# Top\nintro ^i1\n\n## Part A\nalpha line\nsecond line ^pa\n\n- item one ^it\n- item two\n\n> quoted\n> text\n\n^qt\n\n### Sub\ndeep\n\n## Part B\nbeta\n";

// spec: LINK-019
#[test]
fn link_019_the_whole_note_comes_without_its_properties() {
    let all = excerpt(NOTE, None).unwrap();
    assert!(all.starts_with("# Top") && all.contains("beta") && !all.contains("title: x"), "{all}");
    assert!(!all.contains("^i1"), "the ids are not shown: {all}");
}

// spec: LINK-019
#[test]
fn link_019_a_heading_gives_its_section_up_to_the_next_heading_of_its_level() {
    assert_eq!(excerpt(NOTE, Some("part a")).unwrap(), "## Part A\nalpha line\nsecond line\n\n- item one\n- item two\n\n> quoted\n> text\n\n\n\n### Sub\ndeep");
    assert_eq!(excerpt(NOTE, Some("Part B")).unwrap(), "## Part B\nbeta");
    assert_eq!(excerpt(NOTE, Some("Nope")), None);
}

// spec: LINK-019
#[test]
fn link_019_an_id_gives_its_paragraph_its_list_item_or_the_block_above_it() {
    assert_eq!(excerpt(NOTE, Some("^i1")).unwrap(), "intro");
    assert_eq!(excerpt(NOTE, Some("^pa")).unwrap(), "alpha line\nsecond line");
    assert_eq!(excerpt(NOTE, Some("^it")).unwrap(), "- item one");
    assert_eq!(excerpt(NOTE, Some("^QT")).unwrap(), "> quoted\n> text");
    assert_eq!(excerpt(NOTE, Some("^nope")), None);
}

/// What the reading view of `text` (the note `Host.md`) painted, in a vault of `notes`.
fn read_in(notes: &[(&str, &str)], text: &str) -> String {
    let d = test_dir::TestDir::new("transclusion");
    for (n, t) in notes {
        std::fs::write(d.join(n), t).unwrap();
    }
    let v = Vault::open(&d).unwrap();
    let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let mut last = String::new();
    for i in 1..=6 {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(700.0, 900.0))), time: Some(i as f64 * 0.05), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                show(ui, text, &v, Path::new("Host.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras::default());
            });
        });
        out.textures_delta.clear();
        last = crate::page_break_ui_tests::texts(&out.shapes).into_iter().map(|(t, _)| t).collect::<Vec<_>>().join("|");
    }
    last
}

// spec: LINK-019
#[test]
fn link_019_the_reading_view_draws_the_section_and_the_block_with_a_link_to_the_source() {
    let notes = [("Other.md", NOTE), ("Host.md", "")];
    let shown = read_in(&notes, "before\n\n![[Other#Part B]]\n\n![[Other#^pa]]\n");
    assert!(shown.contains("beta") && shown.contains("second line"), "{shown}");
    assert!(!shown.contains("![[") && !shown.contains("intro"), "{shown}");
    assert!(shown.contains("Other › Part B") && shown.contains("Other › ^pa"), "the source link: {shown}");
}

// spec: LINK-019
#[test]
fn link_019_a_missing_note_heading_or_block_is_a_placeholder() {
    let notes = [("Other.md", NOTE), ("Host.md", "")];
    let shown = read_in(&notes, "![[Gone]]\n\n![[Other#Nope]]\n\n![[Other#^nope]]\n");
    assert!(shown.contains("Note “Gone” does not exist"), "{shown}");
    assert!(shown.contains("No heading “Nope” in “Other”"), "{shown}");
    assert!(shown.contains("No block “^nope” in “Other”"), "{shown}");
}

// spec: LINK-019
#[test]
fn link_019_a_note_that_embeds_itself_or_goes_too_deep_stops_and_a_picture_embed_is_unchanged() {
    let notes = [("Host.md", ""), ("A.md", "in A\n\n![[B]]\n"), ("B.md", "in B\n\n![[A]]\n\n![[Host]]\n"), ("C1.md", "c1\n\n![[C2]]"), ("C2.md", "c2\n\n![[C3]]"), ("C3.md", "c3\n\n![[C4]]"), ("C4.md", "c4")];
    let shown = read_in(&notes, "![[Host]]\n\n![[A]]\n");
    assert!(shown.contains("“Host” embeds itself") && shown.contains("“A” embeds itself"), "{shown}");
    assert!(shown.contains("in A") && shown.contains("in B"), "{shown}");
    let deep = read_in(&notes, "![[C1]]\n");
    assert!(deep.contains("c3") && !deep.contains("c4") && deep.contains("nested too deep"), "{deep}");
    // a picture or a PDF that is not there is not a note: no placeholder of a note
    let pic = read_in(&notes, "![[nothing.png]]\n");
    assert!(!pic.contains("does not exist") || pic.contains("nothing.png"), "{pic}");
    assert!(!pic.contains("Note “nothing.png”"), "{pic}");
}
