//! The form of an action, and of a compose form (EXT-013, EXT-059): the manifest declares an action with a schema of its
//! parameters; the host draws the form from the schema (`services::actions::Form`), refuses a value that does not fit before the
//! add-on is called, asks the person to confirm a destructive action itself, sends `invoke`, keeps the undo token an undoable
//! action's result carries and offers Undo. The form is drawn inline in the detail of a view ([`show`]) and is the state
//! [`ActionForm`] of the window; what the person pressed is an [`Outcome`], which [`ShaleApp::addon_form_apply`] carries out.

use super::{AddonUi, What};
use crate::app::ShaleApp;
use crate::clickable::ComboBoxPointer;
use crate::extension::services::actions::{self, FieldType, Form, FormField};
use crate::extension::services::index::ItemRef;
use crate::extension::services::panels::COMPOSE_ACTION;
use crate::theme;
use eframe::egui::{self, Ui};
use serde_json::{json, Map, Value};
use shale_source_protocol::Action;

/// An action being filled in.
pub struct ActionForm {
    pub(crate) addon: String,
    account: String,
    action: Action,
    /// The ids of the items it is for (none for a compose form).
    items: Vec<String>,
    form: Form,
    /// What is typed or chosen, by field: text as text (a number is checked when it is sent), a switch as a flag.
    pub(crate) values: Map<String, Value>,
    pub(crate) problems: Vec<String>,
    /// The host's question when the action is destructive and its answer is awaited.
    pub(crate) confirm: Option<String>,
}

impl ActionForm {
    pub(crate) fn new(addon: &str, account: String, action: Action, items: Vec<String>, form: Form) -> ActionForm {
        let values = form.fields.iter().filter_map(|f| f.default.clone().map(|d| (f.id.clone(), d))).collect();
        ActionForm { addon: addon.to_string(), account, action, items, form, values, problems: Vec::new(), confirm: None }
    }
}

/// What the person pressed in a form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Send: the values are checked, and a destructive action is asked about first.
    Send,
    /// The answer yes to the host's question.
    Confirmed,
    Cancel,
}

