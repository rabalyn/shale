//! The carousel syntax and what the exports make of it (EDIT-142, PDF-040).

use super::*;

const NOTE: &str = "Intro\n\n> [!carousel] Layers\n> ![[base.png|Base layer]]\n> ![[nav.png|Navigation|300]]\n>\n> ![alt text](sym.png)\n> ![[plain.png]]\n\nAfter\n";

// spec: EDIT-142
#[test]
fn edit_142_a_carousel_is_a_carousel_callout_followed_by_quote_lines_of_image_embeds() {
    let found = find(NOTE);
    assert_eq!(found.len(), 1);
    let c = &found[0];
    assert_eq!(c.title.as_deref(), Some("Layers"));
    // the callout line and the lines to the last image, the empty quote line inside
    assert_eq!(c.lines, 2..8);
    let targets: Vec<&str> = c.slides.iter().map(|s| s.target.as_str()).collect();
    assert_eq!(targets, ["base.png", "nav.png", "sym.png", "plain.png"]);
}

// spec: EDIT-142
#[test]
fn edit_142_the_caption_is_the_alias_without_its_size_or_the_alt_text() {
    let c = &find(NOTE)[0];
    let captions: Vec<Option<&str>> = c.slides.iter().map(|s| s.caption.as_deref()).collect();
    assert_eq!(captions, [Some("Base layer"), Some("Navigation"), Some("alt text"), None]);
    assert_eq!(c.slides[1].ask.width, Some(300.0));
    assert_eq!(c.slides[0].ask.width, None);
    // a size alone is no caption
    let c = &find("> [!carousel]\n> ![[a.png|120]]\n")[0];
    assert_eq!((c.slides[0].caption.clone(), c.slides[0].ask.width), (None, Some(120.0)));
    assert_eq!(c.title, None, "no title");
}

// spec: EDIT-142, EDIT-052, EDIT-165
#[test]
fn edit_142_a_markdown_slide_takes_its_size_from_the_label_after_a_bar() {
    let c = &find("> [!carousel]\n> ![alt text|120](a.png)\n> ![250](b.png)\n> ![x](c.png)\n")[0];
    assert_eq!((c.slides[0].caption.as_deref(), c.slides[0].ask.width), (Some("alt text"), Some(120.0)), "the size is not part of the caption");
    assert_eq!((c.slides[1].caption.as_deref(), c.slides[1].ask.width), (Some("250"), None), "a number alone is the alt text");
    assert_eq!((c.slides[2].caption.as_deref(), c.slides[2].ask.width), (Some("x"), None));
}

// spec: EDIT-142
#[test]
fn edit_142_the_callout_word_is_not_case_sensitive_and_takes_the_fold_marks_of_other_editors() {
    for head in ["> [!Carousel] T", "> [!CAROUSEL]- T", "  > [!carousel]+ T", ">[!carousel] T"] {
        let c = find(&format!("{head}\n> ![[a.png]]\n"));
        assert_eq!(c.len(), 1, "{head}");
        assert_eq!(c[0].title.as_deref(), Some("T"), "{head}");
    }
}

// spec: EDIT-142
#[test]
fn edit_142_any_other_quote_stays_a_quote() {
    for text in [
        "> [!note] Layers\n> ![[a.png]]\n",
        "> Layers\n> ![[a.png]]\n",
        "> [!carousel] Layers\n",
        "> [!carousel] Layers\n> only words\n",
        "> [!carousel] Layers\n\n> ![[a.png]]\n",
        "> [!carousel] Layers\n> ![](https://example.com/a.png)\n",
        "```\n> [!carousel] Layers\n> ![[a.png]]\n```\n",
        "[!carousel] Layers\n![[a.png]]\n",
    ] {
        assert!(find(text).is_empty(), "{text:?}");
        assert_eq!(flatten(text), text, "{text:?} is exported as written");
    }
}

// spec: EDIT-142
#[test]
fn edit_142_a_line_that_is_not_an_image_ends_the_carousel_and_the_rest_of_the_quote_stays() {
    let c = &find("> [!carousel] T\n> ![[a.png]]\n> ![[b.png]] and words\n> ![[c.png]]\n")[0];
    assert_eq!(c.lines, 0..2);
    assert_eq!(c.slides.len(), 1);
    // two carousels in a note, each with its own lines
    let two = find("> [!carousel] A\n> ![[a.png]]\n\n> [!carousel] B\n> ![[b.png]]\n> ![[c.png]]\n");
    assert_eq!(two.iter().map(|c| (c.lines.clone(), c.slides.len())).collect::<Vec<_>>(), [(0..2, 1), (3..6, 2)]);
}

