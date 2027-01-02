//! The formula builder without a window (EDIT-147 to EDIT-150): the palettes, the structures and their placeholders, the
//! places it opens on and the changes an insert makes. The dialog in the window is in `format_bar_ui_tests.rs`.

#![cfg(test)]

use super::palettes::{self, Tab};
use super::structures::{self, insert_snippet, next_placeholder, placeholders, STRUCTURES};
use super::*;
use crate::math::parse::{PLACEHOLDER, SYMBOLS};
use crate::math::svg;
use std::collections::HashSet;

fn place(text: &str, at: usize) -> Place {
    Place::at(Target::Note, text, at..at)
}

fn tmp(tag: &str) -> test_dir::TestDir {
    test_dir::TestDir::new(&format!("fbuild-{tag}"))
}

const DATE: (i32, u32, u32) = (2026, 11, 26);

fn req(how: How, tex: &str, display: bool) -> Insert {
    Insert { how, tex: tex.to_string(), display }
}

/// A place on the formula SVG at `file` (made in `src.md`), found by the embed in `text`.
fn on_embed(root: &Path, text: &str, at: usize, file: &Path) -> Place {
    let bytes = svg::write("a+b", false, "src.md").unwrap();
    std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
    crate::fsutil::write_atomic(&root.join(file), &bytes).unwrap();
    let abs = root.join(file);
    place(text, at).with_embed(|_| {
        let (parsed, bytes) = svg::open(&abs)?;
        Some((file.to_path_buf(), parsed, bytes))
    })
}

// spec: EDIT-150
#[test]
fn edit_150_the_field_starts_with_the_tex_of_the_formula_under_the_cursor() {
    let text = "Energy $E = mc^2$ and\n\n$$\n\\int_0^1 x\\,dx\n$$\n";
    assert_eq!(place(text, text.find("mc").unwrap()).tex(), "E = mc^2");
    assert_eq!(place(text, text.find("$E").unwrap()).tex(), "E = mc^2", "at its edge too");
    assert_eq!(place(text, text.find("int").unwrap()).tex(), "\\int_0^1 x\\,dx", "a display formula");
    assert_eq!(place(text, text.find("and").unwrap()).tex(), "", "outside of a formula the field is empty");
    assert_eq!(place("", 0).at, At::Cursor(0));
}

// spec: EDIT-150
#[test]
fn edit_150_insert_replaces_the_tex_of_the_formula_or_writes_a_new_inline_formula_at_the_cursor() {
    let text = "Energy $E = mc^2$ here";
    let e = edit(&place(text, 10), "a^2 + b^2", false).unwrap();
    assert_eq!(e.result, "Energy $a^2 + b^2$ here");
    let text = "$$\nx\n$$\n";
    assert_eq!(edit(&place(text, 4), "y", true).unwrap().result, "$$\ny\n$$\n", "a display stays a display, with its lines");
    let text = "Energy  here";
    let e = edit(&place(text, 7), "E = mc^2\n + 1", false).unwrap();
    assert_eq!(e.result, "Energy $E = mc^2 + 1$ here", "a new one is inline, on one line");
    assert_eq!((e.range, e.with.as_str()), (7..7, "$E = mc^2 + 1$"));
    let cell = Place::at(Target::Cell { table: 0, row: 1, col: 0 }, "x $a$", 3..3);
    assert_eq!(edit(&cell, "b", false).unwrap().target, Target::Cell { table: 0, row: 1, col: 0 });
    assert_eq!(edit(&cell, "b", false).unwrap().result, "x $b$");
    assert!(problem("a$b").is_some() && problem("a\\$b").is_none() && problem("a^2").is_none());
}

