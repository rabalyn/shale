//! The registry, the match, the recent list and the steps of the palette (PAL-002 to PAL-007, PAL-010 to PAL-013), and the
//! window fixture the tests of the box (`ui_tests`) use too.
#![cfg(test)]

use super::*;
use crate::app::{Modal, Options, ShaleApp};
use crate::keys::{Binding, Keymap};
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers};
use std::sync::{Arc, Mutex};

pub(super) const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
pub(super) const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true };

/// The flows a test handler was called with.
pub(super) type Log = Arc<Mutex<Vec<Flow>>>;

/// A window over a vault with `A.md`, `Notes/B.md`, `Notes/Sub/C.md`, a hidden folder and the addons folder.
pub(super) struct W {
    pub app: ShaleApp,
    pub hl: Headless,
    pub dir: test_dir::TestDir,
}

impl W {
    pub fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("palette-{tag}"));
        for (rel, text) in [("A.md", "# One\nbody\n"), ("Notes/B.md", "bee\n"), ("Notes/Sub/C.md", "sea\n"), (".hidden/D.md", "d\n"), ("addons/E.md", "e\n")] {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.cfg.cursor_blink = false;
        app.keymap = Keymap::from_overrides_for(&app.cfg.keybindings, false);
        app.open(Path::new("A.md"), false);
        let mut w = W { app, hl: Headless::new_held(), dir };
        w.hl.frames(&mut w.app, 4);
        w
    }

    pub fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.hl.frames(&mut self.app, 3);
    }

    pub fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.to_string())]);
        self.hl.frames(&mut self.app, 3);
    }

    /// Ctrl+Shift+P.
    pub fn open_palette(&mut self) {
        self.press(Key::P, CTRL_SHIFT);
        assert!(matches!(self.app.modal, Some(Modal::Palette)), "Ctrl+Shift+P opens the palette");
    }

    /// Is `text` on the screen as a line of its own?
    pub fn shows(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == text)
    }

    /// A handler of `source` that logs every flow it is called with.
    pub fn record(&mut self, source: &str) -> Log {
        let log: Log = Arc::default();
        let l = log.clone();
        self.app.register_palette_handler(source, Arc::new(move |_app, flow| l.lock().unwrap().push(flow.clone())));
        log
    }
}

pub(super) fn cmd(source: &str, key: &str, label: &str, group: &str) -> Command {
    Command::of_source(source, key, label, group, When::Always)
}

fn keymap() -> Keymap {
    Keymap::from_overrides_for(&Default::default(), false)
}

fn ids(items: &[Item]) -> Vec<&str> {
    items.iter().map(|i| i.id.as_str()).collect()
}

// spec: PAL-002
#[test]
fn pal_002_every_global_action_is_listed_with_its_current_binding() {
    let (p, k) = (Palette::default(), keymap());
    // (the new diagram is listed only while an add-on makes one, EXT-513)
    let items = p.items(&k, &Context { new_diagram: true, ..Context::default() });
    let globals: Vec<_> = crate::keys::defs().filter(|d| d.scope == Scope::Global && ![Action::CommandPalette, Action::MAIL_MENU].contains(&d.action)).collect();
    assert!(globals.len() > 30, "the Global scope of KEY-001 is listed");
    assert_eq!(items.len(), globals.len());
    for d in globals {
        let item = items.iter().find(|i| i.id == format!("action:{}", d.id)).unwrap_or_else(|| panic!("{} is not listed", d.id));
        assert_eq!((item.label.as_str(), item.group.as_str(), &item.run), (d.label, crate::i18n::tr("palette-group-global").as_str(), &Run::Action(d.action)));
        assert_eq!(item.key, k.bindings(d.action).first().map(Binding::display), "{}", d.id);
    }
    let new_note = items.iter().find(|i| i.id == "action:global.new_note").unwrap();
    assert_eq!(new_note.key.as_deref(), Some("Ctrl+N"));
    // the commands of a source come after them, each with its group and no key
    let mut p = Palette::default();
    p.set_source("t", vec![cmd("t", "a", "Insert template", "Templates")]);
    let items = p.items(&k, &Context::default());
    let last = items.last().unwrap();
    assert_eq!((last.id.as_str(), last.group.as_str(), last.key.as_deref()), ("t:a", "Templates", None));
}

