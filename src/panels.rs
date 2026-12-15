//! Sidebars (files, search, tags, linked notes, outline, local graph), the vault-wide
//! to-do list and the dialogs.

use crate::app::{graph_event, muted, Action, LeftPanel, Modal, RightPanel, ShaleApp, View};
use crate::keys::{Action as KeyAction, Scope};
use crate::layout::{icon_button, paint_icon, Icon};
use crate::markdown;
use crate::theme;
use crate::tree_rows::{self, Row, TreeRows};
use crate::vault::{rel_to_string, FileKind};
use eframe::egui::{self, CornerRadius, FontId, Key, Modifiers, Pos2, Rect, Sense, Ui, Vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

impl ShaleApp {
    pub fn left_sidebar(&mut self, ui: &mut Ui) {
        match self.left_view() {
            Some(LeftPanel::Files) => self.file_explorer(ui),
            Some(LeftPanel::Search) => self.search_panel(ui),
            Some(LeftPanel::Tags) => self.tags_panel(ui),
            None => {
                ui.label(muted("No view is here. Drag Files, Search or Tags from the right sidebar to the ribbon, or right-click its icon and choose Move or Copy."));
            }
        }
    }

    /// The view the left sidebar shows: the chosen one, or the first of Files, Search and Tags
    /// that is in the ribbon when the chosen one has moved to the right (LAY-025). None: none is.
    pub(crate) fn left_view(&self) -> Option<LeftPanel> {
        let in_ribbon = |p: LeftPanel| self.side.layout.on_left(p.item());
        [self.side.left, LeftPanel::Files, LeftPanel::Search, LeftPanel::Tags].into_iter().find(|p| in_ribbon(*p))
    }

    /// The body of a view of the right sidebar that is a view of the left one (LAY-020) or the
    /// companion of a main view (LAY-028). A copy of Files, Search or Tags draws the same state
    /// as the one on the other side (LAY-024); Mail has a state of its own (LAY-031).
    pub(crate) fn movable_view_body(&mut self, ui: &mut Ui, item: crate::sidebar::Item) {
        match item {
            crate::sidebar::Item::Files => self.file_explorer(ui),
            crate::sidebar::Item::Search => self.search_panel(ui),
            crate::sidebar::Item::Tags => self.tags_panel(ui),
            crate::sidebar::Item::Source(s) => {
                use crate::sidebar_sources::Pane;
                match s.descriptor().pane {
                    // a click on a message opens it in the Mail tab (LAY-030)
                    Pane::Mail => {
                        if let Some(m) = self.side.panes.mail.show(ui, &self.mail, &self.cfg) {
                            self.actions.push(Action::open_mail(m));
                        }
                    }
                    // a click on an event shows it in the Calendar tab (LAY-033)
                    Pane::Calendar => {
                        let monday = self.cfg.calendar.week_starts_monday;
                        // a drop on the pane that is not on a day moves nothing and imports nothing: the pane is the calendar's (CAL-041)
                        self.drag.add_calendar_area(ui.available_rect_before_wrap());
                        let font = self.fonts.area(crate::fonts::Area::Calendar);
                        let out = crate::fonts::with_area(ui, &font, |ui| self.side.panes.calendar.show(ui, &self.calendar, monday));
                        if let Some(o) = out.clicked {
                            self.actions.push(Action::open_calendar_event(o));
                        }
                        // a move by dragging, or Ctrl+Z, as in the calendar views (CAL-041)
                        if let Some(a) = out.action {
                            self.calendar_action(a);
                        }
                        // the button under a calendar whose add-on is off or not installed (EXT-187)
                        if let Some(addon) = out.open_addon {
                            self.open_addon_page(&addon, None);
                        }
                    }
                    // a click on a post opens its conversation in the Feeds tab (LAY-034)
                    Pane::Feeds => {
                        let font = self.fonts.area(crate::fonts::Area::Social);
                        let clicked = crate::fonts::with_area(ui, &font, |ui| self.side.panes.social.show(ui, &mut self.social, &self.cfg.social_accounts));
                        if let Some((feed, post)) = clicked {
                            self.actions.push(Action::open_feed_post(feed, post));
                        }
                    }
                    // a click on a repository's entry opens its list in a forge tab (FRG-132)
                    Pane::Forge => {
                        let out = self.side.panes.forge.show(ui, &mut self.forge);
                        if let Some(p) = out.pick {
                            self.forge_ask(crate::forge::view::Ask::Open { r: p.r, new_tab: p.new_tab });
                        }
                        if let Some(addon) = out.open_addon {
                            self.open_addon_page(&addon, None);
                        }
                    }
                    // a click on a room opens it in a chat tab (CHAT-109)
                    Pane::Chat => {
                        if let Some(p) = self.side.panes.chat.show(ui, &mut self.chat, &self.cfg.chat_accounts, self.cfg.chat_archive_attachments) {
                            self.actions.push(Action::open_chat(p.chat, p.new_tab));
                        }
                        // the right-click menu of a room (CHAT-461)
                        for a in std::mem::take(&mut self.side.panes.chat.asks) {
                            self.chat_ask(a);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn file_explorer(&mut self, ui: &mut Ui) {
        self.tree_keys(ui);
        // dropping anywhere on the file list (outside a folder) moves to the top of the vault
        let panel = ui.available_rect_before_wrap();
        self.drag.tree_targets.push((panel, PathBuf::new(), false));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let folder = self.current_folder();
            if icon_button(ui, Icon::NewNote, 26.0, false, "New note").clicked() {
                self.actions.push(Action::NewNote { folder: folder.clone() });
            }
            if icon_button(ui, Icon::NewFolder, 26.0, false, "New folder").clicked() {
                self.actions.push(Action::NewFolder(folder.clone()));
            }
            if icon_button(ui, Icon::Drawing, 26.0, false, "New drawing").clicked() {
                self.actions.push(Action::NewDrawing { folder: folder.clone(), embed_into: None });
            }
            if icon_button(ui, Icon::Collapse, 26.0, false, "Collapse all folders").clicked() {
                self.tree.expanded.clear();
            }
            let sort_resp = icon_button(ui, Icon::Sort, 26.0, false, &format!("Sort: {}", self.cfg.file_sort.label()));
            egui::Popup::menu(&sort_resp).show(|ui| {
                ui.set_min_width(200.0);
                for m in crate::config::FileSort::ALL {
                    if crate::clickable::pointer(ui.radio(self.cfg.file_sort == m, m.label())).clicked() {
                        self.cfg.file_sort = m;
                        self.save_config();
                        ui.close();
                    }
                }
            });
        });
        ui.add_space(4.0);
        // how fresh the push states are, and the ghost rows that are not drawn (XWIKI-098, XWIKI-099)
        for line in [self.tree.marks.as_of(), self.tree.marks.more_line(), self.tree.marks.unused_line()].into_iter().flatten() {
            ui.label(muted(line).size(11.5));
        }
        egui::ScrollArea::vertical().max_height(ui.available_height()).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            // dragging near the top or bottom edge scrolls the list
            if egui::DragAndDrop::has_payload_of_type::<TreeDrag>(ui.ctx()) {
                if let Some(p) = ui.ctx().input(|i| i.pointer.latest_pos()) {
                    let clip = ui.clip_rect();
                    if clip.x_range().contains(p.x) {
                        let dy = if p.y < clip.top() + 28.0 {
                            8.0
                        } else if p.y > clip.bottom() - 28.0 {
                            -8.0
                        } else {
                            0.0
                        };
                        if dy != 0.0 {
                            ui.scroll_with_delta(Vec2::new(0.0, dy));
                            ui.ctx().request_repaint();
                        }
                    }
                }
            }
            self.tree(ui);
            // right-click on empty space
            let rest = ui.allocate_response(Vec2::new(ui.available_width(), (ui.available_height()).max(40.0)), Sense::click());
            rest.widget_info(|| egui::WidgetInfo::labeled(egui::Role::GenericContainer, true, EMPTY_LIST_SPACE));
            rest.context_menu(|ui| {
                if ui.button("New note").clicked() {
                    self.actions.push(Action::NewNote { folder: PathBuf::new() });
                    ui.close();
                }
                if ui.button("New folder").clicked() {
                    self.actions.push(Action::NewFolder(PathBuf::new()));
                    ui.close();
                }
                if ui.button("New drawing").clicked() {
                    self.actions.push(Action::NewDrawing { folder: PathBuf::new(), embed_into: None });
                    ui.close();
                }
                // the vault's templates, the LaTeX starters and the add-ons' (TPL-010, TPL-011)
                let templates = self.template_list(ui.ctx());
                if let Some(pick) = ui.menu_button("New note from template", |ui| crate::templates::new_note_menu(ui, &templates, &self.cfg.dismissed_hints, &self.addon_links(shale_source_protocol::Place::DialogNewNote))).inner.flatten() {
                    self.actions.push(crate::app::templates::pick_action(pick, &PathBuf::new()));
                    ui.close();
                }
                ui.separator();
                if ui.button("Export to PDF…").clicked() {
                    self.actions.push(Action::ExportFolder(PathBuf::new()));
                    ui.close();
                }
                if ui.button("Open in file browser").clicked() {
                    self.actions.push(Action::RevealInFileBrowser(PathBuf::new()));
                    ui.close();
                }
                if ui.add_enabled(self.can_restore_trashed(), egui::Button::new("Restore last deleted")).clicked() {
                    self.actions.push(Action::RestoreTrashed);
                    ui.close();
                }
                if ui.button("Trash…").on_hover_text("What is in the trash of this vault, to put back").clicked() {
                    self.actions.push(Action::OpenTrash);
                    ui.close();
                }
            });
        });
    }

    /// The rows the file list shows right now, top to bottom (PERF-011): made again only when the
    /// vault, the sort setting or the open folders changed.
    pub(crate) fn tree_rows(&mut self) -> Arc<Vec<Row>> {
        match &self.vault {
            Some(v) => self.tree.rows.get(v, self.cfg.file_sort, &self.tree.expanded, &self.tree.marks),
            None => Arc::default(),
        }
    }

    /// The rows the file list shows right now, top to bottom: (path, is a folder).
    pub(crate) fn visible_tree_rows(&self) -> Vec<(PathBuf, bool)> {
        let Some(v) = &self.vault else { return vec![] };
        tree_rows::build(v, self.cfg.file_sort, &self.tree.expanded).into_iter().map(|r| (r.rel.clone(), r.is_folder())).collect()
    }

    /// Keys while the file list has the keyboard: j / k files, Shift+J / Shift+K folders, l into the folder and h out of it
    /// (KEY-078), Space opens or closes a folder, Enter opens, Esc back to the editor.
    fn tree_keys(&mut self, ui: &Ui) {
        let Some(sel) = self.tree.sel.clone() else { return };
        if ui.ctx().memory(|m| m.focused().is_some()) {
            // something else took the keyboard (a click into the editor, a dialog)
            self.tree.sel = None;
            return;
        }
        let rows = self.tree_rows();
        let Some(cur) = rows.iter().position(|r| r.rel == sel).or(if rows.is_empty() { None } else { Some(0) }) else {
            self.tree.sel = None;
            return;
        };
        let (action, enter, esc) = ui.input_mut(|i| (self.keymap.poll(i, Scope::FileList), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        let is = |k: KeyAction| action == Some(k);
        let (next, prev, next_dir, prev_dir, space) = (is(KeyAction::TreeNextFile), is(KeyAction::TreePrevFile), is(KeyAction::TreeNextFolder), is(KeyAction::TreePrevFolder), is(KeyAction::TreeToggleFolder));
        // the next row of the wanted kind in that direction (stays put at the ends)
        let step = |down: bool, dirs: bool| -> usize {
            let pick = |i: &usize| rows[*i].is_folder() == dirs;
            let found = if down { (cur + 1..rows.len()).find(pick) } else { (0..cur).rev().find(pick) };
            found.unwrap_or(cur)
        };
        // l: open the folder, or step into it when it is open; h: close the open folder, or go to the parent (KEY-078)
        let (into, out) = (is(KeyAction::TreeIntoFolder), is(KeyAction::TreeOutOfFolder));
        let open_folder = rows[cur].is_folder() && self.tree.expanded.contains(&rows[cur].rel);
        let parent = rows.iter().position(|r| r.is_folder() && rows[cur].rel.parent() == Some(r.rel.as_path()));
        let first_child = (cur + 1 < rows.len() && rows[cur + 1].rel.parent() == Some(rows[cur].rel.as_path())).then_some(cur + 1);
        let new = if into && open_folder {
            first_child.unwrap_or(cur)
        } else if out && !open_folder {
            parent.unwrap_or(cur)
        } else if next_dir {
            step(true, true)
        } else if prev_dir {
            step(false, true)
        } else if next {
            step(true, false)
        } else if prev {
            step(false, false)
        } else {
            cur
        };
        // a symbolic link and a ghost row (XWIKI-099) are never opened
        let (path, is_dir, is_link) = (rows[new].rel.clone(), rows[new].is_folder(), rows[new].link.is_some() || rows[new].ghost.is_some());
        self.tree.scroll |= new != cur;
        self.tree.sel = Some(path.clone());
        if (space || enter) && is_dir {
            if !self.tree.expanded.remove(&path) {
                self.tree.expanded.insert(path);
            }
        } else if into && is_dir && !open_folder {
            self.tree.expanded.insert(path);
        } else if out && open_folder {
            self.tree.expanded.remove(&path);
        } else if enter && !is_link {
            // a symbolic link is never opened (VAULT-008)
            self.actions.push(Action::Open { rel: path, new_tab: false });
            self.focus_editor();
        } else if is(KeyAction::TreeInsertLink) {
            // the link of the selected file goes into the open note (EDIT-217)
            self.actions.push(Action::InsertLink(path));
        } else if esc {
            self.focus_editor();
        }
    }

    /// Outline the row selected by the keyboard (and scroll to it once after it changed).
    fn mark_tree_sel(&mut self, ui: &Ui, rel: &Path, resp: &egui::Response) {
        if self.tree.sel.as_deref() == Some(rel) {
            ui.painter().rect_stroke(resp.rect, CornerRadius::same(4), egui::Stroke::new(1.5, theme::palette().accent), egui::StrokeKind::Inside);
            if std::mem::take(&mut self.tree.scroll) {
                resp.scroll_to_me(Some(egui::Align::Center));
            }
        }
    }

    /// The file list: only the rows in view (and a margin) are drawn, the others are one empty
    /// space each side, as all rows are as high as one another (PERF-011).
    fn tree(&mut self, ui: &mut Ui) {
        let rows = self.tree_rows();
        let current = self.current_path();
        let pitch = TREE_ROW_H + ui.spacing().item_spacing.y;
        let top = ui.cursor().min.y;
        let clip = ui.clip_rect();
        let rows_at = |y: f32| ((y - top) / pitch).max(0.0);
        let first = (rows_at(clip.min.y - TREE_MARGIN).floor() as usize).min(rows.len());
        let end = (rows_at(clip.max.y + TREE_MARGIN).ceil() as usize).min(rows.len()).max(first);
        if self.tree.scroll {
            // the selected row is out of the drawn rows: scroll to where it would be; it is
            // drawn (and outlined) in the frame after
            let at = self.tree.sel.as_ref().and_then(|s| rows.iter().position(|r| r.rel == *s));
            if let Some(i) = at.filter(|i| !(first..end).contains(i)) {
                let y = top + i as f32 * pitch;
                ui.scroll_to_rect(Rect::from_min_size(Pos2::new(clip.min.x, y), Vec2::new(clip.width(), TREE_ROW_H)), Some(egui::Align::Center));
                ui.ctx().request_repaint();
            }
        }
        if first > 0 {
            ui.add_space(first as f32 * pitch);
        }
        for row in &rows[first..end] {
            if row.is_folder() {
                self.tree_folder(ui, row);
            } else if row.ghost.is_some() {
                self.tree_ghost(ui, row);
            } else if let Some(link) = &row.link {
                self.tree_link(ui, row, link);
            } else {
                self.tree_file(ui, row, current.as_deref() == Some(row.rel.as_path()));
            }
        }
        if end < rows.len() {
            ui.add_space((rows.len() - end) as f32 * pitch);
        }
    }

    fn tree_folder(&mut self, ui: &mut Ui, row: &Row) {
        {
            let f = row.rel.clone();
            let open = self.tree.expanded.contains(&f);
            let mark = self.tree.marks.folders.get(&f).copied();
            let resp = tree_row(ui, row.depth, &row.name, Lead::Folder(open), false, theme::palette().text, Tag { mark, ..Tag::default() });
            let resp = match self.tree.marks.folder_hint(&f) {
                Some(hint) => resp.on_hover_text(hint),
                None => resp,
            };
            self.mark_tree_sel(ui, &f, &resp);
            self.drag.add_drop_zone(resp.rect.intersect(ui.clip_rect()), f.clone(), None);
            self.drag.tree_targets.push((resp.rect.intersect(ui.clip_rect()), f.clone(), !open));
            if resp.drag_started() {
                egui::DragAndDrop::set_payload(ui.ctx(), TreeDrag(f.clone()));
            }
            if resp.clicked() {
                if open {
                    self.tree.expanded.remove(&f);
                } else {
                    self.tree.expanded.insert(f.clone());
                }
            }
            resp.context_menu(|ui| {
                if ui.button("New note here").clicked() {
                    self.actions.push(Action::NewNote { folder: f.clone() });
                    ui.close();
                }
                if ui.button("New drawing here").clicked() {
                    self.actions.push(Action::NewDrawing { folder: f.clone(), embed_into: None });
                    ui.close();
                }
                let templates = self.template_list(ui.ctx());
                if let Some(pick) = ui.menu_button("New note from template", |ui| crate::templates::new_note_menu(ui, &templates, &self.cfg.dismissed_hints, &self.addon_links(shale_source_protocol::Place::DialogNewNote))).inner.flatten() {
                    self.actions.push(crate::app::templates::pick_action(pick, &f));
                    ui.close();
                }
                if ui.button("New folder here").clicked() {
                    self.actions.push(Action::NewFolder(f.clone()));
                    ui.close();
                }
                ui.separator();
                if ui.button("Export to PDF…").clicked() {
                    self.actions.push(Action::ExportFolder(f.clone()));
                    ui.close();
                }
                if ui.button("Open in file browser").clicked() {
                    self.actions.push(Action::RevealInFileBrowser(f.clone()));
                    ui.close();
                }
                if ui.button("Rename…").clicked() {
                    self.actions.push(Action::Rename(f.clone()));
                    ui.close();
                }
                if ui.button("Move to trash").clicked() {
                    self.actions.push(Action::Trash(f.clone()));
                    ui.close();
                }
            });
        }
    }

    /// A symbolic link (VAULT-008): the row says "not followed" and where the link points. It is not
    /// opened, dragged or dropped on, and has no menu that changes anything: Shale never goes
    /// through a link.
    fn tree_link(&mut self, ui: &mut Ui, row: &Row, link: &crate::tree_rows::LinkRow) {
        let resp = tree_row(ui, row.depth, &row.name, Lead::Link, false, theme::palette().muted, Tag { badge: &row.badge, mark: None });
        self.mark_tree_sel(ui, &row.rel, &resp);
        let note = link.note();
        let resp = resp.on_hover_text(note.clone());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}. {note}", row.name)));
        resp.context_menu(|ui| {
            ui.label(note.clone());
            if let Some(t) = &link.target {
                if ui.button("Copy target").clicked() {
                    ui.ctx().copy_text(t.display().to_string());
                    ui.close();
                }
            }
        });
    }

    /// A ghost row (XWIKI-099): the note is gone and its page is still at the other end of a push. It is only drawn: no file is behind it, it
    /// has no menu and no drop target, and a click does nothing.
    fn tree_ghost(&mut self, ui: &mut Ui, row: &Row) {
        let text = row.ghost.clone().unwrap_or_default();
        let resp = tree_row(ui, row.depth, &row.name, Lead::File, false, theme::palette().text, Tag { mark: Some(crate::push_status::Mark::Gone), ..Tag::default() });
        self.mark_tree_sel(ui, &row.rel, &resp);
        let _hover = resp.on_hover_text(self.tree.marks.ghost_hint(&text));
    }

    fn tree_file(&mut self, ui: &mut Ui, row: &Row, active: bool) {
        {
            let (rel, kind) = (row.rel.clone(), row.kind.unwrap_or(FileKind::Other));
            let color = if kind == FileKind::Other { theme::palette().muted } else { theme::palette().text };
            let note = self.tree.marks.notes.get(&rel).cloned();
            let resp = tree_row(ui, row.depth, &row.name, Lead::File, active, color, Tag { badge: &row.badge, mark: note.as_ref().map(|n| n.mark) });
            let resp = match self.tree.marks.note_hint(&rel) {
                Some(hint) => resp.on_hover_text(hint),
                None => resp,
            };
            self.mark_tree_sel(ui, &rel, &resp);
            // dropping on a file puts the dragged thing next to it
            self.drag.tree_targets.push((resp.rect.intersect(ui.clip_rect()), rel.parent().map(|p| p.to_path_buf()).unwrap_or_default(), false));
            if resp.drag_started() {
                egui::DragAndDrop::set_payload(ui.ctx(), TreeDrag(rel.clone()));
            }
            self.drag.add_drop_zone(resp.rect.intersect(ui.clip_rect()), rel.parent().map(|p| p.to_path_buf()).unwrap_or_default(), (kind == FileKind::Note).then(|| rel.clone()));
            if resp.clicked() {
                let new_tab = ui.input(|i| i.modifiers.command);
                self.actions.push(Action::Open { rel: rel.clone(), new_tab });
            }
            if resp.middle_clicked() {
                self.actions.push(Action::Open { rel: rel.clone(), new_tab: true });
            }
            resp.context_menu(|ui| {
                if ui.button("Open in new tab").clicked() {
                    self.actions.push(Action::Open { rel: rel.clone(), new_tab: true });
                    ui.close();
                }
                if kind.is_note_or_drawing() && ui.button("Export to PDF…").clicked() {
                    self.actions.push(Action::Export(rel.clone()));
                    ui.close();
                }
                if kind == FileKind::Note && ui.button("Export to Word…").clicked() {
                    self.actions.push(Action::ExportDocx(rel.clone()));
                    ui.close();
                }
                if ui.button("Rename…").clicked() {
                    self.actions.push(Action::Rename(rel.clone()));
                    ui.close();
                }
                if ui.button("Copy link").clicked() {
                    let link = self.vault.as_ref().and_then(|v| v.file(&rel).map(|f| format!("[[{}]]", f.link_name))).unwrap_or_default();
                    ui.ctx().copy_text(link);
                    ui.close();
                }
                // the person's copy of a shipped template (TPL-023)
                if let Some(id) = self.template_copy_key(&rel) {
                    if ui.button("Restore original template").on_hover_text("Your copy goes to the trash and the original is offered again").clicked() {
                        self.actions.push(Action::RestoreTemplate { id });
                        ui.close();
                    }
                }
                self.file_list_menu(ui, &rel);
                if ui.button("Open in file browser").clicked() {
                    self.actions.push(Action::RevealInFileBrowser(rel.clone()));
                    ui.close();
                }
                // only with a Paperless server in this vault, and for a type it takes (DMS-030, DMS-048)
                if self.vdata.settings.paperless.is_configured() && crate::dms::upload_ui::offered(&rel) {
                    ui.separator();
                    if ui.button("Upload to Paperless").on_hover_text("Sends this file to your Paperless server with its name as the title; the file stays here").clicked() {
                        self.actions.push(Action::PaperlessUpload { rel: rel.clone(), details: false, local: None });
                        ui.close();
                    }
                    if ui.button("Upload to Paperless with details…").on_hover_text("Choose the title, date, correspondent, type, tags and owner first").clicked() {
                        self.actions.push(Action::PaperlessUpload { rel: rel.clone(), details: true, local: None });
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Move to trash").clicked() {
                    self.actions.push(Action::Trash(rel.clone()));
                    ui.close();
                }
            });
        }
    }

    fn tags_panel(&mut self, ui: &mut Ui) {
        ui.label(egui::RichText::new("Tags").size(13.0).color(theme::palette().muted));
        ui.add_space(4.0);
        let Some(v) = &self.vault else { return };
        let tags = v.all_tags();
        if tags.is_empty() {
            ui.label(muted("No #tags in this vault yet."));
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (tag, n) in tags {
                ui.horizontal(|ui| {
                    if crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(format!("#{tag}")).color(theme::palette().tag))).on_hover_text("Search for this tag").clicked() {
                        self.search.query = format!("#{tag}");
                        self.side.left = LeftPanel::Search;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(muted(n.to_string()).size(12.0));
                    });
                });
            }
        });
    }

    /// The panel of one view of the right sidebar (LAY-003).
    pub fn right_panel_body(&mut self, ui: &mut Ui, panel: RightPanel) {
        // the panel of a source is drawn by its registry entry (EXT-047)
        if let RightPanel::Source(source) = panel {
            (source.descriptor().body)(self, ui, source.key());
            return;
        }
        if panel == RightPanel::History {
            self.history_panel_body(ui);
            return;
        }
        if panel == RightPanel::Thread {
            self.thread_panel_body(ui);
            return;
        }
        if panel == RightPanel::FocusTimer {
            self.focus_panel_body(ui);
            return;
        }
        let Some(rel) = self.panel_path() else {
            ui.label(muted("Open a note to see its links."));
            return;
        };
        // the note of a ticket that a view shows is read, never changed from here (EXT-126)
        let writable = self.current_path().as_deref() == Some(rel.as_path());
        match panel {
            RightPanel::Backlinks => self.backlinks_panel(ui, &rel),
            RightPanel::Outgoing => self.outgoing_panel(ui, &rel, writable),
            RightPanel::Outline => self.outline_panel(ui, &rel, writable),
            RightPanel::Source(_) | RightPanel::History | RightPanel::Thread | RightPanel::FocusTimer => {}
            RightPanel::LocalGraph => self.local_graph_panel(ui, &rel),
        }
    }

    /// The linked and the unlinked mentions of the note `rel` (the open note, or the one a view shows, EXT-126).
    fn backlinks_panel(&mut self, ui: &mut Ui, rel: &Path) {
        let Some(v) = &self.vault else { return };
        let name = v.file(rel).map(|f| f.display_name()).unwrap_or_default();
        let bl = self.vault_cache.backlinks(v, rel);
        let um = self.vault_cache.unlinked(v, rel);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            section_header(ui, &format!("Linked mentions  {}", bl.len()));
            if bl.is_empty() {
                ui.label(muted(format!("No notes link to “{name}” yet.")).size(12.5));
            }
            for (src, lines) in bl.iter() {
                self.mention_block(ui, src, lines);
            }
            ui.add_space(10.0);
            section_header(ui, &format!("Unlinked mentions  {}", um.len()));
            for (src, lines) in um.iter() {
                self.mention_block(ui, src, lines);
            }
        });
    }

    /// The links of the note `rel`; `writable`: it is the open note, so a link can be fixed in it (EXT-126).
    fn outgoing_panel(&mut self, ui: &mut Ui, rel: &Path, writable: bool) {
        let Some(v) = &self.vault else { return };
        // what settled, made once per update of the panels, not at every key (PERF-062)
        let out = self.vault_cache.outgoing(v, rel, self.side.settle.epoch());
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            section_header(ui, &format!("Links  {}", out.linked.len()));
            for (display, r) in &out.linked {
                let resp = crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(display).color(theme::palette().link)));
                if resp.clicked() {
                    self.actions.push(Action::Open { rel: r.clone(), new_tab: false });
                }
            }
            if !out.outside.is_empty() {
                // media outside the vault: no notes, nothing to create (MEDIA-016)
                ui.add_space(10.0);
                section_header(ui, &format!("Outside the vault  {}", out.outside.len()));
                for (display, target) in &out.outside {
                    let resp = crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(display).color(theme::palette().link))).on_hover_text("Click to open it with your system's program");
                    if resp.clicked() {
                        self.actions.push(Action::OpenLink { target: target.clone(), heading: None, at: None, from: Some(rel.to_path_buf()), new_tab: false });
                    }
                }
            }
            ui.add_space(10.0);
            section_header(ui, &format!("Not created yet  {}", out.missing.len()));
            for m in &out.missing {
                // a path link whose name exists in other places: offer them (LINK-012)
                ui.horizontal_wrapped(|ui| {
                    let resp = crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(&m.display).color(theme::palette().link_missing))).on_hover_text("Click to create this note");
                    if resp.clicked() {
                        self.actions.push(Action::OpenLink { target: m.target.clone(), heading: None, at: None, from: Some(rel.to_path_buf()), new_tab: false });
                    }
                    if writable && !m.candidates.is_empty() {
                        ui.menu_button(egui::RichText::new("Fix link").small(), |ui| {
                            ui.label(muted("Point the link at:").size(12.0));
                            for c in &m.candidates {
                                if ui.button(markdown::strip_md_ext(&rel_to_string(c))).clicked() {
                                    // by names, found again in the note as it is: "Nothing to fix" when the link was changed since
                                    self.actions.push(Action::FixLink { note: rel.to_path_buf(), target: m.target.clone(), to: c.clone() });
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .on_hover_text(format!("No file at this path; {} file(s) have this name", m.candidates.len()));
                    }
                });
            }
        });
    }

    /// The outline of the note `rel`; `writable`: it is the open note of the tab, whose `follow` the highlight and a click go by (EXT-126).
    fn outline_panel(&mut self, ui: &mut Ui, rel: &Path, writable: bool) {
        let Some(v) = &self.vault else { return };
        // what the outline reads of the text is read once for a text, not in every frame (PERF-051)
        // and from the text that settled, not the key just typed (PERF-062); the live text is for the section in view and for a
        // click, which find what they need in it again (PERF-063, PERF-064)
        let live = self.notes.get(rel).map(|d| d.text.as_str()).or_else(|| v.notes.get(rel).map(|n| n.text.as_str())).unwrap_or_default();
        let settled = self.side.settle.text_of(rel).cloned();
        let note_text = settled.as_deref().unwrap_or(live);
        let parsed = crate::outline_follow::parsed(note_text);
        let numbered = markdown::headings_numbered(note_text, self.cfg.numbered_headings);
        // in a book the numbers are the export's (BOOK-025), as in the editor
        let book = self.book_heading_numbers(rel);
        let heads = &parsed.heads;
        // a reference in a heading is a footnote mark when the note defines it (EDIT-050)
        let _defined = markdown::DefinedFootnotes::set(parsed.defined.clone());
        // the section in view is the highlighted entry; a click on an entry holds it until the note is scrolled (LINK-028)
        let now = ui.input(|i| i.time);
        let active = self.tabbar.active;
        // the note of a ticket that a view shows is not the note of the tab: the tab's `follow` is about another note (or none), so
        // nothing is highlighted, no click is recorded and nothing waits for a repaint (EXT-126)
        let foreign = !writable;
        // the line at the top of the view is a line of the live text; the headings are those of the settled one
        let top = self.tabbar.tabs.get(active).and_then(|t| t.follow.top).filter(|_| !foreign).map(|t| self.side.settle.settled_line(live, t));
        let (current, tab_id) = match self.tabbar.tabs.get(active) {
            Some(t) if !foreign => (t.follow.current(heads, |h| (h.0, h.1, h.2.as_str()), top), t.id),
            Some(t) => (None, t.id),
            None => (None, 0),
        };
        if let Some(t) = self.tabbar.tabs.get_mut(active) {
            t.follow.shown = current;
            if let Some(after) = t.follow.settling(now).filter(|_| !foreign) {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(after));
            }
        }
        // (a memo of its own for the pane's note: the one of the tab's note keeps its place when the person goes back to it)
        let memo_id = ui.scope_id().with(("outline-follow", tab_id, foreign));
        let mut memo = ui.data(|d| d.get_temp::<OutlineMemo>(memo_id));
        let jobs_id = memo_id.with("jobs");
        let jobs = crate::outline_follow::Jobs::of(ui.data(|d| d.get_temp::<crate::outline_follow::Jobs>(jobs_id)), &parsed, v, self.side.settle.index_epoch(), rel);
        ui.data_mut(|d| d.insert_temp(jobs_id, jobs.clone()));
        let by_hand = memo.as_ref().is_some_and(|m| now < m.hand_until);
        // keep the highlighted entry in view, once per change, and not while the outline is being scrolled
        let follow = !by_hand && memo.as_ref().is_none_or(|m| m.followed != current);
        let mut followed = false;
        let palette = theme::palette();
        let area = egui::ScrollArea::vertical().auto_shrink([false, false]).animated(false).show(ui, |ui| {
            if heads.is_empty() {
                ui.label(muted("No headings in this note."));
            }
            let min = heads.iter().map(|h| h.1).min().unwrap_or(1);
            for (at, (line, level, title, own)) in heads.iter().enumerate() {
                let (line, level) = (*line, *level);
                let marked = current == Some(line);
                let backdrop = ui.painter().add(egui::Shape::Noop);
                let row = ui.horizontal(|ui| {
                    ui.add_space((level - min) as f32 * 14.0);
                    // the numbers: the book's, else the note's own (BOOK-025)
                    let number = crate::reader::Extras::number_for(numbered, book.as_deref(), line, own.as_ref());
                    if let Some(n) = number {
                        ui.label(muted(n).size(14.0));
                    }
                    // a formula SVG in a heading is drawn as the math of its TeX (EDIT-146): such a title is made in each frame, the
                    // others are kept (PERF-051)
                    let (job, _svgs) = outline_title_job(&jobs, &parsed, at, v, rel);
                    // what a click writes to the note (a formula's menu) is found in the note as it is, not in the one the outline
                    // was made from (PERF-063)
                    let entry = || crate::outline_follow::Entry { line, level, title: title.clone() };
                    let line_now = || crate::outline_follow::refind_bytes(live, &crate::outline_follow::Entry { line: self.side.settle.in_live(live, line), ..entry() });
                    let site = Some(crate::editor::OutlineSite { rel, line: &line_now });
                    let label = crate::editor::outline_label(ui, job, 14.0, site).on_hover_cursor(egui::CursorIcon::PointingHand);
                    label.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, marked, title.as_str()));
                    if label.clicked() {
                        if let Some(t) = self.tabbar.tabs.get_mut(active).filter(|_| !foreign) {
                            t.follow.clicked(entry(), now);
                        }
                        self.actions.push(Action::GotoHeading { rel: rel.to_path_buf(), line, entry: Some(entry()) });
                    }
                });
                if marked {
                    // the theme's selection colour and a bar at the left edge: the colour is not all there is to see
                    let (r, full) = (row.response.rect, ui.max_rect());
                    let band = Rect::from_min_max(Pos2::new(full.min.x, r.min.y - 1.0), Pos2::new(full.max.x, r.max.y + 1.0));
                    let bar = Rect::from_min_size(band.min, Vec2::new(3.0, band.height()));
                    ui.painter().set(backdrop, egui::Shape::Vec(vec![egui::Shape::rect_filled(band, CornerRadius::same(3), palette.selection_bg), egui::Shape::rect_filled(bar, CornerRadius::same(1), palette.accent)]));
                    if follow {
                        ui.scroll_to_rect(band, None);
                        followed = true;
                    }
                }
            }
        });
        // whether the person moved the outline: its scroll changed in a frame where this panel did not scroll it
        let offset = area.state.clamped_offset().y;
        let mut m = memo.take().unwrap_or(OutlineMemo { offset, hand_until: 0.0, followed: None });
        if !followed && (offset - m.offset).abs() > 0.5 {
            m.hand_until = now + crate::outline_follow::HAND;
        }
        m.offset = offset;
        if follow && (followed || current.is_none() || heads.is_empty()) {
            m.followed = current;
        }
        if m.followed != current && m.hand_until > now {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(m.hand_until - now + 0.05));
        }
        ui.data_mut(|d| d.insert_temp(memo_id, m));
    }

    /// The graph around the note `rel`.
    fn local_graph_panel(&mut self, ui: &mut Ui, rel: &Path) {
        let Some(v) = &self.vault else { return };
        ui.horizontal(|ui| {
            ui.label(muted("Depth"));
            let mut d = self.graphs.local.depth as i32;
            if ui.add(egui::Slider::new(&mut d, 1..=3)).changed() {
                self.graphs.local.depth = d as usize;
            }
        });
        if self.graphs.local.focus.as_deref() != Some(rel) {
            self.graphs.local.focus = Some(rel.to_path_buf());
        }
        let (week_monday, epoch, prefixes) = (self.cfg.calendar.week_starts_monday, self.side.settle.index_epoch(), self.cfg.search.prefixes());
        let types = self.settings_note_types(ui.ctx());
        let (view, roster) = self.graphs.split_local();
        let env = crate::graph::Env { epoch, worker: &mut self.search_worker };
        if let Some(c) = view.ui(ui, v, Some(rel), true, crate::graph::Prefs::of(&self.vdata.settings, week_monday, roster, &types, &self.cfg.note_type_colours, prefixes), env) {
            let id = self.graphs.local.id.clone();
            graph_event(&mut self.graphs, &id, &mut self.vdata, self.persist_config, &mut self.actions, c);
        }
    }

    fn mention_block(&mut self, ui: &mut Ui, src: &Path, lines: &[(usize, String)]) {
        let Some(v) = &self.vault else { return };
        let name = v.file(src).map(|f| f.display_name()).unwrap_or_default();
        if crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(&name).color(theme::palette().text_strong))).clicked() {
            self.actions.push(Action::Open { rel: src.to_path_buf(), new_tab: false });
        }
        for (line, text) in lines.iter().take(5) {
            let shown: String = text.chars().take(160).collect();
            let resp = egui::Frame::new().fill(theme::palette().bg_primary).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::symmetric(6, 4)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(egui::RichText::new(shown).size(12.5).color(theme::palette().muted)).wrap());
            });
            if resp.response.interact(Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Go to this line").clicked() {
                self.actions.push(Action::GotoLine { rel: src.to_path_buf(), line: *line });
            }
        }
        ui.add_space(6.0);
    }

    pub fn tasks_view(&mut self, ui: &mut Ui) {
        let Some(v) = &self.vault else { return };
        let (all, open) = self.vault_cache.tasks_with_open(v);
        let done = all.len() - open;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let full = ui.available_width();
            let col = (full - 32.0).clamp(200.0, 860.0);
            let pad = ((full - col) / 2.0).max(16.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(col - 16.0);
                    ui.add_space(14.0);
                    ui.label(egui::RichText::new("Tasks").size(28.0).color(theme::palette().text_strong));
                    ui.label(muted(format!("{open} open · {done} done · from every note in the vault")));
                    ui.add_space(10.0);
                    // progress bar
                    let frac = if all.is_empty() { 0.0 } else { done as f32 / all.len() as f32 };
                    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::same(3), theme::palette().bg_hover);
                    ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(r.width() * frac, r.height())), CornerRadius::same(3), theme::palette().accent);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.tasks.query).hint_text("Filter tasks or #tags…").desired_width(260.0));
                        crate::clickable::pointer(ui.checkbox(&mut self.tasks.show_done, "Show done"));
                        crate::clickable::pointer(ui.checkbox(&mut self.tasks.only_due, "Only with due date"));
                    });
                    ui.add_space(10.0);
                    let q = self.tasks.query.to_lowercase();
                    let mut current_note: Option<&PathBuf> = None;
                    let mut list: Vec<_> = all
                        .iter()
                        .filter(|(_, t)| self.tasks.show_done || t.open())
                        .filter(|(_, t)| !self.tasks.only_due || t.due.is_some())
                        .filter(|(p, t)| q.is_empty() || t.text.to_lowercase().contains(&q) || rel_to_string(p).to_lowercase().contains(&q))
                        .collect();
                    if self.tasks.only_due {
                        list.sort_by(|a, b| a.1.due.cmp(&b.1.due));
                    }
                    // the rows: a heading where the note changes, then its tasks
                    let mut rows: Vec<(&PathBuf, Option<&markdown::Task>)> = Vec::with_capacity(list.len() * 2);
                    for (rel, t) in list {
                        if !self.tasks.only_due && current_note != Some(rel) {
                            current_note = Some(rel);
                            rows.push((rel, None));
                        }
                        rows.push((rel, Some(t)));
                    }
                    let shown = rows.iter().filter(|r| r.1.is_some()).count();
                    let only_due = self.tasks.only_due;
                    let actions = &mut self.actions;
                    self.tasks.rows.show(ui, rows.len(), 24.0, |ui, i| {
                        let (rel, task) = rows[i];
                        let Some(t) = task else {
                            ui.add_space(8.0);
                            let name = v.file(rel).map(|f| f.display_name()).unwrap_or_default();
                            let folder = rel.parent().map(rel_to_string).filter(|s| !s.is_empty());
                            ui.horizontal(|ui| {
                                if crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(&name).size(15.0).color(theme::palette().text_strong))).clicked() {
                                    actions.push(Action::Open { rel: rel.clone(), new_tab: false });
                                }
                                if let Some(f) = folder {
                                    ui.label(muted(f).size(12.0));
                                }
                            });
                            return;
                        };
                        ui.push_id((rel, t.line), |ui| {
                            let row = ui.horizontal(|ui| {
                                ui.add_space(t.indent as f32 * 8.0);
                                // a cancelled task is listed with the done ones (TASK-007)
                                let finished = !t.open();
                                let mut d = finished;
                                let hint = if t.kind == markdown::TaskKind::Cancelled { "Cancelled; click to stamp it done (saved to the note)" } else { "Tick off (saved to the note)" };
                                if crate::clickable::pointer(ui.checkbox(&mut d, "")).on_hover_text(hint).clicked() {
                                    actions.push(Action::ToggleTask { rel: rel.clone(), offset: t.check_offset });
                                }
                                if t.kind == markdown::TaskKind::InProgress && !t.done {
                                    ui.label(egui::RichText::new("◐").color(theme::palette().accent)).on_hover_text("In progress");
                                }
                                let shown = strip_due(&t.text);
                                let text_from = ui.cursor().min.x;
                                let (link, plain) = crate::reader::inline_line(ui, &shown, v, rel, 14.0, finished);
                                // a click on the text goes to its line: the pointing hand all over it
                                let text = Rect::from_min_max(Pos2::new(text_from, ui.min_rect().min.y), ui.min_rect().max);
                                if ui.rect_contains_pointer(text) {
                                    ui.set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if let Some(a) = link {
                                    crate::app::handle_reader_action(actions, a, rel);
                                } else if plain {
                                    actions.push(Action::GotoLine { rel: rel.clone(), line: t.line });
                                }
                                if let Some(due) = &t.due {
                                    let overdue = today().map(|d| due.as_str() < d.as_str()).unwrap_or(false) && t.open();
                                    ui.label(egui::RichText::new(format!("due {due}")).size(12.0).color(if overdue { theme::palette().link_missing } else { theme::palette().accent }));
                                }
                                if only_due {
                                    ui.label(muted(v.file(rel).map(|f| f.display_name()).unwrap_or_default()).size(12.0));
                                }
                            });
                            if ui.rect_contains_pointer(row.response.rect) {
                                crate::reader::note_hovered_task(ui.ctx(), Some(rel.clone()), t.check_offset);
                            }
                        });
                    });
                    if shown == 0 {
                        ui.add_space(20.0);
                        ui.label(muted(if all.is_empty() { "No tasks yet. Write “- [ ] something” in any note." } else { "Nothing matches. Everything done? 🎉" }));
                    }
                    ui.add_space(40.0);
                });
            });
        });
    }

    /// The formula builder dialog for one frame (EDIT-152): whether it stays open.
    fn formula_modal(&mut self, ctx: &egui::Context, f: &mut crate::formula_builder::FormulaBuilder) -> bool {
        let mut keep = true;
        let outcome = f.show(ctx);
        // the peek of a use is drawn over the dialog; a close of it counts the uses again (EDIT-152)
        self.formula_use_peek(ctx);
        if std::mem::take(&mut self.boards.used_stale) {
            f.used = f.place.svg_file().and_then(|file| self.vault.as_ref().map(|v| crate::formula_builder::Used::new(v.embeds_of(file))));
        }
        match outcome {
            crate::formula_builder::Outcome::Keep => {}
            crate::formula_builder::Outcome::Close => {
                keep = false;
                self.close_peek();
                self.focus_editor();
            }
            crate::formula_builder::Outcome::Insert(req) => {
                let (rel, place) = (f.rel.clone(), f.place.clone());
                match self.formula_answer(&rel, &place, &req) {
                    Ok(()) => {
                        keep = false;
                        self.close_peek();
                    }
                    Err(why) => f.error = Some(why),
                }
            }
            crate::formula_builder::Outcome::ShowUses => {
                if let Some(used) = f.used.clone() {
                    self.open_formula_use(ctx, used, 0);
                }
            }
        }
        keep
    }

    pub fn modals(&mut self, ui: &mut Ui) {
        // the font scan of the exports runs whether or not a dialog is open (JOB-040)
        self.font_scan_tick(ui.ctx());
        self.shared_edit_dialog(ui.ctx());
        // the palette is drawn by `palette_dialog` (which does nothing when no dialog is open); every other dialog is taken out here
        let Some(mut modal) = self.modal.take_if(|m| !matches!(m, Modal::Palette)) else { return self.palette_dialog(ui) };
        let mut keep = true;
        let (mut open_calendars, mut open_usage) = (false, false);
        let mut open_history = false;
        let mut open_guide = false;
        let mut open_restore = false;
        let mut open_guide_in = false;
        let (mut open_mail, mut open_social) = (false, false);
        let mut open_tex_setup = false;
        let mut open_release_notes = false;
        let ctx = ui.ctx().clone();
        match &mut modal {
            Modal::Picker(p) => {
                let rendered = self.search_rendered();
                if let Some(v) = &self.vault {
                    let data = crate::search_all::Ctx { vault: v, mail: self.mail.index(), posts: &self.social.index, chat: Some(&self.chat) };
                    let out = crate::picker::show(&ctx, p, &data, &mut self.search_worker, &self.keymap, &mut self.cfg.search, rendered);
                    if out.save {
                        self.save_config();
                    }
                    keep = out.pick.is_none() && !out.close;
                    if let Some(hit) = out.pick {
                        // a note opens in this tab and the keyboard goes into it; a mail or a post has its own view
                        let note = matches!(hit.action, Action::Open { .. } | Action::GotoMatch { .. });
                        self.actions.push(hit.action);
                        if note {
                            self.actions.push(Action::FocusEditor);
                        }
                    }
                }
            }
            Modal::QuickSwitch { query, sel } => keep = crate::quick_switch::show(&ctx, query, sel, &mut self.quick_switch, self.vault.as_ref(), &self.keymap, &mut self.actions),
            Modal::Headings { rel, query, sel } => keep = self.headings_window(&ctx, rel, query, sel),
            Modal::Rename { rel, name, error } => {
                let resp = crate::dialog::Dialog::new("rename", "Rename").width(420.0).show(&ctx, |ui| {
                    let r = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                    r.request_focus();
                    if self.cfg.update_links_on_rename {
                        crate::theme::hint(ui, "Links in other notes will be updated.");
                    }
                    if let Some(e) = error {
                        crate::theme::problem(ui, e.as_str());
                    }
                    let enter = ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button("Rename").clicked() || enter {
                            let r2 = rel.clone();
                            let n2 = name.clone();
                            match self.rename(&r2, &n2) {
                                Ok(()) => keep = false,
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
                if resp.should_close() {
                    keep = false;
                }
            }
            Modal::NewFolder { parent, name } => {
                let resp = crate::dialog::Dialog::new("new-folder", "New folder").width(380.0).show(&ctx, |ui| {
                    let r = ui.add(egui::TextEdit::singleline(name).hint_text("Folder name").desired_width(f32::INFINITY));
                    r.request_focus();
                    let enter = ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if (ui.button("Create").clicked() || enter) && !name.trim().is_empty() {
                            match self.create_folder(parent, name) {
                                Ok(rel) => {
                                    let mut p = Some(rel.as_path());
                                    while let Some(dir) = p.filter(|d| !d.as_os_str().is_empty()) {
                                        self.tree.expanded.insert(dir.to_path_buf());
                                        p = dir.parent();
                                    }
                                }
                                Err(e) => self.toasts.push((format!("Could not create folder: {e}"), std::time::Instant::now())),
                            }
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
                if resp.should_close() {
                    keep = false;
                }
            }
            Modal::ConfirmTrash { rel } => {
                // other notes that link to the file are named before it goes (VAULT-065)
                let linkers = self.trash_linkers(rel);
                let resp = crate::dialog::Dialog::new("trash", "Move to trash?").width(400.0).show(&ctx, |ui| {
                    crate::theme::paragraph(ui, format!("“{}” will be moved to the .trash folder inside your vault. You can get it back from there.", rel_to_string(rel)));
                    if !linkers.is_empty() {
                        crate::theme::paragraph(ui, format!("{} this file and will show it as missing:", if linkers.len() == 1 { "A note links" } else { "These notes link" }));
                        for n in &linkers {
                            ui.label(rel_to_string(n));
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Move to trash").color(theme::palette().link_missing)).clicked() {
                            let r = rel.clone();
                            self.trash(&r);
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
                if resp.should_close() {
                    keep = false;
                }
            }
            // a vault file of a type that does not open at once: nothing opens until the button is pressed (Enter does not confirm, Esc and Cancel leave it shut, SEC-090)
            Modal::OpenUnlisted { path, question } => {
                let mut yes = false;
                let resp = crate::dialog::Dialog::new("open-unlisted", "Open this file?").width(420.0).show(&ctx, |ui| {
                    crate::theme::paragraph(ui, question.clone());
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                        if ui.button(egui::RichText::new("Open anyway").color(theme::palette().link_missing)).clicked() {
                            yes = true;
                            keep = false;
                        }
                    });
                });
                if resp.should_close() {
                    keep = false;
                }
                if yes {
                    let p = path.clone();
                    self.open_in_program_asked(&p);
                }
            }
            Modal::UserGuide(edits) => {
                let resp = crate::dialog::Dialog::new("user-guide", "User guide").width(480.0).show(&ctx, |ui| {
                    let n = |v: &[String]| v.len();
                    crate::theme::paragraph(ui, format!("Your copy of the user guide has changes: {} changed, {} added, {} missing.", n(&edits.changed), n(&edits.added), n(&edits.missing)));
                    let (names, more) = edits.summary(8);
                    for name in names {
                        crate::theme::hint(ui, name);
                    }
                    if more > 0 {
                        crate::theme::hint(ui, format!("and {more} more"));
                    }
                    ui.add_space(6.0);
                    crate::theme::hint(ui, "Restoring keeps your copy: it is moved aside in the same folder, with the date in its name, and the original is unpacked.");
                    ui.add_space(6.0);
                    let enter = ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Open my copy").strong()).clicked() || enter {
                            self.open_guide_copy();
                            keep = false;
                        }
                        if ui.button("Restore the original").clicked() {
                            self.restore_guide_original();
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
                if resp.should_close() {
                    keep = false;
                }
            }
            Modal::LiftPaste { text } => {
                let resp = crate::dialog::Dialog::new("lift-paste", "Lift headings?").width(440.0).show(&ctx, |ui| {
                    crate::theme::paragraph(ui, "The pasted text has no # heading. Lift its headings?");
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Lift").strong()).on_hover_text("## becomes #, ### becomes ##, and so on").clicked() {
                            let lifted = markdown::lift_headings(text).unwrap_or_else(|| text.clone());
                            self.actions.push(Action::PasteText(lifted));
                            keep = false;
                        }
                        if ui.button("Paste as it is").clicked() {
                            self.actions.push(Action::PasteText(std::mem::take(text)));
                            keep = false;
                        }
                    });
                });
                if resp.should_close() && keep {
                    self.actions.push(Action::PasteText(std::mem::take(text)));
                    keep = false;
                }
            }
            Modal::PaperlessConsent { id, title, note, link } => {
                let (id, title, note, link) = (*id, title.clone(), note.clone(), link.clone());
                let resp = crate::dialog::Dialog::new("paperless-consent", "Save Paperless documents in this vault?").width(460.0).show(&ctx, |ui| {
                    crate::theme::paragraph(ui, "A document you pick from Paperless is to be saved as a PDF in the media folder of this vault, and its link in the note becomes the file.");
                    crate::theme::hint(ui, "Where each copy came from is recorded in .shale/paperless.json, which git sync leaves out by default. You are asked once for this vault; Settings → Paperless works without it for plain links.");
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Allow").strong()).clicked() {
                            match self.vault.as_ref().map(|v| crate::dms::consent::give(&v.root)) {
                                Some(Ok(())) => self.dms_start_link(id, &title, &note, link, &ctx),
                                Some(Err(e)) => self.toast(format!("The answer could not be kept: {e}")),
                                None => {}
                            }
                            keep = false;
                        }
                        if ui.button("Not now").on_hover_text("The note keeps the link to the document in Paperless").clicked() {
                            keep = false;
                        }
                    });
                });
                if resp.should_close() {
                    keep = false;
                }
            }
            Modal::AddonConsent(ask) => {
                let ask = ask.clone();
                let resp = crate::dialog::Dialog::new("addon-consent", format!("Let {} write notes into this vault?", ask.name)).width(480.0).show(&ctx, |ui| {
                    crate::theme::paragraph(ui, ask.text());
                    crate::theme::hint(
                        ui,
                        "Only into those folders; a note for any other folder is held and you are asked again. The notes it makes are yours and stay when you take the permission back; you can do that in Settings → Add-ons. Until you allow it, what it brings in is held and nothing is written.",
                    );
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Allow").strong()).clicked() {
                            self.addons_allow(&ask.id, &ask.folders);
                            keep = false;
                        }
                        if ui.button("Not now").on_hover_text("Nothing is written; you are asked again the next time Shale starts").clicked() {
                            self.addons_app.decline_consent(&ask.id);
                            keep = false;
                        }
                    });
                });
                if resp.should_close() && keep {
                    self.addons_app.decline_consent(&ask.id);
                    keep = false;
                }
            }
            Modal::AddonsMove => keep = self.addons_move_dialog(&ctx),
            Modal::OutsideFiles { text } => {
                // the keyboard belongs to the question, not to the note behind it
                if let Some(id) = ctx.memory(|m| m.focused()) {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
                let names: Vec<String> = crate::media::pasted_files(text).unwrap_or_default().iter().filter_map(|f| f.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
                let mut answer = None;
                let resp = crate::dialog::Dialog::new("outside-files", "Files from outside the vault").width(460.0).show(&ctx, |ui| {
                    crate::theme::paragraph(ui, if names.len() == 1 { format!("“{}” is outside the vault.", names[0]) } else { format!("{} files outside the vault: {}.", names.len(), names.join(", ")) });
                    crate::theme::hint(ui, "A copy goes to the media folder and is synced with the vault. A link points to the file where it is: nothing is copied, and the file is not synced.");
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Copy into the vault").strong()).on_hover_text("C or Enter").clicked() {
                            answer = Some(Some(crate::media::intake::Choice::Copy));
                        }
                        if ui.button("Link where they are").on_hover_text("L").clicked() {
                            answer = Some(Some(crate::media::intake::Choice::Link));
                        }
                        if ui.button("Cancel").on_hover_text("Esc").clicked() {
                            answer = Some(None);
                        }
                    });
                    ui.label(egui::RichText::new("C copy · L link · Esc cancel").small().color(theme::palette().faint));
                    ui.input_mut(|i| {
                        if i.consume_key(Modifiers::NONE, Key::C) || i.consume_key(Modifiers::NONE, Key::Enter) {
                            answer = Some(Some(crate::media::intake::Choice::Copy));
                        } else if i.consume_key(Modifiers::NONE, Key::L) {
                            answer = Some(Some(crate::media::intake::Choice::Link));
                        }
                    });
                });
                if resp.should_close() && answer.is_none() {
                    answer = Some(None);
                }
                if let Some(how) = answer {
                    if let Some(how) = how {
                        self.actions.push(Action::PasteFiles(std::mem::take(text), how));
                    }
                    keep = false;
                }
            }
            Modal::Thesis(d) => match crate::thesis_bar::dialogs::show(&ctx, d, &self.keymap) {
                crate::thesis_bar::dialogs::Outcome::Keep => {}
                crate::thesis_bar::dialogs::Outcome::Close => {
                    keep = false;
                    self.focus_editor();
                }
                crate::thesis_bar::dialogs::Outcome::Apply(op) => {
                    let d = d.clone();
                    self.thesis_answer(&d, op);
                    keep = false;
                }
            },
            Modal::Formula(f) => keep = self.formula_modal(&ctx, f),
            Modal::Vaults(_)
            | Modal::Source(_)
            | Modal::TexSetup
            | Modal::NewTexDocument(_)
            | Modal::TemplateChanges(_)
            | Modal::CaptureMenu(_)
            | Modal::Capture(_)
            | Modal::Export(_)
            | Modal::ExportDocx(_)
            | Modal::Import(_)
            | Modal::ImportSummary(_)
            | Modal::PaperlessUpload(_)
            | Modal::DataUsage
            | Modal::History
            | Modal::Changes
            | Modal::Conflict(_)
            | Modal::SyncWizard
            | Modal::Palette => {}
            Modal::ConvertCanvas { rel, new_tab, always, existing } => {
                let resp = crate::dialog::Dialog::new("convert-canvas", "Convert to an editable drawing?").width(460.0).show(&ctx, |ui| {
                    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    crate::theme::paragraph(ui, format!("“{name}” is an Obsidian Canvas. Shale shows canvases read-only."));
                    match existing.as_ref() {
                        Some(copy) => ui.label(format!("It was converted before: “{}”.", rel_to_string(copy))),
                        None => {
                            crate::theme::paragraph(ui, format!("Converting makes the drawing “{}” next to it (Obsidian opens it with the Excalidraw plugin). The canvas file is not changed.", crate::drawing::canvas::drawing_name_for(rel)))
                        }
                    };
                    crate::clickable::pointer(ui.checkbox(always, "Always convert canvases when opening them")).on_hover_text("Also in Settings → Drawings");
                    ui.horizontal(|ui| {
                        let convert = if existing.is_some() { "Open the drawing" } else { "Convert" };
                        if ui.button(convert).clicked() {
                            if *always {
                                self.cfg.auto_convert_canvas = true;
                                self.save_config();
                            }
                            let (r, t) = (rel.clone(), *new_tab);
                            match existing.clone() {
                                Some(copy) => self.actions.push(Action::Open { rel: copy, new_tab: t }),
                                None => self.actions.push(Action::ConvertCanvas { rel: r, new_tab: t }),
                            }
                            keep = false;
                        }
                        if existing.is_some() && ui.button("Convert again").on_hover_text("Make another drawing from the canvas as it is now").clicked() {
                            self.actions.push(Action::ConvertCanvas { rel: rel.clone(), new_tab: *new_tab });
                            keep = false;
                        }
                        let ro = ui.add_enabled(!*always, egui::Button::new("Open read-only")).on_disabled_hover_text("Untick “Always convert” to open it read-only");
                        if ro.clicked() {
                            let (r, t) = (rel.clone(), *new_tab);
                            self.open_canvas_read_only(&r, t);
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                });
                if resp.should_close() {
                    keep = false;
                }
            }
            Modal::Settings { vault_path, tab, keys, find } => {
                let mut asks = crate::settings::Asks::default();
                // the header (the search, CFG-072) and the page both work on the window's state
                let mut st = (&mut *self, vault_path, tab, keys, find, &mut asks, false);
                let resp = crate::dialog::Dialog::new("settings", "Settings").width(740.0).show_with_header_and_footer(
                    &ctx,
                    &mut st,
                    |ui, (app, _, tab, keys, find, asks, _)| app.settings_header(ui, tab, keys, find, asks),
                    |ui, (app, vault_path, tab, keys, _, asks, _)| app.settings_body(ui, vault_path, tab, keys, asks),
                    |ui, st| {
                        if ui.button("Done").clicked() {
                            st.6 = true;
                        }
                    },
                );
                let done = st.6;
                if asks.leave && !self.leave_open_vault() && self.pending_leave.is_none() {
                    // a buffer could not be saved: the vault and the settings stay open (DATA-009)
                    asks.close = false;
                }
                if done || asks.close {
                    keep = false;
                }
                // closing Settings stops what it started (JOB-010): an install, an update, an import, a check
                if done || resp.should_close() {
                    self.sync.managed.stop_jobs();
                    self.tex.stop_jobs();
                }
                open_calendars |= asks.calendars;
                open_usage |= asks.usage;
                open_history |= asks.history_deleted;
                open_guide |= asks.guide;
                open_restore |= asks.restore_guide;
                open_guide_in |= asks.guide_in;
                open_tex_setup |= asks.tex_setup;
                open_release_notes |= asks.release_notes;
                open_mail |= asks.mail;
                open_social |= asks.social;
                if resp.should_close() {
                    self.keymap.recording = false;
                    keep = false;
                }
            }
        }
        if open_release_notes {
            self.open_release_notes();
            keep = false;
        }
        if open_tex_setup {
            self.open_tex_setup(None, crate::pdf::tex::setup::Return::Settings);
            keep = false;
        }
        if open_mail {
            self.open_mail_settings();
            keep = false;
        }
        if open_social {
            self.open_social_accounts();
            keep = false;
        }
        if open_calendars {
            self.open_calendar_settings();
            keep = false;
        }
        if open_history {
            self.open_history_deleted();
            keep = false;
        }
        if open_usage {
            self.open_data_usage();
            keep = false;
        }
        if open_guide {
            self.open_user_guide();
            keep = false;
        }
        if open_restore {
            self.restore_user_guide();
            keep = false;
        }
        if open_guide_in {
            self.ask_vault_folder(crate::vault_menu::Purpose::Guide);
            keep = false;
        }
        if let Modal::History = &modal {
            keep = self.history_dialog(&ctx);
        }
        if let Modal::Changes = &modal {
            keep = self.history_changes_dialog(&ctx);
        }
        if let Modal::Conflict(v) = &mut modal {
            keep &= self.conflict_dialog(&ctx, v);
        }
        if let Modal::SyncWizard = &modal {
            keep = self.sync_wizard_dialog(&ctx);
        }
        if let Modal::DataUsage = &modal {
            // the state both parts work on, and what the footer asked for
            let mut st = (&mut self.usage, &mut self.cfg.caches, vec![]);
            let resp = crate::dialog::Dialog::new("data-usage", "Data usage").width(620.0).show_with_footer(
                &ctx,
                &mut st,
                |ui, (usage, caches, asks)| *asks = crate::data_usage::dialog::show(ui, usage, caches),
                |ui, (usage, _, asks)| asks.extend(crate::data_usage::dialog::footer(ui, usage)),
            );
            let asks = st.2;
            for a in asks {
                if self.usage_ask(a) {
                    keep = false;
                }
            }
            if resp.should_close() {
                self.usage.confirm = None;
                keep = false;
            }
        }
        // the dialog of a source is drawn by its registry entry (EXT-047)
        if let Modal::Source(m) = &mut modal {
            keep = self.source_modal(&ctx, m);
        }
        if let Modal::PaperlessUpload(d) = &mut modal {
            keep = self.paperless_upload_dialog(&ctx, d);
        }
        if let Modal::Vaults(m) = &mut modal {
            keep = self.vault_modal(&ctx, m);
        }
        if let Modal::TexSetup = &modal {
            keep = self.tex_setup_dialog(&ctx);
        }
        if let Modal::NewTexDocument(w) = &mut modal {
            keep = self.new_tex_document_dialog(&ctx, w);
        }
        if let Some(k) = self.template_modals(&ctx, &mut modal) {
            keep = k;
        }
        if let Modal::Import(d) = &mut modal {
            let (folders, tags, importers, links) = (self.import_folders(), self.tag_choices(), self.importer_entries(), self.addon_links(shale_source_protocol::Place::DialogImport));
            let mut st = (&mut **d, None);
            let resp = crate::dialog::Dialog::new("import", "Import into the vault").width(620.0).show_with_footer(
                &ctx,
                &mut st,
                |ui, (d, out)| *out = crate::import::dialog::show(ui, d, &folders, &tags),
                |ui, (d, out)| *out = crate::import::dialog::footer(ui, d, &importers, &links).or(out.take()),
            );
            let close_asked = resp.should_close();
            // the Word files are converted: go on with the import (IMP-035)
            let asked = st.1;
            self.take_import_picks(d);
            let action = asked.or_else(|| d.poll_conversion().then_some(crate::import::dialog::ImportAction::Import));
            if let Some(a) = action {
                if self.import_action(d, a) {
                    keep = false;
                }
            }
            if close_asked {
                keep = false;
            }
        }
        if let Modal::ImportSummary(s) = &modal {
            let mut asked = None;
            let resp = crate::dialog::Dialog::new("import-summary", "Import summary").width(560.0).show(&ctx, |ui| asked = crate::import::summary::show(ui, s));
            match asked {
                Some(crate::import::summary::SummaryAction::Open(rel)) => self.actions.push(Action::Open { rel, new_tab: true }),
                Some(crate::import::summary::SummaryAction::OpenAll) => {
                    self.actions.extend(s.notes.iter().map(|e| Action::Open { rel: e.rel.clone(), new_tab: true }));
                    keep = false;
                }
                Some(crate::import::summary::SummaryAction::Close) => keep = false,
                None => {}
            }
            if resp.should_close() {
                keep = false;
            }
        }
        if let Modal::Export(d) = &mut modal {
            self.export_fonts_tick(d);
            let title = match d.book.as_deref() {
                Some(b) if b.board => format!("Export the board “{}” to PDF", d.name),
                Some(_) => format!("Export the folder “{}” to PDF", d.name),
                None => format!("Export “{}” to PDF", d.name),
            };
            // a LaTeX export that is running or has just ended (TEX-016), or the book of a folder (BOOK-010)
            let finished = self.tex_export_tick(d, &ctx).or_else(|| self.book_export_tick(d)).or_else(|| self.note_export_tick(d));
            if d.tex.as_ref().is_some_and(|t| t.working()) || d.book.as_ref().is_some_and(|b| b.working()) || d.note_working() || d.fonts_wait.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
            let mut st = (&mut **d, crate::pdf::export_dialog::DialogResult::Open);
            let resp = crate::dialog::Dialog::new("export-pdf", title).width(460.0).show_with_footer(&ctx, &mut st, |ui, (d, _)| crate::pdf::export_dialog::show(ui, d), |ui, (d, out)| *out = crate::pdf::export_dialog::footer(ui, d));
            let close_asked = resp.should_close();
            let result = st.1;
            let done = |s: &mut Self, d: &mut crate::pdf::export_dialog::ExportDialog, out: PathBuf| {
                s.toast(format!("Exported to {}", out.display()));
                if d.open_after {
                    if let Err(e) = crate::opener::open_exported_pdf(&out) {
                        s.toast(e);
                    }
                }
            };
            match finished {
                Some(Ok(out)) => {
                    done(self, d, out);
                    keep = false;
                }
                Some(Err(e)) => {
                    // a failed export does not leave the answer "replace" behind (DATA-016)
                    self.export_replace = None;
                    d.error = Some(e);
                }
                None => {}
            }
            // a file that is there is not replaced without asking: the first press says so, the second replaces it (DATA-016)
            let cancelled = result == crate::pdf::export_dialog::DialogResult::Cancel;
            let result = match result {
                crate::pdf::export_dialog::DialogResult::Export => match self.confirm_replace(&d.rel, &d.path) {
                    Ok(()) => crate::pdf::export_dialog::DialogResult::Export,
                    Err(e) => {
                        d.error = Some(e);
                        crate::pdf::export_dialog::DialogResult::Open
                    }
                },
                other => other,
            };
            match result {
                // an export that waited for the font scan starts when it is in, or after a while (PDF-037)
                crate::pdf::export_dialog::DialogResult::Cancel if d.fonts_wait.is_some() => d.fonts_wait = None,
                crate::pdf::export_dialog::DialogResult::Open if d.fonts_wait.is_some() => d.error = if d.book.is_some() { self.start_book_export(d, &ctx) } else { self.start_note_export(d, &ctx) }.err(),
                // a note's or a folder's export through LaTeX (TEX-016, BOOK-013)
                crate::pdf::export_dialog::DialogResult::Export if d.latex() => d.error = self.start_tex_export(d, &ctx).err(),
                crate::pdf::export_dialog::DialogResult::Export if d.book.is_some() => d.error = self.start_book_export(d, &ctx).err(),
                crate::pdf::export_dialog::DialogResult::Cancel if d.book.as_ref().is_some_and(|b| b.working()) => {
                    // Cancel stops the export that is running, and a second one closes the dialog
                    if let Some(b) = d.book.as_mut() {
                        b.cancel();
                    }
                }
                // Cancel stops the export of a note that is running, and a second one closes the dialog (JOB-010)
                crate::pdf::export_dialog::DialogResult::Cancel if d.note_working() => d.cancel_note(),
                crate::pdf::export_dialog::DialogResult::Export => d.error = self.start_note_export(d, &ctx).err(),
                crate::pdf::export_dialog::DialogResult::Cancel => keep = false,
                crate::pdf::export_dialog::DialogResult::Open => {}
            }
            self.book_dialog_asks(d);
            if d.tex.as_ref().is_some_and(|t| t.save_requested) {
                self.save_failed_tex(d);
            }
            // a hint's "Set up…", or the first LaTeX choice while something is missing (TEX-017)
            if let Some(step) = self.tex_setup_wanted(d) {
                self.open_tex_setup(Some(step), crate::pdf::tex::setup::Return::of_dialog(d));
                keep = false;
            }
            if close_asked {
                keep = false;
            }
            // a cancelled export or a closed dialog does not leave the answer "replace" behind (DATA-016)
            if cancelled || !keep {
                self.export_replace = None;
            }
        }
        if let Modal::ExportDocx(d) = &mut modal {
            keep &= self.docx_export_modal(&ctx, d);
        }
        if keep && self.modal.is_none() {
            self.modal = Some(modal);
        }
    }
}

fn section_header(ui: &mut Ui, t: &str) {
    ui.label(egui::RichText::new(t).size(12.5).color(theme::palette().muted).strong());
    ui.add_space(2.0);
}

/// The file list of the left sidebar: the open folders and the keyboard selection.
#[derive(Default)]
pub struct FileTree {
    pub expanded: HashSet<PathBuf>,
    /// the selected row of the file list while it has the keyboard (Ctrl+0, Ctrl+Shift+E)
    pub sel: Option<PathBuf>,
    /// scroll the selected file list row into view on the next frame
    pub(crate) scroll: bool,
    /// the rows of the open folders, kept while nothing they come from changes (PERF-011)
    pub(crate) rows: TreeRows,
    /// the push state of the notes, worked out off the UI thread (XWIKI-094 to XWIKI-099)
    pub(crate) marks: Arc<crate::push_status::Marks>,
}

/// One row in the file tree. `open` is Some for folders.
/// A file or folder being dragged in the file list.
#[derive(Clone, Debug)]
pub struct TreeDrag(pub PathBuf);

/// The height of a row of the file list.
const TREE_ROW_H: f32 = 26.0;
/// The accessible name of the empty space below the file list, which only has a context menu (not a button).
pub(crate) const EMPTY_LIST_SPACE: &str = "Empty space below the file list (right-click for the menu)";
/// How far above and below the view rows are drawn too, so a scroll step finds them ready.
const TREE_MARGIN: f32 = 150.0;

/// What a row of the file list starts with.
#[derive(Clone, Copy)]
enum Lead {
    /// the arrow of a folder, open or closed
    Folder(bool),
    File,
    /// the chain of a symbolic link, not followed (VAULT-008)
    Link,
}

/// What a row shows at its right end: the tag of the file ("canvas", "conflict") and the push state (XWIKI-094).
#[derive(Clone, Copy, Default)]
struct Tag<'a> {
    badge: &'a str,
    mark: Option<crate::push_status::Mark>,
}

fn tree_row(ui: &mut Ui, depth: usize, name: &str, lead: Lead, active: bool, color: egui::Color32, tag: Tag) -> egui::Response {
    let Tag { badge, mark } = tag;
    let h = TREE_ROW_H;
    let look = mark.map(|m| crate::push_status::look::look(&theme::palette(), m));
    // click to open, drag to move into another folder
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click_and_drag());
    let resp = crate::clickable::pointer(resp);
    if active {
        ui.painter().rect_filled(r, CornerRadius::same(5), theme::palette().bg_active);
        crate::clickable::hover_ring(ui, &resp);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(5), theme::palette().bg_hover);
    } else if let Some(tint) = look.and_then(|l| l.tint) {
        // the push state of the note or folder (XWIKI-094); the letter below stands beside it
        ui.painter().rect_filled(r, CornerRadius::same(5), tint);
    }
    let x = r.min.x + 6.0 + depth as f32 * 16.0;
    // indent guides
    for d in 0..depth {
        let gx = r.min.x + 13.0 + d as f32 * 16.0;
        ui.painter().line_segment([Pos2::new(gx, r.min.y), Pos2::new(gx, r.max.y)], egui::Stroke::new(1.0, theme::palette().border));
    }
    let mut tx = x;
    if let Lead::Folder(o) = lead {
        let c = Pos2::new(x + 6.0, r.center().y);
        let pts = if o { vec![c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.5), c + Vec2::new(4.0, -2.0)] } else { vec![c + Vec2::new(-2.0, -4.0), c + Vec2::new(2.5, 0.0), c + Vec2::new(-2.0, 4.0)] };
        ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.4, theme::palette().muted)));
        tx += 16.0;
    } else {
        tx += 4.0;
    }
    if matches!(lead, Lead::Link) {
        // a chain: this row is a symbolic link, not followed (VAULT-008)
        let ir = Rect::from_center_size(Pos2::new(tx + 7.0, r.center().y), Vec2::splat(14.0));
        paint_icon(ui.painter(), ir, Icon::Link, theme::palette().muted);
        tx += 18.0;
    }
    let fg = if active {
        theme::palette().text_strong
    } else if look.is_some_and(|l| l.dim) {
        look.map_or(color, |l| l.ink)
    } else {
        color
    };
    let galley = ui.painter().layout_no_wrap(name.to_string(), FontId::proportional(13.5), fg);
    let letter = look.map_or("", |l| l.letter);
    let letter_w = if letter.is_empty() { 0.0 } else { 18.0 };
    let clip = Rect::from_min_max(Pos2::new(tx, r.min.y), Pos2::new(r.max.x - letter_w - if badge.is_empty() { 4.0 } else { 60.0 }, r.max.y));
    ui.painter().with_clip_rect(clip).galley(Pos2::new(tx, r.center().y - galley.size().y / 2.0), galley, fg);
    if let Some(l) = look.filter(|l| !l.letter.is_empty()) {
        let at = r.max.x - 4.0 - if badge.is_empty() { 0.0 } else { 56.0 } - 7.0;
        ui.painter().text(Pos2::new(at, r.center().y), egui::Align2::CENTER_CENTER, l.letter, FontId::proportional(12.0), l.ink);
    }
    if !badge.is_empty() {
        let br = Rect::from_min_max(Pos2::new(r.max.x - 58.0, r.center().y - 8.0), Pos2::new(r.max.x - 4.0, r.center().y + 8.0));
        ui.painter().rect_filled(br, CornerRadius::same(4), theme::palette().bg_hover);
        ui.painter().text(br.center(), egui::Align2::CENTER_CENTER, badge, FontId::proportional(10.5), theme::palette().muted);
    }
    resp
}