// spec: EDIT-147
#[test]
fn edit_147_every_symbol_and_function_of_the_parser_is_in_exactly_one_tab() {
    use crate::math::parse::{BIG_OPERATORS, CAPITALS, FUNCTIONS, GREEK};
    let all = palettes::entries();
    assert_eq!(all.len(), GREEK.len() + CAPITALS.len() + SYMBOLS.len() + BIG_OPERATORS.len() + FUNCTIONS.len(), "every entry of every table");
    let names: HashSet<&str> = all.iter().map(|e| e.tex.as_str()).collect();
    assert_eq!(names.len(), all.len(), "no entry twice: it would be in two tabs");
    for (n, ..) in SYMBOLS {
        assert!(names.contains(format!("\\{n}").as_str()), "\\{n} is in a tab");
    }
    for n in FUNCTIONS {
        assert!(names.contains(format!("\\{n}").as_str()), "\\{n} is in a tab");
    }
    let per_tab: usize = Tab::ALL.iter().map(|t| all.iter().filter(|e| e.tab == *t).count()).sum();
    assert_eq!(per_tab, all.len(), "each entry has one of the five tabs");
    let tab = |tex: &str| all.iter().find(|e| e.tex == tex).unwrap().tab;
    assert_eq!((tab("\\leq"), tab("\\to"), tab("\\implies"), tab("\\times"), tab("\\alpha"), tab("\\Omega")), (Tab::Relations, Tab::Arrows, Tab::Arrows, Tab::Operators, Tab::Greek, Tab::Greek));
    assert_eq!((tab("\\sum"), tab("\\sin"), tab("\\lim"), tab("\\infty"), tab("\\{"), tab("\\colon")), (Tab::Operators, Tab::Operators, Tab::Operators, Tab::Other, Tab::Other, Tab::Other), "Other takes the rest");
    // a symbol of a class that no tab names lands in Other, so a new one in the parser appears without a change here
    assert_eq!(palettes::tab_of('?', crate::math::parse::Class::Punct), Tab::Other);
    assert_eq!(palettes::tab_of('\u{2933}', crate::math::parse::Class::Rel), Tab::Arrows);
    assert!(Tab::ALL.iter().all(|t| palettes::of_tab(*t).count() > 3), "every tab has tiles");
}

// spec: EDIT-147
#[test]
fn edit_147_a_symbol_that_does_not_typeset_is_not_offered() {
    let made = |tex: &str| palettes::Entry { tex: tex.to_string(), tab: Tab::Other };
    let kept = palettes::keep_typeset(vec![made("\\alpha"), made("\\notacommand"), made("\\frac")]);
    assert_eq!(kept, vec![made("\\alpha")]);
    let offered = palettes::offered();
    assert!(offered.len() > 150, "the palettes are not empty: {}", offered.len());
    for e in offered {
        assert!(crate::math::typeset(&e.tex, palettes::TILE_SIZE, false).is_ok(), "{} is offered and typesets", e.tex);
    }
    let missing: Vec<String> = palettes::entries().into_iter().filter(|e| !offered.contains(e)).map(|e| e.tex).collect();
    assert!(missing.is_empty(), "everything of the parser's tables typesets: {missing:?}");
}

// spec: EDIT-147
#[test]
fn edit_147_every_structure_snippet_typesets_once_its_placeholders_are_filled() {
    let names: HashSet<&str> = STRUCTURES.iter().map(|s| s.name).collect();
    assert_eq!(names.len(), STRUCTURES.len(), "each structure has its own name");
    for want in ["Fraction", "Root with index", "Subscript", "Superscript", "Sum", "Integral", "Limit", "Matrix", "Matrix with round brackets", "Matrix with square brackets", "Cases", "Hat", "Text", "Blackboard bold", "Bold", "Script"] {
        assert!(names.contains(want), "{want} is a structure");
    }
    assert!(STRUCTURES.iter().any(|s| s.snippet.contains("\\left")), "brackets");
    for s in STRUCTURES {
        assert!(s.snippet.contains(PLACEHOLDER), "{} has a place to fill", s.name);
        let filled = s.snippet.replace(PLACEHOLDER, "x");
        assert!(crate::math::typeset(&filled, 20.0, true).is_ok(), "{} typesets once filled: {filled}", s.name);
        assert!(crate::math::typeset(s.snippet, 20.0, true).is_err(), "{} does not typeset with its placeholders", s.name);
        assert!(!s.sample.contains(PLACEHOLDER), "{}'s sample has nothing left to fill", s.name);
        assert!(crate::math::typeset(s.sample, 15.0, false).is_ok(), "{}'s sample typesets: {}", s.name, s.sample);
    }
}