// spec: EDIT-144
#[test]
fn edit_144_the_editor_hides_the_lines_of_the_slides_that_are_not_shown() {
    let text = "> [!carousel] T\n> ![[a.png]]\n> ![[b.png]]\n> ![[c.png]]\nafter\n";
    let lines = |shown: &[Option<usize>]| hidden_lines(text, shown).into_iter().map(|r| text[r].to_string()).collect::<Vec<_>>();
    assert_eq!(lines(&[Some(1)]), ["> ![[a.png]]\n", "> ![[c.png]]\n"]);
    assert_eq!(lines(&[Some(2)]), ["> ![[a.png]]\n", "> ![[b.png]]\n"]);
    assert!(lines(&[None]).is_empty(), "a raw carousel hides nothing");
    assert!(lines(&[Some(0), Some(0)]).is_empty(), "a text with another number of carousels hides nothing");
    assert_eq!(hidden_lines("> [!carousel]\n> ![[a.png]]\n> ![[b.png]]", &[Some(0)]), vec![27..39], "the last line has no break");
}

// spec: PDF-040
#[test]
fn pdf_040_the_exports_get_every_image_in_order_each_alone_with_its_caption_below() {
    let flat = flatten(NOTE);
    let want = "Intro\n\n**Layers**\n\n![[base.png]]\n\n*Base layer*\n\n![[nav.png|300]]\n\n*Navigation*\n\n![](sym.png)\n\n*alt text*\n\n![[plain.png]]\n\nAfter\n";
    assert_eq!(flat, want);
    // the flat text has no carousel any more: flattening twice changes nothing
    assert_eq!(flatten(&flat), flat);
}

// spec: PDF-040
#[test]
fn pdf_040_a_carousel_between_lines_of_text_is_set_apart_by_blank_lines() {
    let flat = flatten("before\n> [!carousel]\n> ![[a.png|A]]\nafter\n");
    assert_eq!(flat, "before\n\n![[a.png]]\n\n*A*\n\nafter\n");
    // the front matter and what is not a carousel are untouched
    let text = "---\ntitle: x\n---\n> quote\n";
    assert_eq!(flatten(text), text);
}

// spec: EDIT-208, EDIT-142
#[test]
fn edit_208_a_slide_can_be_any_embed_and_asks_for_what_the_embed_asks() {
    let c = &find("> [!carousel]\n> ![[doc.pdf#page=3|Third page]]\n> ![[clip.mp4]]\n> ![[Some note]]\n> ![[page.html|Page]]\n> ![[pic.png|Sea|300x200]]\n")[0];
    let targets: Vec<&str> = c.slides.iter().map(|s| s.target.as_str()).collect();
    assert_eq!(targets, ["doc.pdf", "clip.mp4", "Some note", "page.html", "pic.png"]);
    assert_eq!((c.slides[0].ask.page, c.slides[0].caption.as_deref()), (Some(3), Some("Third page")));
    assert_eq!(c.slides[0].bare, "![[doc.pdf#page=3]]", "the exports get the page back");
    assert_eq!((c.slides[4].ask.width, c.slides[4].ask.height), (Some(300.0), Some(200.0)));
}

/// `text` with Enter pressed at the end of line `n`: the new text with the cursor written as `|`.
fn enter_at_end_of(text: &str, n: usize) -> Option<String> {
    let at = markdown::lines_with_offsets(text)[n];
    continue_slide(text, at.0 + at.1.len()).map(|(t, c)| format!("{}|{}", &t[..c], &t[c..]))
}