/// Order two tree entries. Times are (created, modified); ties fall back to the name.
pub(crate) fn sort_order(
    sort: crate::config::FileSort,
    name_a: &str,
    name_b: &str,
    ta: (Option<std::time::SystemTime>, Option<std::time::SystemTime>),
    tb: (Option<std::time::SystemTime>, Option<std::time::SystemTime>),
) -> std::cmp::Ordering {
    use crate::config::FileSort::*;
    let by_name = name_a.cmp(name_b);
    match sort {
        NameAsc => by_name,
        NameDesc => by_name.reverse(),
        CreatedAsc => ta.0.cmp(&tb.0).then(by_name),
        CreatedDesc => tb.0.cmp(&ta.0).then(by_name),
        ModifiedAsc => ta.1.cmp(&tb.1).then(by_name),
        ModifiedDesc => tb.1.cmp(&ta.1).then(by_name),
    }
}

/// Remove the due-date marker from a task's text (it is shown separately).
pub fn strip_due(text: &str) -> String {
    let mut s = text.to_string();
    for key in ["📅", "due:", "@due("] {
        if let Some(p) = s.find(key) {
            let after = s[p + key.len()..].trim_start();
            let skip = s.len() - after.len();
            let end = (skip + 10).min(s.len());
            if s.is_char_boundary(end) {
                let tail = s[end..].trim_start_matches(')').to_string();
                s = format!("{}{}", s[..p].trim_end(), if tail.is_empty() { String::new() } else { format!(" {}", tail.trim_start()) });
            }
        }
    }
    s
}