// spec: EDIT-147
#[test]
fn edit_147_the_tiles_of_the_structures_are_drawn_from_their_samples_and_none_looks_like_another() {
    // what is painted on a tile is the layout of the sample: two tiles with the same layout would look the same
    let mut seen: Vec<(String, &str)> = Vec::new();
    for s in STRUCTURES {
        let drawn = format!("{:?}", crate::math::typeset(s.sample, palettes::TILE_SIZE, false).expect("the sample typesets").layout);
        if let Some((_, other)) = seen.iter().find(|(d, _)| *d == drawn) {
            panic!("the tiles of {} and {} look the same", s.name, other);
        }
        seen.push((drawn, s.name));
    }
    // the ones that differ only in a command carry a different sample
    for pair in [["Blackboard bold", "Bold"], ["Bold", "Script"], ["Hat", "Bar"], ["Vector", "Dot"], ["Tilde", "Overline"]] {
        let [a, b] = pair.map(|n| STRUCTURES.iter().find(|s| s.name == n).expect("a structure").sample);
        assert_ne!(a, b);
    }
}

// spec: EDIT-148
#[test]
fn edit_148_the_first_placeholder_is_selected_after_an_insert_and_a_selection_goes_into_it() {
    let r = insert_snippet("a + b", 4..5, "\\frac{□}{□}");
    assert_eq!((r.text.as_str(), r.select), ("a + \\frac{b}{□}", 13..14), "the selection is the numerator, the denominator is next");
    let r = insert_snippet("ab", 1..1, "\\frac{□}{□}");
    assert_eq!((r.text.as_str(), r.select), ("a\\frac{□}{□}b", 7..8), "the first placeholder is selected");
    let r = insert_snippet("x", 1..1, "\\sqrt{□}");
    assert_eq!((r.text.as_str(), r.select), ("x\\sqrt{□}", 7..8));
    // a snippet without a placeholder (a symbol) leaves the cursor behind it
    let r = insert_snippet("ab", 1..1, "\\alpha");
    assert_eq!((r.text.as_str(), r.select), ("a\\alpha b", 8..8), "a space keeps the next letter out of its name");
    let r = insert_snippet("a b", 1..1, "\\alpha");
    assert_eq!((r.text.as_str(), r.select), ("a\\alpha b", 7..7), "no second space");
    let r = insert_snippet("é", 1..1, "\\{");
    assert_eq!((r.text.as_str(), r.select), ("é\\{", 3..3), "chars, not bytes");
    // a selection over placeholders: the selected text goes into the first one only
    let r = insert_snippet("xyz", 0..3, "□^{□}");
    assert_eq!((r.text.as_str(), r.select), ("xyz^{□}", 5..6));
}

// spec: EDIT-148
#[test]
fn edit_148_tab_and_shift_tab_walk_through_the_placeholders_and_leave_the_field_when_none_is_left() {
    let t = "\\frac{□}{□} + □";
    assert_eq!(placeholders(t), vec![6, 9, 14]);
    assert_eq!(next_placeholder(t, 0..0, true), Some(6..7), "Tab from the start");
    assert_eq!(next_placeholder(t, 6..7, true), Some(9..10), "Tab from a selected placeholder goes to the next");
    assert_eq!(next_placeholder(t, 9..10, true), Some(14..15));
    assert_eq!(next_placeholder(t, 14..15, true), None, "none after the last: the focus moves as usual");
    assert_eq!(next_placeholder(t, 14..15, false), Some(9..10), "Shift+Tab");
    assert_eq!(next_placeholder(t, 6..7, false), None, "none before the first");
    assert_eq!(next_placeholder(t, 5..5, true), Some(6..7), "a cursor right before a placeholder takes it");
    assert_eq!(next_placeholder(t, 7..7, false), Some(6..7), "a cursor right behind a placeholder takes it back");
    assert_eq!(next_placeholder("x^2", 0..0, true), None);
    assert_eq!(structures::insert_snippet("", 0..0, "x").select, 1..1);
}