// spec: PAL-002
#[test]
fn pal_002_a_rebound_key_shows_and_an_unbound_action_shows_none() {
    let p = Palette::default();
    let mut k = keymap();
    k.set(Action::NewNote, Binding::parse("Ctrl+Alt+Q").unwrap()).unwrap();
    k.clear(Action::Settings);
    let items = p.items(&k, &Context::default());
    let key = |id: &str| items.iter().find(|i| i.id == id).unwrap().key.clone();
    assert_eq!(key("action:global.new_note").as_deref(), Some("Ctrl+Alt+Q"), "the key it has now");
    assert_eq!(key("action:global.settings"), None, "no key shown, and the action is still listed");
    assert!(items.iter().any(|i| i.id == "action:global.settings" && i.run == Run::Action(Action::Settings)));
    // the first binding of an action with two
    assert_eq!(key("action:global.next_tab").as_deref(), Some("Ctrl+PageDown"));
}

// spec: PAL-003
#[test]
fn pal_003_fuzzy_matches_label_and_group() {
    let mut p = Palette::default();
    p.set_source("t", vec![cmd("t", "1", "Insert template", "Notes"), cmd("t", "2", "Run", "Templates"), cmd("t", "3", "Unrelated", "Other"), cmd("t", "4", "Template", "Misc")]);
    let (k, c) = (keymap(), Context::default());
    let hits = |text: &str| p.listed(&k, &c, text).into_iter().filter(|i| i.id.starts_with("t:")).map(|i| i.id).collect::<Vec<_>>();
    assert_eq!(hits("template"), ["t:4", "t:2", "t:1"], "the exact label first, then the group that starts with it, then the label that has it inside");
    assert_eq!(hits("tmpl"), ["t:4", "t:2", "t:1"], "letters in order, a better run first; the group counts (Run is in Templates)");
    assert_eq!(hits("RUN")[0], "t:2", "case is ignored, and the exact label is the best");
    assert_eq!(hits("templates"), ["t:2"], "the group alone is matched");
    assert_eq!(hits("zzzz"), Vec::<String>::new(), "no letters in order, no line");
    assert_eq!(hits("unrel"), ["t:3"]);
    // the group and the label together: "other unrel"
    assert_eq!(hits("other unrel"), ["t:3"]);
    // an exact label beats a run of letters inside a longer one
    assert_eq!(p.listed(&k, &c, "Settings")[0].id, "action:global.settings");
}

// spec: PAL-003
#[test]
fn pal_003_recent_commands_come_first_with_an_empty_field() {
    let mut p = Palette::default();
    p.set_source("t", vec![cmd("t", "a", "Alpha", "Zeta"), cmd("t", "b", "Beta", "Zeta"), cmd("t", "c", "Same", "B group"), cmd("t", "d", "Same", "A group")]);
    let (k, c) = (keymap(), Context::default());
    let first = |p: &Palette, n: usize| p.listed(&k, &c, "").into_iter().take(n).map(|i| i.id).collect::<Vec<_>>();
    // no recent list: by group, then label
    assert_eq!(first(&p, 1), ["t:d"], "A group is the first group");
    p.recent.touch("t:b");
    p.recent.touch("t:a");
    p.recent.touch("action:global.settings");
    assert_eq!(first(&p, 4), ["action:global.settings", "t:a", "t:b", "t:d"], "the recent ones newest first, then the rest by group and label");
    // with a text the score decides, and a recent command wins a tie
    let tie = p.listed(&k, &c, "same");
    assert_eq!(ids(&tie[..2]), ["t:d", "t:c"], "equal score: the group order");
    p.recent.touch("t:c");
    let tie = p.listed(&k, &c, "same");
    assert_eq!(ids(&tie[..2]), ["t:c", "t:d"], "equal score: the recent one first");
    // no more than ten of them lead
    let mut many = Palette::default();
    many.set_source("m", (0..14).map(|i| cmd("m", &i.to_string(), &format!("Cmd {i:02}"), "M")).collect());
    for i in 0..14 {
        many.recent.touch(&format!("m:{i}"));
    }
    let list = many.listed(&k, &c, "");
    assert_eq!(ids(&list[..10]), ["m:13", "m:12", "m:11", "m:10", "m:9", "m:8", "m:7", "m:6", "m:5", "m:4"]);
    assert!(list[10].id.starts_with("action:") && list.iter().any(|i| i.id == "m:3"), "the others follow by group and label, not as recent ones");
}

