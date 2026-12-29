//! The note templates in the window (TPL-004, TPL-008, TPL-012, TPL-022 to TPL-025): the menus' clicks,
//! the questions, making the note or inserting the text, and the person's copies of shipped templates
//! with "Restore original" and "a newer original exists". The engine, the lists and the menus are the
//! feature folder `templates`.

use super::{Action, Modal, ShaleApp, View};
use crate::extension::package::installer::{data_dir, Installer};
use crate::history::compare_ui::draw_row;
use crate::history::diff::{self, Row};
use crate::palette::{self, Answer, Step};
use crate::pdf::tex::catalogue::Package;
use crate::templates::{self as tpl, Context, Flow, InsertAt, Mode, Newer, Pick, Stamp, Target, Template};
use crate::theme;
use crate::vault::rel_to_string;
use eframe::egui::{self, Ui};
use shale_source_protocol::validate::Validate;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What a newer original of a shipped template changes in the person's copy (TPL-024); the dialog's own state.
pub struct Changes {
    key: String,
    rows: Vec<Row>,
}

impl ShaleApp {
    /// Do `action` when it is one of the template actions (TPL-008, TPL-012, TPL-022 to TPL-024); any other action is given back.
    pub(crate) fn template_action(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::NewFromTemplate { folder, id } => self.new_from_template(&folder, &id),
            Action::InsertTemplate { note, id } => self.insert_template(&note, &id),
            Action::UpdateFromEvent { note } => self.update_from_event(&note),
            Action::EditTemplate { id } => self.edit_template(&id),
            Action::RestoreTemplate { id } => self.restore_template(&id),
            Action::CompareTemplate { rel } => self.compare_template(&rel),
            Action::KeepTemplateCopy { rel, hash } => self.keep_template_copy(&rel, &hash),
            Action::SetUpTemplateAddon(addon) => self.open_addon_page(&addon, None),
            Action::DismissTemplateHint { id } => self.dismiss_template_hint(id),
            other => return Some(other),
        }
        None
    }

    /// The "Insert template" entry of the note's ⋯ menu: off in a note that is not open for editing (TPL-012).
    pub(crate) fn insert_template_menu(&mut self, ui: &mut Ui, note: &Path, reading: bool) {
        let templates = self.template_list(ui.ctx());
        let inserted = ui.add_enabled_ui(!reading, |ui| ui.menu_button("Insert template", |ui| tpl::insert_menu(ui, &templates)).inner.flatten()).inner;
        if let Some(pick) = inserted {
            self.actions.push(pick_action(pick, note));
            ui.close();
        }
        // a note made from a calendar event can ask what the event changed (TPL-086)
        if self.note_event_key(note).is_some() && ui.add_enabled(!reading, egui::Button::new(crate::i18n::tr("tpl-event-update"))).clicked() {
            self.actions.push(Action::UpdateFromEvent { note: note.to_path_buf() });
            ui.close();
        }
    }

    /// The banner above a copy of a shipped template whose original changed (TPL-024).
    pub(crate) fn template_banner(&mut self, ui: &mut Ui, rel: &Path) {
        if let Some(newer) = self.template_newer(rel) {
            if let Some(a) = newer_banner(ui, &newer) {
                self.actions.push(a);
            }
        }
    }

    /// The dialog of `modal` when it is one of the template and capture modals: whether it stays open; `None` for any other modal.
    pub(crate) fn template_modals(&mut self, ctx: &egui::Context, modal: &mut Modal) -> Option<bool> {
        Some(match modal {
            Modal::CaptureMenu(m) => self.capture_menu_dialog(ctx, m),
            Modal::Capture(w) => self.capture_dialog(ctx, w),
            Modal::TemplateChanges(c) => self.template_changes_dialog(ctx, c),
            _ => return None,
        })
    }
}

/// The add-ons that are on and declare a template catalogue, with the folder of it in their package (EXT-272): the list the catalogue (`pdf::tex::catalogue`, which knows no add-on) is
/// given.
#[cfg(not(test))]
fn catalogue_packages(installer: &dyn Installer, enabled: &[String]) -> Vec<Package> {
    packages_of(installer, enabled)
}

/// A window of a test has no add-on rig, so its list is the one of [`test_packages`]: the package of this repository unless a test says otherwise.
#[cfg(test)]
fn catalogue_packages(_: &dyn Installer, _: &[String]) -> Vec<Package> {
    test_packages::given()
}