// spec: EDIT-148
#[test]
fn edit_148_a_formula_with_a_placeholder_is_not_a_formula_anywhere() {
    for tex in ["x + □", "\\text{□}", "\\frac{□}{2}", "□", "\\mathbb{□}"] {
        let why = crate::math::typeset(tex, 16.0, false).unwrap_err();
        assert!(why.contains("placeholder"), "{tex}: {why}");
    }
    assert!(crate::math::typeset("\\square", 16.0, false).is_ok(), "the command \\square is a box symbol and no placeholder");
    assert!(svg::write("x + □", false, "a.md").unwrap_err().contains("placeholder"), "so no SVG is made of it");
    assert!(crate::math::parse::parse("a □ b").is_err());
}

// spec: EDIT-149
#[test]
fn edit_149_it_opens_on_a_formula_a_selection_a_cursor_and_the_toggle_starts_as_the_formula_was() {
    let text = "Say $a+b$ and\n\n$$\nc\n$$\n\n```math\nd\n```\nend";
    let p = place(text, text.find("a+b").unwrap());
    assert_eq!((p.tex().as_str(), p.display()), ("a+b", false), "inline");
    let p = place(text, text.find("\nc\n").unwrap() + 1);
    assert_eq!((p.tex().as_str(), p.display()), ("c", true), "display");
    let p = place(text, text.find("\nd\n").unwrap() + 1);
    assert_eq!((p.tex().as_str(), p.display()), ("d", true), "a math fence");
    let sel = Place::at(Target::Note, text, text.find("and").unwrap()..text.find("and").unwrap() + 3);
    assert_eq!((sel.tex().as_str(), sel.display()), ("and", false), "a selection is the starting TeX");
    assert!(matches!(sel.at, At::Selection(_)));
    let p = place(text, text.find("end").unwrap());
    assert_eq!((p.tex().as_str(), p.display(), matches!(p.at, At::Cursor(_))), ("", false, true), "empty: inline");
    let sel = Place::at(Target::Note, "x $y$ z", 0..7);
    assert!(matches!(sel.at, At::Selection(_)), "a selection that is no formula but holds one is a selection");
    assert_eq!(sel.tex(), "x $y$ z");
}

// spec: EDIT-149
#[test]
fn edit_149_it_opens_on_the_embed_of_a_formula_svg_at_the_cursor_and_on_no_other_embed() {
    let root = tmp("embed");
    let file = Path::new("z_media/f.svg");
    let text = "see ![[z_media/f.svg]] here ![[z_media/other.png]]";
    let p = on_embed(&root, text, 8, file);
    assert!(matches!(&p.at, At::Embed { file: f, .. } if f == file), "{:?}", p.at);
    assert_eq!((p.tex().as_str(), p.display(), p.svg_file()), ("a+b", false, Some(file)), "the TeX of the file");
    let off = place(text, 1).with_embed(|_| panic!("no embed under the cursor: nothing is resolved"));
    assert!(matches!(off.at, At::Cursor(_)));
    let png = place(text, text.find("other").unwrap()).with_embed(|_| panic!("a picture is no formula SVG"));
    assert!(matches!(png.at, At::Cursor(_)));
    let none = place(text, 8).with_embed(|_| None);
    assert!(matches!(none.at, At::Cursor(_)), "an SVG that is no formula SVG stays a plain embed");
    let (parsed, bytes) = svg::open(&root.join(file)).unwrap();
    let f = Place::on_file(file.to_path_buf(), parsed, bytes);
    assert_eq!((f.tex().as_str(), f.svg_file()), ("a+b", Some(file)), "a file alone");
    assert!(edit(&f, "x", false).is_none() && embed_edit(&f, file, false).is_none(), "a file alone has no text to change");
}