/// Today's date as YYYY-MM-DD (UTC), without a date library.
pub fn today() -> Option<String> {
    let secs = crate::time::now();
    let days = secs.div_euclid(86_400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

#[cfg(test)]
mod tests {
    // spec: NAV-003
    #[test]
    fn sorting_modes() {
        use crate::config::FileSort::*;
        use std::cmp::Ordering::*;
        use std::time::{Duration, UNIX_EPOCH};
        let old = (Some(UNIX_EPOCH + Duration::from_secs(10)), Some(UNIX_EPOCH + Duration::from_secs(100)));
        let new = (Some(UNIX_EPOCH + Duration::from_secs(20)), Some(UNIX_EPOCH + Duration::from_secs(50)));
        assert_eq!(super::sort_order(NameAsc, "a", "b", old, new), Less);
        assert_eq!(super::sort_order(NameDesc, "a", "b", old, new), Greater);
        assert_eq!(super::sort_order(CreatedAsc, "a", "b", old, new), Less);
        assert_eq!(super::sort_order(CreatedDesc, "a", "b", old, new), Greater);
        assert_eq!(super::sort_order(ModifiedAsc, "a", "b", old, new), Greater);
        assert_eq!(super::sort_order(ModifiedDesc, "a", "b", old, new), Less);
    }

    // spec: TASK-002
    #[test]
    fn due_is_stripped() {
        assert_eq!(super::strip_due("Write 📅 2026-12-01"), "Write");
        assert_eq!(super::strip_due("Pay due:2026-01-02 rent"), "Pay rent");
        assert_eq!(super::strip_due("plain"), "plain");
    }

    // spec: TASK-002
    #[test]
    fn today_looks_like_a_date() {
        let t = super::today().unwrap();
        assert_eq!(t.len(), 10);
        assert!(t.starts_with("20"));
    }
}

pub fn _views(_: View) {}

#[cfg(test)]
mod move_tests {
    use crate::app::{Options, ShaleApp};
    use std::path::{Path, PathBuf};

    // spec: VAULT-015, VAULT-042, VAULT-016
    #[test]
    fn moving_notes_and_folders_into_folders() {
        let d = test_dir::TestDir::new("move");
        crate::userguide::write_demo_vault(&d).unwrap();
        std::fs::create_dir_all(d.join("Archiv")).unwrap();
        std::fs::create_dir_all(d.join("Projects/Sub")).unwrap();
        std::fs::write(d.join("Projects/Garden plan.md"), "Linked from [[Notes and links]].\n").unwrap();
        std::fs::write(d.join("Projects/Sub/Detail.md"), "back to [[Projects/Garden plan|the plan]]\n").unwrap();
        std::fs::write(d.join("Links.md"), "[[Projects/Garden plan]] · [[Garden plan]] · [Plan](Projects/Garden%20plan.md) · [[Projects/Sub/Detail]]\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
        app.vault.as_mut().unwrap().rescan();
        let read = |p: &str| std::fs::read_to_string(d.join(p)).unwrap();
        // a note into a folder, while it is open
        app.open(Path::new("Notes and links.md"), false);
        assert_eq!(app.move_into(Path::new("Notes and links.md"), Path::new("Archiv")).unwrap(), PathBuf::from("Archiv/Notes and links.md"));
        assert!(d.join("Archiv/Notes and links.md").exists() && !d.join("Notes and links.md").exists());
        assert_eq!(app.current_path(), Some(PathBuf::from("Archiv/Notes and links.md")), "the open tab follows");
        assert!(app.vault.as_ref().unwrap().exists("Notes and links", None), "links by name keep working");
        // a whole folder into another one: path links to it and inside it follow
        let to = app.move_into(Path::new("Projects"), Path::new("Archiv")).unwrap();
        assert_eq!(to, PathBuf::from("Archiv/Projects"));
        assert!(d.join("Archiv/Projects/Sub/Detail.md").exists());
        assert_eq!(read("Links.md"), "[[Archiv/Projects/Garden plan]] · [[Garden plan]] · [Plan](Archiv/Projects/Garden%20plan.md) · [[Archiv/Projects/Sub/Detail]]\n");
        assert_eq!(read("Archiv/Projects/Sub/Detail.md"), "back to [[Archiv/Projects/Garden plan|the plan]]\n", "links inside the moved folder too");
        let v = app.vault.as_ref().unwrap();
        for n in v.notes.values() {
            for (l, r) in n.links.iter().zip(&n.resolved) {
                if l.target.contains("Garden plan") || l.target.contains("Detail") {
                    assert!(r.is_some(), "{} still resolves", l.target);
                }
            }
        }
        assert!(app.tree.expanded.contains(Path::new("Archiv")));
        // back to the top of the vault
        app.move_into(Path::new("Archiv/Notes and links.md"), Path::new("")).unwrap();
        assert!(d.join("Notes and links.md").exists());
        // refused: into itself, and a name that is taken
        assert!(app.move_into(Path::new("Archiv"), Path::new("Archiv/Projects")).unwrap_err().contains("itself"));
        std::fs::write(d.join("Archiv/Start here.md"), "other\n").unwrap();
        app.vault.as_mut().unwrap().rescan();
        assert!(app.move_into(Path::new("Start here.md"), Path::new("Archiv")).unwrap_err().contains("already has"));
        assert!(d.join("Start here.md").exists(), "nothing moved");
        // into the folder it is in already: nothing happens
        assert_eq!(app.move_into(Path::new("Start here.md"), Path::new("")).unwrap(), PathBuf::from("Start here.md"));
    }
}

#[cfg(test)]
mod tree_key_tests {
    use crate::app::{Action, LeftPanel, Options, ShaleApp};
    use eframe::egui::{self, Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
    use std::path::{Path, PathBuf};

    // spec: VAULT-008
    #[test]
    fn vault_008_enter_on_a_link_row_opens_nothing() {
        let d = test_dir::TestDir::new("tree-keys-link");
        std::fs::write(d.join("a.md"), "x\n").unwrap();
        crate::fsutil::must_link(Path::new("a.md"), &d.join("b link.md"));
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
        app.side.left = LeftPanel::Files;
        app.open(Path::new("a.md"), false);
        let rows = app.tree_rows();
        assert_eq!(rows.iter().map(|r| r.rel.clone()).collect::<Vec<_>>(), [PathBuf::from("a.md"), PathBuf::from("b link.md")]);
        assert!(rows[1].link.is_some());
        let ctx = egui::Context::default();
        app.focus_sidebar(&ctx);
        app.tree.sel = Some(PathBuf::from("b link.md"));
        app.actions.clear();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 600.0))),
            time: Some(0.1),
            events: vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.file_explorer(ui));
        });
        out.textures_delta.clear();
        assert!(!app.actions.iter().any(|a| matches!(a, Action::Open { .. })), "a link is never opened");
        assert_eq!(app.tree.sel, Some(PathBuf::from("b link.md")), "the keyboard stays in the list");
    }

    // spec: NAV-010, NAV-011, NAV-012
    #[test]
    fn the_file_list_is_browsed_with_j_k_ctrl_j_k_and_space() {
        let d = test_dir::TestDir::new("tree-keys");
        for f in ["A/a1.md", "A/a2.md", "B/b1.md", "r1.md", "r2.md"] {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), "x\n").unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
        app.side.left = LeftPanel::Files;
        app.open(Path::new("r1.md"), false);
        app.tree.expanded.clear(); // the start opened a first note (and its folder)
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut press = |app: &mut ShaleApp, k: Key, m: Modifiers| {
            t += 0.05;
            let mut events = vec![Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m }];
            if !m.ctrl && matches!(k, Key::J | Key::K) {
                events.push(Event::Text(format!("{k:?}").to_lowercase()));
            }
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.file_explorer(ui));
            });
            out.textures_delta.clear();
            app.tree.sel.clone()
        };
        let p = |s: &str| Some(PathBuf::from(s));
        // Ctrl+0 / Ctrl+Shift+E: the file list gets the keyboard with the open note selected
        app.focus_sidebar(&ctx);
        assert_eq!(app.tree.sel, p("r1.md"));
        // rows: A, B (closed folders), r1, r2. j / k only stop on files
        assert_eq!(press(&mut app, Key::J, Modifiers::NONE), p("r2.md"));
        assert_eq!(press(&mut app, Key::J, Modifiers::NONE), p("r2.md"), "stops at the end");
        assert_eq!(press(&mut app, Key::K, Modifiers::NONE), p("r1.md"));
        assert_eq!(press(&mut app, Key::K, Modifiers::NONE), p("r1.md"), "no file above r1 (only folders)");
        // Shift+J / Shift+K only stop on folders
        assert_eq!(press(&mut app, Key::K, Modifiers::SHIFT), p("B"));
        assert_eq!(press(&mut app, Key::K, Modifiers::SHIFT), p("A"));
        assert_eq!(press(&mut app, Key::J, Modifiers::SHIFT), p("B"));
        assert_eq!(press(&mut app, Key::K, Modifiers::SHIFT), p("A"));
        // Space opens the folder; its files join the rows
        press(&mut app, Key::Space, Modifiers::NONE);
        assert!(app.tree.expanded.contains(Path::new("A")));
        assert_eq!(press(&mut app, Key::J, Modifiers::NONE), p("A/a1.md"));
        assert_eq!(press(&mut app, Key::J, Modifiers::NONE), p("A/a2.md"));
        assert_eq!(press(&mut app, Key::J, Modifiers::NONE), p("r1.md"), "B is a folder: skipped");
        assert_eq!(press(&mut app, Key::J, Modifiers::SHIFT), p("r1.md"), "no folder below");
        assert_eq!(press(&mut app, Key::K, Modifiers::SHIFT), p("B"));
        press(&mut app, Key::Space, Modifiers::NONE);
        assert_eq!(press(&mut app, Key::J, Modifiers::NONE), p("B/b1.md"));
        // Space again closes A (select it first); Enter on a file opens it, keyboard to the editor
        press(&mut app, Key::K, Modifiers::SHIFT);
        press(&mut app, Key::K, Modifiers::SHIFT);
        assert_eq!(app.tree.sel, p("A"));
        press(&mut app, Key::Space, Modifiers::NONE);
        assert!(!app.tree.expanded.contains(Path::new("A")));
        assert_eq!(press(&mut app, Key::J, Modifiers::NONE), p("B/b1.md"));
        app.actions.clear();
        assert_eq!(press(&mut app, Key::Enter, Modifiers::NONE), None, "Enter leaves the file list");
        assert!(matches!(app.actions.first(), Some(Action::Open { rel, .. }) if rel == Path::new("B/b1.md")));
        assert!(app.tabbar.tabs[app.tabbar.active].editor.request_focus, "…and the editor gets the keyboard");
        // Esc and Ctrl+L also give the keyboard back; a click elsewhere ends browsing
        app.focus_sidebar(&ctx);
        assert!(app.tree.sel.is_some());
        assert_eq!(press(&mut app, Key::Escape, Modifiers::NONE), None);
        app.focus_sidebar(&ctx);
        app.focus_editor();
        assert_eq!(app.tree.sel, None);
        app.focus_sidebar(&ctx);
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique("somewhere else")));
        assert_eq!(press(&mut app, Key::J, Modifiers::NONE), None);
        // in the search panel, Ctrl+H means the search box
        app.side.left = LeftPanel::Search;
        app.focus_sidebar(&ctx);
        assert!(app.search.focus);
    }
}