// spec: PAL-003
#[test]
fn pal_003_the_recent_list_is_device_local_and_drops_unknown_ids() {
    let (root, base) = (test_dir::TestDir::new("palette-recent-v"), test_dir::TestDir::new("palette-recent-b"));
    assert_eq!(crate::device_local::place(Some(crate::git::TreeGuard::shared_test()), &root, true, &base), None, "a vault that a sync client carries");
    let ctx = eframe::egui::Context::default();
    let mut p = Palette::default();
    p.set_source("t", vec![cmd("t", "a", "Alpha", "T")]);
    p.start(&ctx, Some(&root), vec![]);
    p.used("t:a");
    p.used("action:global.save");
    let file = recent::file_of(&root);
    assert!(file.is_file() && file.starts_with(&*base), "the list is in the device-local folder");
    assert!(!root.join(".shale").join("palette-recent.json").exists() && !file.starts_with(&*root), "and not in the vault");
    // another start reads it again, newest first
    let mut again = Palette::default();
    again.set_source("t", vec![cmd("t", "a", "Alpha", "T")]);
    again.start(&ctx, Some(&root), vec![]);
    assert_eq!(again.recent_ids(), ["action:global.save", "t:a"]);
    // an id that no longer exists is dropped when it is read: a command removed, an action that is not there
    std::fs::write(&file, r#"["gone:x","t:a","action:global.nope","action:global.command_palette","action:global.save","line\nbreak"]"#).unwrap();
    again.start(&ctx, Some(&root), vec![]);
    assert_eq!(again.recent_ids(), ["t:a", "action:global.save"]);
    again.set_source("t", vec![]);
    assert_eq!(again.recent_ids(), ["action:global.save"], "a source that goes takes its recent commands out of the list");
    // a vault that is not synced keeps it in .shale/ of the vault, which is the device-local folder of such a vault
    let plain = test_dir::TestDir::new("palette-recent-plain");
    assert_eq!(crate::device_local::place(Some(crate::git::TreeGuard::shared_test()), &plain, false, &base), None);
    assert_eq!(recent::file_of(&plain), plain.join(".shale").join("palette-recent.json"));
}

// spec: PAL-004
#[test]
fn pal_004_the_id_splits_at_the_first_colon_and_the_key_is_opaque() {
    assert_eq!(split_id("templates:new"), ("templates", "new"));
    assert_eq!(split_id("capture:a:b c:d"), ("capture", "a:b c:d"), "only the first colon splits");
    assert_eq!(split_id("none"), ("none", ""));
    let c = Command::of_source("addon:zammad", "ticket:open #12", "Open a ticket", "Zammad", When::Always);
    assert_eq!(c.id, "addon:zammad:ticket:open #12");
    assert_eq!(c.run, Run::Source { source: "addon:zammad".into(), key: "ticket:open #12".into() });
    let mut p = Palette::default();
    let keys = ["plain", "with space", "a:b:c", "ünï/çode \\ \"q\" <>", "", "{\"json\":1}"];
    let refused = p.set_source("s", keys.iter().map(|k| cmd("s", k, "L", "G")).collect());
    assert!(refused.is_empty(), "any key is fine: {refused:?}");
    assert_eq!(p.commands().count(), keys.len());
    // except a newline
    let refused = p.set_source("s", vec![cmd("s", "two\nlines", "L", "G"), cmd("s", "ok", "L", "G")]);
    assert_eq!(refused, ["s:two\nlines"]);
    assert_eq!(p.commands().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["s:ok"]);
}

// spec: PAL-004
#[test]
fn pal_004_a_duplicate_id_keeps_the_first() {
    let mut p = Palette::default();
    let refused = p.set_source("s", vec![cmd("s", "x", "First", "G"), cmd("s", "y", "Other", "G"), cmd("s", "x", "Second", "G")]);
    assert_eq!(refused, ["s:x"], "the second one is refused");
    let labels: Vec<_> = p.commands().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["First", "Other"]);
}

