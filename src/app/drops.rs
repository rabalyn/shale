//! Drag and drop into the app (e-mails, calendar events, files, text) and the Import dialog.

use super::sync::TreeHold;
use super::{Action, Modal, NoteDoc, ShaleApp};
use crate::file_picker::Request;
use crate::import::dialog::{ImportAction, ImportDialog};
use crate::import::{self, Item};
use crate::theme;
use crate::vault::rel_to_string;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Stroke, Ui, Vec2};
use std::path::{Path, PathBuf};

/// The key under which the Import dialog asks the file picker for files (IMP-075).
const IMPORT_PICK: &str = "import-add";

/// A place on screen something can be dropped on: new notes go to `folder`, and (if set)
/// links to them are added to `note`.
#[derive(Clone, Debug)]
pub struct DropZone {
    pub rect: Rect,
    pub folder: PathBuf,
    pub note: Option<PathBuf>,
}

/// A running import of dropped things: where its items arrive, and the folder zone it was dropped on
/// (the folder, and the note inside it if any).
pub(crate) struct PendingDrop {
    rx: DropRead,
    zone: Option<(PathBuf, Option<PathBuf>)>,
    // held while the items are read: the read is listed with the other busy tasks (JOB-023)
    _task: Option<crate::busy::Task>,
}

/// Where the items of a read arrive: the items and what to tell about them, or why the read failed.
pub(crate) type DropRead = std::sync::mpsc::Receiver<Result<(Vec<crate::import::Item>, Vec<String>), String>>;

/// The task of one read of dropped things or of stored mails for the Import dialog; several run
/// side by side, each with its own number.
const IMPORT_READ: &str = "import-read";

/// The drag-and-drop state of the window: where things can be dropped this frame, what is dragged
/// over the window, and the drops being read in the background.
#[derive(Default)]
pub(crate) struct DragState {
    /// files that come in by the clipboard instead (MEDIA-033)
    pub(crate) paste: super::paste_files::Pasting,
    /// where things can be dropped this frame
    pub(crate) drop_zones: Vec<DropZone>,
    /// file list drop targets this frame: (row, folder to move into, a closed folder row)
    pub(crate) tree_targets: Vec<(Rect, PathBuf, bool)>,
    /// a closed folder hovered while dragging, since when (it opens after a moment)
    pub(crate) tree_hover: Option<(PathBuf, std::time::Instant)>,
    pub(crate) calendar_areas: Vec<Rect>,
    /// something from another program is dragged over the window (Wayland)
    pub(crate) ext_hover: Option<Pos2>,
    /// the kinds the last drag from another program offered
    pub(crate) last_offered: Vec<String>,
    /// something Shale can't take is dragged over the window: where, and what it offers
    #[cfg(target_os = "linux")]
    pub(crate) ext_refused: Option<(Pos2, Vec<String>)>,
    /// test drops from `--keys` (handled like drops from other programs)
    #[cfg(target_os = "linux")]
    pub(crate) fake_drops: Vec<crate::import::wl_drop::DropEvent>,
    /// imports of drops being read in the background
    pub(crate) pending_drops: Vec<PendingDrop>,
    /// a drop from another program is being read
    pub(crate) drop_busy: bool,
    /// how many reads were started (the number of the next one's task)
    reads: u64,
}

impl DragState {
    /// The start of a frame: nothing is a place to drop yet, the widgets say where they are while they are drawn.
    pub(crate) fn begin_frame(&mut self) {
        self.drop_zones.clear();
        self.calendar_areas.clear();
        self.tree_targets.clear();
    }

    /// Remember where things can be dropped this frame (the smallest zone under the pointer wins).
    pub fn add_drop_zone(&mut self, rect: Rect, folder: PathBuf, note: Option<PathBuf>) {
        if rect.is_positive() {
            self.drop_zones.push(DropZone { rect, folder, note });
        }
    }

    /// Calendar areas: an event dropped back on them is not imported.
    pub fn add_calendar_area(&mut self, rect: Rect) {
        self.calendar_areas.push(rect);
    }

    /// A move (VAULT-077): the reads that have not ended keep the folder and the note they were dropped on.
    pub(crate) fn moved(&mut self, remap: &dyn Fn(&Path) -> Option<PathBuf>) {
        for (folder, note) in self.pending_drops.iter_mut().filter_map(|p| p.zone.as_mut()) {
            for path in std::iter::once(folder).chain(note) {
                if let Some(new) = remap(path) {
                    *path = new;
                }
            }
        }
    }

    /// `rel` went to the trash (VAULT-077): a read that has not ended is not aimed at it any more, so that its import makes nothing where it was.
    pub(crate) fn gone(&mut self, rel: &Path) {
        for drop in &mut self.pending_drops {
            match &mut drop.zone {
                Some((folder, _)) if folder.starts_with(rel) => drop.zone = None,
                Some((_, note)) if note.as_ref().is_some_and(|n| n.starts_with(rel)) => *note = None,
                _ => {}
            }
        }
    }

    /// Start reading `rx` for the Import dialog as a task with `label`; `zone` is where it was dropped.
    pub(crate) fn read_started(&mut self, busy: &crate::busy::Busy, label: &str, rx: DropRead, zone: Option<(PathBuf, Option<PathBuf>)>) {
        self.reads += 1;
        let task = busy.begin(crate::busy::Key::new(IMPORT_READ).with(&self.reads.to_string()), label);
        self.pending_drops.push(PendingDrop { rx, zone, _task: task });
    }

