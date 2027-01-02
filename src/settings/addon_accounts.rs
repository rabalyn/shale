//! The accounts of the add-ons on Settings → Add-ons (EXT-104, EXT-105): for each add-on whose manifest describes accounts, the
//! list with the last result of each sync, the form of an account drawn from the manifest's `account_schema` with the app's own
//! widgets (a text, a number, a switch, a secret in a password field, and a **list of records** as a small table with add and
//! remove), and the line that says which computer syncs. It draws and returns what was clicked; the window does it
//! (`app/addons.rs`).

use super::anchor::anchor;
use crate::addon_settings::shown_name;
use crate::clickable::ComboBoxPointer;
use crate::extension::accounts::form::{secret_fields, Form, RowState};
use crate::extension::accounts::model::{default_of, MAX_SYNC_HOURS};
use crate::extension::app::AddonAccounts;
use crate::i18n::tr;
use crate::logins::Login;
use crate::theme;
use eframe::egui::{self, RichText, Ui};
use serde_json::{json, Value};
use shale_source_protocol::{FieldKind, RowAction, SchemaField};

/// What a row says while its sync waits for another run of the add-on to end (EXT-412).
const WAITING_HINT: &str = "Waiting for this add-on to finish something else";

/// What the person did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// A new account of the add-on.
    Add(String),
    /// Edit account (add-on, account).
    Edit(String, String),
    Remove(String, String),
    SyncNow(String, String),
    CancelSync(String, String),
    /// The answer to "the first sync would fetch N items, go on?".
    Answer(String, String, bool),
    /// This computer is the one that syncs the add-on in the open vault (EXT-105).
    SyncHere(String),
    /// Sign in to the account: the add-on's sign-in steps are drawn as a dialog (EXT-012, EXT-090).
    SignIn(String, String),
    /// The button of a row of a list was pressed (EXT-104, ZAM-015): the id of the list field and the row.
    PressRow(String, usize),
    /// The button of an account action was pressed (EXT-104, #1101): the id of the manifest action.
    PressButton(String),
    /// "New login" beside the login field of the account form (EXT-194): the form of a new login opens.
    NewLogin,
    /// "Edit" beside the login field: the form of this login opens.
    EditLogin(String),
    Save,
    CancelForm,
}

/// What a list draws for its row action: the button of each row and what the last press said.
struct RowUi<'a> {
    action: &'a RowAction,
    /// What each row shows.
    states: Vec<RowState>,
    /// The row whose button was pressed in this frame.
    pressed: Option<usize>,
}

/// A number made from what a drag value holds: a whole number stays one.
fn number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        json!(v as i64)
    } else {
        json!(v)
    }
}

/// One field of a record or of the account with its widget; whether the person changed it. A `list` draws its table, a `secret`
/// is not here (it is typed in the secrets part of the form).
fn field(ui: &mut Ui, salt: &str, f: &SchemaField, value: &mut Value, row_ui: Option<&mut RowUi>, registry: &[Login], actions: &mut Vec<Action>) -> bool {
    let mut changed = false;
    match &f.kind {
        FieldKind::Text => {
            let mut text = value.as_str().unwrap_or_default().to_string();
            ui.horizontal(|ui| {
                ui.label(&f.label);
                if ui.add(egui::TextEdit::singleline(&mut text).id_salt((salt, &f.id))).changed() {
                    *value = Value::String(text);
                    changed = true;
                }
            });
        }
        FieldKind::Number => {
            let mut n = value.as_f64().unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(&f.label);
                if ui.add(egui::DragValue::new(&mut n)).changed() {
                    *value = number(n);
                    changed = true;
                }
            });
        }
        FieldKind::Checkbox => {
            let mut on = value.as_bool().unwrap_or_default();
            if crate::clickable::pointer(ui.checkbox(&mut on, &f.label)).changed() {
                *value = Value::Bool(on);
                changed = true;
            }
        }
        FieldKind::List => changed |= list(ui, salt, f, value, row_ui),
        FieldKind::Login => changed |= login_picker(ui, salt, f, value, registry, actions),
        // (a secret is typed apart, a password and an unknown kind never pass the manifest's checks)
        _ => {}
    }
    if let Some(h) = &f.help {
        theme::hint(ui, h);
    }
    changed
}

