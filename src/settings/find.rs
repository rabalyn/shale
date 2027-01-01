//! The search field at the top of the Settings dialog (CFG-072, CFG-073): typing lists the
//! settings and key actions that fit (`registry::search`), ↓ / ↑ move through the list, Enter or
//! a click goes to the setting: its tab is shown, the page scrolls to it and a box pulses around
//! it (`anchor`). Ctrl+F, or `/` while no text field has the keyboard, focuses the field.

use super::addon_tabs::AddonKey;
use super::anchor;
use super::registry::{self, Hit};
use super::SettingsTab;
use crate::keys::Keymap;
use crate::keys_ui::KeyDialog;
use crate::picker::ListKeys;
use crate::theme;
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Event, Id, Key, Modifiers, Popup, PopupCloseBehavior, RichText, TextFormat, Ui};

/// How many results the list shows before it scrolls.
const VISIBLE_ROWS: f32 = 9.0;

/// The state of the field and its list of results.
#[derive(Default)]
pub struct Find {
    /// The add-ons whose pages are not listed: their settings are not found (EXT-234).
    pub(super) absent: Vec<AddonKey>,
    query: String,
    /// The result the keys are on.
    sel: usize,
    /// The list is shown.
    open: bool,
    /// The field takes the keyboard in the next frame.
    focus: bool,
    /// An anchor to jump to when the dialog is drawn: a section of an add-on's page that was asked for from outside (EXT-235).
    pending: Option<String>,
    /// A line for the Add-ons page: the add-on that was asked for is not installed (EXT-235).
    note: Option<String>,
}

fn field_id() -> Id {
    Id::unique("settings-find-field")
}

/// Take Ctrl+F, and `/` when no text field has the keyboard: they mean "search" (the text of a
/// `/` that was typed is taken with it). Returns whether one was pressed.
pub fn take_search_keys(ui: &Ui) -> bool {
    let typing = crate::clickable::canvas_focus::typing(ui.ctx());
    ui.input_mut(|i| {
        let ctrl_f = i.consume_key(Modifiers::COMMAND, Key::F);
        let slash = !typing && i.consume_key(Modifiers::NONE, Key::Slash);
        if slash {
            i.events.retain(|e| !matches!(e, Event::Text(t) if t == "/"));
        }
        ctrl_f || slash
    })
}

/// Esc in a text field takes its focus away unless the field says it wants the key. The fields of
/// the dialog do: Esc is theirs first (it closes the list, or clears the text) and the dialog's
/// after. Call it after the field is added, as the field sets its own filter.
pub fn keep_focus_on_esc(ctx: &egui::Context, id: Id) {
    ctx.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { escape: true, horizontal_arrows: true, vertical_arrows: true, tab: false }));
}

impl Find {
    /// Jump to the anchor `id` as soon as the dialog is drawn (the page of the tab shows it, then the box pulses).
    pub fn go_to(&mut self, id: String) {
        self.pending = Some(id);
    }

    /// Say `text` on the Add-ons page when the dialog is drawn.
    pub fn say(&mut self, text: String) {
        self.note = Some(text);
    }

    /// Hands what `go_to` and `say` kept to the page: the jump starts, the line is shown by the Add-ons page.
    pub fn start_pending(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.pending.take() {
            anchor::start(ctx, &id);
        }
        if let Some(text) = self.note.take() {
            super::addon_page::set_note(ctx, text);
        }
    }

