//! The callout syntax and model (EDIT-158), the colours of the types (CFG-085) and their icons (EDIT-161).

use super::icons::{self, segments, Seg, GRID};
use super::model::{find, Callout};
use super::palette::{tokens, BAR_CONTRAST};
use super::{parse_head, Fold, Kind};
use crate::theme::Palette;
use crate::themes::{contrast, Themes, TEXT_CONTRAST};
use crate::thesis::Lang;
use eframe::egui::{self, Color32, Pos2, RawInput, Rect};

fn one(text: &str) -> Callout {
    let found = find(text);
    assert_eq!(found.len(), 1, "{text:?}: {found:?}");
    found.into_iter().next().unwrap()
}

// spec: EDIT-158
#[test]
fn edit_158_a_callout_is_a_quote_with_a_marker_a_fold_mark_a_title_and_a_body() {
    let text = "Intro\n\n> [!info] Here's a title\n> Here's a block.\n> It has **Markdown**, [[Link]] and ![[a.png]].\n\nAfter\n";
    let c = one(text);
    assert_eq!((c.kind, c.fold, c.title.as_deref(), c.depth), (Kind::Info, None, Some("Here's a title"), 0));
    assert_eq!((c.lines.clone(), c.body.clone()), (2..5, 3..5));
    for (head, fold) in [("> [!note]- T", Some(Fold::Closed)), ("> [!note]+ T", Some(Fold::Open)), ("> [!note] T", None), (">[!note]-T", Some(Fold::Closed))] {
        let c = one(&format!("{head}\n> x\n"));
        assert_eq!((c.fold, c.title.as_deref()), (fold, Some("T")), "{head}");
    }
    assert!(one("> [!note]- T\n").starts_folded() && !one("> [!note]+ T\n").starts_folded() && !one("> [!note] T\n").starts_folded());
    assert!(one("> [!note]+ T\n").foldable() && !one("> [!note] T\n").foldable());
}

// spec: EDIT-158
#[test]
fn edit_158_the_type_is_not_case_sensitive_and_every_alias_gives_its_type() {
    let all = [
        (Kind::Note, vec!["note"]),
        (Kind::Abstract, vec!["abstract", "summary", "tldr"]),
        (Kind::Info, vec!["info"]),
        (Kind::Todo, vec!["todo"]),
        (Kind::Tip, vec!["tip", "hint", "important"]),
        (Kind::Success, vec!["success", "check", "done"]),
        (Kind::Question, vec!["question", "help", "faq"]),
        (Kind::Warning, vec!["warning", "caution", "attention"]),
        (Kind::Failure, vec!["failure", "fail", "missing"]),
        (Kind::Danger, vec!["danger", "error"]),
        (Kind::Bug, vec!["bug"]),
        (Kind::Example, vec!["example"]),
        (Kind::Quote, vec!["quote", "cite"]),
        (Kind::Carousel, vec!["carousel"]),
    ];
    for (kind, words) in all {
        for word in words {
            for w in [word.to_string(), word.to_uppercase(), format!("{}{}", word[..1].to_uppercase(), &word[1..])] {
                assert_eq!(Kind::from_word(&w), kind, "{w}");
                assert_eq!(parse_head(&format!("[!{w}]")).map(|h| h.0), Some(kind), "{w}");
            }
        }
    }
    assert_eq!(one("> [!TlDr]\n").word, "tldr", "the word as written, in lower case");
}

// spec: EDIT-158
#[test]
fn edit_158_an_unknown_type_is_a_note_and_a_line_without_a_proper_marker_is_no_head() {
    assert_eq!(one("> [!my-type] T\n> x\n").kind, Kind::Note);
    assert_eq!(one("> [!my-type] T\n> x\n").word, "my-type");
    for no in ["[!] T", "[! note] T", "[!note T", "note", "[note] T", "[!no te]"] {
        assert_eq!(parse_head(no), None, "{no}");
        assert!(find(&format!("> {no}\n> x\n")).is_empty(), "{no}");
    }
}

