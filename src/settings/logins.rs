//! The logins of Settings → Add-ons (EXT-194): the list of the registry, the form of one login, and the buttons. A login is a server and a user name that
//! more than one add-on can use; the password is typed into a password field and kept in the system keyring, and no add-on is ever told it. It draws and
//! returns what was clicked; the window does it (`app/addons.rs`).

use crate::extension::accounts::login_form::LoginForm;
use crate::i18n::tr;
use crate::logins::Login;
use crate::theme;
use eframe::egui::{self, RichText, Ui};

/// What the person did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    New,
    Edit(String),
    Remove(String),
    Save,
    Cancel,
}

/// The form of a login: name, address, user name, password, and Save and Cancel.
fn form_ui(ui: &mut Ui, f: &mut LoginForm, actions: &mut Vec<Action>) {
    theme::section(ui, if f.editing { tr("settings-logins-form-edit") } else { tr("settings-logins-form-new") });
    ui.horizontal(|ui| {
        ui.label(tr("settings-logins-name"));
        ui.add(egui::TextEdit::singleline(&mut f.login.name).id_salt(("login-form", "name")));
    });
    ui.horizontal(|ui| {
        ui.label(tr("settings-logins-address"));
        ui.add(egui::TextEdit::singleline(&mut f.login.url).id_salt(("login-form", "url")).hint_text("https://…"));
    });
    ui.horizontal(|ui| {
        ui.label(tr("settings-logins-user"));
        ui.add(egui::TextEdit::singleline(&mut f.login.user).id_salt(("login-form", "user")));
    });
    ui.horizontal(|ui| {
        ui.label(tr("settings-logins-password"));
        let hint = if f.editing { tr("settings-logins-password-keep") } else { String::new() };
        crate::secrets::password_edit(ui, &mut f.password, &hint, 260.0);
    });
    theme::hint(ui, tr("settings-logins-keyring-note"));
    if let Some(p) = &f.problem {
        theme::problem(ui, p);
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(!f.busy(), egui::Button::new(tr("settings-logins-save"))).clicked() {
            actions.push(Action::Save);
        }
        if crate::clickable::pointer(ui.button(tr("settings-logins-cancel"))).clicked() {
            actions.push(Action::Cancel);
        }
        if f.busy() {
            ui.spinner();
        }
    });
}

/// Draws the logins and the form when there is one; what the person did.
pub fn show(ui: &mut Ui, registry: &[Login], form: Option<&mut LoginForm>) -> Vec<Action> {
    let mut actions = Vec::new();
    theme::section(ui, tr("settings-logins-title"));
    theme::hint(ui, tr("settings-logins-intro"));
    if registry.is_empty() {
        theme::hint(ui, tr("settings-logins-none"));
    }
    for l in registry {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&l.name).strong());
            ui.label(RichText::new(if l.user.is_empty() { l.url.clone() } else { format!("{} · {}", l.user, l.url) }).color(theme::palette().muted));
            if crate::clickable::pointer(ui.small_button(tr("settings-logins-edit"))).clicked() {
                actions.push(Action::Edit(l.id.clone()));
            }
            if crate::clickable::pointer(ui.small_button(tr("settings-logins-remove"))).clicked() {
                actions.push(Action::Remove(l.id.clone()));
            }
        });
    }
    if crate::clickable::pointer(ui.button(tr("settings-logins-new"))).clicked() {
        actions.push(Action::New);
    }
    if let Some(f) = form {
        form_ui(ui, f, &mut actions);
    }
    ui.add_space(theme::ITEM_GAP);
    actions
}