// spec: PAL-005
#[test]
fn pal_005_each_when_lists_a_command_only_in_its_context() {
    let none = Context::default();
    let note = Context { note_open: true, ..Default::default() };
    let editing = Context { note_open: true, editor_focused: true, ..Default::default() };
    let selecting = Context { note_open: true, editor_focused: true, selection: true, ..Default::default() };
    let folder = Context { folder: Some(PathBuf::new()), ..Default::default() };
    let table = [
        (When::Always, [true, true, true, true, true]),
        (When::NoteOpen, [false, true, true, true, false]),
        (When::EditorFocused, [false, false, true, true, false]),
        (When::SelectionInEditor, [false, false, false, true, false]),
        (When::FolderContext, [false, false, false, false, true]),
    ];
    for (when, expected) in table {
        let got = [&none, &note, &editing, &selecting, &folder].map(|c| when.met(c));
        assert_eq!(got, expected, "{when:?}");
    }
    // the list filters by it: a command that is not met is not listed, one that is met is
    let mut p = Palette::default();
    p.set_source("w", vec![Command::of_source("w", "sel", "Needs a selection", "W", When::SelectionInEditor), Command::of_source("w", "any", "Any time", "W", When::Always)]);
    let k = keymap();
    let mine = |c: &Context| p.items(&k, c).into_iter().map(|i| i.id).filter(|i| i.starts_with("w:")).collect::<Vec<_>>();
    assert_eq!(mine(&none), ["w:any"]);
    assert_eq!(mine(&selecting), ["w:sel", "w:any"]);
}

// spec: PAL-006
#[test]
fn pal_006_an_action_run_goes_through_the_shortcut_path() {
    let mut w = W::new("run-action");
    w.app.keymap.clear(Action::Settings);
    w.open_palette();
    w.type_text("Settings");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(matches!(w.app.modal, Some(Modal::Settings { .. })), "the action ran as its key would, although it has no key");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none());
    // the same action by its key gives the same dialog
    w.app.keymap = Keymap::from_overrides_for(&Default::default(), false);
    w.press(Key::Comma, CTRL);
    assert!(matches!(w.app.modal, Some(Modal::Settings { .. })), "the key does what the palette did");
    // the action ran after the box had closed, not inside it
    w.press(Key::Escape, Modifiers::NONE);
    w.open_palette();
    w.type_text("Quick switcher");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(matches!(w.app.modal, Some(Modal::QuickSwitch { .. })), "an action that opens a dialog opens it over the closed box");
    assert!(!w.app.palette.is_open());
}

// spec: PAL-006
#[test]
fn pal_006_a_source_run_goes_to_the_registered_handler_with_key_and_context() {
    let mut w = W::new("run-source");
    let log = w.record("rec");
    w.app.palette.set_source("rec", vec![cmd("rec", "do:it", "Do the thing", "Rec")]);
    w.open_palette();
    w.type_text("Do the thing");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open(), "the box closes");
    let calls = log.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    let flow = &calls[0];
    assert_eq!((flow.source.as_str(), flow.key.as_str()), ("rec", "do:it"), "the key is the command's, untouched");
    assert!(flow.answers.is_empty());
    assert!(flow.context.note_open && flow.context.folder == Some(PathBuf::new()), "the context of the box: a note is open, in the root");
}

