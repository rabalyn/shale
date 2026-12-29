//! The window of the note editor (EDIT-245 to EDIT-256, ADR-0035 step 3, #399): a note shown through a window of a few blocks answers as
//! the same note shown whole does. The differential test runs two editors on the same generated note with the same seeded events (keys,
//! typing, paste, clicks, wheel, undo, toolbar and fold commands) and compares what a person could see or lose: the text, the selection in
//! chars of the note, and the places of the chars that are in view in both.

use super::tests::vault_for_tests;
use super::*;
use egui::{Event, PointerButton, RawInput};

/// How many lines the generated notes of the differential tests have (`SHALE_WINDOW_LINES`; the default run is short).
fn test_lines() -> usize {
    std::env::var("SHALE_WINDOW_LINES").ok().and_then(|s| s.parse().ok()).unwrap_or(400)
}

/// The first seed of the differential tests (`SHALE_WINDOW_FIRST`, default 1): a long run is split into ranges of seeds.
fn first_seed() -> u64 {
    std::env::var("SHALE_WINDOW_FIRST").ok().and_then(|s| s.parse().ok()).unwrap_or(1)
}

/// Whether the notes of the differential tests hold Mermaid, query and carousel blocks (`SHALE_WINDOW_RICH=0` leaves them out).
fn rich_notes() -> bool {
    std::env::var("SHALE_WINDOW_RICH").map_or(true, |v| v != "0")
}

/// A seeded generator (xorshift): the same seed gives the same notes and events.
pub(super) struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// A note of about `lines` lines made of the things the editor treats specially, in an order the seed chooses.
pub(super) fn generated_note(seed: u64, lines: usize) -> String {
    generated_note_with(seed, lines, false)
}

/// The same, and with `rich` also with a Mermaid block, a query block and a carousel (their rows are not the rows of their text).
pub(super) fn generated_note_with(seed: u64, lines: usize, rich: bool) -> String {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9) | 1);
    let mut out = String::from("---\ntitle: Window test\ntags: [a, b]\n---\n# The note\n\n");
    let words = ["alpha", "beta", "Ünïcödé", "gamma", "😀", "delta", "[[Start here]]", "**bold**", "`code`", "epsilon", "zeta", "$x^2$", "eta", "theta"];
    let mut h = 0;
    while out.lines().count() < lines {
        match rng.below(if rich { 17 } else { 14 }) {
            14 => out.push_str("```mermaid\ngraph TD\n  A-->B\n```\n\n"),
            15 => out.push_str("```query\ntag:#a\n```\n\n"),
            16 => out.push_str("> [!carousel] Layers\n> ![[a.png|First]]\n> ![[b.png|Second]]\n\n"),
            0 => {
                h += 1;
                out.push_str(&format!("{} Heading {h}\n\n", "#".repeat(2 + rng.below(3))));
            }
            1 => out.push_str("- [ ] a task\n- [x] done\n- plain item\n  - nested item\n\n"),
            2 => out.push_str("| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n\n"),
            3 => out.push_str("```rust\nfn main() {\n\n    println!(\"hi\");\n}\n```\n\n"),
            4 => out.push_str("> [!note] A callout\n> with a body\n> and more\n\n"),
            5 => out.push_str("$$\nx^2 + y^2\n$$\n\n"),
            6 => out.push_str("1. one\n2. two\n3. three\n\n"),
            7 => out.push_str("A footnote reference[^1] in a line.\n\n[^1]: The footnote.\n\n"),
            9 => out.push_str("![[missing picture.png]]\n\nA line after the embed.\n\n"),
            8 => {
                // one long wrapped paragraph
                let n = 40 + rng.below(160);
                let p: Vec<&str> = (0..n).map(|_| words[rng.below(words.len())]).collect();
                out.push_str(&p.join(" "));
                out.push_str("\n\n");
            }
            _ => {
                let n = 3 + rng.below(25);
                let p: Vec<&str> = (0..n).map(|_| words[rng.below(words.len())]).collect();
                out.push_str(&p.join(" "));
                out.push_str("\n\n");
            }
        }
    }
    // some seeds: one huge block (a code fence of hundreds of lines) and Windows line breaks
    if seed.is_multiple_of(5) {
        out.push_str("```text\n");
        (0..700).for_each(|i| out.push_str(&format!("line {i} of a very long code block\n")));
        out.push_str("```\n\nafter the huge block\n");
    }
    if seed.is_multiple_of(3) {
        out = out.replace('\n', "\r\n");
    }
    out
}

/// A frame loop: a screen of `height` points with the editor in a scroll area, as the app shows it.
pub(super) struct Rig {
    pub ctx: egui::Context,
    /// how long the last frame said it could wait for the next one
    pub delay: std::time::Duration,
    pub(super) time: f64,
    pub(super) height: f32,
    pub(super) id: egui::Id,
    pub undo: crate::undo::Histories,
    /// the scroll offset of the note after the last frame
    pub offset: f32,
    /// the keyboard modifiers that are down in the frames
    pub modifiers: Modifiers,
    /// the modifiers the context was last told about
    sent: Modifiers,
    /// what the frames asked to copy to the clipboard
    pub copied: Vec<String>,
    /// the texts painted in the last frame and where
    pub rects: Vec<(String, Rect)>,
}

impl Rig {
    pub fn new(height: f32) -> Rig {
        Rig {
            ctx: egui::Context::default(),
            delay: std::time::Duration::MAX,
            time: 0.0,
            height,
            id: egui::Id::unique("note-scroll"),
            undo: Default::default(),
            offset: 0.0,
            modifiers: Modifiers::NONE,
            sent: Modifiers::NONE,
            copied: Vec::new(),
            rects: Vec::new(),
        }
    }