// spec: EDIT-149
#[test]
fn edit_149_latex_writes_inline_and_display_math_on_lines_of_their_own_and_a_toggle_changes_the_delimiters() {
    // new display math in a line of text goes onto lines of its own
    let e = edit(&place("one two", 3), "x^2", true).unwrap();
    assert_eq!(e.result, "one\n\n$$\nx^2\n$$\n\ntwo", "the blank that was between them is gone");
    // on an empty line no blank lines are added
    let e = edit(&place("one\n\ntwo", 4), "x^2", true).unwrap();
    assert_eq!(e.result, "one\n$$\nx^2\n$$\ntwo");
    // an inline formula turned into display, and back
    let e = edit(&place("a $x$ b", 3), "x", true).unwrap();
    assert_eq!(e.result, "a\n\n$$\nx\n$$\n\nb");
    let e = edit(&place("$$\nx\n$$\n", 4), "x", false).unwrap();
    assert_eq!(e.result, "$x$\n");
    // a selection is replaced
    let e = edit(&Place::at(Target::Note, "see x here", 4..5), "y", false).unwrap();
    assert_eq!(e.result, "see $y$ here");
    // in a table cell display math stays on one line
    let cell = Place::at(Target::Cell { table: 0, row: 0, col: 0 }, "a b", 1..1);
    assert_eq!(edit(&cell, "x\n+ y", true).unwrap().result, "a$$x + y$$ b");
    // LaTeX over an SVG's embed replaces the embed
    let root = tmp("latex-over-svg");
    let file = Path::new("z_media/f.svg");
    let p = on_embed(&root, "see ![[z_media/f.svg]] here", 8, file);
    assert_eq!(edit(&p, "a+b", false).unwrap().result, "see $a+b$ here");
    assert_eq!(edit(&p, "a+b", true).unwrap().result, "see\n\n$$\na+b\n$$\n\nhere");
}

// spec: EDIT-149
#[test]
fn edit_149_the_embed_of_an_svg_is_in_the_line_for_inline_math_and_on_a_line_of_its_own_for_display_math() {
    let f = Path::new("z_media/2026/11/261126_Note formula 1.svg");
    let e = embed_edit(&place("see x here", 4), f, false).unwrap();
    assert_eq!(e.result, "see ![[z_media/2026/11/261126_Note formula 1.svg]]x here");
    let e = embed_edit(&place("see here", 3), f, true).unwrap();
    assert_eq!(e.result, "see\n\n![[z_media/2026/11/261126_Note formula 1.svg]]\n\nhere");
    let e = embed_edit(&place("a\n\nb", 2), f, true).unwrap();
    assert_eq!(e.result, "a\n![[z_media/2026/11/261126_Note formula 1.svg]]\nb");
    let cell = Place::at(Target::Cell { table: 0, row: 0, col: 0 }, "a b", 1..1);
    assert_eq!(embed_edit(&cell, f, true).unwrap().result, "a![[z_media/2026/11/261126_Note formula 1.svg]] b", "in a cell always in the line");
    let formula = place("a $x$ b", 3);
    assert_eq!(embed_edit(&formula, f, false).unwrap().result, "a ![[z_media/2026/11/261126_Note formula 1.svg]] b", "an SVG replaces the formula it was opened on");
}

// spec: EDIT-149
#[test]
fn edit_149_insert_as_svg_writes_a_new_file_with_the_name_of_the_note_and_the_embed_and_a_second_one_gets_the_next_number() {
    let root = tmp("svg-new");
    let note = Path::new("Notes/Thesis.md");
    let p = place("sum here", 4);
    let w = insert(Some(crate::git::TreeGuard::shared_test()), &root, note, &p, &req(How::Svg, "\\frac{a}{b}", true), DATE).unwrap();
    let file = w.file.clone().unwrap();
    assert_eq!(file, Path::new("z_media/2026/11/261126_Thesis formula 1.svg"));
    let bytes = crate::fsutil::read(root.join(&file)).unwrap();
    let read = svg::read(&bytes).unwrap();
    assert_eq!((read.tex.as_str(), read.display, read.source.as_str()), ("\\frac{a}{b}", true, "Notes/Thesis.md"), "the source is the note's path");
    assert_eq!(w.edit.unwrap().result, "sum\n\n![[z_media/2026/11/261126_Thesis formula 1.svg]]\n\nhere");
    let second = insert(Some(crate::git::TreeGuard::shared_test()), &root, note, &p, &req(How::Svg, "x", false), DATE).unwrap();
    assert_eq!(second.file.unwrap(), Path::new("z_media/2026/11/261126_Thesis formula 2.svg"));
    assert_eq!(second.edit.unwrap().result, "sum ![[z_media/2026/11/261126_Thesis formula 2.svg]]here");
}

