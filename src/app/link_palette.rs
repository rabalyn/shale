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
        let (mut lists, mut inserts) = (Vec::new(), Vec::new());
        for e in crate::link_prefix::entries() {
            // the add-on's own names in English find its commands too, and are never shown (LANG-028)
            let english = self.addons_app.english_manifest(&e.owner).and_then(|m| m.link_source);
            let command = |source: &str, label: &str, shown: &str, english: Option<String>| {
                let command = Command::of_source(source, &e.owner, label, "Editor", When::EditorFocused);
                Command { also: english.filter(|en| en != shown).unwrap_or_default(), ..command }
            };
            lists.push(command(SOURCE, &tr_args("link-cmd-insert", &[("name", e.name.as_str())]), &e.name, english.as_ref().map(|s| s.name.clone())));
            if let Some(insert) = &e.insert {
                let label = tr_args("link-cmd-download", &[("label", insert.label.as_str())]);
                inserts.push(command(INSERT, &label, &insert.label, english.and_then(|s| s.insert).map(|i| i.label)));
            }
        }
        self.palette.set_source(SOURCE, lists);
        self.register_palette_handler(SOURCE, Arc::new(|app, flow| app.open_link_list(&flow.key)));
        self.palette.set_source(INSERT, inserts);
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

    // spec: LANG-028
    #[test]
    fn lang_028_the_palette_finds_a_link_source_by_the_add_ons_english_names() {
        use crate::link_prefix::{offer_insert, register_own, unregister, Shown};
        const ADDON: &str = "link-english";
        let (mut app, _d) = test_app("link-palette-english");
        let dir = test_dir::TestDir::new("link-palette-english-addon");
        crate::i18n::select("de");
        app.addons_app = crate::settings::addon_english_search_tests::keyed_app(&dir, ADDON).0;
        // (the names the registry has are those of the manifest in the language of the window)
        let shown = app.addons_app.manifest(ADDON).and_then(|m| m.link_source).expect("a link source");
        let insert = shown.insert.expect("something to insert");
        register_own(ADDON, Shown { name: &shown.name, icon: "tasks" }, "zqe");
        offer_insert(ADDON, Some(Shown { name: &insert.label, icon: "tasks" }));
        app.register_link_palette();
        unregister(ADDON);
        crate::i18n::select("en");
        let context = crate::palette::Context { editor_focused: true, ..Default::default() };
        let cases = [("linksource:link-english", "Photo box", "Bilderkiste"), ("linkinsert:link-english", "Snapshot", "Schnappschuss")];
        for (id, english, german) in cases {
            for typed in [english, german] {
                let hits = app.palette.listed(&app.keymap, &context, typed);
                let hit = hits.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("{typed} finds {id}"));
                assert!(hit.label.contains(german) && !hit.label.contains(english), "German is shown: {}", hit.label);
            }
        }
    }
}
