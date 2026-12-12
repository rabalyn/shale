//! The box of the palette in the whole window, with real key presses (PAL-001, PAL-005, PAL-009, PAL-014, PAL-015).

use super::tests::{cmd, Log, CTRL, CTRL_SHIFT, W};
use super::*;
use crate::app::Modal;
use eframe::egui::{Key, Modifiers, PointerButton};
use std::sync::Arc;

const NONE: Modifiers = Modifiers::NONE;

fn sel(w: &W) -> usize {
    w.app.palette.open.as_ref().expect("the box is open").sel
}

fn editor_has_the_keyboard(w: &W) -> bool {
    let id = w.app.tabbar.tabs[w.app.tabbar.active].editor.id;
    w.hl.ctx().memory(|m| m.has_focus(id))
}

// spec: PAL-001
#[test]
fn pal_001_ctrl_shift_p_opens_the_box_and_esc_closes_it_with_the_keyboard_back_where_it_was() {
    let mut w = W::new("open-close");
    w.app.focus_editor();
    w.hl.frames(&mut w.app, 3);
    assert!(editor_has_the_keyboard(&w), "the editor has the keyboard to begin with");
    assert!(!w.app.shortcuts_blocked());
    w.press(Key::P, CTRL_SHIFT);
    assert!(matches!(w.app.modal, Some(Modal::Palette)) && w.app.palette.is_open(), "Ctrl+Shift+P opens the box");
    assert!(w.app.shortcuts_blocked(), "it is a modal dialog (KEY-038)");
    assert!(!editor_has_the_keyboard(&w), "its text field has the keyboard");
    let first = w.app.palette.listed(&w.app.keymap, &w.app.palette.open.as_ref().unwrap().context, "")[0].label.clone();
    assert!(w.shows(&first), "the list is there at once, the first line selected: {first:?} in {:?}", w.hl.text);
    assert_eq!(sel(&w), 0);
    // Esc closes it without running anything
    let (tabs, notes) = (w.app.tabbar.tabs.len(), w.app.notes.len());
    w.press(Key::Escape, NONE);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open());
    assert!(editor_has_the_keyboard(&w), "the keyboard is back in the editor");
    assert_eq!((w.app.tabbar.tabs.len(), w.app.notes.len()), (tabs, notes));
    // Ctrl+Shift+P again, and once more: it closes the box
    w.press(Key::P, CTRL_SHIFT);
    assert!(w.app.palette.is_open());
    w.press(Key::P, CTRL_SHIFT);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open(), "Ctrl+Shift+P while it is open closes it");
    assert!(editor_has_the_keyboard(&w));
    // a rebound key opens it, and the old one does not
    w.app.keymap.set(Action::CommandPalette, crate::keys::Binding::parse("Ctrl+Alt+Q").unwrap()).unwrap();
    w.press(Key::P, CTRL_SHIFT);
    assert!(w.app.modal.is_none(), "the old key is free");
    w.press(Key::Q, Modifiers { alt: true, ctrl: true, shift: false, mac_cmd: false, command: true });
    assert!(w.app.palette.is_open(), "the key it has now opens it");
}

// spec: PAL-001
#[test]
fn pal_001_no_other_shortcut_fires_while_the_palette_is_open() {
    let mut w = W::new("no-leak");
    w.app.palette.set_source("rec", vec![cmd("rec", "ask", "Ask me", "Rec")]);
    let log = w.record("rec");
    w.open_palette();
    let (tabs, files) = (w.app.tabbar.tabs.len(), std::fs::read_dir(&w.dir).unwrap().count());
    for (key, mods) in [(Key::N, CTRL), (Key::W, CTRL), (Key::O, CTRL), (Key::E, CTRL), (Key::S, CTRL), (Key::Comma, CTRL), (Key::F, CTRL), (Key::H, CTRL), (Key::PageDown, CTRL)] {
        w.press(key, mods);
        assert!(matches!(w.app.modal, Some(Modal::Palette)), "{key:?} changed the dialog");
    }
    assert_eq!((w.app.tabbar.tabs.len(), std::fs::read_dir(&w.dir).unwrap().count()), (tabs, files), "no tab closed, no note made");
    assert_eq!(w.app.palette.open.as_ref().unwrap().text, "", "and none of the keys was typed into the field");
    assert!(log.lock().unwrap().is_empty());
    // the same in the step of a flow
    w.type_text("Ask me");
    w.app.register_palette_handler(
        "rec",
        Arc::new(|app, flow| {
            if flow.answers.is_empty() {
                app.palette.ask(Step::Text { label: "Q".into(), default: String::new(), links: false })
            }
        }),
    );
    w.press(Key::Enter, NONE);
    assert!(w.shows("Q"));
    w.press(Key::N, CTRL);
    w.press(Key::O, CTRL);
    assert!(matches!(w.app.modal, Some(Modal::Palette)) && w.app.tabbar.tabs.len() == tabs, "the step is as modal as the list");
    // after the box is gone the key works again
    w.press(Key::Escape, NONE);
    w.press(Key::O, CTRL);
    assert!(matches!(w.app.modal, Some(Modal::QuickSwitch { .. })));
}

