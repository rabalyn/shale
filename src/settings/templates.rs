//! The Templates tab (TPL-046, CFG-071): the folder rules of the vault (add, change, remove a rule; the template is picked from the
//! list of the menus), the template problems that used to be a line at the end of the menus, and the hints that were dismissed for good.
//! The rules are the vault's own setting (`templates.folder_rules` in `.shale/settings.json`, TPL-040); the dismissed hints are of this
//! computer (`dismissed_hints` of the settings file).

use super::anchor::anchor;
use crate::app::ShaleApp;
use crate::clickable::{pointer, ComboBoxPointer};
use crate::i18n::{tr, tr_args};
use crate::templates::{self as tpl, examples, rules};
use crate::theme;
use crate::vault_state::FolderRule;
use eframe::egui::{self, Ui};

/// How a template is named in the lists: its menu text, and its id when that is another word.
fn label(id: &str, name: &str) -> String {
    if id == name {
        id.to_string()
    } else {
        format!("{name} ({id})")
    }
}

impl ShaleApp {
    pub(super) fn templates_tab(&mut self, ui: &mut Ui) -> bool {
        let Some(vault) = self.vault.as_ref() else {
            theme::hint(ui, "Open a vault first: the folder rules and the templates belong to a vault.");
            return false;
        };
        let list = tpl::cached(ui.ctx(), vault);
        let mut folders: Vec<String> = vault.folders.iter().map(|f| crate::vault::rel_to_string(f)).filter(|f| !f.is_empty()).collect();
        folders.sort();
        folders.dedup();
        let mut changed = self.template_rules_ui(ui, &list, &folders);
        changed |= self.template_examples_ui(ui);
        self.template_problems_ui(ui, &list);
        changed |= self.dismissed_hints_ui(ui);
        changed
    }