// spec: PAL-006
#[test]
fn pal_006_a_source_without_a_handler_does_nothing_and_says_so() {
    let mut w = W::new("no-handler");
    w.app.palette.set_source("addon:gone", vec![cmd("addon:gone", "go", "Go away", "Gone")]);
    let (tabs, toasts) = (w.app.tabbar.tabs.len(), w.app.toasts.len());
    w.open_palette();
    w.type_text("Go away");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.modal.is_none() && w.app.tabbar.tabs.len() == tabs, "nothing else happened");
    assert_eq!(w.app.toasts.len(), toasts + 1);
    assert!(w.app.toasts.last().unwrap().0.contains("addon:gone"), "{:?}", w.app.toasts.last());
}

// spec: PAL-007
#[test]
fn pal_007_set_source_replaces_one_source_only() {
    let mut p = Palette::default();
    p.set_source("a", vec![cmd("a", "1", "A one", "A"), cmd("a", "2", "A two", "A")]);
    p.set_source("b", vec![cmd("b", "1", "B one", "B")]);
    p.set_source("a", vec![cmd("a", "3", "A three", "A")]);
    let all: Vec<_> = p.commands().map(|c| c.id.as_str()).collect();
    assert_eq!(all, ["a:3", "b:1"], "a:1 and a:2 are replaced, b stays");
    // the Global actions are not a source: no call touches them
    let k = keymap();
    let globals = p.items(&k, &Context::default()).iter().filter(|i| i.id.starts_with("action:")).count();
    p.set_source("action", vec![]);
    assert_eq!(p.items(&k, &Context::default()).iter().filter(|i| i.id.starts_with("action:")).count(), globals);
}

// spec: PAL-007
#[test]
fn pal_007_a_command_of_another_source_is_refused() {
    let mut p = Palette::default();
    let refused = p.set_source("a", vec![cmd("a", "ok", "Fine", "A"), cmd("b", "x", "Foreign", "B"), cmd("ab", "x", "Prefix only", "A")]);
    assert_eq!(refused, ["b:x", "ab:x"]);
    assert_eq!(p.commands().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["a:ok"]);
}

// spec: PAL-007
#[test]
fn pal_007_an_empty_list_removes_the_sources_commands() {
    let mut p = Palette::default();
    p.set_source("a", vec![cmd("a", "1", "A one", "A")]);
    p.set_source("b", vec![cmd("b", "1", "B one", "B")]);
    p.set_source("a", vec![]);
    assert_eq!(p.commands().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b:1"]);
    // a list in which everything is refused removes the old commands, too, and leaves the others
    p.set_source("b", vec![cmd("x", "1", "Foreign", "X")]);
    assert_eq!(p.commands().count(), 0);
}

/// A window whose handler of `rec` asks the step it is given at its first call and records what comes back.
fn asking(tag: &str, step: Step) -> (W, Log) {
    let mut w = W::new(tag);
    let log: Log = Arc::default();
    let l = log.clone();
    w.app.register_palette_handler(
        "rec",
        Arc::new(move |app, flow| {
            l.lock().unwrap().push(flow.clone());
            if flow.answers.is_empty() {
                app.palette.ask(step.clone());
            }
        }),
    );
    w.app.palette.set_source("rec", vec![cmd("rec", "ask", "Ask me", "Rec")]);
    w.open_palette();
    w.type_text("Ask me");
    w.press(Key::Enter, Modifiers::NONE);
    (w, log)
}

fn field_id() -> eframe::egui::Id {
    eframe::egui::Id::unique("palette-field")
}

// spec: PAL-010
#[test]
fn pal_010_ask_shows_the_step_in_the_palette_box() {
    let (w, log) = asking("ask", Step::Text { label: "Name of the thing".into(), default: String::new(), links: false });
    assert!(w.app.palette.is_open() && matches!(w.app.modal, Some(Modal::Palette)), "the same box, the same modal");
    assert!(w.app.shortcuts_blocked(), "and a modal dialog for KEY-038");
    assert!(w.shows("Name of the thing"), "the label of the step is above the field: {:?}", w.hl.text);
    assert!(!w.shows("Ask me"), "the list of commands is gone");
    assert_eq!(log.lock().unwrap().len(), 1, "the handler was asked once and got the answer of nothing yet");
}

// spec: PAL-011
#[test]
fn pal_011_a_text_step_answers_with_the_text_and_the_default_is_selected() {
    let (mut w, log) = asking("text", Step::Text { label: "Name".into(), default: "Untitled".into(), links: false });
    let state = eframe::egui::text_edit::TextEditState::load(w.hl.ctx(), field_id()).expect("the field has a state");
    let range = state.cursor.char_range().expect("a selection");
    let (a, b) = (range.primary.index.0, range.secondary.index.0);
    assert_eq!((w.app.palette.open.as_ref().unwrap().text.as_str(), a.min(b), a.max(b)), ("Untitled", 0, 8), "the default is filled in and selected");
    // typing replaces it
    w.type_text("Plan");
    assert_eq!(w.app.palette.open.as_ref().unwrap().text, "Plan");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(!w.app.palette.is_open());
    let calls = log.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].answers, [Answer::Text("Plan".into())]);
    // the answer may be empty
    let (mut w, log) = asking("text-empty", Step::Text { label: "Name".into(), default: String::new(), links: false });
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[1].answers, [Answer::Text(String::new())]);
    // the default itself is an answer when nothing is typed
    let (mut w, log) = asking("text-default", Step::Text { label: "Name".into(), default: "Untitled".into(), links: false });
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[1].text(0), Some("Untitled"));
}