// spec: EDIT-158
#[test]
fn edit_158_a_title_may_stand_without_a_body_and_no_title_is_none() {
    let c = one("> [!tip] Only a title\n\nText\n");
    assert_eq!((c.title.as_deref(), c.lines.clone(), c.body.clone()), (Some("Only a title"), 0..1, 1..1));
    let c = one("> [!tip]\n> body\n");
    assert_eq!(c.title, None);
    assert_eq!(one("> [!tip]-   \n").title, None, "blanks are no title");
}

// spec: EDIT-158
#[test]
fn edit_158_the_default_title_is_the_name_of_the_type_in_the_language_of_the_note() {
    let de = ["Hinweis", "Zusammenfassung", "Info", "Aufgabe", "Tipp", "Erfolg", "Frage", "Warnung", "Fehlschlag", "Gefahr", "Fehler", "Beispiel", "Zitat"];
    let en = ["Note", "Abstract", "Info", "Todo", "Tip", "Success", "Question", "Warning", "Failure", "Danger", "Bug", "Example", "Quote"];
    for (i, kind) in Kind::BUILTIN.into_iter().enumerate() {
        assert_eq!((kind.label(Lang::De), kind.label(Lang::En)), (de[i], en[i]));
    }
    let c = one("> [!warning]\n");
    assert_eq!((c.shown_title(Lang::De), c.shown_title(Lang::En)), ("Warnung".to_string(), "Warning".to_string()));
    assert_eq!(one("> [!warning] Mine\n").shown_title(Lang::De), "Mine");
    // the language is the note's property; another language is English
    assert_eq!(Lang::property("---\nlanguage: de\n---\n> [!tip]\n"), Some(Lang::De));
    assert_eq!(Lang::property("---\nlanguage: fr\n---\n"), Some(Lang::En));
}

// spec: EDIT-158
#[test]
fn edit_158_the_body_ends_at_the_first_line_that_is_not_quoted() {
    let c = one("> [!note] T\n> a\n>\n> b\nlazy line\n> not part\n");
    assert_eq!((c.lines, c.body), (0..4, 1..4));
    // a blank line ends it, and the quote after it is a callout of its own
    let two: Vec<_> = find("> [!note]\n> a\n\n> [!x]\n").into_iter().map(|c| c.lines).collect();
    assert_eq!(two, [0..2, 3..4]);
}

// spec: EDIT-158
#[test]
fn edit_158_callouts_nest_by_one_more_quote_mark() {
    let text = "> [!note] Outer\n> text\n> > [!todo]- Inner\n> > body\n> > > [!bug] Deep\n> > > x\n> after\n\n> [!tip] Next\n";
    let found = find(text);
    let seen: Vec<(usize, Kind, std::ops::Range<usize>)> = found.iter().map(|c| (c.depth, c.kind, c.lines.clone())).collect();
    assert_eq!(seen, [(0, Kind::Note, 0..7), (1, Kind::Todo, 2..6), (2, Kind::Bug, 4..6), (0, Kind::Tip, 8..9)]);
    assert_eq!(found[1].fold, Some(Fold::Closed));
    // `>>` is as deep as `> >`
    assert_eq!(find("> [!note]\n>> [!tip]\n>> x\n").len(), 2);
}

// spec: EDIT-158
#[test]
fn edit_158_a_marker_is_a_head_only_at_the_start_of_its_quote_and_not_in_code_or_front_matter() {
    assert!(find("> some text\n> [!note] not a head\n").is_empty(), "after other lines of the quote it is text");
    assert!(find("```\n> [!note] T\n> x\n```\n").is_empty(), "in a fence");
    assert_eq!(find("---\ntitle: x\n---\n> [!note] T\n").len(), 1, "after the front matter");
    assert!(find("---\n> [!note] T\n---\ntext\n").is_empty(), "in the front matter");
    assert!(find("No marker here\n> a quote\n").is_empty());
    // a callout in a fence inside a callout's body does not start a callout
    assert_eq!(find("> [!note]\n> ```\n> > [!tip]\n> ```\n").len(), 1);
}

// spec: EDIT-158
#[test]
fn edit_158_the_carousel_is_a_type_of_the_same_parser() {
    let c = one("> [!carousel]- Layers\n> ![[a.png]]\n");
    assert_eq!((c.kind, c.fold, c.title.as_deref()), (Kind::Carousel, Some(Fold::Closed), Some("Layers")));
    assert_eq!(crate::carousel::find("> [!carousel]- Layers\n> ![[a.png]]\n").len(), 1);
    assert!(crate::carousel::find("> [!note] Layers\n> ![[a.png]]\n").is_empty(), "another type is no carousel");
}