// spec: PAL-005
#[test]
fn pal_005_a_folder_command_gets_the_selected_folder_else_the_notes_folder_else_the_root() {
    let mut w = W::new("folder-context");
    let log = w.record("rec");
    w.app.palette.set_source("rec", vec![Command::of_source("rec", "f", "Work on a folder", "Rec", When::FolderContext), Command::of_source("rec", "e", "Edit the selection", "Rec", When::SelectionInEditor)]);
    let run = |w: &mut W| {
        w.open_palette();
        w.type_text("Work on a folder");
        w.press(Key::Enter, NONE);
        assert!(w.app.modal.is_none());
        log.lock().unwrap().last().unwrap().context.clone()
    };
    // the note A.md is open at the root, nothing selected in the file list
    let c = run(&mut w);
    assert_eq!(c.folder, Some(PathBuf::new()), "the folder of the open note: the root");
    assert!(c.note_open && !c.selection);
    // the open note is in a folder
    w.app.open(&Path::new("Notes").join("B.md"), false);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(run(&mut w).folder, Some(PathBuf::from("Notes")), "the folder of the open note");
    // a selected folder of the file list wins, and so does the folder of a selected file
    w.app.tree.sel = Some(Path::new("Notes").join("Sub"));
    assert_eq!(run(&mut w).folder, Some(Path::new("Notes").join("Sub")), "the selected folder");
    w.app.tree.sel = Some(PathBuf::from("A.md"));
    assert_eq!(run(&mut w).folder, Some(PathBuf::new()), "a selected file stands for its folder");
    // no note open and nothing selected: the root
    w.app.tree.sel = None;
    w.app.show_view(crate::app::View::Keymap, false);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(run(&mut w).folder, Some(PathBuf::new()), "the root");
    // the command gets the context of the moment the box opened
    w.app.open(&Path::new("Notes").join("B.md"), false);
    w.hl.frames(&mut w.app, 3);
    w.open_palette();
    w.app.tree.sel = Some(Path::new("Notes").join("Sub"));
    w.type_text("Work on a folder");
    w.press(Key::Enter, NONE);
    assert_eq!(log.lock().unwrap().last().unwrap().context.folder, Some(PathBuf::from("Notes")), "the selection that came after the box opened does not count");
    // a command for a selection is not listed without one
    w.open_palette();
    w.type_text("Edit the selection");
    let context = w.app.palette.open.as_ref().unwrap().context.clone();
    assert!(w.app.palette.listed(&w.app.keymap, &context, "Edit the selection").iter().all(|i| i.id != "rec:e"), "no selection, no line");
}

/// Four commands in two groups with labels that match `zz` alike, in the order a1 a2 b1 b2.
fn two_groups(w: &mut W) -> Log {
    let log = w.record("rec");
    let mut list = vec![];
    for (group, names) in [("G1", ["a1", "a2"]), ("G2", ["b1", "b2"])] {
        list.extend(names.iter().map(|n| cmd("rec", n, &format!("Zz {n}"), group)));
    }
    w.app.palette.set_source("rec", list);
    w.open_palette();
    w.type_text("zz");
    log
}