// spec: EDIT-149
#[test]
fn edit_149_an_svg_that_was_opened_is_rewritten_in_place_without_a_second_embed_and_latex_over_it_leaves_the_file() {
    let root = tmp("svg-rewrite");
    let (note, file) = (Path::new("n.md"), Path::new("z_media/f.svg"));
    let text = "see ![[z_media/f.svg]] here";
    let p = on_embed(&root, text, 8, file);
    let before = crate::fsutil::read(root.join(file)).unwrap();
    let w = insert(Some(crate::git::TreeGuard::shared_test()), &root, note, &p, &req(How::Svg, "a+b+c", true), DATE).unwrap();
    assert_eq!((w.edit, w.file.as_deref()), (None, Some(file)), "no change to the note: no embed is written");
    let after = crate::fsutil::read(root.join(file)).unwrap();
    assert_ne!(before, after);
    let read = svg::read(&after).unwrap();
    assert_eq!((read.tex.as_str(), read.display, read.source.as_str()), ("a+b+c", true, "src.md"), "the same path, the note it was made in is kept");
    assert_eq!(std::fs::read_dir(root.join("z_media")).unwrap().count(), 1, "no other file");
    // LaTeX over it: the embed is replaced, the file stays
    let w = insert(Some(crate::git::TreeGuard::shared_test()), &root, note, &p, &req(How::Latex, "a+b+c", false), DATE).unwrap();
    assert_eq!((w.edit.unwrap().result.as_str(), w.file), ("see $a+b+c$ here", None));
    assert_eq!(crate::fsutil::read(root.join(file)).unwrap(), after, "the file is left as it is");
    // a file alone: SVG rewrites it, LaTeX has no place to go
    let (parsed, bytes) = svg::open(&root.join(file)).unwrap();
    let alone = Place::on_file(file.to_path_buf(), parsed, bytes);
    assert!(insert(Some(crate::git::TreeGuard::shared_test()), &root, file, &alone, &req(How::Latex, "x", false), DATE).is_err());
    assert_eq!(insert(Some(crate::git::TreeGuard::shared_test()), &root, file, &alone, &req(How::Svg, "x", false), DATE).unwrap().edit, None);
    assert_eq!(svg::read(&crate::fsutil::read(root.join(file)).unwrap()).unwrap().tex, "x");
}

// spec: EDIT-149
#[test]
fn edit_149_a_failed_write_changes_nothing_and_a_formula_that_cannot_be_rendered_is_no_svg() {
    // the vault's root is a file: no folder can be made below it
    let dir = tmp("svg-fail");
    let not_a_dir = dir.join("file");
    crate::fsutil::write_atomic(&not_a_dir, b"x").unwrap();
    let p = place("text", 2);
    let err = insert(Some(crate::git::TreeGuard::shared_test()), &not_a_dir, Path::new("n.md"), &p, &req(How::Svg, "x", false), DATE).unwrap_err();
    assert!(err.contains("could not"), "{err}");
    // an SVG to rewrite whose folder is gone
    let root = dir.join("vault");
    std::fs::create_dir_all(&root).unwrap();
    let gone = Path::new("gone/f.svg");
    let old = svg::write("a", false, "n.md").unwrap();
    let svg = std::sync::Arc::new(svg::read(&old).unwrap());
    let on = Place::on_file(gone.to_path_buf(), svg, std::sync::Arc::new(old));
    let err = insert(Some(crate::git::TreeGuard::shared_test()), &root, Path::new("n.md"), &on, &req(How::Svg, "b", false), DATE).unwrap_err();
    assert!(err.contains("deleted by another program") && err.contains("Nothing was written"), "{err}");
    assert!(!root.join("gone").exists(), "nothing was made");
    // a formula that does not typeset is never written, and a placeholder is one
    for tex in ["\\frac{a}", "x + □", ""] {
        assert!(insert(Some(crate::git::TreeGuard::shared_test()), &root, Path::new("n.md"), &p, &req(How::Svg, tex, false), DATE).is_err(), "{tex:?}");
    }
    assert!(!root.join("z_media").exists(), "no folder, no file");
    // LaTeX is always allowed for what Shale cannot render
    assert!(insert(Some(crate::git::TreeGuard::shared_test()), &root, Path::new("n.md"), &p, &req(How::Latex, "\\frac{a}", false), DATE).unwrap().edit.is_some());
}