    pub fn frame(&mut self, ed: &mut NoteEditor, text: &mut String, vault: &Vault, events: Vec<Event>) -> Option<EditorAction> {
        self.time += 0.05;
        let mut events = events;
        if self.sent != self.modifiers {
            events.insert(0, Event::ModifiersChanged(self.modifiers));
            self.sent = self.modifiers;
        }
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, self.height))), time: Some(self.time), events, ..Default::default() };
        let mut action = None;
        let (id, undo) = (self.id, &mut self.undo);
        let mut offset = 0.0;
        let mut out = self.ctx.run_ui(raw, |ui| {
            crate::overlay::begin_frame(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                let area = egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
                    let (_, a) = ed.show(ui, text, vault, Note { rel: Path::new("Start here.md"), undo }, &EditorFonts::uniform(15.0), false);
                    ui.add_space(120.0);
                    if a.is_some() {
                        action = a;
                    }
                });
                offset = area.state.clamped_offset().y;
            });
        });
        self.offset = offset;
        fn walk(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match s {
                egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        self.rects.clear();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut self.rects));
        out.textures_delta.clear();
        self.copied.extend(out.platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None }));
        self.delay = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(std::time::Duration::MAX, |v| v.repaint_delay);
        action
    }
}

/// Ctrl, as the keyboard gives it on Linux and Windows.
pub(super) const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
/// Cmd, as the keyboard gives it on a Mac.
pub(super) const CMD: Modifiers = Modifiers { alt: false, ctrl: false, shift: false, mac_cmd: true, command: true };

pub(super) fn key(k: Key, mods: Modifiers) -> Event {
    Event::Key { key: k, physical_key: Some(k), pressed: true, repeat: false, modifiers: mods }
}

pub(super) fn press_with(p: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers }
}

/// Two editors on the same note: `whole` holds all of it in its text box, `part` shows it through the window.
pub(super) struct Duo {
    pub(super) vault: Vault,
    pub(super) _dir: test_dir::TestDir,
    pub(super) whole: (Rig, NoteEditor, String),
    pub(super) part: (Rig, NoteEditor, String),
    /// the char the last click was aimed at
    pub(super) clicked: Option<usize>,
    /// what the last click did, frame by frame
    pub(super) trace: Vec<String>,
}

impl Duo {
    pub(super) fn new(tag: &str, note: String, height: f32, vim: bool) -> Duo {
        let (vault, dir) = vault_for_tests(tag);
        let make = |whole: bool| {
            let mut ed = NoteEditor::new(egui::Id::unique(format!("{tag}-{whole}")));
            ed.live_preview = true;
            ed.vim_enabled = vim;
            ed.whole_window = whole;
            (Rig::new(height), ed, note.clone())
        };
        let mut duo = Duo { vault, _dir: dir, whole: make(true), part: make(false), clicked: None, trace: Vec::new() };
        // (the window measures every block of a note once, a frame at a time, and the text in view moves a little in the frame that learns a
        // height: a click that spans three frames lands elsewhere then, so the test begins when the measuring is done)
        for _ in 0..4 {
            duo.step(vec![]);
        }
        for _ in 0..4000 {
            if duo.part.1.win.blocks().all_measured() {
                break;
            }
            duo.step(vec![]);
        }
        duo.settle();
        duo
    }

    pub(super) fn side(&mut self, whole: bool) -> (&mut (Rig, NoteEditor, String), &Vault) {
        (if whole { &mut self.whole } else { &mut self.part }, &self.vault)
    }

    /// Frames without events until neither editor scrolls any more (a scroll is animated).
    pub(super) fn settle(&mut self) {
        let mut rest = 0;
        for _ in 0..60 {
            let before = (self.whole.0.offset, self.part.0.offset);
            self.step(vec![]);
            // (keys that the window held back for a frame are not done yet)
            rest = if before == (self.whole.0.offset, self.part.0.offset) && self.part.1.held_events() == 0 { rest + 1 } else { 0 };
            if rest >= 2 {
                break;
            }
        }
    }

    /// One frame of each editor with the same events.
    pub(super) fn step(&mut self, events: Vec<Event>) {
        for whole in [true, false] {
            let (s, vault) = self.side(whole);
            s.0.frame(&mut s.1, &mut s.2, vault, events.clone());
        }
    }

    /// Both editors run on this system: egui's text box and the editor's keys decide by it (on a Mac, Ctrl is the Emacs keys, #1326).
    pub(super) fn set_os(&mut self, os: egui::os::OperatingSystem) {
        for whole in [true, false] {
            self.side(whole).0 .0.ctx.set_os(os);
        }
    }

    /// The note in both editors' text boxes gets the keyboard and the cursor at the char `c`.
    pub(super) fn place(&mut self, c: usize) {
        for whole in [true, false] {
            let (s, _) = self.side(whole);
            s.1.restore_selection_chars(&s.0.ctx.clone(), &s.2.clone(), (c, c));
            s.1.request_focus = true;
        }
        for _ in 0..4 {
            self.step(vec![]);
        }
    }

    pub(super) fn selection(&self, whole: bool) -> Option<(usize, usize)> {
        let s = if whole { &self.whole } else { &self.part };
        s.1.selection_chars(&s.0.ctx)
    }

    /// The wheel of the mouse over the note, in both editors.
    pub(super) fn wheel(&mut self, dy: f32) {
        self.step(vec![
            Event::PointerMoved(Pos2::new(300.0, 100.0)),
            Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -dy), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE },
        ]);
    }
}

/// What a step does to both editors.
#[derive(Debug)]
enum Act {
    Events(Vec<Event>),
    Format(crate::format::Cmd),
    Fold(crate::fold::FoldCmd),
    /// a click on the char that this number picks among those both editors show
    Click(usize),
    /// a wheel far away, then a click with Shift on a char both show
    ShiftClick(usize, f32),
    /// a press, a wheel far away with the button down, a release (a drag across the note)
    Drag(usize, f32),
    /// the frames of an input method composing and committing
    Compose(usize),
    /// many events in one frame (a stall, key repeat)
    Batch(Vec<Event>),
}

/// Ctrl+A, Ctrl+Home, Ctrl+End (and Ctrl+Up and Ctrl+Down): the keys at which the window ends the frame of a batch.
fn is_edge_key(e: &Event) -> bool {
    matches!(e, Event::Key { key: Key::A | Key::Home | Key::End | Key::ArrowUp | Key::ArrowDown, modifiers, .. } if modifiers.ctrl)
}