/// A field of the kind `login` (EXT-194): a choice among the logins of the registry, with a button for a new login and one to edit the chosen one. The
/// value is the login's id; the account is made from the login's address and credentials, and the add-on never gets the password.
fn login_picker(ui: &mut Ui, salt: &str, f: &SchemaField, value: &mut Value, registry: &[Login], actions: &mut Vec<Action>) -> bool {
    let mut changed = false;
    let chosen = value.as_str().unwrap_or_default().to_string();
    let shown = crate::logins::find(registry, &chosen).map_or_else(|| tr("login-field-none"), |l| l.name.clone());
    ui.horizontal(|ui| {
        ui.label(&f.label);
        egui::ComboBox::from_id_salt((salt, &f.id, "login")).selected_text(shown).show_pointer(ui, |ui| {
            for l in registry {
                if ui.selectable_label(l.id == chosen, &l.name).clicked() && l.id != chosen {
                    *value = Value::String(l.id.clone());
                    changed = true;
                }
            }
        });
        if crate::clickable::pointer(ui.small_button(tr("login-field-new"))).clicked() {
            actions.push(Action::NewLogin);
        }
        if crate::logins::find(registry, &chosen).is_some() && crate::clickable::pointer(ui.small_button(tr("login-field-edit"))).clicked() {
            actions.push(Action::EditLogin(chosen.clone()));
        }
    });
    changed
}

/// A list of records as a table: a row for each record with a box for each column and a button to remove it, and a button to
/// add one (not beyond `max_records`). With a row action each row has its button (a spinner while it is asked), and what it said is
/// written under the table, one line for each row it was pressed for.
fn list(ui: &mut Ui, salt: &str, f: &SchemaField, value: &mut Value, mut row_ui: Option<&mut RowUi>) -> bool {
    let mut changed = false;
    if !value.is_array() {
        *value = json!([]);
    }
    let Value::Array(rows) = value else { return false };
    ui.label(&f.label);
    let action_width = row_ui.as_ref().map_or(0.0, |row| {
        let label = egui::WidgetText::from(&row.action.label).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button);
        let spacing = ui.spacing();
        label.size().x + 2.0 * spacing.button_padding.x + 2.0 * spacing.item_spacing.x + spacing.interact_size.y
    });
    let width = text_cell_width(ui.available_width() - action_width, &f.fields);
    let mut remove = None;
    let extra = usize::from(row_ui.is_some());
    egui::Grid::new((salt, &f.id, "list")).num_columns(f.fields.len() + 1 + extra).striped(true).show(ui, |ui| {
        for c in &f.fields {
            theme::hint(ui, &c.label);
        }
        ui.label("");
        if extra == 1 {
            ui.label("");
        }
        ui.end_row();
        for (i, row) in rows.iter_mut().enumerate() {
            if !row.is_object() {
                *row = json!({});
            }
            let Value::Object(record) = row else { continue };
            for c in &f.fields {
                let cell = record.entry(c.id.clone()).or_insert_with(|| default_of(c));
                let salt = format!("{salt}.{}.{i}", f.id);
                changed |= cell_widget(ui, &salt, c, cell, width);
            }
            if crate::clickable::pointer(ui.small_button("Remove entry")).clicked() {
                remove = Some(i);
            }
            if let Some(r) = row_ui.as_deref_mut() {
                ui.horizontal(|ui| {
                    let running = r.states.get(i) == Some(&RowState::Running);
                    let button = ui.add_enabled(!running, egui::Button::new(&r.action.label).small());
                    if crate::clickable::pointer(button).clicked() {
                        r.pressed = Some(i);
                    }
                    if running {
                        ui.add(crate::spinner::Spinner::new());
                    }
                });
            }
            ui.end_row();
        }
    });
    if let Some(r) = row_ui.as_deref() {
        for (i, state) in r.states.iter().enumerate() {
            let RowState::Said(said) = state else { continue };
            let name = rows.get(i).and_then(|row| f.fields.first().and_then(|c| row.get(&c.id))).and_then(Value::as_str).filter(|n| !n.trim().is_empty()).map_or_else(|| format!("Entry {}", i + 1), str::to_string);
            match said {
                Ok(text) => theme::hint(ui, format!("{name}: {text}")),
                Err(why) => theme::problem(ui, format!("{name}: {why}")),
            };
        }
    }
    if let Some(i) = remove {
        rows.remove(i);
        changed = true;
    }
    let full = f.max_records.is_some_and(|m| rows.len() as u64 >= u64::from(m));
    if ui.add_enabled(!full, egui::Button::new("Add entry")).clicked() {
        let record: serde_json::Map<String, Value> = f.fields.iter().map(|c| (c.id.clone(), default_of(c))).collect();
        rows.push(Value::Object(record));
        changed = true;
    }
    changed
}