/// The add-ons of `enabled` that `installer` knows and that declare a catalogue, with its folder (EXT-272).
pub(crate) fn packages_of(installer: &dyn Installer, enabled: &[String]) -> Vec<Package> {
    installer
        .installed()
        .into_iter()
        .filter(|s| enabled.contains(&s.id))
        .filter_map(|s| {
            let decl = installer.manifest(&s.id)?.catalogue?;
            let dir = decl.validate().ok().and_then(|()| data_dir(installer, &s.id, &decl.dir));
            Some(Package { id: s.id, version: s.version, dir })
        })
        .collect()
}

/// The action of a click in a template menu: `at` is the folder of the file list's menus, or the note of its ⋯ menu.
pub(crate) fn pick_action(pick: Pick, at: &Path) -> Action {
    match pick {
        Pick::New(id) => Action::NewFromTemplate { folder: at.to_path_buf(), id },
        Pick::Insert(id) => Action::InsertTemplate { note: at.to_path_buf(), id },
        Pick::Edit(id) => Action::EditTemplate { id },
        Pick::Restore(id) => Action::RestoreTemplate { id },
        Pick::Latex => Action::NewTexDocument { folder: at.to_path_buf() },
        Pick::SetUp(addon) => Action::SetUpTemplateAddon(addon),
        Pick::Dismiss(id) => Action::DismissTemplateHint { id },
        Pick::AddonLink(click) => Action::AddonLink(click),
    }
}

/// The banner above the copy of a shipped template whose original changed (TPL-024); what a click asks for.
pub(crate) fn newer_banner(ui: &mut Ui, n: &Newer) -> Option<Action> {
    let mut asked = None;
    let p = theme::palette();
    egui::Frame::new().fill(p.faint_bg).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        theme::paragraph(ui, "A newer original of this template exists. This is your copy; nothing is changed until you choose.");
        ui.horizontal(|ui| {
            if ui.button("Show changes").on_hover_text("What the newer original has that your copy does not").clicked() {
                asked = Some(Action::CompareTemplate { rel: n.copy.clone() });
            }
            if ui.button("Keep my copy").on_hover_text("This note stays as it is and no longer asks").clicked() {
                asked = Some(Action::KeepTemplateCopy { rel: n.copy.clone(), hash: n.hash.clone() });
            }
            if ui.button("Take the new original").on_hover_text("Your copy goes to the trash and the original is offered again").clicked() {
                asked = Some(Action::RestoreTemplate { id: n.key.clone() });
            }
        });
    });
    ui.add_space(4.0);
    asked
}

/// The text on the clipboard, empty when it holds none (TPL-005).
fn clipboard_text() -> String {
    // a NUL on the clipboard becomes U+FFFD: the text goes into a note (#1487)
    let text = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default();
    crate::remote_text::replace_nul(&text).into_owned()
}

/// The source and the key of the palette flow that asks the questions of a template (PAL-010, TPL-004); it is no line of the list.
pub(super) const SOURCE: &str = "templates";
const ASK: &str = "ask";

impl ShaleApp {
    /// The templates of the menus (TPL-010, TPL-012).
    pub(crate) fn template_list(&self, ctx: &egui::Context) -> Arc<tpl::List> {
        match self.vault.as_ref() {
            Some(v) => tpl::cached(ctx, v),
            None => Arc::default(),
        }
    }

    /// What the placeholders read, for the template `t` started now: only what it names (TPL-064).
    pub(super) fn template_context(&self, t: &Template, mode: Mode, selection: String, note: Option<&Path>) -> Context {
        let r = tpl::reads(t, mode);
        let mut c = Context::new(Stamp::now());
        c.week_monday = self.cfg.calendar.week_starts_monday;
        if r.clipboard {
            c.clipboard = clipboard_text();
        }
        if r.selection {
            c.selection = selection;
        }
        if r.link {
            c.link = note.zip(self.vault.as_ref()).and_then(|(n, v)| crate::file_drag::links::link_for(v, n, None)).unwrap_or_default();
        }
        // an add-on's template whose sink is off loses its `front_keys` as well (EXT-153)
        if let Some(origin) = &t.origin {
            c.off_keys = crate::addon_templates::dropped_keys(origin);
        }
        c
    }