// spec: PAL-040
#[test]
fn pal_040_a_text_step_with_links_completes_double_brackets_and_esc_closes_only_the_list() {
    let (mut w, log) = asking("links", Step::Text { label: "Ref".into(), default: String::new(), links: true });
    w.type_text("[[B");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.palette.is_open(), "Enter took the suggestion and did not answer yet");
    assert_eq!(w.app.palette.open.as_ref().unwrap().text, "[[B]]", "the link is written as the editor writes it");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(!w.app.palette.is_open());
    assert_eq!(log.lock().unwrap()[1].answers, [Answer::Text("[[B]]".into())], "the answer is the text as typed");
    // Esc with a list open closes only the list; the next one cancels the flow
    let (mut w, log) = asking("links-esc", Step::Text { label: "Ref".into(), default: String::new(), links: true });
    w.type_text("[[B");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.palette.is_open() && w.app.palette.open.as_ref().unwrap().text == "[[B", "the first Esc closes the list");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!w.app.palette.is_open() && log.lock().unwrap().len() == 1, "the next Esc cancels the flow");
    // a step that does not ask for it completes nothing: Enter answers at once
    let (mut w, log) = asking("links-off", Step::Text { label: "Ref".into(), default: String::new(), links: false });
    w.type_text("[[B");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[1].answers, [Answer::Text("[[B".into())]);
}

// spec: PAL-012
#[test]
fn pal_012_a_choice_step_filters_the_options_and_answers_with_the_selected_one() {
    let options = ["Alpha", "Beta", "Gamma"].map(String::from).to_vec();
    let step = Step::Choice { label: "Which".into(), options, header: String::new(), footer: String::new() };
    let (mut w, log) = asking("choice", step.clone());
    assert!(w.shows("Alpha") && w.shows("Beta") && w.shows("Gamma"), "every option is listed");
    w.type_text("ga");
    assert!(w.shows("Gamma") && !w.shows("Alpha") && !w.shows("Beta"), "the list is filtered");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[1].choice(0), Some(2), "the index in the options, not in the filtered list");
    // the arrows and Ctrl+J / K move
    let (mut w, log) = asking("choice-keys", step.clone());
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.press(Key::J, CTRL);
    w.press(Key::J, CTRL);
    w.press(Key::K, CTRL);
    w.press(Key::ArrowUp, Modifiers::NONE);
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[1].choice(0), Some(1));
    // no match: Enter does nothing, the box stays
    let (mut w, log) = asking("choice-none", step);
    w.type_text("zzzz");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.palette.is_open(), "the box stays");
    assert_eq!(log.lock().unwrap().len(), 1, "and no answer was given");
}

