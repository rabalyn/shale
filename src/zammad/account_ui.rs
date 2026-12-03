//! The Zammad accounts in the settings (ZAM-001, ZAM-002, ZAM-010, ZAM-012, ZAM-014, ZAM-015,
//! ZAM-033, ZAM-044): the list with the last result of each, the form of an account with its
//! queries and example queries, the check and the preview of a query, and the line that says which
//! device syncs. It draws and returns what was clicked; the window does it (`app/zammad.rs`).

use super::account::{Checked, ZammadAccount, ZammadAccountEntry};
use super::client::Error;
use super::query::{self, Preview, Query};
use super::sync::RunResult;
use crate::busy::Job;
use crate::secret::Secret;
use crate::theme;
use eframe::egui::{self, RichText, Ui};
use std::collections::HashMap;

/// What the person clicked.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Add,
    Edit(String),
    Remove(String),
    SyncNow(String),
    CancelSync(String),
    /// the answer to "this seed fetches N tickets, go on?"
    Answer(String, bool),
    /// this device is the one that syncs this vault (ZAM-044)
    SyncHere,
    /// open Settings -> Data where the retention and the fetch window of the tickets are (USE-020)
    OpenRetention,
    Save,
    CancelForm,
    Check,
    Preview(usize),
}

/// The form of one account: a new one or an edit.
pub struct Form {
    /// the name of the account that is edited; None for a new one
    pub editing: Option<String>,
    pub account: ZammadAccount,
    /// the token typed now; empty while editing: the saved one stays
    pub token: Secret,
    /// the extra ticket attributes as one line, comma separated
    pub extra_text: String,
    pub problem: Option<String>,
    /// the login of the token's user, from the last check (for the example "my tickets")
    pub login: String,
    pub(crate) check: Option<Job<Result<Checked, Error>>>,
    /// the lines of the last check, or its error in words
    pub checked: Option<Result<Vec<String>, String>>,
    pub(crate) previews: Vec<(usize, Job<Result<Preview, Error>>)>,
    pub preview_out: HashMap<usize, Result<Preview, String>>,
}

impl Form {
    pub fn new_account() -> Form {
        Form { editing: None, account: ZammadAccount::default(), token: Secret::default(), extra_text: String::new(), problem: None, login: String::new(), check: None, checked: None, previews: vec![], preview_out: HashMap::new() }
    }

    pub fn edit(entry: &ZammadAccountEntry) -> Form {
        Form { editing: Some(entry.account.name.clone()), account: entry.account.clone(), extra_text: entry.account.extra_fields.join(", "), ..Form::new_account() }
    }

    /// A task of the form still runs.
    pub fn busy(&self) -> bool {
        self.check.is_some() || !self.previews.is_empty()
    }

    /// Take in what the check and the previews found.
    pub fn poll(&mut self) -> bool {
        let mut got = false;
        if let Some(job) = &self.check {
            if let Ok(r) = job.try_recv() {
                self.check = None;
                got = true;
                self.checked = Some(match r {
                    Ok(Ok(c)) => {
                        self.login = c.login.clone();
                        Ok(c.lines())
                    }
                    Ok(Err(e)) => Err(super::account::failure_text(&e)),
                    Err(panic) => Err(panic),
                });
            }
        }
        let mut i = 0;
        while i < self.previews.len() {
            match self.previews[i].1.try_recv() {
                Ok(r) => {
                    let (slot, _) = self.previews.remove(i);
                    self.preview_out.insert(
                        slot,
                        match r {
                            Ok(Ok(p)) => Ok(p),
                            Ok(Err(e)) => Err(e.to_string()),
                            Err(panic) => Err(panic),
                        },
                    );
                    got = true;
                }
                Err(_) => i += 1,
            }
        }
        got
    }

    /// The account the form describes, with the extra fields read from their line.
    pub fn built(&self) -> ZammadAccount {
        let mut a = self.account.clone();
        a.name = a.name.trim().to_string();
        a.url = a.base();
        a.extra_fields = self.extra_text.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        a.user_id_field = a.user_id_field.trim().to_string();
        a.own_id_property = a.own_id_property.trim().to_string();
        a.queries.retain(|q| !(q.name.trim().is_empty() && q.text.trim().is_empty()));
        a
    }
}