/// The narrowest a text box of a table is drawn, so that what is typed in it stays readable (EXT-104).
pub(super) const MIN_CELL_WIDTH: f32 = 100.0;
/// The widest a text box of a table is drawn, however wide the window.
const MAX_CELL_WIDTH: f32 = 420.0;

/// The width of each text box of a table with these `columns` in a space of `available` points: what the other columns
/// and the remove button leave, shared by the text columns, between `MIN_CELL_WIDTH` and `MAX_CELL_WIDTH`.
fn text_cell_width(available: f32, columns: &[SchemaField]) -> f32 {
    let texts = columns.iter().filter(|c| matches!(c.kind, FieldKind::Text)).count();
    let others = (columns.len() - texts) as f32;
    let left = available - 120.0 - 60.0 * others - 12.0 * columns.len() as f32;
    (left / texts.max(1) as f32).clamp(MIN_CELL_WIDTH, MAX_CELL_WIDTH)
}

/// A cell of a record: the widget alone, its label is the column's heading; a text box is `width` points wide.
fn cell_widget(ui: &mut Ui, salt: &str, c: &SchemaField, value: &mut Value, width: f32) -> bool {
    let mut changed = false;
    match &c.kind {
        FieldKind::Text => {
            let mut text = value.as_str().unwrap_or_default().to_string();
            // (sized, not just `desired_width`: in a grid a box is as wide as its column was, which the heading made a few letters wide)
            let height = ui.spacing().interact_size.y;
            if ui.add_sized([width, height], egui::TextEdit::singleline(&mut text).id_salt((salt, &c.id))).changed() {
                *value = Value::String(text);
                changed = true;
            }
        }
        FieldKind::Number => {
            let mut n = value.as_f64().unwrap_or_default();
            if ui.add(egui::DragValue::new(&mut n)).changed() {
                *value = number(n);
                changed = true;
            }
        }
        FieldKind::Checkbox => {
            let mut on = value.as_bool().unwrap_or_default();
            if crate::clickable::pointer(ui.checkbox(&mut on, "")).changed() {
                *value = Value::Bool(on);
                changed = true;
            }
        }
        _ => {}
    }
    changed
}

/// The form of an account: the host's fields, the secrets, the schema's fields, and Save and Cancel.
fn form_ui(ui: &mut Ui, f: &mut Form, manifest: &shale_source_protocol::Manifest, registry: &[Login], actions: &mut Vec<Action>) {
    theme::section(ui, if f.editing { "Edit the account" } else { "New account" });
    let id = f.addon.clone();
    ui.horizontal(|ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut f.account.name).id_salt(("addon-account", &id, "name")));
    });
    // an account that names a login has the login's address (EXT-194)
    if !manifest.account_schema.iter().flat_map(|s| &s.fields).any(|sf| sf.kind == FieldKind::Login) {
        ui.horizontal(|ui| {
            ui.label("Address");
            ui.add(egui::TextEdit::singleline(&mut f.account.url).id_salt(("addon-account", &id, "url")).hint_text("https://…"));
        });
    }
    // (an add-on that only answers keeps no notes and is never synced, EXT-456)
    if manifest.syncs_accounts() {
        sync_ui(ui, f, &id);
    }
    secrets_ui(ui, f, manifest);
    let schema = manifest.account_schema.clone().unwrap_or_default();
    let salt = format!("addon-account-{id}");
    for sf in schema.fields.iter().filter(|sf| sf.kind != FieldKind::Secret) {
        let mut value = f.account.values.get(&sf.id).cloned().unwrap_or_else(|| default_of(sf));
        let mut row_ui = sf.row_action.as_ref().filter(|_| sf.kind == FieldKind::List).map(|action| {
            let rows = value.as_array().map_or(0, Vec::len);
            let states = (0..rows).map(|i| f.row_state(&sf.id, i, f.asked(action, &sf.id, i).as_ref())).collect();
            RowUi { action, states, pressed: None }
        });
        if field(ui, &salt, sf, &mut value, row_ui.as_mut(), registry, actions) {
            f.account.values.insert(sf.id.clone(), value);
        } else {
            f.account.values.entry(sf.id.clone()).or_insert(value);
        }
        if let Some(row) = row_ui.and_then(|r| r.pressed) {
            actions.push(Action::PressRow(sf.id.clone(), row));
        }
        ui.add_space(theme::ITEM_GAP);
    }
    account_actions(ui, f, manifest, actions);
    if let Some(p) = &f.problem {
        theme::problem(ui, p);
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(!f.busy(), egui::Button::new("Save")).clicked() {
            actions.push(Action::Save);
        }
        if crate::clickable::pointer(ui.button("Cancel")).clicked() {
            actions.push(Action::CancelForm);
        }
        if f.busy() {
            ui.add(crate::spinner::Spinner::new());
        }
    });
}

