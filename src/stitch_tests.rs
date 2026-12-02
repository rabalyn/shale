//! Tests of the stitched layout (EDIT-193): the galley made block by block is the galley egui makes
//! of the whole job, and an edit lays out the one block it is in.

use crate::editor::FormatCache;
use crate::fonts::EditorFonts;
use crate::stitch::Stitcher;
use eframe::egui::text::{CCursor, LayoutJob};
use eframe::egui::{self, Context, Galley};

/// Run `body` in the pass of a frame of a context whose fonts are set up.
fn with_ctx(body: impl FnOnce(&Context)) {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(900.0, 700.0))), ..Default::default() };
    let mut body = Some(body);
    let mut done = ctx.run_ui(raw, |ui| (body.take().expect("one pass"))(ui.ctx()));
    done.textures_delta.clear();
}

/// The job of a note as the editor makes it with `formats`, and where its blocks start and what format each has.
fn job_of(formats: &mut FormatCache, text: &str, width: f32) -> (LayoutJob, Vec<usize>, Vec<u64>) {
    let (mut job, _) = formats.highlight(text, &[], &EditorFonts::uniform(15.0), &[], None);
    job.wrap.max_width = width;
    let (starts, ids) = formats.blocks();
    (job, starts.to_vec(), ids.to_vec())
}

/// A note of `groups` groups of paragraphs of every kind that matters for a cut.
fn note(groups: usize) -> String {
    let mut text = String::from("---\ntitle: Sample\n---\n\n# A heading\n\n");
    for n in 0..groups {
        match n % 7 {
            0 => text.push_str(&format!("## Section {n}\n\nA paragraph with **bold**, *italic*, `code` and a very long run of words that must wrap onto more than one row in a narrow box {n}.\n\n")),
            1 => text.push_str("- an item\n- another item with a [[Link]] in it\n    - a child\n\n"),
            2 => text.push_str("```rust\nfn main() {\n\n    let x = 1;\n}\n```\n\n"),
            3 => text.push_str("> a quote\n> goes on\n\n"),
            4 => text.push_str("Line one\nLine two\n\n\n\nafter blank lines \u{e9}\u{fc} \u{1f600} text\n\n"),
            5 => text.push_str("| a | b |\n|---|---|\n| 1 | 2 |\n\n"),
            _ => text.push_str("$$\na^2\n\n+ b^2\n$$\n\nlast words of the group\n\n"),
        }
    }
    text
}

/// What a galley shows: its size, and for each row its place, size and glyphs with their places.
fn shape(g: &Galley) -> Vec<String> {
    let mut out = vec![format!("{:?} {:?} {} {}", g.rect, g.mesh_bounds, g.num_vertices, g.rows.len())];
    for r in &g.rows {
        let glyphs: Vec<String> = r.glyphs.iter().map(|x| format!("{}@{:.2},{:.2}", x.chr, x.pos.x, x.pos.y)).collect();
        out.push(format!("{:?} {:?} {} {}", r.pos, r.size, r.ends_with_newline, glyphs.join(" ")));
    }
    out
}

// spec: EDIT-193
#[test]
fn edit_193_the_stitched_galley_is_the_whole_galley_rows_and_cursor_positions() {
    for groups in [0, 1, 3, 9, 30] {
        let text = note(groups);
        for width in [140.0, 420.0, 10_000.0] {
            with_ctx(|ctx| {
                let (job, starts, ids) = job_of(&mut FormatCache::with_min_block(60), &text, width);
                if groups >= 9 {
                    assert!(starts.len() > 5, "a note of {groups} groups has blocks: {}", starts.len());
                }
                let whole = ctx.fonts_mut(|f| f.layout_job(job.clone()));
                let stitched = Stitcher::default().layout(ctx, job, (&starts, &ids), 0);
                assert_eq!(shape(&stitched), shape(&whole), "{groups} groups, width {width}");
                assert_eq!(stitched.job.text, whole.job.text);
                assert_eq!(stitched.job.sections.len(), whole.job.sections.len());
                for c in 0..=text.chars().count() {
                    let (a, b) = (stitched.pos_from_cursor(CCursor::new(c)), whole.pos_from_cursor(CCursor::new(c)));
                    assert_eq!(a, b, "the cursor at char {c}, {groups} groups, width {width}");
                }
            });
        }
    }
}

// spec: EDIT-193
#[test]
fn edit_193_an_edit_lays_out_the_block_it_is_in_and_no_other() {
    with_ctx(|ctx| {
        let text = note(20);
        let mut stitcher = Stitcher::default();
        let mut formats = FormatCache::with_min_block(60);
        let (job, starts, ids) = job_of(&mut formats, &text, 300.0);
        let blocks = starts.len();
        assert!(blocks > 10);
        stitcher.layout(ctx, job.clone(), (&starts, &ids), 0);
        assert_eq!(stitcher.laid_out, blocks, "the first layout lays out every block");
        stitcher.layout(ctx, job, (&starts, &ids), 0);
        assert_eq!(stitcher.laid_out, blocks, "the same job lays out nothing");
        // one letter typed into a block in the middle
        let at = text.find("Section 7").expect("a heading") + "Section ".len();
        let edited = format!("{}x{}", &text[..at], &text[at..]);
        let (job, starts, ids) = job_of(&mut formats, &edited, 300.0);
        assert_eq!(starts.len(), blocks);
        let galley = stitcher.layout(ctx, job.clone(), (&starts, &ids), 0);
        assert_eq!(stitcher.laid_out, blocks + 1, "one block is laid out again");
        assert_eq!(shape(&galley), shape(&ctx.fonts_mut(|f| f.layout_job(job))), "and the galley is the whole one");
        // another width lays out every block again
        let (job, starts, ids) = job_of(&mut formats, &edited, 500.0);
        stitcher.layout(ctx, job, (&starts, &ids), 0);
        assert_eq!(stitcher.laid_out, 2 * blocks + 1, "another wrap width");
    });
}

// spec: EDIT-193
#[test]
fn edit_193_a_long_block_is_laid_out_whole_and_a_note_of_one_block_is_egui_s_own_layout() {
    with_ctx(|ctx| {
        let long = format!("```\n{}```\n\nafter\n", "a line of code\n".repeat(400));
        let (job, starts, ids) = job_of(&mut FormatCache::with_min_block(60), &long, 300.0);
        assert!(starts.len() <= 2, "a code fence is one block: {starts:?}");
        let whole = ctx.fonts_mut(|f| f.layout_job(job.clone()));
        let mut stitcher = Stitcher::default();
        let stitched = stitcher.layout(ctx, job.clone(), (&starts, &ids), 0);
        assert_eq!(stitcher.laid_out, if starts.len() > 1 { starts.len() } else { 0 }, "each block once, however long");
        assert_eq!(shape(&stitched), shape(&whole));
        let one = stitcher.layout(ctx, job, (&[0], &[1]), 0);
        assert_eq!(shape(&one), shape(&whole), "a single block is egui's own layout");
    });
}
