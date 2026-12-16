//! The Vault tab: the folder, closing it and the address books.

use super::anchor::anchor;
use super::Asks;
use crate::app::{Action, ShaleApp};
use eframe::egui::{self, Ui};
use std::path::PathBuf;

/// How many notes with open links Settings → Vault names (the rest is counted).
const OPEN_LINKS_SHOWN: usize = 20;

impl ShaleApp {
    pub(super) fn vault_tab(&mut self, ui: &mut Ui, vault_path: &mut String, asks: &mut Asks) -> bool {
        let mut changed = false;
        anchor(ui, "vault.folder", |ui| {
            ui.label("Vault folder");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(vault_path).desired_width(240.0));
                if ui.button("Choose…").on_hover_text("Choose the folder with the file picker").clicked() {
                    self.ask_vault_folder(crate::vault_menu::Purpose::Open);
                }
                if ui.button("Open").clicked() {
                    let p = PathBuf::from(crate::layout::shellexpand(vault_path));
                    if p.is_dir() {
                        self.actions.push(Action::OpenVault(p));
                        asks.close = true;
                    } else {
                        self.toasts.push(("That folder doesn't exist".into(), std::time::Instant::now()));
                    }
                }
            });
        });
        changed |= anchor(ui, "vault.reopen_last", |ui| {
            crate::clickable::pointer(ui.checkbox(&mut self.cfg.reopen_last_vault, "Reopen the last vault at start")).on_hover_text("Off: Shale always starts on the start screen, which lists your vaults.").changed()
        });
        // the entry of the system is the truth, not the settings file (CFG-090)
        anchor(ui, "vault.autostart", |ui| {
            let unavailable = crate::autostart::unavailable();
            let mut on = *self.autostart.get_or_insert_with(crate::autostart::is_enabled);
            let hover = "On: the system starts Shale when you log in, and it opens the vault opened last (if the setting above is on). Off by default.";
            let r = ui.add_enabled(unavailable.is_none(), egui::Checkbox::new(&mut on, "Start Shale when I log in"));
            if crate::clickable::pointer(r).on_hover_text(hover).changed() {
                match crate::autostart::set(on) {
                    Ok(()) => self.autostart = Some(on),
                    Err(e) => self.toasts.push((e, std::time::Instant::now())),
                }
            }
            if let Some(why) = unavailable {
                crate::theme::hint(ui, why);
            }
        });
        changed |= anchor(ui, "vault.mcp", |ui| {
            let hover = "On: an AI tool that runs the command `shale mcp` can read and, with your OK, change things through Shale's commands (MCP, over standard input and output; no network port). Tools that change things ask you in this window each time. Off by default.";
            let changed = crate::clickable::pointer(ui.checkbox(&mut self.cfg.mcp_enabled, "Let AI tools use Shale (MCP)")).on_hover_text(hover).changed();
            if self.remote.mcp_clients() > 0 {
                crate::theme::hint(ui, "An AI tool is connected.");
            }
            changed
        });
        changed |= anchor(ui, "vault.system_file_dialog", |ui| {
            crate::clickable::pointer(ui.checkbox(&mut self.cfg.system_file_dialog, "Use the system's file dialog"))
                .on_hover_text("On: choosing a file or folder opens the dialog of your system (the xdg-desktop-portal on Linux), which has its own shortcuts, search and New folder button. Off, or when there is none: Shale's own picker")
                .changed()
        });
        crate::theme::section_break(ui);
        if anchor(ui, "vault.close", |ui| ui.button("Close this vault (back to the start screen)").clicked()) {
            // (the window leaves the vault once the page no longer borrows it: `leave_open_vault`; the settings close only when the vault did or waits
            // for the sync, an edit that could not be saved keeps them open, DATA-009)
            asks.leave = true;
            asks.close = true;
        }
        changed |= self.addons_folder_ui(ui);
        crate::theme::section(ui, "Address books");
        changed |= anchor(ui, "vault.address_books", |ui| self.address_books_ui(ui));
        crate::theme::hint(ui, "Type [[p followed by a name to pick a person from any of these folders. New contact notes are made in the first one; imports and mail address completion use all of them.");
        crate::theme::section(ui, "Bibliography");
        changed |= anchor(ui, "vault.bibliography", |ui| {
            ui.horizontal(|ui| {
                ui.label("Bibliography file");
                ui.add(egui::TextEdit::singleline(&mut self.vdata.settings.bibliography).hint_text("refs.bib").desired_width(220.0))
                    .on_hover_text("The .bib file that notes use for citations such as [@key] when they have no property bibliography: of their own.")
                    .changed()
            })
            .inner
        });
        crate::theme::hint(ui, "A BibLaTeX or BibTeX file of the vault, as Zotero, JabRef or Citavi export it: a path, a file name or [[refs.bib]]. A note's own property bibliography: wins.");
        self.bibliography_status_ui(ui);
        changed |= self.media_folder_ui(ui);
        changed |= self.callout_types_ui(ui);
        changed |= self.person_colours_ui(ui);
        changed |= self.export_fonts_ui(ui);
        self.watching_ui(ui);
        changed |= self.trash_setting_ui(ui);
        self.names_check_ui(ui);
        self.outside_check_ui(ui);
        changed
    }

    /// The addons folder (ADDON-008): the text field with the default shown, the layout below it as
    /// an example, and why a value was refused. The value is saved when the field loses the focus
    /// (Enter or a click elsewhere); a value that is no folder keeps the old one. True when it changed.
    fn addons_folder_ui(&mut self, ui: &mut Ui) -> bool {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else {
            crate::theme::hint(ui, "Open a vault to choose where its sources keep their notes (addons folder).");
            return false;
        };
        let mut shown = self.addons_field.shown(&self.vdata.settings).to_string();
        let r = anchor(ui, "vault.addons_folder", |ui| {
            ui.horizontal(|ui| {
                ui.label("Addons folder");
                ui.add(egui::TextEdit::singleline(&mut shown).hint_text(crate::addons::DEFAULT_FOLDER).desired_width(200.0))
                    .on_hover_text("The addons folder: the folder of this vault that holds everything a source brings in (mail, social posts, chats, web clips, Zammad), with the notes of a month in <source>/<year>/<month>/ and their files in <source>/data/<year>/<month>/. Below the vault, never the vault itself. The default is “addons”.")
            })
            .inner
        });
        if r.changed() {
            self.addons_field.draft = Some(shown);
        }
        let mut changed = false;
        if r.lost_focus() {
            let sources = crate::source_folders::source_folders(&self.vdata, &self.cfg);
            changed = self.addons_field.commit(&root, &mut self.vdata.settings, &sources);
        }
        if let Some(problem) = &self.addons_field.problem {
            crate::theme::problem(ui, problem.clone());
        }
        // a new name while the sources have folders: the person decides whether they move (ADDON-008)
        if let Some((from, to)) = self.addons_field.ask.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Move the addons folder “{from}” to “{to}”? Everything in it moves, and the links to it are updated."));
                if ui.button("Move").clicked() {
                    self.addons_folder_move(&from, &to);
                    changed = true;
                }
                if ui.button("Cancel").clicked() {
                    self.addons_field.declined(None);
                }
            });
        }
        // the one-time move of the source folders (ADDON-030): tried again at every start, and here at once
        if let Some(why) = self.sources_blocked().filter(|_| !self.addons_move.running()) {
            crate::theme::problem(ui, why);
        }
        if self.addons_move.shows_button() {
            anchor(ui, "vault.addons_move", |ui| {
                ui.horizontal_wrapped(|ui| {
                    let running = self.addons_move.running();
                    if crate::clickable::pointer(ui.add_enabled(!running, egui::Button::new("Move now")))
                        .on_hover_text(
                            "Moves the notes and files that the sources (chat, mail and social import, web clips) left outside the addons folder into it, and tries again what the last run could not move. It runs by itself at every start.",
                        )
                        .clicked()
                    {
                        self.addons_move_now();
                    }
                    if running {
                        ui.label("Moving…");
                    } else if let Some(last) = &self.addons_move.last {
                        ui.label(last.clone());
                    }
                });
            });
        }
        // the notes whose links could not be rewritten, by path with the reason (ADDON-042); they block nothing
        if !self.addons_move.open_links.is_empty() {
            let mut notes: Vec<(&std::path::Path, &str)> = Vec::new();
            for o in &self.addons_move.open_links {
                if !notes.iter().any(|(n, _)| *n == o.note.as_path()) {
                    notes.push((o.note.as_path(), o.why.as_str()));
                }
            }
            crate::theme::problem(ui, crate::i18n::tr_count("addons-move-open-title", notes.len()));
            for (note, why) in notes.iter().take(OPEN_LINKS_SHOWN) {
                let (path, why): (String, &str) = (crate::vault::rel_to_string(note), why);
                crate::theme::hint(ui, crate::i18n::tr_args("addons-move-open-item", &[("note", path.as_str()), ("why", why)]));
            }
            if notes.len() > OPEN_LINKS_SHOWN {
                crate::theme::hint(ui, crate::i18n::tr_count("addons-move-open-more", notes.len() - OPEN_LINKS_SHOWN));
            }
        }
        // the layout as an example: on the field's hover, and under it only while it is being edited or asked about (the first page stays short, SET-002)
        let source = std::path::Path::new(&self.vdata.settings.addons_folder).join(crate::source_folders::Source::MailImport.default_folder());
        let month = crate::addons::layout::current_month();
        if let Ok(notes) = crate::addons::layout::notes_dir(&source, None, month) {
            if r.has_focus() || self.addons_field.draft.is_some() || self.addons_field.ask.is_some() {
                let files = crate::addons::layout::data_dir(&source, month);
                crate::theme::hint(
                    ui,
                    format!(
                        "Every source has a folder here, with the notes of a month in {}/ and their files in {}/. The default is “{}”.",
                        crate::vault::rel_to_string(&notes),
                        crate::vault::rel_to_string(&files),
                        crate::addons::DEFAULT_FOLDER
                    ),
                );
            }
        }
        changed
    }

    /// The address books (PPL-001, ZAM-060, EXT-115): a row each with its name and folder (and, for a book of your own, the property that holds the user ID), a button to remove it
    /// (the last one stays) and one to add a book. True when the list changed.
    fn address_books_ui(&mut self, ui: &mut Ui) -> bool {
        let mut books = self.vdata.settings.books();
        let (mut changed, mut remove) = (false, None);
        let many = books.len() > 1;
        for (i, b) in books.iter_mut().enumerate() {
            ui.horizontal_wrapped(|ui| {
                changed |= ui.add(egui::TextEdit::singleline(&mut b.name).hint_text("Name").desired_width(100.0)).on_hover_text("The name of the address book").changed();
                changed |= ui
                    .add(egui::TextEdit::singleline(&mut b.folder).hint_text(crate::import::people::DEFAULT_DIR).desired_width(140.0))
                    .on_hover_text("The folder of its contact notes. The first book of your own is where new contact notes are made.")
                    .changed();
                if b.kind == crate::vault_state::BookKind::Own {
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut b.id_property).hint_text("ID property").desired_width(110.0))
                        .on_hover_text("The property of your notes in this book that holds the organisation's user ID (for example personalnummer). A contact of an add-on with the same user ID is matched with the note first. Empty: the step is skipped.")
                        .changed();
                } else {
                    ui.label(egui::RichText::new("Zammad").small().color(crate::theme::palette().muted));
                }
                if ui.add_enabled(many, egui::Button::new("Remove book")).on_hover_text(if many { "Remove this address book from the list (its notes stay in the vault)" } else { "The last address book stays" }).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            books.remove(i);
            changed = true;
        }
        if ui.button("Add address book").on_hover_text("Another folder of contact notes").clicked() {
            books.push(crate::vault_state::AddressBook { name: format!("Address book {}", books.len() + 1), ..Default::default() });
            changed = true;
        }
        if changed {
            self.vdata.settings.address_books = books;
            self.vdata.settings.sync_people_dir();
        }
        changed
    }

    /// The media folder of the vault (VAULT-053, CFG-091): the folder, whether it has year and month folders, what
    /// a change does and does not do, and the attachment folder of an Obsidian vault as a suggestion (VAULT-054).
    /// True when the setting changed.
    fn media_folder_ui(&mut self, ui: &mut Ui) -> bool {
        use crate::media::folder;
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return false };
        crate::theme::section(ui, "Media folder");
        let mut changed = false;
        anchor(ui, "vault.media_folder", |ui| {
            let id = egui::Id::unique(("media-folder-text", root.clone()));
            let mut typed: String = ui.data_mut(|d| d.get_temp_mut_or_insert_with(id, || self.vdata.settings.media.dir.clone()).clone());
            ui.horizontal(|ui| {
                ui.label("Folder");
                let r = ui
                    .add(egui::TextEdit::singleline(&mut typed).hint_text(folder::DEFAULT_DIR).desired_width(220.0))
                    .on_hover_text("Where pasted, dropped and imported files, mail attachments, formula pictures, the files of saved chats and the pictures of clips are saved: a folder of the vault.");
                if r.changed() {
                    if let Ok(dir) = folder::check(&typed) {
                        self.vdata.settings.media.dir = dir;
                        changed = true;
                    }
                    ui.data_mut(|d| d.insert_temp(id, typed.clone()));
                }
            });
            if let Err(why) = folder::check(&typed) {
                ui.colored_label(crate::theme::palette().warn, format!("{why}. The folder in use stays {}.", self.vdata.settings.media.effective().dir));
            }
            changed |= crate::clickable::pointer(ui.checkbox(&mut self.vdata.settings.media.dated, "Year and month folders (Folder/2026/11/)"))
                .on_hover_text("On: a file goes to Folder/<year>/<month>/, for the month it is saved in. Off: to Folder itself. The file name keeps its date in front either way.")
                .changed();
        });
        crate::theme::hint(ui, "A change moves nothing: the files that are there stay where they are, and their links keep working. Only files saved from now on go to the new place.");
        let root_key = egui::Id::unique(("media-folder-obsidian", root.clone()));
        let suggestion: Option<folder::ObsidianSuggestion> = ui.data_mut(|d| d.get_temp_mut_or_insert_with(root_key, || folder::obsidian_suggestion(&root)).clone());
        if let Some(s) = suggestion.filter(|s| s.folder != self.vdata.settings.media.effective().dir || self.vdata.settings.media.dated) {
            ui.horizontal(|ui| {
                crate::theme::hint(ui, format!("Obsidian keeps its attachments in {} (.obsidian/app.json).", s.folder));
                if ui.button("Use this folder").on_hover_text("Sets the folder to the one of Obsidian, without year and month folders").clicked() {
                    self.vdata.settings.media = crate::media::MediaFolder { dir: s.folder.clone(), dated: false };
                    ui.data_mut(|d| d.insert_temp(egui::Id::unique(("media-folder-text", root.clone())), s.folder));
                    changed = true;
                }
            });
        }
        changed
    }

    /// What the bibliography of the default and of the open note is: the files, their entries, the
    /// skipped ones, the keys of the note that the file lacks (EDIT-123).
    fn bibliography_status_ui(&self, ui: &mut Ui) {
        let mut lines = if self.vdata.settings.bibliography.trim().is_empty() { vec![] } else { crate::bibliography::report::default_lines(&self.bib_default_effect()) };
        if let Some((name, text, effect)) = self.bib_note_effect() {
            lines.extend(crate::bibliography::report::note_lines(&name, &text, &effect));
        }
        lines.dedup();
        for line in lines {
            crate::theme::hint(ui, &line);
        }
    }

    /// The fonts the exports use for a note without its own (CFG-080, ADR-0040 §1): three fields
    /// with the families the scan found, what each value comes to, and the button that looks the
    /// fonts up again (CFG-081).
    fn export_fonts_ui(&mut self, ui: &mut Ui) -> bool {
        use crate::fonts::resolve::Role;
        crate::theme::section(ui, "Fonts of the exports");
        // the first need of the fonts by Settings starts the scan (JOB-040)
        self.font_scan.request();
        let catalogue = self.font_scan.catalogue();
        let list = self.font_scan.families();
        let root = self.vault.as_ref().map(|v| v.root.clone()).unwrap_or_default();
        let mut changed = false;
        anchor(ui, "vault.fonts", |ui| {
            egui::Grid::new("vault-font-fields").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                let s = &mut self.vdata.settings;
                for (role, id, label, value, hint) in
                    [(Role::Text, "text", "Text", &mut s.print_font, "Ubuntu Light"), (Role::Sans, "headings", "Headings", &mut s.print_font_sans, "the text font"), (Role::Mono, "code", "Code", &mut s.print_font_mono, "Hack")]
                {
                    ui.label(label);
                    ui.vertical(|ui| {
                        changed |= crate::fonts::field::font_field(ui, id, value, hint, &list, &mut |_, r| r);
                        if let Some(c) = crate::fonts::field::check(role, value, &root, &catalogue) {
                            if c.problem {
                                crate::theme::problem(ui, c.text);
                            } else {
                                crate::theme::hint(ui, c.text);
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        });
        crate::theme::hint(ui, "The font of a PDF or LaTeX export for a note that names none (print-font, print-font-sans, print-font-mono): a family name, a font file of the vault (fonts/…), or for the text sans, serif and mono. The headings follow the text.");
        ui.horizontal(|ui| {
            let running = self.font_scan.running();
            if ui.add_enabled(!running, egui::Button::new("Look up fonts again")).on_hover_text("For a font installed while Shale runs; the fonts of the vault's fonts/ folder are read again by themselves").clicked() {
                self.font_scan.rescan();
            }
            if !crate::busy::ui::status(ui, &self.busy, &crate::fonts::scan::FONT_SCAN) && !catalogue.system_ready {
                crate::theme::hint(ui, "Looking up fonts...");
            }
        });
        changed
    }

    /// Whether the vault is watched by the system or polled, with the reason, and the hint when a
    /// limit of the system stopped the watcher (NET-022).
    fn watching_ui(&self, ui: &mut Ui) {
        crate::theme::section(ui, "Changes made outside Shale");
        let state = self.vault_watch_state();
        anchor(ui, "vault.watching", |ui| {
            ui.label(Self::watching_text(&state));
        });
        if let crate::app::WatchState::Polled { reason, hint } = &state {
            crate::theme::hint(ui, format!("Why: {reason}."));
            if let Some(hint) = hint {
                crate::theme::problem(ui, hint.clone());
            }
        }
    }

    /// The one line of the state of the watching (NET-022).
    pub(crate) fn watching_text(state: &crate::app::WatchState) -> &'static str {
        use crate::app::WatchState::*;
        match state {
            Checking => "Checking whether the vault can be watched…",
            Watched => "The system tells Shale at once when a file of the vault changes; the folder is also checked every 30 seconds.",
            Polled { .. } => "The vault is checked for changes every 3 seconds (it is not watched by the system).",
        }
    }

    /// The trash of the vault: whether and when it is emptied (CFG-092, VAULT-058). True when the setting changed.
    fn trash_setting_ui(&mut self, ui: &mut Ui) -> bool {
        crate::theme::section(ui, "Trash");
        let mut changed = false;
        anchor(ui, "vault.trash", |ui| {
            ui.horizontal(|ui| {
                let mut on = self.vdata.settings.trash_empty_days > 0;
                let r = crate::clickable::pointer(ui.checkbox(&mut on, "Empty the trash after"));
                if r.on_hover_text("On: the date folders of the vault's .trash that are this many days old or older are removed for good, once a day and when the vault opens. Off: nothing in the trash is removed by Shale.").changed() {
                    self.vdata.settings.trash_empty_days = if on { crate::trash::DEFAULT_KEEP_DAYS } else { 0 };
                    changed = true;
                }
                if on {
                    let mut days = self.vdata.settings.trash_empty_days;
                    if ui.add(egui::DragValue::new(&mut days).range(1..=3650).suffix(" days")).changed() {
                        self.vdata.settings.trash_empty_days = days;
                        changed = true;
                    }
                }
            });
        });
        crate::theme::hint(
            ui,
            "What you delete goes to .trash/<date>/ in the vault. Click the Trash icon of the sidebar, or right-click the empty space of the file list and choose Trash…, to see it, put things back and empty it. Days older than this setting are emptied for good (30 days by default).",
        );
        changed
    }

    /// "Check names for Windows and macOS…" and its list (VAULT-028).
    fn names_check_ui(&mut self, ui: &mut Ui) {
        crate::theme::section(ui, "Names on other systems");
        if self.vault_check.poll() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        let running = self.vault_check.running();
        anchor(ui, "vault.names", |ui| {
            ui.horizontal(|ui| {
                let has_vault = self.vault.is_some();
                let button = ui.add_enabled_ui(has_vault, |ui| crate::busy::ui::button(ui, &self.busy, &[&crate::vault_check::VAULT_CHECK], egui::Button::new("Check names for Windows and macOS…"))).inner;
                if button.on_hover_text("Lists the files and folders whose names would not work on Windows or macOS").clicked() {
                    self.start_vault_check();
                }
                crate::busy::ui::status(ui, &self.busy, &crate::vault_check::VAULT_CHECK);
            });
        });
        if let Some(r) = self.vault_check.report.clone() {
            crate::theme::hint(ui, r);
        }
        let found = match &self.vault_check.result {
            None => return,
            Some(Err(e)) => {
                crate::theme::problem(ui, e.as_str());
                return;
            }
            Some(Ok(found)) if found.is_empty() => {
                ui.label("All names work on Windows and macOS.");
                return;
            }
            Some(Ok(found)) => found.clone(),
        };
        let fixable: Vec<usize> = (0..found.len()).filter(|i| found[*i].proposed.is_some()).collect();
        ui.label(format!("{} {} would not work on Windows or macOS:", found.len(), if found.len() == 1 { "name" } else { "names" }));
        if self.vault_check.confirm_all {
            ui.horizontal(|ui| {
                ui.label(format!("Rename {} {}? Links to them are updated.", fixable.len(), if fixable.len() == 1 { "file or folder" } else { "files and folders" }));
                if ui.button("Rename all").clicked() {
                    self.rename_findings(&fixable);
                }
                if ui.button("Cancel").clicked() {
                    self.vault_check.confirm_all = false;
                }
            });
        } else if ui.add_enabled(!fixable.is_empty() && !running, egui::Button::new("Rename all…")).clicked() {
            self.vault_check.confirm_all = true;
        }
        let mut one = None;
        egui::ScrollArea::vertical().id_salt("names-check").max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
            for (i, f) in found.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(f.proposed.is_some() && !running, egui::Button::new("Rename").small()).clicked() {
                        one = Some(i);
                    }
                    ui.label(crate::vault::rel_to_string(&f.rel) + if f.is_dir { "/" } else { "" });
                    crate::theme::hint(ui, f.reasons.join("; "));
                    match &f.proposed {
                        Some(p) => ui.label(format!("→ {p}")),
                        None => crate::theme::hint(ui, "no name fits: shorten the folders above it"),
                    };
                });
            }
        });
        if let Some(i) = one {
            self.rename_findings(&[i]);
        }
    }

    /// The links to media outside the vault, from the same check (MEDIA-022): the libraries that
    /// cannot be used on this device and, by note, the links that need a look.
    fn outside_check_ui(&mut self, ui: &mut Ui) {
        use crate::vault_check::FolderState;
        let Some(check) = self.vault_check.outside.clone() else { return };
        crate::theme::section(ui, "Media outside the vault");
        if check.links == 0 {
            ui.label("No note links a picture, PDF, sound or video from outside the vault.");
            return;
        }
        let looks = check.problems();
        ui.label(format!(
            "{} {} to media outside the vault; the files are not synced. {}",
            check.links,
            if check.links == 1 { "link" } else { "links" },
            if looks == 0 { "All of them work on this device.".to_string() } else { format!("{looks} need a look:") }
        ));
        for lib in &check.libraries {
            let what = match &lib.state {
                FolderState::NotSetUp => "is not set up on this device (Settings → Import)".to_string(),
                FolderState::NotThere(folder) => format!("has its folder {} set, but it is not there", folder.display()),
            };
            crate::theme::problem(ui, format!("Library “{}” {what}: {} {}", lib.name, lib.links, if lib.links == 1 { "link" } else { "links" }));
        }
        egui::ScrollArea::vertical().id_salt("outside-check").max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
            for note in &check.notes {
                ui.label(egui::RichText::new(crate::vault::rel_to_string(&note.note)).strong());
                for e in &note.entries {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(12.0);
                        ui.label(&e.target);
                        crate::theme::hint(ui, e.problem.text());
                    });
                }
            }
        });
    }
}
