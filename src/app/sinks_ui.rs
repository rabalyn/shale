//! The sinks of the add-ons (EXT-133, EXT-140, EXT-232): one section for each sink of an add-on on the add-on's own page below Settings → Add-ons, and on
//! Settings → Add-ons → Publishing a link to that page for each sink of an enabled add-on. A section is drawn from the manifest: the switch, the fields of its `settings_schema`, the rules that choose the notes (for every sink the host's, not the
//! add-on's), "Check the connection", the dry run and the push, and what the last run came to. Everything but a secret is the vault's own setting
//! (`.shale/settings.json`, below `sinks.<add-on>.<sink>`); a secret goes to the keyring only and the page says whether the keyring holds one.

use crate::app::ShaleApp;
use crate::clickable::ComboBoxPointer;
use crate::extension::sink::net;
use crate::extension::sink::state::{key_of, Finished};
use crate::i18n::tr_args;
use crate::publish_rules::{choice, lists::Lists, rules};
use crate::secret::Secret;
use crate::settings::addon_tabs;
use crate::settings::anchor::anchor;
use crate::settings::rows_ui;
use crate::settings::sink_fields::{field_anchor, rows_of, section_anchor};
use crate::settings::SettingsTab;
use crate::sinks::settings::{self, SinkSettings};
use crate::sinks::shown::{shown, SHOWN_LINES};
use crate::theme;
use crate::vault_state::PublishSettings;
use eframe::egui::{self, Ui};
use serde_json::{Map, Value};
use shale_source_protocol::{LineLevel, SinkChoose, SinkDecl, SinkLogin};

/// The private note types that "all notes" can take in (SITE-056), as the page names them.
const PRIVATE: [(&str, &str); 5] = [("email", "e-mails"), ("event", "events"), ("post", "posts"), ("chat", "chats"), ("person", "contacts")];

/// The fields of a `settings_schema` in the order they are drawn: the names of `order` first, then the rest by name.
fn field_names(schema: &Value) -> Vec<String> {
    let Some(props) = schema.get("properties").and_then(Value::as_object) else { return Vec::new() };
    let mut names: Vec<String> = schema.get("order").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|n| props.contains_key(*n)).map(str::to_string).collect();
    let mut rest: Vec<&String> = props.keys().filter(|k| !names.contains(k)).collect();
    rest.sort();
    names.extend(rest.into_iter().cloned());
    names
}

/// Whether the field `name` is drawn for the login the settings choose: the user name only for the Basic login, a secret only for its own.
fn shown_for(decl: &SinkDecl, values: &Map<String, Value>, name: &str) -> bool {
    let login = net::login_of(decl, values).ok();
    if decl.secret_fields().iter().any(|f| f == name) {
        return login.is_some_and(|l| l.secret_field() == name);
    }
    name != "user" || matches!(login, Some(SinkLogin::Basic))
}

impl ShaleApp {
    /// Below the site publishing: for each sink of an add-on that is switched on, its name and a link to the page of its add-on, where its settings are (EXT-140, EXT-232).
    pub(crate) fn sinks_links(&mut self, ui: &mut Ui, tab: &mut SettingsTab) {
        for (addon, decl) in self.addons_app.sink_list(&self.cfg.enabled_addons) {
            theme::section(ui, decl.name.clone());
            let key = addon_tabs::key_of(&self.addons_app, &addon);
            ui.horizontal_wrapped(|ui| {
                theme::hint(ui, tr_args("addon-page-publishing-line", &[("sink", decl.name.as_str())]));
                if crate::clickable::pointer(ui.link(tr_args("addon-page-open-link", &[("name", key.name())]))).clicked() {
                    *tab = SettingsTab::Addon(key);
                }
            });
        }
    }