// spec: PAL-009
#[test]
fn pal_009_ctrl_j_k_and_arrows_move_by_a_line_and_ctrl_shift_j_k_by_a_group() {
    let mut w = W::new("move");
    two_groups(&mut w);
    let lines: Vec<String> = w.app.palette.listed(&w.app.keymap, &w.app.palette.open.as_ref().unwrap().context, "zz").into_iter().filter(|i| i.id.starts_with("rec:")).map(|i| i.id).collect();
    assert_eq!(lines, ["rec:a1", "rec:a2", "rec:b1", "rec:b2"]);
    // (the Global actions that match "zz" would shift the places: there are none)
    assert_eq!(w.app.palette.listed(&w.app.keymap, &w.app.palette.open.as_ref().unwrap().context, "zz").len(), 4);
    assert_eq!(sel(&w), 0);
    w.press(Key::J, CTRL);
    assert_eq!(sel(&w), 1, "Ctrl+J: a line down");
    w.press(Key::ArrowDown, NONE);
    assert_eq!(sel(&w), 2, "Down");
    w.press(Key::K, CTRL);
    assert_eq!(sel(&w), 1, "Ctrl+K: a line up");
    w.press(Key::ArrowUp, NONE);
    assert_eq!(sel(&w), 0, "Up");
    w.press(Key::ArrowUp, NONE);
    assert_eq!(sel(&w), 0, "no wrap at the top");
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(sel(&w), 2, "Ctrl+Shift+J: the first line of the next group");
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(sel(&w), 2, "no next group: it stays");
    w.press(Key::ArrowDown, NONE);
    w.press(Key::ArrowDown, NONE);
    assert_eq!(sel(&w), 3, "no wrap at the end");
    w.press(Key::K, CTRL_SHIFT);
    assert_eq!(sel(&w), 0, "Ctrl+Shift+K: the first line of the previous group");
    w.press(Key::K, CTRL_SHIFT);
    assert_eq!(sel(&w), 0);
    // typing puts the selection on the first line again
    w.press(Key::ArrowDown, NONE);
    w.type_text("1");
    assert_eq!(sel(&w), 0);
    // none of the keys was typed
    assert_eq!(w.app.palette.open.as_ref().unwrap().text, "zz1");
    // the keys are the definable list-window actions: rebind one and the old key stops
    w.app.keymap.set(Action::ListNextGroup, crate::keys::Binding::parse("Ctrl+Alt+J").unwrap()).unwrap();
    w.press(Key::Backspace, NONE);
    w.press(Key::J, CTRL_SHIFT);
    assert_eq!(sel(&w), 0, "the old key does nothing");
    w.press(Key::J, Modifiers { alt: true, ctrl: true, shift: false, mac_cmd: false, command: true });
    assert_eq!(sel(&w), 2, "the new key moves by a group");
}

// spec: PAL-009
#[test]
fn pal_009_enter_runs_and_esc_closes() {
    let mut w = W::new("enter-esc");
    let log = two_groups(&mut w);
    w.press(Key::J, CTRL);
    w.press(Key::J, CTRL);
    w.press(Key::Enter, NONE);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open(), "Enter closes the box");
    let calls = log.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "and runs the selected command");
    assert_eq!(calls[0].key, "b1", "the third line");
    // the command is the newest of the recent ones now
    assert_eq!(w.app.palette.recent_ids(), ["rec:b1"]);
    // Esc closes it and runs nothing
    w.open_palette();
    w.type_text("zz");
    w.press(Key::Escape, NONE);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open());
    assert_eq!(log.lock().unwrap().len(), 1);
    // a click on a line runs it as Enter does
    w.open_palette();
    w.type_text("zz");
    let at = w.hl.find_label(&mut w.app, "Zz a2").center();
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    assert_eq!(log.lock().unwrap().len(), 2);
    assert_eq!(log.lock().unwrap()[1].key, "a2");
    // recent first with an empty field: b1 ran first, a2 after it
    w.open_palette();
    assert_eq!(w.app.palette.listed(&w.app.keymap, &w.app.palette.open.as_ref().unwrap().context, "")[0].id, "rec:a2");
    // Enter with no line does nothing
    w.type_text("qqqqqqqq");
    w.press(Key::Enter, NONE);
    assert!(w.app.palette.is_open() && log.lock().unwrap().len() == 2);
}