#[cfg(test)]
mod canvas_dialog_tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};

    /// One frame of the dialogs; returns every labelled widget on screen (from the accessibility tree).
    fn frame(ctx: &egui::Context, app: &mut ShaleApp, t: &mut f64, events: Vec<Event>) -> Vec<(String, Rect)> {
        *t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(*t), events, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.modals(ui));
        });
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.expect("accessibility is on");
        tree.nodes.iter().filter_map(|(_, n)| Some((n.label()?.to_string(), n.bounds().map(|b| Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32)))?))).collect()
    }

    /// The widgets on screen once the dialog has settled (a new dialog is laid out unseen first,
    /// then measures its content and takes that size).
    fn look(ctx: &egui::Context, app: &mut ShaleApp, t: &mut f64) -> Vec<(String, Rect)> {
        for _ in 0..4 {
            frame(ctx, app, t, vec![]);
        }
        frame(ctx, app, t, vec![])
    }

    fn click(ctx: &egui::Context, app: &mut ShaleApp, t: &mut f64, label: &str) {
        let shown = look(ctx, app, t);
        let r = shown.iter().find(|(l, _)| l == label).unwrap_or_else(|| panic!("no {label:?} on screen: {:?}", shown.iter().map(|x| &x.0).collect::<Vec<_>>())).1;
        let p = r.center();
        let btn = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        frame(ctx, app, t, vec![Event::PointerMoved(p)]);
        frame(ctx, app, t, vec![btn(true)]);
        frame(ctx, app, t, vec![btn(false)]);
    }

    // spec: DRAW-012, DRAW-013
    #[test]
    fn the_canvas_question_and_its_tick_box() {
        let (mut app, _d) = crate::app::tests::app_with_canvas("canvas-dialog");
        let canvas = Path::new("Maps/Map.canvas");
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut t = 0.0;
        // Cancel opens nothing
        app.open(canvas, false);
        click(&ctx, &mut app, &mut t, "Cancel");
        assert!(app.modal.is_none() && app.actions.is_empty());
        assert_ne!(app.current_path().as_deref(), Some(canvas));
        // "Open read-only" opens it read-only
        app.open(canvas, false);
        let shown: Vec<String> = look(&ctx, &mut app, &mut t).into_iter().map(|x| x.0).collect();
        for want in ["Convert", "Open read-only", "Cancel", "Always convert canvases when opening them"] {
            assert!(shown.iter().any(|l| l == want), "{want:?} missing: {shown:?}");
        }
        click(&ctx, &mut app, &mut t, "Open read-only");
        assert!(app.modal.is_none());
        assert_eq!(app.current_path().as_deref(), Some(canvas));
        assert!(app.drawings[canvas].read_only.is_some());
        // ticking "always" greys out read-only; Convert then turns the setting on and converts
        app.drawings.remove(canvas);
        app.open(Path::new("Start here.md"), false);
        app.open(canvas, false);
        click(&ctx, &mut app, &mut t, "Always convert canvases when opening them");
        assert!(matches!(&app.modal, Some(Modal::ConvertCanvas { always: true, .. })));
        click(&ctx, &mut app, &mut t, "Open read-only");
        assert!(app.modal.is_some(), "read-only can't be chosen while “always convert” is ticked");
        assert!(!app.cfg.auto_convert_canvas);
        click(&ctx, &mut app, &mut t, "Convert");
        assert!(app.modal.is_none() && app.cfg.auto_convert_canvas);
        assert!(matches!(app.actions.as_slice(), [Action::ConvertCanvas { rel, .. }] if rel == canvas));
    }
}