    /// The section of one sink on its add-on's page: a hint instead while no vault is open, as the sink's settings are the vault's; true when a setting changed.
    pub(crate) fn sink_ui(&mut self, ui: &mut Ui, addon: &str, decl: &SinkDecl) -> bool {
        if self.vault.is_none() {
            theme::section(ui, decl.name.clone());
            theme::hint(ui, "Open a vault to push its notes: the settings of a sink belong to a vault.");
            return false;
        }
        anchor(ui, &section_anchor(addon, &decl.id), |ui| theme::section(ui, decl.name.clone()));
        let before = settings::read(&self.vdata.settings, addon, &decl.id);
        let mut mine = before.clone();
        crate::clickable::pointer(ui.checkbox(&mut mine.enabled, format!("Push notes of this vault: {}", decl.push_label)));
        theme::hint(ui, "Off by default. Only the notes chosen below, with the files and pictures they show, are handed to the add-on; the rest of the vault never leaves this computer.");
        if mine.enabled {
            self.sink_fields_ui(ui, addon, decl, &mut mine);
            if decl.choose == SinkChoose::All {
                crate::clickable::pointer(ui.checkbox(&mut mine.all_confirmed, "Send every note of this vault to this add-on"));
            } else {
                self.sink_rules_ui(ui, addon, decl, &mut mine);
            }
            self.sink_run_ui(ui, addon, decl, &mine);
            // last: the lines come when the helper has answered, and nothing may move under the pointer then
            self.sink_describe_ui(ui, addon, decl, &mine);
        } else {
            theme::hint(ui, "This sink is off for this vault: no note is pushed.");
        }
        if mine == before {
            return false;
        }
        settings::write(&mut self.vdata.settings, addon, &decl.id, &mine);
        true
    }

    /// The fields of the schema, in the order of the schema, and the secrets that go to the keyring (EXT-135).
    fn sink_fields_ui(&mut self, ui: &mut Ui, addon: &str, decl: &SinkDecl, mine: &mut SinkSettings) {
        let Some(schema) = decl.settings_schema.clone() else { return };
        for name in field_names(&schema) {
            if !shown_for(decl, &mine.values, &name) {
                continue;
            }
            let prop = schema["properties"][&name].clone();
            let title = prop.get("title").and_then(Value::as_str).unwrap_or(&name).to_string();
            let help = prop.get("description").and_then(Value::as_str).map(str::to_string);
            if prop.get("type").and_then(Value::as_str) == Some("array") {
                // a list of rows (EXT-152): drawn with its own description and its own messages
                let base = field_anchor(addon, &decl.id, &name);
                anchor(ui, &base, |ui| match rows_of(&name, &prop, mine.values.get(&name)) {
                    Ok((spec, mut rows)) => {
                        if rows_ui::show(ui, &format!("sink-{addon}-{}-{name}", decl.id), &base, &title, help.as_deref().unwrap_or(""), &spec, &mut rows) {
                            mine.values.insert(name.clone(), Value::Array(rows));
                        }
                    }
                    Err(why) => {
                        theme::problem(ui, format!("The setting {title} is not available: {why}."));
                    }
                });
                continue;
            }
            if decl.secret_fields().contains(&name) {
                anchor(ui, &field_anchor(addon, &decl.id, &name), |ui| self.sink_secret_ui(ui, addon, decl, &name, &title));
            } else {
                anchor(ui, &field_anchor(addon, &decl.id, &name), |ui| Self::sink_value_ui(ui, &mut mine.values, &name, &prop, &title));
            }
            if name == decl.net_origin_field().unwrap_or_default() {
                if let Err(why) = net::origin_of(mine.values.get(&name).and_then(Value::as_str).unwrap_or("")) {
                    if !mine.values.get(&name).and_then(Value::as_str).unwrap_or("").is_empty() {
                        theme::problem(ui, format!("The address is not usable: {why}."));
                    }
                }
            }
            if let Some(help) = help {
                theme::hint(ui, help);
            }
        }
    }