    /// Tell `addon_templates` (and the LaTeX template catalogue) what the add-ons that are on offer for this vault: the sinks that are on decide which of their templates are
    /// offered (EXT-153). Cheap when nothing changed, so it runs every frame.
    pub(crate) fn publish_addon_templates(&self) {
        crate::addon_templates::refresh(self.addons_app.installer(), &self.cfg.enabled_addons, &self.vdata.settings);
        // the LaTeX add-on's template sets come from its package, and only while it is on (EXT-272)
        crate::pdf::tex::catalogue::refresh(&self.cfg.enabled_addons, || catalogue_packages(self.addons_app.installer(), &self.cfg.enabled_addons));
    }

    /// "Do not show again" on the hint of the template menu: the hint is hidden on this computer (TPL-026, TPL-065).
    fn dismiss_template_hint(&mut self, id: String) {
        if !self.cfg.dismissed_hints.contains(&id) {
            self.cfg.dismissed_hints.push(id);
            self.save_config();
        }
    }

    pub(super) fn template_by_id(&mut self, id: &str) -> Option<Template> {
        let root = self.vault.as_ref()?.root.clone();
        match tpl::resolve(&root, &tpl::shipped(), id) {
            Ok(t) => Some(t),
            Err(why) => {
                self.toast(why);
                None
            }
        }
    }

    /// A note the person makes in `folder` with Ctrl+N or "New note" of the file list (TPL-042): when the folder has a rule (TPL-040,
    /// TPL-041) whose template is there (TPL-044), start that template, which asks its questions first and makes no note on Esc
    /// (TPL-004); true: it was started. False: no rule applies and the caller makes the plain note. Only the person's own new notes
    /// ask this: a note from a chosen template or a capture is made by `new_from_template` and never asks (TPL-042), and an import,
    /// a sync or an add-on makes its notes elsewhere and never asks (TPL-043).
    /// It is asked before any file is written, not from `note_create::on_created`: a rule may ask questions and an Esc makes no note,
    /// which a hook that runs after the write cannot do (TPL-043).
    /// `name` is what the person typed before the folder was known (Ctrl+N asks the name first, PAL-020): it is the title of the note and is not asked again.
    pub(crate) fn new_note_by_rule(&mut self, folder: &Path, name: &str) -> bool {
        let Some(id) = self.rule_template(folder) else { return false };
        self.new_from_template_titled(folder, &id, name);
        true
    }

    /// The template of the rule of `folder` (TPL-041), when there is one that exists (TPL-044).
    fn rule_template(&self, folder: &Path) -> Option<String> {
        let root = self.vault.as_ref()?.root.clone();
        let rules = &self.vdata.settings.templates.folder_rules;
        if rules.is_empty() {
            return None;
        }
        let list = tpl::List::build(&root, &tpl::shipped());
        tpl::rules::template_for(rules, folder, &list).map(str::to_string)
    }

    /// A selection turned into a note in a folder with a rule (EDIT-455): the folder's template asks its questions and gets the
    /// text as `{{selection}}`. False when the folder has no rule; Esc in the questions changes nothing.
    pub(crate) fn split_by_rule(&mut self, split: &tpl::Split, folder: &Path, name: &str, text: &str) -> bool {
        let Some(id) = self.rule_template(folder) else { return false };
        let Some(template) = self.template_by_id(&id) else { return false };
        let ctx = self.template_context(&template, Mode::NewNote, text.to_string(), Some(&split.rel));
        let target = Target::Split { split: Box::new(split.clone()), folder: folder.to_path_buf(), name: name.to_string(), text: text.to_string() };
        self.start_template(Flow::new(template, target, ctx).titled(name));
        true
    }

    /// "New note from template ▸ …": ask what the template asks, then make the note (TPL-004, TPL-008).
    pub(crate) fn new_from_template(&mut self, folder: &Path, id: &str) {
        self.new_from_template_titled(folder, id, "");
    }

    /// [`new_from_template`](Self::new_from_template) for a note whose name is known (`title`, empty: ask it when the template uses it).
    fn new_from_template_titled(&mut self, folder: &Path, id: &str, title: &str) {
        let Some(template) = self.template_by_id(id) else { return };
        let note = self.current_path();
        let ctx = self.template_context(&template, Mode::NewNote, String::new(), note.as_deref());
        self.start_template(Flow::new(template, Target::NewNote { folder: folder.to_path_buf() }, ctx).titled(title));
    }

    /// "Insert template ▸ …" and a drop-in of the capture menu: the template at the cursor of the open note, in place of the selection
    /// (TPL-012, TPL-100).
    pub(crate) fn insert_template(&mut self, note: &Path, id: &str) {
        let Some(template) = self.template_by_id(id) else { return };
        if let Err(why) = self.start_insert(template, note, None) {
            self.toast(why);
        }
    }

