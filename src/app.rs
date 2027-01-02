//! Application state, actions and the main window layout.

use crate::config::Config;
use crate::drawing::DrawingDoc;
use crate::editor::{EditorAction, NoteEditor};
use crate::fsutil;
use crate::git::TreeGuard;
use crate::graph::{GraphClick, Graphs};
use crate::keys::{Action as KeyAction, Scope};
use crate::markdown;
use crate::note_create;
use crate::panels::FileTree;
use crate::reader::{ReaderAction, SceneCache};
use crate::search_panel::SearchBox;
use crate::theme;
use crate::vault::move_journal;
use crate::vault::watched::Watched;
use crate::vault::{self, rel_to_string, FileKind, Saved, Vault};
use crate::vault_path::VaultPath;
use eframe::egui::{self, Key, Modifiers, Ui};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Gives each app built without persistence (tests, screenshots) its own mail folder.
static NEXT_MAIL_ROOT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub struct Options {
    pub screenshot: Option<PathBuf>,
    pub vault: Option<PathBuf>,
    /// Testing aid: which view to show first (tasks, graph, drawing, reading).
    pub view: Option<String>,
    /// Testing aid: keys typed into the window (see `--keys`).
    pub keys: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum View {
    Empty,
    Note(PathBuf),
    Drawing(PathBuf),
    /// an Obsidian base, read-only (QUERY-045); its state is `ShaleApp::base_tabs`
    Base(PathBuf),
    /// a text or source code file, read-only (EDIT-202); its state is `ShaleApp::text_tabs`
    Text(PathBuf),
    /// a diagram whose file format an add-on provides, shown and, where the add-on can, edited (EXT-378, EXT-477); its state is `ShaleApp::diagram_tabs`
    Diagram(PathBuf),
    Tasks,
    /// a graph view with its id (LINK-070): `main` is the graph tab of the ribbon; its state is in `ShaleApp::graphs`
    Graph(crate::graph::GraphId),
    /// the Kanban boards of the vault (BOARD-007); the board shown is `ShaleApp::boards.current`
    Boards,
    /// the keyboard with every shortcut (KEY-058); its state is `ShaleApp::keymap_view`
    Keymap,
    /// the notes and drawings no link connects (NAV-072); its state is `ShaleApp::unlinked`
    Unlinked,
    /// the trash of the vault, with Restore and Empty trash now (VAULT-056); its state is `ShaleApp::trash_view`
    Trash,
    /// the main view of a source (Calendar, Mail, Feeds, Chat, ...): a handle to its registry entry and the state of the tab,
    /// of the type the source says (EXT-047, `view_sources`)
    Source(crate::view_sources::SourceView),
    /// The text of the settings file (`~/.config/shale/config.toml`), outside every vault (CFG-011)
    SettingsFile,
    /// The release notes of the program, read-only and in no vault (UPD-031); its state is `ShaleApp::release_notes`
    ReleaseNotes,
}

impl View {
    /// The graph tab of the ribbon, the view `main` (LINK-070).
    pub fn graph() -> View {
        View::Graph(crate::graph::GraphId::main())
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            View::Note(p) | View::Drawing(p) | View::Base(p) | View::Text(p) | View::Diagram(p) => Some(p),
            _ => None,
        }
    }
}

pub struct Tab {
    pub id: u64,
    pub view: View,
    pub back: Vec<View>,
    pub fwd: Vec<View>,
    pub reading: bool,
    /// The line of a heading the reading view scrolls to when it next draws (LINK-015).
    pub reader_line: Option<usize>,
    /// Pinned tabs sit left of all others (NAV-016).
    pub pinned: bool,
    /// Where the cursor and the scroll of the note are (NAV-038).
    pub place: NotePlace,
    pub editor: NoteEditor,
    pub title_buf: String,
    pub title_for: Option<PathBuf>,
    /// The title the title line was last set from: when the note's title changes by other means (an undo, a redo, a reload, a sync) and the field has no keyboard, the field follows (#895).
    pub title_shown: String,
    /// The thesis bar was switched on for this tab (`note.thesis_bar`, the ⋯ menu; EDIT-130): not saved.
    pub thesis_bar: bool,
    /// The steps across tabs that Back and Forward make in this tab (NAV-078): not saved.
    pub jumps: tab_jumps::TabJumps,
    /// The line at the top of the visible text and the entry of the outline a click chose (LINK-028): not saved.
    pub follow: crate::outline_follow::Follow,
}

/// Where a note tab is looked at: the selection (char indices) and the scroll offset of the last frame
/// it was shown, which are saved with the tab (NAV-038), and what a restored tab still has to put
/// into its view when it is first shown (a tab that is never shown keeps what it was given).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NotePlace {
    pub cursor: Option<(usize, usize)>,
    pub scroll: Option<f32>,
    pub restore_cursor: Option<(usize, usize)>,
    pub restore_scroll: Option<f32>,
}

/// What the tab bar drew last frame besides the tabs themselves.
#[derive(Default)]
pub(crate) struct TabMarks {
    /// the drop marker while a tab is dragged (NAV-014)
    pub drop_marker: Option<egui::Rect>,
    /// the tabs (by index) that show a pin (NAV-016)
    pub pinned: Vec<usize>,
    /// the "Pin tab" / "Unpin tab" entry of an open tab menu
    pub menu_pin: Option<egui::Rect>,
    /// the "Open in split right" entry of an open tab menu (NAV-033)
    pub menu_split: Option<egui::Rect>,
    /// the line that marks this tab bar as the one of the focused pane, when there are several (NAV-032)
    pub focus_line: Option<egui::Rect>,
}

pub struct NoteDoc {
    /// the text with its revision (EDIT-291)
    pub text: crate::doc_text::DocText,
    pub dirty: bool,
    pub last_edit: Instant,
    /// What the file held when this buffer was loaded or last saved; a different content on
    /// disk at save time is a conflict (DATA-003).
    pub base: crate::vault::Stamp,
    /// Why the file could not be read: the note is read-only and never written (DATA-008).
    pub unreadable: Option<String>,
    /// The text the buffer held when the file stopped being readable (the person's unsaved edits too, which a conflict copy holds as well): shown read-only
    /// below the reason so that it can be copied. `text` is empty then, so that nothing writes or indexes it (#1487).
    pub kept: Option<String>,
    /// Why the last save failed; the buffer stays dirty and the tab is marked (DATA-009).
    pub save_error: Option<String>,
    /// How long the next try of the autosave waits after a failed save (PERF-025).
    pub retry: crate::scheduler::Retry,
    /// the bar for headings that skip levels: hidden for this note or not (EDIT-117)
    pub heading_bar: crate::heading_levels::Bar,
    /// how often the text was taken from disk again; the find bar's range of “In selection” ends with a reload (EDIT-137)
    pub reloads: u32,
}

impl NoteDoc {
    pub fn loaded(text: String, unreadable: Option<String>) -> NoteDoc {
        NoteDoc { base: crate::vault::Stamp::of(&text), text: text.into(), dirty: false, last_edit: crate::scheduler::now(), unreadable, kept: None, save_error: None, retry: Default::default(), heading_bar: Default::default(), reloads: 0 }
    }

    /// Is the index's entry `n` one that has no text because Shale's reading failed on exactly the text of this buffer (DATA-034, #1506)? The buffer is the person's own copy of
    /// the file then and is kept as it is: taking the entry's empty text would lose it.
    pub fn holds_failed_text(&self, n: &crate::vault::NoteIndex) -> bool {
        self.unreadable.is_none() && n.failed_on(self.base)
    }

    /// Take the text now on disk and drop what the buffer held: its unsaved edits go with it. Only for a caller that has no edits to keep, or has put them
    /// somewhere else (a conflict copy that was written); for a file that Shale changed itself it is [`NoteDoc::reload_clean`] (#1372).
    ///
    /// A note that becomes unreadable keeps what the buffer held in `kept`, shown read-only; it is dropped when the file can be read again (#1487).
    pub fn reload_dropping_edits(&mut self, text: String, unreadable: Option<String>) {
        match (&unreadable, self.unreadable.is_some()) {
            (Some(_), false) => self.kept = Some((*self.text).clone()).filter(|t| !t.is_empty()),
            (None, _) => self.kept = None,
            (Some(_), true) => {}
        }
        self.base = crate::vault::Stamp::of(&text);
        self.text = text.into();
        self.dirty = false;
        self.unreadable = unreadable;
        self.save_error = None;
        // nothing is unsaved any more: the next edit is the first one that is not saved, and no failure of the dropped edits waits (PERF-021)
        self.retry.clear();
        self.reloads += 1;
    }

    /// [`NoteDoc::reload_dropping_edits`] for a file that Shale itself changed on disk (links rewritten by a rename, a move or an import) and whose buffer nobody has
    /// put elsewhere: a buffer with unsaved edits is not replaced (false). It keeps its text and its old base, so its next save finds the file changed
    /// and writes a conflict copy that holds the edits (#1372, DATA-003, DATA-009).
    pub fn reload_clean(&mut self, text: String, unreadable: Option<String>) -> bool {
        if self.dirty {
            return false;
        }
        self.reload_dropping_edits(text, unreadable);
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum LeftPanel {
    #[default]
    Files,
    Search,
    Tags,
}

impl LeftPanel {
    /// The ribbon icon of this view of the left sidebar.
    pub fn item(self) -> crate::sidebar::Item {
        match self {
            LeftPanel::Files => crate::sidebar::Item::Files,
            LeftPanel::Search => crate::sidebar::Item::Search,
            LeftPanel::Tags => crate::sidebar::Item::Tags,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RightPanel {
    Backlinks,
    Outgoing,
    Outline,
    LocalGraph,
    /// the panel of a source (Calendar, ...): a handle to its registry entry (EXT-047, `panel_sources`)
    Source(crate::panel_sources::PanelSource),
    /// the file history of the note (HIST-002)
    History,
    /// the thread of the note: its mails, oldest first (NAV-070)
    Thread,
    /// the focus timer: presets of work and break phases (FOCUS-007)
    FocusTimer,
}

#[cfg(test)]
mod account_secrets_tests;
mod addon_links;
mod addons;
mod addons_move;
#[cfg(test)]
mod addons_move_tests;
#[cfg(test)]
mod addons_tests;
mod approve;
#[cfg(test)]
mod approve_tests;
#[cfg(test)]
mod attendees_ui_tests;
pub(crate) mod bib;
mod boards;
mod buffers;
#[cfg(test)]
mod buffers_outside_tests;
#[cfg(test)]
mod buffers_reload_tests;
#[cfg(test)]
mod buffers_tests;
#[cfg(test)]
mod busy_jobs;
#[cfg(test)]
mod calendar_action_tests;
mod calendar_addon;
#[cfg(test)]
mod calendar_addon_tests;
mod calendar_link;
#[cfg(test)]
mod calendar_link_tests;
pub(crate) mod callout_fold;
#[cfg(test)]
mod callout_ui_tests;
mod clip_dialog;
#[cfg(test)]
mod clip_dialog_tests;
mod clip_import;
#[cfg(test)]
mod clip_import_tests;
mod close_hold;
mod closed_tabs;
pub mod conflict;
#[cfg(test)]
mod conflict_ui_tests;
mod crash_note;
mod diagram_ask;
mod diagram_index;
mod diagram_save;
mod diagram_tab;
pub(crate) mod dialog_text;
#[cfg(test)]
mod dialog_text_tests;
mod dms;
mod dms_links;
#[cfg(test)]
mod dms_links_tests;
mod dms_upload;
mod docx_export;
mod drops;
#[cfg(all(test, target_os = "linux"))]
mod drops_prove_tests;
#[cfg(all(test, target_os = "linux"))]
mod drops_tests;
mod editor_menu_pick;
pub(crate) mod engine_check;
mod event_links;
mod events;
#[cfg(test)]
mod events_tests;
pub(crate) mod export_fonts;
mod formula_pick;
mod git_ask;
#[cfg(test)]
mod git_ask_tests;
mod gone_note;
mod graph_left_out;
mod group_insert;
mod group_seen;
#[cfg(test)]
mod group_seen_tests;
mod group_update;
#[cfg(test)]
mod group_update_tests;
mod heading_jump;
mod importer;
#[cfg(all(test, target_os = "linux"))]
mod importer_tests;
mod interface;
mod job_note;
mod keep_texts;
mod key_moves;
mod key_overlay;
mod move_frame;
mod move_job;
#[cfg(all(test, feature = "bench"))]
mod move_measure_tests;
mod note_entry_menu;
#[cfg(test)]
mod one_state_tests;
#[cfg(test)]
mod outside_version_tests;
mod paperless_token;
#[cfg(test)]
mod paperless_token_tests;
mod program_end;
mod rename_all_job;
mod shapes;
pub(crate) use shapes::makers_lookup;
#[cfg(test)]
mod sink_cache_tests;
mod sink_describe;
mod sink_homes;
#[cfg(test)]
mod sink_homes_tests;
mod sink_marks;
pub(crate) mod sink_note_bar;
#[cfg(test)]
mod sink_note_bar_ui_tests;
#[cfg(test)]
mod sink_plan_cache_tests;
mod sink_review;
#[cfg(test)]
mod sink_review_ui_tests;
mod sinks;
#[cfg(test)]
mod sinks_rows_tests;
mod sinks_ui;
#[cfg(test)]
mod stale_path_tests;
mod state_privacy;
#[cfg(test)]
mod state_privacy_tests;
mod tick_task;
#[cfg(test)]
mod tick_task_tests;
mod trash_job;
mod unplaced_save;
#[cfg(test)]
mod unsaved_tests;
pub(crate) use graph_left_out::graph_event;
mod book_asks;
#[cfg(test)]
mod book_asks_tests;
#[cfg(test)]
mod handover_tests;
mod held_sync;
pub(crate) mod history;
mod history_ui;
pub(crate) mod ignore_ui;
mod include_books;
#[cfg(test)]
mod include_books_tests;
mod latex_engine;
mod lfs_convert;
mod link_beside;
mod link_card;
mod link_download;
mod link_preview;
mod mail;
mod media_index;
mod migrate_caldav;
#[cfg(test)]
mod migrate_caldav_tests;
mod outside_copy;
mod paste_files;
mod path_paste;
mod property_edit;
#[cfg(test)]
mod property_edit_tests;
pub(crate) mod property_table;
mod purge;
mod purge_earlier;
mod redirect_ask;
mod redirect_ask_matrix;
#[cfg(test)]
mod redirect_ask_tests;
mod remote;
#[cfg(test)]
mod remote_tests;
mod replay_feed;
mod say;
#[cfg(test)]
mod script_check_tests;
mod script_pace;
#[cfg(test)]
mod script_pace_tests;
mod shared_edit;
#[cfg(test)]
mod shared_edit_tests;
pub(crate) mod shared_lists;
pub(crate) mod trail_ui;
mod trash_ui;
mod typst_engine;
pub(crate) use outside_copy::OUTSIDE_COPY;
mod capture;
mod chat;
mod chat_archive;
#[cfg(test)]
mod chat_archive_look_tests;
#[cfg(test)]
mod chat_archive_tests;
mod chat_archive_wait;
#[cfg(test)]
mod chat_archive_wait_tests;
#[cfg(test)]
mod chat_attachment_tests;
#[cfg(test)]
mod chat_list_keys_tests;
#[cfg(test)]
mod chat_questions_tests;
#[cfg(test)]
mod chat_tests;
mod event_people;
mod forge;
mod forge_favourite;
mod forge_palette;
#[cfg(test)]
mod forge_tests;
#[cfg(test)]
mod forge_view_tests;
mod idle;
mod link_palette;
pub(crate) mod new_note_kept;
mod open_program;
#[cfg(all(test, target_os = "linux"))]
mod open_program_tests;
mod outside_open;
pub(crate) mod palette;
mod palette_commands;
pub mod panes;
mod person_link;
#[cfg(test)]
mod person_link_tests;
mod person_note;
mod pick;
mod rescan;
mod rescan_watch;
#[cfg(test)]
mod retention_window_tests;
mod screenshot;
mod settle;
mod social;
#[cfg(test)]
mod stale_region_tests;
pub(crate) mod sync;
pub(crate) mod tab_jumps;
mod tabs;
mod template_event;
mod template_event_people;
#[cfg(test)]
mod template_event_people_tests;
mod template_event_replies;
mod template_merge;
mod template_people;
pub(crate) mod templates;
#[cfg(test)]
mod templates_catalogue_tests;
mod tex_newdoc;
mod tex_setup;
mod thesis_bar;
mod thread_ui;
#[cfg(all(test, target_os = "linux"))]
mod trash_ui_tests;
#[cfg(all(test, target_os = "linux"))]
mod tree_ui_tests;
mod usage;
mod userguide;
pub mod vault_close;
#[cfg(test)]
mod vault_close_tests;
pub mod vault_load;
#[cfg(test)]
mod vault_load_tests;

/// A file "dropped" by a `--keys` script.
#[derive(Debug)]
pub(crate) struct ScriptDrop(pub(crate) PathBuf);

impl egui::DroppedFile for ScriptDrop {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        crate::fsutil::read(&self.0).map_err(|e| e.to_string())
    }
}

pub use crate::settings::SettingsTab;
use buffers::Unsaved;
pub use rescan_watch::WatchState;

pub enum Modal {
    /// The picker window (`Space f f`, NAV-020)
    Picker(crate::picker::Picker),
    QuickSwitch {
        query: String,
        sel: usize,
    },
    /// the headings of the open note (`global.go_to_heading`, KEY-074)
    Headings {
        rel: PathBuf,
        query: String,
        sel: usize,
    },
    /// the command palette (PAL-001); its state is `ShaleApp::palette`
    Palette,
    Rename {
        rel: PathBuf,
        name: String,
        error: Option<String>,
    },
    /// a new note that waits for the vault's files (SYNC-164)
    NewNoteKept(Box<new_note_kept::KeptNote>),
    NewFolder {
        parent: PathBuf,
        name: String,
    },
    ConfirmTrash {
        rel: PathBuf,
    },
    /// a vault file whose type is not on the list that opens at once: open it with the system's program? The default is No (SEC-090).
    OpenUnlisted {
        path: PathBuf,
        question: String,
    },
    Settings {
        vault_path: String,
        tab: SettingsTab,
        /// State of the Keybindings tab (KEY-006).
        keys: Box<crate::keys_ui::KeyDialog>,
        /// The search over all settings at the top (CFG-072).
        find: Box<crate::settings::Find>,
    },
    /// the dialog of a source (calendar settings, an event, mail and feed accounts, ...): a registry entry and the state of the dialog (EXT-047, `modal_sources`)
    Source(crate::modal_sources::SourceModal),
    /// the Data usage dialog (USE-001)
    DataUsage,
    /// the deleted notes (SYNC-040); its state is `ShaleApp::history.deleted`
    History,
    /// the comparison of two versions of a note (HIST-008); its state is `ShaleApp::history.changes`
    Changes,
    /// a conflict copy next to its original (NET-015)
    Conflict(Box<conflict::View>),
    /// the vault dropdown and the dialogs under it (VAULT-030)
    Vaults(Box<crate::vault_menu::VaultModal>),
    /// the "Turn on sync" wizard (SYNC-047); its state is `ShaleApp::sync.setup.wizard`
    SyncWizard,
    Export(Box<crate::pdf::export_dialog::ExportDialog>),
    /// the "Export to Word" dialog of a note (DOCX-001)
    ExportDocx(Box<crate::docx_export::dialog::DocxDialog>),
    /// the user guide copy has edits: open it or restore the original? (DEV-050)
    UserGuide(Box<crate::userguide::Edits>),
    /// the guided setup of the LaTeX export (TEX-017); its state is `ShaleApp::tex.setup`
    TexSetup,
    /// the "New document from a template" wizard (TEX-071), the LaTeX group of "New note from template" (TPL-010)
    NewTexDocument(Box<crate::pdf::tex::newdoc::Wizard>),
    /// what a newer original of a shipped template changed in the person's copy (TPL-024)
    TemplateChanges(Box<templates::Changes>),
    /// the one-key menu of the capture templates (TPL-030)
    CaptureMenu(Box<crate::templates::capture::Menu>),
    /// the capture window: only the new text (TPL-035)
    Capture(Box<crate::templates::capture::Window>),
    Import(Box<crate::import::dialog::ImportDialog>),
    /// what an import of two or more items made (IMP-056)
    ImportSummary(Box<crate::import::summary::ImportSummary>),
    /// a pasted text names files: copy, link or paste it (EDIT-019)
    PathPaste(Box<path_paste::PathPaste>),
    /// pasted text with headings, none of them `#`: lift them? (EDIT-038)
    LiftPaste {
        text: String,
    },
    /// the first download of an add-on's link source into this vault: allow it? (EXT-441)
    LinkConsent {
        request: Box<crate::link_file::Request>,
        note: PathBuf,
        /// the vault that is asked about
        vault: PathBuf,
    },
    /// the first Paperless document that is to be saved into this vault: allow it? (DMS-043)
    PaperlessConsent {
        id: u64,
        title: String,
        note: PathBuf,
        /// the text of the link in the note that the file replaces, when the download started from a link already there (DMS-058)
        link: String,
    },
    /// an add-on proposed its first note into this vault: may it write there? Allow stores the grant of this vault, Not now holds the notes (EXT-020, EXT-033)
    AddonConsent(crate::extension::app::consent::Ask),
    /// the first move of the source folders of this vault into the addons folder: Move or Not now (ADDON-041, the question is `addons_move.question`)
    AddonsMove,
    /// a file is to be sent to Paperless: may it leave the computer, which details, or what to do about a duplicate (DMS-049, DMS-050, DMS-054)
    PaperlessUpload(Box<crate::dms::upload_ui::Ask>),
    /// an Obsidian canvas is being opened: convert it or open it read-only?
    ConvertCanvas {
        rel: PathBuf,
        new_tab: bool,
        always: bool,
        existing: Option<PathBuf>,
    },
    /// a question of the thesis bar: the key of a citation, the label of a reference, the id of a label (EDIT-131)
    Thesis(Box<crate::thesis_bar::dialogs::Dialog>),
    /// the formula builder, opened by the Formula… button of the thesis bar (EDIT-150)
    Formula(Box<crate::formula_builder::FormulaBuilder>),
}

#[derive(Clone)]
pub enum Action {
    /// show the focus timer's widget in the right sidebar (FOCUS-008, FOCUS-016)
    ShowFocusTimer,
    /// put the keyboard into the editor of the open note (after opening it)
    FocusEditor,
    /// open the "Export to PDF" dialog for a note or drawing
    Export(PathBuf),
    /// open the "Export to Word" dialog for a note (DOCX-001)
    ExportDocx(PathBuf),
    /// open the comparison of a conflict copy with its original (NET-015)
    OpenConflict(PathBuf),
    /// settle a conflict copy: its text over the original (`this`), or the original stays (NET-015)
    KeepConflict {
        copy: PathBuf,
        this: bool,
    },
    /// open the "Export to PDF" dialog for a folder as one PDF, a book; the empty path is the vault (BOOK-010)
    ExportFolder(PathBuf),
    /// show a file or folder of the vault in the system's file manager; the empty path is the vault (VAULT-050)
    RevealInFileBrowser(PathBuf),
    /// open a file of the vault with the system's program (EDIT-205)
    OpenInProgram(PathBuf),
    /// put the link of a file of the file list into the note being edited, at its cursor (EDIT-217)
    InsertLink(PathBuf),
    /// attach a file of the file list to the mail being written (MAIL-249)
    AttachToMail(PathBuf),
    Open {
        rel: PathBuf,
        new_tab: bool,
    },
    OpenLink {
        target: String,
        heading: Option<String>,
        /// the byte of the note's text where the link starts (LINK-043); none: no position, no attendee preselection
        at: Option<usize>,
        from: Option<PathBuf>,
        new_tab: bool,
    },
    /// a file of a link source was picked for download into the note (EXT-441)
    LinkDownload {
        request: Box<crate::link_file::Request>,
        note: PathBuf,
    },
    /// a Paperless document was picked into the note: link or download (DMS-039)
    PaperlessPick {
        id: u64,
        title: String,
        /// the link as the pick wrote it into the note (DMS-069)
        link: String,
        note: PathBuf,
        flip: bool,
    },
    /// send a file of the vault to Paperless (DMS-048): `details` opens the dialog first; `local` is the note and the text in it that
    /// the upload started from, which gets the Paperless link next to it
    PaperlessUpload {
        rel: PathBuf,
        details: bool,
        local: Option<(PathBuf, String)>,
    },
    /// send the file that the link under the cursor of the note, or its selection, names to Paperless (DMS-048)
    PaperlessUploadAtCursor {
        note: PathBuf,
        details: bool,
    },
    /// "Copy into the vault": copy the files that the outside links of the note `rel` name (only the
    /// link with this target, or all of them) and point the links at the copies (MEDIA-021)
    CopyOutside {
        rel: PathBuf,
        target: Option<String>,
    },
    /// "Fix link": point the red links `target` in `note` at `to` (LINK-012)
    FixLink {
        note: PathBuf,
        target: String,
        to: PathBuf,
    },
    NewNote {
        folder: PathBuf,
    },
    NewDrawing {
        folder: PathBuf,
        embed_into: Option<PathBuf>,
    },
    /// the LaTeX starters' wizard in this folder (TEX-071, the LaTeX group of "New note from template", TPL-010)
    NewTexDocument {
        folder: PathBuf,
    },
    /// "New note from template ▸ …": a note from the template with this id, in this folder (TPL-008)
    NewFromTemplate {
        folder: PathBuf,
        id: String,
    },
    /// "Insert template ▸ …": the template with this id into the note, at the cursor (TPL-012)
    InsertTemplate {
        note: PathBuf,
        id: String,
    },
    /// "Update from event" on a note with an `event:`: ask what the event changed (TPL-086)
    UpdateFromEvent {
        note: PathBuf,
    },
    /// ✎ in the menus: open the template for editing; a shipped one is copied into the vault first (TPL-022)
    EditTemplate {
        id: String,
    },
    /// "Restore original": the person's copy of a shipped template goes to the trash (TPL-023)
    RestoreTemplate {
        id: String,
    },
    /// a copy of a shipped template next to its newer original (TPL-024)
    CompareTemplate {
        rel: PathBuf,
    },
    /// "Keep my copy": the copy now counts as made from the newer original (TPL-024)
    KeepTemplateCopy {
        rel: PathBuf,
        hash: String,
    },
    /// the hint of the template menu: open the page of this add-on, where its sink is switched on (TPL-065, EXT-235)
    SetUpTemplateAddon(String),
    /// a click on a link of an add-on at one of the host's places (EXT-241): opens the add-on's page, or Settings → Add-ons for "and N more"
    AddonLink(crate::link_row::Click),
    /// the × of that hint: hide it on this computer (TPL-026)
    DismissTemplateHint {
        id: String,
    },
    /// Tick or untick the task whose mark is at the byte `offset` of the note as it is open, or with `listed` as the vault has it: the task list
    /// is made from the vault, and an open note may have changes that are not in it yet (TASK-012).
    ToggleTask {
        rel: PathBuf,
        offset: usize,
        listed: bool,
    },
    /// Write a block ID at the end of a line of the note a link names (LINK-009, #756).
    AddBlockId {
        from: PathBuf,
        note: String,
        line: usize,
        text: String,
        id: String,
    },
    /// Write a fold mark of a callout into the note (EDIT-159).
    FoldCallout {
        rel: PathBuf,
        offset: usize,
        to: crate::callout::Fold,
    },
    /// "Add person" at an attendee list (EDIT-470): the note goes to its editor, and the list of people opens.
    AddAttendee {
        rel: PathBuf,
        offset: usize,
    },
    /// A property of the card was edited: write it into the note (EDIT-180).
    SetProperty {
        rel: PathBuf,
        key: String,
        value: crate::properties::Value,
    },
    /// an answer to a value that waits, or its undo (#1499)
    Waiting(Box<crate::unlinked::approve::Act>),
    /// Confirm or Reject on the possible matches of the Zammad contact `rel` (ZAM-064): write the person's decision into it.
    MatchContact {
        rel: PathBuf,
        decision: crate::contacts::matching::Decision,
    },
    /// A property of the edited card was deleted: take it out of the note (EDIT-182).
    RemoveProperty {
        rel: PathBuf,
        key: String,
    },
    /// A property was added in the edited card: write it into the note without a value, and declare its type (EDIT-182).
    AddProperty {
        rel: PathBuf,
        key: String,
        ty: crate::properties::PropType,
    },
    /// A type was chosen for a property name in the edited card: declare it in the vault's settings (EDIT-183) and convert
    /// the value of the note where that is safe (EDIT-182).
    DeclareType {
        rel: PathBuf,
        key: String,
        ty: crate::properties::PropType,
    },
    /// A heading of the Outline: scroll to it in the tab's mode (LINK-015). A click on an entry of the outline, which shows what
    /// settled up to 0.5 s ago, says the `entry` it clicked: the heading is found again in the note as it is, by its level and title,
    /// and `line` is not used (PERF-063).
    GotoHeading {
        rel: PathBuf,
        line: usize,
        entry: Option<crate::outline_follow::Entry>,
    },
    GotoLine {
        rel: PathBuf,
        line: usize,
    },
    /// A formula SVG that a search found (NAV-075): the formula builder opens on the file (EDIT-149).
    OpenFormula {
        rel: PathBuf,
    },
    /// open a note with the cursor at `col` (byte offset) of `line`, keyboard in the editor
    GotoMatch {
        rel: PathBuf,
        line: usize,
        col: usize,
    },
    ShowView(View),
    ShowViewInNewTab(View),
    /// the Vault tab of Settings, where the bibliography file is chosen (EDIT-124)
    OpenVaultSettings,
    /// Settings on the Graph tab, from the three dots of a graph (LINK-053)
    OpenGraphSettings,
    /// "Show in graph" of the sidebar search: this term, with its kind, goes to a graph view (NAV-082)
    ShowInGraph(crate::graph::search::Term),
    /// an open action of a source (a day of the calendar, a mail, a post, a room, ...): a registry entry and what it needs (EXT-047, `open_sources`)
    OpenSource(crate::open_sources::OpenRequest),
    CloseTab(usize),
    /// open tab `tab` of pane `pane` in a new pane to its right (NAV-033)
    SplitTabRight {
        pane: usize,
        tab: usize,
    },
    Rename(PathBuf),
    /// the versions of a note or drawing (SYNC-045)
    History(PathBuf),
    Trash(PathBuf),
    /// put the item moved to the trash last (in this session) back where it was (VAULT-020)
    RestoreTrashed,
    /// open the Trash tab (VAULT-056)
    OpenTrash,
    NewFolder(PathBuf),
    OpenVault(PathBuf),
    /// close the vault in this folder: forget it, and remove the Shale files `remove` names (VAULT-035, VAULT-036)
    CloseVault {
        path: PathBuf,
        remove: vault_close::Remove,
    },
    /// show the list of the vaults (the quick switcher's "Switch vault", VAULT-044)
    OpenVaultMenu,
    /// Look at the vault folder again (e.g. after a file was copied in).
    Rescan,
    /// show a message (the app's toast)
    Toast(String),
    /// ask for a contact group to insert into the open note (EDIT-484)
    InsertGroup,
    /// open a web or mail address (checked, see `opener`)
    OpenUrl(String),
    /// a click on an address that an add-on knows (a chip, FRG-206): open the thing it names in the window of the add-on; the browser when it is not known any more
    OpenChip(String),
    /// make a contact note in the people folder (from `[[p Name`)
    CreatePerson(String),
    /// the list of `[[` made the link `[[name]]` in `from` (the cursor is after it, at char `cursor`) and the note it names is to be made (EDIT-001)
    CreateLinkedNote {
        name: String,
        from: PathBuf,
        cursor: usize,
    },
    /// move a file or folder into a folder (drag and drop in the file list)
    Move {
        from: PathBuf,
        into: PathBuf,
    },
    /// make an editable drawing from an Obsidian canvas and open it
    ConvertCanvas {
        rel: PathBuf,
        new_tab: bool,
    },
    /// the pasted text has no `#` heading: ask whether to lift its headings (EDIT-038)
    AskLiftHeadings(String),
    /// the button of the bar for headings that skip levels: move all headings of the note up (EDIT-116)
    ShiftHeadings(PathBuf),
    /// paste this text into the open note's editor (the answer to the question above)
    PasteText(String),
}

#[derive(Default)]
pub struct TasksFilter {
    pub show_done: bool,
    pub query: String,
    pub only_due: bool,
    /// the heights of the rows of the list, which draws only those in view (PERF-001)
    pub rows: crate::virtual_list::RowHeights,
}

/// What the Export button asked the person about before replacing a file: the note or folder, the file, and what it held when asked (DATA-016).
pub(crate) type ExportReplace = (PathBuf, PathBuf, Option<String>);

/// What a rename or move did to the links, and the notes that could not be updated.
pub(crate) type MovedLinks = (crate::vault::LinkUpdate, Vec<(PathBuf, String)>);

pub struct ShaleApp {
    pub cfg: Config,
    pub persist_config: bool,
    /// A `--keys` script run that keeps its settings file though it keeps nothing else (DEV-101).
    pub(crate) config_kept: bool,
    /// The open vault's own settings and session state (`<vault>/.shale/`, ADR-0005).
    pub vdata: crate::vault_state::VaultData,
    /// Git sync of the open vault (ADR-0008).
    pub sync: sync::SyncState,
    /// The file history of the open vault: snapshots and restore (ADR-0028).
    pub history: history::HistoryState,
    /// the thread overview (NAV-070)
    pub thread: thread_ui::ThreadState,
    /// The index of the open vault, with a count of its changes (VAULT-072).
    pub vault: Watched<Option<Vault>>,
    /// the vault being read on a worker thread, behind the start screen's spinner (NET-019)
    pub vault_load: vault_load::VaultLoad,
    /// the lock the window holds on the open vault, shared (CLI-013): a sync from the command line waits for it
    pub vault_lock: Option<crate::vault_lock::VaultLock>,
    /// whether Shale starts at login, read from the system when the setting is first drawn (CFG-090)
    pub autostart: Option<bool>,
    /// which known vaults have their folder (VAULT-038), looked up off the UI thread
    pub presence: crate::vault_menu::Presence,
    /// answers the asks for a path (PICK-001): the system's dialog first, Shale's own picker as the fallback
    pub pick: crate::file_picker::Host,
    /// the forms of the importers on their add-ons' pages (EXT-243)
    pub importers: importer::Forms,
    /// what the folder that Open…, Create… or Locate… chooses is for, while its picker is open (VAULT-033)
    pub vault_pick: Option<crate::vault_menu::Purpose>,
    /// the open tabs, the active one and what the tab bar drew last frame
    pub tabbar: tabs::TabBar,
    /// the panes of the middle area; `tabbar` is the tab bar of the focused one (NAV-032)
    pub panes: panes::Panes,
    pub notes: HashMap<PathBuf, NoteDoc>,
    /// The undo history of every note that vim-lite edited, by vault path (EDIT-021).
    pub undo: crate::undo::Histories,
    pub drawings: HashMap<PathBuf, DrawingDoc>,
    /// What the tabs of bases remember: the view each shows (QUERY-045)
    pub base_tabs: HashMap<PathBuf, crate::bases::tab::BaseTab>,
    /// What the tabs of text files remember: the line to scroll to (EDIT-202, LINK-026)
    pub text_tabs: HashMap<PathBuf, crate::text_view::ui::TextTab>,
    /// The diagram tabs: their sessions with the add-ons' helpers, the pages read, the view and the layers shown (EXT-378)
    pub diagram_tabs: diagram_tab::DiagramTabs,
    /// The index of the diagrams of the add-ons' file formats for the links, the graph and the search (EXT-363)
    pub diagram_index: diagram_index::DiagramIndexer,
    /// The icons of the ribbon and the right sidebar, and a drag of one of them (LAY-001).
    pub side: crate::sidebar_ui::SideState,
    /// the file list: the open folders and the row the keyboard is on
    pub tree: FileTree,
    /// the search box of the left sidebar and the selected result
    pub search: SearchBox,
    /// the thread that searches for the picker and the sidebar (QUERY-014)
    pub search_worker: crate::search_all::SearchWorker,
    /// the vocabulary of the vault for the lists of the front matter in the editor (EDIT-310)
    pub front_hub: crate::front_assist::Hub,
    /// the query blocks of the notes on show and their searches (QUERY-034)
    pub query_blocks: crate::query_block::store::Store,
    /// the Kanban boards view: the open board, the selected card and the peek (BOARD-007)
    pub boards: crate::board::Boards,
    /// The keyboard view of the Keymap tab (KEY-058).
    pub keymap_view: crate::keymap_view::State,
    /// The layout the keymap view starts with (KEY-066): `new`, the real start, reads it from the machine, `build` gives US.
    pub default_layout: crate::keymap_view::Layout,
    /// Follows the layout the user switches to while the program runs (KEY-071): none in `build`, which reads no machine.
    pub layout_follow: Option<crate::keymap_view::Follower>,
    /// The mode and sort of the Unlinked notes tab and its list (NAV-072).
    pub unlinked: crate::unlinked::Unlinked,
    pub tasks: TasksFilter,
    /// the graph of the whole vault and the local one in the side panel
    pub graphs: Graphs,
    pub calendar: crate::calendar::store::CalendarStore,
    /// The mail view (ADR-0007 phase 1b).
    pub mail: crate::mail::ui::MailView,
    /// the counts of the status bar, kept for a note and a vault that did not change (EDIT-107)
    pub status: crate::editor_cache::StatusCache,
    /// backlinks, unlinked mentions and tasks of the vault, kept while it does not change (PERF-001)
    pub vault_cache: crate::vault_cache::VaultCache,
    /// the moves Shale made while a capture is on its way, which the capture window follows (TPL-098, #1405)
    pub capture_follow: crate::templates::capture::Follow,
    /// the question before a file that several notes link to is changed (VAULT-063 to VAULT-066)
    pub shared_edit: shared_edit::SharedEdit,
    /// the calendar views, the jobs of their popups and the default calendar for new events
    pub cal: crate::calendar::ui::CalendarUi,
    /// the feed view (Mastodon / Bluesky)
    pub social: crate::social::state::SocialState,
    /// The add-ons: which are installed or ship, which are on, the hosts that were started (EXT-086).
    pub addons_app: crate::extension::app::AddonsApp,
    /// Tests: this window shows what is told for the process as a whole ([`ShaleApp::takes_process_notices`]).
    #[cfg(test)]
    pub process_notices: bool,
    /// what is drawn for the add-ons: filters, the form of an action, the panels, the requests that wait (EXT-017, EXT-090)
    pub addon_ui: crate::addon_ui::AddonUi,
    /// The downloads picked in the list of a link source (EXT-441).
    pub(crate) link_downloads: link_download::LinkDownloads,
    /// The Paperless settings of the vault being typed (DMS-025).
    pub dms: crate::dms::form::DmsState,
    /// the chat view (Matrix, read-only)
    pub chat: crate::chat::state::ChatState,
    /// the forge views (GitHub, Gitea, Forgejo, GitLab; the forge add-on, FRG-130)
    pub forge: crate::forge::state::ForgeState,
    /// The lists the add-ons offer and their views (EXT-570).
    pub(crate) shared_lists: shared_lists::SharedLists,
    /// for background jobs to wake the window up when they finish
    pub(crate) ctx: Option<egui::Context>,
    /// drag and drop: where things can be dropped, what is dragged over the window, drops being read
    pub(crate) drag: drops::DragState,
    /// the tag words learned from the vault, and the job that learns them (see tagwords)
    pub tag_learner: crate::import::tagwords::TagLearner,
    /// the automatic colours of the people, their count and the snapshot every view asks (PPL-007, PPL-008)
    pub person_colours: crate::people::colour::State,
    /// the names and the list of the quick switcher, kept from one frame of the dialog to the next (PERF-041)
    pub quick_switch: crate::quick_switch::State,
    /// the command palette: its commands, recent list and box (PAL-001)
    pub palette: crate::palette::Palette,
    /// the table from the name of a source of commands to its handler (PAL-006)
    pub palette_handlers: HashMap<String, palette::PaletteHandler>,
    /// the `.bib` files that notes ask for, read in the background (EDIT-123)
    pub bib: crate::bibliography::Bibliographies,
    /// the fonts of the vault and the system, looked up in the background for the exports (JOB-040)
    pub font_scan: crate::fonts::scan::FontScan,
    /// the thesis document of the open note (#646)
    pub(crate) thesis: bib::ThesisState,
    pub scenes: SceneCache,
    /// the one media player state (MEDIA-007); the players in the views draw from it
    pub media: crate::media::MediaPlayer,
    /// the Data usage dialog's numbers, the cache jobs and the daily cleanup (USE)
    pub usage: crate::data_usage::DataUsage,
    /// the files of a note's outside links being copied into the vault (MEDIA-021)
    pub(crate) outside_copy: Option<outside_copy::OutsideCopy>,
    /// the read of the vault's media into the hash index (IMP-100)
    pub(crate) media_index: media_index::MediaIndex,
    /// the import of the web clipper's spool (CLIP-009, CLIP-067)
    pub(crate) clip_import: clip_import::ClipImport,
    /// outside files a click is opening, in background jobs (MEDIA-017, MEDIA-024)
    pub(crate) outside_opens: Vec<outside_open::Opening>,
    /// what runs in the background: the registry behind the busy states and the corner indicator (JOB-003)
    pub busy: crate::busy::Busy,
    /// the check of the vault's names for other systems (VAULT-028)
    pub vault_check: crate::vault_check::VaultCheck,
    /// the field of the addons folder on the Settings → Vault page (ADDON-008)
    pub addons_field: crate::addons::setting::FolderField,
    /// the one-time move of the source folders into the addons folder (ADDON-020)
    pub addons_move: addons_move::MoveState,
    /// A rename or move that runs off the window's thread (VAULT-072).
    pub(crate) move_job: move_job::MoveJob,
    /// Settings → Add-ons → Publishing: the publish of the vault as a site and its page (SITE-065).
    pub publishing: crate::site_export::job::PublishState,
    /// The push marks of the file list: worked out for the first sink of an add-on that is on for this vault (EXT-138).
    pub sink_marks: sink_marks::SinkMarks,
    /// the LaTeX page of the settings: the TeX found, the managed TeX Live and its jobs (TEX-001)
    pub tex: crate::pdf::tex::settings_ui::TexState,
    /// the check for new releases, their download and install (UPD)
    pub update: crate::update::UpdateState,
    /// The release notes tab and the versions that ran on this computer (UPD-031 to UPD-039)
    pub release_notes: crate::release_notes::ReleaseNotes,
    /// the focus timer: the timer that runs and its break overlay (FOCUS)
    pub focus: crate::focus_timer::FocusTimer,
    /// the notification center: the bus, the recent list, the banners (NOTIF)
    pub notify: crate::notify::Notifier,
    /// Where pandoc is, for Settings → Import (IMP-036).
    pub word: crate::settings::import::WordProbe,
    /// where the user guide comes from and where its copy goes (DEV-020)
    pub guide: crate::userguide::Places,
    /// F1 was pressed under a dialog (KEY-038): the dialog was asked to close, and the guide opens
    /// once it has; the frames left to wait for that (0: nothing is waiting)
    pub(crate) guide_after_dialog: u8,
    /// paths that a second start of Shale hands over (DATA-015); none in tests and screenshots
    pub handover: Option<crate::instance::Handover>,
    /// the commands of the command line that this window runs (CLI-035)
    pub(crate) remote: remote::RemoteState,
    /// a close or switch of the vault that waits for the running sync (VAULT-036, VAULT-037)
    pub(crate) pending_leave: Option<vault_close::PendingLeave>,
    pub modal: Option<Modal>,
    /// where Copy as image of the formula menu puts its picture (EDIT-151): the system clipboard; a recorder in tests
    pub(crate) formula_clipboard: Box<dyn crate::formula_menu::Clipboard>,
    /// The key registry with the user's changes (KEY-001…009).
    pub keymap: crate::keys::Keymap,
    pub actions: Vec<Action>,
    pub(crate) toasts: crate::messages::Toasts,
    /// What this session moved to the trash, newest last: where it is in `.trash/` (VAULT-020).
    pub trashed: Vec<PathBuf>,
    /// The Trash tab and the automatic emptying of the trash (VAULT-056, VAULT-058).
    pub trash_view: crate::trash::View,
    trash_auto: trash_ui::Auto,
    rescan: rescan::RescanState,
    sweep_retry: crate::device_local::SweepRetry,
    /// The due times of the frame and those that are past and wait for their next try (PERF-020, PERF-027)
    wakes: crate::scheduler::Scheduler,
    /// When the session state was last looked at for a change to write, and what the file was
    /// then (NAV-041).
    /// When the session state was looked at, what was written then, and whether it may have moved since: the window
    /// wakes to look again only then (PERF-021).
    pub(crate) state_tick: (Instant, Option<crate::vault_state::VaultState>, bool),
    /// How long a save at an exit or a leave waits for the vault's tree lock (30 seconds; a test makes it short).
    pub(crate) tree_wait: Duration,
    /// The end of the program, by a close or by the system (DATA-038).
    pub(crate) program_end: program_end::ProgramEnd,
    /// What the window remembers of the texts that are kept in no place and of the question a close asks about them (DATA-037).
    pub(crate) close_hold: close_hold::CloseHold,
    /// The export that the person was told would replace a file, and pressed Export again for: the note or folder and the file (DATA-016, #1387).
    /// (the file's size and time when the person was asked: the question is void when the file changed since).
    pub(crate) export_replace: Option<ExportReplace>,
    pub welcome_path: String,
    /// screenshot mode: where the picture goes and whether it was saved
    shot: screenshot::ScreenshotRun,
    /// the title the window has been given (VAULT-031)
    title_applied: String,
    /// the frames drawn so far (paces screenshots and scripted input)
    frames: u32,
    /// the last failure to save the global settings (shown once)
    cfg_error: Option<String>,
    /// The keyring entries of accounts that were removed and go when the settings file holds the settings without them (CFG-096, #1547). Not a global list: one window's save never
    /// settles another's notes (tests run many windows in one process).
    pub(crate) leaving: crate::secrets::leaving::Leaving,
    /// The settings file in its tab (CFG-011)
    pub sf: crate::settings_file::SettingsFile,
    /// The fonts of the areas of the window and the installed fonts (CFG-030).
    pub fonts: crate::fonts::FontState,
    /// The themes there are and the one in use (CFG-062).
    pub themes: crate::themes::ThemeState,
    /// the scripted input of tests of the real window (BUILD-007)
    script: crate::script::ScriptRun,
    /// the event log of this run, the recent actions and the `--dev` run (DEV-132, DEV-155, DEV-150)
    pub(crate) events: events::EventState,
    /// the keys shown at the bottom right of the window, off unless `--overlay keys` asked for them (KEY-082)
    pub(crate) key_overlay: crate::key_overlay::KeyOverlay,
    /// where unsaved text is rescued to, and the rescues not dismissed yet (DATA-011)
    pub recovery: crate::recovery::RecoveryState,
    /// the report of a crash whose window could not be shown, until the person dismisses the notice (CRASH-006)
    pub(crate) crash_notice: Option<PathBuf>,
    /// the last run did not end properly and no crash report explains it: the notice stays until the person closes it (CRASH-009)
    pub(crate) unclean_notice: bool,
    /// the jobs in the background that failed because of an error in Shale, and the notices of those that do not say it themselves (CRASH-012)
    pub(crate) job_notes: job_note::JobNotes,
    /// The preview of the link under vim's cursor and the web pages it read (EDIT-033).
    pub link_preview: crate::link_preview::LinkPreview,
    /// the shape panel and picker of the drawing editor (SHAPE-018)
    pub(crate) shape_panel: crate::draw_editor::ShapePanel,
}

/// How often the session state is looked at (NAV-041).
const STATE_EVERY: Duration = Duration::from_secs(5);

/// How often a LaTeX export fetches its diagrams before it gives up on a file that keeps changing (EXT-393).
const MAX_DIAGRAM_ROUNDS: u8 = 3;

/// How long an edited note rests before the autosave writes it.
fn autosave_wait() -> Duration {
    #[cfg(test)]
    if crate::ui_test_support::timers_extended() {
        return Duration::from_secs(3600);
    }
    Duration::from_millis(800)
}

/// The script of `--keys`, or an empty one, with the folder of its servers.
fn script_run(keys: Option<&str>, screenshot: bool) -> crate::script::ScriptRun {
    let mut script = crate::script::ScriptRun::new(keys.map(|k| crate::script::parse(k).unwrap_or_default().into()).unwrap_or_default(), keys.unwrap_or_default());
    script.server.dir = crate::script_live::server_dir(screenshot, keys.is_some());
    script
}

/// When an open drawing is due: as a note, but while a gesture that changes the scene is going on only the rest rule counts, so that the limit never saves
/// a half-made shape, a conflict never replaces the drawing under the pointer and the question of a shared drawing (VAULT-063) does not come up under it.
/// The one place for `autosave` and `autosave_due`: a due time in the past that `autosave` does not act on would make the window ask for frames in a loop.
fn drawing_due(d: &crate::drawing::DrawingDoc, wait: Duration, limit: Duration) -> Instant {
    if d.gesture_running() {
        d.retry.due_rest(d.last_edit, wait)
    } else {
        d.retry.due(d.last_edit, wait, limit)
    }
}

/// The longest an edit waits for the autosave: this long after the first edit that is not saved the buffer is written, however steadily
/// the person types (DATA-001, PERF-021). No setting.
pub(crate) fn autosave_limit() -> Duration {
    #[cfg(test)]
    if crate::ui_test_support::timers_extended() {
        return Duration::from_secs(3600);
    }
    Duration::from_secs(5)
}

/// Where `p` is after `rel` (a file, or with `is_dir` a folder) has become `to`; None when the move did not take it.
fn moved_path(rel: &Path, to: &Path, is_dir: bool, p: &Path) -> Option<PathBuf> {
    if p == rel {
        Some(to.to_path_buf())
    } else if is_dir {
        p.strip_prefix(rel).ok().map(|rest| to.join(rest))
    } else {
        None
    }
}

/// A pinned Chat tab pins the chat, not one room: a step from one Chat view to another stays inside
/// it, for opening a room and for Back and Forward (CHAT-109, NAV-062).
fn chat_in_chat(from: &View, to: &View) -> bool {
    from.is_chat() && to.is_chat()
}

/// The places the data usage dialog lists: the user's folders, or temporary ones for tests and screenshots.
fn data_places(persist: bool, tag: &str, n: u64, social_dir: &Path, mail_root: &Path, calendar_dir: &Path, recovery_root: &Path) -> crate::data_usage::Places {
    if persist {
        crate::data_usage::Places {
            pictures: social_dir.to_path_buf(),
            web_pictures: crate::userdirs::cache_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("web-pictures"),
            post_index: Some(crate::social::post_index::default_path()),
            mail_root: mail_root.to_path_buf(),
            debug_log: crate::config::input_log_path(),
            calendars: calendar_dir.to_path_buf(),
            calendar_trash: crate::calendar::store::default_trash_dir(),
            recovery: recovery_root.to_path_buf(),
            post_draft: crate::social::draft_keep::default_dir().unwrap_or_else(|| crate::userdirs::no_home_dir().join("shale").join("post-draft")),
            history: crate::git::history::default_root(),
            cleanup_file: crate::data_usage::cleanup::default_path(),
            typst_packages: crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("typst-packages"),
            crashes: crate::crash_report::default_dir(),
            mermaid: crate::mermaid::fonts::cache_home(),
            vault: None,
            addons: vec![],
            linked: Default::default(),
            matrix_root: crate::extension::chat::accounts_root(),
            chat_held: crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join(crate::chat::undelivered::FILE_NAME),
            addon_host: crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("addon-host"),
        }
    } else {
        let mut places = crate::data_usage::Places {
            pictures: social_dir.to_path_buf(),
            post_index: None,
            mail_root: mail_root.to_path_buf(),
            calendars: calendar_dir.to_path_buf(),
            calendar_trash: calendar_dir.join(".calendar-trash"),
            recovery: recovery_root.to_path_buf(),
            ..crate::data_usage::Places::in_folder(&crate::userdirs::temp_dir().join(format!("shale-usage-{tag}-{n}")))
        };
        // screenshots name a data folder to show (SHALE_FAKE_DATA_DIR); nothing is written there
        if let Some(d) = std::env::var_os("SHALE_FAKE_DATA_DIR") {
            places.history = PathBuf::from(d).join("shale").join("history");
        }
        places
    }
}

impl ShaleApp {
    /// What the window says over its views: the toasts, and the notices that stay until the person closes them.
    fn paint_notices(&mut self, ui: &mut Ui) {
        self.sandbox_notice_toast();
        // no message is drawn over the open list of the bell; its time runs on (NOTIF-186)
        let followed = if self.notify.popup_open { None } else { self.paint_toasts(ui) };
        if let Some(followed) = followed {
            let new_tab = ui.input(|i| i.modifiers.command);
            self.follow_message(followed, new_tab);
        }
        self.paint_recovery_notice(ui);
        self.paint_crash_notice(ui);
        self.paint_unclean_notice(ui);
        self.paint_job_notices(ui);
        self.paint_gone_notice(ui);
        self.paint_kept_post_notice(ui.ctx());
        self.paint_update_notice(ui);
    }

    /// The frame's work of the feeds of the window: the social feeds, the chat, the forge views and the link cards.
    fn feed_ticks(&mut self, ctx: &egui::Context) {
        self.social_tick(ctx);
        self.chat_tick(ctx);
        self.forge_tick(ctx);
        self.shared_lists_tick(ctx);
        self.link_card_tick(ctx);
    }

    /// "Split right" of a tab of `pane`: the pane takes the focus and the tab opens in a split to its right.
    fn split_tab_right(&mut self, pane: usize, tab: usize) {
        self.focus_pane(pane);
        self.open_tab_in_split_right(tab);
    }
}

/// The calendars of the window; one that is kept has a trash for what is deleted.
fn calendar_store(sources: Vec<crate::calendar::store::CalendarSource>, local_dir: PathBuf, persist: bool) -> crate::calendar::store::CalendarStore {
    let mut store = crate::calendar::store::CalendarStore::new(sources, local_dir);
    if persist {
        store.trash_dir = crate::calendar::store::default_trash_dir();
    }
    store
}

/// Screenshots only: SHALE_FAKE_NOW=2026-11-15T10:00:00 freezes the clock and the build stamp.
fn freeze_clock_for_screenshot(screenshot: bool) {
    if !screenshot {
        return;
    }
    if let Ok(v) = std::env::var("SHALE_FAKE_NOW") {
        match crate::time::parse_fake_now(&v) {
            Some(secs) => crate::time::freeze(secs),
            None => eprintln!("SHALE_FAKE_NOW={v}: not a date-time like 2026-11-15T10:00:00, the real clock is used"),
        }
    }
}

impl ShaleApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: Options, handover: Option<crate::instance::Handover>) -> Self {
        theme::use_palette(&cc.egui_ctx, theme::Palette::shale());
        if opts.screenshot.is_some() {
            // no fades, no scroll easing and a steady text cursor: a picture shows the end state,
            // whatever the speed of the machine (DEV-007: two runs give the same bytes)
            cc.egui_ctx.all_styles_mut(|s| {
                s.animation_time = 0.0;
                s.scroll_animation = egui::style::ScrollAnimation::none();
                s.visuals.text_cursor.blink = false;
            });
        }
        #[cfg(target_os = "linux")]
        {
            // drops from other programs on Wayland (a second listener; see wl_drop)
            crate::import::wl_drop::set_context(&cc.egui_ctx);
            crate::import::wl_drop::attach(cc);
        }
        let persist = opts.screenshot.is_none();
        let scripted = opts.keys.is_some();
        // long code blocks are highlighted on a worker and the window repaints when one is done (EDIT-121); a screenshot shows the end state at once
        let ctx = cc.egui_ctx.clone();
        crate::syntax::set_repaint(move || ctx.request_repaint());
        if !persist {
            crate::syntax::set_all_sync();
        }
        // the window reads the vault on a worker thread (NET-019); the start screen shows it
        // (a screenshot run has no one to wait for the load: it reads the vault here)
        crate::sinks::new_note::register();
        crate::addon_templates::register();
        // the zones and the clock of this computer for the iCalendar module, before any event is read or made (EXT-190)
        crate::calendar::ics::register_zones();
        let mut app = Self::build_with(opts, persist, persist.then_some(&cc.egui_ctx));
        // the one place the machine is read for the keyboard layout (KEY-066): `build`, which the tests use, has US
        app.default_layout = crate::keymap_view::default_layout();
        // the calendars of an add-on are loaded and written through the extension host (EXT-195)
        app.install_calendar_link();
        // the CalDAV calendars of an older Shale move to the add-on, once (EXT-196)
        app.migrate_caldav();
        // the Matrix add-on is switched on for a profile that had Matrix accounts, once (#1359)
        app.migrate_matrix();
        // a screenshot run keeps the layout it starts with, so the pictures do not depend on what the keyboard is set to
        app.layout_follow = persist.then(|| crate::keymap_view::Follower::new(app.default_layout));
        if scripted {
            // icon buttons tell the script their tooltips (BUILD-007), kept in this window's context
            crate::script::collect_hints(&cc.egui_ctx);
        }
        if let Some(h) = &handover {
            h.attach(&cc.egui_ctx);
        }
        let ctx = cc.egui_ctx.clone();
        crate::jobs::wake_window_with(move || ctx.request_repaint());
        app.handover = handover;
        app
    }

    /// What later starts of Shale handed over (DATA-015): come forward, open a folder as the vault
    /// or a file of the open vault in a tab.
    pub(crate) fn take_handover(&mut self, ctx: &egui::Context) {
        // the command line asks which vault is open (CLI-004, CLI-016)
        if let Some(h) = &self.handover {
            h.set_vault(self.vault.as_ref().map(|v| v.root.as_path()));
        }
        // the native host stored a clip: the next frame looks at the spool (CLIP-067)
        if self.handover.as_ref().is_some_and(|h| h.take_clips()) {
            self.clip_import.look_now();
            ctx.request_repaint();
        }
        let Some(batches) = self.handover.as_ref().map(|h| h.take()) else { return };
        for paths in batches {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            for p in paths {
                self.open_handed_over(&p);
            }
        }
    }

    fn open_handed_over(&mut self, path: &Path) {
        if path.is_dir() {
            let same = self.vault.as_ref().is_some_and(|v| std::fs::canonicalize(&v.root).ok() == std::fs::canonicalize(path).ok());
            if !same {
                self.open_vault_in_background(path, vault_load::After::Nothing);
            }
            return;
        }
        let rel = self.vault.as_ref().and_then(|v| {
            let root = std::fs::canonicalize(&v.root).ok()?;
            std::fs::canonicalize(path).ok()?.strip_prefix(root).ok().map(Path::to_path_buf)
        });
        match rel {
            Some(rel) => self.open(&rel, true),
            None => self.toast(format!("“{}” is not in the open vault", path.display())),
        }
    }

    /// `--record-limit`: how many seconds a recording may last before the run fails (DEV-144).
    pub fn set_record_limit(&mut self, seconds: u32) {
        self.shot.set_limit_seconds(seconds);
    }

    /// `--size` with `--record`: the size in pixels every frame of the clip must have (DEV-019).
    pub fn set_record_size(&mut self, size: [usize; 2]) {
        self.shot.size = Some(size);
    }

    /// Testing aid (`--result`): where the report of the scripted run is written (DEV-083).
    pub fn set_script_result(&mut self, path: Option<PathBuf>) {
        self.shot.result = path;
    }

    /// What only a real start (`persist`) does: the git state of the vault, the language files a person dropped into the
    /// config folder (LANG-003), and the notices about the last run (CRASH-006, CRASH-009); a test or a screenshot run has none.
    fn start_persistent(&mut self, persist: bool) {
        if !persist {
            return;
        }
        self.refresh_git();
        // the post that is being written is kept by the one Shale that holds the lock of the single instance (SOC-085)
        if let Some(dir) = crate::social::draft_keep::default_dir().filter(|_| crate::social::draft_keep::should_keep(persist, crate::instance::is_owner())) {
            self.social.start_keeping(dir);
        }
        if let Some(dir) = crate::userdirs::config_dir() {
            crate::i18n::load_drop_ins(&dir.join("shale").join("i18n"));
        }
        self.crash_notice = crate::crash_report::unseen(&crate::crash_report::default_dir()).pop();
        self.unclean_notice = crate::instance::is_owner() && crate::run_mark::notice(&crate::run_mark::dir()).is_some();
    }

    /// The language and the theme of the window follow the settings, also ones changed in the settings file (LANG-010).
    fn sync_look(&mut self, ctx: &egui::Context) {
        crate::i18n::select(&self.cfg.interface.language);
        self.themes.sync(ctx, &self.cfg.theme);
    }

    /// Set up the app without a window. `persist` = read/write the user's config file.
    #[cfg(any(test, feature = "bench"))]
    pub fn build(opts: Options, persist: bool) -> Self {
        crate::sinks::new_note::register();
        crate::addon_templates::register();
        // the zones and the clock of this computer for the iCalendar module, before any event is read or made (EXT-190)
        crate::calendar::ics::register_zones();
        let app = Self::build_with(opts, persist, None);
        #[cfg(test)]
        let app = app.with_silent_machine();
        app
    }

    /// Tests: [`build_with`](Self::build_with) with a window's context (the vault is read in the background), and a
    /// window that touches nothing of the machine. A test builds no window another way.
    #[cfg(test)]
    pub(crate) fn build_test_window(opts: Options, persist: bool, window: &egui::Context) -> Self {
        crate::sinks::new_note::register();
        crate::addon_templates::register();
        // the zones and the clock of this computer for the iCalendar module, before any event is read or made (EXT-190)
        crate::calendar::ics::register_zones();
        Self::build_with(opts, persist, Some(window)).with_silent_machine()
    }

    /// Tests: a window that touches nothing of the machine it runs on: no system file dialog, no system
    /// notifications and no sound, and no look at the clip spool of the person's data folder.
    #[cfg(test)]
    fn with_silent_machine(mut self) -> Self {
        self.pick = crate::file_picker::Host::with_native(std::sync::Arc::new(crate::file_picker::NoSystem));
        self.clip_import = clip_import::ClipImport::default();
        self.notify = crate::notify::Notifier::new_silent(None).0;
        // no system watcher of the vault: the 3 s poll, unless a test of the watching installs a source
        self.rescan.watch.with_source(rescan_watch::Source::off());
        self
    }

    /// [`build`](Self::build); with a window's context the vault is read in the background
    /// (NET-019) instead of here, so a slow share does not freeze the start.
    fn build_with(opts: Options, persist: bool, window: Option<&egui::Context>) -> Self {
        let screenshot = opts.screenshot.clone();
        freeze_clock_for_screenshot(screenshot.is_some());
        let config_kept = !persist && crate::script_live::keeps_config(opts.screenshot.is_some(), opts.keys.is_some());
        // a debug build's script run may be given a refresh token for a mail account (DEV-112); a release build does nothing here
        if !persist {
            crate::script_live::load_mail_oauth_seed(opts.screenshot.is_some(), opts.keys.is_some());
        }
        // the first start of a new install has no settings file yet (UPD-033)
        let fresh_install = persist && crate::config::config_path().is_some_and(|p| !p.exists());
        let (mut cfg, mut cfg_problem) = if persist || config_kept { Config::load() } else { (Config::default(), None) };
        let config_moved = persist && migrate_config(&mut cfg, &mut cfg_problem);
        crate::data_usage::dialog::sanitize(&mut cfg.caches);
        screenshot_overrides(&opts, &mut cfg);
        let vault_path = start_vault_path(&opts, &mut cfg);
        let default_welcome = crate::userdirs::document_dir().or_else(crate::userdirs::home_dir).unwrap_or_default().join("Notes");
        // where the data lives: the user's folders, or temporary ones for tests and screenshots
        let n = NEXT_MAIL_ROOT.fetch_add(1, Ordering::SeqCst);
        // tests: one folder per process (and app; the calendar folder per app too, because a window deletes
        // it when dropped and local calendar ids are the second they were made in, #659); screenshots: a fixed name, emptied first, because
        // the data usage dialog shows these paths and two runs must give the same picture
        // (`shale-<tag>-<pid>-<n>` below: the sweep of `test-dir` removes these when the process is gone, DEV-054)
        let tag = if screenshot.is_some() { "screenshot".to_string() } else { std::process::id().to_string() };
        let mail_root = if persist { crate::mail::store::default_root() } else { crate::userdirs::temp_dir().join(if screenshot.is_some() { "shale-mail-screenshot".to_string() } else { format!("shale-mail-{tag}-{n}") }) };
        let social_dir = if persist { crate::userdirs::cache_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("social") } else { crate::userdirs::temp_dir().join(format!("shale-social-{tag}")) };
        let calendar_dir = if persist { crate::calendar::store::default_local_dir() } else { crate::userdirs::temp_dir().join(if screenshot.is_some() { format!("shale-calendars-{tag}") } else { format!("shale-calendars-{tag}-{n}") }) };
        // a test window has a recovery folder of its own (as the calendar folder): what another window of the process rescued is no notice of this one
        let recovery_root = if persist { crate::recovery::default_root() } else { crate::userdirs::temp_dir().join(if screenshot.is_some() { format!("shale-recovery-{tag}") } else { format!("shale-recovery-{tag}-{n}") }) };
        if screenshot.is_some() {
            for d in [&mail_root, &social_dir, &calendar_dir, &recovery_root] {
                let _ = std::fs::remove_dir_all(d);
            }
        }
        let places = data_places(persist, &tag, n, &social_dir, &mail_root, &calendar_dir, &recovery_root);
        // the versions that ran on this computer, and what the notes open with after an update; windows that keep nothing never read the file (UPD-032)
        let release_notes = match persist.then(crate::release_notes::store::path).flatten() {
            Some(path) => crate::release_notes::ReleaseNotes::start(path, crate::update::CURRENT, fresh_install, cfg.updates.release_notes, crate::time::now()),
            None => Default::default(),
        };
        let (focus, focus_problem) = crate::focus_timer::FocusTimer::restore_saved(persist, crate::time::now());
        let mut app = ShaleApp {
            keymap: crate::keys::Keymap::from_overrides(&cfg.keybindings),
            cfg: cfg.clone(),
            persist_config: persist,
            config_kept,
            vdata: crate::vault_state::VaultData::default(),
            history: Default::default(),
            thread: Default::default(),
            sync: sync::SyncState::with_managed(crate::git::install_ui::ManagedState::new(persist, &tag).selecting_when(config_kept)),
            vault: Watched::new(None),
            vault_load: vault_load::VaultLoad::new(persist.then(crate::instance::default_dir)),
            vault_lock: None,
            autostart: None,
            presence: Default::default(),
            pick: Default::default(),
            importers: Default::default(),
            vault_pick: None,
            tabbar: tabs::TabBar::new(),
            panes: panes::Panes::new(),
            notes: HashMap::new(),
            undo: crate::undo::Histories::default(),
            drawings: HashMap::new(),
            base_tabs: HashMap::new(),
            text_tabs: HashMap::new(),
            diagram_tabs: Default::default(),
            diagram_index: Default::default(),
            side: crate::sidebar_ui::SideState::new(crate::sidebar::Layout::from_config(&cfg)),
            tree: FileTree::default(),
            search: SearchBox::default(),
            search_worker: Default::default(),
            front_hub: crate::front_assist::Hub::new(property_table::ALL),
            query_blocks: Default::default(),
            boards: Default::default(),
            keymap_view: Default::default(),
            default_layout: crate::keymap_view::Layout::Us,
            layout_follow: None,
            unlinked: Default::default(),
            tasks: TasksFilter::default(),
            graphs: Graphs::new(),
            calendar: calendar_store(cfg.calendars.clone(), calendar_dir, persist),
            mail: crate::mail::ui::MailView::new(mail_root),
            status: Default::default(),
            vault_cache: Default::default(),
            capture_follow: Default::default(),
            shared_edit: Default::default(),
            cal: crate::calendar::ui::CalendarUi::new(),
            social: {
                let mut s = crate::social::state::SocialState::new(social_dir);
                if persist {
                    s.open_index(&crate::social::post_index::default_path());
                }
                s
            },
            // (a window that keeps nothing starts no add-on, and the helpers it lists are those next to the program)
            #[cfg(test)]
            process_notices: false,
            addons_app: addons::addons_of_the_window(persist),
            addon_ui: Default::default(),
            link_downloads: Default::default(),
            dms: Default::default(),
            chat: crate::chat::state::ChatState::new().with_real(persist),
            forge: crate::forge::state::ForgeState::new(),
            shared_lists: shared_lists::SharedLists::new(Box::new(crate::extension::lists::Lists::new(addons::addons_data_root(persist)))),
            ctx: None,
            drag: drops::DragState::default(),
            tag_learner: crate::import::tagwords::TagLearner::new(),
            person_colours: crate::people::colour::State::new(),
            quick_switch: Default::default(),
            palette: Default::default(),
            palette_handlers: Default::default(),
            bib: Default::default(),
            font_scan: Default::default(),
            thesis: Default::default(),
            scenes: SceneCache::default(),
            media: crate::media::MediaPlayer::default(),
            modal: None,
            formula_clipboard: Box::new(crate::formula_menu::System::default()),
            actions: vec![],
            toasts: Default::default(),
            trashed: vec![],
            trash_view: Default::default(),
            trash_auto: Default::default(),
            rescan: rescan::RescanState::new(),
            sweep_retry: Default::default(),
            wakes: crate::scheduler::Scheduler::default(),
            state_tick: (crate::scheduler::now(), None, false),
            tree_wait: sync::TREE_WAIT,
            program_end: Default::default(),
            close_hold: Default::default(),
            export_replace: None,
            // (the start screen of a screenshot shows no real home folder)
            welcome_path: if opts.view.as_deref() == Some("start") && screenshot.is_some() { "~/Notes".into() } else { default_welcome.to_string_lossy().into_owned() },
            shot: screenshot::ScreenshotRun::new(screenshot),
            events: Default::default(),
            key_overlay: Default::default(),
            frames: 0,
            title_applied: "Shale".into(),
            cfg_error: None,
            leaving: Default::default(),
            sf: crate::settings_file::SettingsFile::new(),
            fonts: crate::fonts::FontState::new(),
            themes: crate::themes::ThemeState::new(persist),
            script: script_run(opts.keys.as_deref(), opts.screenshot.is_some()),
            recovery: crate::recovery::RecoveryState { root: recovery_root, notice: vec![] },
            crash_notice: None,
            unclean_notice: false,
            job_notes: Default::default(),
            link_preview: Default::default(),
            shape_panel: Default::default(),
            usage: crate::data_usage::DataUsage::new(places),
            outside_copy: None,
            media_index: Default::default(),
            clip_import: clip_import::ClipImport::new(),
            outside_opens: Vec::new(),
            busy: Default::default(),
            vault_check: Default::default(),
            addons_field: Default::default(),
            addons_move: Default::default(),
            move_job: Default::default(),
            publishing: Default::default(),
            sink_marks: Default::default(),
            tex: crate::pdf::tex::settings_ui::TexState::new(persist, &tag),
            notify: crate::notify::Notifier::new(if persist { crate::notify::default_path() } else { None }).0,
            update: if persist { crate::update::UpdateState::for_running_program() } else { Default::default() },
            release_notes,
            focus,
            word: Default::default(),
            guide: if persist { crate::userguide::Places::system() } else { crate::userguide::Places::none() },
            guide_after_dialog: 0,
            handover: None,
            remote: Default::default(),
            pending_leave: None,
        };
        // the mail view's check of the index is a task of the window's registry (JOB-015)
        app.search_worker = std::mem::take(&mut app.search_worker).with_busy(&app.busy);
        app.mail.busy = app.busy.clone();
        app.calendar.busy = app.busy.clone();
        app.social.busy = app.busy.clone();
        app.sync.managed.busy = app.busy.clone();
        app.update.busy = app.busy.clone();
        app.usage.busy = app.busy.clone();
        app.addons_app.set_busy(app.busy.clone());
        app.tex.busy = app.busy.clone();
        app.word.busy = app.busy.clone();
        // the audio attachments play in the app's one player (MAIL-240, MEDIA-007)
        app.mail.media = app.media.clone();
        app.start_persistent(persist);
        app.recovery.notice = crate::recovery::unseen(&app.recovery.root);
        if let Some(p) = cfg_problem {
            app.toast(p);
        }
        if config_moved {
            app.save_config();
        }
        if let Some(p) = focus_problem {
            app.toast(p);
        }
        if let (Some(p), Some(ctx)) = (&vault_path, window) {
            app.ctx = Some(ctx.clone());
            app.open_vault_in_background(p, opts.view.clone().map_or(vault_load::After::Nothing, vault_load::After::View));
        } else if let Some(p) = vault_path {
            // (the demo vault of a screenshot is nobody's vault)
            app.open_vault_as(&p, opts.vault.is_some());
            if app.shot.path.is_some() && p.join("Start here.md").is_file() {
                app.open(Path::new("Start here.md"), false);
            }
            // screenshots: two made-up tasks in the busy indicator (JOB-014)
            if app.shot.path.is_some() && std::env::var_os("SHALE_DEMO_BUSY").is_some() {
                app.busy.start_demo();
            }
            // screenshots: a made-up history of the notes (HIST-018)
            if let (true, Some(dir)) = (app.shot.path.is_some(), std::env::var_os("SHALE_DEMO_HISTORY")) {
                if let Err(e) = app.history_demo(Path::new(&dir)) {
                    eprintln!("could not make the demo history: {e}");
                }
            }
            // screenshots: a demo calendar full of sample events
            if app.shot.path.is_some() && app.cfg.calendars.is_empty() {
                let src = app.calendar.new_local_source("Demo calendar", &[]);
                let id = src.id.clone();
                app.cfg.calendars = vec![src];
                app.calendar.set_sources(app.cfg.calendars.clone());
                let _ = app.calendar.fill_sample(&id);
            }
            // screenshots: a made-up mail store and account (no server, no real mail)
            if app.shot.path.is_some() && matches!(opts.view.as_deref(), Some("mail" | "search")) && app.cfg.mail_accounts.is_empty() {
                match crate::mail::demo::seed(&app.mail.root) {
                    Ok(()) => {
                        app.cfg.mail_accounts = vec![crate::config::MailAccount { id: crate::mail::demo::ACCOUNT.into(), name: "Demo mail".into(), host: "imap.example.com".into(), user: "ada@example.com".into(), ..Default::default() }];
                        app.cfg.mail_sync_minutes = 0;
                    }
                    Err(e) => eprintln!("could not make the demo mail: {e}"),
                }
            }
            app.show_start_view(opts.view.as_deref());
        }
        // SHALE_INPUT_LOG=1 turns the key recording on from the command line too
        if std::env::var_os("SHALE_INPUT_LOG").is_some() {
            app.cfg.troubleshoot.input_log = true;
        }
        if app.cfg.troubleshoot.input_log {
            app.start_input_log_at_launch();
        }
        app.settings_file_baseline();
        app
    }

    /// The first program of the session that should have been confined and was not (SEC-061).
    fn sandbox_notice_toast(&mut self) {
        if let Some(text) = crate::sandbox::notice::session().take() {
            self.toast(text);
        }
    }

    /// What `--view` asked for, shown once the vault is open (NET-019: when it has arrived).
    pub(crate) fn show_start_view(&mut self, view: Option<&str>) {
        match view {
            Some("calendar") => self.show_view(View::calendar(), false),
            Some("mail") => self.show_view(View::mail(), false),
            Some("calendar-side") => {
                self.side.layout.show_panel(RightPanel::CALENDAR);
            }
            // the vault as it is, with the made-up mail and posts indexed, so that a search finds all three sources
            Some("search") => {
                let demo = crate::social::demo::account();
                self.social.index.add(&demo.account.id, "home", &crate::social::demo::posts());
            }
            Some("tasks") => self.show_view(View::Tasks, false),
            // the chat view with the made-up Matrix account: its rooms, a room, or a room with a thread beside it
            Some(v @ ("chat" | "chat-rooms" | "chat-thread" | "chat-verify" | "chat-recovery" | "chat-incoming" | "chat-compose" | "chat-emoji" | "chat-edit" | "chat-delete" | "chat-reply" | "chat-thread-box" | "chat-confirm")) => {
                self.show_chat_demo(v)
            }
            // Settings → Add-ons → Matrix with the made-up client: the accounts, a sign-in that waits for the browser
            Some("chat-settings") => self.show_chat_settings_demo(),
            // the forge views with the made-up accounts: issues with a detail, the hostile issue, pull requests with CI, commits
            Some(v @ ("forge" | "forge-hostile" | "forge-pulls" | "forge-commits")) => self.show_forge_demo(v),
            // made-up shared lists (no add-on and no server)
            Some("shared-lists") => self.show_shared_lists_demo(),
            // Settings → Add-ons with the Zammad add-on switched on and a made-up account, as the page lists it (EXT-104)
            Some("zammad-settings") => self.show_zammad_demo(),
            // the made-up NetBox and Immich accounts (a screenshot run only): their settings pages, or their answers over the vault's notes
            Some(v) if matches!(v, "netbox-settings" | "immich-settings" | "link-sources") || v.starts_with("link-sources:") => self.show_link_demo(v),
            // the focus timer: its widget with a timer that runs, the break overlay with a picture, and its page of the settings
            Some(v @ ("focus-timer" | "focus-break" | "focus-settings")) => self.show_focus_demo(v),
            // made-up notifications (a screenshot run only): the list opened, or the newest as a banner
            Some(v @ ("notifications" | "notification-banner" | "notification-calendar" | "notification-mail" | "notification-dnd")) => self.notify_demo(v),
            // the settings file tab with the text of the settings in use (a screenshot run keeps no file, so there is nothing to read)
            Some("settings-file") => {
                self.sf.text = self.cfg.file_text();
                self.show_view(View::SettingsFile, false);
            }
            Some("keybindings") => self.open_settings(SettingsTab::Keybindings),
            // Settings → Data: the tickets' retention switched on (months, what happens to older tickets, the yes it waits for) and a fetch window
            Some("settings-data") => {
                self.cfg.caches.addons.insert(crate::addons::migrate_zammad::TICKETS_CACHE.to_string(), crate::config::AddonRetention { months: Some(18), fetch_months: Some(24), ..Default::default() });
                self.show_addon_cache_demo();
                self.open_settings(SettingsTab::Data);
            }
            // the Data usage dialog with made-up cache files in the temporary folders
            Some("data-usage") => {
                self.usage.places.vault = self.vault.as_ref().map(|v| v.root.clone());
                if let Err(e) = crate::data_usage::seed_demo(&self.usage.places) {
                    eprintln!("could not make the demo caches: {e}");
                }
                self.show_addon_cache_demo();
                self.open_data_usage();
            }
            Some("graph") => self.show_view(View::graph(), false),
            Some("unlinked") => self.show_view(View::Unlinked, false),
            Some("trash") => self.show_view(View::Trash, false),
            Some("boards") => self.show_view(View::Boards, false),
            // the keyboard of the Keymap tab: `keymap`, or `keymap:<system>:<layer>` (KEY-059)
            Some(v) if v == "keymap" || v.starts_with("keymap:") => {
                self.keymap_view = crate::keymap_view::State::from_view(v);
                // a picture names its layout (the US one without), whatever the machine has (KEY-067)
                self.cfg.keyboard_layout = self.keymap_view.view_layout.map(|l| l.id().to_string());
                self.show_view(View::Keymap, false);
            }
            // the feed view with made-up posts (no network); "social-import": and the dialog for saving some of them; "social-thread": the conversation of a post
            Some(v @ ("social" | "social-import" | "social-thread" | "social-notifications")) => {
                let demo = crate::social::demo::account();
                self.cfg.social_accounts = vec![demo.clone()];
                self.social.load_demo(&demo);
                self.show_view(View::social(None), false);
                if v == "social-thread" {
                    // the conversation of the first reply to the demo thread (SOC-045)
                    let post = crate::social::demo::replies().remove(0).post;
                    self.social.threads.open(&demo.account.id, &post);
                    self.show_view(View::social(Some(crate::social::FeedRef { thread: Some(post.id), ..crate::social::FeedRef::new(demo.account.id.clone(), "home") })), false);
                }
                if v == "social-notifications" {
                    // the Notifications feed of the demo account, loaded already (SOC-078)
                    let key = (demo.account.id.clone(), crate::social::notifications::NOTIFICATIONS.to_string());
                    self.social.timelines.insert(key.clone(), crate::social::state::Timeline { posts: crate::social::demo::notifications(), loaded: true, ..Default::default() });
                    self.show_view(View::social(Some(crate::social::FeedRef::new(key.0, key.1))), false);
                }
                if v == "social-import" {
                    let posts = crate::social::demo::posts();
                    let items = [3, 4].iter().map(|i| crate::import::social_item(crate::social::demo::saved(&posts[*i]), "Mastodon", false)).collect();
                    self.open_import(items, vec![], Some((PathBuf::from("Social"), None)));
                }
            }
            Some("drawing") => self.open(Path::new("How notes connect.excalidraw"), false),
            // any file of the vault, e.g. `--view "open:Excalidraw/Plan.excalidraw.md"`
            Some(v) if v.starts_with("open:") => self.open(Path::new(&v["open:".len()..]), false),
            // a canvas shown read-only without the question, e.g. `--view "read-only:Map.canvas"`
            Some(v) if v.starts_with("read-only:") => self.open_canvas_read_only(Path::new(&v["read-only:".len()..]), false),
            // a canvas converted to a drawing (as the "Convert" button does), e.g. `--view "convert:Map.canvas"`
            Some(v) if v.starts_with("convert:") => {
                self.convert_canvas(Path::new(&v["convert:".len()..]), false);
            }
            Some("reading") => {
                if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active) {
                    t.reading = true;
                }
            }
            _ => {}
        }
    }

    /// The player settings go to the media player each frame; a volume that was set in a player
    /// is saved once the mouse is let go (MEDIA-006).
    fn media_tick(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.pointer.any_down()) {
            if let Some(v) = self.media.take_volume_change() {
                self.cfg.media_volume = v;
                self.save_config();
            }
        }
        self.media.configure(self.cfg.media_volume, self.cfg.media_play_button_opacity);
        // the library folders of this device (MEDIA-014)
        // (borrowed to change it only when they differ: every mutable borrow of the index is counted, VAULT-072)
        if let Some(v) = self.vault.as_ref() {
            // the folders that outside sources fill (NAV-076)
            let folders = crate::source_folders::unlinked_folders(&self.vdata, &self.cfg);
            if v.settings_differ(&self.cfg.media_libraries, &folders) {
                if let Some(v) = self.vault.as_mut() {
                    v.set_libraries(&self.cfg.media_libraries);
                    v.set_source_folders(&folders);
                }
            }
        }
        // videos that cannot play here (no ffmpeg) go to the system's player (MEDIA-010)
        for abs in self.media.take_open_requests() {
            if self.vault.as_ref().is_some_and(|v| abs.starts_with(&v.root)) {
                self.open_in_program(&abs);
            } else {
                self.open_outside_file(abs);
            }
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.say(crate::messages::Message::new(msg));
    }

    /// Save the global config and the open vault's `.shale/` files.
    /// Where changed vault settings are kept when they could not be saved at an exit (CFG-094): on this device, outside the vault, beside the recovery folder.
    fn settings_rescue_dir(&self) -> PathBuf {
        self.recovery.root.with_file_name("pending-settings")
    }

    /// Save the vault's state and settings where no tick follows (the end of the program, closing the vault, switching to another): the settings wait for the tree lock
    /// as long as the other saves at exit (30 seconds); when they cannot be saved they are kept for the next start, never dropped (CFG-094).
    pub(crate) fn save_vault_data_final(&mut self) {
        if !self.persist_config || self.vdata.root.as_os_str().is_empty() {
            return;
        }
        if let Err(e) = self.save_vault_state() {
            // (a vault that is gone is told by its own notice; the state is only where the tabs and cursors were, DATA-050)
            if !crate::vault::place::was_refused(&self.vdata.root) {
                self.toast(e);
            }
        }
        let dir = self.settings_rescue_dir();
        if let Err(e) = self.vdata.save_settings_final(&dir, self.tree_wait) {
            self.toast(e);
        }
        // the token of a Paperless server that was given up goes when the file holds the settings; else it stays and the note is dropped (#1549)
        self.settle_paperless_tokens_at_leaving();
    }

    pub fn save_config(&mut self) {
        // (which tab is open in each pane is saved with the rest)
        self.remember_open_files();
        if self.keeps_config_file() {
            // shown once per message, not at every save
            if let Err(e) = self.save_settings_merged() {
                if self.cfg_error.as_deref() != Some(e.as_str()) {
                    self.toast(e.clone());
                }
                self.cfg_error = Some(e);
            } else {
                self.cfg_error = None;
            }
            self.settings_file_written();
        }
        if self.persist_config {
            let (settings, state) = (self.vdata.save_settings(), self.save_vault_state());
            // (a vault that is gone is told by its own notice: no message for the state, DATA-050)
            let state = state.err().filter(|_| !crate::vault::place::was_refused(&self.vdata.root));
            for e in settings.err().into_iter().chain(state) {
                self.toast(e);
            }
        }
    }

    /// Does the window read and write the settings file: a normal run does, and a `--keys` script run only when it was
    /// started to test the file (DEV-101).
    pub(crate) fn keeps_config_file(&self) -> bool {
        self.persist_config || self.config_kept
    }

    /// Does the window run auto-sync (SYNC-002) and ask "Use git sync?" when a vault with its own `.git` opens
    /// (SYNC-076)? A normal run does, and a script run only when it keeps its settings file (DEV-122, #1033): that
    /// run works with the files of its own scenario. A script run without a kept file, a test window and a
    /// screenshot run never sync. Unlike [`persist_config`](Self::persist_config) it does not make the window save
    /// anything else.
    pub(crate) fn runs_git_sync(&self) -> bool {
        self.persist_config || self.config_kept
    }

    /// What is told for the process as a whole is this window's: a process of Shale has one window.
    #[cfg(not(test))]
    fn takes_process_notices(&self) -> bool {
        true
    }

    /// A test process runs many windows, and one would take what another test waits for, or show it where a test counts
    /// the frames of a resting window: only a window whose test asks for it takes them.
    #[cfg(test)]
    fn takes_process_notices(&self) -> bool {
        self.process_notices
    }

    /// What the person has to be told each frame by the keyring (SEC-011) and by the safe file functions: an interrupted save that the sweep settled, the look at hidden names
    /// that were too young, and what the file system cannot promise (DATA-013, DATA-022, DATA-025).
    fn file_safety_tick(&mut self, ctx: &egui::Context) {
        if self.takes_process_notices() {
            // secrets the keyring refused to keep (SEC-011)
            for m in crate::secrets::take_notices() {
                self.toast(m);
            }
            // an interrupted save that the sweep of the start settled (DATA-022), and what the file system cannot promise (DATA-025)
            for m in crate::device_local::take_notices() {
                self.toast(m);
            }
        }
        // a staged version that was kept before Shale replaced it (SYNC-153)
        let open = self.vault.as_ref().map(|v| v.root.as_path());
        for m in crate::git::staged::take(open).iter().map(|k| k.words_for(open)).collect::<Vec<_>>() {
            self.toast(m);
        }
        if let Some(vault) = self.vault.as_ref() {
            match self.sweep_retry.due(Instant::now()) {
                crate::device_local::Due::Now => self.start_sweep(&vault.root),
                crate::device_local::Due::Wait(left) => ctx.request_repaint_after(left),
                crate::device_local::Due::Nothing => {}
            }
        }
        if let Some(m) = self.vault.as_ref().and_then(|v| crate::device_local::durability_notice(&v.root)) {
            self.toast(m);
        }
    }

    /// The sweep of what crashes left in the vault (NET-016, DATA-013, DATA-022), in the background and under the tree lock. Hidden names that are
    /// still too young, or a busy lock, are looked at again while this vault is open.
    fn start_sweep(&self, root: &Path) {
        let (sweep_root, tree) = (root.to_path_buf(), self.sync.tree.clone());
        let retry = self.sweep_retry.clone();
        crate::jobs::run(
            move || crate::device_local::sweep(&sweep_root, std::time::SystemTime::now(), &tree),
            move |swept| {
                if let Ok(swept) = swept {
                    if swept.again {
                        retry.schedule(Instant::now() + shale_fsio::STRANDED_MIN_AGE + Duration::from_secs(5));
                    }
                    crate::device_local::tell(swept.told);
                }
            },
        );
    }

    /// Load the vault's own settings and state; the first vault opened after an upgrade takes
    /// over the per-vault fields of the old global config (CFG-008).
    fn load_vault_data(&mut self, root: &Path) {
        // before the state is read: a synced vault keeps it outside the folder (NET-016)
        let synced = !crate::git::detect::detect_real(root).is_empty();
        let held = self.try_hold_sync_tree();
        let mut problems: Vec<String> = crate::device_local::place(held.as_ref(), root, synced, &crate::device_local::default_base()).into_iter().collect();
        drop(held);
        let (mut d, load_problems) = tracing::info_span!("flow.vault_open.load_state", peer = "disk").in_scope(|| crate::vault_state::VaultData::load(root));
        problems.extend(load_problems);
        d.tree = crate::vault_state::TreeHandle(Some(self.sync.tree.clone()));
        // settings that could not be saved at an earlier exit are merged now
        if self.persist_config {
            let dir = self.settings_rescue_dir();
            if let Some(told) = d.take_rescued(&dir) {
                self.toast(told);
            }
        }
        for p in problems {
            self.toast(p);
        }
        let legacy = self.cfg.take_legacy();
        if !legacy.is_empty() && !d.writable() {
            // keep them in the global config until a vault can take them
            self.cfg.restore_legacy(legacy);
        } else if !legacy.is_empty() {
            d.adopt_legacy(&legacy);
        }
        // what the built-in Zammad kept in this vault moves to the add-on's keys, and the add-on gets its write grant (EXT-108)
        let moved = crate::addons::migrate_zammad::run_vault(root, &mut d);
        for p in moved.problems {
            self.toast(p);
        }
        // the XWiki export of this vault moves to the sink of the add-on: its settings, its keyring entries, its state and its status (EXT-141)
        let moved = crate::addons::migrate_xwiki::run_vault(root, &mut d);
        for p in moved.problems {
            self.toast(p);
        }
        // (a vault whose settings are still changed here, and not saved, is kept for the next start before it goes)
        if self.persist_config && self.vdata.settings_dirty() {
            let dir = self.settings_rescue_dir();
            if let Err(e) = self.vdata.rescue_settings(&dir) {
                self.toast(format!("The changed settings of the vault being left could not be kept: {e}"));
            }
        }
        self.vdata = d;
        // the graph views of the vault: their files are read, and the old keys of the settings become the first view (LINK-047)
        self.graphs.set_tree(self.sync.tree.clone());
        let (migrated, problems) = self.graphs.open_vault(root, self.persist_config, &mut self.vdata.settings);
        for p in problems {
            self.toast(p);
        }
        if migrated && self.persist_config {
            if let Err(e) = self.vdata.save() {
                tracing::warn!("the vault settings could not be saved after the graph views took their old keys: {e}");
            }
        }
        self.addons_needs_notice();
        self.undo.open_vault(root, unix_now());
        // the sweep of what crashes left comes last: it takes the lock of the vault, and the steps above that try it once (the graph views, SYNC-146) must not lose it to the
        // window's own job
        self.sweep_retry = Default::default();
        self.start_sweep(root);
    }

    /// Save what is open before another vault takes its place; false (with a toast) when an edit
    /// could not be saved, because closing the buffers would lose it (DATA-009).
    pub(crate) fn prepare_vault_switch(&mut self) -> bool {
        // the chat saves that wait first: one may land in an open buffer, and none may be left behind for the next vault (CHAT-581)
        if !self.archive_settle_for_leave() {
            return false;
        }
        // with nothing unsaved the lock of the vault that is left is not asked for: a job of that vault may hold it (SYNC-146)
        if self.first_dirty_buffer(Path::new("")).is_some() {
            self.settle_diagrams(diagram_save::LEAVE_LIMIT);
            // (what stays unsaved is looked at below)
            let _ = self.flush_all();
        }
        self.history_flush_now();
        if let Some(bad) = self.first_dirty_buffer(Path::new("")) {
            let why = self.unplaced_unsaved(&bad).unwrap_or_else(|| format!("“{}” has changes that could not be saved, so the vault is not switched", rel_to_string(&bad)));
            self.toast_note(why, bad);
            self.ask_about_unsaved_diagrams();
            return false;
        }
        true
    }

    /// Open a vault here and now, on the calling thread: for headless paths (screenshots, scripts
    /// and tests). The window opens vaults with [`Self::open_vault_in_background`] (NET-019).
    #[cfg(test)]
    pub fn open_vault(&mut self, path: &Path) {
        self.open_vault_as(path, true);
    }

    /// [`Self::open_vault`]; `known` false: the vault is not added to the known vaults and not
    /// remembered as the one opened last (the user guide and the demo vault, VAULT-029).
    fn open_vault_as(&mut self, path: &Path, known: bool) {
        if !self.prepare_vault_switch() {
            return;
        }
        let _flow = tracing::info_span!("flow.vault_open", peer = "app").entered();
        match tracing::info_span!("flow.vault_open.scan", peer = "disk").in_scope(|| Vault::open_chosen(path)) {
            Ok(v) => {
                let root = v.root.clone();
                self.finish_open_vault(path, v, known);
                crate::vault::place::note(&root);
            }
            Err(e) => self.toast(format!("Could not open vault: {e}")),
        }
    }

    /// The vault has been read: make it the open one (state, tabs restored from its state, sync).
    pub(crate) fn finish_open_vault(&mut self, path: &Path, v: Vault, known: bool) {
        let had_files = !v.files.is_empty();
        // the vault being left keeps its open tabs
        self.remember_open_files();
        if self.persist_config {
            tracing::info_span!("flow.vault_open.save_state", peer = "disk").in_scope(|| self.save_vault_data_final());
        }
        // nothing of the vault being left stays (VAULT-037)
        self.drop_vault_state();
        // the lock of this vault: a job of a vault that was left keeps its own, and a job of this same vault that still runs has this one (SYNC-145)
        self.sync.tree.set(crate::git::TreeLock::for_vault(&v.root));
        self.load_vault_data(&v.root);
        self.undo.set_outside(v.outside.clone());
        self.calendar.vault_root = Some(v.root.clone());
        self.calendar.tree = self.sync.tree.clone();
        *self.vault = Some(v);
        // before the tabs open and before the first sync
        self.recover_moves();
        if known {
            // a folder that is new to the list and lies in or around another vault: warned once (VAULT-039)
            let nesting = if self.cfg.vaults.contains(path) { None } else { self.cfg.vaults.nested_with(path, None) };
            self.cfg.remember_vault(path.to_path_buf());
            if let Some(n) = nesting {
                self.toast(n.warning());
            }
        }
        // (opening a note rewrites the saved list, so read it first; "Start without the open tabs" after a crash drops it, after a copy, CRASH-008)
        let root = self.vault.as_ref().map_or_else(|| path.to_path_buf(), |v| v.root.clone());
        let skip_tabs = self.drop_tabs_for_crash(&root);
        let saved_panes: Vec<crate::vault_state::SavedPane> = if skip_tabs {
            vec![]
        } else if self.vdata.state.panes.is_empty() {
            // (a file from before panes: its last tab was the open one)
            vec![crate::vault_state::SavedPane { tabs: self.vdata.state.tabs.clone(), active: self.vdata.state.tabs.len().saturating_sub(1), ..Default::default() }]
        } else {
            self.vdata.state.panes.clone()
        };
        let saved_focus = if skip_tabs { 0 } else { self.vdata.state.focused_pane };
        // the views of the lists are registered before a saved tab asks for one
        self.shared_lists_sync();
        for (pi, sp) in saved_panes.iter().enumerate() {
            if pi > 0 {
                self.add_pane_right();
            }
            self.restore_pane_tabs(sp, pi);
            // a pane whose tabs are all gone is not brought back
            if pi > 0 && self.tabbar.tabs.is_empty() {
                self.close_pane(self.panes.focused);
            }
        }
        if self.tabbar.tabs.is_empty() && self.panes.len() == 1 {
            let first = self.vault.as_ref().filter(|_| !skip_tabs).and_then(|v| v.files.iter().find(|f| f.link_name.eq_ignore_ascii_case("welcome")).or_else(|| v.files.iter().find(|f| f.kind == FileKind::Note)).map(|f| f.rel.clone()));
            match first {
                Some(r) => self.open(&r, false),
                None => self.tabbar.new_tab(View::Empty),
            }
        }
        // the widths as they were (only when every pane that was saved came back)
        if saved_panes.len() == self.panes.len() && saved_panes.iter().all(|p| p.weight.is_finite() && p.weight > 0.0) {
            self.panes.weights = saved_panes.iter().map(|p| p.weight).collect();
        }
        self.focus_pane(saved_focus);
        self.remember_open_files();
        if !had_files {
            self.toast("Empty vault opened. Create a note with Ctrl+N.");
        }
        self.sync_vault_opened();
        self.ask_about_existing_repo(known);
        self.save_config();
    }

    /// Open the tabs of one saved pane in the (empty) focused pane: pinned tabs left-most, the
    /// open one as saved (the last one when it is gone).
    fn restore_pane_tabs(&mut self, sp: &crate::vault_state::SavedPane, pane: usize) {
        let mut open_id = None;
        for (k, st) in sp.tabs.iter().enumerate() {
            let before = self.tabbar.tabs.len();
            let new_tab = !self.tabbar.tabs.is_empty();
            if let Some(f) = &st.file {
                let rel = PathBuf::from(f);
                if !self.vault.as_ref().map(|v| v.file(&rel).is_some()).unwrap_or(false) {
                    continue;
                }
                // a canvas tab comes back as it was left: read-only, without the question
                if crate::drawing::canvas::is_canvas_path(&rel) {
                    self.open_canvas_read_only(&rel, new_tab);
                } else if self.vault.as_ref().and_then(|v| v.file(&rel)).is_some_and(|f| f.kind == FileKind::Other) {
                    // (only a diagram tab is saved with a file of this kind: it comes back as one, and never starts a program, EXT-378)
                    self.reopen_diagram(&rel, new_tab);
                } else {
                    self.open(&rel, new_tab);
                }
            } else if let Some(kind) = &st.view {
                // a view of a source that is not registered (an extension that is not installed) is kept to be saved again (EXT-046)
                if !self.restore_view_tab(kind, st, new_tab) {
                    self.panes.park(pane, k, st.clone());
                }
            } else if let Some(c) = st.chat.as_ref().filter(|c| self.cfg.chat_accounts.iter().any(|e| e.id == c.account)) {
                self.show_view(View::chat(Some(c.clone())), new_tab);
            } else if let Some(f) = &st.feed {
                // (the account must still exist)
                if self.cfg.social_accounts.iter().any(|e| e.account.id == f.account) {
                    self.show_view(View::social(Some(f.clone())), new_tab);
                }
            }
            if self.tabbar.tabs.len() > before {
                let tab = &mut self.tabbar.tabs[self.tabbar.active];
                tab.pinned = st.pinned;
                // the reading view, the cursor and the scroll as they were, put into the view when it is first shown (NAV-038, NAV-039)
                if matches!(tab.view, View::Note(_)) {
                    tab.reading = st.reading;
                    let (cursor, scroll) = (st.cursor.map(|[a, b]| (a, b)), st.scroll.map(|y| y as f32));
                    tab.place = NotePlace { cursor, scroll, restore_cursor: cursor, restore_scroll: scroll };
                }
            }
            if k == sp.active && self.tabbar.tabs.len() > before {
                open_id = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.id);
            }
        }
        // pinned tabs are left-most (a hand-edited file may say otherwise)
        let last_id = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.id);
        self.tabbar.tabs.sort_by_key(|t| !t.pinned);
        self.tabbar.active = open_id.or(last_id).and_then(|id| self.tabbar.tabs.iter().position(|t| t.id == id)).unwrap_or(0);
    }

    /// Bring back a tab of a view that has no file (NAV-044): the view as it is shown when opened by
    /// hand, with the place it was left at (NAV-045 to NAV-047). The mail view and the calendar
    /// are one each in the window, so their place is the one of the first such tab. A kind that is
    /// not known is skipped: false, so the caller can keep the saved tab (EXT-046). The view of a source
    /// that is registered (its key is the `view`) is the view its entry opens.
    pub(crate) fn restore_view_tab(&mut self, kind: &str, st: &crate::vault_state::SavedTab, new_tab: bool) -> bool {
        use crate::vault_state::SavedTab;
        let view = match kind {
            SavedTab::MAIL => {
                if self.mail.restore.is_none() {
                    self.mail.restore = st.mail.clone().filter(|m| !m.account.is_empty());
                }
                View::mail()
            }
            SavedTab::CALENDAR => {
                if let Some(c) = st.calendar.as_ref().filter(|c| c.day != 0) {
                    if let Some(mode) = crate::calendar::ui::Mode::from_name(&c.mode) {
                        self.cal.main.mode = mode;
                    }
                    self.cal.main.anchor = c.day;
                    self.cal.main.selected = c.day;
                }
                View::calendar()
            }
            SavedTab::TASKS => {
                if let Some(t) = &st.tasks {
                    self.tasks = TasksFilter { show_done: t.show_done, query: t.query.clone(), only_due: t.only_due, ..TasksFilter::default() };
                }
                View::Tasks
            }
            SavedTab::GRAPH => {
                // the view of the tab: its id is stored for every one but `main` (LINK-070)
                let id = st.graph.as_ref().and_then(|g| crate::graph::GraphId::parse(&g.id)).unwrap_or_else(crate::graph::GraphId::main);
                self.graphs.ensure(&id);
                if let (Some(g), Some(view)) = (&st.graph, self.graphs.view_mut(&id)) {
                    view.show_missing = !g.hide_missing;
                    view.show_orphans = !g.hide_orphans;
                    view.show_all = g.show_all;
                }
                View::Graph(id)
            }
            SavedTab::BOARDS => {
                if let Some(b) = st.board.as_deref().filter(|b| !b.is_empty()) {
                    self.boards.current = Some(PathBuf::from(b));
                }
                View::Boards
            }
            SavedTab::UNLINKED => {
                if let Some(u) = &st.unlinked {
                    self.unlinked = crate::unlinked::Unlinked::restored(&u.mode, &u.sort);
                }
                View::Unlinked
            }
            SavedTab::TRASH => View::Trash,
            SavedTab::KEYMAP => View::Keymap,
            SavedTab::SETTINGS_FILE => View::SettingsFile,
            _ => match st.view_key().and_then(|k| crate::sidebar_sources::SidebarSource::of_key(&k).map(|s| s.view()).or_else(|| crate::view_sources::ViewSource::of_key(&k).map(|v| View::source(v, crate::registry::Payload::none())))) {
                Some(view) => view,
                // the view of an add-on that is not here: the tab is not brought back and is kept as it is (EXT-046), and the vault
                // says which add-on it needs (EXT-088); the view of an add-on is registered while the add-on is wired (EXT-090)
                None => {
                    if let Some(k) = st.view_key().filter(|k| !k.is_core()) {
                        self.addons_app.missing_views.insert(k.addon().to_string());
                    }
                    return false;
                }
            },
        };
        self.show_view(view, new_tab);
        true
    }

    /// Show `view`: the one way every note, drawing and view is opened (NAV-062). A tab that is
    /// pinned is never replaced: the view opens in a new tab instead, so an import, a followed link,
    /// a search result, the quick switcher, the file tree or the history never take its place. The
    /// one exception is a pinned Chat tab, which shows another room itself.
    pub fn show_view(&mut self, view: View, new_tab: bool) {
        // the trash is read again whenever it is shown (VAULT-056)
        if view == View::Trash {
            self.trash_view.loaded = false;
        }
        if self.tabbar.tabs.is_empty() || new_tab {
            self.tabbar.new_tab(view);
            return;
        }
        // the Feeds button always opens a new Feeds tab (to add a feed to the workflow); the same
        // feed may be open in several tabs, so a feed is never "found" by equality. A new tab that
        // is still empty becomes the Feeds tab instead of leaving an empty one behind.
        if view == View::social(None) && self.tabbar.tabs[self.tabbar.active].view != View::Empty {
            self.tabbar.new_tab(view);
            return;
        }
        // a switch to another tab is a step of the tab it lands in (NAV-078)
        let origin = self.tabbar.tabs[self.tabbar.active].id;
        // reuse a tab already showing it
        if let Some(i) = self.tabbar.tabs.iter().position(|t| t.view == view && !t.view.is_social()) {
            self.tabbar.active = i;
            self.note_jump(origin);
            return;
        }
        let tab = &mut self.tabbar.tabs[self.tabbar.active];
        if tab.pinned && tab.view != view && !chat_in_chat(&tab.view, &view) {
            self.tabbar.new_tab(view);
            self.note_jump(origin);
            return;
        }
        if tab.view != view {
            let old = std::mem::replace(&mut tab.view, view);
            if old != View::Empty {
                tab.back.push(old);
            }
            tab.fwd.clear();
            tab.jumps.forget_forward();
        }
    }

    pub fn open(&mut self, rel: &Path, new_tab: bool) {
        // a file that an add-on's format claims opens in the diagram tab (EXT-378); `kind_of` is not asked and the built-in kinds keep their suffixes
        let kind = self.vault.as_ref().and_then(|v| v.file(rel)).map(|f| f.kind);
        let diagram = matches!(kind, Some(FileKind::Text | FileKind::Other)) && kind.is_some_and(|k| self.diagram_claims(rel, k));
        let Some(v) = self.vault.as_ref() else { return };
        let Some(f) = v.file(rel) else {
            self.toast(format!("“{}” no longer exists", rel_to_string(rel)));
            return;
        };
        // expand parent folders in the explorer
        let mut p = rel.parent();
        while let Some(dir) = p {
            if dir.as_os_str().is_empty() {
                break;
            }
            self.tree.expanded.insert(dir.to_path_buf());
            p = dir.parent();
        }
        if diagram {
            self.show_view(View::Diagram(rel.to_path_buf()), new_tab);
            self.remember_open_files();
            return;
        }
        match f.kind {
            FileKind::Note => {
                self.ensure_buffer(rel);
                self.show_view(View::Note(rel.to_path_buf()), new_tab);
                // the folds it had when it was left (EDIT-079)
                if let (Some(saved), Some(t)) = (self.vdata.state.folds.get(&rel_to_string(rel)), self.tabbar.tabs.get_mut(self.tabbar.active)) {
                    t.editor.fold.restore(rel, saved);
                }
            }
            FileKind::Drawing if crate::drawing::canvas::is_canvas_path(rel) && !self.drawings.contains_key(rel) => {
                // a canvas: open the copy converted earlier, convert it, or ask
                let existing = crate::drawing::canvas::find_converted(v, rel);
                match existing {
                    Some(copy) if self.cfg.auto_convert_canvas => self.open(&copy, new_tab),
                    None if self.cfg.auto_convert_canvas => {
                        self.convert_canvas(rel, new_tab);
                    }
                    _ => self.open_modal(Modal::ConvertCanvas { rel: rel.to_path_buf(), new_tab, always: false, existing }),
                }
                return;
            }
            FileKind::Drawing => {
                if !self.drawings.contains_key(rel) {
                    // a file that can't be read opens read-only (never an empty drawing that overwrites it)
                    let doc = match crate::fsutil::read_to_string(v.abs(rel)) {
                        Ok(text) => DrawingDoc::new(rel.to_path_buf(), &text),
                        Err(e) => DrawingDoc::unreadable(rel.to_path_buf(), &e.to_string()),
                    };
                    self.drawings.insert(rel.to_path_buf(), doc);
                }
                self.show_view(View::Drawing(rel.to_path_buf()), new_tab);
            }
            FileKind::Base => self.show_view(View::Base(rel.to_path_buf()), new_tab),
            // a text file in a tab; one that turns out to be no text (VAULT-062) goes to the system's program
            FileKind::Text if crate::text_view::file::is_text(&v.abs(rel)) => self.show_view(View::Text(rel.to_path_buf()), new_tab),
            FileKind::Text | FileKind::Other => {
                let abs = v.abs(rel);
                self.open_in_program(&abs);
            }
        }
        self.remember_open_files();
    }

    /// "Open in file browser" (VAULT-050): show `rel` in the system's file manager. A refusal is a
    /// toast at once; the program runs as a background task, whose failure is a toast too.
    fn reveal_in_file_browser(&mut self, rel: &Path) {
        let Some(v) = self.vault.as_ref() else { return };
        let abs = v.abs(rel);
        match crate::opener::reveal_plan(&abs, &v.root) {
            Ok(plan) => {
                let shown = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "the vault".into());
                self.reveal_in_background(&format!("reveal:{}", abs.display()), &shown, plan);
            }
            Err(e) => self.toast(e),
        }
    }

    /// Make sure the note `rel` has a buffer that is the file as it is now: one without edits that is
    /// behind the index (the file was replaced since it was loaded) takes the index text, and a note that
    /// has none is loaded. Opening a note in a tab and the peek of a card both start here. A buffer that is
    /// the only copy of its text is held by [`ShaleApp::hold_on_to_only_copy`].
    pub(crate) fn ensure_buffer(&mut self, rel: &Path) {
        self.hold_on_to_only_copy(rel);
        // a buffer without edits that is behind the index (the file was replaced since it
        // was loaded) takes the index text instead of showing a stale one
        if let (Some(doc), Some(v)) = (self.notes.get_mut(rel), self.vault.as_ref()) {
            if let Some(n) = v.notes.get(rel).filter(|n| !doc.dirty && !doc.holds_failed_text(n) && (doc.unreadable != n.unreadable || doc.base != crate::vault::Stamp::of(&n.text))) {
                let was = doc.base;
                doc.reload_dropping_edits(n.text.clone(), n.unreadable.clone());
                v.outside.taken(rel, was, doc.base);
            }
        }
        if !self.notes.contains_key(rel) {
            // red path links whose file name exists exactly once are fixed (LINK-012);
            // there is no buffer for this note yet, so nothing unsaved is in the way
            // (the fix writes the note: while the files are in use it is left for a later opening, SYNC-160; the window never waits)
            let tree = self.try_hold_sync_tree();
            let fixed = tree.as_ref().and_then(|tree| self.vault.as_mut().map(|v| v.auto_fix_links(tree, rel)));
            drop(tree);
            // a note that could not be read opens read-only, never as an empty note (DATA-008)
            let (text, unreadable) = self.vault.as_ref().and_then(|v| v.notes.get(rel)).map(|n| (n.text.clone(), n.unreadable.clone())).unwrap_or_default();
            self.notes.insert(rel.to_path_buf(), NoteDoc::loaded(text, unreadable));
            match fixed {
                Some(Ok(n)) if n > 0 => self.toast(format!("Fixed {n} link(s) whose note had moved")),
                Some(Err(e)) => self.toast(format!("Could not fix links: {e}")),
                _ => {}
            }
        }
    }

    /// Show an Obsidian canvas read-only (no question asked).
    pub fn open_canvas_read_only(&mut self, rel: &Path, new_tab: bool) {
        let Some(v) = self.vault.as_ref() else { return };
        let doc = match fsutil::read_to_string(v.abs(rel)) {
            Ok(text) => DrawingDoc::new(rel.to_path_buf(), &text),
            Err(e) => DrawingDoc::unreadable(rel.to_path_buf(), &e.to_string()),
        };
        self.drawings.insert(rel.to_path_buf(), doc);
        self.show_view(View::Drawing(rel.to_path_buf()), new_tab);
        self.remember_open_files();
    }

    /// Make `Name.excalidraw.md` next to the canvas `rel` and open it. The canvas is not changed.
    pub fn convert_canvas(&mut self, rel: &Path, new_tab: bool) -> Option<PathBuf> {
        // the drawing is a new file in the vault: the window only tries the lock (SYNC-152); busy, nothing is made and the canvas stays as it is
        let Some(tree) = self.try_hold_sync_tree() else {
            self.toast(crate::i18n::tr("templates-tree-busy"));
            return None;
        };
        let v = self.vault.as_mut()?;
        let made = fsutil::read_to_string(v.abs(rel)).map_err(|e| e.to_string()).and_then(|text| crate::drawing::canvas::converted_file(rel, &text)).and_then(|content| {
            let to = v.new_note_path_max(rel.parent().unwrap_or(Path::new("")), &crate::drawing::canvas::drawing_name_for(rel), fsutil::MADE_NAME_MAX);
            v.create_file(&tree, &to, &content).map_err(|e| e.to_string())
        });
        drop(tree);
        match made {
            Ok(to) => {
                self.toast_note(format!("Converted to “{}” (the canvas is unchanged)", rel_to_string(&to)), to.to_path_buf());
                // the canvas's read-only tab (if open) shows the new drawing instead
                if let Some(i) = self.tabbar.tabs.iter().position(|t| t.view.path() == Some(rel)) {
                    self.tabbar.active = i;
                    self.open(&to, false);
                } else {
                    self.open(&to, new_tab);
                }
                Some(to)
            }
            Err(e) => {
                self.toast(format!("Could not convert the canvas: {e}"));
                None
            }
        }
    }

    pub(crate) fn remember_open_files(&mut self) {
        if self.vault.is_none() {
            return;
        }
        self.vdata.state.panes = self.saved_panes();
        self.remember_folds();
        self.vdata.state.focused_pane = self.panes.focused;
        // (the tabs of the first pane stay where a Shale without panes reads them)
        self.vdata.state.tabs = self.vdata.state.panes.first().map(|p| p.tabs.clone()).unwrap_or_default();
    }

    /// Take the folds of the notes the editors showed into the vault state, and drop the ones of
    /// notes that are gone (EDIT-079). A note kept as it starts has no entry.
    fn remember_folds(&mut self) {
        let shown: Vec<(PathBuf, Option<Vec<crate::fold::Key>>)> = self.all_tabs().flat_map(|t| t.editor.fold.snapshot()).collect();
        for (rel, keys) in shown {
            match keys {
                Some(keys) => self.vdata.state.folds.insert(rel_to_string(&rel), keys),
                None => self.vdata.state.folds.remove(&rel_to_string(&rel)),
            };
        }
        if let Some(v) = self.vault.as_ref() {
            self.vdata.state.folds.retain(|k, _| v.file(Path::new(k)).is_some());
        }
    }

    /// The session state is written when something in it changed, looked at every 5 seconds: the
    /// cursor and scroll of a note change all the time and are not written at every frame (NAV-041).
    /// A failed write of the state is not told here (it is, at the next save of the config); the settings are written only when one was
    /// changed here (CFG-094), and what stops that is told once.
    ///
    /// The window wakes for it only when it has reason to think the state moved (PERF-021): a frame with input came
    /// between two looks, the vault was not looked at yet, or the last look found a change or was a frame with input. A frame without input (a
    /// retry of a held save, the result of a job) is no reason: what it may have moved is written by the next look,
    /// at the latest at the safety frame, and at exit.
    fn state_tick(&mut self, ctx: &egui::Context) {
        if self.vault.is_none() || !self.persist_config {
            return;
        }
        if crate::scheduler::now().saturating_duration_since(self.state_tick.0) < STATE_EVERY {
            let never_saved = self.state_tick.1.is_none() && !crate::vault::place::was_refused(&self.vdata.root);
            self.state_tick.2 |= never_saved || ctx.input(|i| !i.events.is_empty());
            return;
        }
        self.state_tick.0 = crate::scheduler::now();
        self.remember_open_files();
        let changed = self.state_tick.1.as_ref() != Some(&self.vdata.state);
        // a write that did not go through (the vault is away, DATA-050) is tried again at the next look, and asks for no frame of its own
        let mut unsaved = false;
        if changed || self.state_privacy_moved() {
            if self.save_vault_state().is_ok() {
                self.state_tick.1 = Some(self.vdata.state.clone());
            } else {
                unsaved = true;
            }
        }
        // the settings are written only when one was changed here, merged with what the file holds now (CFG-094); while a sync holds
        // the vault the change stays in memory and the next look tries again
        let mut waiting = false;
        match self.vdata.save_settings_unless_busy(&self.sync.tree) {
            Ok(crate::vault_state::SettingsSave::Busy) => waiting = true,
            Ok(_) => {}
            Err(e) => {
                waiting = true;
                self.toast(e);
            }
        }
        for notice in std::mem::take(&mut self.vdata.notices) {
            self.toast(notice);
        }
        // (whatever saved the settings, the file holds them now or not: asked here every look, and nothing is done while no note waits, #1549)
        self.settle_paperless_tokens();
        self.state_tick.2 = (changed && !unsaved) || waiting || ctx.input(|i| !i.events.is_empty());
    }

    pub fn current_path(&self) -> Option<PathBuf> {
        self.tabbar.tabs.get(self.tabbar.active).and_then(|t| t.view.path().map(|p| p.to_path_buf()))
    }

    pub fn current_folder(&self) -> PathBuf {
        self.current_path().and_then(|p| p.parent().map(|x| x.to_path_buf())).unwrap_or_default()
    }

    /// Follow a link: open the note if it exists, otherwise create it and open it.
    pub fn open_link(&mut self, target: &str, heading: Option<String>, from: Option<PathBuf>, new_tab: bool) {
        let Some(v) = self.vault.as_ref() else { return };
        if let Some(rel) = v.resolve(target, from.as_deref()) {
            self.open(&rel, new_tab);
            if let Some(h) = heading.filter(|h| !h.trim().is_empty()) {
                // a page of a diagram file an add-on opens (`[[x.drawio#Page]]`, EXT-388): its tab shows it
                if self.diagram_goto(&rel, &h) {
                    return;
                }
                // a line of a text file (`[[file.rs#L10]]`, LINK-026): its tab scrolls there; another part is ignored
                if self.vault.as_ref().and_then(|v| v.file(&rel)).is_some_and(|f| f.kind == FileKind::Text) {
                    if let Some(r) = crate::text_view::range::LineRange::parse(&h) {
                        self.text_tabs.entry(rel).or_default().scroll_to = Some(r.start - 1);
                    }
                    return;
                }
                let found = self.notes.get(&rel).and_then(|d| markdown::find_heading(&d.text, &h));
                match found {
                    Some(line) => self.goto_heading(&rel, line),
                    None => {
                        let name = self.vault.as_ref().and_then(|v| v.file(&rel)).map(|f| f.display_name()).unwrap_or_default();
                        let what = if h.trim_start().starts_with('^') { "block" } else { "heading" };
                        self.toast_note(format!("No {what} “{}” in {name}", h.trim()), rel.to_path_buf());
                    }
                }
            }
            return;
        }
        // a library link or a file link to a media file is opened by the system's program, and is never a note (MEDIA-017)
        if let Some(spot) = crate::media::outside::spot(target) {
            self.open_outside(spot);
            return;
        }
        let t = target.trim();
        if t.starts_with("./") || t.starts_with("../") {
            // a red `./` / `../` link creates the note where it points (LINK-010)
            let base = from.as_ref().and_then(|f| f.parent()).map(|p| p.to_path_buf()).unwrap_or_default();
            match vault::normalize_path(&base, t) {
                Some(p) if !p.is_empty() => {
                    let (folder, name) = match p.rsplit_once('/') {
                        Some((dir, name)) => (PathBuf::from(dir), name.to_string()),
                        None => (PathBuf::new(), p),
                    };
                    let made = self.create_note(&folder, &name, new_tab);
                    self.relink_red_link(from.as_deref(), t, made.as_deref());
                }
                _ => self.toast("This link points outside the vault"),
            }
            return;
        }
        let folder = if self.cfg.new_notes_next_to_current { from.as_ref().and_then(|f| f.parent()).map(|p| p.to_path_buf()).unwrap_or_default() } else { PathBuf::new() };
        let made = self.create_note(&folder, target, new_tab);
        self.relink_red_link(from.as_deref(), t, made.as_deref());
    }

    /// A red link in `from` to `target` made the note `made`; when the note got another name than
    /// the link says, a date prefix (CFG-043) or a portable name (VAULT-027), the links of `from`
    /// to that name are rewritten so they reach it.
    fn relink_red_link(&mut self, from: Option<&Path>, target: &str, made: Option<&Path>) -> Option<String> {
        let (from, made) = (from?, made?);
        let stem = self.vault.as_ref().and_then(|v| v.file(made)).map(|f| f.link_name.clone())?;
        let old_last = markdown::strip_md_ext(target.trim()).rsplit('/').next().unwrap_or_default();
        let new_last = stem.rsplit('/').next().unwrap_or(&stem).to_string();
        if new_last.eq_ignore_ascii_case(old_last) {
            return None;
        }
        if let Some(d) = self.drawings.get_mut(from).filter(|d| d.read_only.is_none() && d.error.is_none()) {
            return d.relink_text(target, &new_last).then_some(new_last);
        }
        let doc = self.notes.get_mut(from).filter(|d| d.unreadable.is_none())?;
        let text = markdown::relink_to(&doc.text, target, &new_last)?;
        doc.text = (text.clone()).into();
        doc.dirty = true;
        doc.last_edit = crate::scheduler::now();
        if let Some(v) = self.vault.as_mut() {
            v.set_note_text(from, &text);
        }
        Some(new_last)
    }

    /// The `[[` list's last entry, "＋ Create “name”" (EDIT-001): the link `[[name]]` is in `from`
    /// already; make the note now, named as a click on a red link names it (LINK-005: the folder,
    /// the date prefix, a portable name) and point the link at it. The note is not opened: the
    /// person goes on typing. `cursor` is the char index after the link; it moves with the longer
    /// link.
    pub fn create_linked_note(&mut self, name: &str, from: &Path, cursor: usize) {
        let name = name.trim();
        let folder = if self.cfg.new_notes_next_to_current { from.parent().map(|p| p.to_path_buf()).unwrap_or_default() } else { PathBuf::new() };
        let before: String = match self.drawings.get(from) {
            Some(d) => d.edited_text().unwrap_or_default().chars().take(cursor).collect(),
            None => self.notes.get(from).map(|d| d.text.chars().take(cursor).collect()).unwrap_or_default(),
        };
        let Some(made) = self.make_note(&folder, name, None) else { return };
        let Some(stem) = self.relink_red_link(Some(from), name, Some(&made)) else { return };
        if let Some(moved) = markdown::relink_to(&before, name, &stem) {
            if let Some(d) = self.drawings.get_mut(from) {
                d.set_text_cursor(moved.chars().count());
            } else if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active).filter(|t| t.view.path() == Some(from)) {
                tab.editor.pending_cursor = Some(moved.chars().count());
            }
        }
    }

    /// `name` (may have folders) with today's `YYMMDD_` in front of its last part, when the setting
    /// is on and the name has no date prefix yet (CFG-043).
    fn with_date_prefix(&self, name: &str) -> String {
        let name = name.trim();
        let (dir, file) = name.rsplit_once('/').map_or(("", name), |(d, f)| (d, f));
        if !self.cfg.date_prefix_new_notes || file.is_empty() || vault::date_prefix_of(file).is_some() {
            return name.to_string();
        }
        let prefixed = format!("{}{file}", vault::date_prefix_today());
        if name.contains('/') {
            format!("{dir}/{prefixed}")
        } else {
            prefixed
        }
    }

    pub fn create_note(&mut self, folder: &Path, typed: &str, new_tab: bool) -> Option<PathBuf> {
        self.create_note_with(folder, typed, new_tab, None)
    }

    /// [`ShaleApp::create_note`] with the text the note starts with (a note made from a template,
    /// TEX-074); without one, an empty note (a drawing: its empty scene).
    pub fn create_note_with(&mut self, folder: &Path, typed: &str, new_tab: bool, text: Option<&str>) -> Option<PathBuf> {
        self.create_note_as(folder, typed, new_tab, text, true)
    }

    /// [`ShaleApp::create_note_with`]; `prefix` false: the name is used as it is, without the date prefix of CFG-043 (a template's
    /// own `filename`, TPL-090).
    pub(crate) fn create_note_as(&mut self, folder: &Path, typed: &str, new_tab: bool, text: Option<&str>, prefix: bool) -> Option<PathBuf> {
        let rel = self.make_note_as(folder, typed, text, prefix)?;
        self.open(&rel, new_tab);
        if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active) {
            t.editor.request_focus = true;
        }
        Some(rel)
    }

    /// Make the note (or drawing) `typed` in `folder` as [`ShaleApp::create_note_with`] does, and
    /// say so, without opening it. `typed` may have folders (a red link, VAULT-018).
    fn make_note(&mut self, folder: &Path, typed: &str, text: Option<&str>) -> Option<PathBuf> {
        self.make_note_as(folder, typed, text, true)
    }

    /// [`ShaleApp::make_note`]; `prefix` false: no date prefix (TPL-090).
    pub(crate) fn make_note_as(&mut self, folder: &Path, typed: &str, text: Option<&str>, prefix: bool) -> Option<PathBuf> {
        let name = if prefix { self.with_date_prefix_in(folder, typed) } else { typed.trim().to_string() };
        self.vault.as_ref()?;
        let content = if let Some(text) = text {
            Some(text.to_string())
        } else if crate::drawing::excalidraw_md::is_plugin_file(Path::new(&name)) {
            Some(crate::drawing::excalidraw_md::new_file(&crate::drawing::Scene::default()))
        } else if crate::drawing::excalidraw_md::is_drawing_path(Path::new(&name)) {
            Some(crate::drawing::Scene::default().to_json())
        } else {
            None
        };
        let tree = self.hold_for_new_note()?;
        self.make_note_held(&tree, folder, typed, &name, content.as_deref())
    }

    /// The lock a new note is written under: the window only tries it (SYNC-160); busy, nothing is made and the person is told.
    pub(crate) fn hold_for_new_note(&mut self) -> Option<TreeGuard> {
        let tree = self.try_hold_sync_tree();
        if tree.is_none() {
            self.toast(crate::i18n::tr("templates-tree-busy"));
        }
        tree
    }

    /// Write the new note `name` (with its date prefix, `typed` is what the person typed) under `tree`, and say so.
    pub(crate) fn make_note_held(&mut self, tree: &TreeGuard, folder: &Path, typed: &str, name: &str, content: Option<&str>) -> Option<PathBuf> {
        let made = self.write_note(tree, |root| note_create::create_path(tree, root, folder, name, content));
        if let Ok(rel) = &made {
            // a note in an own address book has no date prefix and has `created:` (PPL-023)
            self.stamp_book_note(tree, rel);
        }
        self.say_made(made, typed)
    }

    /// Make the empty note `name` (empty: "Untitled", no `/` as a path, PAL-021) in `folder` through
    /// [`note_create::create`] (PAL-024), with the date prefix of CFG-043, and say so, without opening it.
    pub(crate) fn make_single_note(&mut self, folder: &Path, name: &str) -> Option<PathBuf> {
        let tree = self.hold_for_new_note()?;
        self.make_single_note_held(&tree, folder, name)
    }

    /// [`ShaleApp::make_single_note`] under `tree`.
    pub(crate) fn make_single_note_held(&mut self, tree: &TreeGuard, folder: &Path, name: &str) -> Option<PathBuf> {
        let typed = name.trim().replace('/', "-");
        let named = if typed.is_empty() && !self.cfg.date_prefix_new_notes { None } else { Some(self.with_date_prefix_in(folder, if typed.is_empty() { "Untitled" } else { &typed })) };
        let made = self.write_note(tree, |root| note_create::create(tree, root, folder, named.as_deref()));
        if let Ok(rel) = &made {
            self.stamp_book_note(tree, rel);
        }
        self.say_made(made, if typed.is_empty() { "Untitled" } else { &typed })
    }

    /// Run a creation of [`note_create`] in the open vault and let the vault see the new file.
    pub(crate) fn write_note(&mut self, tree: &TreeGuard, make: impl FnOnce(&Path) -> std::io::Result<PathBuf>) -> std::io::Result<PathBuf> {
        let Some(v) = self.vault.as_mut() else { return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no vault is open")) };
        tree.covers(&v.root)?;
        let rel = make(&v.root)?;
        v.rescan();
        Ok(rel)
    }

    /// The toast of a note just made (a typed name that had to change is told, VAULT-027) or of the error.
    fn say_made(&mut self, made: std::io::Result<PathBuf>, typed: &str) -> Option<PathBuf> {
        match made {
            Ok(rel) => {
                let shown = self.vault.as_ref().and_then(|v| v.file(&rel)).map(|f| f.display_name()).unwrap_or_default();
                let got = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let text = fsutil::portable_notice("Saved as", typed, &got, fsutil::TYPED_NAME_MAX).unwrap_or_else(|| format!("Created “{shown}”"));
                self.say(crate::messages::Message::new(text).open(crate::messages::Target::Note(rel.clone())));
                Some(rel)
            }
            Err(e) => {
                self.toast(format!("Could not create note: {e}"));
                None
            }
        }
    }

    /// The note the person makes with Ctrl+N or "New note": the folder's template when it has a rule (TPL-042), else an empty "Untitled"
    /// (numbered) made by [`note_create::create`] (PAL-027).
    pub fn new_untitled(&mut self, folder: &Path) {
        if self.new_note_by_rule(folder, "") {
            return;
        }
        if let Some(rel) = self.make_single_note(folder, "") {
            self.open_new_note(&rel, false);
        }
    }

    /// Open a note just made and put the cursor in it.
    pub(crate) fn open_new_note(&mut self, rel: &Path, new_tab: bool) {
        self.open(rel, new_tab);
        if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active) {
            t.editor.request_focus = true;
        }
    }

    pub fn new_drawing(&mut self, folder: &Path, embed_into: Option<PathBuf>) {
        let name = self.with_date_prefix("Drawing.excalidraw");
        let json = crate::drawing::Scene::default().to_json();
        let Some(tree) = self.hold_for_new_note() else { return };
        let made = self.write_note(&tree, |root| note_create::create_path(&tree, root, folder, &name, Some(json.as_str())));
        drop(tree);
        let rel = match made {
            Ok(rel) => rel,
            Err(e) => {
                self.toast(format!("Could not create drawing: {e}"));
                return;
            }
        };
        let Some(v) = self.vault.as_mut() else { return };
        let name = v.file(&rel).map(|f| f.link_name.clone()).unwrap_or_default();
        if let Some(note) = embed_into {
            if let Some(doc) = self.notes.get_mut(&note).filter(|d| d.unreadable.is_none()) {
                if !doc.text.ends_with('\n') && !doc.text.is_empty() {
                    doc.text.push('\n');
                }
                doc.text.push_str(&format!("![[{name}]]\n"));
                doc.dirty = true;
                doc.last_edit = crate::scheduler::now();
                let text = doc.text.clone();
                if let Some(v) = self.vault.as_mut() {
                    v.set_note_text(&note, &text);
                }
            }
        }
        self.open(&rel, false);
        if let Some(d) = self.drawings.get_mut(&rel) {
            d.ed.take_keys = true;
        }
    }

    /// Open `rel` with the heading on `line` at the top of the view, in the mode the tab is in:
    /// the cursor on the line in the editor, the reading view scrolled to it (LINK-015).
    pub fn goto_heading(&mut self, rel: &Path, line: usize) {
        self.open(rel, false);
        if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active).filter(|t| t.reading && t.view.path() == Some(rel)) {
            tab.reader_line = Some(line);
        } else {
            self.goto_line(rel, line);
            if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) {
                tab.editor.scroll_to_top = true;
            }
        }
    }

    pub fn goto_line(&mut self, rel: &Path, line: usize) {
        self.goto_match(rel, line, 0);
    }

    /// Open `rel` with the cursor at byte `col` of `line` (clamped to the line) and the keyboard
    /// in the editor.
    pub fn goto_match(&mut self, rel: &Path, line: usize, col: usize) {
        self.open(rel, false);
        if self.ask_diagram_page(rel, line) {
            return;
        }
        if let (Some(doc), Some(tab)) = (self.notes.get(rel), self.tabbar.tabs.get_mut(self.tabbar.active)) {
            let start = markdown::line_start_byte(&doc.text, line);
            let line_len = doc.text[start..].find('\n').unwrap_or(doc.text.len() - start);
            let mut byte = start + col.min(line_len);
            while !doc.text.is_char_boundary(byte) {
                byte -= 1;
            }
            tab.editor.pending_cursor = Some(markdown::byte_to_char(&doc.text, byte));
            tab.editor.landing.ask();
            tab.reading = false;
        }
    }

    /// The key `normal.toggle_task` (KEY-045): tick or untick the task on the cursor's line of the editor
    /// (vim normal mode), or the task row under the pointer in the reading view and the task list, as a
    /// click on its checkbox does (TASK-003). Without a task it says so.
    fn toggle_task_key(&mut self, ctx: &egui::Context, hovered: Option<(Option<PathBuf>, usize)>) {
        let Some(tab) = self.tabbar.tabs.get(self.tabbar.active) else { return };
        let editor = matches!((&tab.view, tab.reading), (View::Note(_), false));
        let listed = tab.view == View::Tasks;
        let (rel, offset) = match (&tab.view, tab.reading) {
            (View::Note(rel), false) => {
                let text = self.notes.get(rel).map(|d| d.text.as_str()).unwrap_or_default();
                let line = crate::editor_preview::line_of(text, markdown::char_to_byte(text, tab.editor.vim.cursor));
                (Some(rel.clone()), markdown::find_tasks(text).into_iter().find(|t| t.line == line).map(|t| t.check_offset))
            }
            (View::Note(rel), true) => (Some(rel.clone()), hovered.and_then(|(r, o)| r.is_none().then_some(o))),
            (View::Tasks, _) => hovered.and_then(|(r, o)| r.map(|r| (Some(r), Some(o)))).unwrap_or((None, None)),
            // the peek of a card of a board (BOARD-013): its editor, in vim normal mode, as a note in a tab
            (View::Boards, _) => match self.boards.peek.as_ref().filter(|p| p.editor.vim_normal_keys(ctx)) {
                Some(p) => {
                    let text = self.notes.get(&p.rel).map(|d| d.text.as_str()).unwrap_or_default();
                    let line = crate::editor_preview::line_of(text, markdown::char_to_byte(text, p.editor.vim.cursor));
                    (Some(p.rel.clone()), markdown::find_tasks(text).into_iter().find(|t| t.line == line).map(|t| t.check_offset))
                }
                None => (None, None),
            },
            _ => (None, None),
        };
        let (Some(rel), Some(offset)) = (rel, offset) else {
            if editor {
                self.tabbar.tabs[self.tabbar.active].editor.vim.message = Some("No task on this line".into());
            } else {
                self.toast("No task here: point at one");
            }
            return;
        };
        // one undo step of its own: the text of the note before and after (EDIT-021)
        if let Some(before) = self.notes.get(&rel).map(|d| d.text.clone()) {
            self.undo.of(&rel).checkpoint(&before);
        }
        if listed {
            self.tick_indexed(&rel, offset);
        } else {
            self.toggle_task(&rel, offset);
        }
        if let Some(after) = self.notes.get(&rel).map(|d| d.text.clone()) {
            self.undo.of(&rel).checkpoint(&after);
        }
    }

    /// Toggle a checkbox in any note (open buffer or file on disk).
    pub fn toggle_task(&mut self, rel: &Path, offset: usize) {
        self.change_note(rel, &|t| markdown::toggle_task_at(t, offset));
    }

    /// Change the text of any note, an open buffer (saved the normal way: atomic, with the conflict check)
    /// or the file on disk (only when it is what the index showed). `f` says whether it changed the text.
    fn change_note(&mut self, rel: &Path, f: &dyn Fn(&mut String) -> bool) -> bool {
        let Some(tree) = self.hold_sync_tree() else { return false };
        self.change_note_held(&tree, rel, f)
    }

    /// [`change_note`](Self::change_note) for a caller that holds the lock of the vault's files already (SYNC-160).
    pub(crate) fn change_note_held(&mut self, tree: &TreeGuard, rel: &Path, f: &dyn Fn(&mut String) -> bool) -> bool {
        if let Some(doc) = self.notes.get_mut(rel) {
            if doc.unreadable.is_some() {
                self.toast_note(format!("“{}” could not be read, so it is not changed", rel_to_string(rel)), rel.to_path_buf());
            } else if f(&mut doc.text) {
                doc.dirty = true;
                doc.last_edit = crate::scheduler::now();
                let text = doc.text.clone();
                if let Some(v) = self.vault.as_mut() {
                    v.set_note_text(rel, &text);
                }
                self.save_note(tree, rel);
                return true;
            }
        } else if let Some(v) = self.vault.as_mut() {
            // no buffer: the file as it is on disk now, and only if it is what the index showed
            let seen = v.notes.get(rel).map(|n| n.text.clone());
            let r = v.edit_note(tree, rel, |disk| {
                if Some(disk) != seen.as_deref() {
                    return None;
                }
                let mut t = disk.to_string();
                f(&mut t).then_some(t)
            });
            match r {
                Ok(changed) => return changed,
                Err(e) => self.toast_note(format!("Could not change “{}”: {e}", rel_to_string(rel)), rel.to_path_buf()),
            }
        }
        false
    }

    /// `[[Note#^` picked a block without an ID (LINK-009, #756): write ` ^id` at the end of its line in
    /// the note `note` (as a link in `from` names it), as one undo step when the note is open. A note
    /// that changed since the list was made is left alone and says so.
    fn add_block_id(&mut self, from: &Path, note: &str, line: usize, text: &str, id: &str) {
        let Some(rel) = self.vault.as_ref().and_then(|v| v.resolve(note, Some(from))) else { return };
        if let Some(before) = self.notes.get(&rel).map(|d| d.text.clone()) {
            self.undo.of(&rel).checkpoint(&before);
        }
        let done = self.change_note(&rel, &|t| match markdown::blocks::add_id(t, line, text, id) {
            Some(new) => {
                *t = new;
                true
            }
            None => false,
        });
        if let Some(after) = self.notes.get(&rel).map(|d| d.text.clone()) {
            self.undo.of(&rel).checkpoint(&after);
        }
        if !done {
            self.toast_note(format!("“{note}” changed: the block got no ID"), rel.to_path_buf());
        }
    }

    /// Save the buffer of the note `rel` now (DATA-003, DATA-008, DATA-009). A conflict with a
    /// change made by another program is saved as a copy and the buffer takes the other
    /// version; a failure keeps the buffer dirty, marks the tab and is shown once.
    pub fn save_note(&mut self, tree: &TreeGuard, rel: &Path) {
        // a note of an address book: what is on disk before the save says what really changed (PPL-044)
        let before = self.groups_before_save(rel);
        let outside = self.keep_outside_of_note(tree, rel);
        let (Some(v), Some(doc)) = (self.vault.as_mut(), self.notes.get_mut(rel)) else { return };
        if !doc.dirty {
            return;
        }
        let name = rel_to_string(rel);
        if doc.unreadable.is_some() {
            // not editable in the UI; if a buffer got edits anyway they are never written over the file
            doc.save_error = Some(format!("“{name}” could not be read, so it is never overwritten"));
            doc.retry.failed(doc.last_edit, crate::scheduler::now());
            return;
        }
        let msg = match v.save_buffer(tree, rel, &doc.text, doc.base) {
            Ok(Saved::Written(stamp)) => {
                doc.base = stamp;
                // the note as written: a save adds `created:` and `modified:` (VAULT-045, VAULT-046), and the buffer has them too. An entry that holds no text because Shale's
                // reading of the text failed (DATA-034) is no copy of it: the person's text stays in the buffer
                if let Some(n) = v.notes.get(rel).filter(|n| n.unreadable.is_none() && n.text != doc.text) {
                    self.undo.of(rel).rebase(&doc.text, &n.text);
                    doc.text = (n.text.clone()).into();
                }
                // the version is kept: the file of the undo history must not go on saying that it is not (DATA-047)
                if outside {
                    self.undo.of(rel).outside_kept();
                }
                doc.dirty = false;
                doc.save_error = None;
                doc.retry.clear();
                self.history.note_saved(rel);
                if let Some(before) = before {
                    self.history.groups.note_saved(rel, before, doc.text.to_string());
                }
                None
            }
            Ok(Saved::Conflict { copy, theirs }) => {
                let (text, unreadable) = match theirs {
                    // (their text may be one that Shale's reading fails on: it is shown as the scan shows it, DATA-034)
                    Ok(t) if v.notes.get(rel).is_some_and(|n| n.failed_on(crate::vault::Stamp::of(&t))) => (String::new(), v.notes.get(rel).and_then(|n| n.unreadable.clone())),
                    Ok(t) => (t, None),
                    Err(why) => (String::new(), Some(why)),
                };
                let was = doc.base;
                doc.reload_dropping_edits(text, unreadable);
                v.outside.taken(rel, was, doc.base);
                Some(conflict_message(&name, &rel_to_string(&copy)))
            }
            Err(e) => {
                let m = format!("Could not save “{name}”: {e}. Your changes are kept in the open note.");
                let first = doc.save_error.as_deref() != Some(m.as_str());
                doc.save_error = Some(m.clone());
                doc.retry.failed(doc.last_edit, crate::scheduler::now()); // try again in a moment, then later (PERF-025)
                (first && !crate::vault::place::is_gone(&e)).then_some(m).map(crate::messages::Message::new)
            }
        };
        if let Some(m) = msg {
            self.say(m);
        }
        self.tell_outside_copies();
        self.groups_saved(tree);
    }

    /// Like [`ShaleApp::save_note`], for an open drawing.
    pub fn save_drawing(&mut self, tree: &TreeGuard, rel: &Path) {
        if !self.drawings.get(rel).is_some_and(|d| d.dirty) {
            return;
        }
        // a drawing that several notes link to is not written before the question is answered (VAULT-063)
        if !self.guard_shared_edit(rel) {
            if let Some(d) = self.drawings.get_mut(rel) {
                d.retry.failed(d.last_edit, crate::scheduler::now());
            }
            return;
        }
        self.keep_outside_in_history(tree, rel);
        let (Some(v), Some(d)) = (self.vault.as_mut(), self.drawings.get_mut(rel)) else { return };
        if !d.dirty {
            return;
        }
        let name = rel_to_string(rel);
        let msg = match d.text_to_save().map_err(io::Error::other).and_then(|text| v.save_checked(tree, rel, &text, d.base)) {
            Ok(Saved::Written(stamp)) => {
                d.base = stamp;
                d.dirty = false;
                d.save_error = None;
                d.retry.clear();
                self.scenes.put(rel, d.scene_as_closed().into_owned());
                self.history.note_saved(rel);
                None
            }
            Ok(Saved::Conflict { copy, theirs }) => {
                let was = d.base;
                *d = match theirs {
                    Ok(t) => DrawingDoc::new(rel.to_path_buf(), &t),
                    Err(why) => DrawingDoc::unreadable(rel.to_path_buf(), &why),
                };
                v.outside.taken(rel, was, d.base);
                self.scenes.put(rel, d.scene.clone());
                Some(conflict_message(&name, &rel_to_string(&copy)))
            }
            Err(e) => {
                let m = format!("Could not save “{name}”: {e}. Your changes are kept in the open drawing.");
                let first = d.save_error.as_deref() != Some(m.as_str());
                d.save_error = Some(m.clone());
                d.retry.failed(d.last_edit, crate::scheduler::now());
                // (a vault folder that is gone has one message of its own for all buffers, DATA-050)
                (first && !crate::vault::place::is_gone(&e)).then_some(m).map(crate::messages::Message::new)
            }
        };
        if let Some(m) = msg {
            self.say(m);
        }
        self.tell_outside_copies();
    }

    /// Save every open buffer now. `Err`: some text is still only in memory (the files were busy, or a save failed); whoever reads, sends, converts, moves or
    /// replaces the vault's files next must not go on then (DATA-039).
    pub(crate) fn flush_all(&mut self) -> Result<(), Unsaved> {
        // after the wait limit nothing is saved into the merge: the buffers stay dirty. A move of the source folders that ended is followed first: the
        // paths are read from the buffers afterwards, so they are saved at the new places (#1372)
        let tree = self.hold_sync_tree_following();
        if let Some(tree) = &tree {
            tree.own_save();
            self.flush_dirty(tree);
            // (whoever asks for every buffer on disk is about to use the files: a held group note is compared now, PPL-073)
            self.groups_typing_over(tree, true);
        }
        let files = self.dirty_buffers();
        if files.is_empty() {
            Ok(())
        } else {
            Err(Unsaved { busy: tree.is_none(), files })
        }
    }

    /// Before the vault files `files` are sent somewhere: text of one of them that is only in memory is saved first. `Err`: it could not be saved, in words;
    /// nothing is sent then (DATA-039, DATA-041). Never waits for the lock of the files.
    pub(crate) fn save_before_send(&mut self, files: &[PathBuf]) -> Result<(), String> {
        if !files.iter().any(|f| self.is_dirty_at(f)) {
            return Ok(());
        }
        if self.unsaved_while_busy() {
            return Err(crate::i18n::tr("flush-busy"));
        }
        // a buffer of another file that could not be saved does not hold this send back
        let _ = self.flush_all();
        match files.iter().find(|f| self.is_dirty_at(f)) {
            Some(f) => Err(crate::i18n::tr_args("flush-failed", &[("name", &crate::vault::rel_to_string(f))])),
            None => Ok(()),
        }
    }

    /// Unsaved text exists and the lock on the files is taken: a start that would be tried again waits, without blocking the window for the wait limit (DATA-039).
    pub(crate) fn unsaved_while_busy(&self) -> bool {
        !self.dirty_buffers().is_empty() && self.sync.tree.try_hold().is_none()
    }

    /// Save every dirty buffer; the caller holds the tree lock.
    fn flush_dirty(&mut self, tree: &TreeGuard) {
        self.flush_buffers(tree);
    }

    fn autosave(&mut self) {
        // first of all, before the tree lock: every open buffer is looked at, so that "since when is something unsaved" is known for whatever
        // set `dirty` and `last_edit`, and a held tree does not hide the first edit (DATA-001)
        self.look_at_buffers();
        self.drop_safety_copies();
        // never save into the middle of a git merge (SYNC-013): the lock is held for the saves, and while the sync or the move has it the buffers stay
        // dirty and this frame saves nothing; a move that has ended is followed without waiting, and the next frame saves (#1372)
        // with a buffer that waits, the sync's release of the tree wakes the window (PERF-027): the save does not wait for the backoff
        let wake = self.ctx.clone().filter(|_| self.autosave_due().is_some());
        let Some(tree) = self.try_hold_sync_tree_or_wake(wake) else { return };
        // every frame, and only the open texts: no reader has to start again for it (DATA-040)
        tree.own_save();
        let (now, wait, limit) = (crate::scheduler::now(), autosave_wait(), autosave_limit());
        let notes: Vec<PathBuf> = self.notes.iter().filter(|(_, d)| d.dirty && now >= d.retry.due(d.last_edit, wait, limit)).map(|(r, _)| r.clone()).collect();
        for rel in notes {
            self.save_note(&tree, &rel);
        }
        let drawings: Vec<PathBuf> = self.drawings.iter().filter(|(_, d)| d.dirty && now >= drawing_due(d, wait, limit)).map(|(r, _)| r.clone()).collect();
        for rel in drawings {
            self.save_drawing(&tree, &rel);
        }
        self.autosave_texts(&tree, now, wait, limit);
        self.autosave_diagrams(&tree, now, wait, limit);
    }

    /// Every open note, drawing and text file says since when it has unsaved edits (see [`crate::scheduler::Retry::look`]).
    fn look_at_buffers(&mut self) {
        for d in self.notes.values_mut() {
            d.retry.look(d.dirty, d.last_edit);
        }
        for d in self.drawings.values_mut() {
            d.retry.look(d.dirty, d.last_edit);
        }
        self.look_at_texts();
        self.look_at_diagrams();
    }

    /// When the first buffer that is not saved is due: `autosave_wait()` after its last edit, or at the latest `autosave_limit()` after the first
    /// edit that is not saved (PERF-021).
    pub(crate) fn autosave_due(&self) -> Option<Instant> {
        let (wait, limit) = (autosave_wait(), autosave_limit());
        let notes = self.notes.values().filter(|d| d.dirty).map(|d| d.retry.due(d.last_edit, wait, limit));
        let diagrams = self.diagram_tabs.due(wait, limit).map(|(_, at)| at);
        notes.chain(self.drawings.values().filter(|d| d.dirty).map(|d| drawing_due(d, wait, limit))).chain(self.texts_due(wait, limit)).chain(diagrams).min()
    }

    /// What is told when a move or rename of `rel` to `to` took notes of a source type out of the addons folder: they stay
    /// private by their type (ADDON-025). Empty when nothing of the kind happened.
    fn left_addons_notice(&self, rel: &Path, to: &Path) -> String {
        let Some(v) = self.vault.as_ref() else { return String::new() };
        let Ok(addons) = crate::addons::path::check_addons_name(&self.vdata.settings.addons_folder) else { return String::new() };
        let notes: Vec<(PathBuf, String)> = v.notes.iter().filter(|(p, _)| p.starts_with(to)).map(|(p, n)| (p.clone(), n.text.clone())).collect();
        crate::addons::moved_out::notice(&rel_to_string(addons.as_path()), rel, to, &notes).map_or_else(String::new, |m| format!(". {m}"))
    }

    /// The vault path `rel` gets when the user types `new_name`: one name, in the same folder
    /// (VAULT-018), made portable, with the extension of a note or drawing kept.
    fn renamed_path(&self, rel: &Path, new_name: &str) -> Result<PathBuf, String> {
        let v = self.vault.as_ref().ok_or("no vault")?;
        let new_name = VaultPath::name(new_name).map_err(|e| e.to_string())?;
        let file_name = match v.file(rel).map(|f| f.kind) {
            Some(FileKind::Note) => format!("{}.md", markdown::strip_md_ext(&new_name)),
            Some(FileKind::Drawing) => {
                // keep the format: an Obsidian `.excalidraw.md` drawing or `.canvas` stays one
                let stem = crate::drawing::excalidraw_md::drawing_stem(&new_name);
                if crate::drawing::excalidraw_md::is_plugin_file(rel) {
                    format!("{stem}.excalidraw.md")
                } else if crate::drawing::canvas::is_canvas_path(rel) {
                    format!("{stem}.canvas")
                } else {
                    format!("{stem}.excalidraw")
                }
            }
            _ => new_name,
        };
        let parent = VaultPath::new(rel.parent().unwrap_or(Path::new(""))).map_err(|e| e.to_string())?;
        Ok(parent.join_name(&file_name).map_err(|e| e.to_string())?.into_path_buf())
    }

    /// Rename or move `rel` to `to` the way VAULT-016 says: links elsewhere are rewritten (when the
    /// setting is on), open buffers and tabs follow. Returns what happened to links and the notes
    /// that could not be updated. No toast: the callers tell.
    #[cfg(test)]
    pub(crate) fn rename_path(&mut self, rel: &Path, to: &Path) -> Result<MovedLinks, String> {
        Ok(self.rename_path_as(rel, to, false)?.0)
    }

    /// The rename on the window's thread; with `addons_folder` the move is the one of the addons folder, and its journal is returned to be
    /// removed once the setting is saved (ADDON-008).
    pub(super) fn rename_path_as(&mut self, rel: &Path, to: &Path, addons_folder: bool) -> Result<(MovedLinks, Option<PathBuf>), String> {
        let tree = self.hold_sync_tree().ok_or("The sync is still changing files in the vault; try again in a moment")?;
        self.flush_dirty(&tree);
        let update_links = self.cfg.update_links_on_rename;
        let books = self.vdata.settings.book_folders();
        let v = self.vault.as_mut().ok_or("no vault")?;
        let is_dir = v.abs(rel).is_dir();
        let base = move_journal::default_base();
        let (changed, journal) =
            if addons_folder { v.rename_addons_folder(&tree, &base, &books, rel, to, update_links).map_err(|e| e.to_string())? } else { (v.rename_journaled(&tree, &base, &books, rel, to, update_links).map_err(|e| e.to_string())?, None) };
        tree.moved();
        let failed = v.failed_rewrites.clone();
        let failed = self.follow_move(Some(&tree), rel, to, is_dir, &changed.changed, failed);
        Ok(((changed, failed), journal))
    }

    /// Finish what a rename or move that was interrupted had planned (VAULT-075). Before the first sync of the vault, under its lock;
    /// when the lock is not to be had, the journals stay for the next time the vault is opened.
    fn recover_moves(&mut self) {
        let base = move_journal::default_base();
        if !self.vault.as_ref().is_some_and(|v| !move_journal::journals(&base, &v.root).is_empty()) {
            return;
        }
        let Some(tree) = self.hold_sync_tree() else {
            self.move_job.unsettled = true;
            return;
        };
        let Some(v) = self.vault.as_mut() else { return };
        let data = &mut self.vdata;
        let done = v.recover_moves_with(&tree, &base, &mut |from, to| addons_move::follow_folder(data, &tree, from, to));
        if !done.rewritten.is_empty() {
            tree.moved();
        }
        for notice in done.notices {
            self.say(notice.said());
        }
    }

    /// Create the folder `name` (may be nested: `a/b`) inside `parent`. The result always stays
    /// inside the vault (VAULT-018).
    pub fn create_folder(&mut self, parent: &Path, name: &str) -> Result<PathBuf, String> {
        // a typed name is relative to `parent`: a full path (`/tmp/x`, `\\server\x`) is refused
        // with a message, like `C:\x`, never read as a path inside the vault (VAULT-018)
        if name.trim_start().starts_with(['/', '\\']) {
            return Err(crate::vault_path::PathError::Absolute.to_string());
        }
        let rel = VaultPath::new(parent).and_then(|p| p.join(name)).map_err(|e| e.to_string())?;
        if rel.as_path().as_os_str().is_empty() {
            return Err("The name can't be empty".into());
        }
        // the window only tries the lock (SYNC-160); busy, no folder is made and the dialog keeps the name
        let tree = self.try_hold_sync_tree().ok_or_else(|| crate::i18n::tr("templates-tree-busy"))?;
        let v = self.vault.as_mut().ok_or("no vault")?;
        v.create_folder(&tree, &rel).map_err(|e| e.to_string())?;
        let got = rel.as_path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(m) = fsutil::portable_notice("Saved as", &name.replace('\\', "/"), &got, fsutil::TYPED_NAME_MAX) {
            self.toast(m);
        }
        Ok(rel.into_path_buf())
    }

    /// Point the red links `target` in `note` at the file `to` ("Fix link", LINK-012).
    pub fn fix_link(&mut self, note: &Path, target: &str, to: &Path) {
        let Some(tree) = self.hold_sync_tree() else { return };
        self.flush_dirty(&tree);
        let Some(v) = self.vault.as_mut() else { return };
        match v.fix_link(&tree, note, target, to) {
            Ok(n) => {
                self.reload_buffer(note);
                let shown = markdown::strip_md_ext(&rel_to_string(to)).to_string();
                self.toast_note(if n > 0 { format!("The link now points to “{shown}”") } else { "Nothing to fix".to_string() }, to.to_path_buf());
            }
            Err(e) => self.toast(format!("Could not fix the link: {e}")),
        }
    }

    /// The notes whose links a rename could not rewrite, with the reason: a note that still holds
    /// unsaved edits (its save failed before the rename, VAULT-042) was not changed on disk by
    /// another program, its buffer is simply newer than the file, so it says so (VAULT-016).
    fn rewrite_reasons(&self, failed: Vec<(PathBuf, String)>) -> Vec<(PathBuf, String)> {
        failed
            .into_iter()
            .map(|(p, why)| {
                let unsaved = self.is_dirty_at(&p);
                if unsaved {
                    (p, "its unsaved changes could not be saved before the rename, so the file was left as it is".to_string())
                } else {
                    (p, why)
                }
            })
            .collect()
    }

    /// After a file or folder moved from `rel` to `to`: open notes, drawings and tabs follow it,
    /// and open notes whose text changed on disk (updated links) are reloaded.
    fn after_move(&mut self, rel: &Path, to: &Path, is_dir: bool, changed: &[PathBuf]) {
        // a capture window that is open follows the move (TPL-098)
        self.capture_follow.record(rel, to, is_dir);
        let remap = |p: &Path| moved_path(rel, to, is_dir, p);
        let to = to.to_path_buf();
        if let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) {
            self.toasts.moved(&root, remap);
        }
        // a drop that is still being read goes where its folder and note are now (VAULT-077)
        self.drag.moved(&remap);
        // move open buffers and tabs
        self.undo.moved(remap);
        // the folds of the moved notes follow (EDIT-079)
        for t in self.all_tabs_mut() {
            t.editor.fold.moved(remap);
            t.editor.note_moved(&remap);
        }
        // (asked first: the folds of a note that does not move stay, #1397; a stale entry at a target is replaced)
        let folds = &mut self.vdata.state.folds;
        let moves: Vec<(String, String)> = folds.keys().filter_map(|k| remap(Path::new(k)).map(|nk| (k.clone(), rel_to_string(&nk)))).collect();
        let taken: Vec<(String, Vec<crate::fold::Key>)> = moves.into_iter().filter_map(|(k, nk)| folds.remove(&k).map(|v| (nk, v))).collect();
        folds.extend(taken);
        // the notes the graphs leave out follow the move (LINK-030)
        crate::graph::left_out::moved(&mut self.vdata.settings.graph_left_out, remap);
        // the automatic colours of the people follow the move (PPL-008)
        self.person_colours.moved(remap);
        // the chosen views of bases and the folds of query blocks follow the move (QUERY-055)
        crate::bases::tab::moved(&mut self.base_tabs, remap);
        self.ctx.iter().for_each(|ctx| crate::query_block::ui::moved(ctx, remap));
        self.move_buffers(&remap);
        self.follow_waiting_work(&remap);
        for t in self.all_tabs_mut() {
            for view in std::iter::once(&mut t.view).chain(t.back.iter_mut()).chain(t.fwd.iter_mut()) {
                match view {
                    View::Note(p) | View::Drawing(p) | View::Base(p) | View::Text(p) | View::Diagram(p) => {
                        if let Some(np) = remap(p) {
                            *p = np;
                        }
                    }
                    _ => {}
                }
            }
            t.title_for = None;
        }
        // the notes and drawings whose links were rewritten show the file as it is now, unless they hold unsaved edits (#1372)
        for c in changed {
            self.reload_buffer(c);
        }
        // open folders in the file list move along
        let exp: Vec<PathBuf> = self.tree.expanded.iter().cloned().collect();
        for e in exp {
            if let Ok(rest) = e.strip_prefix(rel) {
                self.tree.expanded.remove(&e);
                self.tree.expanded.insert(to.join(rest));
            }
        }
        self.history_renamed(rel, &to, changed);
    }

    /// A drop of the file list: move `from` into the folder `into`, and say so when it did not work.
    fn move_action(&mut self, from: &Path, into: &Path) {
        if let Err(e) = self.start_move(from, into) {
            self.toast(format!("Could not move: {e}"));
        }
    }

    /// Whether "Restore last deleted" has something to restore: an item this session moved to
    /// the trash that is still there.
    pub fn can_restore_trashed(&self) -> bool {
        let Some(v) = self.vault.as_ref() else { return false };
        self.trashed.iter().any(|t| std::fs::symlink_metadata(v.abs(t)).is_ok())
    }

    /// Open the note before (-1) or after (+1) the current one in the file list (same folder,
    /// the list's sort order), in the same tab.
    /// Put the keyboard into the left sidebar (Ctrl+0, Ctrl+Shift+E): browse the file list with
    /// the open note selected, or type in the search box.
    pub fn focus_sidebar(&mut self, ctx: &egui::Context) {
        self.show_left_view(self.side.left);
        if let Some(f) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(f));
        }
        match self.side.left {
            LeftPanel::Files => {
                let cur = self.current_path();
                // the open note's folders open, so it can be selected
                let mut p = cur.as_deref().and_then(|c| c.parent());
                while let Some(d) = p.filter(|d| !d.as_os_str().is_empty()) {
                    self.tree.expanded.insert(d.to_path_buf());
                    p = d.parent();
                }
                let rows = self.visible_tree_rows();
                self.tree.sel = cur.filter(|c| rows.iter().any(|(r, _)| r == c)).or_else(|| rows.first().map(|(r, _)| r.clone()));
                self.tree.scroll = true;
            }
            LeftPanel::Search => self.search.focus = true,
            LeftPanel::Tags => self.side.focus_tags = true,
        }
    }

    /// Focus pane `i` and put the keyboard into the editor of its open note (Ctrl+H / Ctrl+L
    /// between panes, NAV-011).
    pub(crate) fn focus_pane_keyboard(&mut self, i: usize) {
        self.focus_pane(i);
        self.focus_editor();
    }

    /// After a button or key that only changes what the window shows: the editor of the open note has the
    /// keyboard again, with the cursor and selection where they were (EDIT-042). Nothing in the reading
    /// view or another view, which have no editor to give it to.
    pub(crate) fn focus_editor_if_note(&mut self) {
        if self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| matches!(t.view, View::Note(_)) && !t.reading) {
            self.focus_editor();
        }
    }

    /// The edit / reading view button and its keys (Ctrl+E, KEY-015).
    pub(crate) fn toggle_reading_view(&mut self) {
        if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active) {
            t.reading = !t.reading;
        }
        self.focus_editor_if_note();
    }

    /// The Markdown preview button and its key (KEY-015).
    pub(crate) fn toggle_live_preview(&mut self) {
        self.cfg.live_preview = !self.cfg.live_preview;
        self.save_config();
        self.focus_editor_if_note();
    }

    pub(crate) fn toggle_left_sidebar(&mut self) {
        self.cfg.show_left = !self.cfg.show_left;
        self.focus_editor_if_note();
    }

    pub(crate) fn toggle_right_sidebar(&mut self) {
        self.cfg.show_right = !self.cfg.show_right;
        self.focus_editor_if_note();
    }

    /// Do the keys of the note view (KEY-014) count now: the focused pane shows a note, no dialog or link
    /// preview is open, and the keyboard is in its text or in no text field.
    fn note_keys_active(&self, ctx: &egui::Context) -> bool {
        let Some(tab) = self.tabbar.tabs.get(self.tabbar.active) else { return false };
        let View::Note(rel) = &tab.view else { return false };
        self.modal.is_none() && self.link_preview.open.is_none() && self.notes.contains_key(rel) && (tab.editor.owns_keyboard(ctx) || tab.editor.find_field_focused(ctx))
    }

    /// Do the keys of the scope Editor count now (KEY-051): the focused pane shows a note in the editor (not the reading
    /// view) that can be changed, no dialog is open, and the editor has the keyboard: its text box, vim-lite normal mode or a
    /// field of the find bar. Not while a list or the sidebar has the keyboard.
    pub(crate) fn editor_keys_active(&self, ctx: &egui::Context) -> bool {
        let Some(tab) = self.tabbar.tabs.get(self.tabbar.active) else { return false };
        let View::Note(rel) = &tab.view else { return false };
        let has_keyboard = ctx.memory(|m| m.has_focus(tab.editor.id)) || tab.editor.find_field_focused(ctx);
        !tab.reading && has_keyboard && self.tree.sel.is_none() && self.search.sel.is_none() && self.notes.get(rel).is_some_and(|d| d.unreadable.is_none()) && self.note_keys_active(ctx)
    }

    /// An Alt key of a button of the note view: the same as a click on that button; a button that is not
    /// there (the toolbar in the reading view, the preview button there) or greyed out does nothing (KEY-015).
    fn note_key(&mut self, ctx: &egui::Context, a: KeyAction) {
        let active = self.tabbar.active;
        // a key that does something to the note or leaves it closes the list of the Insert key first (EDIT-492)
        if !a.opens_key_list() {
            if let Some(t) = self.tabbar.tabs.get_mut(active) {
                t.editor.close_insert_keys();
            }
        }
        let Some(tab) = self.tabbar.tabs.get(active) else { return };
        let (View::Note(rel), reading, tab_id) = (&tab.view, tab.reading, tab.id) else { return };
        let bar = self.cfg.format_toolbar && !reading && self.notes.get(rel).is_some_and(|d| d.unreadable.is_none());
        // a field of the find bar has the keyboard: only the keys of find act, never the buttons of the note behind it (EDIT-140)
        let find_key = matches!(a, KeyAction::NoteFind | KeyAction::NoteReplace | KeyAction::NoteFindNext | KeyAction::NoteFindPrev);
        if !find_key && tab.editor.find_field_focused(ctx) {
            return;
        }
        match a {
            KeyAction::NoteFind if !reading => {
                let text = self.notes.get(rel).map(|d| d.text.clone()).unwrap_or_default();
                self.tabbar.tabs[active].editor.open_find(ctx, &text);
            }
            KeyAction::NoteFind => self.tabbar.tabs[active].editor.open_find_reading(ctx),
            KeyAction::NoteReplace if !reading => {
                let text = self.notes.get(rel).map(|d| d.text.clone()).unwrap_or_default();
                self.tabbar.tabs[active].editor.open_replace(ctx, &text);
            }
            KeyAction::NoteFindNext | KeyAction::NoteFindPrev => self.tabbar.tabs[active].editor.find_step(ctx, a == KeyAction::NoteFindNext),
            KeyAction::NoteReading => self.toggle_reading_view(),
            KeyAction::NotePreview if !reading => self.toggle_live_preview(),
            KeyAction::NoteNewTab => self.tabbar.new_tab(View::Empty),
            KeyAction::NoteOpenSource => self.open_note_source(),
            KeyAction::NoteTurnIntoNote | KeyAction::NoteChangeType | KeyAction::NoteGroup => self.note_entry_key(ctx, a),
            KeyAction::NoteSinkCheck => {
                let rel = rel.clone();
                self.sink_note_act(crate::app::sink_note_bar::Act::Check, &rel);
            }
            KeyAction::NoteSinkOpen => {
                let rel = rel.clone();
                self.sink_note_act(crate::app::sink_note_bar::Act::Open, &rel);
            }
            KeyAction::NoteSinkCookie => {
                let rel = rel.clone();
                self.sink_note_act(crate::app::sink_note_bar::Act::Cookie, &rel);
            }
            KeyAction::NoteMenu => {
                ctx.data_mut(|d| d.insert_temp(egui::Id::unique(("note-menu-key", tab_id)), true));
                ctx.request_repaint();
            }
            // fold all and unfold all work in the reading view too; the others act on the cursor, which it has not (EDIT-098)
            KeyAction::NoteFoldAll | KeyAction::NoteUnfoldAll => {
                use crate::fold::FoldCmd;
                self.tabbar.tabs[active].editor.key_fold(if a == KeyAction::NoteFoldAll { FoldCmd::FoldAll } else { FoldCmd::UnfoldAll });
            }
            KeyAction::NoteFold | KeyAction::NoteUnfold if !reading => {
                use crate::fold::FoldCmd;
                self.tabbar.tabs[active].editor.key_fold(if a == KeyAction::NoteFold { FoldCmd::Fold } else { FoldCmd::Unfold });
            }
            KeyAction::NoteCopyCode if !reading => self.tabbar.tabs[active].editor.key_copy_code(),
            KeyAction::NotePasteMarkdown if !reading => self.tabbar.tabs[active].editor.key_paste_markdown(),
            KeyAction::NoteFollowLink if !reading => self.follow_link_key(ctx),
            // the main part of a colour button applies its current colour, the ▾ opens the palette (EDIT-054)
            KeyAction::NoteHighlightColour if bar => self.tabbar.tabs[active].editor.key_colour(true),
            KeyAction::NoteFontColour if bar => self.tabbar.tabs[active].editor.key_colour(false),
            KeyAction::NoteHighlightPalette if bar => self.tabbar.tabs[active].editor.key_menu(crate::format_bar::Menu::Highlight),
            KeyAction::NoteFontPalette if bar => self.tabbar.tabs[active].editor.key_menu(crate::format_bar::Menu::Font),
            KeyAction::NoteHeading if bar => self.tabbar.tabs[active].editor.key_menu(crate::format_bar::Menu::Heading),
            KeyAction::NoteCallout if bar => self.tabbar.tabs[active].editor.key_menu(crate::format_bar::Menu::Callout),
            // the buttons of the thesis bar, and the key that shows it (EDIT-130, EDIT-150)
            KeyAction::NoteInsertMenu | KeyAction::NoteLinkMenu if !reading => self.tabbar.tabs[active].editor.key_insert_menu(a == KeyAction::NoteLinkMenu),
            KeyAction::NoteThesisBar => self.toggle_thesis_bar(),
            a if a.is_thesis_button() => self.thesis_key(a),
            _ => {
                if let Some(cmd) = crate::note_entries::cmd_of(a).filter(|_| bar) {
                    self.tabbar.tabs[active].editor.key_format(cmd);
                }
            }
        }
        ctx.request_repaint();
    }

    /// The keyboard goes to the first view of the right sidebar, which is shown if it was hidden (NAV-011).
    fn focus_right_sidebar(&mut self) {
        self.tree.sel = None;
        self.search.sel = None;
        self.cfg.show_right = true;
        self.side.focus_right = true;
    }

    /// Put the keyboard back into the editor of the open note (Ctrl+L).
    pub fn focus_editor(&mut self) {
        self.tree.sel = None;
        self.search.sel = None;
        if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active) {
            t.editor.request_focus = true;
            // a graph has no editor: its picture takes the keyboard (LINK-089)
            if let View::Graph(id) = &t.view {
                if let Some(g) = self.graphs.view_mut(id) {
                    g.take_keyboard();
                }
            }
        }
    }

    /// Show `day` in the calendar (EDIT-108): the panel of the sidebar when a view has it (the sidebar
    /// is shown), else the calendar tab; its month grid selects the day.
    pub fn open_calendar_day(&mut self, day: i64) {
        let side = self.side.layout.show_panel(RightPanel::CALENDAR);
        let view = if side { &mut self.cal.side } else { &mut self.cal.main };
        view.mode = crate::calendar::ui::Mode::Month;
        view.anchor = day;
        view.selected = day;
        if side {
            self.cfg.show_right = true;
        } else {
            self.show_view(View::calendar(), false);
        }
    }

    /// Show an event of the sidebar's Calendar pane in the Calendar tab (LAY-033): the tab is
    /// opened when there is none, shows the month of the event with its day selected and its
    /// details popup open.
    pub fn open_calendar_event(&mut self, occ: crate::calendar::store::Occ) {
        let day = occ.start_day();
        self.show_view(View::calendar(), false);
        let view = &mut self.cal.main;
        view.mode = crate::calendar::ui::Mode::Month;
        view.anchor = day;
        view.selected = day;
        let at = self.ctx.as_ref().map(|c| c.content_rect().center()).unwrap_or_default();
        view.open_popup(occ, at);
    }

    /// Do what the calendar panel asked for.
    pub fn calendar_action(&mut self, a: crate::calendar::ui::CalAction) {
        use crate::calendar::ui::CalAction;
        match a {
            CalAction::Settings => self.open_calendar_settings(),
            CalAction::OpenUrl(url) => {
                if let Err(e) = crate::opener::open_url(&url) {
                    self.toast(e);
                }
            }
            CalAction::OpenLarge => self.show_view(View::calendar(), false),
            CalAction::OpenNote(rel) => self.open(&rel, true),
            CalAction::Import(occ) => {
                if let Some(drag) = crate::calendar::ui::CalDrag::new(&self.calendar, &occ) {
                    self.import_calendar_event(&drag, None);
                }
            }
            CalAction::Reschedule { occ, start, end, scope } => {
                let Some(sid) = self.calendar.sources.get(occ.source).map(|s| s.id.clone()) else { return };
                match self.calendar.reschedule(&sid, &occ, start, end, scope, self.ctx.clone()) {
                    Ok(job) => self.cal.jobs.push((job, sid)),
                    Err(e) => self.toast(format!("Could not move the event: {e}")),
                }
            }
            CalAction::Undo => match self.calendar.undo_last(self.ctx.clone()) {
                Ok((job, sid)) => self.cal.jobs.push((job, sid)),
                Err(e) => self.toast(e),
            },
            CalAction::Notice(m) => self.toast(m),
            CalAction::NewEventAt(start) => match self.event_calendar(None) {
                Some(id) => {
                    let mut d = crate::calendar::dialog::EventDialog::new_at(id, start);
                    d.week_monday = self.cfg.calendar.week_starts_monday;
                    self.open_modal(Modal::event(d));
                }
                None => self.open_calendar_settings(),
            },
            CalAction::Edit(occ) => {
                let found = self.calendar.sources.get(occ.source).map(|s| s.id.clone()).zip(self.calendar.event(&occ).cloned());
                if let Some((sid, ev)) = found {
                    // "all repeats" asked on a changed single date: the series itself is edited
                    let series = self.calendar.events.get(&sid).and_then(|v| v.iter().find(|x| x.uid == ev.uid && x.recurrence_id.is_none())).cloned();
                    let ev = if ev.recurrence_id.is_some() { series.unwrap_or(ev) } else { ev };
                    let mut d = crate::calendar::dialog::EventDialog::edit(sid, ev);
                    d.week_monday = self.cfg.calendar.week_starts_monday;
                    self.open_modal(Modal::event(d));
                }
            }
            CalAction::EditOne(occ) => {
                let found = self.calendar.sources.get(occ.source).map(|s| s.id.clone()).zip(self.calendar.event(&occ).cloned());
                if let Some((sid, ev)) = found {
                    // a date that was changed before is edited as it is; else it becomes a copy of the series for that date
                    let one = if ev.recurrence_id.is_some() { ev } else { ev.override_at(occ.start, occ.end) };
                    let mut d = crate::calendar::dialog::EventDialog::edit(sid, one);
                    d.week_monday = self.cfg.calendar.week_starts_monday;
                    self.open_modal(Modal::event(d));
                }
            }
            CalAction::DeleteOne(occ) => {
                let found = self.calendar.sources.get(occ.source).map(|s| s.id.clone()).zip(self.calendar.event(&occ).cloned());
                if let Some((sid, ev)) = found {
                    match self.calendar.delete_occurrence(&sid, &ev, occ.start, self.ctx.clone()) {
                        Ok(job) => self.cal.jobs.push((job, sid)),
                        Err(e) => self.toast(format!("Could not remove the date: {e}")),
                    }
                }
            }
            CalAction::Delete(occ) => {
                let found = self.calendar.sources.get(occ.source).map(|s| s.id.clone()).zip(self.calendar.event(&occ).cloned());
                if let Some((sid, ev)) = found {
                    match self.calendar.delete_event(&sid, ev, self.ctx.clone()) {
                        Ok(job) => self.cal.jobs.push((job, sid)),
                        Err(e) => self.toast(format!("Could not delete the event: {e}")),
                    }
                }
            }
        }
    }

    pub fn open_calendar_settings(&mut self) {
        let dialog = crate::calendar::dialog::CalendarDialog::new(self.cfg.calendars.clone(), self.cfg.calendar.week_starts_monday).with_accounts(self.calendar.calendar_accounts());
        self.open_modal(Modal::calendars(dialog));
    }

    /// Apply a calendar settings dialog action. Returns true when the dialog should close.
    pub fn calendar_dialog_action(&mut self, d: &mut crate::calendar::dialog::CalendarDialog, a: crate::calendar::dialog::CalDialogAction) -> bool {
        use crate::calendar::dialog::CalDialogAction;
        match a {
            CalDialogAction::Done => {
                self.keep_calendar_dialog(d);
                true
            }
            CalDialogAction::Cancel => true,
            // the list of the dialog is kept (saved as with Done), then the page of the add-on opens (EXT-187, EXT-199)
            CalDialogAction::OpenAddon(id) => {
                self.keep_calendar_dialog(d);
                self.open_addon_page(&id, None);
                true
            }
            CalDialogAction::AddAccount(id) => {
                self.keep_calendar_dialog(d);
                self.open_addon_page(&id, None);
                self.addons_app.add_account(&id);
                true
            }
            CalDialogAction::Refresh => {
                self.calendar.set_sources(d.sources.clone());
                self.calendar.reload_local();
                self.calendar.refresh_remote();
                false
            }
            CalDialogAction::SyncNow(id) => {
                self.calendar.set_sources(d.sources.clone());
                self.calendar.sync_now(&id);
                false
            }
            CalDialogAction::FillSample(id) => {
                // the calendar may be new in the dialog: save the list first
                self.cfg.calendars = d.sources.clone();
                self.calendar.set_sources(self.cfg.calendars.clone());
                self.save_config();
                match self.calendar.fill_sample(&id) {
                    Ok(n) => d.message = Some(format!("Added {n} sample events around today.")),
                    Err(e) => d.message = Some(format!("Could not add sample events: {e}")),
                }
                false
            }
        }
    }

    /// Show the export dialog with sensible defaults (saved to `<vault>/exports/<name>.pdf`).
    /// A note's dialog also offers the LaTeX templates of the vault (TEX-016): it starts on the
    /// engine, set and kind of the last export, or on the ones the note's `latex-template:` names.
    /// The note of a folder that is a book of its own opens the dialog of that book, with a box
    /// "Only this note" for the note alone (BOOK-030).
    pub fn open_export_dialog(&mut self, rel: &Path) {
        // before the notes are saved for it: a dialog that holds something stays (#1519)
        if self.refuse_for_dialog() {
            return;
        }
        let Some(v) = self.vault.as_ref() else { return };
        let Some(f) = v.file(rel) else { return };
        let drawing = f.kind == FileKind::Drawing;
        // a board is exported as the board and the notes of its cards (BOARD-030)
        if !drawing && crate::board::file::is_board(&self.note_text(rel)) {
            return self.open_export_board_dialog(rel);
        }
        if !drawing {
            // (only the dialog opens: the export flushes again and stops when text is unsaved, DATA-039)
            let _ = self.flush_all();
            if let Some(book) = self.vault.as_ref().and_then(|v| crate::pdf::book::book_of_note(v, rel)) {
                if let Some(d) = self.book_note_dialog(book, false) {
                    self.open_modal(Modal::Export(Box::new(d)));
                    return;
                }
            }
        }
        if let Some(d) = self.note_export_dialog(rel) {
            self.open_modal(Modal::Export(Box::new(d)));
        }
    }

    /// The dialog of the book note `book` (BOOK-030): the folder's book as the folder's own dialog
    /// has it, or, with `only_note`, the note alone; both carry the box that switches.
    fn book_note_dialog(&mut self, book: crate::pdf::book::BookNote, only_note: bool) -> Option<crate::pdf::export_dialog::ExportDialog> {
        let mut d = if only_note { self.note_export_dialog(&book.note)? } else { self.folder_export_dialog(&book.dir)? };
        d.note_book = Some(crate::pdf::export_dialog::NoteBook { book, only_note });
        Some(d)
    }

    /// The box "Only this note" of the dialog of a book note was ticked or cleared: the dialog is made
    /// again as the other kind (BOOK-030), on the same engine.
    pub fn switch_book_note(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog, only_note: bool) {
        let Some(nb) = d.note_book.clone() else { return };
        let engine = d.engine;
        if let Some(mut new) = self.book_note_dialog(nb.book, only_note) {
            new.engine = engine;
            *d = new;
        }
    }

    /// The dialog of a note or drawing, made and not shown.
    fn note_export_dialog(&mut self, rel: &Path) -> Option<crate::pdf::export_dialog::ExportDialog> {
        use crate::pdf::export_dialog::ExportEngine;
        let v = self.vault.as_ref()?;
        let f = v.file(rel)?;
        let drawing = f.kind == FileKind::Drawing;
        let name = f.display_name();
        let makers = self.shape_makers();
        let mut facts = None;
        let opts = if drawing {
            let scene = self.drawings.get(rel).map(|d| d.scene_as_closed().into_owned()).or_else(|| crate::drawing::Scene::read_file(&v.abs(rel)).ok()).unwrap_or_default();
            facts = Some(crate::pdf::export::DrawingFacts::of(&scene));
            crate::pdf::export::ExportOptions::drawing(&scene, makers)
        } else {
            // the dialog starts with what the note's `print-*` properties say (PDF-013, PDF-019)
            crate::pdf::export::ExportOptions { numbered_headings: self.cfg.numbered_headings, ..crate::pdf::export::ExportOptions::note(makers) }.with_note_properties(&self.note_text(rel))
        };
        let path = v.root.join("exports").join(format!("{name}.pdf"));
        let mut dialog = crate::pdf::export_dialog::ExportDialog::new(rel.to_path_buf(), drawing, name, opts, path).with_busy(&self.busy);
        dialog.facts = facts;
        if !drawing {
            // the note's own `numbered-headings:` decides for the note, and the dialog says so (BOOK-033)
            dialog.numbering_property = crate::markdown::numbered_headings_property(&self.note_text(rel));
            dialog.book_warnings = crate::pdf::book::warnings(v, rel.parent().unwrap_or(Path::new("")), Some(rel));
        }
        if !drawing {
            // the dialog says which fonts the note gets (PDF-019), so the fonts are looked up (JOB-040)
            self.font_scan.request();
            let (title, root) = (f.title(), v.root.clone());
            let text = self.note_text(rel);
            let last = &self.vdata.state.latex_export;
            let props = crate::markdown::front_matter_values(&text);
            // a chapter of a book takes the book's template and title page when it has none of its own (BOOK-031)
            let enclosing = crate::pdf::book::book_of_chapter(v, rel);
            let noted = crate::pdf::tex::dialog::note_choice(&props).or_else(|| enclosing.as_ref().and_then(|b| crate::pdf::tex::dialog::note_choice(&b.props)));
            // a note that names its template is exported through it; else the last choice of the vault
            let engine = if noted.is_some() || last.latex { ExportEngine::Latex } else { ExportEngine::Builtin };
            let prefer = noted.or_else(|| (!last.set.is_empty()).then(|| (last.set.clone(), last.kind.clone())));
            let tex = match enclosing {
                Some(book) => crate::pdf::tex::dialog::TexExport::in_book(&root, title, &text, prefer, book),
                None => crate::pdf::tex::dialog::TexExport::new(&root, title, &text, prefer),
            };
            dialog = dialog.with_latex(tex, engine);
        }
        Some(dialog)
    }

    /// Show the export dialog of the board note `rel` (BOARD-030): the board on landscape pages,
    /// then the notes of its cards as a book. It is saved to `<vault>/exports/<name>.pdf`. It offers
    /// the LaTeX templates that can hold a book too (BOARD-031), starting as a folder's dialog does.
    pub fn open_export_board_dialog(&mut self, rel: &Path) {
        use crate::pdf::export_dialog::ExportEngine;
        if self.refuse_for_dialog() {
            return;
        }
        // (only the dialog opens: the export flushes again and stops when text is unsaved, DATA-039)
        let _ = self.flush_all();
        let text = self.note_text(rel);
        let Some(v) = self.vault.as_ref() else { return };
        let name = v.file(rel).map(|f| f.display_name()).unwrap_or_else(|| rel.to_string_lossy().into_owned());
        let path = v.root.join("exports").join(format!("{name}.pdf"));
        let book = crate::pdf::book_dialog::BookExport::for_board(v, rel, &self.busy);
        let opts = crate::pdf::export::ExportOptions { numbered_headings: self.cfg.numbered_headings, ..crate::pdf::export::ExportOptions::note(self.shape_makers()) }.with_toc_break_property(&text);
        let last = &self.vdata.state.latex_export;
        let noted = crate::pdf::tex::dialog::note_choice(&crate::markdown::front_matter_values(&text));
        let engine = if noted.is_some() || last.latex { ExportEngine::Latex } else { ExportEngine::Builtin };
        let prefer = noted.or_else(|| (!last.set.is_empty()).then(|| (last.set.clone(), last.kind.clone())));
        let title = v.file(rel).map(|f| f.title()).unwrap_or_else(|| name.clone());
        let tex = crate::pdf::tex::dialog::TexExport::for_folder(&v.root, title, &text, prefer);
        self.open_modal(Modal::Export(Box::new(crate::pdf::export_dialog::ExportDialog::new(rel.to_path_buf(), false, name, opts, path).with_book(book).with_latex(tex, engine))));
    }

    /// Show the export dialog for a folder as one PDF, a book (BOOK-010): `dir` is the folder, the
    /// empty path the vault. It is saved to `<vault>/exports/<folder name>.pdf`. It offers the LaTeX
    /// templates that can hold a folder too (BOOK-013), starting as a note's dialog does: on the
    /// template the top folder note names, else on the last export's engine, set and kind.
    pub fn open_export_folder_dialog(&mut self, dir: &Path) {
        if self.refuse_for_dialog() {
            return;
        }
        // (only the dialog opens: the export flushes again and stops when text is unsaved, DATA-039)
        let _ = self.flush_all();
        if let Some(d) = self.folder_export_dialog(dir) {
            self.open_modal(Modal::Export(Box::new(d)));
        }
    }

    /// The dialog of a folder's book, made and not shown (BOOK-010).
    fn folder_export_dialog(&mut self, dir: &Path) -> Option<crate::pdf::export_dialog::ExportDialog> {
        use crate::pdf::export_dialog::ExportEngine;
        let v = self.vault.as_ref()?;
        let name = dir.file_name().or_else(|| v.root.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Vault".to_string());
        let path = v.root.join("exports").join(format!("{name}.pdf"));
        let book = crate::pdf::book_dialog::BookExport::new(v, dir, &self.busy);
        let plan = book.plan.as_ref().ok();
        let title = plan.map(|p| p.title.clone()).unwrap_or_else(|| name.clone());
        let text = plan.and_then(|p| p.note.as_deref()).map(|n| self.note_text(n)).unwrap_or_default();
        // the top folder note may say `print-toc-page-break` (BOOK-018) and `print-include-books` (BOOK-026)
        let opts = crate::pdf::export::ExportOptions { numbered_headings: self.cfg.numbered_headings, ..crate::pdf::export::ExportOptions::note(self.shape_makers()) }.with_toc_break_property(&text).with_include_books_property(&text);
        let last = &self.vdata.state.latex_export;
        let noted = crate::pdf::tex::dialog::note_choice(&crate::markdown::front_matter_values(&text));
        let engine = if noted.is_some() || last.latex { ExportEngine::Latex } else { ExportEngine::Builtin };
        let prefer = noted.or_else(|| (!last.set.is_empty()).then(|| (last.set.clone(), last.kind.clone())));
        let tex = crate::pdf::tex::dialog::TexExport::for_folder(&v.root, title, &text, prefer);
        let warnings = crate::pdf::book::warnings(v, dir, None);
        let mut d = crate::pdf::export_dialog::ExportDialog::new(dir.to_path_buf(), false, name, opts, path).with_book(book).with_latex(tex, engine).with_busy(&self.busy);
        d.book_warnings = warnings;
        Some(d)
    }

    /// Lay a folder's book out as a job (BOOK-010).
    pub fn start_book_export(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog, ctx: &egui::Context) -> Result<(), String> {
        self.flush_all().map_err(|u| u.message())?;
        let root = self.vault.as_ref().ok_or("No vault is open")?.root.clone();
        // the fonts are those of the top folder note (BOOK-022)
        let top = Self::book_top_note(d);
        let top = top.map(|rel| crate::fonts::resolve::Values::of_note(&self.note_text(&rel))).unwrap_or_default();
        let Some(fonts) = self.export_fonts_ask(d, top) else { return Ok(()) };
        let font_note = d.font_values();
        let (typst, opts) = (d.typst(), d.opts.clone());
        // the Typst add-on compiles it: without it the dialog says so and nothing is lost (EXT-227)
        let engine = if typst.is_some() { Some(self.typst_ticket(d)?) } else { None };
        let book = d.book.as_mut().ok_or("This is not the export of a folder")?;
        let ctx = ctx.clone();
        if !book.start(root, crate::pdf::export::ExportOptions { fonts: Some(fonts), font_note, typst, engine, ..opts }, move || ctx.request_repaint()) {
            return Err("Another PDF export is still running".into());
        }
        self.remember_export_engine(false, d);
        Ok(())
    }

    /// Where a folder's export is: when the job has ended, the PDF is saved (or why not).
    pub fn book_export_tick(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog) -> Option<Result<PathBuf, String>> {
        let made = d.book.as_mut()?.poll()?;
        for w in d.book.as_mut().map(|b| b.take_warnings()).unwrap_or_default() {
            self.toast(w);
        }
        Some(made.and_then(|bytes| self.save_pdf(&d.path, &bytes)))
    }

    /// The text of a note as the window has it: the editor's buffer, else what the vault read.
    fn note_text(&self, rel: &Path) -> String {
        self.notes.get(rel).map(|n| n.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(rel)).map(|n| n.text.clone())).unwrap_or_default()
    }

    /// The error that ends the export of the note `rel` when it cannot be read (#1488): the buffer's own state when the note is open (it may keep the last text of a file
    /// that became unreadable, which must not be exported), else the vault's. It names the note and the reason; nothing is written.
    pub(crate) fn refuse_unreadable(&self, rel: &Path) -> Result<(), String> {
        let why = match self.notes.get(rel) {
            Some(doc) => doc.unreadable.clone(),
            None => self.vault.as_ref().and_then(|v| crate::markdown::export_prep::unreadable(v, rel)),
        };
        match why {
            Some(why) => Err(format!("{}, so it is not exported", crate::markdown::export_prep::could_not_read(&crate::vault::rel_to_string(rel), &why))),
            None => Ok(()),
        }
    }

    /// Lay the PDF of the dialog's note or drawing out as a task (PDF-001, JOB-017): the window stays
    /// free, the export can be stopped before the next picture, and nothing is written until it is done.
    pub fn start_note_export(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog, ctx: &egui::Context) -> Result<(), String> {
        use crate::pdf::note_export::{NoteExport, What, Work};
        self.flush_all().map_err(|u| u.message())?;
        if !d.drawing {
            self.refuse_unreadable(&d.rel)?;
        }
        let fonts = if d.drawing {
            None
        } else {
            match self.export_fonts_ask(d, crate::fonts::resolve::Values::of_note(&self.note_text(&d.rel))) {
                Some(fonts) => Some(fonts),
                None => return Ok(()),
            }
        };
        let engine = if d.typst().is_some() { Some(self.typst_ticket(d)?) } else { None };
        let v = self.vault.as_ref().ok_or("No vault is open")?;
        // taken before the drawing is read: the job proves that its pictures belong to what is read here (DATA-040)
        let mark = crate::one_state::Mark::now(&v.root)?;
        let (what, opts) = if d.drawing {
            let scene = match self.drawings.get(&d.rel) {
                Some(doc) => doc.scene_as_closed().into_owned(),
                None => crate::drawing::Scene::read_file(&v.abs(&d.rel))?,
            };
            (What::Drawing(Box::new(scene)), d.opts.clone())
        } else {
            (What::Note(self.note_text(&d.rel)), crate::pdf::export::ExportOptions { column: self.editor_column(&d.rel), fonts, font_note: d.font_values(), typst: d.typst(), engine, ..d.opts.clone() })
        };
        let work = Work { root: v.root.clone(), rel: d.rel.clone(), name: d.name.clone(), opts, what };
        let ctx = ctx.clone();
        d.note = Some(NoteExport::start(d.busy(), work, mark, move || ctx.request_repaint()).ok_or("Another PDF export is still running")?);
        self.remember_export_engine(false, d);
        Ok(())
    }

    /// Where a note's or drawing's export is: when the job has ended, the PDF is saved (or why not).
    pub fn note_export_tick(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog) -> Option<Result<PathBuf, String>> {
        let made = d.note.as_ref()?.poll()?;
        // what the export says about fonts is told after it (PDF-037)
        for w in d.note.as_ref().map(|n| n.take_warnings()).unwrap_or_default() {
            self.toast(w);
        }
        d.note = None;
        Some(made.and_then(|bytes| self.save_pdf(&d.path, &bytes)))
    }

    /// The width of the editor's text column where a note is shown: embeds are as big in
    /// proportion to the text as there (PDF-005).
    fn editor_column(&self, rel: &Path) -> Option<f32> {
        self.all_tabs().filter(|t| matches!(&t.view, View::Note(p) if p == rel)).find_map(|t| t.editor.column)
    }

    /// Save the PDF bytes at the dialog's path (made, with its folder, when it is not there yet).
    fn save_pdf(&mut self, path: &str, bytes: &[u8]) -> Result<PathBuf, String> {
        self.save_file(path, bytes, "PDF")
    }

    /// A PDF export is done: the person is told where it went, and it opens when the box says so.
    pub(crate) fn exported(&mut self, d: &crate::pdf::export_dialog::ExportDialog, out: PathBuf) {
        let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.say(crate::messages::Message::new(format!("Exported to {name}")).open(crate::messages::Target::Exported(out.clone())));
        if d.open_after {
            if let Err(e) = crate::opener::open_exported_pdf(&out) {
                self.toast(e);
            }
        }
    }

    /// The answer of the export dialog, after the question about a file that is there (DATA-016): the first press of Export on a file that exists says so and
    /// the dialog stays open, the second replaces it ([`Self::confirm_replace`]).
    pub(crate) fn gate_replace(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog, result: crate::pdf::export_dialog::DialogResult) -> crate::pdf::export_dialog::DialogResult {
        use crate::pdf::export_dialog::DialogResult;
        match result {
            DialogResult::Export => match self.confirm_replace(&d.rel, &d.path) {
                Ok(()) => DialogResult::Export,
                Err(e) => {
                    d.error = Some(e);
                    DialogResult::Open
                }
            },
            other => other,
        }
    }

    /// A failed export does not leave the answer "replace" behind (DATA-016): the error is the one to show.
    pub(crate) fn export_failed(&mut self, e: String) -> Option<String> {
        self.export_replace = None;
        Some(e)
    }

    /// "Close this vault" of the settings, asked on the page: the vault is left, and when a buffer could not be saved the vault and the settings stay open (DATA-009).
    pub(crate) fn settings_leave(&mut self, asks: &mut crate::settings::Asks) {
        if asks.leave && !self.leave_open_vault() && self.pending_leave.is_none() {
            asks.close = false;
        }
    }

    /// An export does not replace a file that is there without asking (DATA-016, #1387): `exports/Plan.pdf` is the default name of every note called Plan. The first
    /// press of Export on a file that exists says so and starts nothing; the second one, for the same note or folder and the same file, replaces it.
    pub(crate) fn confirm_replace(&mut self, rel: &Path, path: &str) -> Result<(), String> {
        let out = PathBuf::from(crate::layout::shellexpand(path));
        if out.as_os_str().is_empty() || std::fs::symlink_metadata(&out).is_err() {
            return Ok(());
        }
        let key = (rel.to_path_buf(), out.clone(), export_holds(&out));
        if self.export_replace.as_ref() == Some(&key) {
            return Ok(());
        }
        self.export_replace = Some(key);
        Err(format!("{} is there already. Press Export again to replace it, or choose another name.", out.display()))
    }

    /// Save the bytes of an export (`what`: "PDF") at `path`, made with its folder when it is not there yet; the vault is scanned again. A file that is there
    /// and was not asked about (it appeared while the export ran, or the export was started another way) is not replaced: the export is saved under a numbered name
    /// next to it (DATA-016).
    fn save_file(&mut self, path: &str, bytes: &[u8], what: &str) -> Result<PathBuf, String> {
        let out = PathBuf::from(crate::layout::shellexpand(path));
        if out.as_os_str().is_empty() {
            return Err(format!("Choose where to save the {what}"));
        }
        let asked = self.export_replace.take().filter(|(_, file, _)| *file == out);
        let root = self.vault.as_ref().map(|v| v.root.clone()).unwrap_or_default();
        // a file in the vault is written under the lock on its files, which the window only tries (SYNC-149); a place outside the vault asks for none.
        // Busy: nothing is written, and the person is told to export again (the file dialog's choice is the path in the box, which stays)
        let tree = if crate::vault::ExportPlace::lies_in(&root, &out) {
            match self.try_hold_sync_tree() {
                Some(tree) => Some(tree),
                None => return Err(crate::i18n::tr("export-tree-busy")),
            }
        } else {
            None
        };
        // asked about, and the file still holds what it held then (looked at under the lock, after a sync that was still writing). One that cannot be read is never replaced
        let asked = asked.and_then(|(_, _, held)| held).is_some_and(|held| export_holds(&out).as_ref() == Some(&held));
        if !asked {
            // not asked about: the write itself refuses to replace, and the next number is tried when the name is taken (a file that appeared meanwhile too)
            let wanted = out.clone();
            let mut written: Result<PathBuf, String> = Err(format!("no free name next to {}", wanted.display()));
            for n in 1..1000 {
                let candidate = crate::vault::numbered_export_path(&wanted, n);
                let place = crate::vault::ExportPlace::of(&root, &candidate, tree.as_ref()).map_err(|e| format!("Could not save the {what}: {e}"))?;
                match crate::vault::write_export_new(&root, place, bytes) {
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => {
                        written = Err(format!("Could not save the {what}: {e}"));
                        break;
                    }
                    Ok(()) => {
                        written = Ok(candidate);
                        break;
                    }
                }
            }
            let done = written?;
            if let Some(v) = self.vault.as_mut() {
                v.rescan();
            }
            return Ok(done);
        }
        // the folder of the vault is checked for links, a place outside it is the person's own (SEC-047)
        let place = crate::vault::ExportPlace::of(&root, &out, tree.as_ref()).map_err(|e| format!("Could not save the {what}: {e}"))?;
        crate::vault::write_export(&root, place, bytes).map_err(|e| format!("Could not save the {what}: {e}"))?;
        if let Some(v) = self.vault.as_mut() {
            v.rescan();
        }
        Ok(out)
    }

    /// The engine, set and kind of this export are what the dialog starts on next time.
    fn remember_export_engine(&mut self, latex: bool, d: &crate::pdf::export_dialog::ExportDialog) {
        if d.drawing {
            return;
        }
        let state = &mut self.vdata.state.latex_export;
        state.latex = latex;
        if let Some((set, kind)) = d.tex.as_ref().and_then(|t| Some((t.current_set()?.id.clone(), t.kind.clone()))) {
            (state.set, state.kind) = (set, kind);
        }
        self.save_config();
    }

    /// Where the window is with a LaTeX export: what TeX it found, and the job that is running.
    /// Returns where the PDF was saved when the job has just finished.
    pub fn tex_export_tick(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog, ctx: &egui::Context) -> Option<Result<PathBuf, String>> {
        use crate::pdf::tex::dialog::TexStatus;
        if !d.latex() {
            return None;
        }
        if self.tex.detection.is_none() {
            self.tex.check_again(ctx);
        }
        let status = match self.tex.detection.as_ref().map(|det| det.selected(self.cfg.tex.engine)) {
            None => TexStatus::Checking,
            Some(Ok(e)) => TexStatus::Ready(format!("Using {} (LaTeX kernel {})", crate::pdf::tex::settings_ui::engine_name(e), e.kernel)),
            Some(Err(why)) => TexStatus::Missing(why),
        };
        // the packages of the list the managed TeX Live lacks, and what a board needs of them (TEX-052)
        let (managed, missing) = match self.tex.detection.as_ref().map(|det| det.selected(self.cfg.tex.engine)) {
            Some(Ok(e)) if e.kind == crate::pdf::tex::engine::Kind::Managed => (true, e.missing.clone()),
            _ => (false, vec![]),
        };
        let board = d.book.as_ref().is_some_and(|b| b.board);
        let bibliography = self.vdata.settings.bibliography.clone();
        let installing = self.tex.task.as_ref().filter(|t| t.kind == crate::pdf::tex::settings_ui::TaskKind::Packages).map(|t| t.handle.progress().text());
        let addon = self.tex.latex.as_ref().err().cloned();
        let tex = d.tex.as_mut()?;
        tex.status = status;
        tex.addon = addon;
        if let Some(id) = tex.open_addon_asked.take() {
            // the button of the note of the missing add-on was pressed (EXT-275)
            self.open_addon_page(&id, None);
        }
        tex.vault_bibliography = !bibliography.trim().is_empty();
        (tex.managed, tex.missing) = (managed, missing);
        tex.needs = if board { crate::pdf::tex::engine::BOARD_NEEDS.iter().map(|n| n.to_string()).collect() } else { vec![] };
        if tex.installing.is_some() && installing.is_none() {
            // the install of the packages ended: the look for TeX is done again, a failure stays in the dialog
            match self.tex.notice.as_ref() {
                Some(n) if !n.ok => tex.install_error = Some(n.text.clone()),
                _ => tex.failure = None,
            }
        }
        tex.installing = installing;
        if std::mem::take(&mut tex.install_requested) {
            tex.install_error = None;
            let names = tex.wanted_packages();
            self.tex.begin_packages(ctx, &self.cfg.tex, names);
            tex.installing = self.tex.task.as_ref().filter(|t| t.kind == crate::pdf::tex::settings_ui::TaskKind::Packages).map(|t| t.handle.progress().text());
        }
        if tex.diagrams_fetched() {
            if let Err(why) = self.start_tex_export(d, ctx) {
                d.error = Some(why);
            }
            return None;
        }
        let made = tex.poll()?;
        let saved = self.save_pdf(&d.path, &made.pdf);
        if saved.is_ok() {
            let mut notes = Vec::new();
            if made.placeholder_logo {
                notes.push("the logo is a placeholder, so it is not CI-conformant".to_string());
            }
            if !made.warnings.is_empty() {
                notes.push(format!("{} warning(s): {}", made.warnings.len(), made.warnings.join(", ")));
            }
            let text = if notes.is_empty() { "Exported through LaTeX".to_string() } else { format!("Exported through LaTeX ({})", notes.join("; ")) };
            self.say(crate::messages::Message::new(text).open(crate::messages::Target::Exported(PathBuf::from(&d.path))));
        }
        Some(saved)
    }

    /// The Export button: a new export, so the rounds of fetching diagrams start again.
    pub(crate) fn press_tex_export(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog, ctx: &egui::Context) -> Result<(), String> {
        if let Some(tex) = d.tex.as_mut() {
            tex.fetch_rounds = 0;
        }
        self.start_tex_export(d, ctx)
    }

    /// Export through LaTeX: write the note as the chosen kind now, compile it as a job.
    pub fn start_tex_export(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog, ctx: &egui::Context) -> Result<(), String> {
        self.flush_all().map_err(|u| u.message())?;
        let engine = match self.tex.detection.as_ref().map(|det| det.selected(self.cfg.tex.engine)) {
            Some(Ok(e)) => e.clone(),
            Some(Err(why)) => return Err(format!("No TeX can be used: {why}")),
            None => return Err("Shale is still looking for a TeX: try again in a moment".into()),
        };
        // the add-on makes the PDF; without it nothing starts and the dialog shows the note (EXT-275)
        let addon = self.tex.latex.clone().map_err(|note| latex_engine::missing_text(&note))?;
        self.refuse_unreadable(&d.rel)?;
        let text = self.note_text(&d.rel);
        let column = self.editor_column(&d.rel);
        // the fonts the window knows and the vault's own choice (TEX-059)
        let v = self.vault.as_ref().ok_or("No vault is open")?;
        let fonts = crate::pdf::tex::fonts::FontInput { catalogue: self.font_scan.catalogue_for(v), vault: crate::fonts::resolve::Values::of_settings(&self.vdata.settings) };
        let busy = d.busy().clone();
        // the fields of the dialog say what the note says (PDF-039)
        d.opts.font_note = d.font_values();
        let tex = d.tex.as_mut().ok_or("This note has no LaTeX choices")?;
        if let Some(n) = tex.blocked_by().first() {
            return Err(format!("The managed TeX Live misses the package {n}, which this document needs: press Install, then export"));
        }
        // the diagrams are not asked for here, where the window would wait: the document takes those that were fetched and names the others
        let (set, kind) = (tex.current_set().ok_or("Choose a template set first: import one in Settings → Add-ons → LaTeX")?.clone(), tex.current_kind().ok_or("Choose a kind of document")?.clone());
        let (set, kind) = (&set, &kind);
        // the notes and every file of the document are read here, under the lock: one state of the vault (DATA-040); the compile reads none
        crate::one_state::Mark::now(&v.root)?;
        let held = self.sync.tree.try_hold().ok_or_else(crate::one_state::busy_words)?;
        held.own_save();
        // taken only now: with the files busy, what was fetched is kept for the next try
        let mut prepared = std::mem::take(&mut tex.prepared);
        let written = prepared.during(|| -> Result<crate::pdf::tex::writer::Document, String> {
            Ok(match &d.book {
                // a folder: its book as it is in the vault now, which has the saved notes (BOOK-014)
                // a board: the board and its cards' notes (BOARD-031)
                Some(book) if book.board => {
                    let board = crate::board::resolve::resolve(v, &book.folder)?;
                    crate::pdf::tex::board::write_board(&crate::pdf::tex::board::BoardRequest { vault: v, board: &board, opts: &d.opts, set, kind, fields: &tex.values, fonts: Some(&fonts) })?
                }
                Some(book) => {
                    let plan = crate::pdf::book::plan_ordered(v, &book.folder, d.opts.include_books, &book.order)?;
                    let opts = crate::pdf::export::ExportOptions { thesis: crate::pdf::tex::thesis::Choices { default_bibliography: self.vdata.settings.bibliography.clone(), ..d.opts.thesis.clone() }, ..d.opts.clone() };
                    crate::pdf::tex::book::write_book(&crate::pdf::tex::book::BookRequest { vault: v, plan: &plan, opts: &opts, set, kind, fields: &tex.values, fonts: Some(&fonts) })?
                }
                None => {
                    let opts = crate::pdf::export::ExportOptions { column, thesis: crate::pdf::tex::thesis::Choices { default_bibliography: self.vdata.settings.bibliography.clone(), ..d.opts.thesis.clone() }, ..d.opts.clone() };
                    crate::pdf::tex::writer::write(&crate::pdf::tex::writer::Request { vault: v, rel: &d.rel, text: &text, opts: &opts, set, kind, fields: &tex.values, fonts: Some(&fonts) })?
                }
            })
        });
        drop(held);
        let doc = written?;
        let ctx = ctx.clone();
        if prepared.wants() > 0 {
            if tex.fetch_rounds >= MAX_DIAGRAM_ROUNDS {
                tex.fetch_rounds = 0;
                return Err(crate::i18n::tr_args("diagram-export-changing", &[("name", &prepared.first_wanted())]));
            }
            // fetched in a job, then the document is written again, as one state of the vault
            tex.prepared = prepared;
            return if tex.fetch_diagrams(&busy, move || ctx.request_repaint()) { Ok(()) } else { Err("Another LaTeX export is still running".into()) };
        }
        if !tex.start(&busy, engine, addon, doc, move || ctx.request_repaint()) {
            return Err("Another LaTeX export is still running".into());
        }
        self.remember_export_engine(true, d);
        Ok(())
    }

    /// "Save the .tex" of a failed export: the folder next to the PDF path.
    pub fn save_failed_tex(&mut self, d: &mut crate::pdf::export_dialog::ExportDialog) {
        let Some(tex) = d.tex.as_mut() else { return };
        tex.save_requested = false;
        let Some(f) = &tex.failure else { return };
        let target = PathBuf::from(crate::layout::shellexpand(&d.path));
        let root = self.vault.as_ref().map(|v| v.root.clone()).unwrap_or_default();
        // a folder in the vault is made under the lock on its files, tried once; busy, the dialog stays open with its path and says so (SYNC-149)
        let tree = if crate::vault::ExportPlace::lies_in(&root, &target) { self.try_hold_sync_tree() } else { None };
        if tree.is_none() && crate::vault::ExportPlace::lies_in(&root, &target) {
            d.error = Some(crate::i18n::tr("export-tree-busy"));
            return;
        }
        let saved = crate::vault::ExportPlace::of(&root, &target, tree.as_ref()).map_err(|e| e.to_string()).and_then(|place| crate::pdf::tex::dialog::save_tex(f, &root, place));
        match saved {
            Ok(dir) => {
                // the folder is named, not the folders of this computer above it (#1679)
                let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.toast(format!("Saved main.tex and its files in {name}"));
            }
            Err(e) => d.error = Some(e),
        }
    }

    pub fn close_tab(&mut self, i: usize) {
        if i < self.tabbar.tabs.len() {
            // (the buffer of a closed tab stays and is saved by the autosave: nothing is dropped)
            let _ = self.flush_all();
            self.undo.flush_all();
            self.remember_closed_tab(i);
            let closed = self.tabbar.tabs.remove(i);
            // the sound of a note stops with its tab (MEDIA-007)
            if let View::Note(rel) = &closed.view {
                if !self.all_tabs().any(|t| t.view == closed.view) {
                    self.media.stop_for_note(rel);
                }
            }
            // the last tab of a graph view: it is written and leaves memory, its file stays (LINK-070)
            self.graph_tab_closed(&closed.view);
            // the last tab of a diagram: its session ends (EXT-384)
            self.diagram_tab_closed(&closed.view);
            // the last tab of a note or drawing: its saved changes are snapshotted (SYNC-033)
            if let View::Note(rel) | View::Drawing(rel) | View::Text(rel) = &closed.view {
                if !self.all_tabs().any(|t| t.view == closed.view) {
                    self.history_tab_closed(rel);
                }
            }
            if self.tabbar.active >= self.tabbar.tabs.len() && self.tabbar.active > 0 {
                self.tabbar.active = self.tabbar.tabs.len() - 1;
            } else if i < self.tabbar.active {
                self.tabbar.active -= 1;
            }
            // the last tab of a pane takes the pane with it (NAV-035)
            if self.tabbar.tabs.is_empty() && self.panes.len() > 1 {
                self.close_pane(self.panes.focused);
            }
            self.remember_open_files();
            self.keyboard_after_close();
        }
    }

    /// Make the previous (-1) or next (1) tab the open one, wrapping around at the ends
    /// (NAV-018). `tabs` is the order the tab bar shows.
    pub fn step_tab(&mut self, delta: isize) {
        let n = self.tabbar.tabs.len() as isize;
        if n > 1 {
            self.tabbar.active = (self.tabbar.active as isize + delta).rem_euclid(n) as usize;
        }
    }

    /// Do the keys of the "Editor normal mode" scope apply now (EDIT-015)? Vim-style editing is
    /// on and either the editor of the open note has the keyboard in normal mode, or the tab
    /// shows a view without a text box (calendar, Feeds, tasks, graph, a note in reading view)
    /// and no field has the keyboard. Not in the mail view (Space and f are mail keys, MAIL-061,
    /// MAIL-110), not in a drawing (Space pans), not with a dialog open.
    pub(crate) fn normal_keys_active(&self, ctx: &egui::Context) -> bool {
        if !self.cfg.vim_mode || self.modal.is_some() || self.shared_lists_keyboard(ctx).is_some() {
            return false;
        }
        let Some(tab) = self.tabbar.tabs.get(self.tabbar.active) else { return false };
        match &tab.view {
            View::Note(_) if !tab.reading => !tab.editor.insert_keys_open() && tab.editor.vim_normal_keys(ctx),
            View::Drawing(_) | View::Diagram(_) => false,
            // the view of a source may keep the keys of normal mode for itself (Space and f are mail keys, MAIL-061, MAIL-110)
            View::Source(s) if !s.descriptor().vim_normal => false,
            // the editor of the peek of a card has the keyboard in normal mode (BOARD-013)
            View::Boards if self.boards.peek.as_ref().is_some_and(|p| p.editor.vim_normal_keys(ctx)) => true,
            _ => ctx.memory(|m| m.focused().is_none()),
        }
    }

    /// The search and find keys of the main views (KEY-040) are read: no dialog, no text field with
    /// the keyboard (the note in the editor only in vim normal mode, where the keys are not typed),
    /// not the file list or the sidebar search (Space is theirs), not a drawing (Space pans) and not
    /// the compose window of mail. Independent of Vim-style editing.
    pub(crate) fn main_keys_active(&self, ctx: &egui::Context) -> bool {
        let lists = self.shared_lists_keyboard(ctx).is_some();
        if self.shortcuts_blocked() || self.vault.is_none() || self.tree.sel.is_some() || self.search.sel.is_some() || lists {
            return false;
        }
        let Some(tab) = self.tabbar.tabs.get(self.tabbar.active) else { return false };
        match &tab.view {
            View::Note(_) if !tab.reading => !tab.editor.insert_keys_open() && (tab.editor.vim_normal_keys(ctx) || ctx.memory(|m| m.focused().is_none())),
            View::Drawing(_) | View::Diagram(_) => false,
            View::Boards if self.boards.peek.as_ref().is_some_and(|p| p.editor.vim_normal_keys(ctx)) => true,
            // a view of a source says when the keys are read in it (the compose window of mail keeps them)
            View::Source(s) => match s.descriptor().main_keys {
                Some(read) => read(self, ctx),
                None => ctx.memory(|m| m.focused().is_none()),
            },
            // the picture of the graph has the keyboard as soon as it is shown, and leaves Space to the keys (LINK-089)
            View::Graph(id) if self.graphs.view(id).is_some_and(|g| g.has_keyboard(ctx)) => true,
            // another widget with the keyboard (a player after a click, a button after Tab) keeps Space
            _ => ctx.memory(|m| m.focused().is_none()),
        }
    }

    /// Swap the view of this tab with the one before it in its history, so that doing it again
    /// swaps back (NAV-019). A note gets the keyboard.
    pub fn swap_alternate(&mut self) {
        let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active) else { return };
        let Some(prev) = t.back.last_mut() else { return };
        std::mem::swap(&mut t.view, prev);
        if matches!(t.view, View::Note(_)) {
            self.focus_editor();
        }
        self.remember_open_files();
    }

    /// Where a tab dragged to the pointer at `x` would land: the gap index in `0..=tabs.len()`,
    /// kept inside the tab's own group, pinned tabs first (NAV-017). `mids` are the tabs' centres.
    pub(crate) fn tab_slot(&self, from: usize, x: f32, mids: &[f32]) -> usize {
        let pinned = self.tabbar.tabs.iter().take_while(|t| t.pinned).count();
        let (lo, hi) = if self.tabbar.tabs[from].pinned { (0, pinned) } else { (pinned, self.tabbar.tabs.len()) };
        mids.iter().filter(|m| **m < x).count().clamp(lo, hi)
    }

    /// Move the tab `from` into the gap `slot` (as `tab_slot` counts it); the open tab stays open.
    pub(crate) fn move_tab(&mut self, from: usize, slot: usize) {
        self.move_tab_to(from, if slot > from { slot - 1 } else { slot });
    }

    fn move_tab_to(&mut self, from: usize, to: usize) {
        if from >= self.tabbar.tabs.len() || to == from {
            return;
        }
        let active_id = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.id);
        let t = self.tabbar.tabs.remove(from);
        self.tabbar.tabs.insert(to, t);
        if let Some(id) = active_id {
            self.tabbar.active = self.tabbar.tabs.iter().position(|t| t.id == id).unwrap_or(0);
        }
        self.remember_open_files();
    }

    /// The text cursor (TXT-013): in the reading view of the open note, else in the mail or message that is shown.
    fn start_text_cursor(&mut self, ctx: &egui::Context) {
        let note = self.tabbar.tabs.get(self.tabbar.active).filter(|t| t.reading);
        let region = note.and_then(|t| t.view.path()).map(|rel| egui::Id::unique(("note-text", rel)));
        let menu = self.keymap.bindings(KeyAction::MAIL_MENU).iter().filter_map(|b| b.0.first()).map(|c| (c.key, egui::Modifiers { alt: c.alt, ctrl: c.ctrl, shift: c.shift, command: c.ctrl, mac_cmd: false })).collect();
        self.tree.sel = None;
        self.search.sel = None;
        crate::text_select::text_cursor(ctx, region, menu);
    }

    /// The actions on the tabs (the previous and next one, and what the tab bar offers to the pointer, NAV-014, NAV-016)
    /// the keyboard into the right sidebar (NAV-011) and the text cursor (TXT-013).
    fn tab_action(&mut self, action: Option<KeyAction>, ctx: &egui::Context) {
        let i = self.tabbar.active;
        match action {
            Some(KeyAction::PrevTab) => self.step_tab(-1),
            Some(KeyAction::NextTab) => self.step_tab(1),
            _ if self.modal.is_some() => {}
            Some(KeyAction::FocusRightSidebar) => self.focus_right_sidebar(),
            Some(KeyAction::TextCursor) => self.start_text_cursor(ctx),
            Some(KeyAction::PinTab) => {
                if let Some(pinned) = self.tabbar.tabs.get(i).map(|t| t.pinned) {
                    self.set_tab_pinned(i, !pinned);
                }
            }
            Some(KeyAction::MoveTabLeft) => self.shift_tab(i, i.saturating_sub(1)),
            Some(KeyAction::MoveTabRight) => self.shift_tab(i, i + 1),
            Some(other) => self.resize_action(other),
            None => {}
        }
    }

    /// Move the tab `from` to the place `to`, among the pinned or the other tabs as a drag does.
    fn shift_tab(&mut self, from: usize, to: usize) {
        let pinned = self.tabbar.tabs.iter().take_while(|t| t.pinned).count();
        let Some(tab) = self.tabbar.tabs.get(from) else { return };
        let (lo, hi) = if tab.pinned { (0, pinned) } else { (pinned, self.tabbar.tabs.len()) };
        self.move_tab_to(from, to.clamp(lo, hi - 1));
    }

    /// Pin or unpin a tab: it moves to the end of the pinned tabs (NAV-016).
    pub(crate) fn set_tab_pinned(&mut self, i: usize, pinned: bool) {
        let Some(t) = self.tabbar.tabs.get_mut(i) else { return };
        if t.pinned == pinned {
            return;
        }
        t.pinned = pinned;
        let count = self.tabbar.tabs.iter().filter(|t| t.pinned).count();
        // the end of the pinned group (the unpinned tab is not counted: it is the first outside)
        self.move_tab_to(i, if pinned { count - 1 } else { count });
        self.remember_open_files();
    }

    pub fn go_back(&mut self) {
        // a switch to this tab from another is the newest step (NAV-078)
        if self.jump_back() {
            self.remember_open_files();
            return;
        }
        // a pinned tab is never navigated away from (NAV-062): the earlier view opens beside it
        if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active).filter(|t| t.pinned && !t.back.last().is_some_and(|v| chat_in_chat(&t.view, v))) {
            if let Some(prev) = t.back.last().cloned() {
                self.tabbar.new_tab(prev);
                self.remember_open_files();
            }
            return;
        }
        if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active) {
            if let Some(prev) = t.back.pop() {
                let cur = std::mem::replace(&mut t.view, prev);
                t.fwd.push(cur);
            }
        }
        self.remember_open_files();
    }

    pub fn go_forward(&mut self) {
        if self.jump_forward() {
            self.remember_open_files();
            return;
        }
        if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active).filter(|t| t.pinned && !t.fwd.last().is_some_and(|v| chat_in_chat(&t.view, v))) {
            if let Some(next) = t.fwd.last().cloned() {
                self.tabbar.new_tab(next);
                self.remember_open_files();
            }
            return;
        }
        if let Some(t) = self.tabbar.tabs.get_mut(self.tabbar.active) {
            if let Some(next) = t.fwd.pop() {
                let cur = std::mem::replace(&mut t.view, next);
                t.back.push(cur);
            }
        }
        self.remember_open_files();
    }

    pub(crate) fn process_actions(&mut self) {
        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            let Some(a) = self.template_action(a).and_then(|a| self.addon_link_action(a)) else { continue };
            match a {
                Action::FocusEditor => self.focus_editor(),
                Action::Open { rel, new_tab } => self.open(&rel, new_tab),
                Action::OpenFormula { rel } => self.open_formula_on_svg(&rel),
                Action::OpenLink { target, heading, at, from, new_tab } => self.open_link_asking(&target, heading, from, new_tab, at),
                Action::PaperlessPick { id, title, link, note, flip } => {
                    if let Some(ctx) = self.ctx.clone() {
                        self.dms_pick(id, &title, &note, link, flip, &ctx);
                    }
                }
                Action::PaperlessUpload { rel, details, local } => {
                    if let Some(ctx) = self.ctx.clone() {
                        self.dms_upload(&rel, details, local, &ctx);
                    }
                }
                Action::PaperlessUploadAtCursor { note, details } => {
                    if let Some(ctx) = self.ctx.clone() {
                        self.dms_upload_at_cursor(&note, details, &ctx);
                    }
                }
                Action::CopyOutside { rel, target } => self.copy_outside(&rel, target),
                Action::FixLink { note, target, to } => self.fix_link(&note, &target, &to),
                Action::NewNote { folder } => self.new_untitled(&folder),
                Action::NewDrawing { folder, embed_into } => self.new_drawing(&folder, embed_into),
                Action::NewTexDocument { folder } => self.open_new_tex_document(&folder),
                Action::ToggleTask { rel, offset, listed: false } => self.toggle_task(&rel, offset),
                Action::ToggleTask { rel, offset, listed: true } => self.tick_indexed(&rel, offset),
                Action::AddBlockId { from, note, line, text, id } => self.add_block_id(&from, &note, line, &text, &id),
                Action::FoldCallout { rel, offset, to } => self.fold_callout(&rel, offset, to),
                Action::AddAttendee { rel, offset } => self.add_attendee(&rel, offset),
                Action::SetProperty { rel, key, value } => self.set_property(&rel, &key, &value),
                Action::MatchContact { rel, decision } => self.match_contact(&rel, &decision),
                Action::Waiting(act) => self.waiting_act(*act),
                Action::RemoveProperty { rel, key } => self.remove_property(&rel, &key),
                Action::AddProperty { rel, key, ty } => self.add_property(&rel, &key, ty),
                Action::DeclareType { rel, key, ty } => self.set_property_type(&rel, &key, ty),
                Action::GotoLine { rel, line } => self.goto_line(&rel, line),
                Action::GotoHeading { rel, line, entry } => self.goto_heading_of(&rel, line, entry.as_ref()),
                Action::GotoMatch { rel, line, col } => self.goto_match(&rel, line, col),
                Action::ShowFocusTimer => self.show_focus_timer(),
                Action::ShowView(v) => self.show_view(v, false),
                Action::ShowViewInNewTab(v) => self.show_view(v, true),
                Action::OpenVaultSettings => self.open_settings(SettingsTab::Vault),
                Action::OpenGraphSettings => self.open_graph_settings_here(),
                Action::ShowInGraph(term) => self.show_in_graph(term),
                Action::OpenSource(req) => self.run_open_source(req),
                Action::CloseTab(i) => self.close_tab(i),
                Action::SplitTabRight { pane, tab } => self.split_tab_right(pane, tab),
                Action::Rename(rel) => {
                    let name = self.rename_start_name(&rel);
                    self.open_modal(Modal::Rename { rel, name, error: None });
                }
                Action::History(rel) => self.history_show(&rel),
                Action::Trash(rel) => self.open_modal(Modal::ConfirmTrash { rel }),
                Action::OpenConflict(copy) => self.open_conflict(&copy),
                Action::KeepConflict { copy, this: true } => self.conflict_keep_this(&copy),
                Action::KeepConflict { copy, this: false } => self.conflict_keep_other(&copy),
                Action::RestoreTrashed => self.start_restore_last(),
                Action::OpenTrash => self.open_trash(),
                Action::NewFolder(parent) => self.open_modal(Modal::NewFolder { parent, name: String::new() }),
                Action::OpenVault(p) => self.open_vault_in_background(&p, vault_load::After::Nothing),
                Action::CloseVault { path, remove } => self.close_vault(&path, remove),
                Action::OpenVaultMenu => self.open_vault_menu(),
                Action::Export(rel) => self.open_export_dialog(&rel),
                Action::ExportDocx(rel) => self.open_docx_export_dialog(&rel),
                Action::ExportFolder(dir) => self.open_export_folder_dialog(&dir),
                Action::RevealInFileBrowser(rel) => self.reveal_in_file_browser(&rel),
                Action::OpenInProgram(rel) => {
                    if let Some(abs) = self.vault.as_ref().map(|v| v.abs(&rel)) {
                        self.open_in_program(&abs);
                    }
                }
                Action::InsertLink(rel) => self.insert_link_from_list(&rel),
                Action::AttachToMail(rel) => self.attach_from_list(&rel),
                Action::Rescan => self.rescan(),
                Action::Toast(m) => self.toast(m),
                Action::InsertGroup => self.insert_group_asked(),
                Action::OpenUrl(url) => self.open_address(&url),
                Action::OpenChip(url) => self.open_chip(&url),
                Action::CreatePerson(name) => self.create_person(&name),
                Action::CreateLinkedNote { name, from, cursor } => self.create_linked_note(&name, &from, cursor),
                Action::ConvertCanvas { rel, new_tab } => drop(self.convert_canvas(&rel, new_tab)),
                Action::AskLiftHeadings(text) => self.open_paste_modal(Modal::LiftPaste { text }),
                Action::ShiftHeadings(rel) => self.shift_headings(&rel),
                Action::PasteText(text) => {
                    if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) {
                        tab.editor.pending_paste = Some(text);
                    }
                }
                Action::Move { from, into } => self.move_action(&from, &into),
                // the template actions were done above
                _ => {}
            }
        }
    }

    /// Is a modal dialog open, so that Shale's own shortcuts (the keymap's actions of every scope
    /// and the editor's keys) do not fire (KEY-038)? The one place every dispatcher asks; the dialog's
    /// own keys (Enter, Tab, text, Esc, the key capture of the Keybindings tab) are no keymap
    /// action and are not affected.
    pub(crate) fn shortcuts_blocked(&self) -> bool {
        self.modal.is_some() || self.close_hold.asking() || self.repo_ask_shown() || self.publish_ask_shown() || self.remote_confirm_shown() || self.redirect_ask_shown()
    }

    /// The key of *Open the user guide* (F1 by default) under a modal dialog (KEY-038): the dialog is
    /// asked to close the way Esc closes it (so its own close path runs: stopped jobs, focus back),
    /// and the guide opens once it is gone (`guide_after_dialog`). Nothing while a key is being
    /// recorded or confirmed in the Keybindings tab: there F1 is the key being bound.
    fn guide_key_under_dialog(&mut self, ui: &Ui) {
        let capturing = self.keymap.recording || matches!(&self.modal, Some(Modal::Settings { keys, .. }) if keys.capturing());
        if capturing {
            self.guide_after_dialog = 0;
            return;
        }
        if ui.input_mut(|i| self.keymap.take(i, KeyAction::UserGuide)) {
            // F1 is no Esc: a dialog that holds text or input that is not written is not closed for the guide (#1519); the key is used up, and the message says why
            if self.refuse_for_dialog() {
                self.guide_after_dialog = 0;
                return;
            }
            let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
            ui.input_mut(|i| i.events.push(esc));
            self.guide_after_dialog = 3;
            ui.ctx().request_repaint();
        } else if self.guide_after_dialog > 0 {
            // the dialog did not close (a popup took the Esc, a question stayed): wait a few frames, then give up,
            // so the guide never opens later when the person closes the dialog by hand. The frames are asked
            // for, so the wait is no longer than a few frames in time, too.
            self.guide_after_dialog -= 1;
            ui.ctx().request_repaint();
        }
    }

    pub(crate) fn shortcuts(&mut self, ui: &Ui) {
        // Esc closes the peek of a use of a formula SVG, which is open over the builder's dialog (EDIT-152)
        if self.uses_peek() {
            self.boards_keys(ui);
        }
        if self.shortcuts_blocked() {
            // a half typed sequence is forgotten; the keys stay for the dialog
            for scope in Scope::ALL {
                self.keymap.cancel(scope);
            }
            self.guide_key_under_dialog(ui);
            return;
        }
        if std::mem::take(&mut self.guide_after_dialog) > 0 {
            self.open_user_guide();
        }
        // mouse side buttons: back / forward through the notes opened in this tab
        // Ctrl+0 to Ctrl+9 and Space w h / l (like vim's window moves): keyboard into the sidebar / the panes;
        // Ctrl+Shift+E: the file list; all of them are in the key registry (KEY-001)
        // the keys of the scope Editor come first: one of them that is also a Global key (Ctrl+H, KEY-051) is its own and never the Global action's
        if self.vault.is_some() && self.editor_keys_active(ui.ctx()) {
            if let Some(a) = self.poll_beside_list(ui, Scope::Editor, false) {
                self.note_key(ui.ctx(), a);
            }
        } else {
            self.keymap.cancel(Scope::Editor);
        }
        // the buttons of the chat's input box come first as well, while that box has the keyboard (CHAT-522)
        if std::mem::take(&mut self.chat.composer.focused) {
            if let Some(a) = self.chat_box_key(ui) {
                self.chat.composer.press(a);
            }
        } else {
            self.keymap.cancel(Scope::CHAT_BOX);
        }
        self.vim_alternate_first(ui);
        let action = self.global_key(ui);
        let is = |k: KeyAction| action == Some(k);
        let (mail_view, quick, new_note, toggle, back, fwd) = (is(KeyAction::MailView), is(KeyAction::QuickSwitcher), is(KeyAction::NewNote), is(KeyAction::ToggleReading), is(KeyAction::Back), is(KeyAction::Forward));
        // over a graph, the keys of Back and Forward and the side buttons of the mouse walk its filter, not the notes (LINK-055)
        let (back, fwd, mouse_back, mouse_fwd) = self.graph_takes_history_keys(ui, back, fwd);
        let (close, search, save, settings, files, to_sidebar, to_editor) =
            (is(KeyAction::CloseTab), is(KeyAction::Search), is(KeyAction::Save), is(KeyAction::Settings), is(KeyAction::ShowFiles), is(KeyAction::FocusSidebar), is(KeyAction::FocusEditor));
        if self.vault.is_none() {
            return;
        }
        self.tab_action(action, ui.ctx());
        if is(KeyAction::SplitRight) {
            self.split_right();
        } else if is(KeyAction::NextPane) {
            self.step_pane(1);
        } else if is(KeyAction::PrevPane) {
            self.step_pane(-1);
        } else if is(KeyAction::ClosePane) {
            self.close_pane(self.panes.focused);
        }
        // the thread of the note (KEY-050)
        match action {
            Some(KeyAction::ThreadPrevious) => self.step_thread(-1),
            Some(KeyAction::ThreadNext) => self.step_thread(1),
            Some(KeyAction::ThreadOverview) => self.show_thread_overview(ui.ctx()),
            // the focus timer (FOCUS-014)
            Some(KeyAction::FocusToggle) => self.focus_toggle(),
            Some(KeyAction::FocusSkip) => self.focus_skip(),
            _ => {}
        }
        // Ctrl+Shift+O, Ctrl+Shift+T and Ctrl+0 to Ctrl+9 (KEY-074, KEY-075)
        self.extra_global_keys(ui.ctx(), action);
        self.palette_keys(ui.ctx(), action);
        // the alternate view from every view, also mail and drawings (KEY-011)
        if is(KeyAction::AlternateView) && self.modal.is_none() {
            self.swap_alternate();
        }
        // the Alt keys of the ribbon (KEY-015): what a click on the item or the sidebar toggle does
        if self.modal.is_none() {
            if let Some(item) = action.and_then(KeyAction::ribbon_slot).and_then(|n| self.side.drawn_ribbon().nth(n)) {
                self.ribbon_click(item);
            } else if is(KeyAction::SidebarLeft) {
                self.toggle_left_sidebar();
            } else if is(KeyAction::SidebarRight) {
                self.toggle_right_sidebar();
            }
        }
        // the keys of the open link preview come before everything the editor reads (EDIT-035)
        self.link_preview_keys(ui);
        // Esc closes the peek of a card, also while its editor has the keyboard (BOARD-012)
        self.boards_keys(ui);
        // the Alt keys of the buttons of a note, with the keyboard in its text or not (KEY-014, KEY-015)
        self.note_view_keys(ui);
        // Space sequences: the search and find keys of the main views (KEY-040), and with Vim-style
        // normal mode (EDIT-015) its own; both start with Space, so one sequence reads both. A half
        // typed one is forgotten when the keys are not read any more
        let normal = self.normal_keys_active(ui.ctx());
        // the panes of vim's Space w (KEY-075): left and right as the two Global actions, next and previous as F6 / Shift+F6
        let (mut pane_left, mut pane_right) = (false, false);
        // the task row under the pointer is only the one the views drew in the last frame
        let hovered_task = crate::reader::take_hovered_task(ui.ctx());
        if normal || self.main_keys_active(ui.ctx()) {
            let scopes: &[Scope] = if normal { &[Scope::MainViews, Scope::EditorNormal] } else { &[Scope::MainViews] };
            match ui.input_mut(|i| self.keymap.poll_in(i, scopes)) {
                Some(KeyAction::NormalAlternate) => self.swap_alternate(),
                Some(KeyAction::NormalPaneLeft) => pane_left = true,
                Some(KeyAction::NormalPaneRight) => pane_right = true,
                Some(a) if key_moves::is_vim_view_key(a) => self.vim_view_key(ui.ctx(), a),
                Some(KeyAction::NormalFindFile) => self.open_modal(Modal::Picker(crate::picker::Picker::new(crate::picker::Source::FileNames))),
                Some(KeyAction::NormalSearchAll) => self.open_modal(Modal::Picker(crate::picker::Picker::new(crate::picker::Source::Everything))),
                Some(KeyAction::NormalToggleTask) => self.toggle_task_key(ui.ctx(), hovered_task),
                Some(KeyAction::MainBoards) => self.show_view(View::Boards, false),
                Some(KeyAction::NormalLinkPreview) => self.link_preview_key(ui.ctx()),
                _ => {}
            }
        } else {
            self.keymap.cancel(Scope::MainViews);
            self.keymap.cancel(Scope::EditorNormal);
        }
        // the keys of the boards (KEY-078): their own scope, so Shift+H / Shift+L clash with nothing of the views
        self.boards_poll(ui);
        if mail_view {
            self.show_view(View::mail(), false);
        }
        if quick {
            self.open_modal(Modal::QuickSwitch { query: String::new(), sel: 0 });
        }
        if new_note {
            self.new_note_flow(ui.ctx());
        }
        if toggle {
            self.toggle_reading_view();
        }
        self.move_keyboard(ui.ctx(), files, to_sidebar || pane_left, to_editor || pane_right);
        if back || mouse_back {
            self.go_back();
        }
        if fwd || mouse_fwd {
            self.go_forward();
        }
        if close {
            let a = self.tabbar.active;
            self.close_tab(a);
        }
        if search {
            self.show_left_view(LeftPanel::Search);
            self.search.focus = true;
        }
        if save {
            self.save_everything();
            self.toast("Saved");
        }
        if settings {
            self.open_settings(crate::settings::last_tab(ui.ctx()));
        }
        if is(KeyAction::UserGuide) {
            self.open_user_guide();
        }
        self.report_keys(&is);
        if is(KeyAction::KeymapView) {
            self.show_view(View::Keymap, false);
        }
    }

    /// Open the Settings dialog on this tab.
    pub fn open_settings(&mut self, tab: SettingsTab) {
        let vault_path = self.cfg.vault.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        self.open_modal(Modal::Settings { vault_path, tab, keys: Box::default(), find: Box::default() });
    }

    /// Open the Settings dialog at the setting `id` of the table (`settings::registry`): its tab, scrolled to the row, which pulses (BOOK-033).
    pub fn open_setting(&mut self, id: &str) {
        let Some(entry) = crate::settings::registry::entry(id) else { return };
        match entry.tab {
            // an add-on that is not there opens the Add-ons page and says so (EXT-235)
            SettingsTab::Addon(key) if !crate::settings::addon_tabs::is_host(key.id()) => self.open_addon_page(key.id(), None),
            tab => self.open_settings(tab),
        }
        if let Some(Modal::Settings { find, .. }) = &mut self.modal {
            find.go_to(entry.id.to_string());
        }
    }

    fn screenshot_tick(&mut self, ui: &Ui) {
        self.frames += 1;
        let Some(path) = self.shot.path.clone() else { return };
        // the caption and the pointer of a recording (DEV-142, DEV-143)
        crate::script::pace::paint(ui.ctx(), &self.script.pace);
        ui.ctx().request_repaint();
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        if self.script.report.failure().is_some() {
            self.failed_tick(ui, &path);
            return;
        }
        if self.shot.recording() {
            self.record_tick(ui, path);
            self.send_close_when_done(ui);
            return;
        }
        if self.frames >= 120 && self.script.finished() && self.frames >= self.script.last_frame + 12 && !self.shot.requested {
            self.shot.requested = true;
            self.write_report();
            let done = self.shot.done.clone();
            ui.ctx().request_screenshot(move |img| {
                screenshot::save_png(&img, &path);
                done.store(true, Ordering::SeqCst);
            });
        }
        if self.shot.done.load(Ordering::SeqCst) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // a stall (the waits and checks have their own timeouts, which the limit allows for)
        if self.frames > self.script.last_frame + 900 + 60 * self.script.timeout.as_secs().min(3600) as u32 {
            self.run_failed("the run timed out");
        }
    }
}

impl ShaleApp {
    /// Testing aid (`--keys`): print the texts drawn in the last frame, with their places.
    fn dump_texts(&self) {
        for (t, r) in &self.script.texts {
            eprintln!("script: {:?} at {:.0},{:.0}", t.chars().take(60).collect::<String>(), r.center().x, r.center().y);
        }
    }

    /// A check of the script failed (DEV-082): say which, with the drawn texts, write the report,
    /// and leave the rest to `screenshot_tick`, which saves the picture and ends the run.
    fn script_failed(&mut self, step: &crate::script::Step, message: &str) {
        let (index, text) = self.script.report.failed_step().map(|s| (s.index, s.step.clone())).unwrap_or((0, format!("{step:?}")));
        self.dump_texts();
        eprintln!("script: step {index} `{text}` failed: {message}");
        self.write_report();
    }

    /// Testing aid (`--keys`): add the next scripted step to this frame's input.
    fn feed_script(&mut self, raw: &mut egui::RawInput) {
        use crate::script::{Button, Step};
        // (a vault that is still being read holds the script: the window has nothing to type into; a step goes every
        // `pace:step` frames, 6 unless a script says otherwise, and typing and gliding go on between steps, DEV-140)
        if self.frames < 30 || self.vault_load.is_loading() || self.move_job.running() || self.feed_pace(raw) || self.script.steps.is_empty() || !self.script.pace.due(self.frames) {
            return;
        }
        let Some(step) = self.script.pop() else { return };
        self.script.last_frame = self.frames;
        // a wait (a view that fills in later) holds the whole script until its text is drawn, a check
        // fails the run when it does not hold in time (DEV-080, DEV-081)
        let vault = self.vault.as_ref().map(|v| v.root.clone());
        match self.script.check(&step, vault.as_deref()) {
            Some(crate::script::Verdict::Fail(message)) => return self.script_failed(&step, &message),
            Some(_) => return,
            None => {}
        }
        if let Some(message) = self.script.missing_label(&step) {
            self.script.steps.clear();
            self.script.report.fail(message.clone());
            self.script.exit_code = 3;
            return self.script_failed(&step, &message);
        }
        if self.glide_start(&step, raw) {
            return;
        }
        let key_event = |name: &str| {
            let (mods, k) = crate::script::split_key(name, cfg!(target_os = "macos"));
            let key = Key::from_name(k).unwrap_or(Key::Escape);
            vec![egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: mods }, egui::Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers: mods }]
        };
        let button = |pos, button, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        let left = egui::PointerButton::Primary;
        match &step {
            Step::Text(t) => raw.events.push(egui::Event::Text(t.clone())),
            Step::Key(k) => raw.events.extend(key_event(k)),
            Step::Move(t) => raw.events.push(egui::Event::PointerMoved(self.script.point(t))),
            Step::Down(t) => {
                let pos = self.script.point(t);
                raw.events.extend([egui::Event::PointerMoved(pos), button(pos, left, true)]);
            }
            Step::Up(t) => {
                let pos = self.script.point(t);
                raw.events.extend([egui::Event::PointerMoved(pos), button(pos, left, false)]);
            }
            Step::Click(t, b) => {
                let pos = self.script.point(t);
                let b = if *b == Button::Right { egui::PointerButton::Secondary } else { left };
                raw.events.extend([egui::Event::PointerMoved(pos), button(pos, b, true), button(pos, b, false)]);
            }
            Step::DoubleClick(t) => {
                let pos = self.script.point(t);
                raw.events.extend([egui::Event::PointerMoved(pos), button(pos, left, true), button(pos, left, false), button(pos, left, true), button(pos, left, false)]);
            }
            Step::Drag(from, to) => {
                // press, two moves on the way, release: one step each, so the window sees a drag
                let (a, b) = (self.script.point(from), self.script.point(to));
                let at = |f: f32| crate::script::Target::At(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f);
                let steps = [Step::Down(at(0.0)), Step::Move(at(0.1)), Step::Move(at(0.5)), Step::Move(at(1.0)), Step::Up(at(1.0))];
                for s in steps.into_iter().rev() {
                    self.script.push_front(s);
                }
            }
            Step::Scroll(dy) => {
                // the mouse wheel at the pointer, in points (positive: down)
                raw.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -dy), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel });
            }
            Step::Wait(n) => {
                if *n > 1 {
                    self.script.push_front(Step::Wait(n - 1));
                }
            }
            Step::WaitFor(..) | Step::Expect(..) | Step::Absent(..) | Step::ExpectFile(..) | Step::AbsentFile(..) | Step::ExpectPdf(..) | Step::AbsentPdf(..) | Step::ServerWait(..) => {}
            Step::Timeout(secs) => self.script.timeout = Duration::from_secs(u64::from(*secs)),
            Step::ExpectConfig(_) | Step::AbsentConfig(_) => {}
            // (only a run that keeps its settings file may replace it, and only one that listens may start a second process:
            // else the step would touch the person's own file, or talk to nothing, DEV-102, DEV-104; the runner is asked to change a test server, DEV-105)
            Step::WriteConfig(_) | Step::Server(_) | Step::SpawnMcp(_) => {
                if let Err(message) = self.feed_live(&step) {
                    self.script.steps.clear();
                    self.script.report.fail(message.clone());
                    return self.script_failed(&step, &message);
                }
            }
            Step::Drop(..) | Step::DropData(_) => self.feed_drop(raw, &step),
            Step::Pace(..) | Step::Say(_) | Step::Pointer(_) => self.script.pace.apply(&step),
            Step::Type(text) => {
                self.script.pace.start_typing(text, self.frames);
                self.script.pace.tick(self.frames, &mut raw.events);
            }
            Step::Dump => self.dump_texts(),
            Step::FocusEnd => {
                if let (Some(t), Some(p)) = (self.tabbar.tabs.get(self.tabbar.active), self.current_path()) {
                    let n = self.notes.get(&p).map(|d| d.text.chars().count()).unwrap_or(0);
                    let id = t.id;
                    if let Some(t) = self.tabbar.tabs.iter_mut().find(|t| t.id == id) {
                        t.editor.pending_cursor = Some(n);
                    }
                }
            }
        }
        self.debug_step(&format!("{step:?}"));
    }

    /// Passwords are typed in the calendar and mail account settings and in every other password
    /// field (`secrets::password_edit`): no key of theirs is recorded (MAIL-041, SEC-009).
    pub(crate) fn input_is_secret(&self) -> bool {
        self.modal.as_ref().is_some_and(Modal::is_secret_input) | crate::secrets::secret_field_shown()
    }
}

/// U+0000 in the text of a paste, typed text or a committed IME text becomes U+FFFD (CommonMark 2.3: it is shown, nothing is lost; a note with a
/// NUL is not read, #1487). Whether a **paste** had one, so that the person is told once.
fn replace_nul_in_input(events: &mut [egui::Event]) -> bool {
    let mut pasted = false;
    for event in events {
        let (text, is_paste) = match event {
            egui::Event::Paste(t) => (t, true),
            egui::Event::Text(t) | egui::Event::Ime(egui::ImeEvent::Commit(t)) => (t, false),
            _ => continue,
        };
        let fixed = match crate::remote_text::replace_nul(text.as_str()) {
            std::borrow::Cow::Owned(new) => Some(new),
            std::borrow::Cow::Borrowed(_) => None,
        };
        if let Some(new) = fixed {
            *text = new;
            pasted |= is_paste;
        }
    }
    pasted
}

impl eframe::App for ShaleApp {
    /// Testing aid: feed scripted keys into the real window, one step every few frames.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if std::env::var_os("SHALE_DEBUG").is_some() && !self.script.steps.is_empty() {
            eprintln!("focus: {:?} wants_keys={}", ctx.memory(|m| m.focused()), ctx.egui_wants_keyboard_input());
        }
        // a window without a window manager (the private X display of the pictures) never gets the
        // focus from the system; the picture shows the window as a person would see it, focused
        if self.shot.path.is_some() {
            raw.focused = true;
            // the captions of a recording have a strip of their own below what the program draws (DEV-142)
            self.script.pace.reserve_strip(&mut raw.screen_rect);
        }
        self.feed_script(raw);
        // a window that is not a picture run (`--keys` with `--dev`, or in the fence with a lost display, DATA-029) asks for no frame of its own, and the script
        // only goes on with frames: it asks for the next one as long as a step is left (DEV-080)
        if !self.script.steps.is_empty() {
            ctx.request_repaint();
        }
        self.feed_replay(raw);
        // the one place that sees pasted and IME text before any widget: the editor, table cells, Vim paste, capture and the answers of a template
        // all get text without a NUL (#1487)
        if replace_nul_in_input(&mut raw.events) {
            self.toast("A NUL character in the pasted text was replaced by \u{fffd}.");
        }
        if let Some(message) = self.drag.paste.arrive(ctx, raw) {
            self.toast(message);
        }
        self.events_frame(ctx, raw);
    }

    /// Every pass, also one without a frame: the system may have asked the program to end (DATA-038).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.events.frame_log.begin();
        self.session_end_tick(ctx);
        // a close that would lose text is held and asked about (DATA-037), after the system's request had its way
        self.close_hold_tick(ctx);
        self.note_for_crash(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.run_frame(ui);
        self.events.frame_log.end(ui.ctx().will_discard(), frame.info().cpu_usage);
    }

    fn on_exit(&mut self) {
        // first: the end of the program below may end the process
        self.events.frame_log.finish();
        // the saving is `program_end::end_program`; after the end of a session it is done and this does nothing
        self.leave_on_exit();
    }
}

impl ShaleApp {
    /// The title of the window: the open vault's name, then Shale (VAULT-031).
    fn window_title(&self) -> String {
        match self.vault.as_ref() {
            Some(v) => format!("{} – Shale", self.cfg.vaults.label_of(&v.root)),
            None => "Shale".into(),
        }
    }

    /// What the views below the window ask for in a frame without a way to the settings: set before anything is drawn.
    fn hand_settings_to_views(&mut self, ctx: &egui::Context) {
        self.interface_size_tick(ctx);
        // the open vault's own callout types are the ones every parse resolves a word through (EDIT-162)
        let settings = &self.vdata.settings;
        crate::callout::custom::set(&settings.callout_types);
        // and the vault's own words for attendee lists (CFG-097)
        crate::callout::attendees::set(&settings.attendee_words, &settings.attendee_word, &settings.callout_types);
        // the colours of the people: counted in the background, and the snapshot the editor, the reader and the cards ask (PPL-008)
        self.person_colours_tick();
        crate::properties_ui::set_week_monday(ctx, self.cfg.calendar.week_starts_monday);
        self.keymap.publish_link_switch(ctx);
        self.list_paperless_source();
        self.follow_link_searches(ctx);
        // (`set_own` changes nothing when the types are the same; they are no part of what a move reads)
        if let Some(v) = self.vault.uncounted().as_mut() {
            v.prop_types.set_own(&self.vdata.settings.property_types);
        }
    }

    /// The window below the menus: the start screen, or the tabs of the vault.
    fn main_view(&mut self, ui: &mut Ui) {
        if (self.vault.is_none() || self.vault_load.is_loading()) && self.release_notes.on_start_screen {
            self.release_notes_start_screen(ui);
        } else if self.vault.is_none() || self.vault_load.is_loading() {
            self.welcome(ui);
        } else {
            self.layout(ui);
        }
        // what a paste left for an editor that was not drawn goes into its note (EDIT-019)
        self.deliver_left_inserts();
    }

    /// Makes the fonts follow the settings and says what could not be had (CFG-035).
    fn fonts_tick(&mut self, ctx: &egui::Context) {
        if let Some(m) = self.fonts.sync(ctx, &self.cfg.fonts) {
            self.toast(m);
        }
        // asked in every frame, so that egui keeps what tells a dropped glyph atlas (CFG-062)
        crate::fonts::atlas(ctx);
    }

    /// One frame of the window (the body of `eframe::App::ui`; tests call it directly).
    pub(crate) fn run_frame(&mut self, ui: &mut Ui) {
        // what was typed ahead of the field that opens is put back before anything reads the input (KEY-092)
        crate::typed_ahead::bring_back(ui.ctx());
        // the end of a session saved everything and holds the vault's files until the process ends: nothing is drawn or saved any more (DATA-038)
        if self.frame_taken(ui) {
            return;
        }
        self.hand_settings_to_views(ui.ctx());
        crate::overlay::begin_frame(ui.ctx());
        self.observers_begin(ui);
        self.drag.begin_frame();
        self.screenshot_tick(ui);
        self.cursor_blink_tick(ui.ctx());
        let title = self.window_title();
        if self.title_applied != title {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title_applied = title;
        }
        // the layout the user switched to is the default (KEY-071), and with it the defaults of the layout (KEY-069)
        if let Some(follow) = &mut self.layout_follow {
            self.default_layout = follow.poll(std::time::Instant::now());
        }
        self.keymap.set_layout(self.cfg.keyboard_layout(self.default_layout));
        self.keyboard_frame(ui.ctx());
        self.search_worker.begin_frame(ui.ctx());
        self.focus_overlay_keys(ui.ctx());
        self.menu_and_shortcuts(ui);
        self.autosave();
        self.graph_frame();
        self.state_tick(ui.ctx());
        self.settings_file_tick(ui.ctx());
        self.sync_look(ui.ctx());
        self.fonts_tick(ui.ctx());
        self.undo.tick(unix_now());
        for p in self.undo.take_problems() {
            self.toast(p);
        }
        self.file_safety_tick(ui.ctx());
        let ctx = ui.ctx().clone();
        self.media_tick(&ctx);
        self.file_copies_tick();
        self.media_index_tick(&ctx);
        self.diagram_index_tick(&ctx);
        self.clip_import_tick(&ctx);
        self.outside_open_tick();
        self.tex_tick(&ctx);
        self.git_tick(&ctx);
        self.update_tick(&ctx);
        self.release_notes_tick();
        self.focus_tick(&ctx);
        self.take_handover(&ctx);
        self.remote_tick(&ctx);
        // the move of the source folders runs before any sync of the vault (ADDON-023)
        self.addons_move_tick(&ctx);
        self.sync_tick(&ctx);
        self.publish_tick(&ctx);
        self.sink_marks_tick(&ctx);
        self.vault_leave_tick();
        self.history_tick(&ctx);
        self.trash_tick(&ctx);
        self.mail_tick(&ctx);
        self.addons_tick(&ctx);
        self.addon_ui_tick(&ctx);
        self.dms_tick(&ctx);
        self.notify_tick(&ctx);
        if self.calendar.poll() {
            ui.ctx().request_repaint();
        }
        self.ctx.get_or_insert_with(|| ui.ctx().clone());
        let mut finished = Vec::new();
        self.cal.jobs.retain(|(job, sid)| match crate::calendar::store::job_result(job) {
            Some(r) => {
                finished.push((job.clone(), r, sid.clone()));
                false
            }
            None => true,
        });
        for (job, r, sid) in finished {
            self.calendar.job_done(&job, r.is_ok());
            self.calendar.after_write(&[sid]);
            match r {
                Ok(m) | Err(m) => self.toast(m),
            }
        }
        if !self.cal.jobs.is_empty() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if self.calendar.is_loading() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        self.vault_load_tick(ui.ctx());
        self.presence.poll();
        self.rescan_tick(ui.ctx());

        crate::web_images::configure(ui.ctx(), self.cfg.web_images, self.usage.places.web_pictures.clone());
        // the query blocks drawn last frame are searched and followed before they are drawn again (QUERY-034)
        self.query_blocks.tick(ui.ctx(), &mut self.search_worker, self.vault.as_ref());
        self.main_view(ui);
        self.feed_ticks(ui.ctx());
        self.link_preview_ui(ui);
        self.modals(ui);
        self.context_menus_tick(ui.ctx());
        self.pick_tick(ui.ctx());
        self.update_dialogs(ui.ctx());
        self.handle_drops(ui);
        self.learn_tags_tick();
        self.bib_tick(ui.ctx());
        self.usage_tick();
        self.paint_focus_overlay(ui);
        self.paint_notices(ui);
        self.observers_end(ui.ctx());
        if !self.script.steps.is_empty() {
            self.script.note_texts(ui.ctx());
        }
        self.process_actions();
        self.frame_end(ui.ctx());
    }
}

/// After a rename or move that could not update the links in every note (VAULT-016): exactly
/// which notes were updated and which were not. `None` when all went well.
/// The clock the undo histories use: unix seconds.
/// The vault a start without `--vault` reopens (VAULT-006): the one opened last, when the setting
/// "Reopen the last vault at start" is on and its folder is still there. A folder that is gone is not made again (VAULT-038): the start dialog shows.
fn last_vault(cfg: &Config) -> Option<PathBuf> {
    cfg.vault.clone().filter(|p| cfg.reopen_last_vault && p.is_dir())
}

/// Screenshots and scripted checks: what the environment sets in the settings.
fn screenshot_overrides(opts: &Options, cfg: &mut Config) {
    if opts.screenshot.is_none() {
        return;
    }
    // vim-lite: SHALE_VIM=1 turns it on
    cfg.vim_mode |= std::env::var("SHALE_VIM").as_deref() == Ok("1");
    // SHALE_THEME=Catppuccin_Latte picks a theme (a `_` stands for a space)
    if let Ok(name) = std::env::var("SHALE_THEME") {
        cfg.theme.name = name.replace('_', " ");
    }
}

/// The install of the built-in Zammad moves to the add-on, once (EXT-108); a part that cannot move yet is told and tried again. True: the settings changed.
fn migrate_config(cfg: &mut Config, problem: &mut Option<String>) -> bool {
    let moved = crate::addons::migrate_zammad::run_config(cfg, crate::userdirs::data_dir().as_deref());
    let changed = moved.changed | crate::addons::defaults::apply_system(cfg);
    if !moved.problems.is_empty() {
        *problem = Some([problem.take(), Some(moved.problems.join(" "))].into_iter().flatten().collect::<Vec<_>>().join(" "));
    }
    changed
}

/// Which vault to open: --vault, else (normal start) the last one, else a demo for screenshots.
fn start_vault_path(opts: &Options, cfg: &mut Config) -> Option<PathBuf> {
    match (&opts.vault, &opts.screenshot) {
        (Some(v), _) => Some(v.clone()),
        // screenshots: the start screen with some known vaults, the one opened last gone
        (None, Some(_)) if opts.view.as_deref() == Some("start") => {
            seed_start_screen(cfg);
            None
        }
        (None, Some(_)) => {
            // one folder per run: pictures made at the same time must not wipe each other's vault
            let d = crate::userdirs::temp_dir().join(format!("shale-demo-{}", std::process::id())).join("userguide");
            let _ = std::fs::remove_dir_all(&d);
            let _ = crate::userguide::write_demo_vault(&d);
            Some(d)
        }
        (None, None) => last_vault(cfg),
    }
}

/// Screenshots (`--view start`): known vaults for the start screen, three whose folders exist and
/// the one opened last, which is gone (VAULT-022).
fn seed_start_screen(cfg: &mut Config) {
    let base = crate::userdirs::temp_dir().join("shale-start-screen");
    let _ = std::fs::remove_dir_all(&base);
    for (folder, name) in [("Reading list", "Reading list"), ("Thesis", "Thesis"), ("Work", "Work notes"), ("Old project", "Old project")] {
        let dir = base.join(folder);
        if folder != "Old project" {
            let _ = std::fs::create_dir_all(&dir);
        }
        cfg.vaults.add(&dir);
        let _ = cfg.vaults.rename(&dir, name);
    }
    cfg.vault = Some(base.join("Old project"));
}

fn unix_now() -> u64 {
    crate::scheduler::unix_now()
}

/// How many of the notes whose links were updated a message about the others names (#1809).
const NAMED_UPDATED: usize = 5;

fn rewrite_problems(what: &str, changed: &[PathBuf], failed: &[(PathBuf, String)]) -> Option<String> {
    if failed.is_empty() {
        return None;
    }
    let not: Vec<String> = failed.iter().map(|(p, why)| format!("“{}” ({why})", rel_to_string(p))).collect();
    let mut names: Vec<String> = changed.iter().take(NAMED_UPDATED).map(|p| format!("“{}”", rel_to_string(p))).collect();
    if changed.len() > NAMED_UPDATED {
        names.push(format!("and {} more", changed.len() - NAMED_UPDATED));
    }
    let done = if changed.is_empty() { "no note was updated".to_string() } else { format!("updated: {}", names.join(", ")) };
    Some(format!("{what}, but the links in {} note(s) could not be updated: {}. {done}. Links in those notes may point to the old name.", failed.len(), not.join(", ")))
}

/// The message after a save found the file changed by another program (DATA-003).
pub(crate) fn conflict_message(name: &str, copy: &str) -> crate::messages::Message {
    let text = format!("“{name}” was changed by another program while you were editing it. Your version is saved as “{copy}”; the other version stays in “{name}”.");
    crate::messages::Message::new(text).link(copy, crate::messages::Target::Note(copy.into())).link(name, crate::messages::Target::Note(name.into()))
}

/// The end of a rename / move message for the formula SVGs of the notes that could not follow them (VAULT-049).
fn formula_problems(u: &crate::vault::LinkUpdate) -> String {
    if u.formula_failures.is_empty() {
        return String::new();
    }
    let list: Vec<String> = u.formula_failures.iter().map(|(p, why)| format!("“{}” ({why})", rel_to_string(p))).collect();
    format!(". Formula SVGs that could not follow the note: {}", list.join(", "))
}

/// The end of a rename / move message: how many files got new links (canvases included, EDIT-190).
fn links_message(u: &crate::vault::LinkUpdate) -> String {
    let mut out = String::new();
    if !u.changed.is_empty() {
        out.push_str(&format!(" and updated links in {} file(s)", u.changed.len()));
    }
    out
}

pub fn handle_editor_action(app_actions: &mut Vec<Action>, a: EditorAction, from: &Path) {
    match a {
        EditorAction::OpenLink { target, heading, new_tab, at } => app_actions.push(Action::OpenLink { target, heading, at, from: Some(from.to_path_buf()), new_tab }),
        EditorAction::LinkDownload(request) => app_actions.push(Action::LinkDownload { request, note: from.to_path_buf() }),
        EditorAction::PaperlessPick { id, title, link, flip } => app_actions.push(Action::PaperlessPick { id, title, link, note: from.to_path_buf(), flip }),
        EditorAction::OpenUrl(url) => app_actions.push(Action::OpenUrl(url)),
        EditorAction::Say(message) => app_actions.push(Action::Toast(message)),
        EditorAction::InsertGroup => app_actions.push(Action::InsertGroup),
        EditorAction::OpenChip(url) => app_actions.push(Action::OpenChip(url)),
        EditorAction::OpenDay(day) => app_actions.push(Action::open_calendar_day(day)),
        EditorAction::FilesChanged => app_actions.push(Action::Rescan),
        EditorAction::Pasted(msg) => {
            app_actions.push(Action::Rescan);
            app_actions.push(Action::Toast(msg));
        }
        EditorAction::CreatePerson(name) => app_actions.push(Action::CreatePerson(name)),
        EditorAction::CreateLinkedNote { name, cursor } => app_actions.push(Action::CreateLinkedNote { name, from: from.to_path_buf(), cursor }),
        EditorAction::AddBlockId { note, line, text, id } => app_actions.push(Action::AddBlockId { from: from.to_path_buf(), note, line, text, id }),
        EditorAction::AskLiftHeadings(text) => app_actions.push(Action::AskLiftHeadings(text)),
        EditorAction::CopyOutside(target) => app_actions.push(Action::CopyOutside { rel: from.to_path_buf(), target: Some(target) }),
        EditorAction::OpenVaultSettings => app_actions.push(Action::OpenVaultSettings),
        EditorAction::Property(a) => handle_reader_action(app_actions, a, from),
    }
}

pub fn handle_reader_action(app_actions: &mut Vec<Action>, a: ReaderAction, from: &Path) {
    match a {
        ReaderAction::OpenLink { target, heading, new_tab, at } => app_actions.push(Action::OpenLink { target, heading, at, from: Some(from.to_path_buf()), new_tab }),
        ReaderAction::ToggleTask(offset) => app_actions.push(Action::ToggleTask { rel: from.to_path_buf(), offset, listed: false }),
        ReaderAction::SetProperty { key, value } => app_actions.push(Action::SetProperty { rel: from.to_path_buf(), key, value }),
        ReaderAction::MatchContact(decision) => app_actions.push(Action::MatchContact { rel: from.to_path_buf(), decision }),
        ReaderAction::Waiting(entry, answer) => app_actions.push(Action::Waiting(Box::new(crate::unlinked::approve::Act::Answer(vec![*entry], answer)))),
        ReaderAction::RemoveProperty(key) => app_actions.push(Action::RemoveProperty { rel: from.to_path_buf(), key }),
        ReaderAction::AddProperty { key, ty } => app_actions.push(Action::AddProperty { rel: from.to_path_buf(), key, ty }),
        ReaderAction::DeclareType { key, ty } => app_actions.push(Action::DeclareType { rel: from.to_path_buf(), key, ty }),
        ReaderAction::ToggleCallout { offset, to } => app_actions.push(Action::FoldCallout { rel: from.to_path_buf(), offset, to }),
        ReaderAction::AddAttendee { offset } => app_actions.push(Action::AddAttendee { rel: from.to_path_buf(), offset }),
        ReaderAction::OpenFile(rel) => app_actions.push(Action::Open { rel, new_tab: false }),
        ReaderAction::OpenInProgram(rel) => app_actions.push(Action::OpenInProgram(rel)),
        ReaderAction::OpenUrl(url) => app_actions.push(Action::OpenUrl(url)),
        ReaderAction::OpenChip(url) => app_actions.push(Action::OpenChip(url)),
        ReaderAction::OpenDay(day) => app_actions.push(Action::open_calendar_day(day)),
        ReaderAction::CopyOutside(target) => app_actions.push(Action::CopyOutside { rel: from.to_path_buf(), target: Some(target) }),
    }
}

pub fn graph_click(app_actions: &mut Vec<Action>, c: GraphClick) {
    match c {
        GraphClick::Open(rel) => app_actions.push(Action::Open { rel, new_tab: false }),
        GraphClick::OpenAt { rel, line, col } => app_actions.push(Action::GotoMatch { rel, line, col }),
        GraphClick::Create(name) => app_actions.push(Action::OpenLink { target: name, heading: None, at: None, from: None, new_tab: false }),
        // the list of the notes left out is the window's own, the layout, the filter and the rest are the view's: `graph_event`
        GraphClick::LeaveOut(_)
        | GraphClick::BringBack(_)
        | GraphClick::BringAllBack
        | GraphClick::Layout(_)
        | GraphClick::RingsBy(_)
        | GraphClick::Filter(_)
        | GraphClick::Follow(_)
        | GraphClick::Back
        | GraphClick::Forward
        | GraphClick::Colours(_)
        | GraphClick::TagForces(_)
        | GraphClick::Settings
        | GraphClick::Renamed
        | GraphClick::Pull(_)
        | GraphClick::Push(_)
        | GraphClick::OpenSaved(_)
        | GraphClick::Forget(_)
        | GraphClick::Restore(_)
        | GraphClick::RefreshSaved
        | GraphClick::NewView
        | GraphClick::SaveNow => {}
    }
}

pub fn muted(t: impl Into<String>) -> egui::RichText {
    egui::RichText::new(t).color(theme::palette().muted)
}

#[cfg(test)]
mod autosave_limit_tests;
#[cfg(test)]
mod close_hold_tests;
#[cfg(test)]
mod conflict_held_tests;
#[cfg(test)]
mod crash_note_tests;
#[cfg(test)]
mod crash_process_tests;
#[cfg(test)]
mod data_fuzz_tests;
#[cfg(test)]
mod data_tests;
#[cfg(test)]
mod drawing_pdf_tests;
#[cfg(test)]
mod drawing_points_tests;
#[cfg(test)]
mod drawing_shape_tests;
#[cfg(test)]
mod drawing_text_tests;
#[cfg(test)]
mod graph_back_tests;
#[cfg(test)]
mod graph_left_out_tests;
#[cfg(test)]
mod graph_views_tests;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod insert_keys_tests;
#[cfg(test)]
mod job_note_tests;
#[cfg(test)]
mod preview_tick_tests;
#[cfg(test)]
mod program_end_tests;
#[cfg(test)]
mod rescan_tests;
#[cfg(all(test, unix))]
mod session_end_process_tests;
#[cfg(test)]
mod tree_vault_tests;
#[cfg(test)]
mod tree_wake_tests;
#[cfg(test)]
mod vim_undo_tests;
#[cfg(test)]
mod write_failure_tests;
#[cfg(test)]
mod write_lock_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn test_app(tag: &str) -> (ShaleApp, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("app-{tag}"));
        crate::userguide::write_demo_vault(&d).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
        // the window opens the first note of the vault; the tests start on the start note of the guide
        app.open(Path::new("Start here.md"), false);
        // most tests name the notes they make; those of the prefix switch it on
        app.cfg.date_prefix_new_notes = false;
        (app, d)
    }

    // spec: DEV-031
    #[test]
    fn dataflow_vault_open() {
        let (mut app, d) = test_app("dataflow-vault-open");
        let (_, other) = test_app("dataflow-vault-open-other");
        let flow = crate::dataflow::record(|| {
            app.open_vault(&d);
            // the window saves the state of the vault it leaves (the tests do not save, `persist_config` is off)
            app.persist_config = true;
            app.open_vault(&other);
        });
        crate::dataflow::verify(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow/vault-open.md"), "vault_open", &crate::dataflow::render_mermaid(&flow));
    }

    // spec: USE-001, USE-006, USE-012, USE-015, USE-003, USE-017
    #[test]
    fn the_data_usage_dialog_opens_counts_and_clears_and_the_mail_index_waits_for_the_store() {
        use crate::data_usage::{dialog::Ask, CacheId};
        let (mut app, d) = test_app("usage");
        let ctx = egui::Context::default();
        app.ctx = Some(ctx.clone());
        assert!(!app.usage.places.pictures.starts_with(crate::userdirs::cache_dir().unwrap_or_default()) || app.usage.places.pictures.starts_with(std::env::temp_dir()), "a test never sees the real caches");
        assert_eq!(app.usage.places.post_index, None);
        std::fs::create_dir_all(d.join(".shale")).unwrap();
        crate::fsutil::write_atomic(&crate::import::tagwords::file_in(&d), b"{}").unwrap();
        app.open_data_usage();
        assert!(matches!(app.modal, Some(Modal::DataUsage)));
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while (app.usage.saved.is_none() || app.usage.stats.len() < CacheId::all().len()) && std::time::Instant::now() < end {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.run_frame(ui));
            out.textures_delta.clear();
            std::thread::sleep(Duration::from_millis(10));
        }
        let saved = app.usage.saved.clone().unwrap().unwrap();
        assert!(saved.vault.iter().any(|l| l.label == "Notes" && l.files > 0), "{:?}", saved.vault);
        assert_eq!(app.usage.stats[&CacheId::TAG_WORDS].as_ref().unwrap().entries, 1);
        // the mail store is not open: the rebuild is refused with the reason and nothing runs
        app.usage_ask(Ask::Clear(CacheId::MAIL_INDEX));
        assert!(!app.usage.running(CacheId::MAIL_INDEX));
        assert!(app.toasts.iter().any(|(t, _)| t.contains("not now")), "{:?}", app.toasts);
        assert!(app.usage.record.caches[&CacheId::MAIL_INDEX].error.is_some());
        // tag words: cleared, and learned again at once
        app.tag_learner.generation = 0;
        app.usage_ask(Ask::Clear(CacheId::TAG_WORDS));
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while app.usage.running(CacheId::TAG_WORDS) && std::time::Instant::now() < end {
            app.usage_tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!crate::import::tagwords::file_in(&d).exists() || app.tag_learner.running());
        assert_eq!(app.tag_learner.generation, u64::MAX, "learning starts again");
        assert!(app.toasts.iter().any(|(t, _)| t.starts_with("Tag words cleared")), "{:?}", app.toasts);
        // undo histories (USE-017): counted, and a clear empties the files and the loaded histories
        app.undo.open_vault(&d, unix_now());
        app.undo.of(Path::new("Notes and links.md")).checkpoint("one");
        app.undo.of(Path::new("Notes and links.md")).checkpoint("one two");
        app.undo.flush_all();
        app.usage.refresh(|| {});
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while app.usage.any_running() && std::time::Instant::now() < end {
            app.usage_tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(app.usage.stats[&CacheId::UNDO_HISTORIES].as_ref().unwrap().entries, 1);
        app.usage_ask(Ask::Clear(CacheId::UNDO_HISTORIES));
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while app.usage.running(CacheId::UNDO_HISTORIES) && std::time::Instant::now() < end {
            app.usage_tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(app.toasts.iter().any(|(t, _)| t.starts_with("Undo histories cleared")), "{:?}", app.toasts);
        assert_eq!(crate::undo::stats_of_files(&d).entries, 0, "the files are deleted");
        let mut text = "one two".to_string();
        assert_eq!(app.undo.of(Path::new("Notes and links.md")).undo(&mut text), None, "u has nothing to undo after a clear");
        assert!(app.usage_ask(Ask::Open(PathBuf::from("Notes and links.md"))), "opening a file closes the dialog");
        assert_eq!(app.current_path(), Some(PathBuf::from("Notes and links.md")));
        app.usage_ask(Ask::ShowFolder(PathBuf::from("Thesis sample")));
        assert!(app.tree.expanded.contains(Path::new("Thesis sample")));
    }

    // spec: USE-012
    #[test]
    fn clearing_the_mail_index_hands_the_store_over_and_the_finished_clear_makes_it_ready_again() {
        use crate::data_usage::{dialog::Ask, CacheId};
        let (mut app, _d) = test_app("usage-mail-index");
        app.ctx = Some(egui::Context::default());
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while app.mail.ready_store().is_none() && std::time::Instant::now() < end {
            app.mail.tick(&app.cfg.clone(), true);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(app.mail.ready_store().is_some(), "the store of the test app opens");
        app.usage_ask(Ask::Clear(CacheId::MAIL_INDEX));
        assert!(app.usage.running(CacheId::MAIL_INDEX));
        assert!(app.mail.ready_store().is_none(), "while the index is rebuilt nothing may write to it");
        assert!(app.mail.rebuild_blocked().is_some());
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while app.usage.running(CacheId::MAIL_INDEX) && std::time::Instant::now() < end {
            app.usage_tick();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!app.usage.running(CacheId::MAIL_INDEX));
        assert!(app.mail.ready_store().is_some(), "the finished clear gives the store back");
        assert!(app.mail.rebuild_blocked().is_none());
        assert!(!app.toasts.is_empty() && app.toasts.iter().all(|(t, _)| !t.contains("not now")), "a clear says what it did: {:?}", app.toasts);
    }

    // spec: LINK-005, NAV-001
    #[test]
    fn blue_link_opens_existing_note() {
        let (mut app, _d) = test_app("open");
        app.open_link("Notes and links", None, Some(PathBuf::from("Start here.md")), false);
        assert_eq!(app.current_path(), Some(PathBuf::from("Notes and links.md")));
        // back goes to the previous note
        app.go_back();
        assert_eq!(app.current_path(), Some(PathBuf::from("Start here.md")));
    }

    // spec: LINK-015
    #[test]
    fn a_heading_link_puts_the_cursor_on_the_heading_in_the_editor_and_scrolls_the_reading_view_in_the_reading_view() {
        let (mut app, d) = test_app("heading-link");
        std::fs::write(d.join("Roadmap.md"), "# Roadmap\nintro\n## **Plan** v2\ntext\n## Review\n").unwrap();
        app.vault.as_mut().unwrap().rescan();
        let from = Some(PathBuf::from("Start here.md"));
        let tab = |app: &ShaleApp| app.tabbar.active;
        fn active(app: &mut ShaleApp) -> &mut Tab {
            let i = app.tabbar.active;
            &mut app.tabbar.tabs[i]
        }
        // editor: cursor at the start of the line, shown at the top
        app.open_link("Roadmap", Some("plan V2".into()), from.clone(), false);
        assert_eq!(app.current_path(), Some(PathBuf::from("Roadmap.md")));
        let t = &app.tabbar.tabs[tab(&app)];
        assert!(!t.reading);
        assert_eq!(t.editor.pending_cursor, Some("# Roadmap\nintro\n".chars().count()), "the heading line, found ignoring case and markup");
        assert!(t.editor.scroll_to_top);
        // reading view: the tab stays there and the view is told where to scroll
        active(&mut app).reading = true;
        active(&mut app).reader_line = None;
        app.open_link("Roadmap", Some(" Review ".into()), from.clone(), false);
        let t = &app.tabbar.tabs[tab(&app)];
        assert!(t.reading, "the tab keeps its mode");
        assert_eq!(t.reader_line, Some(4));
        // [[#Heading]] is the open note
        app.open_link("", Some("Plan v2".into()), Some(PathBuf::from("Roadmap.md")), false);
        assert_eq!(app.tabbar.tabs[tab(&app)].reader_line, Some(2));
        assert_eq!(app.current_path(), Some(PathBuf::from("Roadmap.md")));
        // a heading that is not there: the note opens at the top and says so
        active(&mut app).reader_line = None;
        app.open_link("Roadmap", Some("Nope".into()), from.clone(), false);
        assert!(app.toasts.iter().any(|(t, _)| t == "No heading “Nope” in Roadmap"), "{:?}", app.toasts);
        assert_eq!(app.tabbar.tabs[tab(&app)].reader_line, None);
        assert_eq!(app.current_path(), Some(PathBuf::from("Roadmap.md")));
    }

    // spec: LINK-009
    #[test]
    fn link_009_a_block_link_scrolls_to_the_block_and_a_missing_one_says_so() {
        let (mut app, d) = test_app("block-link");
        std::fs::write(d.join("Roadmap.md"), "# Roadmap\nintro\n\npoint ^pt\n").unwrap();
        app.vault.as_mut().unwrap().rescan();
        let from = Some(PathBuf::from("Welcome.md"));
        app.open_link("Roadmap", Some("^pt".into()), from.clone(), false);
        let i = app.tabbar.active;
        app.tabbar.tabs[i].reading = true;
        app.tabbar.tabs[i].reader_line = None;
        app.open_link("Roadmap", Some("^pt".into()), from.clone(), false);
        assert_eq!(app.tabbar.tabs[app.tabbar.active].reader_line, Some(3));
        app.open_link("", Some("^pt".into()), Some(PathBuf::from("Roadmap.md")), false);
        assert_eq!(app.tabbar.tabs[app.tabbar.active].reader_line, Some(3), "[[#^id]] is the open note");
        app.open_link("Roadmap", Some("^nope".into()), from, false);
        assert!(app.toasts.iter().any(|(t, _)| t == "No block “^nope” in Roadmap"), "{:?}", app.toasts);
    }

    // spec: VAULT-018
    #[test]
    fn rename_refuses_names_that_leave_the_folder() {
        let (mut app, d) = test_app("escape");
        for bad in ["../../x", "/tmp/x", "..", "a/b", "   "] {
            assert!(app.rename(Path::new("Notes and links.md"), bad).is_err(), "{bad} must be refused");
        }
        assert!(d.join("Notes and links.md").exists());
        assert!(!d.parent().unwrap().join("x.md").exists());
        app.rename(Path::new("Thesis sample/Abstract.md"), " Garden: v2 ").unwrap();
        assert!(d.join("Thesis sample/Garden- v2.md").exists(), "renamed inside its folder");
    }

    // spec: VAULT-018
    #[test]
    fn new_folder_stays_inside_the_vault() {
        let (mut app, d) = test_app("newfolder");
        // the vault sits in the shared temp folder, where another program may have made an `x`:
        // check that it is not created or changed, not that it is absent
        let outside = d.parent().unwrap().join("x");
        let before = std::fs::metadata(&outside).ok().map(|m| (m.is_dir(), m.modified().ok()));
        for bad in ["../x", "/../../x", "a/../../x", "~/x", "/tmp/escape", "/a/ b ", "\\\\server\\share", "\\x", "C:\\x"] {
            assert!(app.create_folder(Path::new("Thesis sample"), bad).is_err(), "{bad} must be refused");
        }
        assert!(!d.join("x").exists());
        assert_eq!(std::fs::metadata(&outside).ok().map(|m| (m.is_dir(), m.modified().ok())), before, "nothing outside the vault is touched");
        assert!(!d.join("Thesis sample/tmp").exists() && !d.join("Thesis sample/a").exists(), "a full path makes nothing inside the vault");
        assert_eq!(app.create_folder(Path::new("Thesis sample"), "a/ b ").unwrap(), PathBuf::from("Thesis sample/a/b"));
        assert!(d.join("Thesis sample/a/b").is_dir());
    }

    // spec: VAULT-013, VAULT-016
    #[test]
    fn folder_rename_updates_links() {
        let (mut app, d) = test_app("folderrename");
        std::fs::write(d.join("Links.md"), "see [[Thesis sample/Abstract|garden]] and [[Abstract]]\n").unwrap();
        app.rescan();
        app.open(Path::new("Links.md"), false);
        app.rename(Path::new("Thesis sample"), "Work").unwrap();
        // the note links `[[Thesis sample/Abstract|garden]]`; the open buffer follows
        assert!(app.notes[Path::new("Links.md")].text.contains("[[Work/Abstract|garden]]"));
        assert!(std::fs::read_to_string(d.join("Links.md")).unwrap().contains("[[Work/Abstract|garden]]"));
        // `[[Abstract]]` by name keeps working as it is
        assert!(std::fs::read_to_string(d.join("Links.md")).unwrap().contains("and [[Abstract]]"));
    }

    // spec: LINK-012
    #[test]
    fn opening_a_note_fixes_its_broken_path_links() {
        let (mut app, d) = test_app("autofix");
        std::fs::write(d.join("Moved.md"), "See [[Archive/Abstract]] and [[Archive/Nothing]]").unwrap();
        app.rescan();
        app.open(Path::new("Moved.md"), false);
        assert_eq!(app.notes[Path::new("Moved.md")].text, "See [[Thesis sample/Abstract]] and [[Archive/Nothing]]");
        assert_eq!(std::fs::read_to_string(d.join("Moved.md")).unwrap(), "See [[Thesis sample/Abstract]] and [[Archive/Nothing]]");
        assert!(app.toasts.iter().any(|(t, _)| t.contains("Fixed 1 link")));
    }

    // spec: LINK-012
    #[test]
    fn fix_link_action_points_the_link_at_the_chosen_file() {
        let (mut app, d) = test_app("fixaction");
        std::fs::create_dir_all(d.join("Archive")).unwrap();
        std::fs::write(d.join("Archive/Notes and links.md"), "").unwrap();
        std::fs::write(d.join("Moved.md"), "[[Old/Notes and links]]").unwrap();
        app.rescan();
        app.open(Path::new("Moved.md"), false);
        assert_eq!(app.notes[Path::new("Moved.md")].text, "[[Old/Notes and links]]", "two candidates: not fixed by itself");
        app.actions.push(Action::FixLink { note: PathBuf::from("Moved.md"), target: "Old/Notes and links".into(), to: PathBuf::from("Archive/Notes and links.md") });
        app.process_actions();
        assert_eq!(app.notes[Path::new("Moved.md")].text, "[[Archive/Notes and links]]");
        assert!(app.vault.as_ref().unwrap().exists("Archive/Notes and links", None));
    }

    // spec: LINK-010
    #[test]
    fn red_relative_link_creates_the_note_where_it_points() {
        let (mut app, d) = test_app("relcreate");
        app.open_link("../Notes/Fresh", None, Some(PathBuf::from("Thesis sample/Abstract.md")), false);
        assert!(d.join("Notes/Fresh.md").exists());
        assert!(app.vault.as_ref().unwrap().exists("../Notes/Fresh", Some(Path::new("Thesis sample/Abstract.md"))));
        app.open_link("./Sub", None, Some(PathBuf::from("Thesis sample/Abstract.md")), false);
        assert!(d.join("Thesis sample/Sub.md").exists());
        let files = app.vault.as_ref().unwrap().files.len();
        app.open_link("../../Outside", None, Some(PathBuf::from("Thesis sample/Abstract.md")), false);
        assert_eq!(app.vault.as_ref().unwrap().files.len(), files, "nothing is created outside");
        assert!(!d.parent().unwrap().join("Outside.md").exists());
    }

    // spec: LINK-005
    #[test]
    fn red_link_creates_note_and_turns_blue() {
        let (mut app, d) = test_app("create");
        std::fs::write(d.join("Linker.md"), "to read: [[Reading list]]\n").unwrap();
        app.vault.as_mut().unwrap().rescan();
        assert!(!app.vault.as_ref().unwrap().exists("Reading list", None));
        app.open_link("Reading list", None, Some(PathBuf::from("Linker.md")), false);
        assert!(d.join("Reading list.md").exists());
        assert_eq!(app.current_path(), Some(PathBuf::from("Reading list.md")));
        assert!(app.vault.as_ref().unwrap().exists("Reading list", None));
        // the note with the link now shows up as a backlink of the new note
        let bl = app.vault.as_ref().unwrap().backlinks(Path::new("Reading list.md"));
        assert!(bl.iter().any(|(p, _)| p == Path::new("Linker.md")));
        // a red link to a drawing creates a drawing file
        app.open_link("Plan.excalidraw", None, None, false);
        assert!(d.join("Plan.excalidraw").exists());
    }

    // spec: EDIT-001, LINK-005
    #[test]
    fn edit_001_the_create_entry_makes_the_note_named_as_a_red_link_does_and_the_link_points_at_it() {
        let (mut app, d) = test_app("create-linked");
        app.cfg.date_prefix_new_notes = true;
        let today = vault::date_prefix_today();
        std::fs::write(d.join("Linker.md"), "see [[Reading list]] and [[Reading list]]").unwrap();
        app.rescan();
        app.open(Path::new("Linker.md"), false);
        let cursor = "see [[Reading list]]".chars().count();
        app.create_linked_note("Reading list", Path::new("Linker.md"), cursor);
        let made = format!("{today}Reading list.md");
        assert!(d.join(&made).exists(), "the note is made at once, with the date prefix of a new note");
        assert_eq!(app.current_path(), Some(PathBuf::from("Linker.md")), "the person goes on typing: the note is not opened");
        let text = &app.notes[Path::new("Linker.md")].text;
        assert_eq!(text, &format!("see [[{today}Reading list|Reading list]] and [[{today}Reading list|Reading list]]"));
        assert!(app.vault.as_ref().unwrap().exists(&format!("{today}Reading list"), None), "the link is blue");
    }

    // spec: EDIT-001, LINK-005, DRAW-014
    #[test]
    fn edit_001_the_create_entry_in_a_drawings_text_makes_the_note_and_the_link_of_the_text_points_at_it() {
        let (mut app, d) = test_app("create-linked-drawing");
        app.cfg.date_prefix_new_notes = true;
        let today = vault::date_prefix_today();
        let scene = crate::drawing::SAMPLE_SCENE.replace("\"Note\"", "\"see [[Reading list]]\"");
        std::fs::write(d.join("Map.excalidraw"), scene).unwrap();
        app.rescan();
        app.open(Path::new("Map.excalidraw"), false);
        app.drawings.get_mut(Path::new("Map.excalidraw")).unwrap().edit_text_for_test("s5");
        let cursor = "see [[Reading list]]".chars().count();
        app.create_linked_note("Reading list", Path::new("Map.excalidraw"), cursor);
        assert!(d.join(format!("{today}Reading list.md")).exists(), "the note is made at once, with the date prefix");
        assert_eq!(app.current_path(), Some(PathBuf::from("Map.excalidraw")), "the note is not opened");
        let doc = &app.drawings[Path::new("Map.excalidraw")];
        let want = format!("see [[{today}Reading list|Reading list]]");
        assert_eq!(doc.edited_text(), Some(want.as_str()), "the text being edited follows the made note");
        assert!(app.vault.as_ref().unwrap().exists(&format!("{today}Reading list"), None), "the link is blue");
    }

    // spec: CFG-043, VAULT-025
    #[test]
    fn a_new_note_gets_todays_date_prefix_when_the_setting_is_on_and_shows_without_it() {
        let (mut app, d) = test_app("prefix");
        let today = vault::date_prefix_today();
        assert!(today.len() == 7 && vault::date_prefix_of(&today).is_some(), "{today}");
        app.cfg.date_prefix_new_notes = true;
        // a new note, in a folder, twice (the second one gets the number)
        let rel = app.create_note(Path::new("Thesis sample"), "Plan", false).unwrap();
        assert_eq!(rel, PathBuf::from(format!("Thesis sample/{today}Plan.md")));
        let second = app.create_note(Path::new("Thesis sample"), "Plan", false).unwrap();
        assert_eq!(second, PathBuf::from(format!("Thesis sample/{today}Plan 1.md")));
        // the title line and the tab show the name without the prefix; the file list and links keep the full name
        let f = app.vault.as_ref().unwrap().file(&second).unwrap().clone();
        assert_eq!((f.title().as_str(), f.display_name()), ("Plan 1", format!("{today}Plan 1")));
        assert_eq!(app.tab_title(&View::Note(second)), "Plan 1");
        app.new_untitled(Path::new(""));
        assert_eq!(app.current_path(), Some(PathBuf::from(format!("{today}Untitled.md"))));
        // a name that has a prefix already, or folders in the name
        assert_eq!(app.create_note(Path::new(""), "261117_Kept", false).unwrap(), PathBuf::from("261117_Kept.md"));
        assert_eq!(app.create_note(Path::new(""), "Sub/Deep", false).unwrap(), PathBuf::from(format!("Sub/{today}Deep.md")));
        // a drawing
        app.new_drawing(Path::new(""), None);
        assert!(d.join(format!("{today}Drawing.excalidraw")).exists());
        // off: the name as given
        app.cfg.date_prefix_new_notes = false;
        assert_eq!(app.create_note(Path::new(""), "Plain", false).unwrap(), PathBuf::from("Plain.md"));
    }

    // spec: CFG-043, LINK-005
    #[test]
    fn a_red_link_that_makes_a_prefixed_note_is_rewritten_so_it_resolves() {
        let (mut app, d) = test_app("relink");
        app.cfg.date_prefix_new_notes = true;
        let today = vault::date_prefix_today();
        std::fs::write(d.join("Source.md"), "a [[Plan]] b [[Plan#Goals]] c [t](Plan.md) d [[Other]] e [[Plan|kept]]\n").unwrap();
        app.rescan();
        app.open(Path::new("Source.md"), false);
        app.open_link("Plan", None, Some(PathBuf::from("Source.md")), false);
        assert_eq!(app.current_path(), Some(PathBuf::from(format!("{today}Plan.md"))));
        let want = format!("a [[{today}Plan|Plan]] b [[{today}Plan#Goals|Plan > Goals]] c [t]({today}Plan.md) d [[Other]] e [[{today}Plan|kept]]\n");
        assert_eq!(app.notes[Path::new("Source.md")].text, want);
        let v = app.vault.as_ref().unwrap();
        assert!(v.exists(&format!("{today}Plan"), None), "the link reaches the note");
        let _ = app.flush_all();
        assert_eq!(crate::note_props::unstamped(&std::fs::read_to_string(d.join("Source.md")).unwrap()), want, "saved");
        assert!(app.vault.as_ref().unwrap().backlinks(Path::new(&format!("{today}Plan.md"))).iter().any(|(p, _)| p == Path::new("Source.md")), "a backlink");
        // a relative link (LINK-010) is made where it points, with the prefix, and rewritten alike
        std::fs::write(d.join("Thesis sample/Rel.md"), "x [[./Sub]] y\n").unwrap();
        app.rescan();
        app.open(Path::new("Thesis sample/Rel.md"), false);
        app.open_link("./Sub", None, Some(PathBuf::from("Thesis sample/Rel.md")), false);
        assert!(d.join(format!("Thesis sample/{today}Sub.md")).exists());
        assert_eq!(app.notes[Path::new("Thesis sample/Rel.md")].text, format!("x [[./{today}Sub|./Sub]] y\n"));
        assert!(app.vault.as_ref().unwrap().exists(&format!("./{today}Sub"), Some(Path::new("Thesis sample/Rel.md"))));
        // off: the link is left alone
        app.cfg.date_prefix_new_notes = false;
        std::fs::write(d.join("Source.md"), "[[Later]]\n").unwrap();
        app.rescan();
        app.open(Path::new("Source.md"), false);
        app.open_link("Later", None, Some(PathBuf::from("Source.md")), false);
        assert!(d.join("Later.md").exists());
        assert_eq!(app.notes[Path::new("Source.md")].text, "[[Later]]\n");
    }

    // spec: TASK-003
    #[test]
    fn task_toggle_and_drawing_embed() {
        let (mut app, d) = test_app("tasks");
        let before = app.vault.as_ref().unwrap().all_tasks().iter().filter(|(_, t)| t.done).count();
        let (rel, t) = app.vault.as_ref().unwrap().all_tasks().into_iter().find(|(_, t)| !t.done).unwrap();
        app.toggle_task(&rel, t.check_offset);
        let after = app.vault.as_ref().unwrap().all_tasks().iter().filter(|(_, t)| t.done).count();
        assert_eq!(after, before + 1);
        assert!(std::fs::read_to_string(d.join(&rel)).unwrap().contains("[x]"));
        app.open(Path::new("Notes and links.md"), false);
        app.new_drawing(Path::new(""), Some(PathBuf::from("Notes and links.md")));
        let _ = app.flush_all();
        let ideas = std::fs::read_to_string(d.join("Notes and links.md")).unwrap();
        assert!(ideas.contains("![[Drawing.excalidraw]]"));
    }

    // spec: SOC-005
    // spec: SOC-007, SOC-012
    #[test]
    fn saving_a_post_opens_the_import_dialog_and_the_note_lands_in_the_vault() {
        use crate::social::accounts_ui::DialogAction;
        let (mut app, d) = test_app("social");
        let entry = crate::social::demo::account();
        assert!(!app.social_dialog_action(DialogAction::Added(entry.clone())));
        assert_eq!(app.cfg.social_accounts.len(), 1);
        app.social.load_demo(&entry);
        let ctx = egui::Context::default();
        let post = crate::social::demo::posts().remove(4);
        let wait_for_dialog = |app: &mut ShaleApp| {
            let end = std::time::Instant::now() + test_dir::HANG_GUARD;
            while std::time::Instant::now() < end {
                app.social_tick(&ctx);
                if matches!(app.modal, Some(Modal::Import(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("the Import dialog did not open");
        };
        app.social.save(&ctx, &entry, "home", &post);
        wait_for_dialog(&mut app);
        let Some(Modal::Import(mut dlg)) = app.modal.take() else { panic!() };
        assert_eq!((dlg.items.len(), dlg.folder.as_str(), dlg.items[0].kind().as_ref()), (1, "", "Thread (3 posts)"));
        assert!(dlg.items[0].include && dlg.items[0].already.is_none() && dlg.link_into.is_none());
        assert!(app.import_action(&mut dlg, crate::import::dialog::ImportAction::Import));
        assert!(app.vdata.state.last_social_folder.is_empty(), "the memory is the free subfolder below addons/Social: none");
        assert!(app.vdata.state.last_import_folder.is_empty(), "posts have their own last folder");
        // the note is below addons/Social/<YYYY>/<MM>/, by the date of the post (ADDON-009)
        let rel = app.actions.iter().find_map(|a| if let Action::Open { rel, .. } = a { Some(d.join(rel)) } else { None }).expect("the new note is opened");
        assert!(rel.starts_with(d.join("addons/Social")) && rel.extension().is_some_and(|e| e == "md"), "{rel:?}");
        let text = std::fs::read_to_string(&rel).unwrap();
        assert!(text.contains("## Thread") && text.contains("\nurl: ") && !text.contains("**Source:**") && text.contains("![[addons/Social/data/"), "{text}");
        assert!(app.actions.iter().any(|a| matches!(a, Action::Open { .. })), "the new note is opened");
        // the same post again: offered, but marked as imported before
        app.rescan();
        app.social.save(&ctx, &entry, "home", &post);
        wait_for_dialog(&mut app);
        let Some(Modal::Import(dlg)) = app.modal.take() else { panic!() };
        assert!(dlg.items[0].already.is_some() && !dlg.items[0].include);
        // removing the account forgets it
        app.social_dialog_action(DialogAction::Remove(entry.account.id.clone()));
        assert!(app.cfg.social_accounts.is_empty() && !app.social.feeds.contains_key(&entry.account.id));
    }

    // spec: SOC-043
    #[test]
    fn signing_in_again_replaces_only_the_secret_of_the_account() {
        use crate::social::accounts_ui::DialogAction;
        let (mut app, _d) = test_app("social-resign");
        // a secret of a removed account goes after a save that holds the list without it in the settings file (CFG-096, #1547): this window keeps a settings file of its own
        let _settings = crate::config::testing::TestConfig::new("social-resign");
        app.config_kept = true;
        let other = crate::social::SocialAccountEntry { account: crate::social::Account::new(crate::social::Network::Bluesky, "https://bsky.soc043.test", "bob.test", "Bob"), secret: Default::default() };
        let mut entry = crate::social::SocialAccountEntry::new(crate::social::demo::account().account, &crate::secret::Secret::new("old-token"));
        entry.account.server = "https://demo.soc043.test".into();
        app.social_dialog_action(DialogAction::Added(entry.clone()));
        app.social_dialog_action(DialogAction::Added(other.clone()));
        app.social.load_demo(&entry);
        let posts = app.social.feeds.len();
        assert!(posts > 0);
        // what the dialog's job did: the new secret went to the keyring and the entry is the account as it was
        let new = crate::social::SocialAccountEntry::new(entry.account.clone(), &crate::secret::Secret::new("new-token"));
        assert!(!app.social_dialog_action(DialogAction::Updated(new)));
        assert_eq!(app.cfg.social_accounts.iter().map(|e| e.account.id.as_str()).collect::<Vec<_>>(), [entry.account.id.as_str(), other.account.id.as_str()], "same place, same id");
        assert_eq!(app.cfg.social_accounts[0].account, entry.account, "name and server stay");
        assert_eq!(app.cfg.social_accounts[0].secret().expose(), "new-token");
        assert!(app.social.feeds.len() == posts && app.social.feeds.contains_key(&entry.account.id), "its feeds stay");
        assert!(app.toasts.iter().any(|t| t.0.contains("Signed in again")), "it says so");
        // the account was removed while the form ran: the secret that the sign-in stored goes again
        app.social_dialog_action(DialogAction::Remove(entry.account.id.clone()));
        let late = crate::social::SocialAccountEntry::new(entry.account.clone(), &crate::secret::Secret::new("late-token"));
        app.social_dialog_action(DialogAction::Updated(late));
        assert!(app.cfg.social_accounts.iter().all(|e| e.account.id != entry.account.id), "not added again");
        // (the deletion is a job: the removal's own note ran or not, and a secret stored after it is not its to delete, but the note of the late sign-in is made after the store)
        crate::ui_test_support::poll_until("the late secret is deleted", || crate::secrets::social_lookup(&entry.account.server, &entry.account.handle).is_none());
        crate::secrets::social_clear(&other.account.server, &other.account.handle);
    }

    pub(crate) const CANVAS: &str = r#"{"nodes":[{"id":"a","type":"text","text":"devices","x":0,"y":0,"width":250,"height":60},{"id":"b","type":"file","file":"Notes and links.md","x":0,"y":200,"width":250,"height":60}],"edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#;

    /// The user guide with `Maps/Map.canvas`.
    pub(crate) fn app_with_canvas(tag: &str) -> (ShaleApp, test_dir::TestDir) {
        let (mut app, d) = test_app(tag);
        std::fs::create_dir_all(d.join("Maps")).unwrap();
        std::fs::write(d.join("Maps/Map.canvas"), CANVAS).unwrap();
        app.rescan();
        (app, d)
    }

    // spec: SYNC-152
    #[test]
    fn sync_152_a_canvas_is_not_converted_while_the_files_are_busy_and_nothing_is_made() {
        let (mut app, d) = app_with_canvas("canvas-busy");
        let canvas = Path::new("Maps/Map.canvas");
        let held = app.sync.tree.try_hold().expect("a new window has the files free");
        assert_eq!(app.convert_canvas(canvas, false), None);
        assert!(!d.join("Maps/Map.excalidraw.md").exists(), "no drawing was made");
        assert!(app.toasts.iter().any(|(m, _)| *m == crate::i18n::tr("templates-tree-busy")));
        assert_eq!(app.sync.tree.waits_here(), 0, "the window did not wait for the lock");
        drop(held);
        // the break: take the `try_hold_sync_tree` out of `convert_canvas` and the drawing is made under a lock that somebody else holds
        assert!(app.convert_canvas(canvas, false).is_some(), "once the files are free it is made");
    }

    // spec: DRAW-011, DRAW-012, DRAW-013, EDIT-184
    #[test]
    fn opening_a_canvas_asks_converts_and_never_changes_it() {
        let (mut app, d) = app_with_canvas("canvas");
        let canvas = Path::new("Maps/Map.canvas");
        assert_eq!(app.vault.as_ref().unwrap().file(canvas).map(|f| f.kind), Some(FileKind::Drawing));
        // the question comes first; nothing is opened yet
        app.open(canvas, false);
        assert!(matches!(&app.modal, Some(Modal::ConvertCanvas { existing: None, always: false, .. })));
        assert_ne!(app.current_path().as_deref(), Some(canvas));
        // read-only
        app.modal = None;
        app.open_canvas_read_only(canvas, false);
        assert_eq!(app.current_path().as_deref(), Some(canvas));
        assert!(app.drawings[canvas].read_only.is_some());
        let _ = app.flush_all();
        // convert: a plugin drawing next to it, shown in the canvas's tab; the canvas is unchanged
        let to = app.convert_canvas(canvas, false).unwrap();
        assert_eq!(to, Path::new("Maps/Map.excalidraw.md"));
        assert_eq!(app.current_path(), Some(to.clone()));
        assert_eq!(app.tabbar.tabs.iter().filter(|t| t.view.path() == Some(canvas)).count(), 0, "the canvas tab now shows the drawing");
        let made = std::fs::read_to_string(d.join(&to)).unwrap();
        assert!(crate::drawing::canvas::is_converted_from(&made, canvas));
        assert!(app.drawings[&to].read_only.is_none() && app.drawings[&to].error.is_none());
        assert_eq!(std::fs::read_to_string(d.join(canvas)).unwrap(), CANVAS);
        // opening the canvas again offers the copy made before
        app.drawings.remove(canvas);
        app.open(canvas, false);
        assert!(matches!(&app.modal, Some(Modal::ConvertCanvas { existing: Some(e), .. }) if *e == to));
        // with the setting on: no question, the copy opens, no second copy
        app.modal = None;
        app.cfg.auto_convert_canvas = true;
        app.open(Path::new("Start here.md"), false);
        app.open(canvas, false);
        assert!(app.modal.is_none());
        assert_eq!(app.current_path(), Some(to.clone()));
        assert!(!d.join("Maps/Map 1.excalidraw.md").exists());
        // …and without a copy it converts right away
        app.drawings.remove(&to);
        std::fs::remove_file(d.join(&to)).unwrap();
        app.rescan();
        app.open(canvas, false);
        assert!(app.modal.is_none() && d.join(&to).exists());
        assert_eq!(std::fs::read_to_string(d.join(canvas)).unwrap(), CANVAS);
        // renaming keeps it a canvas
        app.rename(canvas, "Network").unwrap();
        assert_eq!(std::fs::read_to_string(d.join("Maps/Network.canvas")).unwrap(), CANVAS);
    }

    // spec: DRAW-012, DRAW-013, DATA-026
    #[test]
    fn data_026_a_canvas_converted_before_is_offered_again_when_another_program_saved_the_drawing_with_a_byte_order_mark() {
        let (mut app, d) = app_with_canvas("canvas-twice-mark");
        let canvas = Path::new("Maps/Map.canvas");
        let to = app.convert_canvas(canvas, false).unwrap();
        // another program saves the drawing with a mark in front
        let made = std::fs::read_to_string(d.join(&to)).unwrap();
        std::fs::write(d.join(&to), format!("\u{feff}{made}")).unwrap();
        app.drawings.remove(&to);
        app.modal = None;
        app.rescan();
        app.open(canvas, false);
        // the break: take `without_mark` out of `is_converted_from` (drawing/canvas.rs): `existing` is `None` and a second drawing "Map 1" can be made
        assert!(matches!(&app.modal, Some(Modal::ConvertCanvas { existing: Some(e), .. }) if *e == to), "the first drawing is offered");
        assert!(!d.join("Maps/Map 1.excalidraw.md").exists());
    }

    // spec: DRAW-013
    #[test]
    fn a_canvas_tab_restored_at_start_opens_read_only_without_asking_also_with_the_setting_on() {
        for auto in [false, true] {
            let (mut app, d) = app_with_canvas(&format!("canvas-restore-{auto}"));
            let canvas = Path::new("Maps/Map.canvas");
            app.cfg.auto_convert_canvas = auto;
            let tab = crate::vault_state::SavedTab { file: Some("Maps/Map.canvas".into()), ..Default::default() };
            app.restore_pane_tabs(&crate::vault_state::SavedPane { tabs: vec![tab], ..Default::default() }, 0);
            assert!(app.modal.is_none(), "no question (setting {auto})");
            assert_eq!(app.current_path().as_deref(), Some(canvas));
            assert!(app.drawings[canvas].read_only.is_some(), "read-only, not converted (setting {auto})");
            assert!(!d.join("Maps/Map.excalidraw.md").exists(), "no copy made (setting {auto})");
        }
    }

    // spec: DRAW-017
    #[test]
    fn rename_updates_an_open_drawing_and_the_canvas_and_says_so() {
        let (mut app, d) = test_app("rename-drawing");
        let scene = crate::drawing::SAMPLE_SCENE.replace("\"Idea\"", "\"see [[Notes and links]]\"");
        std::fs::write(d.join("Map.excalidraw"), scene).unwrap();
        std::fs::write(d.join("Overview.canvas"), r#"{"nodes":[{"id":"a","type":"file","file":"Notes and links.md","x":0,"y":0,"width":240,"height":70}],"edges":[]}"#).unwrap();
        app.rescan();
        app.open(Path::new("Map.excalidraw"), false);
        app.rename(Path::new("Notes and links.md"), "Thoughts").unwrap();
        let shown: Vec<String> = app.drawings[Path::new("Map.excalidraw")].scene.live().filter_map(|e| e.text.clone()).collect();
        assert!(shown.contains(&"see [[Thoughts]]".to_string()), "the open drawing shows the new link: {shown:?}");
        let msg = &app.toasts.last().unwrap().0;
        assert!(msg.contains("updated links in") && !msg.contains("never changed"), "the drawing and the canvas: {msg}");
        assert_eq!(std::fs::read_to_string(d.join("Overview.canvas")).unwrap(), r#"{"nodes":[{"id":"a","type":"file","file":"Thoughts.md","x":0,"y":0,"width":240,"height":70}],"edges":[]}"#, "the canvas follows, byte for byte otherwise");
    }

    // spec: EDIT-190, DRAW-017
    #[test]
    fn edit_190_a_rename_with_update_links_off_leaves_the_canvas_and_an_open_canvas_shows_the_new_name_otherwise() {
        for update in [false, true] {
            let (mut app, d) = test_app(&format!("rename-canvas-{update}"));
            let canvas = r#"{"nodes":[{"id":"a","type":"file","file":"Notes and links.md","x":0,"y":0,"width":240,"height":70}],"edges":[]}"#;
            std::fs::write(d.join("Overview.canvas"), canvas).unwrap();
            app.rescan();
            app.cfg.update_links_on_rename = update;
            app.open_canvas_read_only(Path::new("Overview.canvas"), false);
            app.rename(Path::new("Notes and links.md"), "Thoughts").unwrap();
            let msg = &app.toasts.last().unwrap().0;
            let file = std::fs::read_to_string(d.join("Overview.canvas")).unwrap();
            let card = app.drawings[Path::new("Overview.canvas")].scene.live().find_map(|e| e.extra.get("link").and_then(|l| l.as_str()).map(str::to_string));
            if update {
                assert!(msg.contains("updated links in"), "{msg}");
                assert_eq!(file, canvas.replace("Notes and links.md", "Thoughts.md"));
                assert_eq!(card.as_deref(), Some("[[Thoughts.md]]"), "the open canvas shows the new link");
            } else {
                assert!(!msg.contains("updated links"), "update {update}: {msg}");
                assert_eq!(file, canvas, "update links is off: the canvas is not written");
            }
        }
    }

    // spec: VAULT-006
    #[test]
    fn vault_006_the_vault_opened_last_is_reopened_at_start_when_its_folder_is_there() {
        let base = test_dir::TestDir::new("last-vault");
        let (one, two) = (base.join("one"), base.join("two"));
        std::fs::create_dir_all(&one).unwrap();
        std::fs::create_dir_all(&two).unwrap();
        let mut cfg = Config::default();
        assert_eq!(last_vault(&cfg), None, "a first start has none");
        cfg.remember_vault(one.clone());
        cfg.remember_vault(two.clone());
        assert_eq!(last_vault(&cfg), Some(two.clone()), "the one opened last");
        cfg.remember_vault(one.clone());
        assert_eq!(last_vault(&cfg), Some(one), "also when it was in the list before");
        std::fs::remove_dir_all(&two).unwrap();
        cfg.remember_vault(two);
        assert_eq!(last_vault(&cfg), None, "a folder that is gone is not made again");
    }

    // spec: VAULT-006, CFG-083
    #[test]
    fn vault_006_with_the_setting_off_the_start_screen_shows_and_the_last_vault_is_kept() {
        let guard = test_dir::TestDir::new("last-vault-off");
        let base = guard.to_path_buf();
        let mut cfg = Config::default();
        assert!(cfg.reopen_last_vault, "on by default");
        cfg.remember_vault(base.clone());
        assert_eq!(last_vault(&cfg), Some(base.clone()));
        cfg.reopen_last_vault = false;
        assert_eq!(last_vault(&cfg), None, "off: the start screen shows");
        assert_eq!(cfg.vault, Some(base.clone()), "the vault opened last is kept");
        assert_eq!(cfg.vaults.entries().len(), 1, "and stays in the list");
    }

    // spec: VAULT-013, VAULT-042
    #[test]
    fn rename_keeps_open_buffers_in_step() {
        let (mut app, _d) = test_app("rename");
        app.open(Path::new("Start here.md"), false);
        app.open(Path::new("Notes and links.md"), true);
        app.rename(Path::new("Notes and links.md"), "Thoughts").unwrap();
        assert_eq!(app.current_path(), Some(PathBuf::from("Thoughts.md")));
        assert!(app.notes[Path::new("Start here.md")].text.contains("[[Thoughts]]"));
    }
}

/// What the file an export asked about holds (its SHA-256), so a "press again" is void when the file changed since (DATA-016). Its time and size do not tell: a change in the
/// same step of the file clock, or by a program that keeps the time, leaves both as they were (#2038). None for what is no plain file or cannot be read.
fn export_holds(file: &Path) -> Option<String> {
    std::fs::metadata(file).ok().filter(std::fs::Metadata::is_file)?;
    crate::media::dedup::hash_file(file).ok().map(|(hash, _)| hash)
}

#[cfg(test)]
mod export_tests {
    use super::*;

    fn test_app(tag: &str) -> (ShaleApp, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("appexport-{tag}"));
        crate::userguide::write_demo_vault(&d).unwrap();
        (ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false), d)
    }

    /// Run the export of the dialog as the window does (a task) and wait for the file.
    fn export_now(app: &mut ShaleApp, dialog: &mut crate::pdf::export_dialog::ExportDialog) -> Result<PathBuf, String> {
        app.start_note_export(dialog, &egui::Context::default())?;
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        loop {
            if let Some(done) = app.note_export_tick(dialog) {
                return done;
            }
            assert!(std::time::Instant::now() < end, "the export ends");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn wait_idle(app: &ShaleApp) {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while app.busy.is_running(&crate::pdf::book_dialog::PDF_EXPORT) {
            assert!(std::time::Instant::now() < end, "the task ends with its job");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    // spec: PDF-037, JOB-040
    #[test]
    fn pdf_037_an_export_that_may_need_an_installed_font_waits_for_the_scan_and_tells_its_warnings_after() {
        let (mut app, d) = test_app("fontwait");
        std::fs::write(d.join("Fonty.md"), "---\nprint-font: Nowhere Sans\n---\nSome text\n").unwrap();
        app.vault.as_mut().unwrap().rescan();
        app.open_export_dialog(Path::new("Fonty.md"));
        let Some(Modal::Export(mut dialog)) = app.modal.take() else { panic!("the export dialog opens") };
        let ctx = egui::Context::default();
        // the installed fonts are not looked up yet: the export does not start, the dialog waits
        app.start_note_export(&mut dialog, &ctx).unwrap();
        assert!(dialog.fonts_wait.is_some() && !dialog.note_working(), "the export waits for the scan");
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while !app.font_scan.catalogue().system_ready {
            app.font_scan_tick(&ctx);
            assert!(std::time::Instant::now() < end, "the scan ends");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // the scan is in: the export starts, and the font that is nowhere is a warning after it
        let out = export_now(&mut app, &mut dialog).unwrap();
        assert!(dialog.fonts_wait.is_none() && out.is_file());
        assert!(app.toasts.iter().any(|(m, _)| m.contains("`print-font`") && m.contains("Nowhere Sans") && m.contains("was not found")), "{:?}", app.toasts);
    }

    // spec: PDF-003
    #[test]
    fn export_menu_entry_opens_the_dialog_and_writes_a_pdf() {
        for (rel, tag) in [("Start here.md", "note"), ("How notes connect.excalidraw", "drawing")] {
            let (mut app, _d) = test_app(tag);
            app.actions.push(Action::Export(PathBuf::from(rel)));
            app.process_actions();
            let Some(Modal::Export(mut dialog)) = app.modal.take() else { panic!("export dialog should open for {rel}") };
            assert_eq!(dialog.drawing, rel.ends_with(".excalidraw"));
            assert!(dialog.path.replace('\\', "/").ends_with(&format!("exports/{}.pdf", rel.split('.').next().unwrap())), "default path {}", dialog.path);
            let out = export_now(&mut app, &mut dialog).unwrap();
            let bytes = std::fs::read(&out).unwrap();
            let pdf = hayro::hayro_syntax::Pdf::new(bytes).expect("a valid PDF was written");
            assert!(!pdf.pages().is_empty());
            // the export shows up in the vault and can be embedded in a note
            assert!(app.vault.as_ref().unwrap().exists(&format!("exports/{}.pdf", rel.split('.').next().unwrap()), None));
        }
    }

    // spec: PDF-005
    #[test]
    fn the_export_takes_the_text_column_of_the_editor_that_shows_the_note() {
        let (mut app, d) = test_app("column");
        image::RgbaImage::from_pixel(400, 200, image::Rgba([10, 120, 10, 255])).save(d.join("wide.png")).unwrap();
        let note = d.join("Start here.md");
        let text = std::fs::read_to_string(&note).unwrap();
        std::fs::write(&note, format!("{text}\n![[wide.png|300]]\n")).unwrap();
        app.vault.as_mut().unwrap().rescan();
        app.open(Path::new("Start here.md"), false);
        let page_w = |app: &mut ShaleApp, column: Option<f32>| {
            let a = app.tabbar.active;
            app.tabbar.tabs[a].editor.column = column;
            app.open_export_dialog(Path::new("Start here.md"));
            let Some(Modal::Export(mut dialog)) = app.modal.take() else { panic!("the export dialog opens") };
            let out = export_now(app, &mut dialog).unwrap();
            crate::pdf::export::tests::image_sizes(&std::fs::read(out).unwrap())[0].0
        };
        let (a, b) = (page_w(&mut app, Some(600.0)), page_w(&mut app, Some(1200.0)));
        assert!((a / b - 2.0).abs() < 0.05, "half a 600 column is twice a quarter of a 1200 one: {a} {b}");
        let none = page_w(&mut app, None);
        assert!((none / a - 600.0 / 720.0).abs() < 0.05, "no column known: 720 is used: {none} {a}");
    }

    // spec: PDF-013, PDF-019
    #[test]
    fn the_export_dialog_opens_with_the_print_properties_of_the_note_and_what_it_holds_is_exported() {
        let (mut app, d) = test_app("print-props");
        let note = d.join("Printed.md");
        std::fs::write(&note, "---\nprint-paper: Letter\nprint-margins: 30 10 25 15\nprint-font-size: 12\nprint-title: false\nprint-toc: false\n---\n# Head\n\nBody text.\n").unwrap();
        app.vault.as_mut().unwrap().rescan();
        app.open_export_dialog(Path::new("Printed.md"));
        let Some(Modal::Export(mut dialog)) = app.modal.take() else { panic!("the export dialog opens") };
        let o = &dialog.opts;
        assert_eq!((o.paper, o.margins_mm, o.font_pt, o.title, o.toc), (crate::pdf::export::Paper::Letter, [30.0, 10.0, 25.0, 15.0], 12.0, false, false));
        // a note without properties gets the usual dialog
        app.open_export_dialog(Path::new("Notes and links.md"));
        let Some(Modal::Export(plain)) = app.modal.take() else { panic!() };
        assert_eq!((plain.opts.paper, plain.opts.margins_mm, plain.opts.title, plain.opts.toc), (crate::pdf::export::Paper::A4, [20.0; 4], true, true));
        // what the dialog holds is what is exported: A4 chosen in it wins over the note's Letter
        dialog.opts.paper = crate::pdf::export::Paper::A4;
        let out = export_now(&mut app, &mut dialog).unwrap();
        let bytes = std::fs::read(out).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("/MediaBox [0 0 595.00 842.00]"));
    }

    // spec: DATA-016
    #[test]
    fn data_016_an_export_asks_before_it_replaces_a_file_and_a_late_one_is_saved_under_a_numbered_name() {
        let (mut app, d) = test_app("replace");
        let file = d.join("exports").join("Plan.pdf");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"the first Plan, annotated").unwrap();
        let path = file.to_string_lossy().into_owned();
        // the first press says so and starts nothing; the second one, for the same note and file, goes on
        let said = app.confirm_replace(Path::new("Work/Plan.md"), &path).unwrap_err();
        assert!(said.contains("is there already") && said.contains("Press Export again"), "{said}");
        // another note with the same name has to be asked about too, and so has the first one again
        assert!(app.confirm_replace(Path::new("Home/Plan.md"), &path).is_err());
        assert!(app.confirm_replace(Path::new("Work/Plan.md"), &path).is_err());
        assert!(app.confirm_replace(Path::new("Work/Plan.md"), &path).is_ok());
        // a file that is not there needs no question
        assert!(app.confirm_replace(Path::new("Work/Plan.md"), &d.join("exports").join("New.pdf").to_string_lossy()).is_ok());
        // an export that was not asked about does not replace the file: it is saved beside it
        app.export_replace = None;
        // the line that undoes the fix: let `save_file` write to `out` as it is, without `free_export_path`
        let saved = app.save_file(&path, b"the second Plan", "PDF").unwrap();
        assert_eq!(saved, d.join("exports").join("Plan (2).pdf"));
        assert_eq!(std::fs::read(&file).unwrap(), b"the first Plan, annotated");
        assert_eq!(std::fs::read(&saved).unwrap(), b"the second Plan");
        // asked about, it replaces
        assert!(app.confirm_replace(Path::new("Work/Plan.md"), &path).is_err());
        assert!(app.confirm_replace(Path::new("Work/Plan.md"), &path).is_ok());
        assert_eq!(app.save_file(&path, b"the new Plan", "PDF").unwrap(), file);
        assert_eq!(std::fs::read(&file).unwrap(), b"the new Plan");
        // the file changed after the question: the answer is void and the export is saved beside it (a number, as the next one is taken already)
        assert!(app.confirm_replace(Path::new("Work/Plan.md"), &path).is_err());
        assert!(app.confirm_replace(Path::new("Work/Plan.md"), &path).is_ok());
        std::fs::write(&file, b"changed meanwhile by somebody, longer").unwrap();
        let beside = app.save_file(&path, b"the late Plan", "PDF").unwrap();
        assert_eq!(beside, d.join("exports").join("Plan (3).pdf"));
        assert_eq!(std::fs::read(&file).unwrap(), b"changed meanwhile by somebody, longer");
        // a question that was left open (the dialog closed) does not carry over: the window clears it
        assert!(app.confirm_replace(Path::new("Work/Plan.md"), &path).is_err());
        app.export_replace = None;
        assert!(app.confirm_replace(Path::new("Work/Plan.md"), &path).is_err(), "asked again");
    }

    // spec: DATA-016
    // the break: let `export_holds` answer with the time and size of the file (their text is gone)
    #[test]
    fn data_016_a_change_that_keeps_the_size_and_the_time_of_the_file_is_not_replaced() {
        let (mut app, d) = test_app("replace-same-stamp");
        let file = d.join("exports").join("Plan.pdf");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"first text").unwrap();
        let time = std::fs::metadata(&file).unwrap().modified().unwrap();
        // another program saves as many bytes, and the file has the time it had
        let change = |bytes: &[u8]| {
            std::fs::write(&file, bytes).unwrap();
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(time).unwrap();
            let meta = std::fs::metadata(&file).unwrap();
            assert_eq!((meta.modified().unwrap(), meta.len()), (time, 10));
        };
        let (path, note) = (file.to_string_lossy().into_owned(), Path::new("Plan.md"));
        assert!(app.confirm_replace(note, &path).is_err());
        change(b"their text");
        assert!(app.confirm_replace(note, &path).is_err(), "asked again: it is not the file of the question");
        assert!(app.confirm_replace(note, &path).is_ok());
        // changed once more while the export is made: it is saved beside
        change(b"newer text");
        assert_eq!(app.save_file(&path, b"the export", "PDF").unwrap(), d.join("exports").join("Plan (2).pdf"));
        assert_eq!(std::fs::read(&file).unwrap(), b"newer text");
    }

    // spec: SYNC-149, DATA-016
    #[test]
    fn sync_149_an_export_into_the_vault_waits_for_no_lock_and_writes_nothing_while_it_is_busy_but_one_outside_is_written() {
        let (mut app, d) = test_app("export-busy");
        let outside = test_dir::TestDir::new("export-busy-outside");
        let inside = d.join("exports").join("Plan.pdf");
        let held = app.sync.tree.try_hold().expect("a new window has the lock free");
        // the break: take the `try_hold_sync_tree` out of `save_file`
        let e = app.save_file(&inside.to_string_lossy(), b"pdf", "PDF").unwrap_err();
        assert_eq!(e, crate::i18n::tr("export-tree-busy"));
        assert!(!d.join("exports").exists(), "no folder and no file was made in the vault");
        assert_eq!(app.sync.tree.waits_here(), 0, "the window did not wait for the lock");
        // a place outside the vault asks for no lock
        let there = outside.join("Plan.pdf");
        assert_eq!(app.save_file(&there.to_string_lossy(), b"pdf", "PDF").unwrap(), there);
        drop(held);
        assert_eq!(app.save_file(&inside.to_string_lossy(), b"pdf", "PDF").unwrap(), inside);
        assert_eq!(std::fs::read(&inside).unwrap(), b"pdf", "written once, where it was asked for");
        assert!(!app.sync.tree.is_held(), "the lock is let go");
    }

    // spec: PDF-001
    #[test]
    fn export_reports_a_bad_path() {
        let (mut app, d) = test_app("badpath");
        app.open_export_dialog(Path::new("Notes and links.md"));
        let Some(Modal::Export(mut dialog)) = app.modal.take() else { panic!() };
        // a file where a folder is needed: cannot be written on any system
        dialog.path = d.join("Notes and links.md").join("x.pdf").to_string_lossy().into_owned();
        assert!(export_now(&mut app, &mut dialog).is_err());
    }

    // spec: PDF-001, DATA-008, #1488
    #[test]
    fn pdf_001_the_export_of_a_note_that_cannot_be_read_is_an_error_that_names_it_and_writes_nothing_also_when_the_open_buffer_kept_its_text() {
        let (mut app, d) = test_app("unreadable");
        std::fs::write(d.join("Bad.md"), crate::markdown::export_unreadable_tests::DAMAGED).unwrap();
        app.vault.as_mut().unwrap().rescan();
        let why = app.vault.as_ref().unwrap().notes[Path::new("Bad.md")].unreadable.clone().unwrap();
        app.open_export_dialog(Path::new("Bad.md"));
        let Some(Modal::Export(mut dialog)) = app.modal.take() else { panic!("the export dialog opens") };
        dialog.engine = crate::pdf::export_dialog::ExportEngine::Builtin;
        // (removing `refuse_unreadable` in `start_note_export` lays out an empty document)
        let e = app.start_note_export(&mut dialog, &egui::Context::default()).unwrap_err();
        assert!(e.contains("“Bad.md”") && e.contains(&why), "{e}");
        assert!(!dialog.note_working() && !d.join("exports").join("Bad.pdf").exists(), "nothing was started or written");
        // a note that became unreadable while it is open keeps its last text in the buffer: that text is not exported either
        app.open(Path::new("Notes and links.md"), false);
        app.notes.get_mut(Path::new("Notes and links.md")).unwrap().unreadable = Some("damaged UTF-8 (byte 7)".into());
        app.open_export_dialog(Path::new("Notes and links.md"));
        let Some(Modal::Export(mut dialog)) = app.modal.take() else { panic!("the export dialog opens") };
        dialog.engine = crate::pdf::export_dialog::ExportEngine::Builtin;
        let e = app.start_note_export(&mut dialog, &egui::Context::default()).unwrap_err();
        assert!(e.contains("“Notes and links.md”") && e.contains("damaged UTF-8 (byte 7)"), "{e}");
        assert!(!dialog.note_working() && !d.join("exports").join("Notes and links.pdf").exists());
    }

    // spec: PDF-001, JOB-010, JOB-017
    #[test]
    fn the_export_of_a_note_is_a_task_with_its_text_and_cancel_stops_it_and_writes_no_file() {
        let (mut app, d) = test_app("note-task");
        let long: String = (0..30_000).map(|n| format!("Line {n} of a long note, with *words* and a [[Notes and links]] link.\n\n")).collect();
        std::fs::write(d.join("Long.md"), long).unwrap();
        app.vault.as_mut().unwrap().rescan();
        app.open_export_dialog(Path::new("Long.md"));
        let Some(Modal::Export(mut dialog)) = app.modal.take() else { panic!("the export dialog opens") };
        dialog.engine = crate::pdf::export_dialog::ExportEngine::Builtin;
        let key = crate::pdf::book_dialog::PDF_EXPORT;
        assert!(!dialog.note_working() && app.busy.list().is_empty());
        app.start_note_export(&mut dialog, &egui::Context::default()).unwrap();
        // the window is not held: the call returned and the task is listed with its text and Cancel
        let listed = app.busy.info(&key);
        assert!(listed.as_ref().is_some_and(|t| t.cancellable && t.label == "Exporting “Long” to PDF…"), "{listed:?}");
        assert!(dialog.note_working());
        // no second export beside it, from this dialog or another (JOB-005)
        assert_eq!(app.start_note_export(&mut dialog, &egui::Context::default()).unwrap_err(), "Another PDF export is still running");
        // Cancel of the dialog (JOB-010) stops the work; the PDF is not saved
        dialog.cancel_note();
        assert!(!dialog.note_working());
        wait_idle(&app);
        assert!(app.busy.list().is_empty() && app.note_export_tick(&mut dialog).is_none());
        assert!(!d.join("exports/Long.pdf").exists(), "a stopped export writes nothing");
        // the list's own Cancel stops it too: the job ends with an error, never with a half PDF
        app.start_note_export(&mut dialog, &egui::Context::default()).unwrap();
        let id = app.busy.info(&key).unwrap().id;
        assert!(app.busy.cancel(id));
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        let stopped = loop {
            if let Some(done) = app.note_export_tick(&mut dialog) {
                break done;
            }
            assert!(std::time::Instant::now() < end, "the export ends");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        // a long note may finish before the token is looked at; if it was stopped, it says so and writes nothing
        match stopped {
            Err(e) => assert_eq!((e.as_str(), d.join("exports/Long.pdf").exists()), ("The export was cancelled", false)),
            Ok(out) => assert!(out.is_file()),
        }
        assert!(app.busy.list().is_empty());
    }

    fn last_toast(app: &ShaleApp) -> String {
        app.toasts.last().map(|(t, _)| t.clone()).unwrap_or_default()
    }

    // spec: VAULT-027
    #[test]
    fn a_new_note_with_a_character_windows_forbids_is_saved_under_a_portable_name_and_the_toast_says_so() {
        let (mut app, d) = test_app("portable-new-note");
        app.cfg.date_prefix_new_notes = false;
        let rel = app.create_note(Path::new(""), "a:b", false).unwrap();
        assert_eq!(rel, PathBuf::from("a-b.md"));
        assert!(d.join("a-b.md").exists());
        assert_eq!(last_toast(&app), "Saved as `a-b.md`: `:` is not allowed on Windows");
        // nothing to tell for a good name
        app.create_note(Path::new(""), "Plain", false).unwrap();
        assert_eq!(last_toast(&app), "Created “Plain”");
        // a device name, a trailing dot, a long name
        let rel = app.create_note(Path::new(""), "aux", false).unwrap();
        assert_eq!(rel, PathBuf::from("aux_.md"));
        assert_eq!(last_toast(&app), "Saved as `aux_.md`: `aux` is a reserved name on Windows");
        // in the temp folder its path is longer than 260 characters on Windows (DATA-013)
        let rel = app.create_note(Path::new(""), &"x".repeat(250), false).unwrap();
        assert_eq!(rel.file_name().unwrap().len(), 200);
        assert!(last_toast(&app).ends_with("the name is longer than 200 bytes"), "{}", last_toast(&app));
        // with the date prefix the prefix is part of the 200 bytes
        app.cfg.date_prefix_new_notes = true;
        let rel = app.create_note(Path::new(""), "p?q", false).unwrap();
        assert_eq!(rel, PathBuf::from(format!("{}p-q.md", vault::date_prefix_today())));
    }

    // spec: VAULT-027
    #[test]
    fn a_red_link_with_a_forbidden_character_is_rewritten_to_the_name_its_note_really_got() {
        let (mut app, d) = test_app("portable-red-link");
        app.cfg.date_prefix_new_notes = false;
        std::fs::write(d.join("Source.md"), "see [[Plan: v2]] and [x](Plan: v2.md) and [[Other]]\n").unwrap();
        app.rescan();
        app.open(Path::new("Source.md"), false);
        app.open_link("Plan: v2", None, Some(PathBuf::from("Source.md")), false);
        assert!(d.join("Plan- v2.md").exists());
        let text = app.notes[Path::new("Source.md")].text.clone();
        assert_eq!(text, "see [[Plan- v2|Plan: v2]] and [x](Plan-%20v2.md) and [[Other]]\n");
        assert!(app.vault.as_ref().unwrap().exists("Plan- v2", None), "the link reaches the note");
    }

    // spec: VAULT-027
    #[test]
    fn renaming_to_a_name_with_a_forbidden_character_uses_a_portable_one_tells_it_and_keeps_links() {
        let (mut app, d) = test_app("portable-rename");
        app.cfg.date_prefix_new_notes = false;
        std::fs::write(d.join("Linker.md"), "to [[Mine]]\n").unwrap();
        std::fs::write(d.join("Mine.md"), "mine\n").unwrap();
        app.rescan();
        app.rename(Path::new("Mine.md"), "Notes and links: 2026?").unwrap();
        assert!(d.join("Notes and links- 2026-.md").exists() && !d.join("Mine.md").exists());
        assert_eq!(last_toast(&app), "Renamed to `Notes and links- 2026-.md`: `:` `?` are not allowed on Windows and updated links in 1 file(s)");
        assert_eq!(std::fs::read_to_string(d.join("Linker.md")).unwrap(), "to [[Notes and links- 2026-]]\n", "the link has the real name");
        // a folder, and a plain rename says nothing about portability
        app.rename(Path::new("Thesis sample"), "Work*").unwrap();
        assert!(d.join("Work-").is_dir());
        assert!(last_toast(&app).starts_with("Renamed to `Work-`: `*` is not allowed"), "{}", last_toast(&app));
        app.rename(Path::new("Work-"), "Work").unwrap();
        assert!(last_toast(&app).starts_with("Renamed to “Work”"), "{}", last_toast(&app));
    }

    // spec: VAULT-016, DATA-013
    #[test]
    fn a_rename_that_only_changes_letter_case_is_done_also_where_letter_case_is_ignored() {
        let (mut app, d) = test_app("case-rename");
        std::fs::write(d.join("Linker.md"), "to [[mine]]\n").unwrap();
        std::fs::write(d.join("mine.md"), "mine\n").unwrap();
        std::fs::create_dir(d.join("work")).unwrap();
        app.rescan();
        app.rename(Path::new("mine.md"), "Mine").unwrap();
        assert!(last_toast(&app).starts_with("Renamed to “Mine”"), "{}", last_toast(&app));
        app.rename(Path::new("work"), "Work").unwrap();
        // the folder lists the new spelling (on macOS and Windows the old one would still open it)
        let listed: Vec<String> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        for (new, old) in [("Mine.md", "mine.md"), ("Work", "work")] {
            assert!(listed.iter().any(|n| n == new) && !listed.iter().any(|n| n == old), "{listed:?}");
        }
        assert_eq!(std::fs::read_to_string(d.join("Mine.md")).unwrap(), "mine\n");
        assert!(app.vault.as_ref().unwrap().exists("Mine", None), "the vault knows it by its new name");
    }

    // spec: VAULT-027
    #[test]
    fn a_new_folder_with_a_forbidden_character_gets_a_portable_name_and_a_toast() {
        let (mut app, d) = test_app("portable-folder");
        app.cfg.date_prefix_new_notes = false;
        assert_eq!(app.create_folder(Path::new(""), "Notes: a").unwrap(), PathBuf::from("Notes- a"));
        assert!(d.join("Notes- a").is_dir());
        assert_eq!(last_toast(&app), "Saved as `Notes- a`: `:` is not allowed on Windows");
        let n = app.toasts.len();
        app.create_folder(Path::new(""), "Fine").unwrap();
        assert_eq!(app.toasts.len(), n, "no toast for a good name");
    }

    // spec: VAULT-027
    #[test]
    fn a_new_drawing_and_a_converted_canvas_get_portable_names_within_127_bytes() {
        let (mut app, d) = test_app("portable-drawing");
        app.cfg.date_prefix_new_notes = false;
        app.new_drawing(Path::new(""), None);
        assert!(d.join("Drawing.excalidraw").exists());
        // a canvas whose name is long and has a colon: the drawing made from it is portable
        let long = format!("{}: map", "k".repeat(200));
        std::fs::write(d.join(format!("{long}.canvas")), r#"{"nodes":[],"edges":[]}"#).unwrap();
        app.rescan();
        let to = app.convert_canvas(Path::new(&format!("{long}.canvas")), false).unwrap();
        let name = to.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.len() <= 127 && !name.contains(':') && name.ends_with(".excalidraw.md"), "{name}");
        assert!(d.join(&to).exists());
    }
}
