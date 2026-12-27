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
    // where the password is kept, and the swap warning when it could not be locked into memory (SEC-003, SEC-018, SEC-021)
    theme::hint(ui, crate::secrets::where_stored());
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
            ui.add(crate::spinner::Spinner::new());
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

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, RawInput, Rect, Vec2};

    fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            _ => {}
        }
    }

    // spec: SEC-003, SEC-021
    #[test]
    fn sec_003_the_form_of_a_login_says_where_the_password_is_kept() {
        let ctx = egui::Context::default();
        let mut form = LoginForm::new_login();
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 900.0))), time: Some(0.0), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show(ui, &[], Some(&mut form));
            });
        });
        out.textures_delta.clear();
        let mut shown = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut shown));
        assert!(shown.contains(&crate::secrets::where_stored()), "{shown:?}");
    }
}