// spec: EDIT-149
#[test]
fn edit_149_which_insert_is_the_default_and_which_are_allowed() {
    let mut b = FormulaBuilder::new(PathBuf::from("n.md"), place("", 0));
    assert_eq!((b.default_insert(), b.allowed(How::Latex), b.allowed(How::Svg)), (None, false, false), "empty: nothing to insert");
    b.tex = "x^2".into();
    assert_eq!((b.default_insert(), b.allowed(How::Latex), b.allowed(How::Svg)), (Some(How::Latex), true, true));
    b.tex = "\\frac{a}".into();
    assert_eq!((b.default_insert(), b.allowed(How::Latex), b.allowed(How::Svg)), (Some(How::Latex), true, false), "not renderable: LaTeX only");
    b.tex = "x + □".into();
    assert_eq!((b.allowed(How::Latex), b.allowed(How::Svg)), (true, false), "a placeholder is not renderable");
    b.tex = "a$b".into();
    assert_eq!((b.allowed(How::Latex), b.allowed(How::Svg)), (false, false), "a $ would end the formula");
    // on an SVG the default is the SVG, while it can be written
    let root = tmp("default");
    let on = on_embed(&root, "![[z_media/f.svg]]", 3, Path::new("z_media/f.svg"));
    let mut b = FormulaBuilder::new(PathBuf::from("n.md"), on);
    assert_eq!((b.tex.as_str(), b.default_insert()), ("a+b", Some(How::Svg)));
    b.tex = "\\frac{a}".into();
    assert_eq!(b.default_insert(), Some(How::Latex), "not renderable: the SVG cannot be rewritten");
    let (parsed, bytes) = svg::open(&root.join("z_media/f.svg")).unwrap();
    let file = Place::on_file(PathBuf::from("z_media/f.svg"), parsed, bytes);
    let mut b = FormulaBuilder::new(PathBuf::from("z_media/f.svg"), file);
    assert_eq!((b.allowed(How::Latex), b.default_insert()), (false, Some(How::Svg)), "a file alone has no LaTeX");
    b.display = true;
    assert_eq!(b.request(How::Svg), req(How::Svg, "a+b", true));
}

// ----- the file changes while the dialog is open (DATA-032, EDIT-149, #1433) -----

/// A vault with the formula SVG `z_media/f.svg` (`a+b`, made in `src.md`) and a place opened on it, as the dialog does.
fn opened_on_file(tag: &str) -> (test_dir::TestDir, PathBuf, Place) {
    let root = tmp(tag);
    let file = PathBuf::from("z_media/f.svg");
    std::fs::create_dir_all(root.join("z_media")).unwrap();
    std::fs::write(root.join(&file), svg::write("a+b", false, "src.md").unwrap()).unwrap();
    let (parsed, bytes) = svg::open(&root.join(&file)).unwrap();
    let place = Place::on_file(file.clone(), parsed, bytes);
    (root, file, place)
}

