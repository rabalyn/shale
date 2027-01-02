//! The commands the app itself puts in the command palette (source `shale`, PAL-007): rename the open note, a new folder,
//! a tab of the settings, and a few commands of the editor. Each is a flow of the palette (PAL-010 to PAL-015): it asks
//! what it needs in the box and writes only when it has the last answer.

use super::ShaleApp;
use crate::palette::{Command, Flow, Step, When};
use crate::settings::SettingsTab;
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

/// The name of the source of the app's own commands.
pub(crate) const SOURCE: &str = "shale";

/// The key of the flow Ctrl+N starts (PAL-020); it is no line of the list, the Global action "New note" is.
const NEW_NOTE: &str = "note.new";

/// The commands of the source: the key of each is what its handler dispatches on. A key that is the id of an action of
/// the note view (`note.bold`) does what that action's button does.
fn commands() -> Vec<Command> {
    let command = |key: &str, label: &str, group: &str, when| Command::of_source(SOURCE, key, label, group, when);
    vec![
        command("note.rename", "Rename the open note", "Note", When::NoteOpen),
        command("note.update_from_event", &crate::i18n::tr("palette-update-from-event"), "Note", When::EventNote),
        command("folder.new", "New folder", "Vault", When::FolderContext),
        command("settings.tab", "Open a tab of the settings", "Settings", When::Always),
        command("graph.new", &crate::i18n::tr("graph-view-new"), "Graph", When::Always),
        command("group.insert", &crate::i18n::tr("palette-insert-group"), "Editor", When::EditorFocused),
        command("note.insert_menu", &crate::i18n::tr("palette-insert-menu"), "Editor", When::EditorFocused),
        command("note.link_menu", &crate::i18n::tr("palette-link-menu"), "Editor", When::EditorFocused),
        command("note.thesis_insert", &crate::i18n::tr("palette-thesis-insert"), "Editor", When::EditorFocused),
        command("note.thesis_part", &crate::i18n::tr("palette-thesis-part"), "Editor", When::EditorFocused),
        command("note.thesis_captions", &crate::i18n::tr("palette-thesis-captions"), "Editor", When::EditorFocused),
        command("note.cite", &crate::i18n::tr("palette-cite"), "Editor", When::EditorFocused),
        command("note.reference", &crate::i18n::tr("palette-reference"), "Editor", When::EditorFocused),
        command("note.label", &crate::i18n::tr("palette-label"), "Editor", When::EditorFocused),
        command("note.formula", &crate::i18n::tr("palette-formula"), "Editor", When::EditorFocused),
        command("note.fold_all", "Fold every block of the note", "Editor", When::EditorFocused),
        command("note.unfold_all", "Unfold every block of the note", "Editor", When::EditorFocused),
        command("note.bold", "Bold the selection", "Editor", When::SelectionInEditor),
        command("note.italic", "Italicize the selection", "Editor", When::SelectionInEditor),
        command("note.turn_into_note", &crate::i18n::tr("palette-turn-into-note"), "Note", When::SelectionInEditor),
        command("note.change_type", &crate::i18n::tr("palette-change-type"), "Note", When::NoteOpen),
    ]
}

impl ShaleApp {
    /// Put the commands of the app into the palette and register their handler (called when the box opens, so a changed
    /// list needs no other place).
    pub(crate) fn register_palette_builtins(&mut self) {
        self.palette.set_source(SOURCE, commands());
        self.register_palette_handler(SOURCE, Arc::new(|app, flow| app.run_shale_command(flow)));
        self.register_forge_palette();
        self.register_link_palette();
        self.register_shared_lists_palette();
    }

    pub(super) fn run_shale_command(&mut self, flow: &Flow) {
        match flow.key.as_str() {
            "note.rename" => self.palette_rename(flow),
            "note.update_from_event" => {
                if let Some(rel) = self.current_path() {
                    self.update_from_event(&rel);
                }
            }
            "group.insert" => self.palette_insert_group(flow),
            // chosen by name they act with the thesis bar hidden too (KEY-090)
            "note.cite" => self.thesis_chosen(crate::keys::Action::NoteCite),
            "note.reference" => self.thesis_chosen(crate::keys::Action::NoteReference),
            "note.label" => self.thesis_chosen(crate::keys::Action::NoteLabel),
            "note.formula" => self.thesis_chosen(crate::keys::Action::NoteFormula),
            "note.turn_into_note" => self.split_chosen(),
            "note.change_type" => self.type_chosen(),
            "folder.new" => self.palette_new_folder(flow),
            NEW_NOTE => self.palette_new_note(flow),
            "settings.tab" => self.palette_settings_tab(flow),
            "graph.new" => self.new_graph_view(),
            key => self.palette_note_action(key),
        }
    }

    /// Ctrl+N (PAL-020): ask the name of the note, then the folder, in the palette box.
    pub(crate) fn new_note_flow(&mut self, ctx: &egui::Context) {
        self.register_palette_builtins();
        let mut flow = Flow::new(SOURCE, NEW_NOTE, self.palette_context(ctx));
        // the folder step starts where PAL-022 says, as it is when the key is pressed
        flow.context.folder = Some(self.new_note_start());
        self.run_palette_command(ctx, flow);
    }

    /// The folder the folder step of a new note starts at (PAL-022): the folder of the open note, else the selected
    /// folder of the file list, else the vault root.
    fn new_note_start(&self) -> PathBuf {
        let Some(vault) = self.vault.as_ref() else { return PathBuf::new() };
        let open = self.current_path().map(|p| p.parent().map(PathBuf::from).unwrap_or_default());
        let selected = self.tree.sel.as_ref().map(|s| if vault.folders.contains(s) { s.clone() } else { s.parent().map(PathBuf::from).unwrap_or_default() });
        open.or(selected).unwrap_or_default()
    }