    #[cfg(test)]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The field and, below it while there is a query, the list of results. A result that is picked
    /// shows its tab (`tab`) and starts the jump to its setting. `locked`: a binding is being
    /// recorded or asked about, and the keys belong to that.
    pub fn show(&mut self, ui: &mut Ui, keymap: &Keymap, tab: &mut SettingsTab, keys: &mut KeyDialog, locked: bool, extras: &[registry::Extra]) {
        let ctx = ui.ctx().clone();
        let absent = self.absent.clone();
        if !locked && *tab != SettingsTab::Keybindings && take_search_keys(ui) {
            self.focus = true;
        }
        let focused = ctx.memory(|m| m.has_focus(field_id()));
        // the settings on the page of an add-on that is not installed are not found: there is no page (EXT-234)
        let search = |query: &str| {
            let mut hits = registry::search(query, keymap, extras);
            hits.retain(|h| !matches!(h.tab, SettingsTab::Addon(key) if absent.contains(&key)));
            hits
        };
        let mut hits = search(&self.query);
        self.sel = self.sel.min(hits.len().saturating_sub(1));
        // the keys of the list are taken before the field sees them
        let (mut picked, mut moved) = (None, false);
        if !locked {
            if self.open {
                let list = ListKeys::take(ui, keymap);
                let before = self.sel;
                list.select(&mut self.sel, hits.len());
                moved = self.sel != before;
                if list.enter {
                    picked = hits.get(self.sel).cloned();
                }
                if list.esc {
                    self.open = false;
                }
            } else if focused && !self.query.trim().is_empty() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                self.open = true;
            }
        }
        let field = ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.query).id(field_id()).hint_text("Search all settings and keys…  (Ctrl+F)").desired_width(f32::INFINITY));
        keep_focus_on_esc(&ctx, field_id());
        if std::mem::take(&mut self.focus) {
            field.request_focus();
        }
        if field.changed() {
            self.sel = 0;
            self.open = true;
            hits = search(&self.query);
        }
        let mut open = self.open && !locked && !self.query.trim().is_empty();
        let mut sel = self.sel;
        let hint = ListKeys::hint(keymap);
        Popup::from_response(&field).id(Id::unique("settings-find-popup")).open_bool(&mut open).close_behavior(PopupCloseBehavior::CloseOnClickOutside).width(field.rect.width()).show(|ui| {
            ui.set_min_width(field.rect.width() - 2.0 * ui.spacing().window_margin.leftf());
            if hits.is_empty() {
                ui.label(RichText::new("No setting matches").color(theme::palette().muted));
            }
            let row_h = ui.text_style_height(&egui::TextStyle::Button) + ui.spacing().item_spacing.y + ui.spacing().button_padding.y * 2.0;
            egui::ScrollArea::vertical().id_salt("settings-find-list").max_height(row_h * VISIBLE_ROWS).auto_shrink([false, true]).show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    for (i, hit) in hits.iter().enumerate() {
                        let row = ui.add(egui::Button::selectable(i == sel, row_label(ui, hit)).right_text(RichText::new(hit.tab.label()).color(theme::palette().muted)));
                        if moved && i == sel {
                            row.scroll_to_me(None);
                        }
                        if row.clicked() {
                            picked = Some(hit.clone());
                        } else if row.hovered() && ui.input(|inp| inp.pointer.delta() != egui::Vec2::ZERO) {
                            sel = i;
                        }
                    }
                });
            });
            if !hint.is_empty() {
                theme::hint(ui, hint.clone());
            }
        });
        self.sel = sel;
        // a click in the field is outside the list, but it is where the person is typing
        self.open = open || field.clicked() || (field.gained_focus() && !self.query.trim().is_empty());
        if focused && !field.has_focus() && !ctx.input(|i| i.pointer.any_down()) {
            // the keyboard went elsewhere (Tab), not to a click on the list
            self.open = false;
        }
        if let Some(hit) = picked {
            self.pick(&ctx, &hit, tab, keys, keymap);
        }
    }

    /// Go to a result: show its tab, scroll to it and pulse a box around it.
    pub fn pick(&mut self, ctx: &egui::Context, hit: &Hit, tab: &mut SettingsTab, keys: &mut KeyDialog, keymap: &Keymap) {
        *tab = hit.tab;
        if let Some(action) = hit.action {
            keys.reveal(action, keymap);
        }
        anchor::start(ctx, &hit.id);
        self.open = false;
    }
}

/// The name of a result, and for an action the keys it is bound to.
fn row_label(ui: &Ui, hit: &Hit) -> LayoutJob {
    let mut job = LayoutJob::default();
    let font = egui::TextStyle::Button.resolve(ui.style());
    let plain = TextFormat { font_id: font.clone(), color: ui.visuals().text_color(), ..Default::default() };
    job.append(&hit.label, 0.0, plain);
    if let Some(keys) = &hit.keys {
        job.append(&format!("   {keys}"), 0.0, TextFormat { font_id: font, color: theme::palette().accent, ..Default::default() });
    }
    job
}