fn folder_step(start: &str) -> Step {
    Step::Folder { label: "Folder".into(), start: PathBuf::from(start) }
}

// spec: PAL-013
#[test]
fn pal_013_a_folder_step_lists_the_vault_folders_with_the_start_selected() {
    let sub = Path::new("Notes").join("Sub");
    let (mut w, log) = asking("folder", folder_step("Notes"));
    let open = w.app.palette.open.as_ref().unwrap();
    let lines: Vec<String> = open.step.as_ref().unwrap().lines_for_test("");
    assert_eq!(lines, ["/", "Notes", crate::vault::rel_to_string(&sub).as_str()], "the root as / first, paths as rel_to_string; no hidden folder, no addons folder");
    assert_eq!(open.sel, 1, "the start is selected while the field is empty");
    assert!(w.shows("/") && w.shows("Notes"), "{:?}", w.hl.text);
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[1].folder(0), Some(Path::new("Notes")), "Enter alone takes the start");
    // typing filters; the answer is a vault-relative path
    let (mut w, log) = asking("folder-typed", folder_step("Notes"));
    w.type_text("sub");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[1].folder(0), Some(sub.as_path()));
    // the root is a folder, answered as the empty path
    let (mut w, log) = asking("folder-root", folder_step(""));
    assert_eq!(w.app.palette.open.as_ref().unwrap().sel, 0, "the root is the start");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[1].folder(0), Some(Path::new("")));
    // the folders are read when the step opens: one made since is not in an open step, but in the next one
    std::fs::create_dir_all(w.dir.join("Later")).unwrap();
    w.open_palette();
    w.type_text("Ask me");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.palette.open.as_ref().unwrap().step.as_ref().unwrap().lines_for_test("").contains(&"Later".to_string()));
}

/// A window whose handler of `rec` asks a person step again after every name, as the template flow does, until an empty answer ends it.
fn asking_people(tag: &str) -> (W, Log) {
    let mut w = W::new(tag);
    let log: Log = Arc::default();
    let l = log.clone();
    w.app.register_palette_handler(
        "rec",
        Arc::new(move |app, flow| {
            l.lock().unwrap().push(flow.clone());
            if matches!(flow.answers.last(), Some(Answer::Text(t)) if t.is_empty()) {
                return;
            }
            let picked = flow.answers.iter().filter_map(|a| if let Answer::Text(t) = a { Some(t.clone()) } else { None }).collect();
            app.palette.ask(Step::Person { label: "Who".into(), people: ["Ada Lovelace", "Bob Stone", "Cy Young"].map(String::from).to_vec(), picked });
        }),
    );
    w.app.palette.set_source("rec", vec![cmd("rec", "ask", "Ask me", "Rec")]);
    w.open_palette();
    w.type_text("Ask me");
    w.press(Key::Enter, Modifiers::NONE);
    (w, log)
}

// spec: PAL-041
#[test]
fn pal_041_a_person_step_asks_again_after_each_pick_and_ends_on_an_empty_field() {
    let (mut w, log) = asking_people("person-again");
    assert!(w.shows("Who") && w.shows("Ada Lovelace") && w.shows("Cy Young"), "the people are listed: {:?}", w.hl.text);
    w.type_text("bob");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.palette.is_open(), "the step asks again");
    assert_eq!(log.lock().unwrap()[1].text(0), Some("Bob Stone"), "the selected person is the answer");
    assert!(w.shows("Who") && w.shows("Picked: Bob Stone"), "the answers so far are shown: {:?}", w.hl.text);
    w.type_text("cy");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.palette.is_open() && w.shows("Picked: Bob Stone, Cy Young"), "{:?}", w.hl.text);
    // an empty field ends the question and is its last answer
    w.press(Key::Enter, Modifiers::NONE);
    assert!(!w.app.palette.is_open(), "the box is closed");
    let calls = log.lock().unwrap().clone();
    assert_eq!(calls.len(), 4);
    assert_eq!((calls[3].text(0), calls[3].text(1), calls[3].text(2)), (Some("Bob Stone"), Some("Cy Young"), Some("")));
}