    /// The folder rules (TPL-040 to TPL-044): a folder and a template each.
    fn template_rules_ui(&mut self, ui: &mut Ui, list: &tpl::List, folders: &[String]) -> bool {
        theme::section(ui, "Folder rules");
        theme::hint(
            ui,
            "A note you make in a folder with Ctrl+N or New note starts from the template of that folder's rule. A rule also covers the folders inside it, and the rule of the nearest folder wins. A note you make from a template you choose, or by a capture, keeps its own template, and imported notes get none.",
        );
        let choices = rules::choices(list);
        let mut changed = false;
        let mut remove = None;
        let rule_rows = &mut self.vdata.settings.templates.folder_rules;
        let before: Vec<String> = rule_rows.iter().map(|r| rules::normalize(&r.folder)).collect();
        anchor(ui, "templates.folder_rules", |ui| {
            if rule_rows.is_empty() {
                theme::hint(ui, "No rules yet.");
            }
            for (i, rule) in rule_rows.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let shown = if rule.folder.trim().is_empty() { "(whole vault)".to_string() } else { rule.folder.clone() };
                    egui::ComboBox::from_id_salt(("templates-rule-folder", i)).selected_text(shown).width(220.0).show_pointer(ui, |ui| {
                        changed |= pointer(ui.selectable_value(&mut rule.folder, String::new(), "(whole vault)")).changed();
                        for f in folders {
                            changed |= pointer(ui.selectable_value(&mut rule.folder, f.clone(), f.as_str())).changed();
                        }
                    });
                    ui.label("gets");
                    let named = choices.iter().find(|c| c.0 == rule.template.trim()).map(|c| label(c.0, c.1));
                    let shown = named.unwrap_or_else(|| if rule.template.trim().is_empty() { "(choose a template)".to_string() } else { rule.template.clone() });
                    egui::ComboBox::from_id_salt(("templates-rule-template", i)).selected_text(shown).width(260.0).show_pointer(ui, |ui| {
                        for c in &choices {
                            changed |= pointer(ui.selectable_value(&mut rule.template, c.0.to_string(), label(c.0, c.1))).changed();
                        }
                    });
                    if pointer(ui.button("Remove")).on_hover_text("Delete this rule; notes in the folder start empty again").clicked() {
                        remove = Some(i);
                    }
                });
                let template = rule.template.trim();
                if template.is_empty() {
                    theme::hint(ui, "Choose a template: a rule without one does nothing.");
                } else if !rules::offered(list, template) {
                    theme::problem(ui, format!("Template not found: {template}. The rule does nothing until the template is back or you choose another."));
                }
                if !template.is_empty() && before[..i].contains(&rules::normalize(&rule.folder)) {
                    theme::hint(ui, "Another rule for this folder comes first, so this one is not used.");
                }
            }
            if pointer(ui.button("Add rule")).on_hover_text("A new rule for a folder of this vault").clicked() {
                rule_rows.push(FolderRule::default());
                changed = true;
            }
        });
        if let Some(i) = remove {
            self.vdata.settings.templates.folder_rules.remove(i);
            changed = true;
        }
        changed
    }

    /// "Add the example templates" (TPL-073): the missing example files below `templates/notes/`, and as a tick each the folder rules and the book.
    /// Returns whether the vault's settings changed.
    fn template_examples_ui(&mut self, ui: &mut Ui) -> bool {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return false };
        theme::section(ui, tr("templates-examples-title"));
        theme::hint(ui, tr("templates-examples-hint"));
        let ids = [egui::Id::unique("templates-examples-rules"), egui::Id::unique("templates-examples-book")];
        let mut ticks = ids.map(|id| ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false));
        let writable = self.vdata.settings_writable();
        let mut clicked = false;
        anchor(ui, "templates.examples", |ui| {
            ui.add_enabled_ui(writable, |ui| {
                pointer(ui.checkbox(&mut ticks[0], tr("templates-examples-rules")));
                pointer(ui.checkbox(&mut ticks[1], tr("templates-examples-book")));
            });
            clicked = pointer(ui.button(tr("templates-examples-button"))).clicked();
        });
        ui.data_mut(|d| {
            ids.iter().zip(ticks).for_each(|(id, on)| {
                d.insert_temp(*id, on);
            })
        });
        if !clicked {
            return false;
        }
        // the window only tries (SYNC-149): busy, nothing is made, the ticks stay and the message says why
        let Some(tree) = self.try_hold_sync_tree() else {
            self.toast(tr("templates-tree-busy"));
            return false;
        };
        let added = examples::add_to_vault(&tree, &root, &mut self.vdata.settings, ticks[0] && writable, ticks[1] && writable);
        // the settings are saved by the caller, which takes the lock itself: not while this hold is still there
        drop(tree);
        match added {
            Ok(a) => {
                let numbers = [("files", a.files.to_string()), ("skipped", a.skipped.to_string()), ("rules", a.rules.to_string()), ("book", usize::from(a.book).to_string())];
                let args: Vec<(&str, &str)> = numbers.iter().map(|(k, v)| (*k, v.as_str())).collect();
                self.toast(tr_args("templates-examples-done", &args));
                a.rules > 0 || a.book
            }
            Err(e) => {
                self.toast(tr_args("templates-examples-failed", &[("reason", &e.to_string())]));
                false
            }
        }
    }

    /// The templates that cannot be used or are used with something ignored (TPL-001, TPL-002), and the rules that name a missing one (TPL-044).
    fn template_problems_ui(&self, ui: &mut Ui, list: &tpl::List) {
        theme::section(ui, "Template problems");
        let missing = rules::missing(&self.vdata.settings.templates.folder_rules, list);
        anchor(ui, "templates.problems", |ui| {
            if list.problems.is_empty() && missing.is_empty() {
                theme::hint(ui, "No problems: every template file can be used.");
            }
            for p in &list.problems {
                let note = if p.usable { " (still offered)" } else { "" };
                theme::problem(ui, format!("{}: {}{note}", p.id, p.reason));
            }
            for r in &missing {
                let at = if r.folder.trim().is_empty() { "the whole vault".to_string() } else { r.folder.clone() };
                theme::problem(ui, format!("The rule for {at}: template not found: {}", r.template));
            }
        });
    }

    /// The hints dismissed for good (TPL-026): shown only when there is one; "Show again" lets the hint come back.
    fn dismissed_hints_ui(&mut self, ui: &mut Ui) -> bool {
        if self.cfg.dismissed_hints.is_empty() {
            return false;
        }
        theme::section(ui, "Dismissed hints");
        let mut show = None;
        anchor(ui, "templates.dismissed_hints", |ui| {
            for (i, id) in self.cfg.dismissed_hints.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(id.as_str());
                    if pointer(ui.button("Show again")).on_hover_text("The hint is offered again where it belongs").clicked() {
                        show = Some(i);
                    }
                });
            }
        });
        match show {
            Some(i) => {
                self.cfg.dismissed_hints.remove(i);
                true
            }
            None => false,
        }
    }
}