fn all_themes() -> Vec<(String, Palette)> {
    Themes::load(None).list.into_iter().map(|t| (t.name, t.palette)).collect()
}

fn palette_problems(p: &Palette) -> Vec<String> {
    let mut bad = vec![];
    for kind in Kind::BUILTIN.into_iter().chain([Kind::Carousel]) {
        let t = tokens(p, kind);
        let mut check = |what: &str, fg: Color32, bg: Color32, min: f32| {
            if contrast(fg, bg) < min {
                bad.push(format!("{kind:?} {what}: {:.2} < {min}", contrast(fg, bg)));
            }
        };
        check("title on tint", t.title, t.tint, TEXT_CONTRAST);
        check("text on tint", p.text, t.tint, TEXT_CONTRAST);
        check("bar on bg_primary", t.bar, p.bg_primary, BAR_CONTRAST);
        check("bar on bg_secondary", t.bar, p.bg_secondary, BAR_CONTRAST);
    }
    bad
}

// spec: CFG-085
#[test]
fn cfg_085_every_type_reads_in_every_builtin_theme() {
    let mut all = vec![];
    let themes = all_themes();
    assert!(themes.len() >= 9);
    for (name, p) in &themes {
        all.extend(palette_problems(p).into_iter().map(|f| format!("{name}: {f}")));
    }
    assert!(all.is_empty(), "{}", all.join("\n"));
}

// spec: CFG-085
#[test]
fn cfg_085_a_user_theme_gets_the_same_derivation() {
    // a loud terminal theme: pastel colours on a light background
    let guard = test_dir::TestDir::new("callout-theme");
    let dir = guard.path().to_path_buf();
    let text = "[colors.primary]\nbackground = '#f6f0f0'\nforeground = '#6a5a6a'\n[colors.normal]\nblack = '#000000'\nred = '#ff9090'\ngreen = '#a0ff90'\nyellow = '#ffff90'\nblue = '#90a0ff'\nmagenta = '#ff80c0'\ncyan = '#90ffff'\nwhite = '#ffffff'\n";
    crate::fsutil::write_atomic(&dir.join("Loud.toml"), text.as_bytes()).unwrap();
    let themes = Themes::load(Some(&dir));
    assert!(themes.errors.is_empty(), "{:?}", themes.errors);
    let p = themes.get("Loud").expect("the user theme").palette;
    assert_eq!(palette_problems(&p), Vec::<String>::new());
}

// spec: CFG-085
#[test]
fn cfg_085_the_types_have_hues_of_their_own_and_the_tint_is_a_tint_of_the_bar() {
    let p = Palette::shale();
    let bars: Vec<Color32> = Kind::BUILTIN.iter().map(|k| tokens(&p, *k).bar).collect();
    // note and info share the blue, abstract and tip the cyan; the others are told apart
    let mut distinct = bars.clone();
    distinct.sort_by_key(|c| (c.r(), c.g(), c.b()));
    distinct.dedup();
    assert_eq!(distinct.len(), 11, "{bars:?}");
    assert_eq!(tokens(&p, Kind::Carousel), tokens(&p, Kind::Note));
    for k in Kind::BUILTIN {
        let t = tokens(&p, k);
        assert_ne!(t.tint, p.bg_primary, "{k:?} has a tint");
        assert!(contrast(t.tint, p.bg_primary) < 1.5, "a tint is faint");
    }
}