fn changes_text(e: &Event) -> bool {
    matches!(e, Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(_) | Event::Key { key: Key::Backspace | Key::Delete, .. })
}

fn act_for(rng: &mut Rng, chars: usize) -> Act {
    match rng.below(56) {
        6 => Act::ShiftClick(rng.below(100_000), (rng.below(9000) as f32) - 2000.0),
        7 => Act::Drag(rng.below(100_000), (rng.below(12000) as f32) - 2000.0),
        8 => Act::Compose(rng.below(3)),
        // (the whole-note editor does undo, redo, Tab and Enter (lists) at the start of a frame, against the text and the selection the
        // frame began with, before the other keys of the frame: they are not in a batch, which must run in order)
        // Seed 36, step 78 found the other thing a batch must not do: the whole-note editor runs the whole batch in ONE frame, with the lines it
        // shows raw (the cursor's, EDIT-017) as they were when the frame began, while the window splits it at an edge key (Ctrl+A, Ctrl+Home,
        // Ctrl+End) and the next frame lays the heading line out again around the new cursor, so an Up or a Down that lands on a heading
        // ("## s", its marks hidden or not) ends in another column. The same keys in separate frames do that in the whole-note editor too, so
        // a batch with an edge key holds no Up or Down.
        9 | 10 => {
            let mut events: Vec<Event> = (0..2 + rng.below(40)).flat_map(|_| events_for(rng, chars)).filter(|e| !matches!(e, Event::Key { key: Key::Z | Key::Tab | Key::Enter, .. })).collect();
            if events.iter().any(is_edge_key) {
                events.retain(|e| !matches!(e, Event::Key { key: Key::ArrowUp | Key::ArrowDown, .. }));
                // (seed 67, step 7: an edge key that follows a change of the text in the same batch: the whole-note editor runs it against the
                // layout the frame began with, whose end is the old text's, while the window runs it in a frame of its own after the layout
                // of the new text. Such an edge key is left out; one before the first change of the text stays.)
                let mut changed = false;
                events.retain(|e| {
                    changed |= changes_text(e);
                    !(changed && is_edge_key(e))
                });
            }
            Act::Batch(events)
        }
        0 => Act::Format([crate::format::Cmd::Bold, crate::format::Cmd::Italic, crate::format::Cmd::Heading(2), crate::format::Cmd::Bullet, crate::format::Cmd::Quote][rng.below(5)]),
        1 => Act::Fold([crate::fold::FoldCmd::Toggle, crate::fold::FoldCmd::Fold, crate::fold::FoldCmd::Unfold, crate::fold::FoldCmd::FoldAll, crate::fold::FoldCmd::UnfoldAll][rng.below(5)]),
        2..=5 => Act::Click(rng.below(100_000)),
        _ => Act::Events(events_for(rng, chars)),
    }
}

impl Duo {
    fn act(&mut self, act: &Act) {
        match act {
            Act::Events(e) => {
                // typing that rests for a second is one step of the history: a key that the window held for a frame must not make the two editors
                // group the typing differently, so before an undo or a redo both rest
                if e.iter().any(|e| matches!(e, Event::Key { key: Key::Z | Key::Y, .. })) {
                    for _ in 0..25 {
                        self.step(vec![]);
                    }
                }
                self.step(e.clone())
            }
            Act::Format(cmd) => {
                for whole in [true, false] {
                    self.side(whole).0 .1.key_format(*cmd);
                }
                self.step(vec![]);
            }
            Act::Fold(cmd) => {
                for whole in [true, false] {
                    self.side(whole).0 .1.key_fold(*cmd);
                }
                self.step(vec![]);
            }
            Act::Batch(e) => self.step(e.clone()),
            Act::ShiftClick(pick, dy) => {
                self.wheel(*dy);
                self.settle();
                self.clicked = self.click_with(*pick, Modifiers::SHIFT);
            }
            Act::Drag(pick, dy) => self.clicked = self.drag(*pick, *dy),
            Act::Compose(how) => {
                let frames: [Vec<Event>; 3] = [
                    vec![Event::Ime(egui::ImeEvent::Preedit { text: "k".into(), active_range_chars: None })],
                    vec![Event::Ime(egui::ImeEvent::Preedit { text: "ka".into(), active_range_chars: None })],
                    vec![Event::Ime(egui::ImeEvent::Commit("か".into()))],
                ];
                // a composition that is committed, one that is cancelled, one that is cut off by a key
                for (i, f) in frames.into_iter().enumerate().take(if *how == 1 { 2 } else { 3 }) {
                    self.step(f);
                    self.settle();
                    if *how == 2 && i == 1 {
                        self.step(vec![key(Key::ArrowLeft, Modifiers::NONE)]);
                    }
                }
            }
            Act::Click(pick) => {
                let c = self.click(*pick);
                self.clicked = c;
            }
        }
    }

    /// A press on a char both editors show, the wheel `dy` points with the button down, a release where the pointer is: a drag across the
    /// note. The char pressed on, if there was one.
    pub(super) fn drag(&mut self, pick: usize, dy: f32) -> Option<usize> {
        let c = self.part.1.view.as_ref()?.char_at(Pos2::new(100.0, 80.0 + (pick % 200) as f32));
        let at = |s: &(Rig, NoteEditor, String)| s.1.view.as_ref().and_then(|v| v.char_rect(c)).map(|r| r.center()).filter(|p| p.y > 30.0 && p.y < s.0.height - 30.0);
        let (pw, pp) = (at(&self.whole)?, at(&self.part)?);
        for (whole, p) in [(true, pw), (false, pp)] {
            let (s, vault) = self.side(whole);
            for events in [vec![Event::PointerMoved(p)], vec![press_with(p, true, Modifiers::NONE)]] {
                s.0.frame(&mut s.1, &mut s.2, vault, events);
            }
        }
        self.wheel(dy);
        self.settle();
        let q = Pos2::new(200.0, 120.0 + (pick % 100) as f32);
        self.step(vec![Event::PointerMoved(q)]);
        self.step(vec![press_with(q, false, Modifiers::NONE)]);
        Some(c)
    }