/// Where the notes of an account go and when they are fetched.
fn sync_ui(ui: &mut Ui, f: &mut Form, id: &str) {
    ui.horizontal(|ui| {
        ui.label("Folder");
        ui.add(egui::TextEdit::singleline(&mut f.account.folder).id_salt(("addon-account", id, "folder")).hint_text("empty: the add-on's own"));
    });
    theme::hint(ui, "The folder is below the addons folder of the vault.");
    crate::clickable::pointer(ui.checkbox(&mut f.account.sync_on_start, "Sync when Shale starts"));
    ui.horizontal(|ui| {
        ui.label("Sync every");
        ui.add(egui::DragValue::new(&mut f.account.sync_hours).range(0..=MAX_SYNC_HOURS));
        ui.label("hours (0: not regularly)");
    });
}

/// The secrets of an account, each with what the manifest says about it (EXT-104) and where the host keeps it.
fn secrets_ui(ui: &mut Ui, f: &mut Form, manifest: &shale_source_protocol::Manifest) {
    for s in secret_fields(manifest) {
        ui.horizontal(|ui| {
            ui.label(&s.label);
            let hint = if f.editing { "empty: keep the stored one" } else { "" };
            crate::secrets::password_edit(ui, f.secrets.entry(s.id.clone()).or_default(), hint, 260.0);
        });
        if let Some(help) = manifest.account_schema.iter().flat_map(|a| &a.fields).find(|a| a.id == s.id).and_then(|a| a.help.as_deref()) {
            theme::hint(ui, help);
        }
        theme::hint(ui, "It is kept in the system keyring and never shown to the add-on.");
    }
}

/// The buttons of the manifest's account actions (EXT-104, #1101, EXT-390): each makes its call in the background (a spinner beside it, no second press while it
/// runs) from the account as the form holds it, with the secret typed or the stored one, and what it said is written under the buttons; a new account has them too.
fn account_actions(ui: &mut Ui, f: &Form, manifest: &shale_source_protocol::Manifest, actions: &mut Vec<Action>) {
    let buttons: Vec<_> = manifest.actions.iter().filter(|a| a.account).collect();
    if buttons.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        for a in &buttons {
            let running = f.action_state(&a.id) == RowState::Running;
            let button = ui.add_enabled(!running, egui::Button::new(&a.label));
            if crate::clickable::pointer(button).clicked() {
                actions.push(Action::PressButton(a.id.clone()));
            }
            if running {
                ui.add(crate::spinner::Spinner::new());
            }
        }
    });
    for a in &buttons {
        let RowState::Said(said) = f.action_state(&a.id) else { continue };
        match said {
            Ok(text) => theme::hint(ui, format!("{}: {text}", a.label)),
            Err(why) => theme::problem(ui, format!("{}: {why}", a.label)),
        };
    }
}

/// The anchor of the accounts of add-on `id` on its page.
pub fn anchor_of(id: &str) -> String {
    format!("addon-accounts.{id}")
}

/// What the button **Remove** of an account says: an add-on that never syncs has written no notes (EXT-456).
fn removal_text(manifest: &shale_source_protocol::Manifest) -> &'static str {
    if manifest.syncs_accounts() {
        "Its notes stay in the vault; its stored secrets are removed"
    } else {
        "Its stored key is removed"
    }
}