    /// Why nothing can be inserted into `note` now (TPL-100): it is not the note open for editing, it could not be read, or it is one side
    /// of a conflict. None: it can.
    pub(crate) fn insert_blocked(&self, note: &Path) -> Option<String> {
        let open = self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| !t.reading && t.view == View::Note(note.to_path_buf()));
        let Some(doc) = self.notes.get(note).filter(|_| open) else { return Some(crate::i18n::tr("tpl-insert-closed")) };
        if doc.unreadable.is_some() {
            return Some(crate::i18n::tr("tpl-insert-unreadable"));
        }
        let conflict = self.vault.as_ref().is_some_and(|v| v.conflict_of(note).is_some_and(|c| c.original.is_some()) || !v.copies_of(note).is_empty());
        conflict.then(|| crate::i18n::tr("tpl-insert-conflict"))
    }

    /// The note that is open for editing now, or why there is none to insert into.
    pub(crate) fn insert_note(&self) -> Result<PathBuf, String> {
        let note = match self.tabbar.tabs.get(self.tabbar.active).map(|t| &t.view) {
            Some(View::Note(rel)) => rel.clone(),
            _ => return Err(crate::i18n::tr("tpl-insert-closed")),
        };
        self.insert_blocked(&note).map_or(Ok(note), Err)
    }

    /// Start the insertion of `template` into `note`: its questions first (TPL-004). `handed` is a text from outside (`shale capture`): it is the
    /// `{{selection}}`, and then nothing of the note is replaced.
    pub(crate) fn start_insert(&mut self, template: Template, note: &Path, handed: Option<String>) -> Result<(), String> {
        if let Some(why) = self.insert_blocked(note) {
            return Err(why);
        }
        let root = self.vault.as_ref().ok_or("No vault is open")?.root.clone();
        let (Some(doc), Some(tab)) = (self.notes.get(note), self.tabbar.tabs.get(self.tabbar.active)) else { return Err(crate::i18n::tr("tpl-insert-closed")) };
        let seen = Arc::new((*doc.text).clone());
        let mut replace = match &self.ctx {
            Some(c) => tab.editor.selection_bytes(c, &seen),
            None => seen.len()..seen.len(),
        };
        let selection = match &handed {
            Some(t) => {
                replace.start = replace.end;
                t.clone()
            }
            None => seen.get(replace.clone()).unwrap_or_default().to_string(),
        };
        let mut ctx = self.template_context(&template, Mode::Insert, selection, Some(note));
        ctx.title = note.file_name().map(|n| crate::markdown::strip_md_ext(&n.to_string_lossy()).to_string()).unwrap_or_default();
        let at = InsertAt { root, note: note.to_path_buf(), replace, seen };
        self.start_template(Flow::new(template, Target::Insert(at), ctx).handed_in(handed.as_deref()));
        Ok(())
    }

    /// Ask what is left to ask in the palette's box, or go on at once when the template asks nothing (TPL-004).
    pub(super) fn start_template(&mut self, flow: Flow) {
        let Some(ctx) = self.ctx.clone().filter(|_| !flow.done()) else { return self.template_done(flow) };
        // a text handed in from outside is only in the flow until the questions are answered (#1509)
        let handed = flow.handed_text().map(str::to_string);
        // the template and its answers live in the handler, which goes when the box closes (`palette_dialog`)
        let slot = Arc::new(Mutex::new(Some(flow)));
        let held = slot.clone();
        self.register_palette_handler(SOURCE, Arc::new(move |app, answers| app.template_questions(&held, answers)));
        let asking = palette::Flow::new(SOURCE, ASK, self.palette_context(&ctx));
        if self.palette.flow.is_some() {
            // started by the last answer of another flow (the folder of Ctrl+N, TPL-042): that box goes on with these questions
            self.palette.begin(asking.clone());
            self.template_questions(&slot, &asking);
        } else {
            self.run_palette_command(&ctx, asking);
        }
        if let Some(text) = handed {
            self.palette.carry(text);
        }
    }

    /// The handler of the template questions (PAL-014): the last answer goes into the template's flow, then the next
    /// question is asked as a step (a text one completes `[[`, PAL-040), or the flow is finished.
    fn template_questions(&mut self, slot: &Mutex<Option<Flow>>, asked: &palette::Flow) {
        let Some(mut flow) = slot.lock().ok().and_then(|mut f| f.take()) else { return };
        if let Some(last) = asked.answers.last() {
            if flow.current().is_some_and(|p| p.people) {
                self.answer_people_question(&mut flow, last);
            } else if flow.current().is_some_and(|p| p.event) {
                self.answer_event_question(&mut flow, last);
            } else {
                let text = match (last, flow.current()) {
                    (Answer::Text(t), _) => t.clone(),
                    (Answer::Choice(i), Some(prompt)) => prompt.choices.get(*i).cloned().unwrap_or_default(),
                    _ => String::new(),
                };
                flow.answer(text);
            }
        }
        let Some(prompt) = flow.current().cloned() else { return self.template_done(flow) };
        let step = if flow.group_asked() {
            super::template_people::group_step(&self.asked_group_missing(&flow))
        } else if prompt.event {
            self.template_event_step()
        } else if prompt.people {
            Step::Person { label: prompt.label, people: self.template_people(), picked: flow.picked().to_vec() }
        } else if prompt.is_choice() {
            Step::Choice { label: prompt.label, options: prompt.choices, header: String::new(), footer: String::new() }
        } else {
            Step::Text { label: prompt.label, default: String::new(), links: !flow.asks_name() }
        };
        self.palette.ask(step);
        if let Ok(mut f) = slot.lock() {
            *f = Some(flow);
        }
    }

    /// Everything is answered: make the note or insert the text.
    pub(super) fn template_done(&mut self, flow: Flow) {
        if matches!(flow.target, Target::Capture { .. }) {
            return self.capture_prompted(flow);
        }
        let made = flow.expand();
        match flow.target {
            Target::NewNote { folder } => self.make_template_note(&flow.template, &folder, made),
            Target::Insert(at) => self.insert_expanded(&flow.template.name, at, made),
            Target::Capture { .. } => {}
            Target::Split { split, folder, name, text } => {
                // a template that did not take the selection gets it behind its own text: it is never left out
                let content = if made.text.contains(text.trim_end()) { made.text } else { format!("{}\n\n{text}", made.text.trim_end()) };
                self.write_split(&split, &folder, &name, content);
            }
        }
    }

    /// The note of a template (TPL-008): in the folder it was chosen in, else the template's own `folder`, else the top of the vault;
    /// named as a new note is, with a number when the name is taken; the cursor where `{{cursor}}` was.
    pub(crate) fn make_template_note(&mut self, t: &Template, folder: &Path, made: tpl::Expanded) {
        let folder = if folder.as_os_str().is_empty() { t.folder.as_deref().map(PathBuf::from).unwrap_or_default() } else { folder.to_path_buf() };
        // the one place a template makes a note: `note_create::create_path` with the text (PAL-024), so no after-create hook runs on it
        self.make_or_keep_note(&folder, super::new_note_kept::KeptWhat::Template { own_filename: t.own_filename, made });
    }

    /// ✎: open the template for editing; a shipped one is copied into the vault first (TPL-022).
    pub(crate) fn edit_template(&mut self, id: &str) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        // a template the vault has is only opened; a shipped one is copied first, and that is a write: the window only tries the lock (SYNC-149)
        let tree = if tpl::own_file(&root, id).is_some() {
            None
        } else {
            let Some(g) = self.try_hold_sync_tree() else {
                self.toast(crate::i18n::tr("templates-tree-busy"));
                return;
            };
            Some(g)
        };
        let made = tpl::edit_path(tree.as_ref(), &root, &tpl::shipped(), id);
        // the note is opened without the lock: opening takes what it needs itself
        drop(tree);
        match made {
            Ok(rel) => {
                if let Some(v) = self.vault.as_mut() {
                    v.rescan();
                }
                self.open(&rel, true);
            }
            Err(e) => self.toast(format!("Could not open the template: {e}")),
        }
    }

    /// "Restore original": the copy of the shipped template `id` goes to the trash and the original is offered again (TPL-023).
    pub(crate) fn restore_template(&mut self, id: &str) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let shipped = tpl::shipped();
        let Some(source) = shipped.iter().find(|s| s.offered().iter().any(|o| o.key == id)) else {
            self.toast("That template is not shipped any more, so there is no original to restore");
            return;
        };
        // what is open is saved, and the copy goes to the trash, under the tree lock (SYNC-013)
        let Some(tree) = self.hold_sync_tree() else { return };
        self.flush_dirty(&tree);
        let rel = tpl::copy_rel(id);
        // typing that could not be saved must not go away with the buffer (#1372, DATA-009): the copy stays where it is
        if let Some(bad) = self.first_dirty_buffer(&rel).map(|k| rel_to_string(&k)) {
            self.toast_note(format!("“{bad}” has changes that could not be saved, so the original is not restored over it"), std::path::PathBuf::from(&bad));
            return;
        }
        match source.restore(&tree, &root, id) {
            Ok(in_trash) => {
                self.trashed.push(in_trash);
                self.drop_buffers_below(&rel);
                for t in self.all_tabs_mut() {
                    if t.view.path() == Some(rel.as_path()) {
                        t.view = t.back.pop().unwrap_or(View::Empty);
                    }
                    t.back.retain(|b| b.path() != Some(rel.as_path()));
                    t.fwd.retain(|b| b.path() != Some(rel.as_path()));
                }
                if let Some(v) = self.vault.as_mut() {
                    v.rescan();
                }
                self.toast("Your copy is in the trash; the original is offered again");
            }
            Err(e) => self.toast(format!("Could not restore the original: {e}")),
        }
    }

    /// The key of the shipped template that the note `rel` is the copy of: for "Restore original template" in the file list's menu of a note (TPL-023).
    pub(crate) fn template_copy_key(&self, rel: &Path) -> Option<String> {
        tpl::id_of(rel)?;
        let (text, _) = crate::vault::read_note_file(&self.vault.as_ref()?.abs(rel)).ok()?;
        tpl::copy_of(&tpl::shipped(), rel, &text).map(|(key, _)| key)
    }

    /// Does the note `rel`, a copy of a shipped template, have a newer original (TPL-024)?
    pub(crate) fn template_newer(&self, rel: &Path) -> Option<Newer> {
        tpl::id_of(rel)?;
        let doc = self.notes.get(rel).filter(|d| d.unreadable.is_none() && d.text.contains("template-origin"))?;
        tpl::newer_original(&tpl::shipped(), rel, &doc.text)
    }

    /// "Show changes": the person's copy next to the newer original (TPL-024).
    pub(crate) fn compare_template(&mut self, rel: &Path) {
        let Some(n) = self.template_newer(rel) else {
            self.toast("This template has no newer original");
            return;
        };
        self.open_modal(Modal::TemplateChanges(Box::new(Changes { key: n.key, rows: diff::compare(&n.mine, &n.original) })));
    }

    /// "Keep my copy": its `template-base` becomes the newer original's, so the line goes (TPL-024).
    pub(crate) fn keep_template_copy(&mut self, rel: &Path, hash: &str) {
        self.set_property(rel, "template-base", &crate::properties::Value::Text(hash.to_string()));
    }

    /// The comparison, one frame; false: close it.
    pub(crate) fn template_changes_dialog(&mut self, ctx: &egui::Context, c: &Changes) -> bool {
        let resp = crate::dialog::Dialog::new("template-changes", format!("Your copy and the newer original: {}", c.key)).width(900.0).show(ctx, |ui| {
            theme::hint(ui, "The marks show what the newer original changes in your copy. Nothing is changed until you choose.");
            egui::ScrollArea::vertical().id_salt("template-changes").max_height(ui.available_height().max(240.0)).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for row in &c.rows {
                    draw_row(ui, row);
                }
            });
        });
        !resp.should_close()
    }
}

/// What a test window's catalogue is made of (EXT-272): by default the package of this repository, the sets of the add-on's crate, with the path built as the code builds the path of
/// an add-on's data folder (a folder below the helper's); a test may give another list, also an empty one.
#[cfg(test)]
pub(crate) mod test_packages {
    use crate::pdf::tex::catalogue::Package;
    use std::cell::RefCell;
    use std::path::Path;

    thread_local! {
        static GIVEN: RefCell<Option<Vec<Package>>> = const { RefCell::new(None) };
    }

    /// The package of this repository: the add-on `latex` with its `sets/`.
    pub(crate) fn repository() -> Package {
        Package { id: "latex".into(), version: "test".into(), dir: Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("crates").join("shale-addon-latex").join("sets")) }
    }

    /// The list this thread's windows give the catalogue; none: the package of this repository.
    pub(crate) fn given() -> Vec<Package> {
        GIVEN.with(|g| g.borrow().clone()).unwrap_or_else(|| vec![repository()])
    }

    /// Give this thread's windows another list (`None`: the default again).
    pub(crate) fn set(list: Option<Vec<Package>>) {
        GIVEN.with(|g| *g.borrow_mut() = list);
    }
}