    /// A click on a char that both editors show.
    pub(super) fn click(&mut self, pick: usize) -> Option<usize> {
        self.click_with(pick, Modifiers::NONE)
    }

    /// A click, with these modifiers down, on a char that both editors show.
    pub(super) fn click_with(&mut self, pick: usize, mods: Modifiers) -> Option<usize> {
        let screen = |h: f32| Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, h));
        let (Some(a), Some(b)) = (self.whole.1.view.clone(), self.part.1.view.clone()) else { return None };
        let (ca, cb) = (a.visible_chars(screen(self.whole.0.height)), b.visible_chars(screen(self.part.0.height)));
        let (from, to) = (ca.start.max(cb.start) + 2, ca.end.min(cb.end).saturating_sub(2));
        if to <= from {
            return None;
        }
        let c = from + pick % (to - from);
        // (a char at the edge of the screen may be half hidden in one editor and not in the other)
        let inside = |v: &View, h: f32| v.char_rect(c).is_some_and(|r| r.min.y > 30.0 && r.max.y < h - 30.0);
        if !inside(&a, self.whole.0.height) || !inside(&b, self.part.0.height) {
            return None;
        }
        let mut trace = Vec::new();
        for whole in [true, false] {
            let (s, vault) = self.side(whole);
            let Some(p) = s.1.view.as_ref().and_then(|v| v.char_rect(c)).map(|r| r.center()) else { continue };
            s.0.modifiers = mods;
            for events in [vec![Event::PointerMoved(p)], vec![press_with(p, true, mods)], vec![press_with(p, false, mods)]] {
                s.0.frame(&mut s.1, &mut s.2, vault, events);
                trace.push(format!("{} {p:?} -> {:?}", if whole { "whole" } else { "window" }, s.1.selection_chars(&s.0.ctx)));
            }
        }
        for whole in [true, false] {
            self.side(whole).0 .0.modifiers = Modifiers::NONE;
        }
        self.trace.extend(trace);
        Some(c)
    }
}

/// The events of one step, chosen by the seed: `chars` is the length of the note.
pub(super) fn events_for(rng: &mut Rng, chars: usize) -> Vec<Event> {
    let shift = |r: &mut Rng| if r.below(4) == 0 { Modifiers::SHIFT } else { Modifiers::NONE };
    let ctrl = |r: &mut Rng| if r.below(5) == 0 { CTRL } else { Modifiers::NONE };
    let words = ["x", "ä", "😀", "word ", "a b c", "\u{20ac}"];
    match rng.below(34) {
        0..=3 => vec![Event::Text(words[rng.below(words.len())].to_string())],
        4 => vec![key(Key::Enter, Modifiers::NONE)],
        5 | 6 => vec![key(Key::Backspace, ctrl(rng))],
        7 => vec![key(Key::Delete, ctrl(rng))],
        8..=11 => {
            let k = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown][rng.below(4)];
            vec![key(k, shift(rng) | ctrl(rng))]
        }
        12 => vec![key([Key::Home, Key::End][rng.below(2)], shift(rng))],
        13 => vec![key([Key::PageUp, Key::PageDown][rng.below(2)], shift(rng))],
        14 => vec![key([Key::Home, Key::End][rng.below(2)], CTRL | shift(rng))],
        15 | 16 => vec![
            Event::PointerMoved(Pos2::new(300.0, 100.0)),
            Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -(rng.below(6000) as f32) + 2000.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE },
        ],
        17 => vec![Event::Paste(format!("pasted {} text\nwith a line", rng.below(100)))],
        18 => vec![key(Key::Z, CTRL)],
        19 => vec![key(Key::Z, CTRL | Modifiers::SHIFT)],
        20 => vec![key(Key::A, CTRL), key(Key::ArrowRight, Modifiers::NONE)],
        24 => vec![Event::Cut],
        25 => vec![Event::Copy],
        26 => vec![key(Key::Tab, shift(rng))],
        27 => vec![key(Key::A, CTRL)],
        28 => vec![key(Key::End, CTRL | Modifiers::SHIFT)],
        29 => vec![key(Key::Home, CTRL | Modifiers::SHIFT), Event::Text("s".into())],
        30 => vec![key(Key::ArrowRight, CTRL | Modifiers::SHIFT); 1 + rng.below(30)],
        31 => vec![key(Key::ArrowDown, shift(rng)); 1 + rng.below(80)],
        32 => vec![key(Key::Delete, Modifiers::NONE), key(Key::ArrowLeft, Modifiers::NONE)],
        _ => {
            let _ = chars;
            vec![Event::Text("ö".to_string())]
        }
    }
}

/// The places on the screen of the chars that both editors show, relative to the first of them: the layout of what is in view.
pub(super) fn places(duo: &Duo) -> (Vec<Rect>, Vec<Rect>) {
    let (a, b) = (duo.whole.1.view.clone(), duo.part.1.view.clone());
    let (Some(a), Some(b)) = (a, b) else { return (vec![], vec![]) };
    let (ca, cb) = (a.visible_chars(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, duo.whole.0.height))), b.visible_chars(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, duo.part.0.height))));
    let (from, to) = (ca.start.max(cb.start), ca.end.min(cb.end));
    let step = ((to.saturating_sub(from)) / 40).max(1);
    let (mut ra, mut rb) = (vec![], vec![]);
    let mut c = from;
    while c < to {
        if let (Some(x), Some(y)) = (a.char_rect(c), b.char_rect(c)) {
            ra.push(x);
            rb.push(y);
        }
        c += step;
    }
    let rel = |v: Vec<Rect>| -> Vec<Rect> {
        let o = v.first().map_or(Vec2::ZERO, |r| r.min.to_vec2());
        v.into_iter().map(|r| r.translate(-o)).collect()
    };
    (rel(ra), rel(rb))
}