/// What the page needs to know of the vault and the syncs.
pub struct View<'a> {
    pub entries: &'a [ZammadAccountEntry],
    /// the label of the running sync of an account ("… 120 of 3400…")
    pub running: &'a dyn Fn(&str) -> Option<String>,
    pub results: &'a HashMap<String, RunResult>,
    pub asks: &'a [(String, u64)],
    /// a vault is open
    pub vault: bool,
    /// this computer's name, the device that syncs this vault, and when it last did (seconds, 0: never)
    pub this_device: &'a str,
    pub sync_device: &'a str,
    pub last_sync: i64,
}

/// "2026-11-28 17:28" in this computer's time zone.
pub fn when(secs: i64) -> String {
    let (days, sod) = crate::time::utc_to_local(secs);
    let (y, m, d) = crate::time::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", sod / 3600, sod % 3600 / 60)
}

/// The interval as a sentence for the menu.
fn interval_label(a: &ZammadAccount) -> &'static str {
    match (a.sync_on_start, a.sync_hours) {
        (false, 0) => "Only with Sync now",
        (true, 0) => "At start",
        (true, 1) => "At start and every hour",
        (true, 3) => "At start and every 3 hours",
        (true, 6) => "At start and every 6 hours",
        (true, 24) => "At start and every day",
        (false, 1) => "Every hour",
        (false, 3) => "Every 3 hours",
        (false, 6) => "Every 6 hours",
        (false, _) => "Every day",
        (true, _) => "At start and every day",
    }
}

const INTERVALS: [(bool, u32); 10] = [(true, 1), (true, 3), (true, 6), (true, 24), (true, 0), (false, 1), (false, 3), (false, 6), (false, 24), (false, 0)];

/// Draw the page: the device line, the accounts and the form. Returns what was clicked.
pub fn show(ui: &mut Ui, view: &View, form: &mut Option<Form>) -> Vec<Action> {
    let mut actions = vec![];
    device_line(ui, view, &mut actions);
    theme::section_break(ui);
    if view.entries.is_empty() {
        theme::hint(ui, "No Zammad account yet. A ticket becomes a note in this vault, found by the queries you set for the account.");
    }
    for e in view.entries {
        account_row(ui, e, view, form.is_some(), &mut actions);
    }
    if let Some(f) = form {
        theme::section_break(ui);
        form_ui(ui, f, &mut actions);
    } else if ui.button("Add a Zammad account").clicked() {
        actions.push(Action::Add);
    }
    retention_line(ui, &mut actions);
    actions
}

/// The link to the retention and the fetch window of the tickets: they are cache settings, kept in one place (USE-020).
fn retention_line(ui: &mut Ui, actions: &mut Vec<Action>) {
    theme::section_break(ui);
    ui.horizontal_wrapped(|ui| {
        theme::hint(ui, "How far back tickets are fetched, and when old ones are deleted or anonymized, is set for all accounts with the other caches.");
        if ui.button("How long tickets are kept…").clicked() {
            actions.push(Action::OpenRetention);
        }
    });
}

/// "Synced on <device>, last at <time>" and the button of ZAM-044.
fn device_line(ui: &mut Ui, view: &View, actions: &mut Vec<Action>) {
    if !view.vault {
        theme::hint(ui, "Open a vault to sync Zammad tickets into it.");
        return;
    }
    let here = !view.sync_device.is_empty() && view.sync_device == view.this_device;
    ui.horizontal_wrapped(|ui| {
        if view.sync_device.is_empty() {
            theme::hint(ui, "No computer syncs the tickets of this vault yet.");
        } else if here {
            theme::hint(ui, format!("This computer syncs the tickets of this vault{}.", if view.last_sync > 0 { format!(", last at {}", when(view.last_sync)) } else { String::new() }));
        } else {
            let last = if view.last_sync > 0 { format!(", last at {}", when(view.last_sync)) } else { String::new() };
            theme::hint(ui, format!("Synced on {}{last}. This computer shows the notes and does not contact Zammad.", view.sync_device));
        }
        if !here && ui.button("Sync on this computer").on_hover_text("Only one computer syncs a vault; the notes reach the others like any note. This computer needs the token of the account.").clicked() {
            actions.push(Action::SyncHere);
        }
    });
}

