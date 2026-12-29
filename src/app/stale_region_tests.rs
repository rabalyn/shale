//! The region of an edit (EDIT-283) is one of exactly the text the frame started with and the text it left (#1609): whatever wrote the
//! text, the vault's index of the open note and the thesis' quiet mark are those of a new reading of the whole note after every frame.

use super::data_fuzz_tests::Rng;
use super::*;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2};

const NOTE: &str = "A.md";

/// A note of about 1.1 kB with front matter and the three kinds of list, as the one the crash was in.
fn body() -> String {
    let mut s = String::from("---\ncreated: 2026-01-02T10:00:00\ntags: [x]\n---\n# Head\n\n");
    for i in 0..8 {
        s += format!("- item {i} with [[B]] and #tag{i}\n- [ ] task {i}\n{}. numbered {i}\n", i + 1).as_str();
        s += "some prose to make the note a little longer than a line or two, ok\n\n";
    }
    s + "- last item"
}

struct Fx {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

impl Fx {
    /// A window with `text` as the open note, vim mode on, the properties as a card, live preview on.
    fn new(tag: &str, text: &str, vim: bool) -> Fx {
        let dir = test_dir::TestDir::new(&format!("stale-{tag}"));
        std::fs::write(dir.join(NOTE), text).unwrap();
        std::fs::write(dir.join("B.md"), "b\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.vim_mode = vim;
        app.cfg.live_preview = true;
        app.cfg.properties_in_editor = crate::config::PropertiesView::Card;
        app.open(Path::new(NOTE), false);
        let mut hl = Headless::new_held();
        hl.frames(&mut app, 6);
        Fx { app, hl, _dir: dir }
    }

    fn text(&self) -> String {
        self.app.notes[Path::new(NOTE)].text.to_string()
    }

    /// One frame with these events; then the index and the quiet mark are those of the whole note.
    fn frame(&mut self, events: Vec<Event>, what: &str) {
        self.hl.frame(&mut self.app, events);
        // a title that was typed renames the note as a job
        self.app.finish_move_job();
        self.check(what);
    }

    fn check(&mut self, what: &str) {
        let Some(doc) = self.app.notes.get(Path::new(NOTE)) else { return };
        let fault = self.app.vault.as_ref().unwrap().index_fault(Path::new(NOTE), &doc.text);
        assert_eq!(fault, None, "after {what}");
        if let Some((rev, flag)) = self.app.thesis.quiet.filter(|q| q.0 == doc.text.rev()) {
            let loud = crate::markdown::citations::may_hold_tokens(&doc.text, flag) || crate::thesis::glossary::may_have_blocks(&doc.text);
            assert!(!loud, "the revision {rev} is marked quiet after {what}: {:?}", doc.text.as_str());
        }
    }

    /// The cursor at `byte` of the text, with the keyboard, in insert mode when vim is on.
    fn cursor_at(&mut self, byte: usize) {
        let c = self.text()[..byte].chars().count();
        let tab = &mut self.app.tabbar.tabs[self.app.tabbar.active];
        tab.editor.restore_selection_chars(self.hl.ctx(), &self.app.notes[Path::new(NOTE)].text, (c, c));
        tab.editor.request_focus = true;
        self.hl.frames(&mut self.app, 4);
        // (a title that was typed in is taken when the keyboard leaves it, and then the note has another name)
        if self.app.cfg.vim_mode && self.app.notes.contains_key(Path::new(NOTE)) {
            // normal mode has its cursor on a char: at the end of a line `A` writes behind the last one
            let text = self.text();
            let at_end = text[byte..].is_empty() || text[byte..].starts_with('\n');
            let how = if at_end { "A" } else { "i" };
            self.frame(vec![Event::Text(how.into())], how);
        }
    }

    fn type_text(&mut self, s: &str) {
        for c in s.chars() {
            self.frame(vec![Event::Text(c.to_string())], &format!("typing {c:?}"));
        }
    }
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

// spec: EDIT-283
#[test]
fn edit_283_a_tab_that_the_file_list_takes_back_leaves_no_region_of_the_longer_text() {
    // the keys of some desktops arrive as typed text: the box puts the tab in, and the list takes it back, as there is nothing left to
    // complete (in the first item, so that the cursor is in view: the lists open only where the cursor can be seen, EDIT-293)
    let text = body().replacen("#tag0\n", "#tag0 see [!\n", 1);
    let mut fx = Fx::new("picker", &text, true);
    fx.cursor_at(text.find("[!").unwrap() + 2);
    fx.type_text("B.md");
    assert!(fx.app.tabbar.tabs[fx.app.tabbar.active].editor.picker_visible(), "the file list is open");
    let before = fx.text();
    fx.frame(vec![Event::Text("\t".into())], "a typed tab with the file list open");
    assert_eq!(fx.text(), before, "the file list takes the tab back");
}

// spec: EDIT-283
#[test]
fn edit_283_enter_at_the_end_of_list_items_leaves_the_index_as_a_new_parse_makes_it() {
    let extra = "\n- trailing   \n\t- nested\n1. one\n2. two\n- [ ] open task\n- end";
    for vim in [true, false] {
        let text = body() + extra;
        let mut fx = Fx::new("enter", &text, vim);
        for line in ["- item 3 with [[B]] and #tag3", "- [ ] task 4", "2. numbered 1", "- trailing   ", "\t- nested", "1. one", "- [ ] open task", "- end"] {
            let now = fx.text();
            let at = now.find(line).unwrap_or_else(|| panic!("no line {line:?}")) + line.len();
            fx.cursor_at(at);
            fx.frame(vec![key(Key::Enter, Modifiers::NONE)], line);
            fx.frame(vec![key(Key::Enter, Modifiers::NONE)], "Enter on the empty item");
            fx.frame(vec![key(Key::Enter, Modifiers::NONE), key(Key::Enter, Modifiers::NONE)], "two Enter in one frame");
            fx.app.save_note(&fx.app.sync.tree.try_hold().unwrap(), Path::new(NOTE));
            fx.frame(vec![key(Key::Enter, Modifiers::NONE)], "Enter after a save");
        }
    }
}

/// What the random run types: list markers, links, tags, the openers of the lists of suggestions, comments, fences.
const TYPED: &[&str] = &["a", "b ", "é", " ", "\n", "- ", "- [ ] ", "1. ", "[[", "]]", "[[B]]", "[!", "[!zz", "#", "#t ", "`", "```", "%%", "<!--", "-->", "$$", "---", "> ", "[!note]- ", "@", ":", "/"];

const KEYS: &[Key] = &[Key::Enter, Key::Enter, Key::Enter, Key::Backspace, Key::Delete, Key::Tab, Key::Escape, Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End];

const VIM: &[&str] = &["dd", "x", "o", "O", "p", "u", "J", "A", "I", "i", "a", "G", "gg", "cw", "D", ">>", "<<", "~", "yy", "w"];

fn step(fx: &mut Fx, rng: &mut Rng) -> String {
    // a title that was typed renames the note as a job
    fx.app.finish_move_job();
    let rel = Path::new(NOTE);
    // (a click on a link or a command may have gone to another note)
    fx.app.open(rel, false);
    if !fx.app.notes.contains_key(rel) {
        fx.hl.frames(&mut fx.app, 2);
    }
    // (typing into the title line renames the note: a new window goes on)
    if !fx.app.notes.contains_key(rel) {
        *fx = Fx::new("random", &body(), fx.app.cfg.vim_mode);
        fx.cursor_at(fx.text().len());
    }
    let pick = rng.below(20);
    let what = match pick {
        0..=5 => {
            let s = TYPED[rng.below(TYPED.len())];
            fx.frame(vec![Event::Text(s.into())], s);
            format!("typed {s:?}")
        }
        6..=9 => {
            let k = KEYS[rng.below(KEYS.len())];
            let m = [Modifiers::NONE, Modifiers::NONE, Modifiers::NONE, Modifiers::SHIFT, Modifiers::ALT][rng.below(5)];
            fx.frame(vec![key(k, m)], "key");
            format!("{k:?} {m:?}")
        }
        10 => {
            let events: Vec<Event> = (0..2 + rng.below(3)).map(|_| if rng.below(2) == 0 { Event::Text(TYPED[rng.below(TYPED.len())].into()) } else { key(KEYS[rng.below(KEYS.len())], Modifiers::NONE) }).collect();
            let shown = format!("several in a frame: {events:?}");
            fx.frame(events, "several");
            shown
        }
        11 => {
            let c = VIM[rng.below(VIM.len())];
            fx.frame(vec![key(Key::Escape, Modifiers::NONE)], "Escape");
            for ch in c.chars() {
                fx.frame(vec![Event::Text(ch.to_string())], c);
            }
            if rng.below(2) == 0 {
                fx.frame(vec![Event::Text("i".into())], "i");
            }
            format!("vim {c}")
        }
        12 => {
            let k = [Key::Z, Key::Y, Key::B, Key::Enter][rng.below(4)];
            fx.frame(vec![key(k, Modifiers::COMMAND)], "command key");
            format!("ctrl {k:?}")
        }
        13 => {
            use crate::format::Cmd;
            let cmd = [Cmd::Bold, Cmd::Task, Cmd::Bullet, Cmd::Numbered, Cmd::Quote, Cmd::CodeBlock, Cmd::WikiLink, Cmd::Embed, Cmd::Table, Cmd::Heading(2)][rng.below(10)];
            fx.app.tabbar.tabs[fx.app.tabbar.active].editor.key_format(cmd);
            fx.frame(vec![], "toolbar");
            format!("toolbar {cmd:?}")
        }
        14 => {
            fx.app.set_property(rel, "status", &crate::properties::Value::Text(format!("s{}", rng.below(1000))));
            fx.frame(vec![], "property");
            "property".into()
        }
        15 => {
            let guard = fx.app.sync.tree.try_hold().unwrap();
            fx.app.save_note(&guard, rel);
            drop(guard);
            fx.check("save");
            "save".into()
        }
        16 => {
            let guard = fx.app.sync.tree.try_hold().unwrap();
            let line = format!("outside {} [[B]] #o\n", rng.below(100));
            fx.app.change_note_held(&guard, rel, &|t: &mut String| {
                let at = t.rfind('\n').map_or(t.len(), |p| p + 1);
                t.insert_str(at, &line);
                true
            });
            drop(guard);
            fx.check("change from outside");
            "change from outside".into()
        }
        17 => {
            // (below the title, where typing would rename the note)
            let p = Pos2::new(250.0 + rng.below(900) as f32, 230.0 + rng.below(550) as f32);
            fx.frame(vec![Event::PointerMoved(p)], "move");
            fx.frame(vec![Headless::button(p, PointerButton::Primary, true)], "press");
            fx.frame(vec![Headless::button(p, PointerButton::Primary, false)], "release");
            format!("click {p:?}")
        }
        18 => {
            let text = fx.text();
            let mut at = rng.below(text.len() + 1);
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            fx.cursor_at(at);
            format!("cursor at {at}")
        }
        _ => {
            let pane = fx.app.tabbar.active;
            if fx.app.tabbar.tabs.len() < 2 {
                fx.app.split_tab_right(0, pane);
            }
            fx.frame(vec![], "split");
            "split".into()
        }
    };
    what
}

// spec: EDIT-283
#[test]
fn edit_283_a_long_random_run_of_every_way_of_writing_leaves_the_index_and_the_quiet_mark_right() {
    for seed in [12_u64, 14, 1609, 0x5eed_0002] {
        let mut rng = Rng(seed);
        let mut fx = Fx::new("random", &body(), seed % 2 == 1);
        fx.cursor_at(fx.text().len());
        let mut log = Vec::new();
        for n in 0..250 {
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| step(&mut fx, &mut rng)));
            match done {
                Ok(what) => log.push(what),
                Err(e) => {
                    let tail = log.iter().rev().take(12).rev().cloned().collect::<Vec<String>>();
                    eprintln!("seed {seed}, step {n}; the steps before: {tail:#?}");
                    std::panic::resume_unwind(e);
                }
            }
        }
    }
}