/// What differs between the two editors after a step, if anything.
pub(super) fn difference(duo: &Duo) -> Option<String> {
    if duo.whole.2 != duo.part.2 {
        let at = duo.whole.2.bytes().zip(duo.part.2.bytes()).position(|(a, b)| a != b).unwrap_or(duo.whole.2.len().min(duo.part.2.len()));
        let snip = |s: &str| s.chars().skip(s.char_indices().take_while(|(i, _)| *i < at).count().saturating_sub(30)).take(70).collect::<String>();
        return Some(format!("the text differs from byte {at} (lengths {} and {}): whole {:?}, window {:?}", duo.whole.2.len(), duo.part.2.len(), snip(&duo.whole.2), snip(&duo.part.2)));
    }
    let (a, b) = (duo.selection(true), duo.selection(false));
    if a != b {
        let near = |c: Option<(usize, usize)>| c.map(|(c, _)| duo.whole.2.chars().skip(c.saturating_sub(120)).take(240).collect::<String>());
        return Some(format!("the selection differs: whole {a:?}, window {b:?}; the text around the whole's cursor {:?}, around the window's {:?}", near(a), near(b)));
    }
    None
}

// spec: EDIT-237, EDIT-244, EDIT-245, EDIT-246, EDIT-248, EDIT-249, EDIT-253
#[test]
fn edit_253_the_window_answers_as_the_whole_note_does_for_seeded_events() {
    let seeds: u64 = std::env::var("SHALE_WINDOW_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let steps: usize = std::env::var("SHALE_WINDOW_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
    let mut partial_steps = 0;
    for seed in first_seed()..first_seed() + seeds {
        let note = generated_note_with(seed, test_lines(), rich_notes());
        let mut duo = Duo::new(&format!("diff{seed}"), note, 360.0, false);
        let mut rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
        let chars = duo.whole.2.chars().count();
        duo.place(chars / 3);
        let mut log: Vec<String> = Vec::new();
        let mut partial = 0;
        for step in 0..steps {
            let act = act_for(&mut rng, chars);
            let events = [format!("{act:?}")];
            let before = (duo.selection(true), duo.selection(false));
            let text_before = duo.whole.2.clone();
            duo.act(&act);
            let mid = (duo.selection(true), duo.selection(false));
            duo.settle();
            // typing is a step of the history when it rests for a second (and after 30 seconds of it): the two editors rest after a change
            // of the text, so that a key that the window held back a frame cannot make them cut the typing into steps at other keys
            if duo.whole.2 != text_before {
                for _ in 0..22 {
                    duo.step(vec![]);
                }
            }
            log.push(format!(
                "{} {} then {:?} -> {:?} -> {:?}; window base {:?} pending {:?}; text before {:?} after {:?} / {:?}",
                events[0].chars().take(20000).collect::<String>(),
                duo.clicked.take().map_or(String::new(), |c| format!("(click at char {c}: {:?}; {:?})", duo.whole.2.chars().skip(c.saturating_sub(10)).take(30).collect::<String>(), std::mem::take(&mut duo.trace))),
                before,
                mid,
                (duo.selection(true), duo.selection(false)),
                duo.part.1.base,
                duo.part.1.pending_cursor,
                text_before.chars().take(60).collect::<String>(),
                duo.whole.2.chars().take(60).collect::<String>(),
                duo.part.2.chars().take(60).collect::<String>()
            ));
            partial += usize::from(!duo.part.1.base.is_whole());
            if let Some(d) = difference(&duo) {
                let recent: Vec<&String> = log.iter().rev().take(14).collect();
                panic!("seed {seed} step {step}: {d}; the last events (newest first): {recent:?}");
            }
        }
        partial_steps += partial;
        let (a, b) = places(&duo);
        assert_eq!(a.len(), b.len(), "seed {seed}: the same chars are in view");
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            assert!((x.min - y.min).abs().max_elem() < 0.6, "seed {seed}: the char {i} in view is at {x:?} in the whole note and at {y:?} in the window");
        }
    }
    // at least 5% of the steps are made while the text box shows a part of the note
    assert!(partial_steps * 20 > seeds as usize * steps, "the text box showed a part of the note in {partial_steps} of {} steps", seeds as usize * steps);
}

/// The place on the screen of the cursor of the note, in the whole-note editor and in the window.
fn cursor_places(duo: &Duo) -> [Option<Rect>; 2] {
    let at = |whole: bool| {
        let s = if whole { &duo.whole } else { &duo.part };
        duo.selection(whole).and_then(|(c, _)| s.1.view.as_ref().and_then(|v| v.char_rect(c)))
    };
    [at(true), at(false)]
}

// spec: EDIT-299
#[test]
fn edit_299_a_key_with_a_far_cursor_and_a_drag_from_there_end_where_the_whole_note_ends() {
    // (the cursor in permille of the note, the wheel away from it, the wheel back toward it: a view below the cursor)
    let scenes = [(5, 5600.0, 0.0), (5, 3000.0, 0.0)];
    for (seed, ppp) in [(8, 1.0), (3, 1.0), (8, 2.0), (3, 2.0)] {
        for (permille, away, back) in scenes {
            for key_event in [key(Key::Enter, Modifiers::NONE), Event::Text("q".into())] {
                let mut duo = Duo::new(&format!("edge{seed}"), generated_note_with(seed, test_lines(), rich_notes()), 360.0, false);
                // (the same on a screen of two pixels to the point: the rectangles are rounded to pixels there)
                for s in [&duo.whole, &duo.part] {
                    s.0.ctx.set_pixels_per_point(ppp);
                }
                for _ in 0..4000 {
                    if duo.part.1.win.blocks().all_measured() {
                        break;
                    }
                    duo.step(vec![]);
                }
                duo.settle();
                let at = duo.whole.2.chars().count() * permille / 1000;
                duo.place(at);
                for dy in [away, back].into_iter().filter(|dy| *dy != 0.0) {
                    duo.wheel(dy);
                    duo.settle();
                }
                // a key that acts on a cursor that is far from the view: the view goes to the cursor, to the edge it came to
                duo.step(vec![key_event]);
                duo.settle();
                let what = format!("seed {seed}, {ppp} pixels per point, cursor at {at}, wheel {away} and {back}");
                assert_eq!(difference(&duo), None, "{what}");
                let [a, b] = cursor_places(&duo);
                let (a, b) = (a.expect("the whole note shows its cursor"), b.expect("the window shows its cursor"));
                assert!((a.min - b.min).abs().max_elem() < 0.6, "{what}: the cursor is at {a:?} in the whole note and at {b:?} in the window");
                // and a click then a drag far below the view ends at the same char in both (once every block is measured again: the wheel
                // is in points, and the heights of blocks that are not measured yet are estimates, EDIT-250)
                for _ in 0..4000 {
                    if duo.part.1.win.blocks().all_measured() {
                        break;
                    }
                    duo.step(vec![]);
                }
                duo.settle();
                let from = duo.drag(41944, 1281.0);
                duo.settle();
                assert_eq!(difference(&duo), None, "{what}: a drag from the char {from:?}");
            }
        }
    }
}