// spec: EDIT-161
#[test]
fn edit_161_the_path_data_is_read_into_commands() {
    assert_eq!(segments("M1 2 L3 4 H5 V6 C1 2 3 4 5 6 Z"), [Seg::Move(1.0, 2.0), Seg::Line(3.0, 4.0), Seg::Line(5.0, 4.0), Seg::Line(5.0, 6.0), Seg::Cubic([1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), Seg::Close]);
    assert_eq!(segments("M1 2 L3"), [Seg::Move(1.0, 2.0)], "data that is cut off ends the list");
    assert_eq!(segments("M1 2 Q3 4"), [Seg::Move(1.0, 2.0)], "an unknown command ends it");
    assert_eq!(segments("M1 x"), []);
    // a circle is four curves and is closed
    let circle = icons::polylines(Kind::Info);
    assert!(circle[0].closed && circle[0].points.len() == 4 * 8);
}

/// A number for the lines of a shape that changes with any change of a point, of the order of the points or of a closing:
/// FNV-1a over, for each line, its count of points, whether it is closed and the bits of each coordinate.
fn fingerprint(lines: &[crate::path_data::Poly]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |v: u32| {
        for byte in v.to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for line in lines {
        eat(line.points.len() as u32);
        eat(u32::from(line.closed));
        for (x, y) in &line.points {
            eat(x.to_bits());
            eat(y.to_bits());
        }
    }
    hash
}

// spec: EXT-576
#[test]
fn ext_576_the_lines_of_every_callout_icon_are_those_of_before_the_move_point_for_point() {
    // (type, lines, points, fingerprint), worked out by a Python copy of the reader and the cutting as they stood in
    // `callout/icons.rs` before they moved to `path_data.rs`, with every operation rounded to f32, on the path data of
    // that file.
    let before: [(Kind, usize, usize, u64); 16] = [
        (Kind::Note, 2, 7, 0x8f23_3353_5608_7eb7),
        (Kind::Abstract, 4, 12, 0x1720_13a5_3cf8_9935),
        (Kind::Info, 3, 36, 0x7cd0_94e4_aab7_6999),
        (Kind::Todo, 2, 35, 0x4097_20b2_6463_5ddf),
        (Kind::Tip, 3, 37, 0x57b6_9197_a43e_23c8),
        (Kind::Success, 1, 3, 0x08cf_e29e_c5d1_3e66),
        (Kind::Question, 3, 51, 0xa3a1_e377_c451_64d9),
        (Kind::Warning, 3, 7, 0xc8ab_3874_e081_c54a),
        (Kind::Failure, 2, 4, 0x9a6b_ec1c_63a8_93a5),
        (Kind::Danger, 1, 6, 0x50a2_48d5_223d_a902),
        (Kind::Bug, 8, 46, 0x51fa_f998_5d86_679e),
        (Kind::Example, 6, 12, 0xb31d_252d_85b7_7a65),
        (Kind::Quote, 2, 22, 0x8e44_80b9_898f_7374),
        (Kind::Carousel, 2, 9, 0x0a42_746f_dc26_3ee2),
        (Kind::Attendees, 4, 75, 0xa007_09da_49e1_eed0),
        (Kind::Group, 4, 75, 0xa007_09da_49e1_eed0),
    ];
    for (kind, lines, points, hash) in before {
        let polys = icons::polylines(kind);
        assert_eq!((polys.len(), polys.iter().map(|p| p.points.len()).sum::<usize>()), (lines, points), "{kind:?}");
        assert_eq!(fingerprint(&polys), hash, "{kind:?}: a point has moved");
    }
}

// spec: EDIT-161
#[test]
fn edit_161_every_type_has_a_shape_of_its_own_inside_its_grid() {
    let kinds: Vec<Kind> = Kind::BUILTIN.into_iter().chain([Kind::Carousel]).collect();
    let mut seen = std::collections::HashSet::new();
    for kind in &kinds {
        let polys = icons::polylines(*kind);
        assert!(!polys.is_empty(), "{kind:?}");
        for p in &polys {
            for (x, y) in &p.points {
                assert!((0.0..=GRID).contains(x) && (0.0..=GRID).contains(y), "{kind:?}: ({x}, {y}) is off the grid");
            }
        }
        assert!(seen.insert(icons::path(*kind)), "{kind:?} has the shape of another type");
    }
    // every path is read to its end: one segment for each command of the data
    for kind in kinds {
        let d = icons::path(kind);
        let commands = d.chars().filter(|c| c.is_ascii_alphabetic()).count();
        assert_eq!(icons::segments(d).len(), commands, "{kind:?} is read to its end");
    }
}

// spec: EDIT-161
#[test]
fn edit_161_the_painter_draws_every_icon_inside_its_rectangle() {
    let ctx = egui::Context::default();
    let rect = Rect::from_min_size(Pos2::new(20.0, 30.0), egui::Vec2::splat(48.0));
    for kind in Kind::BUILTIN.into_iter().chain([Kind::Carousel]) {
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(200.0, 200.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| icons::paint(ui.painter(), rect, kind, Color32::WHITE));
        out.textures_delta.clear();
        let mut bounds = Rect::NOTHING;
        let mut n = 0;
        for c in &out.shapes {
            if c.shape.visual_bounding_rect().is_finite() && c.shape.visual_bounding_rect().width() > 0.0 {
                bounds = bounds.union(c.shape.visual_bounding_rect());
                n += 1;
            }
        }
        assert!(n > 0, "{kind:?} paints something");
        assert!(rect.expand(2.0).contains_rect(bounds), "{kind:?}: {bounds:?} is outside {rect:?}");
    }
}

// spec: EDIT-161
#[test]
fn edit_161_a_dot_is_a_filled_circle_and_the_rectangle_scales_the_shape() {
    let ctx = egui::Context::default();
    let mut counts = vec![];
    for side in [24.0, 96.0] {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::Vec2::splat(side));
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::splat(200.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| icons::paint(ui.painter(), rect, Kind::Warning, Color32::WHITE));
        out.textures_delta.clear();
        let shapes: Vec<_> = out.shapes.iter().map(|c| c.shape.clone()).collect();
        let circles = shapes.iter().filter(|s| matches!(s, egui::Shape::Circle(_))).count();
        let width = shapes.iter().map(|s| s.visual_bounding_rect().width()).fold(0.0, f32::max);
        counts.push((circles, width));
    }
    assert_eq!(counts[0].0, 1, "the dot of the exclamation mark");
    assert_eq!(counts[0].0, counts[1].0);
    assert!(counts[1].1 > counts[0].1 * 3.0, "{counts:?}");
}

// spec: PDF-044
#[test]
fn pdf_044_the_quote_marks_of_the_bodies_come_off_and_the_heads_are_empty_lines() {
    use super::export::unquoted;
    let text = "Intro\n> [!note] T\n> body\n>\n> > [!tip]\n> > inner\n\nafter\n> plain quote\n";
    let flat = unquoted(text, &find(text));
    assert_eq!(flat, "Intro\n\nbody\n\n\ninner\n\nafter\n> plain quote\n", "the same lines, a head is empty, a plain quote stays");
    assert_eq!(flat.lines().count(), text.lines().count());
    assert_eq!(unquoted("no callout", &[]), "no callout");
    assert_eq!(unquoted("> [!note]\n> x", &find("> [!note]\n> x")), "\nx", "no end of line is added");
}

// spec: PDF-044, DOCX-021, SITE-086
#[test]
fn pdf_044_the_print_palette_is_the_same_in_every_theme_and_reads_on_white() {
    use super::palette::{hex, print, site_dark};
    for kind in Kind::BUILTIN {
        let t = print(kind);
        assert!(contrast(Color32::BLACK, t.tint) >= TEXT_CONTRAST, "{kind:?}: the black text reads on the tint");
        assert!(contrast(t.title, t.tint) >= TEXT_CONTRAST, "{kind:?}: the title reads on the tint");
        assert!(contrast(t.bar, Color32::WHITE) >= BAR_CONTRAST, "{kind:?}: the bar reads on white");
        assert_ne!(site_dark(kind).tint, t.tint, "the dark scheme of the site has its own colours");
        assert_eq!(hex(t.bar).len(), 7);
    }
}

// spec: DOCX-021
#[test]
fn docx_021_a_callout_is_a_div_of_pandoc_with_the_title_in_bold_and_a_nested_one_a_level_deeper() {
    use super::export::pandoc_divs;
    let out = pandoc_divs("Before\n\n> [!warning]- Mind\n> Body\n>\n> > [!tip]\n> > Deep\n\nAfter\n", Lang::De);
    let styles: Vec<&str> = out.lines().filter(|l| l.starts_with(":::") && l.len() > 3).collect();
    assert_eq!(styles.len(), 2, "{out}");
    assert!(styles[0].ends_with("level 1\"}") && styles[1].ends_with("level 2\"}"), "{styles:?}");
    assert!(out.contains("**Mind**\n\nBody") && out.contains("**Tipp**\n\nDeep"), "no title is the name of the type in the language of the note: {out}");
    assert!(!out.contains("[!") && out.starts_with("Before\n") && out.trim_end().ends_with("After"), "{out}");
    assert_eq!(pandoc_divs("> plain\n", Lang::En), "> plain\n");
}

// spec: EDIT-158, EDIT-309, SITE-086, DOCX-021, PDF-044 (#1283)
#[test]
fn edit_158_a_quote_in_a_callout_body_stays_a_quote_of_its_depth_in_every_export_text() {
    let note = "> [!note] Mail\n> body\n> > Am Freitag\n> > > tiefer\n\nAfter\n";
    // the body as the exports read it: the callout's mark off, the quote marks of the quote kept
    let flat = super::export::unquoted(note, &find(note));
    assert_eq!(flat, "\nbody\n> Am Freitag\n> > tiefer\n\nAfter\n");
    let site = crate::site_export::callout::expand(note, Lang::En);
    assert!(site.contains("\nbody\n> Am Freitag\n> > tiefer\n\n</div>"), "{site}");
    let docx = super::export::pandoc_divs(note, Lang::En);
    assert!(docx.contains("**Mail**\n\nbody\n> Am Freitag\n> > tiefer\n:::"), "{docx}");
    // the blocks the PDF writers read: the body is a paragraph and a quote of two lines at depths 1 and 2, inside the callout
    use crate::pdf::blocks::{parse, Block, QuoteLine};
    let q = |depth, text: &str| QuoteLine { depth, text: text.to_string() };
    let blocks = parse(note);
    assert!(matches!(blocks.first(), Some(Block::CalloutStart { .. })), "{blocks:?}");
    assert_eq!(blocks[1], Block::Para(vec!["body".into()]));
    assert_eq!(blocks[2], Block::Quote(vec![q(1, "Am Freitag"), q(2, "tiefer")]), "{blocks:?}");
    assert!(matches!(blocks[3], Block::CalloutEnd(_)), "{blocks:?}");
}

// spec: ZAM-134, EDIT-158, EDIT-162
#[test]
fn zam_134_the_words_of_the_kinds_draw_as_built_in_types_and_a_vaults_own_type_wins() {
    let cases = [("zammad-in", Kind::Info), ("zammad-out", Kind::Success), ("zammad-internal", Kind::Warning), ("ZAMMAD-SYSTEM", Kind::Quote), ("zammad-other", Kind::Note)];
    super::custom::set(&[]);
    for (word, kind) in cases {
        assert_eq!(Kind::from_word(word), kind, "{word}");
    }
    super::custom::set(&[super::custom::CustomType { name: "zammad-in".into(), colour: "#e0a030".into(), ..Default::default() }]);
    assert!(matches!(Kind::from_word("zammad-in"), Kind::Custom(_)));
    assert_eq!(Kind::from_word("zammad-out"), Kind::Success);
    super::custom::set(&[]);
}

// spec: EDIT-483
#[test]
fn edit_483_group_is_drawn_as_the_attendee_list_is_and_a_type_of_the_vault_wins() {
    assert_eq!(Kind::from_word("Group"), Kind::Group);
    assert_eq!(super::icons::path(Kind::Group.shape()), super::icons::path(Kind::Attendees));
    for p in [super::palette::print(Kind::Group), super::palette::print(Kind::Attendees)] {
        assert_eq!(p.bar, super::palette::print(Kind::Attendees).bar);
    }
    assert!(!Kind::BUILTIN.contains(&Kind::Group), "no type of the pickers");
    assert!(super::export::site_css().contains(".callout[data-callout=\"group\"]"));
}

// spec: EDIT-483
#[test]
fn edit_483_a_type_group_of_the_vault_wins_over_the_built_in_word() {
    super::custom::set(&[super::custom::CustomType { name: "group".into(), colour: "#e0a030".into(), ..Default::default() }]);
    assert!(matches!(Kind::from_word("group"), Kind::Custom(_)));
    super::custom::set(&[]);
    assert_eq!(Kind::from_word("group"), Kind::Group);
}