/// A flow of two steps: a name, then a choice made from the name; `done` gets the answers of the last call, and a file
/// is written only then.
fn flow_of_two(w: &mut W) -> (Log, std::path::PathBuf) {
    let (log, out) = (Log::default(), w.dir.join("written.txt"));
    let (l, target) = (log.clone(), out.clone());
    w.app.register_palette_handler(
        "flow",
        Arc::new(move |app, flow| {
            l.lock().unwrap().push(flow.clone());
            match flow.answers.as_slice() {
                [] => app.palette.ask(Step::Text { label: "Name".into(), default: String::new(), links: false }),
                [Answer::Text(name)] => app.palette.ask(Step::Choice { label: "Kind".into(), options: vec![format!("{name}-a"), format!("{name}-b")], header: String::new(), footer: String::new() }),
                [Answer::Text(name), Answer::Choice(i)] => std::fs::write(&target, format!("{name}/{i}")).unwrap(),
                _ => unreachable!(),
            }
        }),
    );
    w.app.palette.set_source("flow", vec![cmd("flow", "go", "Run the flow", "Flow")]);
    (log, out)
}

// spec: PAL-014
#[test]
fn pal_014_two_steps_run_by_keyboard_and_the_second_sees_the_first_answer() {
    let mut w = W::new("two-steps");
    let (log, out) = flow_of_two(&mut w);
    w.open_palette();
    w.type_text("Run the flow");
    w.press(Key::Enter, NONE);
    assert!(w.shows("Name"), "the first step: the label above the field");
    assert!(matches!(w.app.modal, Some(Modal::Palette)), "the box stays open between the steps");
    w.type_text("hi");
    w.press(Key::Enter, NONE);
    assert!(w.shows("Kind") && w.shows("hi-a") && w.shows("hi-b"), "the second step shows what the first answer made: {:?}", w.hl.text);
    assert!(!out.exists(), "nothing is written before the last answer");
    w.press(Key::ArrowDown, NONE);
    w.press(Key::Enter, NONE);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open(), "the last answer closes the box");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "hi/1", "the handler of the last answer wrote it, with both answers");
    let calls = log.lock().unwrap().clone();
    assert_eq!(calls.iter().map(|f| f.answers.len()).collect::<Vec<_>>(), [0, 1, 2]);
    assert!(calls.iter().all(|f| f.source == "flow" && f.key == "go"), "every call is for the command that started the flow");
    // a mouse click on a line answers as Enter does
    std::fs::remove_file(&out).unwrap();
    w.open_palette();
    w.type_text("Run the flow");
    w.press(Key::Enter, NONE);
    w.type_text("yo");
    w.press(Key::Enter, NONE);
    let at = w.hl.find_label(&mut w.app, "yo-b").center();
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "yo/1");
}

// spec: PAL-015
#[test]
fn pal_015_esc_in_the_second_step_cancels_the_flow_and_writes_nothing() {
    let mut w = W::new("cancel");
    let (log, out) = flow_of_two(&mut w);
    let start = |w: &mut W| {
        w.open_palette();
        w.type_text("Run the flow");
        w.press(Key::Enter, NONE);
        w.type_text("zed");
        w.press(Key::Enter, NONE);
        assert!(w.shows("Kind"), "the second step is open");
    };
    start(&mut w);
    w.press(Key::Escape, NONE);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open(), "Esc closes the box");
    assert!(w.app.palette.flow.is_none(), "and drops the flow with its answers");
    assert!(!out.exists(), "nothing was written");
    assert_eq!(log.lock().unwrap().len(), 2, "the handler was not called again");
    // closing the box another way cancels the same way: the key of the palette
    start(&mut w);
    w.press(Key::P, CTRL_SHIFT);
    assert!(w.app.modal.is_none() && !out.exists() && w.app.palette.flow.is_none());
    // a new flow starts clean: no answer of the old one is in it
    let before = log.lock().unwrap().len();
    w.open_palette();
    w.type_text("Run the flow");
    w.press(Key::Enter, NONE);
    let calls = log.lock().unwrap().clone();
    assert!(calls[before].answers.is_empty(), "the first call has no answers");
    // Esc in the first step cancels as well
    w.press(Key::Escape, NONE);
    assert!(w.app.modal.is_none() && !out.exists());
    // and the whole flow, to the end, writes once
    w.open_palette();
    w.type_text("Run the flow");
    w.press(Key::Enter, NONE);
    w.type_text("end");
    w.press(Key::Enter, NONE);
    w.press(Key::Enter, NONE);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "end/0");
}