/// A note editor on its own, in a scroll area of `height` points.
pub(super) struct Solo {
    pub(super) vault: Vault,
    pub(super) _dir: test_dir::TestDir,
    pub(super) rig: Rig,
    pub(super) ed: NoteEditor,
    pub(super) text: String,
}

impl Solo {
    pub(super) fn new(tag: &str, text: String, height: f32, whole: bool) -> Solo {
        let (vault, dir) = vault_for_tests(tag);
        let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
        ed.live_preview = true;
        ed.whole_window = whole;
        Solo { vault, _dir: dir, rig: Rig::new(height), ed, text }
    }

    pub(super) fn frame(&mut self, events: Vec<Event>) {
        self.rig.frame(&mut self.ed, &mut self.text, &self.vault, events);
    }

    pub(super) fn frames(&mut self, n: usize) {
        (0..n).for_each(|_| self.frame(vec![]));
    }

    pub(super) fn wheel(&mut self, dy: f32) {
        self.frame(vec![
            Event::PointerMoved(Pos2::new(300.0, 100.0)),
            Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -dy), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE },
        ]);
    }

    pub(super) fn view(&self) -> View {
        self.ed.view.clone().expect("a frame was laid out")
    }

    pub(super) fn work(&self) -> (usize, usize) {
        self.ed.layout.work()
    }
}

/// A whole-note editor (`whole_window`) with the keyboard and the cursor at `c`, after a few frames.
fn solo_with_cursor_at(solo: &mut Solo, c: usize) {
    solo.ed.restore_selection_chars(&solo.rig.ctx.clone(), &solo.text.clone(), (c, c));
    solo.ed.request_focus = true;
    solo.frames(4);
}

/// Is the line of the char `c` of the note outside the screen of the editor, below it?
fn below_the_view(solo: &Solo, c: usize) -> bool {
    solo.view().char_rect(c).is_some_and(|r| r.min.y > solo.rig.height)
}

// spec: EDIT-293
#[test]
fn edit_293_a_link_list_for_a_cursor_below_the_view_takes_no_keys_and_no_click() {
    let note = format!("{}\n\n[[", generated_note(3, 400));
    let end = note.chars().count();
    let mut solo = Solo::new("far-list-keys", note.clone(), 360.0, true);
    solo.frames(4);
    solo_with_cursor_at(&mut solo, end);
    assert!(below_the_view(&solo, end), "the cursor after the [[ is below the 360 points of the view");
    assert!(!solo.ed.assist.is_open(), "no list for a cursor nobody sees");
    // ArrowUp moves the cursor, a list would have taken it as a move of its selection
    solo.frame(vec![key(Key::ArrowUp, Modifiers::NONE)]);
    let (a, b) = solo.ed.selection_chars(&solo.rig.ctx).expect("a cursor");
    assert!(a == b && a < end, "the cursor went up a line, it is at {a} of {end}");
    assert_eq!(solo.text, note, "no entry was picked");
    // a click on text in view does not pick an entry of a list for the far cursor
    solo_with_cursor_at(&mut solo, end);
    let p = Pos2::new(100.0, 60.0);
    solo.frame(vec![Event::PointerMoved(p), press_with(p, true, Modifiers::NONE)]);
    solo.frame(vec![press_with(p, false, Modifiers::NONE)]);
    assert_eq!(solo.text, note, "the click replaced no text");
    assert!(!solo.ed.assist.ac_active);
}

// spec: EDIT-293
#[test]
fn edit_293_a_link_list_for_a_cursor_in_view_opens_and_goes_again_when_the_cursor_leaves() {
    let note = format!("[[\n{}\n\n[[", generated_note(4, 400));
    let end = note.chars().count();
    let mut solo = Solo::new("far-list-near", note, 360.0, true);
    solo.frames(4);
    solo_with_cursor_at(&mut solo, 2);
    assert!(solo.ed.assist.ac_active, "the list of the notes opens for a cursor in view");
    solo_with_cursor_at(&mut solo, end);
    assert!(below_the_view(&solo, end));
    assert!(!solo.ed.assist.ac_active, "and closes when the cursor is below the view");
    solo_with_cursor_at(&mut solo, 2);
    assert!(solo.ed.assist.ac_active, "and shows again when the cursor is back in view");
}