// spec: DATA-032, EDIT-149
#[test]
fn data_032_insert_as_svg_replaces_the_file_only_if_it_still_holds_what_the_dialog_was_opened_on() {
    let (root, file, place) = opened_on_file("open-changed");
    // another program saves the picture while the dialog is open (a plain edit, no fault needed)
    let theirs = svg::write("c+d", false, "src.md").unwrap();
    std::fs::write(root.join(&file), &theirs).unwrap();
    // the break: in `open::rewrite_in_place` call `crate::fsutil::write_atomic_in(root, &root.join(file), bytes)` (the unchecked write): their formula is overwritten
    let err = insert(Some(crate::git::TreeGuard::shared_test()), &root, Path::new("src.md"), &place, &req(How::Svg, "x", false), DATE).unwrap_err();
    assert!(err.contains("changed by another program while the formula was open") && err.contains("Nothing was written") && err.contains("open the picture again"), "{err}");
    assert_eq!(std::fs::read(root.join(&file)).unwrap(), theirs, "their version is whole");
    // deleted: not made again
    std::fs::remove_file(root.join(&file)).unwrap();
    // the break: in `rewrite_in_place` answer the `NotFound` with `Ok(())` after a `write_atomic_in` (the deleted picture comes back)
    let err = insert(Some(crate::git::TreeGuard::shared_test()), &root, Path::new("src.md"), &place, &req(How::Svg, "x", false), DATE).unwrap_err();
    assert!(err.contains("deleted by another program") && err.contains("Nothing was written"), "{err}");
    assert!(!root.join(&file).exists());
    // unchanged: written, and nothing is left beside it
    let (root, file, place) = opened_on_file("open-same");
    let w = insert(Some(crate::git::TreeGuard::shared_test()), &root, Path::new("src.md"), &place, &req(How::Svg, "x", false), DATE).unwrap();
    assert_eq!(w.file.as_deref(), Some(file.as_path()));
    assert_eq!(svg::read(&std::fs::read(root.join(&file)).unwrap()).unwrap().tex, "x");
    assert!(std::fs::read_dir(root.join("z_media")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".shale-")));
}

// spec: DATA-032, EDIT-149
#[test]
fn data_032_a_picture_that_is_saved_between_the_read_and_the_replace_of_the_insert_is_kept_whole() {
    use crate::vault::race_tests::{saves, their_moments};
    for plain in [false, true] {
        let (root, file, place) = opened_on_file(&format!("open-race-{plain}"));
        if !plain && !shale_fsio::exchange_supported(&root.join("z_media")) {
            continue;
        }
        let theirs = String::from_utf8(svg::write("c+d", false, "src.md").unwrap()).unwrap();
        // the break: in `rewrite_in_place` answer `Ok(BytesWrite::Changed { .. })` with `Ok(())`: no error and the picture is not theirs
        let armed = their_moments(&root.join(&file), &[saves(&theirs)], plain, 0);
        let err = insert(Some(crate::git::TreeGuard::shared_test()), &root, Path::new("src.md"), &place, &req(How::Svg, "x", false), DATE).unwrap_err();
        drop(armed);
        assert!(err.contains("Nothing was written"), "{err}");
        assert_eq!(std::fs::read_to_string(root.join(&file)).unwrap(), theirs, "plain {plain}");
    }
}

// spec: SYNC-160
#[test]
fn sync_160_a_formula_svg_is_not_written_without_the_lock_and_a_latex_insert_needs_none() {
    let root = tmp("no-lock");
    let p = place("sum here", 4);
    let err = insert(None, &root, Path::new("n.md"), &p, &req(How::Svg, "x", false), DATE).unwrap_err();
    assert_eq!(err, crate::i18n::tr("formula-tree-busy"));
    assert!(!root.join("z_media").exists(), "nothing was written");
    assert!(insert(None, &root, Path::new("n.md"), &p, &req(How::Latex, "x", false), DATE).is_ok());
}

// spec: EDIT-506
// Break: let `follow` keep the ranges of the old text, or move `range` without `tex`.
#[test]
fn edit_506_a_place_follows_its_formula_into_the_note_as_it_is_now() {
    let opened = place("a $y$ b\n", 3);
    let now = "---\nmodified: 1\n---\na $y$ b\n";
    let there = opened.follow(now).expect("the same place");
    assert_eq!((there.text.as_str(), there.sel.clone()), (now, 23..23));
    assert!(matches!(&there.at, At::Formula { tex, range, .. } if *tex == (23..24) && *range == (22..25)), "{:?}", there.at);
    assert!(opened.follow("a $w$ b\n").is_none(), "other bytes there");
    let cursor = place("ab", 1).follow("x\nab").expect("moved with the end");
    assert!(matches!(cursor.at, At::Cursor(3)), "{:?}", cursor.at);
}