fn account_row(ui: &mut Ui, e: &ZammadAccountEntry, view: &View, editing: bool, actions: &mut Vec<Action>) {
    let a = &e.account;
    let running = (view.running)(&a.name);
    let here = !view.sync_device.is_empty() && view.sync_device == view.this_device;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&a.name).strong());
        theme::hint(
            ui,
            format!(
                "{} · {} · {}",
                crate::http_curl::host_of(&a.base()),
                match a.queries.len() {
                    0 => "no query".to_string(),
                    1 => "1 query".to_string(),
                    n => format!("{n} queries"),
                },
                interval_label(a)
            ),
        );
        if let Some(label) = &running {
            ui.spinner();
            theme::hint(ui, label.trim_end_matches('…').to_string());
            if ui.button("Cancel").clicked() {
                actions.push(Action::CancelSync(a.name.clone()));
            }
        } else {
            let can = view.vault && here && !a.queries.is_empty();
            let hint = if !view.vault {
                "Open a vault first"
            } else if !here {
                "Another computer syncs this vault, or none has been chosen"
            } else if a.queries.is_empty() {
                "Add a query first: an account without one syncs nothing"
            } else {
                "Fetch the tickets that changed"
            };
            if ui.add_enabled(can, egui::Button::new("Sync now")).on_hover_text(hint).clicked() {
                actions.push(Action::SyncNow(a.name.clone()));
            }
        }
        if ui.add_enabled(!editing, egui::Button::new("Edit")).clicked() {
            actions.push(Action::Edit(a.name.clone()));
        }
        if ui.add_enabled(running.is_none() && !editing, egui::Button::new("Remove")).on_hover_text("Forget the account and its token. The notes, attachments and contacts it made stay in the vault.").clicked() {
            actions.push(Action::Remove(a.name.clone()));
        }
    });
    if let Some((_, n)) = view.asks.iter().find(|(name, _)| *name == a.name) {
        ui.horizontal_wrapped(|ui| {
            theme::problem(ui, format!("The first sync would fetch {n} tickets. Go on?"));
            if ui.button("Fetch them").clicked() {
                actions.push(Action::Answer(a.name.clone(), true));
            }
            if ui.button("Not now").clicked() {
                actions.push(Action::Answer(a.name.clone(), false));
            }
        });
    }
    if let Some(r) = view.results.get(&a.name) {
        result_lines(ui, r);
    }
}

/// The last result of an account (ZAM-035): the counts, what the token could not read, the errors.
fn result_lines(ui: &mut Ui, r: &RunResult) {
    if let Some(why) = &r.stopped {
        theme::problem(ui, why.clone());
        return;
    }
    let mut line = r.line();
    if r.cancelled {
        line.push_str(" (stopped)");
    }
    theme::hint(ui, format!("Last run: {line}"));
    for e in &r.errors {
        theme::problem(ui, e.clone());
    }
}