    pub(crate) fn zone_at(&self, p: Pos2) -> Option<DropZone> {
        self.drop_zones.iter().filter(|z| z.rect.contains(p)).min_by(|a, b| a.rect.area().total_cmp(&b.rect.area())).cloned()
    }
}

/// What one import made.
struct ImportResult<'a> {
    made: &'a [PathBuf],
    files: &'a [PathBuf],
    linked: &'a [import::Linked],
    reused: &'a [import::Reused],
    errors: Vec<String>,
}

impl ShaleApp {
    /// The vault's folders for the folder picker (without the media folder and hidden ones).
    pub fn import_folders(&self) -> Vec<String> {
        let Some(v) = self.vault.as_ref() else { return vec![] };
        let media = crate::media::MediaFolder::load(&v.root);
        let mut f: Vec<String> = v.folders.iter().map(|p| rel_to_string(p)).filter(|s| !s.is_empty() && !media.holds(std::path::Path::new(s)) && !s.split('/').any(|p| p.starts_with('.'))).collect();
        f.sort_by_key(|s| s.to_lowercase());
        f
    }

    /// The vault-relative source folder of an addon for the Import dialog (`addons/Mail`), checked on
    /// the resolved path now (ADDON-006); empty when the setting is refused (the import then says why).
    pub fn import_source_dir(&self, source: crate::source_folders::Source) -> String {
        let Some(v) = self.vault.as_ref() else { return String::new() };
        crate::addons::source_path(&v.root, &self.vdata.settings, source, "").map(|p| rel_to_string(p.as_path())).unwrap_or_default()
    }

    /// Where the last mail or event import (`last_import_folder`) or the last saved post
    /// (`last_social_folder`) went, as a vault folder below its source folder (the memory holds only
    /// the free subfolder below it, IMP-006, SOC-012).
    pub fn last_addon_folder(&self, source: crate::source_folders::Source) -> PathBuf {
        let free = if source == crate::source_folders::Source::SocialImport { &self.vdata.state.last_social_folder } else { &self.vdata.state.last_import_folder };
        let dir = PathBuf::from(self.import_source_dir(source));
        match crate::addons::path::check_relative(free) {
            Ok(f) if !dir.as_os_str().is_empty() => dir.join(f.as_path()),
            _ => dir,
        }
    }

    /// Tags to offer: the recently used ones, then the vault's most used ones.
    pub fn tag_choices(&self) -> Vec<String> {
        let mut out: Vec<String> = self.vdata.state.recent_tags.clone();
        if let Some(v) = self.vault.as_ref() {
            let mut all = v.all_tags();
            all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            for (t, _) in all {
                if t != "person" && !out.iter().any(|o| o.eq_ignore_ascii_case(&t)) {
                    out.push(t);
                }
            }
        }
        out.truncate(24);
        out
    }

    /// What the Import does with Word files: nothing special while the setting is off (IMP-036).
    pub fn word_import(&self) -> import::Word {
        if self.cfg.docx_import {
            import::Word::On(import::docx::locate(&self.cfg.pandoc_path))
        } else {
            import::Word::Off
        }
    }

    /// Show the Import dialog with these items (or add them to the open one).
    /// `zone`: where they were dropped (folder, and a note to link them from).
    pub fn open_import(&mut self, mut items: Vec<Item>, notes: Vec<String>, zone: Option<(PathBuf, Option<PathBuf>)>) {
        if self.vault.is_none() {
            self.toast("Open a vault first to import into it.");
            return;
        }
        // another dialog that holds something is not replaced: nothing is imported and the message says so (#1519); an Import dialog that is open takes the items
        if self.refuse_import_for_dialog() {
            return;
        }
        {
            self.diagram_import_items(&mut items);
            let Some(v) = self.vault.as_ref() else { return };
            import::word_items(&mut items, &self.word_import());
            import::mark_duplicates(v, &mut items);
            import::find_continues(v, &mut items);
            import::find_people(v, &self.vdata.settings.book_folders(), &mut items);
        }
        // files from outside the vault start with what the setting says (Ask: Copy, the dialog asks)
        import::preset_how(&mut items, self.cfg.outside_files.preset());
        if let Some(mut d) = self.take_import_dialog() {
            let first_new = d.items.len();
            d.items.extend(items);
            d.follow_mode();
            import::apply_skip_signatures(&mut d.items[first_new..], d.skip_signatures);
            d.notes.extend(notes);
            if let Some((folder, note)) = zone {
                d.folder = if d.mode.is_some() { import::addon::free_of(d.source_dir(), &rel_to_string(&folder)) } else { rel_to_string(&folder) };
                d.folder_follows = false;
                if note.is_some() {
                    d.link_into = note;
                    d.link_on = true;
                }
            } else if d.folder_follows {
                d.follow_continued_folder();
            }
            self.suggest_tags(&mut d);
            self.put_import_dialog(d);
            return;
        }
        let zone_given = zone.is_some();
        let (folder, link_into, link_on) = match zone {
            Some((f, note)) => (rel_to_string(&f), note.clone(), note.is_some()),
            None => {
                let open_note = self.current_path().filter(|p| p.extension().map(|e| e == "md").unwrap_or(false));
                // the box is a free subfolder of the source folder when every item is a mail, event or post (IMP-006); else a vault folder
                let mut folder = match import::addon::of_items(&items) {
                    Some(source) => rel_to_string(&self.last_addon_folder(source)),
                    None if self.vdata.state.last_own_folder.is_empty() => rel_to_string(&self.current_folder()),
                    None => self.vdata.state.last_own_folder.clone(),
                };
                // not into the contacts because a contact note happens to be open
                let in_book = self.vdata.settings.book_folders().iter().map(|b| b.to_lowercase()).any(|pd| folder.to_lowercase() == pd || folder.to_lowercase().starts_with(&format!("{pd}/")));
                if in_book {
                    folder.clear();
                }
                (folder, open_note, false)
            }
        };
        let mode = import::addon::of_items(&items);
        let (mail_dir, social_dir) = (self.import_source_dir(crate::source_folders::Source::MailImport), self.import_source_dir(crate::source_folders::Source::SocialImport));
        // a folder of the drop or of the last import, below the source folder: its free part only
        let folder = match mode {
            Some(source) => import::addon::free_of(if source == crate::source_folders::Source::SocialImport { &social_dir } else { &mail_dir }, &folder),
            None => folder,
        };
        let mut d = Box::new(ImportDialog::new(items, notes, folder, String::new(), link_into, link_on).with_busy(&self.busy));
        (d.mail_dir, d.social_dir) = (mail_dir, social_dir);
        d.people_dir = self.vdata.settings.new_contact_folder();
        d.root = self.vault.as_ref().map(|v| v.root.clone()).unwrap_or_default();
        d.header_list = self.cfg.import_header_list;
        d.skip_signatures = self.cfg.import_skip_signatures;
        d.leave_out_quoted = self.cfg.import_leave_out_quoted;
        // a continued mail goes next to the note it continues, unless a folder was dropped on (IMP-069)
        if !zone_given {
            d.folder_follows = true;
            d.follow_continued_folder();
        }
        import::apply_skip_signatures(&mut d.items, d.skip_signatures);
        self.suggest_tags(&mut d);
        self.put_import_dialog(d);
    }