    /// One value of the sink's own: a switch, a number, a word of a list, or a text.
    fn sink_value_ui(ui: &mut Ui, values: &mut Map<String, Value>, name: &str, prop: &Value, title: &str) {
        let default = prop.get("default").cloned().unwrap_or(Value::Null);
        let current = values.get(name).cloned().unwrap_or(default);
        match prop.get("type").and_then(Value::as_str) {
            Some("boolean") => {
                let mut on = current.as_bool().unwrap_or(false);
                if crate::clickable::pointer(ui.checkbox(&mut on, title)).changed() {
                    values.insert(name.to_string(), Value::Bool(on));
                }
            }
            Some("integer") => {
                let (min, max) = (prop.get("minimum").and_then(Value::as_i64).unwrap_or(0), prop.get("maximum").and_then(Value::as_i64).unwrap_or(i64::MAX));
                let mut n = current.as_i64().unwrap_or(min).clamp(min, max);
                ui.horizontal(|ui| {
                    ui.label(title);
                    if ui.add(egui::DragValue::new(&mut n).range(min..=max)).changed() {
                        values.insert(name.to_string(), Value::from(n));
                    }
                });
            }
            _ => {
                let mut text = current.as_str().unwrap_or("").to_string();
                let words: Vec<String> = prop.get("enum").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
                ui.horizontal(|ui| {
                    ui.label(title);
                    if words.is_empty() {
                        if ui.add(egui::TextEdit::singleline(&mut text).desired_width(360.0)).changed() {
                            values.insert(name.to_string(), Value::String(text.clone()));
                        }
                    } else {
                        egui::ComboBox::from_id_salt(("sink-field", name)).selected_text(if text.is_empty() { words[0].clone() } else { text.clone() }).show_pointer(ui, |ui| {
                            for word in &words {
                                if ui.selectable_label(text == *word, word).clicked() {
                                    values.insert(name.to_string(), Value::String(word.clone()));
                                }
                            }
                        });
                    }
                });
            }
        }
    }

    /// A secret: typed here, put into the keyring with the button, emptied, and never shown again; the page says whether the keyring holds one.
    fn sink_secret_ui(&mut self, ui: &mut Ui, addon: &str, decl: &SinkDecl, field: &str, title: &str) {
        let slot = format!("{}/{field}", key_of(addon, &decl.id));
        let stored = *self.addons_app.sinks.stored.entry(slot.clone()).or_insert_with(|| net::is_stored(addon, decl, field));
        let typed = self.addons_app.sinks.typed.entry(slot.clone()).or_default();
        ui.horizontal(|ui| {
            ui.label(title);
            crate::secrets::password_edit(ui, typed, "", 260.0);
            if ui.add_enabled(!typed.is_empty(), egui::Button::new("Save")).on_hover_text("Puts it into the system keyring, never into a file").clicked() {
                match net::store_secret(addon, decl, field, typed.expose()) {
                    Ok(()) => {
                        *typed = Secret::default();
                        self.addons_app.sinks.problems.remove(&slot);
                        self.addons_app.sinks.stored.insert(slot.clone(), true);
                    }
                    Err(why) => {
                        self.addons_app.sinks.problems.insert(slot.clone(), why);
                    }
                }
            }
        });
        match self.addons_app.sinks.problems.get(&slot) {
            Some(why) => {
                theme::problem(ui, format!("It was not kept: {why}"));
            }
            None => {
                theme::hint(ui, if stored { "The keyring holds one." } else { "The keyring holds none yet." });
            }
        }
    }