fn form_ui(ui: &mut Ui, f: &mut Form, actions: &mut Vec<Action>) {
    ui.label(RichText::new(if f.editing.is_some() { "Edit the account" } else { "A new Zammad account" }).strong());
    egui::Grid::new("zammad-form").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
        ui.label("Name");
        ui.add_enabled(f.editing.is_none(), egui::TextEdit::singleline(&mut f.account.name).hint_text("Work").desired_width(220.0)).on_hover_text("Also the name in the tickets' properties and the keyring entry of the token");
        ui.end_row();
        ui.label("Address");
        ui.add(egui::TextEdit::singleline(&mut f.account.url).hint_text("https://zammad.example.com").desired_width(320.0));
        ui.end_row();
        ui.label("Token");
        crate::secrets::password_edit(ui, &mut f.token, if f.editing.is_some() { "(unchanged)" } else { "Profile → Token Access, with ticket.agent" }, 320.0);
        ui.end_row();
        ui.label("Folder");
        ui.add(egui::TextEdit::singleline(&mut f.account.folder).hint_text(super::account::DEFAULT_FOLDER).desired_width(220.0))
            .on_hover_text("The folder of the ticket notes, below the addons folder of the vault (addons/ unless the vault says another)");
        ui.end_row();
        ui.label("Sync");
        egui::ComboBox::from_id_salt("zammad-interval").selected_text(interval_label(&f.account)).show_ui(ui, |ui| {
            for (start, hours) in INTERVALS {
                let probe = ZammadAccount { sync_on_start: start, sync_hours: hours, ..ZammadAccount::default() };
                let chosen = f.account.sync_on_start == start && f.account.sync_hours == hours;
                if crate::clickable::pointer(ui.selectable_label(chosen, interval_label(&probe))).clicked() {
                    f.account.sync_on_start = start;
                    f.account.sync_hours = hours;
                }
            }
        });
        ui.end_row();
        ui.label("Look back");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut f.account.margin_days).range(0..=30));
            ui.label("days before the last good run");
        });
        ui.end_row();
        ui.label("Ask above");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut f.account.ask_above).range(0..=1_000_000));
            ui.label("tickets in a first sync (0: never ask)");
        });
        ui.end_row();
        ui.label("Largest file");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut f.account.max_file_mb).range(1..=2000));
            ui.label("MB; a larger attachment is linked back to Zammad");
        });
        ui.end_row();
        ui.label("Extra fields");
        ui.add(egui::TextEdit::singleline(&mut f.extra_text).hint_text("custom ticket attributes, comma separated").desired_width(320.0));
        ui.end_row();
        ui.label("User ID attribute (Zammad)");
        ui.add(egui::TextEdit::singleline(&mut f.account.user_id_field).hint_text("custom user attribute with your organisation's user ID").desired_width(320.0));
        ui.end_row();
        ui.label("User ID property (own contacts)");
        ui.add(egui::TextEdit::singleline(&mut f.account.own_id_property).hint_text("property of your contact notes with the same ID").desired_width(320.0));
        ui.end_row();
    });
    queries_ui(ui, f, actions);
    ui.horizontal_wrapped(|ui| {
        let checking = f.check.is_some();
        if ui.add_enabled(!checking, egui::Button::new("Check the account")).on_hover_text("Asks Zammad who the token is and whether it may read tickets").clicked() {
            actions.push(Action::Check);
        }
        if checking {
            ui.spinner();
            theme::hint(ui, "Asking Zammad…");
        }
    });
    match &f.checked {
        Some(Ok(lines)) => {
            for l in lines {
                theme::hint(ui, l.clone());
            }
        }
        Some(Err(e)) => {
            theme::problem(ui, e.clone());
        }
        None => {}
    }
    if let Some(p) = &f.problem {
        theme::problem(ui, p.clone());
    }
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            actions.push(Action::Save);
        }
        if ui.button("Cancel").clicked() {
            actions.push(Action::CancelForm);
        }
    });
}

fn queries_ui(ui: &mut Ui, f: &mut Form, actions: &mut Vec<Action>) {
    ui.add_space(6.0);
    ui.label(RichText::new("Queries").strong());
    theme::hint(ui, "Only tickets that a query finds are synced, in the syntax of Zammad's search box. An account without a query syncs nothing.");
    let mut remove = None;
    for (i, q) in f.account.queries.iter_mut().enumerate() {
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut q.name).hint_text("Name").desired_width(110.0));
            ui.add(egui::TextEdit::singleline(&mut q.text).hint_text("tags:vpn AND state.name:closed").desired_width(300.0));
            ui.checkbox(&mut q.paused, "Paused").on_hover_text("A paused query adds no new tickets; its notes stay");
            let asking = f.previews.iter().any(|(slot, _)| *slot == i);
            if ui.add_enabled(!asking && !q.text.trim().is_empty(), egui::Button::new("Preview")).on_hover_text("How many tickets it finds and the first five titles").clicked() {
                actions.push(Action::Preview(i));
            }
            if asking {
                ui.spinner();
            }
            if ui.button("Remove").clicked() {
                remove = Some(i);
            }
        });
        match f.preview_out.get(&i) {
            Some(Ok(p)) => {
                theme::hint(ui, format!("{} tickets{}", p.total, if p.titles.is_empty() { String::new() } else { format!(": {}", p.titles.join(" · ")) }));
            }
            Some(Err(e)) => {
                theme::problem(ui, e.clone());
            }
            None => {}
        }
    }
    if let Some(i) = remove {
        f.account.queries.remove(i);
        f.preview_out.clear();
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button("Add a query").clicked() {
            f.account.queries.push(Query { name: format!("Query {}", f.account.queries.len() + 1), ..Query::default() });
        }
        ui.menu_button("Add an example", |ui| {
            for (name, text) in query::examples(if f.login.is_empty() { "me" } else { &f.login }) {
                if crate::clickable::pointer(ui.button(name)).on_hover_text(&text).clicked() {
                    f.account.queries.push(Query { name: name.to_string(), text, paused: false });
                    ui.close();
                }
            }
        });
    });
}