// spec: EDIT-206
#[test]
fn edit_206_enter_at_the_end_of_a_slide_starts_the_next_one_with_an_open_embed() {
    let text = "> [!carousel] T\n> ![[a.png|One]]\n\nafter\n";
    assert_eq!(enter_at_end_of(text, 1).as_deref(), Some("> [!carousel] T\n> ![[a.png|One]]\n> ![[|\n\nafter\n"));
    // in the middle of the carousel the new slide goes between; a Markdown slide, a PDF page and an indented quote work too
    let two = "> [!carousel]\n> ![[a.png]]\n> ![[b.png]]\n";
    assert_eq!(enter_at_end_of(two, 1).as_deref(), Some("> [!carousel]\n> ![[a.png]]\n> ![[|\n> ![[b.png]]\n"));
    assert_eq!(enter_at_end_of("> [!carousel]\n> ![alt](a.png)", 1).as_deref(), Some("> [!carousel]\n> ![alt](a.png)\n> ![[|"));
    assert_eq!(enter_at_end_of("> [!carousel]\n> ![[d.pdf#page=3]]", 1).as_deref(), Some("> [!carousel]\n> ![[d.pdf#page=3]]\n> ![[|"));
    assert_eq!(enter_at_end_of("  > [!carousel]\n  > ![[a.png]]", 1).as_deref(), Some("  > [!carousel]\n  > ![[a.png]]\n  > ![[|"));
}

// spec: EDIT-206
#[test]
fn edit_206_enter_after_the_title_starts_the_first_slide_unless_slides_follow() {
    assert_eq!(enter_at_end_of("> [!carousel] T", 0).as_deref(), Some("> [!carousel] T\n> ![[|"));
    assert_eq!(enter_at_end_of("> [!carousel]\n\nafter", 0).as_deref(), Some("> [!carousel]\n> ![[|\n\nafter"));
    assert_eq!(enter_at_end_of("> [!carousel]\n> ![[a.png]]\n", 0), None, "a slide follows: a plain break");
}

// spec: EDIT-206
#[test]
fn edit_206_enter_on_an_empty_slide_ends_the_carousel_and_the_cursor_goes_below_it() {
    for empty in ["> ![[]]", "> ![[", "> ", ">"] {
        let text = format!("> [!carousel] T\n> ![[a.png]]\n{empty}\n\nafter\n");
        assert_eq!(enter_at_end_of(&text, 2).as_deref(), Some("> [!carousel] T\n> ![[a.png]]\n|\n\nafter\n"), "{empty:?}");
        let last = format!("> [!carousel] T\n> ![[a.png]]\n{empty}");
        assert_eq!(enter_at_end_of(&last, 2).as_deref(), Some("> [!carousel] T\n> ![[a.png]]\n|"), "{empty:?} at the end of the note");
    }
    // the carousel that is left has the slides that were there
    let (t, _) = continue_slide("> [!carousel]\n> ![[a.png]]\n> ![[]]", 34).unwrap();
    assert_eq!(find(&t)[0].lines, 0..2);
}

// spec: EDIT-206
#[test]
fn edit_206_enter_elsewhere_is_not_touched() {
    // another quote or callout, text in a quote, code, a line that is no slide, a line below a gap
    for (text, n) in [
        ("> [!note] T\n> ![[a.png]]", 1),
        ("> quote\n> ![[a.png]]", 1),
        ("> [!carousel]\n> words\n> ![[a.png]]", 2),
        ("> [!carousel]\n> words", 1),
        ("```\n> [!carousel]\n> ![[a.png]]\n```", 2),
        ("![[a.png]]", 0),
        ("> [!carousel]\n> ![[a.png]]\n\n> ![[b.png]]", 3),
    ] {
        assert_eq!(enter_at_end_of(text, n), None, "{text:?} line {n}");
    }
    let text = "> [!carousel]\n> ![[a.png]]";
    assert_eq!(continue_slide(text, 20), None, "not at the end of the line");
    assert_eq!(continue_slide("> [!carousel]\n> ![[]]\n> ![[b.png]]", 21), None, "an empty slide in the middle is no end");
}

// spec: PERF-072
#[test]
fn perf_072_the_carousels_of_a_text_are_found_once_and_again_for_an_edited_one() {
    let note = format!("{}{}", "a line of the note that is not a carousel\n".repeat(20), NOTE);
    let before = scans_made();
    for _ in 0..5 {
        assert_eq!(find(&note).len(), 1);
    }
    assert_eq!(scans_made(), before + 1, "five questions, one scan");
    let edited = note.replace("Layers", "Stack");
    assert_eq!(find(&edited)[0].title.as_deref(), Some("Stack"), "an edited text is not given the answer of the old one");
    assert_eq!(scans_made(), before + 2);
    assert_eq!(find(&note)[0].title.as_deref(), Some("Layers"));
    assert_eq!(find(&edited.replace("> ![[plain.png]]\n", "")).len(), 1);
    assert_eq!(scans_made(), before + 3, "the unedited text was still kept");
}