// spec: EDIT-247, EDIT-250, EDIT-280, EDIT-286
#[test]
fn edit_250_every_block_is_measured_once_in_the_background_the_height_is_the_whole_galleys_and_then_nothing_runs() {
    let note = generated_note(7, 1500);
    let mut solo = Solo::new("measure", note.clone(), 360.0, false);
    solo.frames(3);
    assert!(!solo.ed.win.blocks().all_measured(), "the heights of most of the note are estimates when it opens");
    let mut frames = 0;
    while !solo.ed.win.blocks().all_measured() && frames < 3000 {
        solo.frame(vec![]);
        frames += 1;
        assert!(solo.rig.delay <= std::time::Duration::from_millis(300) || solo.ed.win.blocks().all_measured(), "frame {frames}: a pass that has blocks left asks for a frame within the quiet time: {:?}", solo.rig.delay);
    }
    assert!(solo.ed.win.blocks().all_measured(), "measured after {frames} frames");
    let mut whole = Solo::new("measure-whole", note, 360.0, true);
    whole.frames(4);
    let (first, b) = (solo.ed.win.blocks().total_height(), whole.view().galley().rect.height());
    let mut wrong = Vec::new();
    solo.ed.win.blocks_mut().invalidate_heights(1.0);
    let mut again = 0;
    while !solo.ed.win.blocks().all_measured() && again < 3000 {
        solo.frame(vec![]);
        again += 1;
    }
    let a = solo.ed.win.blocks().total_height();
    {
        let (blocks, galley) = (solo.ed.win.blocks(), whole.view().galley().clone());
        let tops: Vec<f32> = (0..blocks.block_count()).map(|i| galley.pos_from_cursor(egui::text::CCursor::new(blocks.block(i).unwrap().char)).min.y).collect();
        for i in 0..blocks.block_count() {
            let h = blocks.block(i).unwrap();
            let real = tops.get(i + 1).copied().unwrap_or(galley.rect.max.y) - tops[i];
            if (real - h.height).abs() > 0.5 {
                let t: String = solo.text[h.byte..].chars().take(50).collect();
                wrong.push(format!("block {i} table {} whole {real} at {t:?}", h.height));
            }
        }
    }
    // the same blocks as the display lays them out: the jump brings the window to each
    let mut shown = Vec::new();
    for w in wrong.iter().take(2) {
        let i: usize = w.split_whitespace().nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
        let c = solo.ed.win.blocks().block(i).unwrap().char;
        solo.ed.pending_cursor = Some(c + 3);
        solo.frames(40);
        shown.push(format!("block {i} displayed: {}", solo.ed.win.blocks().block(i).unwrap().height));
    }
    let widths = (solo.ed.wrap_seen, whole.ed.wrap_seen, first);
    assert!((a - b).abs() < 2.0, "{shown:?} wrap widths {widths:?} the heights of the blocks add up to the height of the one galley of the whole note: {a} and {b}; blocks that differ: {:?}", &wrong[..wrong.len().min(6)]);
    solo.frames(2);
    assert!(solo.rig.delay > std::time::Duration::from_secs(1), "nothing is asked for once every block is measured: {:?}", solo.rig.delay);
}

// spec: EDIT-251
#[test]
fn edit_251_the_text_in_view_stays_where_it_is_when_a_block_above_it_changes_its_height() {
    let mut solo = Solo::new("anchor", generated_note(11, 1500), 360.0, false);
    solo.frames(4);
    solo.wheel(9000.0);
    solo.frames(30);
    let v = solo.view();
    let clip = Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 360.0));
    let c = v.visible_chars(clip).start + 40;
    let before = v.char_rect(c).expect("in view").min.y;
    let offset = solo.rig.offset;
    let id = solo.ed.win.blocks().block(0).expect("a first block").id;
    let h = solo.ed.win.blocks().block(0).unwrap().height;
    assert!(solo.ed.win.blocks_mut().set_height(id, h + 120.0), "the first block is in the table");
    solo.frames(1);
    let after = solo.view().char_rect(c).expect("still in view").min.y;
    assert!((after - before).abs() < 1.0, "the text in view did not move in the frame that learned the new height: {before} and {after}");
    solo.frames(2);
    let later = solo.view().char_rect(c).expect("still in view").min.y;
    assert!((later - before).abs() < 1.0, "nor after: {before} and {later}");
    assert!((solo.rig.offset - offset - 120.0).abs() < 1.0, "the scroll area follows the 120 points above: {} to {}", offset, solo.rig.offset);
}

// spec: EDIT-251
#[test]
fn edit_251_a_jump_to_a_place_far_from_the_view_gets_there_and_selects_it() {
    let mut solo = Solo::new("jump", generated_note(13, 1500), 360.0, false);
    solo.frames(4);
    let total = solo.text.chars().count();
    for target in [total - 20, total / 2, 10, total / 3] {
        solo.ed.pending_cursor = Some(target);
        let mut n = 0;
        while solo.ed.pending_cursor.is_some() && n < 12 {
            solo.frame(vec![]);
            n += 1;
        }
        solo.frames(30);
        assert!(solo.ed.pending_cursor.is_none(), "the jump to {target} was made");
        assert_eq!(solo.ed.selection_chars(&solo.rig.ctx), Some((target, target)));
        let (offset, y) = (solo.rig.offset, solo.ed.win.blocks().at_char(target).y);
        let r = solo.view().char_rect(target);
        assert!(
            r.is_some(),
            "the place {target} is in the slice after the jump; offset {offset}, the table says the block is at {y}, base {:?}, tries {}, all measured {}",
            solo.ed.base,
            solo.ed.jump_tries,
            solo.ed.win.blocks().all_measured()
        );
        let r = r.unwrap();
        assert!(
            r.min.y >= 0.0 && r.max.y <= 360.0,
            "the place {target} is on the screen after the jump: {r:?}; offset {offset}, the table says the block is at {y}, base {:?}, tries {}, all measured {}",
            solo.ed.base,
            solo.ed.jump_tries,
            solo.ed.win.blocks().all_measured()
        );
    }
}

// spec: EDIT-252
#[test]
fn edit_252_a_key_and_a_wheel_step_format_and_lay_out_the_same_blocks_in_a_note_of_a_thousand_lines_and_of_a_hundred_thousand() {
    let mut worked = Vec::new();
    for lines in [1000usize, 100_000] {
        let mut solo = Solo::new(&format!("work{lines}"), generated_note(17, lines), 360.0, false);
        solo.ed.restore_selection_chars(&solo.rig.ctx.clone(), &solo.text.clone(), (30, 30));
        solo.ed.request_focus = true;
        solo.frames(6);
        let (f0, l0) = solo.work();
        solo.frame(vec![Event::Text("x".into())]);
        solo.frames(2);
        let (f1, l1) = solo.work();
        solo.wheel(200.0);
        solo.frames(2);
        let (f2, l2) = solo.work();
        worked.push(((f1 - f0, l1 - l0), (f2 - f1, l2 - l1)));
    }
    assert_eq!(worked[0], worked[1], "the work of a key and of a wheel step does not grow with the note");
    assert!(worked[0].0 .1 >= 1, "the key laid a block out");
}