/// Draws the accounts of every add-on in `views`, and the form when there is one; what the person did.
pub fn show(ui: &mut Ui, views: &[AddonAccounts], mut form: Option<&mut Form>, registry: &[Login]) -> Vec<Action> {
    let mut actions = Vec::new();
    for v in views {
        // (the add-on's own name where its manifest has one, EXT-232)
        let name = shown_name(v.manifest.name.as_deref(), &v.id);
        theme::section(ui, format!("Accounts of {name}"));
        // (the search finds the accounts of each add-on by a row of its own, `addon_page::extras`, which names this anchor)
        anchor(ui, &anchor_of(&v.id), |ui| {
            // a chat add-on keeps its accounts in the chat, not in the settings this section reads and writes: no list and no form for them (EXT-284)
            if v.chat {
                theme::hint(ui, format!("The accounts of {name} are managed by the chat, not here."));
                return;
            }
            if v.rows.is_empty() {
                theme::hint(ui, format!("No {name} account yet."));
            }
            for r in &v.rows {
                let a = &r.account;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&a.name).strong());
                    // (an account that names a login shows the login's address, EXT-194)
                    ui.label(RichText::new(crate::extension::accounts::logins::resolve(a, registry).url).color(theme::palette().muted));
                    if crate::clickable::pointer(ui.small_button("Edit")).clicked() {
                        actions.push(Action::Edit(v.id.clone(), a.id.clone()));
                    }
                    if v.manifest.capabilities.oauth && crate::clickable::pointer(ui.small_button("Sign in")).on_hover_text("Sign in through the add-on's steps").clicked() {
                        actions.push(Action::SignIn(v.id.clone(), a.id.clone()));
                    }
                    if crate::clickable::pointer(ui.small_button("Remove")).on_hover_text(removal_text(&v.manifest)).clicked() {
                        actions.push(Action::Remove(v.id.clone(), a.id.clone()));
                    }
                    if r.syncing || r.waiting {
                        if crate::clickable::pointer(ui.small_button("Cancel sync")).clicked() {
                            actions.push(Action::CancelSync(v.id.clone(), a.id.clone()));
                        }
                    } else if v.here.is_some() && crate::clickable::pointer(ui.small_button("Sync now")).clicked() {
                        actions.push(Action::SyncNow(v.id.clone(), a.id.clone()));
                    }
                });
                if r.syncing {
                    theme::hint(ui, "Syncing…");
                }
                if r.waiting {
                    theme::hint(ui, WAITING_HINT);
                }
                if let Some(result) = &r.result {
                    theme::hint(ui, result);
                }
                if let Some(ask) = &r.ask {
                    ui.horizontal_wrapped(|ui| {
                        theme::problem(ui, format!("This sync would fetch {} {}. Go on?", ask.count, ask.what.as_deref().unwrap_or("items")));
                        if crate::clickable::pointer(ui.button("Fetch them")).clicked() {
                            actions.push(Action::Answer(v.id.clone(), a.id.clone(), true));
                        }
                        if crate::clickable::pointer(ui.button("Not now")).clicked() {
                            actions.push(Action::Answer(v.id.clone(), a.id.clone(), false));
                        }
                    });
                }
            }
            match v.here {
                Some(true) if !v.rows.is_empty() => {
                    theme::hint(ui, format!("This computer syncs {name} in this vault."));
                }
                Some(false) if !v.rows.is_empty() => {
                    ui.horizontal_wrapped(|ui| {
                        theme::hint(ui, format!("Another computer syncs {name} in this vault, or none does yet."));
                        if crate::clickable::pointer(ui.small_button("Sync on this computer")).clicked() {
                            actions.push(Action::SyncHere(v.id.clone()));
                        }
                    });
                }
                _ => {}
            }
            if crate::clickable::pointer(ui.button("Add account")).clicked() {
                actions.push(Action::Add(v.id.clone()));
            }
        });
        if let Some(f) = form.as_deref_mut().filter(|f| f.addon == v.id) {
            form_ui(ui, f, &v.manifest, registry, &mut actions);
        }
        ui.add_space(theme::ITEM_GAP);
    }
    actions
}