#[cfg(test)]
#[path = "dialogs_ui_tests.rs"]
mod dialogs_ui_tests;
#[cfg(test)]
#[path = "panels_ui_tests.rs"]
mod ui_tests;

/// The job of the title number `at` of the outline, and the formula SVGs in force while it is drawn (EDIT-146): the kept one of
/// `jobs`, or, for a title with an embed (read from a file), one made now (PERF-051).
fn outline_title_job(jobs: &crate::outline_follow::Jobs, parsed: &crate::outline_follow::Parsed, at: usize, v: &crate::vault::Vault, rel: &Path) -> (egui::text::LayoutJob, crate::math::svg::Scope) {
    if let Some(job) = jobs.job(at) {
        return (job, crate::math::svg::Scope::set(Default::default()));
    }
    let links: Vec<_> = parsed.links[at].iter().map(|l| (l.clone(), v.exists(&l.target, Some(rel)))).collect();
    let svgs = crate::math::svg::Scope::set(crate::math::svg::embeds_of(&links, |t| v.resolve(t, Some(rel)).map(|r| v.abs(&r))));
    (crate::editor::outline_job(&parsed.heads[at].2, &links, 14.0), svgs)
}

/// What the Outline panel remembers between frames of one tab (LINK-028): where its scroll was left, until when the person is
/// scrolling it, and the heading line it last scrolled to.
#[derive(Clone)]
struct OutlineMemo {
    offset: f32,
    hand_until: f64,
    followed: Option<usize>,
}