/// The keys of vim-style editing: motions, edits, the jumps of `G` and `gg`, and the way in and out of insert mode.
fn vim_events(rng: &mut Rng) -> Vec<Event> {
    let typed = [
        "j", "k", "h", "l", "w", "b", "x", "dd", "p", "u", "G", "gg", "0", "$", "i", "a", "o", "yy", "zM", "zR", "3j", "5k", "dw", "ciwnew", "V", "v", "VGd", "Vjjjd", "vGy", "ggVGy", "5000j", "900k", "dG", "dgg", "yG", "P", "n", "N",
        "/beta", "zz", "zt", "cc", "J",
    ];
    match rng.below(10) {
        0 => vec![key(Key::Escape, Modifiers::NONE)],
        1 => vec![key(Key::ArrowDown, Modifiers::NONE)],
        3 => vec![key(Key::Enter, Modifiers::NONE)],
        2 => vec![
            Event::PointerMoved(Pos2::new(300.0, 100.0)),
            Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -(rng.below(5000) as f32) + 1500.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE },
        ],
        _ => vec![Event::Text(typed[rng.below(typed.len())].to_string())],
    }
}

// spec: EDIT-253
#[test]
fn edit_253_vim_style_editing_answers_as_the_whole_note_does_for_seeded_keys() {
    let seeds: u64 = std::env::var("SHALE_WINDOW_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let steps: usize = std::env::var("SHALE_WINDOW_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
    for seed in first_seed()..first_seed() + seeds {
        let mut duo = Duo::new(&format!("vim{seed}"), generated_note_with(seed, test_lines(), rich_notes()), 360.0, true);
        let mut rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
        duo.place(duo.whole.2.chars().count() / 3);
        let mut log: Vec<String> = Vec::new();
        for step in 0..steps {
            let events = vim_events(&mut rng);
            log.push(format!(
                "{events:?} (vim before: whole {} {:?}, window {} {:?}; selections {:?} {:?})",
                duo.whole.1.vim.cursor,
                duo.whole.1.vim.mode,
                duo.part.1.vim.cursor,
                duo.part.1.vim.mode,
                duo.selection(true),
                duo.selection(false)
            ));
            duo.step(events);
            duo.settle();
            if let Some(d) = difference(&duo) {
                let recent: Vec<&String> = log.iter().rev().take(14).collect();
                panic!("seed {seed} step {step}: {d}; the last events (newest first): {recent:?}");
            }
            let (a, b) = (duo.whole.1.vim.cursor, duo.part.1.vim.cursor);
            assert_eq!(a, b, "seed {seed} step {step}: vim's cursor; the last events: {:?}", log.iter().rev().take(3).collect::<Vec<_>>());
        }
    }
}

// spec: EDIT-292
#[test]
fn edit_292_opening_a_note_measures_each_block_once_and_an_idle_frame_makes_no_value() {
    let mut solo = Solo::new("counted", generated_note(5, 1500), 360.0, false);
    solo.frames(3);
    let mut frames = 0;
    while !solo.ed.win.blocks().all_measured() && frames < 3000 {
        solo.frame(vec![]);
        frames += 1;
    }
    assert!(solo.ed.win.blocks().all_measured(), "measured after {frames} frames");
    let (passed, distinct) = (solo.ed.win.passed.len(), solo.ed.win.passed.iter().collect::<std::collections::HashSet<_>>().len());
    assert!(passed > 0, "the background pass measured blocks");
    assert_eq!(passed, distinct, "no block was measured twice by the pass");
    // at rest: nothing is made again, by the pass or by the values kept per block
    let (made, measured) = (solo.ed.win.derived.made(), solo.ed.win.passed.len());
    solo.frames(6);
    assert_eq!(solo.ed.win.derived.made(), made, "six frames of the same text made no value per block");
    assert_eq!(solo.ed.win.passed.len(), measured, "and measured no block");
}

// spec: EDIT-292
#[test]
fn edit_292_keys_typed_into_prose_make_the_folds_from_the_changed_lines_and_not_from_the_text() {
    let note: String = (0..400).map(|i| format!("plain prose of the line number {i} and some more words\n{}", if i % 4 == 3 { "\n" } else { "" })).collect();
    let mut solo = Solo::new("by-edit", note.clone(), 360.0, false);
    let focus = note.chars().count() / 2;
    solo.ed.restore_selection_chars(&solo.rig.ctx.clone(), &note, (focus, focus));
    solo.ed.request_focus = true;
    solo.frames(20);
    let before = crate::fold_ui::after_made();
    let mut seen = Vec::new();
    for _ in 0..8 {
        solo.frame(vec![Event::Text("x".into())]);
        let (rev, edit) = solo.ed.win.rev_edit();
        seen.push((rev, edit.map(|e| (e.from, e.to, e.span.clone(), e.old.clone()))));
    }
    let typed = solo.text.matches('x').count() - note.matches('x').count();
    assert!(typed >= 4, "keys were typed: {typed}");
    assert!(
        crate::fold_ui::after_made() > before,
        "the folds of each key came from the changed lines: {} -> {} for {typed} keys; revisions and edits after each key: {seen:?}, made: {:?}",
        before,
        crate::fold_ui::after_made(),
        solo.ed.win.made
    );
}

// spec: EDIT-283
#[test]
fn edit_283_a_region_of_another_text_with_fitting_lengths_is_refused() {
    let mut win = window::Windowed::default();
    let rel = std::path::Path::new("A.md");
    let (a, b, c) = ("see [[B]] here\n", "see [[B]] herx\n", "see [[B]] hery\n");
    win.follow_text(rel, a);
    let from_a = win.rev();
    win.follow_text(rel, b);
    assert!(win.take_region(from_a).is_some(), "one edit, from the text it was made from to the text of now");
    win.follow_text(rel, c);
    // the region of b to c: every length fits, the text before it is another one
    assert_eq!(win.take_region(from_a), None);
    // and one that was not taken is not handed out for a later text
    win.follow_text(rel, a);
    let from_a = win.rev();
    win.follow_text(rel, b);
    let from_b = win.rev();
    win.follow_text(rel, b);
    assert_eq!(win.take_region(from_b), None, "nothing was edited since");
    assert_eq!(win.take_region(from_a), None, "it was asked for once");
}
