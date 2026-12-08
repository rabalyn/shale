//! The layer between the note and the text box (EDIT-240 to EDIT-243, #399, ADR-0035 step 3): the conversions of `Base` and `View`,
//! the selection read and set in chars of the note, and a text box that starts at a later line of the note answering, in the
//! chars, bytes and lines of the note, what the text box of the whole note answers.

use super::tests::vault_for_tests;
use super::*;
use egui::epaint::ClippedShape;
use egui::{Event, PointerButton, RawInput};

/// The lines of the note that the second editor leaves out of its text box: 6 lines, with a char of two bytes in the first.
const PREFIX: &str = "Ünïcödé intro line\nA second line with a [[Start here]] link, a paragraph\n- a list item\n- [ ] a task of the part left out\n\n<div style=\"page-break-after: always\"></div>\n";
const SKIPPED: usize = 6;

/// The rest of the note: headings, a link, a formula, two tasks, a page break, matches of the find bar, a long line.
const REST: &str = "# First heading\nSome text with a [[Notes and links]] link, `code` and $x^2$ math.\n\n- [ ] open task\n- [x] done task\n\n<div style=\"page-break-after: always\"></div>\n\n## Second heading\nA last paragraph that is long enough to wrap onto a second row of the box, with one more paragraph word in it.";

/// An egui context and a clock that run frames of an editor and keep the shapes of each (the shared harness keeps only texts).
struct Rig {
    ctx: egui::Context,
    time: f64,
}

impl Rig {
    fn new() -> Rig {
        Rig { ctx: egui::Context::default(), time: 0.0 }
    }

    fn frame(&mut self, ed: &mut NoteEditor, text: &mut String, vault: &Vault, events: Vec<Event>) -> (Vec<ClippedShape>, Option<EditorAction>) {
        self.time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(self.time), events, ..Default::default() };
        let mut action = None;
        let mut out = self.ctx.run_ui(raw, |ui| {
            crate::overlay::begin_frame(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let (_, a) = ed.show(ui, text, vault, Note { rel: Path::new("Start here.md"), undo: &mut crate::undo::Histories::default() }, &EditorFonts::uniform(15.0), false);
                if a.is_some() {
                    action = a;
                }
            });
        });
        out.textures_delta.clear();
        (out.shapes, action)
    }
}

/// Two editors on the same note: `whole` shows all of it in its text box, `part` leaves the first `SKIPPED` lines out.
struct Pair {
    vault: Vault,
    _dir: test_dir::TestDir,
    whole: (Rig, NoteEditor, String),
    part: (Rig, NoteEditor, String),
}

impl Pair {
    fn new(tag: &str) -> Pair {
        let (vault, dir) = vault_for_tests(tag);
        let note = format!("{PREFIX}{REST}");
        let make = |skip: usize| {
            let mut ed = NoteEditor::new(egui::Id::unique(format!("{tag}-{skip}")));
            ed.live_preview = true;
            ed.line_numbers = true;
            ed.numbered_headings = true;
            ed.skip_lines = skip;
            (Rig::new(), ed, note.clone())
        };
        let mut pair = Pair { vault, _dir: dir, whole: make(0), part: make(SKIPPED) };
        for _ in 0..3 {
            pair.frames(vec![]);
        }
        pair
    }

    /// One frame of each editor with the same events (positions are those of the screen: the caller gives each its own).
    fn frames(&mut self, events: Vec<Event>) -> [Vec<ClippedShape>; 2] {
        [Self::run(&mut self.whole, &self.vault, events.clone()).0, Self::run(&mut self.part, &self.vault, events).0]
    }

    fn run((rig, ed, text): &mut (Rig, NoteEditor, String), vault: &Vault, events: Vec<Event>) -> (Vec<ClippedShape>, Option<EditorAction>) {
        rig.frame(ed, text, vault, events)
    }

    fn views(&self) -> (View, View) {
        (self.whole.1.view.clone().expect("a frame was laid out"), self.part.1.view.clone().expect("a frame was laid out"))
    }

    /// How far up the part editor's text is: the height of the first lines in the whole editor.
    fn shift(&self) -> Vec2 {
        let (a, b) = self.views();
        let c = b.base().char;
        a.char_rect(c).unwrap().min - b.char_rect(c).unwrap().min
    }
}

fn close(a: Rect, b: Rect) -> bool {
    (a.min - b.min).abs().max_elem() < 0.05 && (a.max - b.max).abs().max_elem() < 0.05
}