    /// Which notes: all notes, the private types, the four lists, and how many the rules choose (SITE-053 to SITE-058, EXT-140): the host's, for every sink.
    fn sink_rules_ui(&mut self, ui: &mut Ui, addon: &str, decl: &SinkDecl, mine: &mut SinkSettings) {
        let Some(uid) = self.vault.as_ref().map(|v| v.uid) else { return };
        let key = key_of(addon, &decl.id);
        let lists = &mut self.addons_app.sinks.lists.entry(key).or_insert_with(|| (uid, Lists::of(uid, &mine.rules)));
        if lists.0 != uid {
            **lists = (uid, Lists::of(uid, &mine.rules));
        }
        theme::section(ui, "Which notes");
        let s: &mut PublishSettings = &mut mine.rules;
        crate::clickable::pointer(ui.checkbox(&mut s.all_notes, "All notes (not e-mails, events, posts and contacts, unless ticked below)"));
        ui.horizontal_wrapped(|ui| {
            ui.label("Also push");
            for (kind, label) in PRIVATE {
                let mut on = s.private_types.iter().any(|t| rules::kind_of(&t.trim().to_lowercase()) == kind);
                if crate::clickable::pointer(ui.checkbox(&mut on, label)).changed() {
                    s.private_types.retain(|t| rules::kind_of(&t.trim().to_lowercase()) != kind);
                    if on {
                        s.private_types.push(kind.to_string());
                    }
                }
            }
        });
        let edit = |ui: &mut Ui, label: &str, text: &mut String, hint: &str| {
            ui.label(label);
            ui.add(egui::TextEdit::multiline(text).desired_rows(2).desired_width(320.0).hint_text(hint)).changed()
        };
        let folder_edit = |ui: &mut Ui, which: &str, label: &str, text: &mut String, hint: &str| {
            let mut changed = edit(ui, label, text, hint);
            if let Some(rel) = crate::file_picker::vault::choose_button(ui, &format!("vault-folder|sink-rules|{addon}|{}|{which}", decl.id), "", false) {
                changed |= crate::publish_rules::lists::add_line(text, &rel);
            }
            changed
        };
        let mut edited = false;
        edited |= folder_edit(ui, "include", "Push the notes in these folders (one per line)", &mut lists.1.include_folders, "Garden");
        edited |= edit(ui, "Push the notes with these tags (one per line)", &mut lists.1.include_tags, "#public");
        edited |= folder_edit(ui, "exclude", "Never push the notes in these folders", &mut lists.1.exclude_folders, "Garden/Drafts");
        edited |= edit(ui, "Never push the notes with these tags", &mut lists.1.exclude_tags, "#private");
        if edited {
            lists.1.apply(&mut mine.rules);
        }
        if let (Some(vault), Some(property)) = (self.vault.as_ref(), Some(decl.note_property.clone().unwrap_or_default())) {
            let chosen = choice::choice_by(vault, &self.vdata.settings, &mine.rules, &property);
            let (n, held) = (chosen.chosen.len(), chosen.held_back.len());
            theme::hint(
                ui,
                format!(
                    "{n} {} chosen by these rules{}.",
                    if n == 1 { "note is" } else { "notes are" },
                    if held == 0 { String::new() } else { format!("; {held} private {} held back until its kind is ticked", if held == 1 { "note is" } else { "notes are" }) }
                ),
            );
        }
    }

