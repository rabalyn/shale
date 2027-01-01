//! The commands the app puts in the palette itself (source `shale`, PAL-007) in the whole window.

use super::tests::W;
use crate::app::Modal;
use eframe::egui::{Key, Modifiers};
use std::path::Path;

const NONE: Modifiers = Modifiers::NONE;

fn shale_ids(w: &W) -> Vec<String> {
    let context = w.app.palette_context(w.hl.ctx());
    w.app.palette.items(&w.app.keymap, &context).into_iter().map(|i| i.id).filter(|i| i.starts_with("shale:")).collect()
}

fn select_the_start_of_the_note(w: &mut W) -> String {
    let (tab, text) = (w.app.tabbar.active, w.app.notes.get(Path::new("A.md")).unwrap().text.clone());
    w.app.tabbar.tabs[tab].editor.restore_selection_chars(w.hl.ctx(), &text, (0, 3));
    w.app.focus_editor();
    w.hl.frames(&mut w.app, 3);
    text
}

// spec: PAL-007, PAL-005
#[test]
fn pal_007_the_app_lists_its_own_commands_each_where_it_makes_sense() {
    let mut w = W::new("builtins");
    w.open_palette();
    w.press(Key::Escape, NONE);
    assert_eq!(shale_ids(&w), ["shale:note.rename", "shale:folder.new", "shale:settings.tab", "shale:graph.new", "shale:note.change_type"], "a note is open, nothing has the keyboard");
    // the editor has the keyboard: the commands of the editor
    w.app.focus_editor();
    w.hl.frames(&mut w.app, 3);
    assert_eq!(
        shale_ids(&w),
        [
            "shale:note.rename",
            "shale:folder.new",
            "shale:settings.tab",
            "shale:graph.new",
            "shale:group.insert",
            "shale:note.insert_menu",
            "shale:note.link_menu",
            "shale:note.thesis_insert",
            "shale:note.thesis_part",
            "shale:note.thesis_captions",
            "shale:note.cite",
            "shale:note.reference",
            "shale:note.label",
            "shale:note.formula",
            "shale:note.fold_all",
            "shale:note.unfold_all",
            "shale:note.change_type"
        ]
    );
    // and a selection: the commands that need one
    select_the_start_of_the_note(&mut w);
    assert!(w.app.palette_context(w.hl.ctx()).selection);
    assert_eq!(shale_ids(&w).len(), 20, "{:?}", shale_ids(&w));
    // no note open: no command about a note
    w.app.show_view(crate::app::View::Keymap, false);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(shale_ids(&w), ["shale:folder.new", "shale:settings.tab", "shale:graph.new"]);
}

// spec: PAL-014, PAL-015
#[test]
fn pal_014_a_new_folder_asks_a_name_then_a_folder_and_makes_it_only_at_the_end() {
    let mut w = W::new("new-folder");
    let made = w.dir.join("Notes").join("Fresh");
    let ask = |w: &mut W, name: &str| {
        w.open_palette();
        w.type_text("New folder");
        w.press(Key::Enter, NONE);
        assert!(w.shows("Name of the new folder"), "{:?}", w.hl.text);
        w.type_text(name);
        w.press(Key::Enter, NONE);
        assert!(w.shows("Make it in"), "the second step, with the folders of the vault");
    };
    ask(&mut w, "Fresh");
    assert_eq!(w.app.palette.open.as_ref().unwrap().sel, 0, "the folder of the open note A.md is the root, the start");
    w.press(Key::Escape, NONE);
    assert!(!made.exists() && w.app.modal.is_none(), "Esc in the second step makes nothing");
    ask(&mut w, "Fresh");
    w.type_text("notes");
    w.press(Key::Enter, NONE);
    assert!(made.is_dir(), "made in Notes");
    assert!(!w.app.palette.is_open() && w.app.modal.is_none());
    assert!(w.app.tree.expanded.contains(&Path::new("Notes").join("Fresh")), "and shown in the file list");
}

// spec: PAL-011
#[test]
fn pal_011_rename_the_open_note_from_the_palette() {
    let mut w = W::new("rename");
    w.open_palette();
    w.type_text("Rename the open note");
    w.press(Key::Enter, NONE);
    assert_eq!(w.app.palette.open.as_ref().unwrap().text, "A", "the name of the note is the default");
    w.type_text("Renamed");
    w.press(Key::Enter, NONE);
    w.app.finish_move_job();
    assert!(w.dir.join("Renamed.md").is_file() && !w.dir.join("A.md").exists(), "the file has the new name");
    assert!(w.app.modal.is_none());
}

// spec: PAL-012
#[test]
fn pal_012_a_tab_of_the_settings_is_chosen_from_a_list() {
    let mut w = W::new("settings-tab");
    w.open_palette();
    w.type_text("Open a tab of the settings");
    w.press(Key::Enter, NONE);
    assert!(w.shows("Vault") && w.shows("Fonts"), "the tabs are lines (the first ones are in view): {:?}", w.hl.text);
    w.type_text("fonts");
    w.press(Key::Enter, NONE);
    assert!(matches!(w.app.modal, Some(Modal::Settings { tab: crate::settings::SettingsTab::Fonts, .. })), "Settings opens on the tab, over the closed box");
    assert!(!w.app.palette.is_open());
}

// spec: PAL-005
#[test]
fn pal_005_a_command_of_the_editor_does_what_its_button_does_on_the_selection() {
    let mut w = W::new("editor-command");
    let text = select_the_start_of_the_note(&mut w);
    w.open_palette();
    w.type_text("Bold the selection");
    w.press(Key::Enter, NONE);
    w.hl.frames(&mut w.app, 3);
    let after = w.app.notes.get(Path::new("A.md")).unwrap().text.clone();
    assert!(after.contains("**") && after != text, "the selection is bold: {after:?}");
    assert!(w.app.modal.is_none());
}

// spec: EDIT-450, PAL-007, PAL-015
#[test]
fn edit_450_the_command_of_the_palette_asks_name_and_folder_and_moves_the_selection() {
    let mut w = W::new("split");
    select_the_start_of_the_note(&mut w);
    w.open_palette();
    w.type_text("Turn the selection");
    w.press(Key::Enter, NONE);
    assert!(w.shows("Name of the new note"), "{:?}", w.hl.text);
    w.press(Key::Enter, NONE);
    assert!(w.shows("Make it in"), "{:?}", w.hl.text);
    w.press(Key::Enter, NONE);
    assert!(w.app.modal.is_none() && w.dir.join("O.md").is_file(), "{:?}", w.app.toasts);
    assert!(w.app.notes[Path::new("A.md")].text.contains("[[O]]ne\nbody"), "{}", w.app.notes[Path::new("A.md")].text);
}

// spec: EDIT-460, PAL-007, PAL-015
#[test]
fn edit_460_the_command_of_the_palette_offers_the_types_and_changes_to_the_chosen_one() {
    let mut w = W::new("retype");
    w.open_palette();
    w.type_text("Change the type");
    w.press(Key::Enter, NONE);
    assert!(w.shows("Meeting"), "{:?}", w.hl.text);
    w.type_text("Meeting");
    w.press(Key::Enter, NONE);
    assert!(w.app.modal.is_none());
    assert_eq!(crate::note_types::known::current(&w.app.notes[Path::new("A.md")].text), "meeting");
}