fn press(p: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// A click at a place of each editor's screen: `at` is given for the editor it is called for.
fn click(pair: &mut Pair, at: impl Fn(&View) -> Pos2) -> (Option<EditorAction>, Option<EditorAction>) {
    let (a, b) = pair.views();
    let (pa, pb) = (at(&a), at(&b));
    let mut actions = vec![];
    for (p, side) in [(pa, 0), (pb, 1)] {
        let target = if side == 0 { &mut pair.whole } else { &mut pair.part };
        Pair::run(target, &pair.vault, vec![Event::PointerMoved(p)]);
        Pair::run(target, &pair.vault, vec![press(p, true)]);
        actions.push(Pair::run(target, &pair.vault, vec![press(p, false)]).1);
    }
    let b = actions.pop().unwrap();
    (actions.pop().unwrap(), b)
}

/// The painted texts with their places, in the layers of the shapes of one frame.
fn texts(shapes: &[ClippedShape]) -> Vec<(String, Pos2)> {
    fn walk(s: &egui::Shape, out: &mut Vec<(String, Pos2)>) {
        match s {
            egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.pos)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

/// The rectangles of one fill, in the layers of the shapes of one frame.
fn rects_filled(shapes: &[ClippedShape], fill: egui::Color32) -> Vec<Rect> {
    fn walk(s: &egui::Shape, fill: egui::Color32, out: &mut Vec<Rect>) {
        match s {
            egui::Shape::Rect(r) if r.fill == fill => out.push(r.rect),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, fill, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, fill, &mut out));
    out
}

fn selection_of(ed: &NoteEditor, ctx: &egui::Context) -> Option<(usize, usize)> {
    ed.selection(ctx).map(|r| (r.primary.index.0, r.secondary.index.0))
}

// spec: EDIT-241
#[test]
fn edit_241_the_view_converts_between_the_note_and_the_box_and_finds_places_on_the_screen() {
    let note = "one\ntwo é\nthree\nfour";
    let base = Base::at_line(note, 1);
    assert_eq!(base, Base { byte: 4, char: 4, line: 1 });
    let base = Base::at_line("é\ntwo\nthree", 1);
    assert_eq!(base, Base { byte: 3, char: 2, line: 1 }, "a char of two bytes before the box: the byte and the char base differ");
    assert_eq!((base.to_note_byte(0), base.to_note_char(0), base.to_note_line(0)), (3, 2, 1));
    assert_eq!((base.to_slice_byte(5), base.to_slice_char(5), base.to_slice_line(1)), (Some(2), Some(3), Some(0)));
    assert_eq!((base.to_slice_byte(2), base.to_slice_char(1), base.to_slice_line(0)), (None, None, None), "before the box: no place in it");
    assert_eq!(base.to_note_bytes(1..4), 4..7);
    assert_eq!(base.to_slice_bytes(4..7), Some(1..4));
    assert_eq!(base.to_slice_bytes(2..7), None);
    assert_eq!(base.to_slice_line_range(&(0..5)), 0..4, "a range that starts before the box starts at its first line");
    assert!(Base::WHOLE.is_whole() && !base.is_whole());
    assert_eq!(Base::at_line(note, 99), Base { byte: note.len(), char: note.chars().count(), line: 99 }, "past the end: the end");

    // a laid-out box: where a char of the note is, and which char is at a place
    let (vault, _dir) = vault_for_tests("view-convert");
    let mut text = "first\nsecond line\nthird line\nfourth".to_string();
    let mut ed = NoteEditor::new(egui::Id::unique("view-convert"));
    ed.skip_lines = 1;
    let mut rig = Rig::new();
    for _ in 0..3 {
        rig.frame(&mut ed, &mut text, &vault, vec![]);
    }
    let v = ed.view.clone().unwrap();
    assert_eq!(v.base(), Base { byte: 6, char: 6, line: 1 });
    assert_eq!(v.text(), "second line\nthird line\nfourth");
    assert_eq!((v.to_slice_byte(6), v.to_slice_byte(5), v.to_slice_byte(text.len()), v.to_slice_byte(text.len() + 1)), (Some(0), None, Some(v.text().len()), None));
    assert_eq!((v.to_slice_char(6), v.to_slice_char(5), v.to_slice_char(text.chars().count() + 1)), (Some(0), None, None));
    assert_eq!((v.to_slice_line(1), v.to_slice_line(0), v.to_slice_line(3), v.to_slice_line(4)), (Some(0), None, Some(2), None));
    assert_eq!(v.to_slice_bytes(6..8), Some(0..2));
    assert!(v.char_rect(5).is_none() && v.byte_rect(5).is_none(), "the char before the box is not on its screen");
    let (a, b) = (v.char_rect(6).unwrap(), v.char_rect(13).unwrap());
    assert!(b.min.y > a.min.y && (a.min.x - v.pos().x).abs() < 1.0, "the first char of the box is at its top left, the char of line 3 is lower");
    assert_eq!(v.byte_rect(13), v.char_rect(13));
    assert_eq!(v.char_at(a.center() + Vec2::new(0.0, 0.5)), 6);
    assert_eq!(v.char_at(Pos2::new(5000.0, b.center().y)), 6 + "second line\nthird line".chars().count(), "right of a line: its end");
    assert_eq!(v.char_under(Pos2::new(5000.0, 10.0)), None, "beside the text");
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0));
    assert_eq!((v.visible_chars(screen), v.visible_bytes(screen)), (6..text.chars().count(), 6..text.len()));
    assert_eq!(v.visible_lines(screen), 1..4);
    assert_eq!(v.visible_chars(Rect::from_min_size(Pos2::new(0.0, 5000.0), Vec2::new(10.0, 10.0))), 6 + v.index().len_chars()..6 + v.index().len_chars(), "far below: nothing");
    assert_eq!(v.top_line(screen), Some(1));
    assert_eq!(ed.char_at(a.center() + Vec2::new(0.0, 0.5)), Some(6), "the file drop asks for a char of the note");
    let r = v.range_to_note(CCursorRange { primary: CCursor::new(2), secondary: CCursor::new(0), h_pos: Some(3.0) });
    assert_eq!((r.primary.index.0, r.secondary.index.0, r.h_pos), (8, 6, Some(3.0)));
}

// spec: EDIT-240
#[test]
fn edit_240_the_selection_is_read_and_set_in_chars_of_the_note_whatever_the_base() {
    let ctx = egui::Context::default();
    let id = egui::Id::unique("sel");
    let range = |a: usize, b: usize, h: Option<f32>| CCursorRange { primary: CCursor::new(a), secondary: CCursor::new(b), h_pos: h };
    let raw = |ctx: &egui::Context| egui::text_edit::TextEditState::load(ctx, id).and_then(|s| s.cursor.char_range()).map(|r| (r.primary.index.0, r.secondary.index.0, r.h_pos));
    for char_base in [0, 10] {
        let sel = Sel { id, base: Base { byte: char_base, char: char_base, line: 0 } };
        assert_eq!(sel.get(&ctx), None, "none before one was placed");
        assert!(!sel.has_state(&ctx));
        sel.set(&ctx, range(char_base + 5, char_base + 2, Some(7.5)));
        assert_eq!(raw(&ctx), Some((5, 2, Some(7.5))), "the box has the chars of its own text, the moving end first");
        let got = sel.get(&ctx).unwrap();
        assert_eq!((got.primary.index.0, got.secondary.index.0, got.h_pos), (char_base + 5, char_base + 2, Some(7.5)), "the note's chars, h_pos as it is");
        sel.set(&ctx, range(1, char_base + 3, None));
        assert_eq!(raw(&ctx), Some((0, 3, None)), "an end before the box is at its start");
        sel.set_opt(&ctx, None);
        assert_eq!(sel.get(&ctx), None, "set_opt none takes the selection away");
    }
    // the undo points of the box: made only for a box of the whole note
    let (whole, part) = (Sel { id, base: Base::WHOLE }, Sel { id, base: Base { byte: 3, char: 3, line: 1 } });
    whole.record_before(&ctx, "old text");
    assert!(egui::text_edit::TextEditState::load(&ctx, id).unwrap().undoer().has_undo(&(range(0, 0, None), "other".to_string())));
    whole.drop_undo_points(&ctx);
    assert!(!egui::text_edit::TextEditState::load(&ctx, id).unwrap().undoer().has_undo(&(range(0, 0, None), "other".to_string())));
    part.record_edit(&ctx, "before", "after", range(4, 4, None));
    assert_eq!(raw(&ctx), Some((1, 1, None)), "the selection is set, in the box's chars");
    assert!(!egui::text_edit::TextEditState::load(&ctx, id).unwrap().undoer().has_undo(&(range(0, 0, None), "other".to_string())), "no snapshot of a text that is not the box's");
}

// spec: EDIT-240
#[test]
fn edit_240_a_base_that_moves_keeps_the_selection_at_its_place_in_the_note() {
    let (vault, _dir) = vault_for_tests("view-rebase");
    let mut text = "zero\none\ntwo three\nfour".to_string();
    let mut ed = NoteEditor::new(egui::Id::unique("view-rebase"));
    let mut rig = Rig::new();
    rig.frame(&mut ed, &mut text, &vault, vec![]);
    ed.set_selection(&rig.ctx, CCursorRange::two(CCursor::new(14), CCursor::new(9)));
    for skip in [2, 1, 0, 3] {
        ed.skip_lines = skip;
        rig.frame(&mut ed, &mut text, &vault, vec![]);
        let base = ed.view.as_ref().unwrap().base();
        assert_eq!(base.line, skip);
        assert_eq!(selection_of(&ed, &rig.ctx), Some((14.max(base.char), 9.max(base.char))), "the selection is where it was in the note (an end before the box is at its start)");
        let raw = egui::text_edit::TextEditState::load(&rig.ctx, ed.id).and_then(|s| s.cursor.char_range()).unwrap();
        assert_eq!(raw.primary.index.0, 14usize.saturating_sub(base.char).max(0).min(text.chars().count() - base.char), "the box has the chars of its own text");
        // (an end that the base passed stays at the start of the box: set it again for the next base)
        ed.set_selection(&rig.ctx, CCursorRange::two(CCursor::new(14), CCursor::new(9)));
    }
}

// spec: EDIT-243
#[test]
fn edit_243_a_box_that_starts_at_a_later_line_answers_in_the_chars_of_the_note() {
    let mut pair = Pair::new("later-line");
    let (a, b) = pair.views();
    let base = Base { byte: PREFIX.len(), char: PREFIX.chars().count(), line: SKIPPED };
    assert_eq!(b.base(), base);
    assert!(base.byte > base.char, "the first line has a char of two bytes, so the byte, char and line bases differ");
    assert!(a.base().is_whole());
    assert_eq!(b.text(), &pair.part.2[base.byte..], "the text of the box is the note from the base on");
    let total = pair.part.2.chars().count();
    let shift = pair.shift();
    assert!(shift.y > 50.0 && shift.x.abs() < 0.05, "the first lines are above, not beside: {shift:?}");

    // where a char of the note is, and which char is at a place
    for c in (base.char..total).step_by(3).chain([total]) {
        let (ra, rb) = (a.char_rect(c).unwrap(), b.char_rect(c).unwrap());
        assert!(close(ra.translate(-shift), rb), "char {c}: {ra:?} against {rb:?}");
        assert_eq!(a.byte_rect(markdown::char_to_byte(&pair.whole.2, c)), Some(ra));
        assert_eq!(b.byte_rect(markdown::char_to_byte(&pair.part.2, c)), Some(rb));
        let (pa, pb) = (ra.center() + Vec2::new(2.0, 0.0), rb.center() + Vec2::new(2.0, 0.0));
        let (ca, cb) = (a.char_at(pa), b.char_at(pb));
        assert!(ca == cb && cb >= base.char, "char {c}: {ca} against {cb}");
        assert_eq!(a.char_under(pa), b.char_under(pb), "char {c}");
    }
    assert_eq!(pair.part.1.char_at(b.char_rect(base.char + 3).unwrap().center()), Some(base.char + 3));
    assert!(b.char_rect(base.char - 1).is_none() && b.char_rect(0).is_none(), "the chars of the lines left out are not on the screen");

    // the lines and bytes in view, and the line at the top (LINK-028)
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0));
    assert_eq!(b.visible_lines(screen).start, SKIPPED);
    assert_eq!(b.visible_bytes(screen).start, base.byte);
    assert_eq!((pair.part.1.top_line, pair.whole.1.top_line), (Some(SKIPPED), Some(0)));

    // the numbers of the gutter are those of the lines of the note, and the numbers of the headings those of the headings
    let [shapes_a, shapes_b] = pair.frames(vec![]);
    let (a, b) = pair.views();
    let numbers = |shapes: &[ClippedShape], view: &View| -> Vec<(usize, f32)> { texts(shapes).into_iter().filter(|(t, p)| p.x < view.pos().x - 0.5 && t.chars().all(|c| c.is_ascii_digit())).map(|(t, p)| (t.parse().unwrap(), p.y)).collect() };
    let (na, nb) = (numbers(&shapes_a, &a), numbers(&shapes_b, &b));
    assert_eq!(nb.first().map(|n| n.0), Some(SKIPPED + 1), "the first line of the box is line 7 of the note: {nb:?}");
    assert!(nb.windows(2).all(|w| w[1].0 == w[0].0 + 1), "one number for each line, in order: {nb:?}");
    for (n, y) in nb.iter().filter(|(n, _)| na.iter().any(|(m, _)| m == n)) {
        let ya = na.iter().find(|(m, _)| m == n).unwrap().1;
        assert!((ya - shift.y - y).abs() < 0.1, "number {n}: {ya} against {y}");
    }
    assert!(nb.iter().filter(|(n, _)| na.iter().any(|(m, _)| m == n)).count() > 8, "most of the numbers are in both: {na:?} {nb:?}");
    let heading_numbers = |shapes: &[ClippedShape], view: &View| -> Vec<(String, f32)> { texts(shapes).into_iter().filter(|(t, p)| p.x >= view.pos().x - 0.5 && !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.')).map(|(t, p)| (t, p.y)).collect() };
    let (ha, hb) = (heading_numbers(&shapes_a, &a), heading_numbers(&shapes_b, &b));
    assert_eq!(hb.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(), ["1", "1.1"], "the headings of the box are numbered: {hb:?}");
    assert_eq!(ha.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(), ["1", "1.1"]);
    for (x, y) in ha.iter().zip(&hb) {
        assert!((x.1 - shift.y - y.1).abs() < 0.1, "heading number {}: {} against {}", x.0, x.1, y.1);
    }
    let breaks = |shapes: &[ClippedShape]| -> Vec<f32> { texts(shapes).into_iter().filter(|(t, _)| t == "Page break").map(|(_, p)| p.y).collect() };
    assert_eq!((breaks(&shapes_a).len(), breaks(&shapes_b).len()), (2, 1), "the page break of the lines left out is not drawn");
    assert!((breaks(&shapes_a)[1] - shift.y - breaks(&shapes_b)[0]).abs() < 0.1);

    // a jump to a char of the note puts the selection there
    let target = base.char + "# First heading\nSome te".chars().count();
    pair.whole.1.pending_cursor = Some(target);
    pair.part.1.pending_cursor = Some(target);
    pair.frames(vec![]);
    pair.frames(vec![]);
    assert_eq!((selection_of(&pair.whole.1, &pair.whole.0.ctx), selection_of(&pair.part.1, &pair.part.0.ctx)), (Some((target, target)), Some((target, target))));
    let raw = egui::text_edit::TextEditState::load(&pair.part.0.ctx, pair.part.1.id).and_then(|s| s.cursor.char_range()).unwrap();
    assert_eq!(raw.primary.index.0, target - base.char, "the box has the char of its own text");

    // a click puts the selection at the same char of the note, and typing there changes the note at the same place
    click(&mut pair, |v| v.char_rect(base.char + "# First heading\nSome text with a [[Notes and links]] link, `co".chars().count()).unwrap().center() + Vec2::new(1.0, 0.0));
    let (sa, sb) = (selection_of(&pair.whole.1, &pair.whole.0.ctx), selection_of(&pair.part.1, &pair.part.0.ctx));
    assert!(sa.is_some() && sa == sb && sa.unwrap().0 >= base.char, "the click selects the same char of the note: {sa:?} {sb:?}");
    pair.frames(vec![Event::Text("Z".to_string())]);
    pair.frames(vec![]);
    assert_eq!(pair.whole.2, pair.part.2, "the same edit of the note");
    assert!(pair.part.2.starts_with(PREFIX) && pair.part.2.contains("`coZde`") || pair.part.2.contains('Z'), "{}", pair.part.2);
    assert_eq!(pair.part.2.matches('Z').count(), 1);
    let (sa, sb) = (selection_of(&pair.whole.1, &pair.whole.0.ctx), selection_of(&pair.part.1, &pair.part.0.ctx));
    assert_eq!(sa, sb, "the cursor after the typed char");
}

// spec: EDIT-243
#[test]
fn edit_243_tasks_links_formulas_and_matches_of_a_box_that_starts_at_a_later_line_are_those_of_the_note() {
    let mut pair = Pair::new("later-line-marks");
    let base = pair.views().1.base();
    let shift = pair.shift();

    // the boxes of the tasks: the byte of each check is a byte of the note, the task of the lines left out has none
    let (ta, tb) = (pair.whole.1.task_boxes.clone(), pair.part.1.task_boxes.clone());
    assert_eq!(ta.len(), 3, "a task in the lines left out and two in the box: {ta:?}");
    assert_eq!(tb.len(), 2, "{tb:?}");
    for (ra, byte) in ta.iter().filter(|(_, byte)| *byte >= base.byte) {
        let rb = tb.iter().find(|(_, x)| x == byte).unwrap_or_else(|| panic!("the box at byte {byte} is missing: {tb:?}")).0;
        assert!(close(ra.translate(-shift), rb), "{ra:?} against {rb:?}");
        assert_eq!(&pair.part.2[*byte..*byte + 1], " ", "the byte is that of the check in the note");
    }
    let (first_whole, first_part) = (ta.iter().find(|(_, x)| *x >= base.byte).unwrap().0, tb[0].0);
    // a click on the box ticks that task of the note
    let before = pair.part.2.clone();
    for (side, p) in [(0, first_whole.center()), (1, first_part.center())] {
        let target = if side == 0 { &mut pair.whole } else { &mut pair.part };
        Pair::run(target, &pair.vault, vec![Event::PointerMoved(p)]);
        Pair::run(target, &pair.vault, vec![press(p, true)]);
        Pair::run(target, &pair.vault, vec![press(p, false)]);
    }
    assert_eq!(pair.part.2, before.replacen("- [ ] open task", "- [x] open task", 1), "the task of the note is ticked, in the box and in the whole note");
    assert_eq!(pair.whole.2, pair.part.2);
    pair.frames(vec![]);

    // a click on a link follows it
    let at = |v: &View| v.char_rect(base.char + "# First heading\nSome text with a [[Notes".chars().count()).unwrap().center();
    let (aa, ab) = click(&mut pair, at);
    for action in [aa, ab] {
        match action {
            Some(EditorAction::OpenLink { target, .. }) => assert_eq!(target, "Notes and links"),
            Some(_) => panic!("the click on the link did another thing"),
            None => panic!("the click on the link did not follow it"),
        }
    }

    // the matches of the find bar: those of the box are painted, the one of the lines left out is not
    for (_, ed, text) in [&mut pair.whole, &mut pair.part] {
        ed.find.text = "paragraph".to_string();
        ed.find.refresh(text, crate::find_bar::Options::default());
        ed.find.open = true;
        ed.find.set_current(Some(1), false);
    }
    let [shapes_a, shapes_b] = pair.frames(vec![]);
    let pal = theme::palette();
    for fill in [pal.find_match_bg, pal.find_current_bg] {
        let (ra, rb) = (rects_filled(&shapes_a, fill), rects_filled(&shapes_b, fill));
        let ra: Vec<Rect> = ra.into_iter().filter(|r| r.min.y > shift.y).collect();
        assert_eq!(ra.len(), rb.len(), "the matches in the box: {ra:?} against {rb:?}");
        for (x, y) in ra.iter().zip(&rb) {
            assert!(close(x.translate(-shift), *y), "{x:?} against {y:?}");
        }
    }
    assert_eq!(rects_filled(&shapes_b, pal.find_match_bg).len() + rects_filled(&shapes_b, pal.find_current_bg).len(), 2, "two matches in the box");
    assert_eq!(pair.whole.1.find.matches().len(), 3);

    // the formula under a point: where it is in the note
    let formula = pair.part.2.find("$x^2$").unwrap();
    let (a, b) = pair.views();
    let (la, lb) = (pair.whole.1.layout.last_laid().unwrap(), pair.part.1.layout.last_laid().unwrap());
    let c = markdown::byte_to_char(&pair.part.2, formula);
    let (pa, pb) = (a.char_rect(c).unwrap().center() + Vec2::new(4.0, 0.0), b.char_rect(c).unwrap().center() + Vec2::new(4.0, 0.0));
    let (ha, hb) = (math_mark_hit(&la.formulas, &a, 900.0, pa), math_mark_hit(&lb.formulas, &b, 900.0, pb));
    let (ha, hb) = (ha.expect("a formula under the point in the whole note"), hb.expect("a formula under the point in the box"));
    assert_eq!((&ha.source, &ha.tex), (&hb.source, &hb.tex));
    assert_eq!(ha.region, hb.region, "the place of the formula is a place of the note");
    assert_eq!(&pair.part.2[hb.region.clone()], "$x^2$");
}
