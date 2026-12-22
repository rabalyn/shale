//! "Insert a link from <name>" in the palette, one command for each link source of the registry (EXT-434, EXT-444).

use super::{ShaleApp, View};
use crate::i18n::tr_args;
use crate::palette::{Command, When};
use std::sync::Arc;

/// The name of the source of these commands.
const SOURCE: &str = "linksource";
/// The name of the source of the commands that insert a downloaded file (EXT-445).
const INSERT: &str = "linkinsert";

impl ShaleApp {
    /// Puts the commands of the link sources there are now into the palette (called when the box opens).
    pub(crate) fn register_link_palette(&mut self) {
        let command = |e: crate::link_prefix::Entry| Command::of_source(SOURCE, &e.owner, &tr_args("link-cmd-insert", &[("name", e.name.as_str())]), "Editor", When::EditorFocused);
        self.palette.set_source(SOURCE, crate::link_prefix::entries().into_iter().map(command).collect());
        self.register_palette_handler(SOURCE, Arc::new(|app, flow| app.open_link_list(&flow.key)));
        let insert = |e: crate::link_prefix::Entry| Some(Command::of_source(INSERT, &e.owner, &tr_args("link-cmd-download", &[("label", e.insert?.label.as_str())]), "Editor", When::EditorFocused));
        self.palette.set_source(INSERT, crate::link_prefix::entries().into_iter().filter_map(insert).collect());
        self.register_palette_handler(INSERT, Arc::new(|app, flow| app.open_link_download(&flow.key)));
    }

    /// Opens the list of the link source `owner` at the caret or selection of the note of the active tab (EXT-444).
    pub(crate) fn open_link_list(&mut self, owner: &str) {
        if let Some(editor) = self.note_editor() {
            editor.open_link_list(owner);
        }
    }

    /// [`ShaleApp::open_link_list`] with Download chosen (EXT-445).
    pub(crate) fn open_link_download(&mut self, owner: &str) {
        if let Some(editor) = self.note_editor() {
            editor.open_link_download(owner);
        }
    }

    /// The editor of the note of the active tab, when it is one that is written in.
    fn note_editor(&mut self) -> Option<&mut crate::editor::NoteEditor> {
        let active = self.tabbar.active;
        self.tabbar.tabs.get_mut(active).filter(|t| matches!(t.view, View::Note(_)) && !t.reading).map(|t| &mut t.editor)
    }
}

#[cfg(test)]
mod tests {
    use crate::app::tests::test_app;

    // spec: EXT-434, EXT-444
    #[test]
    fn ext_444_the_palette_has_a_command_for_a_link_source_and_paperless_is_one_while_the_vault_has_a_server() {
        let (mut app, _d) = test_app("link-palette");
        app.vdata.settings.paperless.url = "https://paperless.example".into();
        app.list_paperless_source();
        app.register_link_palette();
        assert!(app.palette.commands().any(|c| c.id == "linksource:paperless" && c.label.contains("Paperless")));
        app.vdata.settings.paperless.url.clear();
        app.list_paperless_source();
        assert_eq!(app.dms.listed, None, "no server: not a source");
    }
}