    /// The check, the dry run and the push, and what the last of them came to (EXT-137, EXT-140).
    fn sink_run_ui(&mut self, ui: &mut Ui, addon: &str, decl: &SinkDecl, mine: &SinkSettings) {
        let key = key_of(addon, &decl.id);
        let (pushing, checking) = (self.addons_app.sinks.pushing(&key), self.addons_app.sinks.checking(&key));
        let ready = decl.choose != SinkChoose::All || mine.all_confirmed;
        ui.horizontal(|ui| {
            if ui.add_enabled(!checking && pushing.is_none(), egui::Button::new("Check the connection")).clicked() {
                self.start_sink_check(addon, &decl.id);
            }
            if ui.add_enabled(pushing.is_none() && ready, egui::Button::new("Dry run")).on_hover_text("Looks at what a push would do and changes nothing, there or here").clicked() {
                self.start_sink_push(addon, &decl.id, true, None, None);
            }
            if ui.add_enabled(pushing.is_none() && ready, egui::Button::new(decl.push_label.clone())).clicked() {
                self.sink_publish(addon, &decl.id, None);
            }
        });
        if let Some((step, dry)) = &pushing {
            theme::hint(ui, format!("{} {step}", if *dry { "Dry run:" } else { "Pushing:" }));
        }
        if checking {
            theme::hint(ui, "Checking the connection…");
        } else if let Some(Finished { at, result, .. }) = self.addons_app.sinks.checked.get(&key) {
            match result {
                Ok(c) if c.ok => theme::hint(ui, format!("{at}: {}", c.text)),
                Ok(c) => theme::problem(ui, format!("{at}: {}", c.text)),
                Err(why) => theme::problem(ui, format!("{at}: {why}")),
            };
        }
        let mut overwrite: Option<Vec<String>> = None;
        if let Some(Finished { at, dry_run, result }) = self.addons_app.sinks.last.get(&key) {
            match result {
                Err(why) => {
                    theme::problem(ui, format!("{at}: {} failed: {why}", if *dry_run { "the dry run" } else { "the push" }));
                }
                Ok(report) => {
                    theme::hint(ui, format!("{at}: {}{}", if *dry_run { "dry run: " } else { "" }, report.result.summary));
                    let counts: Vec<String> = report.result.counts.iter().map(|c| format!("{} {}", c.n, c.label)).collect();
                    if !counts.is_empty() {
                        theme::hint(ui, counts.join(", "));
                    }
                    let view = shown(&report.result.lines, SHOWN_LINES, !*dry_run);
                    for line in view.lines {
                        let text = format!("{}{}", line.entry.as_ref().map(|e| format!("{e}: ")).unwrap_or_default(), line.text);
                        match line.level {
                            LineLevel::Error => theme::problem(ui, text),
                            _ => theme::hint(ui, text),
                        };
                    }
                    if let Some(rest) = view.rest {
                        theme::hint(ui, rest);
                    }
                    // XWIKI-179: the pages the push could not write may be overwritten, on purpose, through the window; it looks at them again and lists only the refused
                    let failed: Vec<String> = report.result.lines.iter().filter(|l| l.level == LineLevel::Error).filter_map(|l| l.entry.clone()).collect();
                    if !*dry_run
                        && !failed.is_empty()
                        && pushing.is_none()
                        && crate::extension::sink::review::offered(decl)
                        && ui.button(format!("Overwrite in {}…", decl.name)).on_hover_text("Shows the pages the push refused, with what would change; nothing is ticked").clicked()
                    {
                        overwrite = Some(failed);
                    }
                }
            }
        }
        if let Some(keys) = overwrite {
            self.sink_overwrite_window(addon, &decl.id, keys);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{field_names, shown_for};
    use crate::extension::sink::testkit::{decl, values};
    use serde_json::json;

    // spec: EXT-140, XWIKI-051
    #[test]
    fn ext_140_a_sink_section_is_drawn_from_the_schema_in_its_order_and_a_secret_only_for_its_own_login() {
        let schema = json!({"type": "object", "order": ["url", "missing", "login"], "properties": {"zeta": {}, "alpha": {}, "url": {}, "login": {}}});
        assert_eq!(field_names(&schema), ["url", "login", "alpha", "zeta"], "the names of `order` first, the rest by name, a name that is no property left out");
        let sink = decl();
        let mut v = values("https://wiki.example.org");
        // the basic login: the user name and the password, no cookie
        assert!(shown_for(&sink, &v, "user") && shown_for(&sink, &v, "password") && !shown_for(&sink, &v, "cookie") && shown_for(&sink, &v, "url"));
        v.insert("login".into(), "cookie".into());
        assert!(!shown_for(&sink, &v, "user") && !shown_for(&sink, &v, "password") && shown_for(&sink, &v, "cookie"));
    }
}