// spec: PAL-041
#[test]
fn pal_041_a_picked_person_is_not_listed_again() {
    let (mut w, _log) = asking_people("person-left-out");
    // Enter on an empty field would end the question (PAL-041): the first of the list is picked by its name
    w.type_text("ada");
    w.press(Key::Enter, Modifiers::NONE);
    let open = w.app.palette.open.as_ref().unwrap();
    let lines = open.step.as_ref().unwrap().lines_for_test("");
    assert_eq!(lines, ["Bob Stone", "Cy Young"], "Ada was picked");
}

// spec: PAL-041
#[test]
fn pal_041_a_typed_name_is_a_free_answer() {
    let (mut w, log) = asking_people("person-free");
    w.type_text("Zed Nobody");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[1].text(0), Some("Zed Nobody"), "no person matches, so the text is the answer");
    // a text that matches a person is offered as typed as well, after the matches
    w.type_text("Bob");
    let lines = w.app.palette.open.as_ref().unwrap().step.as_ref().unwrap().lines_for_test("Bob");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0], "Bob Stone");
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap()[2].text(1), Some("Bob"), "the line of the text as typed");
}

// spec: PAL-041
#[test]
fn pal_041_esc_cancels_the_whole_flow() {
    let (mut w, log) = asking_people("person-esc");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(log.lock().unwrap().len(), 2);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open(), "Esc closes the box");
    assert!(w.app.palette.flow.is_none(), "and drops the answers so far");
    assert_eq!(log.lock().unwrap().len(), 2, "the handler is not called again");
}

// spec: PAL-013
#[test]
fn pal_013_hidden_folders_are_not_listed() {
    let d = test_dir::TestDir::new("palette-folders");
    for rel in [".git", ".shale", "Visible/.cache", ".hidden/deeper", "Visible/Inner", "Skipped/Inside", "Zed"] {
        std::fs::create_dir_all(d.join(rel)).unwrap();
    }
    std::fs::write(d.join("file.md"), "x").unwrap();
    let outside = test_dir::TestDir::new("palette-folders-outside");
    crate::fsutil::must_link(&outside, &d.join("Link to a folder"));
    let inner = crate::vault::rel_to_string(&Path::new("Visible").join("Inner"));
    assert_eq!(steps::list_folders(&d, &[PathBuf::from("Skipped")]), ["/", "Visible", inner.as_str(), "Zed"], "a folder with a dot, a link, a file and the skipped folder are left out");
    assert_eq!(steps::list_folders(&d, &[]).len(), 6, "the skipped one is there when it is not skipped");
    assert_eq!(steps::folder_of("/"), PathBuf::new());
    assert_eq!(steps::folder_of(&inner), Path::new("Visible").join("Inner"));
}

// spec: LANG-014
#[test]
fn lang_014_the_palette_texts_come_from_keys_in_en_and_de() {
    /// puts this thread's language back, also when an assertion fails
    struct Back;
    impl Drop for Back {
        fn drop(&mut self) {
            crate::i18n::select("en");
        }
    }
    let _back = Back;
    let (p, k) = (Palette::default(), keymap());
    let texts = || {
        let group = p.items(&k, &Context::default())[0].group.clone();
        (group, crate::i18n::tr("palette-hint"), crate::i18n::tr("palette-title"), crate::i18n::tr("palette-no-match"))
    };
    crate::i18n::select("en");
    assert_eq!(texts(), ("Global".into(), "Type a command\u{2026}".into(), "Command palette".into(), "Nothing matches".into()));
    crate::i18n::select("de");
    assert_eq!(texts(), ("Allgemein".into(), "Befehl eingeben\u{2026}".into(), "Befehlspalette".into(), "Nichts passt".into()));
}