    /// A new note: ask its name (empty is "Untitled", PAL-021), then the folder (PAL-022); make it and open it when both
    /// are answered (PAL-020).
    fn palette_new_note(&mut self, flow: &Flow) {
        let Some(name) = flow.text(0) else {
            self.palette.ask(Step::Text { label: "Name of the note".into(), default: String::new(), links: false });
            return;
        };
        let Some(folder) = flow.folder(1) else {
            self.palette.ask(Step::Folder { label: "Make it in".into(), start: flow.context.folder.clone().unwrap_or_default() });
            return;
        };
        // a folder with a rule asks the template's questions instead (TPL-042); the typed name is the title of the note (TPL-043)
        if self.new_note_by_rule(folder, name) {
            return;
        }
        // busy, the typed name is kept in a dialog (SYNC-164)
        self.make_or_keep_note(folder, super::new_note_kept::KeptWhat::Single { name: name.to_string() });
    }

    /// Rename the open note: ask the new name, with the old one selected; rename when it is answered.
    fn palette_rename(&mut self, flow: &Flow) {
        let Some(rel) = self.current_path() else { return };
        let Some(name) = flow.text(0) else {
            let shown = self.vault.as_ref().and_then(|v| v.file(&rel).map(|f| f.display_name())).unwrap_or_default();
            self.palette.ask(Step::Text { label: "New name of the note".into(), default: shown, links: false });
            return;
        };
        if !name.trim().is_empty() {
            if let Err(e) = self.start_rename(&rel, name) {
                self.toast(format!("Could not rename: {e}"));
            }
        }
    }

    /// A new folder: ask its name, then the folder it goes in (the folder of the context first); make it when both are
    /// answered.
    fn palette_new_folder(&mut self, flow: &Flow) {
        let Some(name) = flow.text(0) else {
            self.palette.ask(Step::Text { label: "Name of the new folder".into(), default: String::new(), links: false });
            return;
        };
        let Some(parent) = flow.folder(1) else {
            self.palette.ask(Step::Folder { label: "Make it in".into(), start: flow.context.folder.clone().unwrap_or_default() });
            return;
        };
        if name.trim().is_empty() {
            return;
        }
        match self.create_folder(parent, name) {
            Ok(rel) => {
                // the new folder is shown in the file list
                let mut dir = Some(rel.as_path());
                while let Some(d) = dir.filter(|d| !d.as_os_str().is_empty()) {
                    self.tree.expanded.insert(d.to_path_buf());
                    dir = d.parent();
                }
            }
            Err(e) => self.toast(format!("Could not create folder: {e}")),
        }
    }

    /// Open Settings on a tab chosen from a list.
    fn palette_settings_tab(&mut self, flow: &Flow) {
        // the tabs in the order of the list: the pages below Add-ons follow it (EXT-230)
        let mut tabs = SettingsTab::ALL.to_vec();
        if let Some(at) = tabs.iter().position(|t| *t == SettingsTab::Addons) {
            let pages = crate::settings::addon_tabs::list(&self.addons_app, &self.cfg.enabled_addons);
            tabs.splice(at + 1..=at, pages.iter().map(|p| SettingsTab::Addon(p.key())));
        }
        match flow.choice(0) {
            None => self.palette.ask(Step::Choice { label: "Open a tab of the settings".into(), options: tabs.iter().map(|t| t.label().to_string()).collect(), header: String::new(), footer: String::new() }),
            Some(i) => {
                if let Some(tab) = tabs.get(i).copied() {
                    self.open_settings(tab);
                }
            }
        }
    }

    /// What the button of the note view with the id `key` does (the Alt key of it, KEY-015), on the note that is open.
    fn palette_note_action(&mut self, key: &str) {
        let (Some(ctx), Some(def)) = (self.ctx.clone(), crate::keys::defs().find(|d| d.id == key)) else { return };
        self.note_key(&ctx, def.action);
    }
}

#[cfg(test)]
mod tests {
    use crate::note_entries::{inserts, What};

    // spec: EDIT-484
    #[test]
    fn edit_484_every_command_of_the_palette_that_inserts_into_a_note_is_in_the_insert_list() {
        // each command of the app's own for the editor is said here to insert or not: a new one has to be put in one of the two
        let inserts_into_a_note = [("shale:group.insert", What::Group), ("shale:note.formula", What::Formula)];
        let no_insert = ["shale:note.fold_all", "shale:note.unfold_all", "shale:note.bold", "shale:note.italic", "shale:note.insert_menu"];
        // lists, and what the Insert menu has for a thesis note only
        let thesis = ["shale:note.link_menu", "shale:note.thesis_insert", "shale:note.thesis_part", "shale:note.thesis_captions", "shale:note.cite", "shale:note.reference", "shale:note.label"];
        let list = inserts();
        for (id, what) in &inserts_into_a_note {
            assert!(list.iter().any(|i| i.what == *what), "{id} is in no insert menu");
        }
        for c in super::commands().iter().filter(|c| c.group == "Editor") {
            assert!(inserts_into_a_note.iter().any(|(id, _)| *id == c.id) || no_insert.contains(&c.id.as_str()) || thesis.contains(&c.id.as_str()), "{}: does it insert into a note?", c.id);
        }
    }
}