    /// Tags for the dialog's items: the vault's tags written in them are put in right away, the
    /// learned ones offered as suggestions.
    pub fn suggest_tags(&self, d: &mut ImportDialog) {
        let Some(v) = self.vault.as_ref() else { return };
        let text: String = d.items.iter().filter(|i| i.include).map(|i| i.tag_text()).collect::<Vec<_>>().join("\n");
        let known: Vec<String> = v.all_tags().into_iter().map(|t| t.0).filter(|t| !t.eq_ignore_ascii_case("person")).collect();
        let mut tags = import::parse_tags(&d.tags);
        for t in crate::import::tagwords::direct(&known, &text) {
            if !d.auto_tags.contains(&t) {
                d.auto_tags.push(t.clone());
                if !tags.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                    tags.push(t);
                }
            }
        }
        d.tags = tags.join(", ");
        d.suggested = self.tag_learner.words.as_ref().map(|tw| crate::import::tagwords::suggest(tw, &text, &d.auto_tags)).unwrap_or_default();
    }

    /// Let the tag learner work a step; what it reports is shown as toasts.
    pub fn learn_tags_tick(&mut self) {
        for m in self.tag_learner.tick(self.vault.as_ref(), &self.busy, Some(&*self.sync.tree)) {
            self.toast(m);
        }
    }

    /// Let the person colours work a step (PPL-008): count in the background, save, and set the snapshot the views ask; what it reports is
    /// shown as toasts. Before the frame draws a person, so a colour that changed shows in the same frame.
    pub fn person_colours_tick(&mut self) {
        for m in self.person_colours.frame(self.vault.as_ref(), &self.sync.tree, &self.vdata.settings, &self.busy) {
            self.toast(m);
        }
    }

    /// A contact note for `[[p Name` (made in the people folder).
    pub fn create_person(&mut self, name: &str) {
        let dir = self.vdata.settings.new_contact_folder();
        let other = self.vdata.settings.book_folders();
        // tried once, never waited for (SYNC-160): busy, no note is made; the `[[p Name` link is in the text and makes it at a click
        let Some(tree) = self.hold_for_new_note() else { return };
        let Some(v) = self.vault.as_mut() else { return };
        let p = crate::import::people::Person { name: name.trim().to_string(), email: String::new(), role: crate::import::people::Role::From, existing: None, on: true };
        match crate::import::people::ensure_note(&tree, v, &dir, &other, &p) {
            Ok(rel) => self.toast_note(format!("Contact note “{}” made", rel_to_string(&rel)), rel.clone()),
            Err(e) => self.toast(e),
        }
    }

    /// Add the files `paths` to the items of the Import dialog (IMP-001, IMP-075): each is read as
    /// a mail, an event, a note, a picture, … or kept as a file; what cannot be taken is told in
    /// the dialog. True when something was added.
    pub(crate) fn add_import_paths(&mut self, d: &mut ImportDialog, paths: &[PathBuf]) -> bool {
        let (mut items, notes) = import::items_from_paths(paths);
        import::word_items(&mut items, &self.word_import());
        self.diagram_import_items(&mut items);
        import::preset_how(&mut items, self.cfg.outside_files.preset());
        if let Some(v) = self.vault.as_ref() {
            import::mark_duplicates(v, &mut items);
            import::find_continues(v, &mut items);
        }
        if let Some(v) = self.vault.as_ref() {
            import::find_people(v, &self.vdata.settings.book_folders(), &mut items);
        }
        let added = !items.is_empty();
        d.items.extend(items);
        if d.folder_follows {
            d.follow_continued_folder();
        }
        self.suggest_tags(d);
        d.notes = notes;
        added
    }

    /// The files the person chose with "Add files…" are added to the Import dialog (IMP-075). True: the button of an importer was pressed and its add-on's page took
    /// the place of this dialog, which the person chose in the dialog itself (EXT-244, #1519): the dialog closes.
    pub(crate) fn take_import_picks(&mut self, d: &mut ImportDialog) -> bool {
        let mut left = false;
        if let Some(key) = d.importer.take() {
            if self.open_importer(&key) {
                left = true;
            } else {
                d.error = Some("That importer is not installed.".into());
            }
        }
        if let Some(picked) = self.pick.take(IMPORT_PICK) {
            self.add_import_paths(d, &picked.paths);
        }
        left
    }

    /// Apply what the Import dialog asked for. True when it should close.
    pub fn import_action(&mut self, d: &mut ImportDialog, a: ImportAction) -> bool {
        match a {
            ImportAction::Cancel => true,
            ImportAction::AddPath => {
                let p = PathBuf::from(crate::layout::shellexpand(&d.add_path));
                if self.add_import_paths(d, &[p]) {
                    d.add_path.clear();
                }
                false
            }
            ImportAction::AddonLink(click) => {
                // the link opens the page of an add-on in Settings in place of this dialog: the person chose that in the dialog, so it closes (#1519)
                self.actions.push(Action::AddonLink(click));
                true
            }
            ImportAction::Browse => {
                self.pick.ask(IMPORT_PICK, Request::files("Add files to import").button("Add").filters(import::pick_filters()));
                false
            }
            ImportAction::Import => {
                // what a job proved counts for this attempt only: one that ends early (a busy lock) forgets it, and the next reads again (IMP-101)
                let proved = d.proved.take();
                // the box is the free subfolder of a source folder when every ticked item is a mail, event or post, else a vault folder
                let mode = import::addon::of_items(&d.items);
                let folder = match import_folder(&d.folder, mode) {
                    Ok(f) => f,
                    Err(e) => {
                        d.error = Some(e);
                        return false;
                    }
                };
                // a mail, event or post goes into a source folder: not while those are moved, or laid out by a newer Shale (ADDON-028)
                if let Some(why) = self.sources_blocked().filter(|_| mode.is_some()) {
                    d.error = Some(why);
                    return false;
                }
                let free = rel_to_string(&folder);
                let tags = import::parse_tags(&d.tags);
                let source_dir = d.source_dir().to_string();
                let opts = import::Options {
                    folder: if mode.is_some() { PathBuf::new() } else { folder.clone() },
                    addons_folder: self.vdata.settings.addons_folder.clone(),
                    mail_free: if mode == Some(crate::source_folders::Source::MailImport) { free.clone() } else { String::new() },
                    social_free: if mode == Some(crate::source_folders::Source::SocialImport) { free.clone() } else { String::new() },
                    tags: tags.clone(),
                    keep_original: d.keep_original,
                    keep_docx: d.keep_docx,
                    people_dir: self.vdata.settings.new_contact_folder(),
                    other_books: self.vdata.settings.book_folders(),
                    header_list: d.header_list,
                    cut: import::mail_segments::TextCut { skip_signatures: d.skip_signatures, leave_out_quoted: d.leave_out_quoted },
                    ..Default::default()
                };
                // a mail in a thread rewrites the line of its neighbours: unsaved edits are saved first,
                // as for a rename (IMP-071, VAULT-042)
                // an item imported before and ticked again replaces its note: an open buffer of it is saved first, then reloaded (ADDON-012)
                let replaces = d.items.iter().any(|i| i.include && i.already.is_some() && import::addon::of_source(&i.source).is_some());
                let chains = replaces || d.items.iter().any(|i| i.include && i.continues.as_ref().is_some_and(|c| c.on));
                // every import writes into the vault, so every import holds the lock on its files; the window only tries (SYNC-151): busy, the dialog stays
                // open with its items and choices and says why, and nothing is made
                let Some(tree) = self.try_hold_sync_tree() else {
                    d.error = Some(crate::i18n::tr("import-tree-busy"));
                    return false;
                };
                if chains {
                    self.flush_dirty(&tree);
                }
                // the text a re-import replaces is kept in the history first (ADDON-012)
                let replaced: Vec<PathBuf> = d.items.iter().filter(|i| i.include && i.already.is_some() && import::addon::of_source(&i.source).is_some()).filter_map(|i| i.already.clone()).collect();
                for p in &replaced {
                    self.history_before_overwrite(&tree, p);
                }
                let Some(v) = self.vault.as_mut() else { return true };
                // pandoc takes its time: the Word files are converted in a job first (IMP-035), and the files of the vault the import may link are read in
                // another (IMP-101), never on this thread; the dialog calls this again when they are done
                d.proved = proved;
                match d.start_jobs(v.root.clone()) {
                    Ok(true) => return false,
                    Ok(false) => {}
                    Err(e) => {
                        d.error = Some(e);
                        return false;
                    }
                }
                let opts = import::Options { reuse: d.proved.take().unwrap_or_default(), ..opts };
                let import::Imported { notes: made, files, linked, reused, errors, touched, waiting_clips } = import::import(&tree, v, &d.items, &opts);
                // the open buffers of the neighbours show the line that was written, unless they hold unsaved edits (#1372)
                for c in &touched {
                    self.reload_buffer(c);
                }
                if made.is_empty() && files.is_empty() && linked.is_empty() && reused.is_empty() {
                    d.error = Some(if errors.is_empty() { "Nothing was imported.".into() } else { errors.join("\n") });
                    d.forget_conversions();
                    return false;
                }
                self.history_imported(&made, &touched);
                // the web pages of the spool that this dialog was for are done, but for one that became no note (CLIP-073)
                self.clip_dialog_done(&d.items, &waiting_clips);
                if d.link_on {
                    if let Some(note) = d.link_into.clone() {
                        self.add_links(&note, &made, &files, &linked, &reused, Some(&tree));
                    }
                }
                // remember the folder and tags for next time
                // remember whether replies of others were wanted (only asked when there were some)
                if let Some(on) = d
                    .items
                    .iter()
                    .filter(|i| i.include)
                    .filter_map(|i| match &i.source {
                        import::Source::Social { saved, replies, .. } if !saved.replies.is_empty() => Some(*replies),
                        _ => None,
                    })
                    .next_back()
                {
                    self.cfg.social_replies = on;
                }
                match mode {
                    Some(crate::source_folders::Source::SocialImport) => self.vdata.state.last_social_folder = free.clone(),
                    Some(_) => self.vdata.state.last_import_folder = free.clone(),
                    None if !made.is_empty() => self.vdata.state.last_own_folder = rel_to_string(&folder),
                    None => {}
                }
                for t in tags.iter().rev().filter(|_| !made.is_empty()) {
                    self.vdata.state.recent_tags.retain(|o| !o.eq_ignore_ascii_case(t));
                    self.vdata.state.recent_tags.insert(0, t.clone());
                }
                self.vdata.state.recent_tags.truncate(30);
                self.save_config();
                // a mail, event or post is in the dated folders below its source folder (and the free subfolder)
                let place_folder = if mode.is_some() { PathBuf::from(source_dir).join(&folder) } else { folder.clone() };
                // the folder of the notes; none when there are only files (the first file says where they are)
                let notes_folder = made.first().map(|first| if mode.is_some() { first.parent().unwrap_or(Path::new("")).to_path_buf() } else { folder.clone() });
                self.show_imported(&place_folder, notes_folder, ImportResult { made: &made, files: &files, linked: &linked, reused: &reused, errors });
                true
            }
        }
    }

    /// Say what an import made: the toasts, the folder opened in the tree, and the summary window or the one note.
    fn show_imported(&mut self, place_folder: &Path, notes_folder: Option<PathBuf>, result: ImportResult) {
        let ImportResult { made, files, linked, reused, errors } = result;
        let place = if place_folder.as_os_str().is_empty() { "the vault".to_string() } else { format!("“{}”", rel_to_string(place_folder)) };
        let note_text = match made.len() {
            0 => String::new(),
            1 => format!("Imported 1 note into {place}"),
            n => format!("Imported {n} notes into {place}"),
        };
        let file_text = match files.len() {
            0 => String::new(),
            1 => "Saved 1 file to the media folder".to_string(),
            n => format!("Saved {n} files to the media folder"),
        };
        let linked_text = match linked.len() {
            0 => String::new(),
            1 => "Linked 1 file where it is".to_string(),
            n => format!("Linked {n} files where they are"),
        };
        let reused_text = match reused.len() {
            0 => String::new(),
            1 => "Linked 1 file the vault has already".to_string(),
            n => format!("Linked {n} files the vault has already"),
        };
        let mut message = crate::messages::Message::new([note_text, file_text, linked_text, reused_text].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". "));
        if let Some(first) = made.first() {
            message = message.open(crate::messages::Target::Note(first.clone()));
        }
        self.say(message);
        // two or more results: a window says what was made (IMP-056); else the one is opened
        let summary = made.len() + files.len() + linked.len() + reused.len() >= 2;
        let mut errors = errors;
        if !summary {
            for e in errors.drain(..) {
                self.toast(e);
            }
        }
        // the folder of the notes, or the folder of the first file (none for files that stay outside)
        let shown = notes_folder.or_else(|| files.first().map(|f| f.parent().unwrap_or(Path::new("")).to_path_buf()));
        if let Some(shown) = shown {
            self.tree.expanded.insert(shown.clone());
            let mut p = shown.parent();
            while let Some(x) = p {
                if !x.as_os_str().is_empty() {
                    self.tree.expanded.insert(x.to_path_buf());
                }
                p = x.parent();
            }
        }
        self.actions.push(Action::Rescan);
        if summary {
            if let Some(v) = self.vault.as_ref() {
                self.open_modal(Modal::ImportSummary(Box::new(crate::import::summary::ImportSummary::new(v, made, files, linked, errors, place))));
            }
        } else if let Some(rel) = made.first().or(files.first()).or_else(|| reused.iter().find_map(|r| r.open.as_ref())) {
            self.actions.push(Action::Open { rel: rel.clone(), new_tab: false });
        }
    }

    /// Add "- [[note]]" lines for the new notes and "- ![[file]]" / "- [[file]]" lines for the saved
    /// media files, and a line with the link of each file that stays where it is, at the end of
    /// `note` (also when it is open). `tree` is the guard of the tree lock that the caller holds already (the lock is not
    /// re-entrant: taking it again would wait 30 s and then add nothing, #1373); none: it is taken here.
    pub(super) fn add_links(&mut self, note: &Path, made: &[PathBuf], files: &[PathBuf], linked: &[import::Linked], reused: &[import::Reused], tree: Option<&crate::git::TreeGuard>) {
        let mut lines: String = made.iter().map(|m| format!("- [[{}]]\n", crate::markdown::strip_md_ext(&m.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))).collect();
        lines.extend(files.iter().map(|f| format!("- {}\n", crate::media::link_for(f))));
        lines.extend(linked.iter().map(|l| format!("- {}\n", l.link)));
        // files the vault held already: linked with their own name as the text (IMP-103)
        lines.extend(reused.iter().map(|r| format!("- {}\n", r.link)));
        let join = |text: &str| -> String {
            let mut t = text.to_string();
            if !t.is_empty() && !t.ends_with('\n') {
                t.push('\n');
            }
            t.push_str(&lines);
            t
        };
        let append = |doc: &mut NoteDoc| {
            doc.text = join(&doc.text).into();
            doc.dirty = true;
            doc.last_edit = crate::scheduler::now() - std::time::Duration::from_secs(10);
        };
        if self.add_to_open_note(note, &append) {
            return;
        }
        let own;
        let tree = if let Some(tree) = tree {
            tree
        } else {
            own = match self.hold_or_follow() {
                TreeHold::Held(g) => g,
                // the lock was not free in time (a sync), or a move of the source folders had ended and was followed, which renames buffers: the links
                // are not dropped. A buffer that is at the note now gets them; else a new one is made from the index; both are saved by the
                // autosave as soon as the lock is free and flushed at the exit (SYNC-013, DATA-018)
                TreeHold::Busy | TreeHold::Followed => {
                    if self.add_to_open_note(note, &append) {
                        return;
                    }
                    let from_index = self.vault.as_ref().and_then(|v| v.notes.get(note)).filter(|n| n.unreadable.is_none()).map(|n| n.text.clone());
                    match from_index {
                        Some(text) => {
                            let mut doc = NoteDoc::loaded(text, None);
                            append(&mut doc);
                            self.notes.insert(note.to_path_buf(), doc);
                        }
                        None => self.links_not_added(note, "the note is not in the vault at this place any more, or it could not be read"),
                    }
                    return;
                }
            };
            &own
        };
        let Some(v) = self.vault.as_mut() else { return };
        // the file as it is now; one that can't be read is left alone
        if let Err(e) = v.edit_note(tree, note, |old| Some(join(old))) {
            self.links_not_added(note, &e.to_string());
        }
    }

    /// `append` the links to the open buffer of `note`; false when it is not open. A buffer of a note that could not be read is not edited (DATA-008, DATA-034): nothing
    /// would ever save it, and the rescue at the end leaves it out, so the person is told now.
    fn add_to_open_note(&mut self, note: &Path, append: &dyn Fn(&mut NoteDoc)) -> bool {
        let Some(doc) = self.notes.get_mut(note) else { return false };
        if doc.unreadable.is_some() {
            self.links_not_added(note, "it could not be read");
        } else {
            append(doc);
        }
        true
    }

    /// Say that the links were not put into `note`. The imported files are in the vault, so the person must not import again.
    fn links_not_added(&mut self, note: &Path, why: &str) {
        let text = format!("The links were NOT added to “{}” ({why}). The imported notes and files are in the vault: add the links by hand, and do not import again", rel_to_string(note));
        self.say(crate::messages::Message::new(text).open(crate::messages::Target::Note(note.to_path_buf())));
    }

    /// Take drops (files from the window system, data from Wayland, events dragged out of the
    /// calendar) and paint the drop highlight. Call after the layout of the frame.
    pub fn handle_drops(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // files dropped through the window system (X11, macOS, Windows)
        let (dropped, hovering_files) = ctx.input(|i| (i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>(), !i.raw.hovered_files.is_empty()));
        // the setup of the LaTeX export and Settings → Add-ons → LaTeX take the files first: a logo or a set of
        // templates is not something to import into the vault (TEX-017)
        let tex_target = self.tex_drop_target();
        // files dropped on the compose box of the Feeds tab became pictures there (SOC-058)
        let taken = std::mem::take(&mut self.social.intake.took_drop);
        if !dropped.is_empty() && !taken {
            match tex_target {
                Some(t) => self.tex_drop(t, &ctx, &dropped),
                None => {
                    let (items, notes) = import::items_from_paths(&dropped);
                    self.open_import(items, notes, None);
                }
            }
        }
        // drops from other programs on Wayland (and scripted test drops)
        #[cfg(target_os = "linux")]
        {
            let zoom = ctx.zoom_factor();
            let mut events = crate::import::wl_drop::take_events();
            events.append(&mut self.drag.fake_drops);
            for e in events {
                match e {
                    crate::import::wl_drop::DropEvent::Hover { x, y } => self.drag.ext_hover = Some(Pos2::new(x / zoom, y / zoom)),
                    crate::import::wl_drop::DropEvent::Leave => {
                        self.drag.ext_hover = None;
                        self.drag.ext_refused = None;
                    }
                    crate::import::wl_drop::DropEvent::Busy => {
                        self.drag.ext_hover = None;
                        self.drag.drop_busy = true;
                    }
                    crate::import::wl_drop::DropEvent::Refused { x, y, offered } => {
                        // only a hint at the pointer while it is over the window: passing over
                        // the window with a browser tab is not worth a message
                        self.drag.ext_hover = None;
                        self.drag.ext_refused = Some((Pos2::new(x / zoom, y / zoom), offered));
                    }
                    crate::import::wl_drop::DropEvent::Drop { x, y, parts, offered, report } => {
                        self.drag.ext_hover = None;
                        self.drag.drop_busy = false;
                        if let Some(t) = tex_target {
                            let paths = super::tex_setup::dropped_paths(&parts);
                            self.tex_drop(t, &ctx, &paths);
                            continue;
                        }
                        // a drop on the compose box of the Feeds tab adds pictures to the post, it is no import (SOC-058)
                        if self.social.intake.over(Pos2::new(x / zoom, y / zoom)) {
                            self.social.intake.queued.extend(super::tex_setup::dropped_paths(&parts));
                            ctx.request_repaint();
                            continue;
                        }
                        self.drag.last_offered = offered;
                        let zone = self.drag.zone_at(Pos2::new(x / zoom, y / zoom)).map(|z| (z.folder, z.note));
                        // looking a message up in Thunderbird's folders can take a moment
                        let c = ctx.clone();
                        let rx = crate::jobs::spawn(
                            move || {
                                let (items, mut notes) = import::items_from_parts(&parts);
                                if items.is_empty() && !report.is_empty() {
                                    // the exact story of each kind instead of just "(empty)"
                                    notes.retain(|n| !n.starts_with("  "));
                                    notes.extend(report);
                                }
                                (items, notes)
                            },
                            move || c.request_repaint(),
                        );
                        self.drag.read_started(&self.busy, "Reading the dropped files…", rx, zone);
                    }
                }
            }
            if let Some((p, offered)) = &self.drag.ext_refused {
                let shown: Vec<&str> = offered.iter().take(4).map(|s| s.as_str()).collect();
                self.paint_hint_text(&ctx, *p, &format!("Shale can't take this\n(it offers {}{})", shown.join(", "), if offered.len() > 4 { ", …" } else { "" }));
            }
        }
        // finished drops
        let mut done = Vec::new();
        self.drag.pending_drops.retain(|p| match p.rx.try_recv() {
            Ok(r) => {
                // a crash while reading the drop ends as a message in the import dialog
                done.push((r.unwrap_or_else(|e| (vec![], vec![format!("Reading the drop failed: {e}")])), p.zone.clone()));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for ((items, mut notes), zone) in done {
            if items.is_empty() && !self.drag.last_offered.is_empty() {
                notes.push(format!("It offered: {}", self.drag.last_offered.join(", ")));
                if self.drag.last_offered.iter().any(|o| o == "DELETE" || o == "STRING") {
                    notes.push(
                        "That program runs through X11 (XWayland). If it still sends nothing, start it as a Wayland program (for Thunderbird: MOZ_ENABLE_WAYLAND=1), or drag the message to a folder first and drop the .eml file.".into(),
                    );
                }
            }
            self.drag.last_offered.clear();
            self.open_import(items, notes, zone);
        }
        if !self.drag.pending_drops.is_empty() || self.drag.drop_busy {
            let p = ctx.content_rect().center_bottom() - Vec2::new(90.0, 60.0);
            self.paint_hint_text(&ctx, p, "Reading the dropped message…");
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // a file or folder dragged in the file list (over the board it is the board's, BOARD-035)
        // over the text of a note or a mail being written the drop is the one of `file_drag` (#998)
        let over_board = self.boards.view.claims_tree_drag(&ctx) || self.file_drag_tick(&ctx);
        if let (Some(drag), Some(p), false) = (egui::DragAndDrop::payload::<crate::panels::TreeDrag>(&ctx), pointer_now(&ctx), over_board) {
            let target = self.drag.tree_targets.iter().filter(|(r, _, _)| r.contains(p)).min_by(|a, b| a.0.area().total_cmp(&b.0.area())).cloned();
            let from = drag.0.clone();
            let name = from.file_name().map(|n| crate::markdown::strip_md_ext(&n.to_string_lossy()).to_string()).unwrap_or_default();
            let here = from.parent().map(|p| p.to_path_buf()).unwrap_or_default();
            let verdict = target.as_ref().map(|(_, into, _)| {
                if *into == here {
                    Err("already here")
                } else if into.starts_with(&from) {
                    Err("a folder can't go into itself")
                } else {
                    Ok(())
                }
            });
            // a closed folder opens when the pointer rests on it
            match &target {
                Some((_, f, true)) => match &self.drag.tree_hover {
                    Some((h, since)) if h == f => {
                        if since.elapsed() > std::time::Duration::from_millis(700) {
                            self.tree.expanded.insert(f.clone());
                            self.drag.tree_hover = None;
                        }
                    }
                    _ => self.drag.tree_hover = Some((f.clone(), std::time::Instant::now())),
                },
                _ => self.drag.tree_hover = None,
            }
            if ctx.input(|i| i.pointer.any_released()) {
                egui::DragAndDrop::clear_payload(&ctx);
                self.drag.tree_hover = None;
                if let (Some((_, into, _)), Some(Ok(()))) = (target, verdict) {
                    self.actions.push(Action::Move { from, into });
                }
            } else {
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("tree-drop")));
                let text = match (&target, verdict) {
                    (Some((r, into, _)), Some(Ok(()))) => {
                        // the whole list stands for the top of the vault: no box around it
                        if !into.as_os_str().is_empty() {
                            painter.rect_stroke(*r, CornerRadius::same(5), Stroke::new(1.5, theme::palette().accent), egui::StrokeKind::Inside);
                        }
                        format!("Move “{name}” into {}", if into.as_os_str().is_empty() { "the top of the vault".to_string() } else { format!("“{}”", rel_to_string(into)) })
                    }
                    (_, Some(Err(why))) => format!("“{name}”: {why}"),
                    _ => format!("Move “{name}”: drop it on a folder"),
                };
                self.paint_hint_text(&ctx, p, &text);
                ctx.request_repaint();
            }
        }
        // an event dragged out of the calendar
        let cal = egui::DragAndDrop::payload::<crate::calendar::ui::CalDrag>(&ctx);
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        if let (Some(drag), Some(p)) = (&cal, pointer) {
            let over_calendar = self.drag.calendar_areas.iter().any(|r| r.contains(p));
            let zone = if over_calendar { None } else { self.drag.zone_at(p) };
            if ctx.input(|i| i.pointer.any_released()) {
                egui::DragAndDrop::clear_payload(&ctx);
                if !over_calendar {
                    self.import_calendar_event(drag, zone.map(|z| (z.folder, z.note)));
                }
            } else if over_calendar {
                self.paint_hint_text(&ctx, p, &format!("Event: {}\ndrag it onto a note, a folder or the editor to import it\n(drop it on the calendar to move it)", drag.event.summary));
            } else {
                let label = format!("Event: {}", if drag.event.summary.is_empty() { "(no title)" } else { &drag.event.summary });
                self.paint_drop_hint(&ctx, p, zone.as_ref(), &label);
            }
        }
        let ext = self.drag.ext_hover.or(if hovering_files { pointer } else { None });
        self.social.intake.ext_hover = self.drag.ext_hover;
        let over_compose = ext.is_some_and(|p| self.social.intake.over(p));
        // the box of this frame is gone unless the Feeds tab draws it again
        self.social.intake.box_rect = None;
        // over the compose box, the box paints its own highlight
        if let (Some(p), false) = (ext, over_compose) {
            if let Some(t) = tex_target {
                self.paint_hint_text(&ctx, p, self.tex_drop_hint(t));
            } else {
                let zone = self.drag.zone_at(p);
                self.paint_drop_hint(&ctx, p, zone.as_ref(), "Drop to import");
            }
            ctx.request_repaint();
        }
    }

    /// Open the Import dialog for a calendar event: the one path of the drop of an event and of
    /// the Import button and menu entry of the calendar (IMP-002, CAL-034).
    pub(crate) fn import_calendar_event(&mut self, drag: &crate::calendar::ui::CalDrag, zone: Option<(PathBuf, Option<PathBuf>)>) {
        let file = format!("{}.ics", if drag.event.summary.trim().is_empty() { "event".to_string() } else { drag.event.summary.replace(['/', '\\'], "-") });
        let item = import::event_item(drag.event.clone(), drag.calendar.clone(), Some((file, crate::calendar::ics::to_ics("", std::slice::from_ref(&drag.event)).into_bytes())));
        self.open_import(vec![item], vec![], zone);
    }

    fn paint_drop_hint(&self, ctx: &egui::Context, p: Pos2, zone: Option<&DropZone>, what: &str) {
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drop-hint")));
        let target = match zone {
            Some(z) => {
                painter.rect_filled(z.rect, CornerRadius::same(4), theme::palette().accent.gamma_multiply(0.12));
                painter.rect_stroke(z.rect, CornerRadius::same(4), Stroke::new(1.5, theme::palette().accent), egui::StrokeKind::Inside);
                let folder = if z.folder.as_os_str().is_empty() { "the vault".to_string() } else { format!("“{}”", rel_to_string(&z.folder)) };
                match &z.note {
                    Some(n) => format!("into {folder}, linked from “{}”", crate::markdown::strip_md_ext(&n.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())),
                    None => format!("into {folder}"),
                }
            }
            None => "into the folder used last (or drop it on a note or folder)".to_string(),
        };
        self.paint_hint_text(ctx, p, &format!("{what}\n{target}"));
    }

    pub(crate) fn paint_hint_text(&self, ctx: &egui::Context, p: Pos2, text: &str) {
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drop-hint")));
        let text = text.to_string();
        let galley = painter.layout_no_wrap(text, theme::body_font(), theme::palette().text_strong);
        let r = Rect::from_min_size(p + Vec2::new(16.0, 12.0), galley.size() + Vec2::new(16.0, 10.0));
        painter.rect_filled(r, CornerRadius::same(6), theme::palette().bg_secondary);
        painter.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0, theme::palette().border), egui::StrokeKind::Inside);
        painter.galley(r.min + Vec2::new(8.0, 5.0), galley, Color32::WHITE);
    }
}

fn pointer_now(ctx: &egui::Context) -> Option<Pos2> {
    ctx.input(|i| i.pointer.latest_pos())
}

/// The folder the Import dialog's box names: a free subfolder of a source folder for a mail, event or post (`mode`), else a vault folder.
fn import_folder(typed: &str, mode: Option<crate::source_folders::Source>) -> Result<PathBuf, String> {
    let free = typed.trim().trim_matches('/');
    match mode {
        Some(_) if free.is_empty() => Ok(PathBuf::new()),
        Some(m) => crate::addons::path::check_relative(free).map(|p| p.into_path_buf()).map_err(|r| format!("{}: {r}", m.setting_name())),
        None => import::clean_folder(typed),
    }
}