fn field(ui: &mut Ui, salt: &str, f: &FormField, values: &mut Map<String, Value>) {
    let label = if f.required { format!("{} *", f.label) } else { f.label.clone() };
    match &f.kind {
        FieldType::Boolean => {
            let mut on = values.get(&f.id).and_then(Value::as_bool).unwrap_or(false);
            if crate::clickable::pointer(ui.checkbox(&mut on, &label)).changed() {
                values.insert(f.id.clone(), json!(on));
            }
        }
        FieldType::Choice(options) => {
            let current = values.get(&f.id).and_then(Value::as_str).unwrap_or("").to_string();
            ui.horizontal(|ui| {
                ui.label(&label);
                egui::ComboBox::from_id_salt((salt, &f.id)).selected_text(if current.is_empty() { "Choose".to_string() } else { current.clone() }).show_pointer(ui, |ui| {
                    for o in options {
                        if ui.selectable_label(current == *o, o).clicked() {
                            values.insert(f.id.clone(), json!(o));
                        }
                    }
                });
            });
        }
        FieldType::Text | FieldType::Number | FieldType::Integer => {
            let mut text = match values.get(&f.id) {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            ui.horizontal(|ui| {
                ui.label(&label);
                if ui.add(egui::TextEdit::singleline(&mut text).id_salt((salt, &f.id))).changed() {
                    values.insert(f.id.clone(), Value::String(text));
                }
            });
        }
    }
}

/// Draws the form (or the host's question about a destructive action); what the person pressed.
pub fn show(ui: &mut Ui, form: &mut ActionForm) -> Option<Outcome> {
    let mut out = None;
    theme::section(ui, form.action.label.clone());
    if let Some(question) = &form.confirm {
        theme::paragraph(ui, question);
        ui.horizontal(|ui| {
            if crate::clickable::pointer(ui.button("Yes")).clicked() {
                out = Some(Outcome::Confirmed);
            }
            if crate::clickable::pointer(ui.button("No")).clicked() {
                out = Some(Outcome::Cancel);
            }
        });
        return out;
    }
    let salt = format!("{}/{}", form.addon, form.action.id);
    for f in &form.form.fields {
        field(ui, &salt, f, &mut form.values);
    }
    for p in &form.problems {
        theme::problem(ui, p);
    }
    ui.horizontal(|ui| {
        if crate::clickable::pointer(ui.button("Send")).clicked() {
            out = Some(Outcome::Send);
        }
        if crate::clickable::pointer(ui.button("Cancel")).clicked() {
            out = Some(Outcome::Cancel);
        }
    });
    out
}

impl AddonUi {
    /// The form being filled in, if there is one.
    #[cfg(test)]
    pub(crate) fn form(&self) -> Option<&ActionForm> {
        self.action.as_ref()
    }
}

impl ShaleApp {
    /// Starts the action of the manifest `action` on `item` (none: a compose form, for no item): its form is drawn, or an action
    /// with nothing to fill in is sent at once, a destructive one after the host's question (EXT-013, EXT-059).
    pub(crate) fn addon_action_begin(&mut self, ctx: &egui::Context, addon: &str, action: Action, item: Option<ItemRef>) {
        let form = match actions::form_of(&action) {
            Ok(f) => f,
            Err(why) => {
                self.toast(why);
                return;
            }
        };
        let (account, items) = match item {
            Some(i) => (i.account, vec![i.id]),
            None => (self.addon_account(addon), Vec::new()),
        };
        let blank = form.fields.is_empty();
        self.addon_ui.action = Some(ActionForm::new(addon, account, action, items, form));
        if blank {
            self.addon_form_apply(ctx, Outcome::Send);
        }
    }

    /// Starts the compose form of the add-on: the action it declares as `compose` (EXT-013).
    pub(crate) fn addon_compose_begin(&mut self, ctx: &egui::Context, addon: &str) {
        match self.addons_app.actions_of(addon).iter().find(|a| a.id == COMPOSE_ACTION).cloned() {
            Some(action) => self.addon_action_begin(ctx, addon, action, None),
            None => self.toast(format!("{} has no form to write with.", crate::extension::app::page::name_of(addon))),
        }
    }

    /// What the person pressed in the form (EXT-059): the values are checked and refused in words, a destructive action is asked
    /// about first, and only then is the add-on called.
    pub(crate) fn addon_form_apply(&mut self, ctx: &egui::Context, outcome: Outcome) {
        let Some(mut form) = self.addon_ui.action.take() else { return };
        if outcome == Outcome::Cancel {
            return;
        }
        let prepared = match actions::prepare(&form.account, &form.action, &form.items, &Value::Object(form.values.clone())) {
            Ok(p) => p,
            Err(problems) => {
                form.problems = problems;
                form.confirm = None;
                self.addon_ui.action = Some(form);
                return;
            }
        };
        form.problems.clear();
        if let (Some(question), false) = (&prepared.confirm, outcome == Outcome::Confirmed) {
            form.confirm = Some(question.clone());
            self.addon_ui.action = Some(form);
            return;
        }
        let sent = prepared.send(outcome == Outcome::Confirmed).and_then(|params| self.addon_invoke(ctx, &form.addon, &params));
        match sent {
            Ok(pending) => self.addon_ui.wait_for(&form.addon, What::Action { account: form.account, action: form.action }, pending),
            Err(why) => {
                form.problems = vec![why];
                form.confirm = None;
                self.addon_ui.action = Some(form);
            }
        }
    }

    /// Undoes what the add-on's last undoable action did (EXT-059): the add-on is invoked with the token it gave.
    pub(crate) fn addon_undo(&mut self, ctx: &egui::Context, addon: &str) {
        let Some(log) = self.addon_ui.undo.get_mut(addon) else { return };
        let label = log.next_label().unwrap_or_default().to_string();
        let Some(params) = log.undo() else { return };
        match self.addon_invoke(ctx, addon, &params) {
            Ok(pending) => self.addon_ui.wait_for(addon, What::Undo(label), pending),
            Err(why) => self.toast(format!("Undoing {label} did not work: {why}")),
        }
    }
}
